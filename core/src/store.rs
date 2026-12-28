//! Persisted user data and robust JSON load/save.
//!
//! Loading never loses data silently, and never sets a later save up to
//! destroy a file it could not read:
//!
//! * A damaged file (bad JSON or bad UTF-8) is moved aside under a unique
//!   `<stem>.corrupt-<unix>.json` name, and the last good `<stem>.bak.json`
//!   backup is used when it parses ([`LoadOutcome::Recovered`]).
//! * A file that exists but cannot be read right now (sharing violation,
//!   permissions, network drive) is left in place and reported as
//!   [`LoadOutcome::Unreadable`]. Callers must not save over it
//!   ([`LoadOutcome::writable`]).
//!
//! Saving writes `<name>.tmp`, flushes it to disk, keeps the previous file as
//! `<stem>.bak.json` and then renames the temp file over the target, so the
//! target is always either the old or the new complete file.

use crate::todo::{lenient, strict_list};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Versión del esquema de `data.json`. 2: registro de agua (`water`).
/// 3: tareas (`todo`). 4: `repeat_day` en las tareas y lectura tolerante (D66).
/// 5: el Shelf (`shelf`, D81). 6: repetición a medida, avisos, prioridad y
/// etiquetas en las tareas (D188). 7: lo que está contando (`timer`, D189).
/// 8: los toques de todos los contadores (`counts`), con los tragos (D194).
pub const STORE_VERSION: u32 = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    #[serde(deserialize_with = "lenient")]
    pub version: u32,
    /// Última página abierta, para volver a ella al arrancar.
    #[serde(deserialize_with = "lenient")]
    pub last_page: String,
    /// Los toques de los contadores de los últimos días
    /// (`counter::KEEP_DAYS`). Uno que no se entiende se pierde solo; si esto
    /// no es una lista, el archivo se aparta entero, como con las tareas.
    #[serde(deserialize_with = "strict_list")]
    pub counts: Vec<crate::counter::Entry>,
    /// Los tragos de una versión anterior: `migrated` los pasa a `counts` y ya
    /// no se escriben.
    #[serde(rename = "water", deserialize_with = "strict_list", skip_serializing)]
    pub v7_water: Vec<crate::counter::Entry>,
    /// Las tareas y sus listas (D57).
    pub todo: crate::todo::Todo,
    /// Lo que se ha dejado en el Shelf (D81).
    pub shelf: crate::shelf::Shelf,
    /// El aspecto del usuario antes de que lo cambiara una regla o una orden
    /// (D186): `clave: [lo que había, lo que se puso]`, de
    /// `settings_edit::keep_look`.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub look_before: serde_json::Value,
    /// Las cuentas en marcha o en pausa de la página Pomodoro, de
    /// `timer::Timer::save` (D189).
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub timer: serde_json::Value,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            last_page: String::new(),
            counts: Vec::new(),
            v7_water: Vec::new(),
            todo: crate::todo::Todo::default(),
            shelf: crate::shelf::Shelf::default(),
            look_before: serde_json::Value::Null,
            timer: serde_json::Value::Null,
        }
    }
}

impl Store {
    /// Lleva un `data.json` de una versión anterior a la actual. De la 1 a la
    /// 2 se añade `water`, de la 2 a la 3 `todo` (con la lista Personal) y de
    /// la 3 a la 4 `repeat_day` (vacío: "Every month" vuelve al día de su
    /// fecha), de la 4 a la 5 `shelf` (vacío) y de la 5 a la 6 lo nuevo de
    /// las tareas (vacío también: repiten y avisan como antes), y de la 6 a la
    /// 7 `timer` (nada contando); la lectura ya los rellena. De la 7 a la 8
    /// los tragos pasan a `counts`, cada uno con su hora y su cantidad
    /// (D194). Repara además las tareas y el Shelf editados a mano.
    pub fn migrated(mut self) -> Self {
        if self.version < STORE_VERSION {
            self.version = STORE_VERSION;
        }
        // Los de una clave y los de la otra (solo hay de las dos si alguien
        // juntó dos archivos), en orden aunque el archivo no lo esté.
        let read = std::mem::take(&mut self.counts);
        for e in std::mem::take(&mut self.v7_water).into_iter().chain(read) {
            crate::counter::place(&mut self.counts, e);
        }
        self.todo.sanitize();
        self.shelf.sanitize();
        self
    }

    /// Lo escribió una versión más nueva de la app: se lee, pero no se
    /// sobrescribe (como `settings.json`, D22).
    pub fn from_a_newer_version(&self) -> bool {
        self.version > STORE_VERSION
    }
}

/// Lee `data.json`. Uno de una versión más nueva que ni siquiera se entiende
/// no está estropeado: se deja donde está, sin apartarlo ni escribir encima,
/// para cuando vuelva la versión que lo escribió (D188).
pub fn load_store(path: &Path) -> (Store, LoadOutcome) {
    load(path, Store::default, |text| {
        let version = parse_json::<serde_json::Value>(text).ok().and_then(|v| v.get("version")?.as_f64());
        version.is_some_and(|v| v > STORE_VERSION.into())
    })
}

/// Antes de escribir como versión nueva lo que se leyó (`read`, sin migrar)
/// de una anterior, guarda una copia en `<nombre>.v<versión>.json`. El
/// `.bak.json` se rehace en cada guardado; esta no se vuelve a tocar, y es la
/// que recupera quien vuelve a una Notchi de antes (D188). Devuelve la copia
/// si la ha hecho ahora.
pub fn keep_old_version(path: &Path, read: &Store, outcome: &LoadOutcome) -> io::Result<Option<PathBuf>> {
    // De dónde salió: de su sitio o, si estaba estropeado, de la copia.
    let from = match outcome {
        LoadOutcome::Loaded => path.to_path_buf(),
        LoadOutcome::Recovered(_) => backup_path(path),
        LoadOutcome::Missing | LoadOutcome::Unreadable(_) | LoadOutcome::Newer(_) => return Ok(None),
    };
    let copy = sibling(path, &format!(".v{}.json", read.version));
    if read.version >= STORE_VERSION || copy.exists() {
        return Ok(None);
    }
    // Copia y no enlace: si alguien edita el archivo a mano, esta no cambia.
    let tmp = tmp_path(&copy);
    let kept = fs::copy(&from, &tmp).and_then(|_| fs::rename(&tmp, &copy));
    if let Err(e) = kept {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(Some(copy))
}

/// What [`load_json`] found on disk.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadOutcome {
    /// The file was read and parsed.
    Loaded,
    /// There is no file yet; the default was returned.
    Missing,
    /// The file was damaged. It was moved aside, and the backup (when it
    /// parsed) or the default was returned. Saving over the path is safe.
    Recovered(String),
    /// The file exists but could not be read, or was damaged and could not be
    /// moved aside. It was left untouched; do not save over it this session.
    Unreadable(String),
    /// A newer version wrote it and it could not be understood. Left
    /// untouched too: that version will read it (D188).
    Newer(String),
}

