//! El aspecto de Rusty Files mientras Notchi corre (D383): dónde está su
//! `look.json`, leerlo y recordar lo último que valió. Qué se hace con ello lo
//! decide `notchi_core::rusty_look`.
//!
//! Solo como complemento; suelto no hay ruta y no se lee nada. Todo pasa en el
//! hilo de UI.

use notchi_core::rusty_look::{look_path, LastLook, RustyLook, LOOK_VAR};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;

thread_local! {
    static LAST: RefCell<LastLook> = RefCell::default();
    /// El `look.json` de un test, solo en su hilo.
    #[cfg(test)]
    static PINNED: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Pone el `look.json` que se lee en este hilo.
#[cfg(test)]
pub fn pin(path: Option<PathBuf>) {
    LAST.take();
    notchi_core::addon::set_look_known(false);
    PINNED.set(path);
}

/// Dónde está el `look.json`, si Notchi corre como complemento.
fn path() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(p) = PINNED.with_borrow(Clone::clone) {
        return Some(p);
    }
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| look_path(crate::addon::layout(), std::env::var_os(LOOK_VAR).as_deref(), drive_here))
        .clone()
}

/// Si la unidad de esa letra es de este PC. Preguntarlo no toca la red; leer
/// un archivo en una de red pararía el hilo de UI si el otro equipo no
/// contesta.
fn drive_here(letter: char) -> bool {
    let root = HSTRING::from(format!("{letter}:\\"));
    // SAFETY: una cadena terminada en nulo que vive más que la llamada.
    let kind = unsafe { GetDriveTypeW(&root) };
    // 0 es desconocida, 1 que no hay ninguna y 4 (`DRIVE_REMOTE`), de red.
    !matches!(kind, 0 | 1 | 4)
}

/// La carpeta que hay que vigilar.
pub fn folder() -> Option<PathBuf> {
    path()?.parent().map(Path::to_path_buf)
}

/// Vuelve a leer el `look.json`. Dice si cambió algo de lo que vale.
pub fn reread() -> bool {
    let Some(path) = path() else { return false };
    // Rust abre dejando leer, escribir y borrar: Rusty Files puede poner el
    // nuevo encima mientras tanto.
    let read = std::fs::File::open(path).ok().map(RustyLook::read);
    if let Some(Err(why)) = &read {
        pwarn!("look: Rusty Files' look.json not used ({why:?})");
    }
    LAST.with_borrow_mut(|last| {
        let changed = last.take(read);
        notchi_core::addon::set_look_known(last.look().is_some());
        changed
    })
}

/// Lo que dice el `look.json`, o `None` si no hay uno que valga.
pub fn with_look<R>(f: impl FnOnce(Option<&RustyLook>) -> R) -> R {
    LAST.with_borrow(|last| f(last.look()))
}

/// Hay un `look.json`, pero de una versión que no se conoce.
pub fn unknown() -> bool {
    LAST.with_borrow(LastLook::unknown)
}

/// Si Rusty Files va en oscuro, si lo dice su `look.json`.
pub fn dark() -> Option<bool> {
    with_look(|l| l.map(|l| l.theme.is_dark()))
}

/// La etiqueta del idioma que usa, si lo dice su `look.json`.
pub fn lang() -> Option<String> {
    with_look(|l| l.and_then(|l| l.language.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const DARK: &[u8] = include_bytes!("../../core/tests/look/dark-glass.json");
    const LIGHT: &[u8] = include_bytes!("../../core/tests/look/light-mica.json");
    const VERSION_2: &[u8] = include_bytes!("../../core/tests/look/version-2.json");

    fn folder_of(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notchi-rusty-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let tmp = dir.join("look.json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, dir.join("look.json"))
    }

    #[test]
    fn alone_there_is_nothing_to_read() {
        assert_eq!(folder(), None, "los tests corren sueltos");
        assert!(!reread() && dark().is_none() && lang().is_none() && !unknown());
    }

    #[test]
    fn the_drive_of_windows_is_here_and_one_that_is_not_there_is_not() {
        let windows = std::env::var("SystemDrive").unwrap();
        assert!(drive_here(windows.chars().next().unwrap()));
        assert!(!drive_here('?'));
    }

    #[test]
    fn the_file_is_read_again_and_a_broken_one_leaves_the_last() {
        let dir = folder_of("again");
        pin(Some(dir.join("look.json")));
        assert_eq!(folder().as_deref(), Some(dir.as_path()));
        assert!(!reread(), "aún no está");
        write(&dir, DARK).unwrap();
        assert!(reread() && !reread());
        assert_eq!((dark(), lang()), (Some(true), Some("es-ES".to_string())));
        write(&dir, &DARK[..40]).unwrap();
        assert!(!reread());
        std::fs::remove_file(dir.join("look.json")).unwrap();
        assert!(!reread());
        assert_eq!(dark(), Some(true), "borrado o a medias, lo último");
        write(&dir, LIGHT).unwrap();
        assert!(reread());
        assert_eq!(dark(), Some(false));
        write(&dir, VERSION_2).unwrap();
        assert!(reread() && unknown() && dark().is_none());
        pin(None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reading_does_not_get_in_the_way_of_rusty_files() {
        let dir = folder_of("race");
        write(&dir, DARK).unwrap();
        pin(Some(dir.join("look.json")));
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let failed = (0..300)
                    .filter(|i| write(&dir, if i % 2 == 0 { DARK } else { LIGHT }).is_err())
                    .count();
                done.store(true, Ordering::Relaxed);
                failed
            });
            let mut reads = 0;
            while !done.load(Ordering::Relaxed) {
                reread();
                assert!(!unknown());
                reads += 1;
            }
            assert_eq!(writer.join().unwrap(), 0, "ningún cambio de nombre falla");
            assert!(reads > 0);
        });
        pin(None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