impl LoadOutcome {
    /// Whether saving over the loaded path is safe (false for `Unreadable` and
    /// `Newer`).
    pub fn writable(&self) -> bool {
        !matches!(self, LoadOutcome::Unreadable(_) | LoadOutcome::Newer(_))
    }

    /// A human-readable description of the problem, if there was one. For the
    /// log: it names the files without their folder, which has the user's name.
    pub fn message(&self) -> Option<&str> {
        match self {
            LoadOutcome::Recovered(m) | LoadOutcome::Unreadable(m) | LoadOutcome::Newer(m) => Some(m),
            LoadOutcome::Loaded | LoadOutcome::Missing => None,
        }
    }
}

/// Parse JSON text, tolerating a leading UTF-8 byte-order mark (Notepad adds one).
pub fn parse_json<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

/// Load JSON from `path`; see the module docs and [`LoadOutcome`] for what
/// happens to missing, damaged and unreadable files.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> (T, LoadOutcome) {
    load_json_or(path, T::default)
}

/// [`load_json`] with what to return when there is nothing usable.
pub fn load_json_or<T: DeserializeOwned>(path: &Path, fallback: fn() -> T) -> (T, LoadOutcome) {
    load(path, fallback, |_| false)
}

/// [`load_json_or`]; `newer` says whether text that does not parse was
/// written by a newer version, and so is left in place.
fn load<T: DeserializeOwned>(path: &Path, fallback: fn() -> T, newer: fn(&str) -> bool) -> (T, LoadOutcome) {
    let problem = match fs::read(path) {
        Ok(bytes) => match std::str::from_utf8(&bytes) {
            Ok(text) => match parse_json::<T>(text) {
                Ok(v) => return (v, LoadOutcome::Loaded),
                Err(e) if newer(text) => {
                    let msg = format!(
                        "{} is from a newer version and could not be read ({e}); left it untouched and will not save over it",
                        name_of(path)
                    );
                    return (fallback(), LoadOutcome::Newer(msg));
                }
                Err(e) => e,
            },
            Err(e) => format!("not valid UTF-8: {e}"),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (fallback(), LoadOutcome::Missing),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => e.to_string(),
        Err(e) => {
            let msg = format!(
                "could not read {} ({e}); left it untouched and will not save over it",
                name_of(path)
            );
            return (fallback(), LoadOutcome::Unreadable(msg));
        }
    };
    recover(path, &problem, fallback)
}

/// The damaged-file path: use the backup if it parses, move the file aside.
fn recover<T: DeserializeOwned>(path: &Path, problem: &str, fallback: fn() -> T) -> (T, LoadOutcome) {
    let backup = backup_path(path);
    let restored = read_parsed::<T>(&backup);
    match set_aside(path, unix_now()) {
        Ok(aside) => match restored {
            Some(v) => {
                let msg = format!(
                    "{} was damaged ({problem}); moved it to {} and restored from backup {}",
                    name_of(path),
                    name_of(&aside),
                    name_of(&backup)
                );
                (v, LoadOutcome::Recovered(msg))
            }
            None => {
                let msg = format!(
                    "{} was damaged ({problem}) and there is no usable backup; moved it to {} and started fresh",
                    name_of(path),
                    name_of(&aside)
                );
                (fallback(), LoadOutcome::Recovered(msg))
            }
        },
        Err(e) => {
            // Without a preserved copy, a later save would destroy the only one.
            let what = if restored.is_some() { "using the backup" } else { "using defaults" };
            let msg = format!(
                "{} was damaged ({problem}) and could not be moved aside ({e}); {what}, left the file untouched and will not save over it",
                name_of(path)
            );
            (restored.unwrap_or_else(fallback), LoadOutcome::Unreadable(msg))
        }
    }
}

fn read_parsed<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    parse_json(std::str::from_utf8(&bytes).ok()?).ok()
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The file name alone, for the log.
fn name_of(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// `dir/<stem><suffix>` next to `path`.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.file_stem().map(|s| s.to_os_string()).unwrap_or_else(|| "data".into());
    name.push(suffix);
    path.with_file_name(name)
}

/// `dir/<file name>.tmp`: unique per target, and has the `.tmp` extension
/// that cache pruning cleans up.
fn tmp_path(path: &Path) -> PathBuf {
    let mut name: OsString = path.file_name().map(|s| s.to_os_string()).unwrap_or_else(|| "data".into());
    name.push(".tmp");
    path.with_file_name(name)
}

/// Where [`save_json_atomic`] keeps the previous version: `<stem>.bak.json`.
pub fn backup_path(path: &Path) -> PathBuf {
    sibling(path, ".bak.json")
}

/// Move a damaged file to `<stem>.corrupt-<unix>[-n].json`, never replacing
/// an earlier copy. The name is reserved with an exclusive create first, so
/// the rename only ever replaces our own empty placeholder. If the file
/// cannot be renamed (open elsewhere), it is copied instead.
fn set_aside(path: &Path, unix: u64) -> io::Result<PathBuf> {
    let aside = reserve_aside_name(path, unix)?;
    match fs::rename(path, &aside) {
        Ok(()) => Ok(aside),
        Err(rename_err) => match fs::copy(path, &aside) {
            Ok(_) => Ok(aside),
            Err(_) => {
                let _ = fs::remove_file(&aside);
                Err(rename_err)
            }
        },
    }
}

fn reserve_aside_name(path: &Path, unix: u64) -> io::Result<PathBuf> {
    for n in 0..10_000u32 {
        let suffix = if n == 0 {
            format!(".corrupt-{unix}.json")
        } else {
            format!(".corrupt-{unix}-{n}.json")
        };
        let candidate = sibling(path, &suffix);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => {
                drop(file);
                return Ok(candidate);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            // e.g. a folder with that name reports "access denied" on Windows.
            Err(_) if candidate.exists() => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free name to move the damaged file to",
    ))
}

/// Write JSON durably and atomically: write `<name>.tmp`, flush it to disk,
/// copy the current file to `<stem>.bak.json` (best effort), then rename the
/// temp file over the target.
#[cfg(test)]
pub fn save_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    save_bytes_atomic(path, &serde_json::to_vec_pretty(value).map_err(io::Error::other)?)
}

/// Like [`save_json_atomic`] but compact: for files the app rewrites often
/// and nobody edits by hand (`data.json`, O17). Half the bytes per save.
#[cfg(test)]
pub fn save_json_compact_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    save_bytes_atomic(path, &serde_json::to_vec(value).map_err(io::Error::other)?)
}

/// Atomic but compact, with no `.bak.json` copy and no flush to disk: for
/// caches that can be rebuilt (e.g. the lyrics cache, O33). A crash at the
/// wrong moment loses an entry, never corrupts one (temp file + rename).
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let json = serde_json::to_vec(value).map_err(io::Error::other)?;
    write_file(path, &json, false, false)
}

/// Like [`save_json_compact_atomic`] for JSON already serialized: durable,
/// atomic and with the `.bak.json` copy (the caller compares the bytes with
/// the last save to skip identical writes, O16).
pub fn save_bytes_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes, true)
}

/// Write raw `bytes` to `path` atomically (temp file + rename), no backup.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes, false)
}

fn write_atomic(path: &Path, bytes: &[u8], backup: bool) -> io::Result<()> {
    write_file(path, bytes, backup, true)
}

fn write_file(path: &Path, bytes: &[u8], backup: bool, durable: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
    }
    let tmp = tmp_path(path);
    if let Err(e) = write_synced(&tmp, bytes, durable) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if backup {
        backup_existing(path);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if durable {
        sync_parent_dir(path);
    }
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8], durable: bool) -> io::Result<()> {
    let mut f = File::create(path)?;
    f.write_all(bytes)?;
    if durable {
        f.sync_all()?;
    }
    Ok(())
}

/// Keep the current file as `<stem>.bak.json` via a temp name, so an
/// interrupted backup never leaves a half-written one. A hard link costs no
/// copy (O15): the rename that follows replaces the target's name, and the
/// old contents live on under the backup's. Where links don't exist (FAT),
/// a copy. Best effort.
fn backup_existing(path: &Path) {
    if !path.is_file() {
        return;
    }
    let bak = backup_path(path);
    let tmp = tmp_path(&bak);
    let _ = fs::remove_file(&tmp);
    let kept = fs::hard_link(path, &tmp).is_ok() || fs::copy(path, &tmp).is_ok();
    let ok = kept && fs::rename(&tmp, &bak).is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
}

/// Make the rename itself durable where the OS allows syncing a directory.
#[cfg(unix)]
fn sync_parent_dir(path: &Path) {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    /// Files in `d` whose names contain `.corrupt-`, sorted.
    fn corrupt_files(d: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains(".corrupt-"))
            .collect();
        v.sort();
        v
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn sample(n: u32) -> Store {
        Store {
            version: STORE_VERSION,
            last_page: format!("page {n}"),
            ..Default::default()
        }
    }

    #[test]
    fn missing_is_default() {
        let d = TestDir::new("missing");
        let p = d.join("store.json");
        let (s, outcome): (Store, _) = load_json(&p);
        assert_eq!(outcome, LoadOutcome::Missing);
        assert!(outcome.writable());
        assert!(outcome.message().is_none());
        assert_eq!(s, Store::default());
        // A backup alone does not resurrect a file the user deleted.
        save_json_atomic(&backup_path(&p), &sample(1)).unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert_eq!(outcome, LoadOutcome::Missing);
        assert_eq!(s, Store::default());
    }

    #[test]
    fn corrupt_json_without_backup_is_moved_aside() {
        let d = TestDir::new("corrupt");
        let p = d.join("store.json");
        fs::write(&p, "{not json").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
        assert!(outcome.writable());
        assert!(outcome.message().unwrap().contains("started fresh"));
        assert_eq!(s, Store::default());
        assert!(!p.exists());
        let aside = corrupt_files(&d);
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read_to_string(&aside[0]).unwrap(), "{not json");
    }

    #[test]
    fn empty_file_counts_as_damaged() {
        let d = TestDir::new("empty");
        let p = d.join("store.json");
        fs::write(&p, "").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)));
        assert_eq!(s, Store::default());
        assert_eq!(corrupt_files(&d).len(), 1);
    }

    #[test]
    fn invalid_utf8_is_recovered_and_moved_aside() {
        let d = TestDir::new("utf8");
        let p = d.join("store.json");
        let bad: &[u8] = b"{\"last_page\":\"\xff\xfe\"}";
        fs::write(&p, bad).unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
        assert!(outcome.message().unwrap().contains("UTF-8"));
        assert_eq!(s, Store::default());
        assert!(!p.exists());
        let aside = corrupt_files(&d);
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read(&aside[0]).unwrap(), bad);
    }

    #[test]
    fn backup_is_used_when_main_file_is_corrupt() {
        let d = TestDir::new("usebak");
        let p = d.join("store.json");
        save_json_atomic(&p, &sample(1)).unwrap();
        save_json_atomic(&p, &sample(2)).unwrap();
        fs::write(&p, "{\"last_page\": [trunc").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
        assert!(outcome.writable());
        assert!(outcome.message().unwrap().contains("restored from backup"));
        assert_eq!(s, sample(1));
        assert!(!p.exists());
        assert_eq!(corrupt_files(&d).len(), 1);
        // The backup stays until a new main file exists to replace it.
        save_json_atomic(&p, &s).unwrap();
        let (bak, _): (Store, _) = load_json(&backup_path(&p));
        assert_eq!(bak, sample(1));
    }

    #[test]
    fn damaged_backup_falls_back_to_default() {
        let d = TestDir::new("badbak");
        let p = d.join("settings.json");
        fs::write(&p, "nope").unwrap();
        fs::write(backup_path(&p), "also nope").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)));
        assert_eq!(s, Store::default());
        assert!(backup_path(&p).exists());
    }

    #[test]
    fn unique_aside_names_never_overwrite() {
        let d = TestDir::new("unique");
        let p = d.join("store.json");
        fs::write(d.join("store.corrupt-123.json"), "earliest").unwrap();
        fs::write(&p, "second").unwrap();
        let a = set_aside(&p, 123).unwrap();
        assert_eq!(a, d.join("store.corrupt-123-1.json"));
        fs::write(&p, "third").unwrap();
        let b = set_aside(&p, 123).unwrap();
        assert_eq!(b, d.join("store.corrupt-123-2.json"));
        assert_eq!(fs::read_to_string(d.join("store.corrupt-123.json")).unwrap(), "earliest");
        assert_eq!(fs::read_to_string(&a).unwrap(), "second");
        assert_eq!(fs::read_to_string(&b).unwrap(), "third");
        assert!(!p.exists());

        // Two damaged loads in a row keep both copies.
        fs::write(&p, "fourth {").unwrap();
        let _: (Store, _) = load_json(&p);
        fs::write(&p, "fifth {").unwrap();
        let _: (Store, _) = load_json(&p);
        let contents: Vec<String> = corrupt_files(&d).iter().map(|f| fs::read_to_string(f).unwrap()).collect();
        assert_eq!(contents.len(), 5);
        assert!(contents.contains(&"fourth {".to_string()));
        assert!(contents.contains(&"fifth {".to_string()));
    }

    #[test]
    fn unreadable_is_left_in_place_and_not_writable() {
        let d = TestDir::new("unreadable");
        // A folder where the file should be: reading fails, but not with
        // NotFound or InvalidData.
        let p = d.join("store.json");
        fs::create_dir_all(&p).unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert!(matches!(outcome, LoadOutcome::Unreadable(_)), "{outcome:?}");
        assert!(!outcome.writable());
        assert!(outcome.message().is_some());
        assert_eq!(s, Store::default());
        assert!(p.is_dir());
        assert!(corrupt_files(&d).is_empty());
    }

    #[test]
    fn data_saves_are_compact_and_keep_their_backup() {
        // O17: data.json se reescribe a menudo y nadie lo edita a mano.
        let d = TestDir::new("compact");
        let (pretty, compact) = (d.join("pretty.json"), d.join("compact.json"));
        save_json_atomic(&pretty, &sample(1)).unwrap();
        save_json_compact_atomic(&compact, &sample(1)).unwrap();
        save_json_compact_atomic(&compact, &sample(2)).unwrap();
        let (cur, outcome): (Store, _) = load_json(&compact);
        assert_eq!((cur, outcome), (sample(2), LoadOutcome::Loaded));
        let (bak, _): (Store, _) = load_json(&backup_path(&compact));
        assert_eq!(bak, sample(1));
        let (p, c) = (fs::read(&pretty).unwrap(), fs::read(&backup_path(&compact)).unwrap());
        assert!(c.len() < p.len() && !c.contains(&b'\n'), "sin sangría ni saltos de línea");
    }

    #[test]
    fn cache_writes_are_compact_without_backup_or_leftovers() {
        let d = TestDir::new("cache");
        let p = d.join("entry.json");
        write_json_atomic(&p, &sample(1)).unwrap();
        write_json_atomic(&p, &sample(2)).unwrap();
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(2));
        assert_eq!(names(&d), vec!["entry.json".to_string()]);
        assert!(!fs::read(&p).unwrap().contains(&b'\n'));
    }

    #[test]
    fn save_creates_backup_of_previous_version() {
        let d = TestDir::new("mkbak");
        let p = d.join("store.json");
        save_json_atomic(&p, &sample(1)).unwrap();
        assert!(!backup_path(&p).exists(), "nothing to back up on the first save");
        save_json_atomic(&p, &sample(2)).unwrap();
        assert_eq!(backup_path(&p), d.join("store.bak.json"));
        let (bak, outcome): (Store, _) = load_json(&backup_path(&p));
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(bak, sample(1));
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(2));
        // No temp files are left behind.
        assert_eq!(names(&d), vec!["store.bak.json".to_string(), "store.json".to_string()]);
        // El respaldo es un enlace duro (O15): el siguiente guardado lo
        // sustituye por la versión de antes, sin tocar la nueva.
        save_json_atomic(&p, &sample(3)).unwrap();
        let (bak, _): (Store, _) = load_json(&backup_path(&p));
        assert_eq!(bak, sample(2));
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(3));
        assert_eq!(names(&d), vec!["store.bak.json".to_string(), "store.json".to_string()]);
    }

    #[test]
    fn write_without_backup() {
        let d = TestDir::new("nobak");
        let p = d.join("cache").join("abc.json");
        write_json_atomic(&p, &sample(1)).unwrap();
        write_json_atomic(&p, &sample(2)).unwrap();
        assert_eq!(names(&d.join("cache")), vec!["abc.json".to_string()]);
        let (cur, _): (Store, _) = load_json(&p);
        assert_eq!(cur, sample(2));
    }

    #[test]
    fn parse_json_tolerates_bom() {
        let s: Store = parse_json("\u{feff}{\"last_page\":\"water\"}").unwrap();
        assert_eq!(s.last_page, "water");
        assert!(parse_json::<Store>("{").is_err());
        let d = TestDir::new("bom");
        let p = d.join("settings.json");
        fs::write(&p, "\u{feff}{\"last_page\":\"tasks\"}").unwrap();
        let (s, outcome): (Store, _) = load_json(&p);
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(s.last_page, "tasks");
    }

    #[test]
    fn outcome_helpers() {
        assert!(LoadOutcome::Loaded.writable());
        assert!(LoadOutcome::Missing.writable());
        assert!(LoadOutcome::Recovered("r".into()).writable());
        assert!(!LoadOutcome::Unreadable("u".into()).writable());
        assert_eq!(LoadOutcome::Recovered("r".into()).message(), Some("r"));
        assert_eq!(LoadOutcome::Unreadable("u".into()).message(), Some("u"));
        assert!(!LoadOutcome::Newer("n".into()).writable());
        assert_eq!(LoadOutcome::Newer("n".into()).message(), Some("n"));
        assert_eq!(LoadOutcome::Loaded.message(), None);
    }

    #[test]
    fn what_goes_to_the_log_names_the_files_without_their_folder() {
        let d = TestDir::new("log-names");
        let folder = d.file_name().unwrap().to_string_lossy().into_owned();
        let p = d.join("data.json");
        let mut said = Vec::new();
        let mut read = |text: &str| {
            fs::write(&p, text).unwrap();
            said.push(load_store(&p).1.message().unwrap().to_string());
        };
        read("{roto");
        read(r#"{"version":99,"todo":5}"#);
        fs::write(backup_path(&p), V5).unwrap();
        read("{roto");
        fs::create_dir_all(&p).unwrap();
        said.push(load_store(&p).1.message().unwrap().to_string());
        for m in said {
            assert!(m.contains("data.json") && !m.contains(&folder), "{m}");
        }
    }

    #[test]
    fn sidecar_names() {
        let p = Path::new("dir").join("settings.json");
        assert_eq!(backup_path(&p), Path::new("dir").join("settings.bak.json"));
        assert_eq!(tmp_path(&p), Path::new("dir").join("settings.json.tmp"));
        assert_eq!(sibling(&p, ".corrupt-5.json"), Path::new("dir").join("settings.corrupt-5.json"));
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_default_loaded() {
        let dir = TestDir::new("store");
        let p = dir.join("settings.json");
        std::fs::write(&p, b"{ not json").unwrap();
        let (v, out): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(v.version, STORE_VERSION);
        assert!(matches!(out, LoadOutcome::Recovered(_)), "{out:?}");
        let kept: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".corrupt-"))
            .collect();
        assert_eq!(kept.len(), 1, "the damaged file is kept under a .corrupt- name");
        assert_eq!(std::fs::read(dir.join(&kept[0])).unwrap(), b"{ not json");
    }

    #[test]
    fn atomic_save_round_trips() {
        let dir = TestDir::new("store-rt");
        let p = dir.join("data.json");
        save_json_atomic(
            &p,
            &Store {
                version: STORE_VERSION,
                last_page: "water".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let (v, out): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.last_page, "water");
        assert!(out.writable());
        assert!(!dir.join("data.json.tmp").exists());
    }

    #[test]
    fn v1_store_migrates_to_current() {
        let v: Store = parse_json(r#"{"version":1,"last_page":"water"}"#).unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.last_page, "water");
        assert!(v.counts.is_empty());
    }

    #[test]
    fn v2_store_migrates_to_current() {
        let v: Store = parse_json(
            r#"{"version":2,"last_page":"todo","water":[{"at":{"year":2026,"month":10,"day":28,"hour":9,"minute":0,"second":0},"ml":250}]}"#,
        )
        .unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.last_page, "todo");
        assert_eq!(v.counts.len(), 1);
        assert_eq!(v.todo.lists.len(), 1);
        assert!(v.todo.tasks.is_empty());
    }

    #[test]
    fn migration_repairs_the_task_list() {
        let v: Store = parse_json(r#"{"version":3,"todo":{"tasks":[{"id":4,"title":"a","list":7}],"lists":[]}}"#).unwrap();
        let v = v.migrated();
        assert_eq!(v.todo.lists.len(), 1);
        assert_eq!(v.todo.tasks[0].list, v.todo.lists[0].id);
        assert_eq!(v.todo.next_id, 5);
    }

    #[test]
    fn v3_store_migrates_to_v4() {
        let v: Store =
            parse_json(r#"{"version":3,"todo":{"tasks":[{"id":1,"title":"Rent","date":"2026-10-31","repeat":"monthly"}]}}"#).unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.todo.tasks[0].repeat, crate::todo::Repeat::Monthly);
        assert_eq!(v.todo.tasks[0].repeat_day, Some(31));
        assert_eq!(v.todo.lists.len(), 1);
    }

    #[test]
    fn v4_store_migrates_to_v5() {
        let v: Store = parse_json(
            r#"{"version":4,"last_page":"todo","water":[{"at":{"year":2026,"month":10,"day":28,"hour":9,"minute":0,"second":0},"ml":250}],"todo":{"tasks":[{"id":1,"title":"a"}]}}"#,
        )
        .unwrap();
        let v = v.migrated();
        assert_eq!(v.version, STORE_VERSION);
        assert_eq!(v.last_page, "todo");
        assert_eq!(v.counts.len(), 1);
        assert_eq!(v.todo.tasks.len(), 1);
        assert!(v.shelf.items.is_empty());
        assert_eq!(v.shelf.next_id, 1);
    }

    #[test]
    fn newer_store_is_read_only() {
        let v: Store = parse_json(&format!(r#"{{"version":{}}}"#, STORE_VERSION + 1)).unwrap();
        assert!(v.from_a_newer_version() && v.migrated().from_a_newer_version());
        assert!(!Store::default().from_a_newer_version());
    }

    /// Un `data.json` como los que escribe la v5 (0.2.0 y las de antes de
    /// esta): una tarea de cada clase, con todos sus campos.
    const V5: &str = r#"{"version":5,"last_page":"todo","water":[{"at":{"year":2026,"month":12,"day":22,"hour":9,"minute":0,"second":0},"ml":250}],"todo":{"tasks":[
        {"id":3,"title":"Pagar el alquiler","date":"2026-12-31","time":540,"list":2,"note":"transferencia","repeat":"monthly","repeat_day":31,"done":false,"done_at":null,"completions":["2026-10-31","2026-11-30"],"snoozed_until":null,"alerted":{"year":2026,"month":11,"day":30,"hour":9,"minute":0,"second":0},"created":{"year":2026,"month":10,"day":1,"hour":8,"minute":0,"second":0}},
        {"id":5,"title":"Café ☕ con Ana","date":"2026-12-23","time":1020,"list":1,"note":"","repeat":"never","repeat_day":null,"done":false,"done_at":null,"completions":[],"snoozed_until":{"year":2026,"month":12,"day":23,"hour":17,"minute":10,"second":0},"alerted":{"year":2026,"month":12,"day":23,"hour":17,"minute":0,"second":0},"created":{"year":2026,"month":12,"day":20,"hour":8,"minute":0,"second":0}},
        {"id":6,"title":"Regar","date":"2026-12-24","time":null,"list":1,"note":"","repeat":"weekdays","repeat_day":null,"done":false,"done_at":null,"completions":["2026-12-23"],"snoozed_until":null,"alerted":null,"created":{"year":2026,"month":12,"day":20,"hour":8,"minute":0,"second":0}},
        {"id":8,"title":"Hecha","date":null,"time":null,"list":2,"note":"","repeat":"never","repeat_day":null,"done":true,"done_at":{"year":2026,"month":12,"day":21,"hour":19,"minute":5,"second":3},"completions":[],"snoozed_until":null,"alerted":null,"created":{"year":2026,"month":12,"day":20,"hour":8,"minute":0,"second":0}}],
        "lists":[{"id":1,"name":"Personal","color":"violet"},{"id":2,"name":"Casa","color":"sun"}],"next_id":9},"shelf":{"items":[],"next_id":1}}"#;

    /// Lo escrito en un `data.json`, sin mirar su versión: los tragos de
    /// antes de la v8, como se guardan desde ella.
    fn without_version(text: &str) -> serde_json::Value {
        let mut v: serde_json::Value = parse_json(text).unwrap();
        let o = v.as_object_mut().unwrap();
        o.remove("version");
        if let Some(sips) = o.remove("water") {
            let sips = sips.as_array().unwrap().iter();
            let counts: Vec<_> = sips.map(|w| serde_json::json!({"at": w["at"], "n": w["ml"]})).collect();
            assert!(o.insert("counts".into(), counts.into()).is_none());
        }
        v
    }

    /// Un `data.json` de la v7: lo de la v6 con una cuenta en pausa y varios
    /// tragos, dos en el mismo segundo.
    fn v7() -> String {
        let sip =
            |d: u8, h: u8, ml: u32| format!(r#"{{"at":{{"year":2026,"month":12,"day":{d},"hour":{h},"minute":7,"second":5}},"ml":{ml}}}"#);
        let sips = [sip(1, 23, 50), sip(22, 0, 1000), sip(23, 9, 250), sip(23, 9, 250), sip(23, 10, 330)].join(",");
        let v6 = v6();
        let was = &v6[v6.find("\"water\":[").unwrap()..v6.find(",\"todo\"").unwrap()];
        v6.replace(was, &format!(r#""water":[{sips}]"#))
            .replace("\"version\":6", r#""version":7,"timer":{"mode":"countdown","min":20}"#)
    }

    #[test]
    fn v7_store_migrates_to_v8_with_every_sip() {
        let d = TestDir::new("v7");
        let p = d.join("data.json");
        let text = v7();
        fs::write(&p, &text).unwrap();
        let (v, outcome) = load_store(&p);
        assert_eq!(outcome, LoadOutcome::Loaded);
        let copy = keep_old_version(&p, &v, &outcome).unwrap().unwrap();
        assert_eq!(copy, d.join("data.v7.json"));
        let mut v = v.migrated();
        assert_eq!((v.version, v.counts.len(), v.v7_water.len()), (8, 5, 0));
        assert_eq!(v.counts.iter().map(|e| e.n).collect::<Vec<_>>(), [50, 1000, 250, 250, 330]);
        assert!(v.counts.iter().all(|e| e.of == crate::counter::WATER));
        let written = serde_json::to_string(&v).unwrap();
        assert_eq!(without_version(&written), without_version(&text), "nada más cambia");
        assert!(!written.contains("water") && !written.contains("\"of\""), "{written}");
        // Otra vez, ya en la v8: igual, y la copia no se toca.
        v.counts.push(crate::counter::Entry {
            of: 7,
            ..v.counts[4].clone()
        });
        save_bytes_atomic(&p, &serde_json::to_vec(&v).unwrap()).unwrap();
        let (again, outcome) = load_store(&p);
        assert_eq!(keep_old_version(&p, &again, &outcome).unwrap(), None);
        assert_eq!(again.migrated(), v);
        assert_eq!(fs::read_to_string(&copy).unwrap(), text);
    }

    /// Los toques van en orden de hora: `counter::today` cuenta con ello.
    #[test]
    fn touches_out_of_order_are_sorted_on_load() {
        let text = |at: [(u8, u32); 3]| {
            let one =
                |(h, n): (u8, u32)| format!(r#"{{"at":{{"year":2026,"month":12,"day":23,"hour":{h},"minute":0,"second":0}},"n":{n}}}"#);
            format!(r#"{{"version":8,"counts":[{}]}}"#, at.map(one).join(","))
        };
        let read = |t: String| parse_json::<Store>(&t).unwrap().migrated().counts;
        let sorted = read(text([(9, 1), (9, 2), (11, 3)]));
        assert_eq!(sorted.iter().map(|e| e.n).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(read(text([(11, 3), (9, 1), (9, 2)])), sorted);
    }

    #[test]
    fn a_v7_cut_in_half_comes_back_with_its_water() {
        let d = TestDir::new("half-v7");
        let p = d.join("data.json");
        let text = v7();
        fs::write(backup_path(&p), &text).unwrap();
        for cut in [1, text.find("\"ml\"").unwrap() + 3, text.len() / 2, text.len() - 1] {
            fs::write(&p, &text[..cut]).unwrap();
            let (v, outcome) = load_store(&p);
            assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
            let copy = keep_old_version(&p, &v, &outcome).unwrap();
            assert_eq!(copy.is_some(), cut == 1, "una sola copia");
            assert_eq!(v.migrated().counts.len(), 5, "cortado en {cut}");
        }
        assert_eq!(fs::read_to_string(d.join("data.v7.json")).unwrap(), text);
    }

    #[test]
    fn a_hand_edited_v7_loses_only_what_is_wrong() {
        let good = r#"{"at":{"year":2026,"month":12,"day":23,"hour":9,"minute":0,"second":0},"ml":250}"#;
        let text = v7().replace(r#""water":["#, &format!(r#""water":[5,{{"ml":3}},{good},null,"#));
        let v = parse_json::<Store>(&text).unwrap().migrated();
        assert_eq!((v.counts.len(), v.todo.tasks.len()), (6, 5));
        assert!(v.counts.iter().any(|e| e.n == 250));
        // Con las dos claves (alguien juntó dos archivos), se unen.
        let two = v7().replace(
            r#""water":["#,
            r#""counts":[{"at":{"year":2026,"month":12,"day":23,"hour":11,"minute":0,"second":0},"n":1,"of":7}],"water":["#,
        );
        let v = parse_json::<Store>(&two).unwrap().migrated();
        assert_eq!((v.counts.len(), v.counts[5].of), (6, 7));
        // Lo que escribe la v8 tampoco se pierde por un número con letras.
        let bad = r#"{"version":8,"counts":[{"n":1},{"at":{"year":2026,"month":12,"day":23,"hour":11,"minute":0,"second":0},"n":2,"of":"café"}]}"#;
        assert!(parse_json::<Store>(bad).unwrap().counts.is_empty());
    }

    #[test]
    fn v5_store_migrates_without_changing_a_task() {
        let v = parse_json::<Store>(V5).unwrap().migrated();
        assert_eq!(v.version, STORE_VERSION);
        // Lo que se guarda es, campo a campo, lo que había.
        assert_eq!(without_version(&serde_json::to_string(&v).unwrap()), without_version(V5));
        let t = &v.todo.tasks[0];
        assert_eq!((t.priority, t.tags.len(), &t.leads), (crate::todo::Priority::None, 0, &None));
    }

    /// Un `data.json` de la v6: lo de la v5 con una tarea a medida, avisos,
    /// prioridad y etiquetas.
    fn v6() -> String {
        let task = r#"{"id":10,"title":"Riego","date":"2026-12-23","time":540,"list":1,"note":"","repeat":"custom","rule":{"every":2,"unit":"week","days":["mon","wed"],"left":7},"leads":[0,1440],"priority":"high","tags":["casa"],"repeat_day":null,"done":false,"done_at":null,"completions":[],"snoozed_until":null,"alerted":null,"created":{"year":2026,"month":12,"day":20,"hour":8,"minute":0,"second":0}},
        {"id":3,"#;
        V5.replace("\"version\":5", "\"version\":6")
            .replace("\"next_id\":9", "\"next_id\":11")
            .replacen("{\"id\":3,", task, 1)
    }

    #[test]
    fn v6_store_migrates_without_changing_anything() {
        let d = TestDir::new("v6");
        let p = d.join("data.json");
        let text = v6();
        fs::write(&p, &text).unwrap();
        let (v, outcome) = load_store(&p);
        assert_eq!(outcome, LoadOutcome::Loaded);
        let copy = keep_old_version(&p, &v, &outcome).unwrap().unwrap();
        assert_eq!(copy, d.join("data.v6.json"));
        let mut v = v.migrated();
        assert_eq!((v.version, v.todo.tasks.len(), v.counts.len()), (STORE_VERSION, 5, 1));
        assert!(v.timer.is_null());
        assert_eq!(without_version(&serde_json::to_string(&v).unwrap()), without_version(&text));
        // Con una cuenta en marcha, solo se añade su clave; la copia sigue
        // siendo lo que había.
        v.timer = serde_json::json!({"countdown": {"ends_at": 1_766_500_000.5}});
        save_bytes_atomic(&p, &serde_json::to_vec(&v).unwrap()).unwrap();
        assert_eq!(load_store(&p), (v, LoadOutcome::Loaded));
        assert_eq!(fs::read_to_string(&copy).unwrap(), text);
    }

    #[test]
    fn a_wrong_timer_costs_nothing_else() {
        for bad in ["null", "5", "\"x\"", "[1,2]", r#"{"pomodoro":{"ends_at":"ayer"}}"#] {
            let text = v6().replace("\"version\":6", &format!("\"version\":7,\"timer\":{bad}"));
            let v = parse_json::<Store>(&text).unwrap().migrated();
            assert_eq!((v.todo.tasks.len(), v.counts.len()), (5, 1), "{bad}");
        }
    }

    #[test]
    fn a_half_written_file_comes_back_from_its_v5_backup() {
        let d = TestDir::new("half");
        let p = d.join("data.json");
        fs::write(&p, V5).unwrap();
        // El primer guardado como v6 deja el v5 en la copia…
        let (v, _) = load_store(&p);
        let whole = serde_json::to_vec(&v.migrated()).unwrap();
        save_bytes_atomic(&p, &whole).unwrap();
        assert_eq!(fs::read_to_string(backup_path(&p)).unwrap(), V5);
        // …y se corta la luz a mitad de cualquier sitio.
        for cut in [1, whole.len() / 3, whole.len() / 2, whole.len() - 1] {
            fs::write(&p, &whole[..cut]).unwrap();
            let (v, outcome) = load_store(&p);
            assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{outcome:?}");
            assert_eq!(v.migrated().todo.tasks.len(), 4, "cortado en {cut}");
        }
        assert_eq!(corrupt_files(&d).len(), 4, "lo cortado se aparta, no se borra");
    }

    #[test]
    fn migrating_keeps_one_copy_that_no_later_save_touches() {
        let d = TestDir::new("keep");
        let p = d.join("data.json");
        let copy = d.join("data.v5.json");
        let start = || {
            let (v, outcome) = load_store(&p);
            (keep_old_version(&p, &v, &outcome).unwrap(), v.migrated())
        };
        fs::write(&p, V5).unwrap();
        let (kept, mut v) = start();
        assert_eq!(kept.as_deref(), Some(copy.as_path()));
        // Dos guardados: la copia de siempre ya es de la nueva; esta, no.
        for page in ["water", "todo"] {
            v.last_page = page.into();
            save_bytes_atomic(&p, &serde_json::to_vec(&v).unwrap()).unwrap();
        }
        assert_ne!(fs::read_to_string(backup_path(&p)).unwrap(), V5);
        assert_eq!(fs::read_to_string(&copy).unwrap(), V5);
        // Ya en la de ahora no se copia nada más.
        assert_eq!(start().0, None);
        // Quien volvió a la v5 y vuelve a subir conserva la primera copia.
        let other = V5.replace("Regar", "Podar");
        fs::write(&p, &other).unwrap();
        assert_eq!(start().0, None);
        assert_eq!(fs::read_to_string(&copy).unwrap(), V5);
        assert_eq!(names(&d), ["data.bak.json", "data.json", "data.v5.json"]);
    }

    #[test]
    fn migrating_copies_what_was_read_and_only_that() {
        let d = TestDir::new("keep-from");
        let p = d.join("data.json");
        let start = || {
            let (v, outcome) = load_store(&p);
            keep_old_version(&p, &v, &outcome).unwrap()
        };
        // Sin archivo, o de una versión más nueva: nada.
        assert_eq!(start(), None);
        fs::write(&p, format!(r#"{{"version":{}}}"#, STORE_VERSION + 1)).unwrap();
        assert_eq!(start(), None);
        assert_eq!(names(&d), ["data.json"]);
        // Estropeado y salvado de la copia: se guarda la copia, que es la v5.
        fs::write(&p, &V5[..200]).unwrap();
        fs::write(backup_path(&p), V5).unwrap();
        let copy = start().unwrap();
        assert_eq!(fs::read_to_string(copy).unwrap(), V5);
    }

    #[test]
    fn a_newer_file_is_read_or_left_but_never_written_over() {
        let d = TestDir::new("newer");
        let p = d.join("data.json");
        // La siguiente cambia lo que quiera: lo que se entiende, se lee. Su
        // número sale de `STORE_VERSION`: escrito a mano, dejaría de ser más
        // nuevo al subir el esquema.
        let next = STORE_VERSION + 1;
        let known = V5
            .replace("\"version\":5", &format!("\"version\":{next}"))
            .replace("weekdays", "lunar");
        fs::write(&p, &known).unwrap();
        let (v, outcome) = load_store(&p);
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert!(v.from_a_newer_version());
        assert_eq!(v.migrated().todo.tasks.len(), 4);
        // Y si no se entiende nada, el archivo sigue en su sitio, aunque
        // haya una copia de una versión que sí.
        fs::write(backup_path(&p), V5).unwrap();
        for text in [
            format!(r#"{{"version":{next},"counts":{{"0":[1]}}}}"#),
            format!(r#"{{"version":{next},"todo":{{"tasks":{{"1":{{"title":"Futura"}}}}}}}}"#),
            r#"{"version":99,"todo":5}"#.to_string(),
        ] {
            fs::write(&p, &text).unwrap();
            let (v, outcome) = load_store(&p);
            assert!(matches!(outcome, LoadOutcome::Newer(_)) && !outcome.writable(), "{outcome:?}");
            assert_eq!(keep_old_version(&p, &v, &outcome).unwrap(), None);
            assert_eq!(v, Store::default());
            assert_eq!(fs::read_to_string(&p).unwrap(), text);
        }
        assert!(corrupt_files(&d).is_empty());
        // Lo mismo en una versión de aquí sí está estropeado.
        fs::write(&p, r#"{"version":6,"todo":{"tasks":{"1":{"title":"a"}}}}"#).unwrap();
        let (v, outcome) = load_store(&p);
        assert!(matches!(outcome, LoadOutcome::Recovered(_)));
        assert_eq!(v.todo.tasks.len(), 4, "de la copia");
    }

    #[test]
    fn a_wrong_value_outside_the_tasks_does_not_cost_them() {
        let text = V5
            .replace("\"version\":5", "\"version\":\"cinco\"")
            .replace("\"last_page\":\"todo\"", "\"last_page\":4")
            .replace("\"ml\":250", "\"ml\":\"mucha\"");
        let v = parse_json::<Store>(&text).unwrap().migrated();
        assert_eq!((v.version, v.todo.tasks.len(), v.counts.len()), (STORE_VERSION, 4, 0));
    }

    #[test]
    fn water_that_is_not_a_list_sets_the_file_aside() {
        let d = TestDir::new("water-shape");
        let p = d.join("data.json");
        let list = &V5[V5.find("\"water\":[").unwrap()..V5.find(",\"todo\"").unwrap()];
        for bad in ["\"water\":{\"0\":250}", "\"water\":null", "\"water\":\"250 ml\""] {
            let text = V5.replace(list, bad);
            fs::write(&p, &text).unwrap();
            let before = corrupt_files(&d).len();
            let (v, outcome) = load_store(&p);
            assert!(matches!(outcome, LoadOutcome::Recovered(_)), "{bad}: {outcome:?}");
            assert_eq!(v, Store::default());
            // Nada se pierde: el archivo queda entero al lado.
            let aside = corrupt_files(&d);
            assert_eq!(aside.len(), before + 1);
            assert!(aside.iter().any(|a| fs::read_to_string(a).unwrap() == text));
        }
        // Lo mismo con los toques de ahora.
        fs::write(&p, r#"{"version":8,"counts":{"0":250}}"#).unwrap();
        assert!(matches!(load_store(&p).1, LoadOutcome::Recovered(_)));
        // Sin la clave, como en la v1, no hay agua y ya está.
        let v = parse_json::<Store>(&V5.replace(&format!("{list},"), "")).unwrap();
        assert_eq!((v.v7_water.len(), v.todo.tasks.len()), (0, 4));
    }

    /// Con `NOTCHI_DATA_COPY` apuntando a la copia de un `data.json` de
    /// verdad: migrar no cambia ni una tarea. No imprime su contenido.
    #[test]
    #[ignore = "necesita la copia de un data.json en NOTCHI_DATA_COPY"]
    fn a_real_copy_migrates_whole() {
        let path = std::env::var_os("NOTCHI_DATA_COPY").expect("NOTCHI_DATA_COPY");
        let text = fs::read_to_string(path).unwrap();
        let v = parse_json::<Store>(&text).unwrap();
        let sips = v.v7_water.len() + v.counts.len();
        println!(
            "v{}: {} tareas, {} listas, {sips} toques",
            v.version,
            v.todo.tasks.len(),
            v.todo.lists.len()
        );
        let (was, now) = (
            without_version(&text),
            without_version(&serde_json::to_string(&v.migrated()).unwrap()),
        );
        assert!(was["todo"]["tasks"] == now["todo"]["tasks"], "las tareas cambian");
        assert!(was["todo"]["lists"] == now["todo"]["lists"], "las listas cambian");
        assert!(was["counts"] == now["counts"], "el agua cambia");
    }

    #[test]
    fn todo_round_trips() {
        use crate::datetime::{Date, LocalDateTime};
        let dir = TestDir::new("todo");
        let p = dir.join("data.json");
        let now = LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 30,
            second: 0,
        };
        let mut s = Store::default();
        let a = s.todo.add("Dentist", Some(Date::of(&now)), now).unwrap();
        s.todo.set_time(a, Some(555));
        s.todo.set_note(a, "bring the card");
        s.todo.add("Someday", None, now).unwrap();
        save_json_atomic(&p, &s).unwrap();
        let (back, _): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(back, s);
        let text = fs::read_to_string(&p).unwrap();
        assert!(text.contains("\"2026-10-28\"") && text.contains("\"violet\""), "{text}");
    }

    #[test]
    fn water_round_trips() {
        let dir = TestDir::new("water");
        let p = dir.join("data.json");
        let at = crate::datetime::LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 30,
            second: 0,
        };
        let s = Store {
            counts: [(250, 0), (3, 7)].map(|(n, of)| crate::counter::Entry { at, n, of }).into(),
            ..Default::default()
        };
        save_json_atomic(&p, &s).unwrap();
        let (back, _): (Store, LoadOutcome) = load_json(&p);
        assert_eq!(back, s);
    }
}
