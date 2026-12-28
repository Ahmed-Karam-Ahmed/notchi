//! Notchi como complemento de Rusty Files (spec
//! `superpowers/specs/2026-12-21-rustyfiles-portapapeles-design.md`, D141).
//!
//! Rusty Files instala cada versión de un complemento en
//! `<raíz>\<versión>\<id>.exe` y anota la que vale en `<raíz>\installed.json`.
//! Aquí se decide, sin tocar el disco, cómo está colocado este exe, adónde
//! apunta el arranque con Windows y qué hace una segunda instancia.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// El exe que Rusty Files busca en el zip: `<id>.exe`.
pub const EXE_NAME: &str = "notchi.exe";
/// El lanzador estable al que apunta la clave Run en modo complemento.
pub const LAUNCHER_NAME: &str = "notchi-start.exe";
/// El archivo de Rusty Files que nombra la versión instalada.
pub const INSTALLED_FILE: &str = "installed.json";

/// Lo que dice `installed.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    pub exe: String,
}

/// Lee `installed.json` con las mismas comprobaciones que Rusty Files: una
/// versión de letras, números, `.`, `-` o `_`, y un exe sin carpetas.
pub fn parse_installed(text: &str) -> Option<Installed> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let version = v.get("version")?.as_str()?.to_string();
    let exe = v.get("exe")?.as_str()?.to_string();
    (valid_version(&version) && !exe.is_empty() && !exe.contains(['/', '\\', ':'])).then_some(Installed { version, exe })
}

/// La misma comprobación que `valid_version` de Rusty Files.
fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && v.split('.').all(|part| !part.is_empty())
}

/// Si el nombre de archivo de `p` es `name`, sin distinguir mayúsculas.
fn named(p: &Path, name: &str) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
}

/// Dónde está este exe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Un Notchi suelto (instalador, compilación de desarrollo).
    Standalone,
    /// La versión `version` instalada por Rusty Files en `root`.
    Addon { root: PathBuf, version: String },
    /// El lanzador de `root`; `target` es el exe de la versión instalada, si
    /// `installed.json` nombra una.
    Launcher { root: PathBuf, target: Option<PathBuf> },
}

impl Layout {
    /// Decide la colocación de `exe`. `read` da el texto de un archivo (el
    /// `installed.json` que toque), o `None` si no se puede leer.
    pub fn detect(exe: &Path, read: impl Fn(&Path) -> Option<String>) -> Layout {
        let Some(dir) = exe.parent() else { return Layout::Standalone };
        if named(exe, LAUNCHER_NAME) {
            let target = read(&dir.join(INSTALLED_FILE))
                .and_then(|t| parse_installed(&t))
                .map(|i| dir.join(&i.version).join(&i.exe));
            return Layout::Launcher {
                root: dir.to_path_buf(),
                target,
            };
        }
        if !named(exe, EXE_NAME) {
            return Layout::Standalone;
        }
        let (Some(root), Some(version)) = (dir.parent(), dir.file_name().map(|n| n.to_string_lossy().into_owned())) else {
            return Layout::Standalone;
        };
        match read(&root.join(INSTALLED_FILE)).and_then(|t| parse_installed(&t)) {
            Some(_) if valid_version(&version) => Layout::Addon {
                root: root.to_path_buf(),
                version,
            },
            _ => Layout::Standalone,
        }
    }

    /// Si Notchi corre como complemento (o su lanzador).
    pub fn is_addon(&self) -> bool {
        !matches!(self, Layout::Standalone)
    }

    /// Adónde debe apuntar la clave Run: al lanzador en modo complemento, al
    /// propio exe si no.
    pub fn run_target(&self, exe: &Path) -> PathBuf {
        match self {
            Layout::Standalone => exe.to_path_buf(),
            Layout::Addon { root, .. } | Layout::Launcher { root, .. } => root.join(LAUNCHER_NAME),
        }
    }
}

/// Si este proceso corre como complemento de Rusty Files. Hay ajustes que solo
/// entonces hacen algo o valen otra cosa de serie (D388).
static RUNNING: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Lo de un hilo en concreto, solo para los tests ([`scoped`]).
    static OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
    /// Lo de [`look_known`]. Es del hilo de UI, que lee el archivo y es el
    /// único que mira los ajustes.
    static LOOK_KNOWN: Cell<bool> = const { Cell::new(false) };
}

/// Si hay un `look.json` de Rusty Files que se entiende. Sin él (1.3.3 y
/// anteriores) no se sabe su letra ni su tamaño, y esas partes no se ven (D482).
pub fn look_known() -> bool {
    LOOK_KNOWN.get()
}

/// Lo dice la app cada vez que lo lee.
pub fn set_look_known(known: bool) {
    LOOK_KNOWN.set(known);
}

/// Si Notchi corre como complemento de Rusty Files.
pub fn running() -> bool {
    OVERRIDE.with(Cell::get).unwrap_or_else(|| RUNNING.load(Ordering::Relaxed))
}

/// Lo dice la app al arrancar, antes de leer los ajustes.
pub fn set_running(on: bool) {
    RUNNING.store(on, Ordering::Relaxed);
}

/// Lo cambia solo en este hilo mientras viva lo que devuelve.
pub fn scoped(on: bool) -> Scoped {
    Scoped::new(&OVERRIDE, on)
}

/// Devuelve el hilo a lo de antes al soltarse.
pub type Scoped = crate::scoped::Scoped<bool>;

/// La marca del arranque con Windows en la clave Run: así la bienvenida sabe
/// que no lo abrió el usuario (D182). Las versiones de antes la ignoran.
pub const STARTUP_ARG: &str = "--startup";

/// El valor de la clave Run para un exe: la ruta entre comillas y la marca.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\" {STARTUP_ARG}", exe.display())
}

/// La ruta de un valor de la clave Run (con o sin comillas, sin argumentos).
pub fn run_value_path(value: &str) -> Option<PathBuf> {
    let v = value.trim();
    let path = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => v.split(' ').next()?,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Si hay que reescribir el valor Run, que está encendido con `current`.
/// En modo complemento, siempre que no apunte a `wanted`; si no, solo si
/// apunta a un exe que ya no existe (una compilación de desarrollo no se
/// apropia del arranque del Notchi instalado). Y siempre que sea el nuestro y
/// le falte la marca (lo escribió una versión anterior a la D182).
pub fn should_rewrite_run(current: &str, wanted: &Path, addon: bool, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(path) = run_value_path(current) else { return true };
    if path.to_string_lossy().eq_ignore_ascii_case(&wanted.to_string_lossy()) {
        return !current.to_ascii_lowercase().contains(STARTUP_ARG);
    }
    addon || !exists(&path)
}

/// Una versión `X.Y.Z[-algo]` en un número comparable: las tres primeras
/// partes numéricas (como `newer` de Rusty Files), 10 bits cada una.
pub fn pack_version(v: &str) -> u32 {
    let mut parts = v
        .trim()
        .trim_start_matches('v')
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse::<u32>().unwrap_or(0).min(1023));
    let mut next = || parts.next().unwrap_or(0);
    let (a, b, c) = (next(), next(), next());
    (a << 20) | (b << 10) | c
}

/// Lo que pide una segunda instancia a la que está en marcha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    /// Sin argumentos (el botón Abrir de Rusty Files).
    Open = 1,
    /// `--settings`.
    Settings = 2,
    /// `--quit`.
    Quit = 3,
    /// `--uninstall`: antes de que se borre su carpeta, deshace lo que dejó
    /// fuera de ella (el valor de la clave Run) y cierra la que corre (D151).
    Uninstall = 4,
}

impl Remote {
    /// La orden que piden los argumentos.
    /// Mira todos los argumentos: Rusty Files pone delante `--theme` y
    /// `--lang` (D149).
    pub fn from_args(args: &[String]) -> Remote {
        if args.iter().any(|a| a == "--uninstall") {
            Remote::Uninstall
        } else if args.iter().any(|a| a == "--quit") {
            Remote::Quit
        } else if args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")) {
            Remote::Settings
        } else {
            Remote::Open
        }
    }

    pub fn from_code(code: usize) -> Option<Remote> {
        [Remote::Open, Remote::Settings, Remote::Quit, Remote::Uninstall]
            .into_iter()
            .find(|r| *r as usize == code)
    }
}

/// `--settings=<sección>`: el nombre de la sección pedida, si hay uno.
pub fn settings_request(args: &[String]) -> Option<&str> {
    args.iter()
        .find_map(|a| a.strip_prefix("--settings="))
        .map(str::trim)
        .filter(|k| !k.is_empty())
}

/// La orden que sigue a `Remote::Settings` cuando se pidió una sección: su
/// código va en los 8 bits bajos de `wParam` y la sección (su índice en
/// `Section::ALL` más uno) en los de encima. Va aparte para que una versión
/// anterior, que no la conoce, abra Ajustes con la primera y no haga nada
/// con esta (D166).
pub const SECTION_CODE: usize = 5;

/// El `wParam` de la orden de ir a la sección `key`; `None` si no existe.
pub fn section_code(key: &str) -> Option<usize> {
    let s = crate::settings_schema::Section::from_key(key)?;
    let i = crate::settings_schema::Section::ALL.iter().position(|x| *x == s)?;
    Some(SECTION_CODE | ((i + 1) << 8))
}

/// La sección de un `wParam` de [`section_code`]; `None` si es otra orden.
pub fn section_from_code(code: usize) -> Option<crate::settings_schema::Section> {
    if code & 0xff != SECTION_CODE {
        return None;
    }
    let i = (code >> 8).checked_sub(1)?;
    crate::settings_schema::Section::ALL.get(i).copied()
}

/// Lo que hace la instancia en marcha con una orden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Abrir Ajustes (o traerla al frente).
    OpenSettings,
    /// Guardar y salir.
    Quit,
}

/// Qué hacer con `remote` llegada de una instancia de versión `sender` (en
/// `pack_version`) cuando esta es `mine`. Abrir con una versión más nueva es
/// un relevo: la vieja sale para que arranque la nueva.
pub fn reply(remote: Remote, sender: u32, mine: u32) -> Reply {
    match remote {
        Remote::Open if sender > mine => Reply::Quit,
        Remote::Open | Remote::Settings => Reply::OpenSettings,
        Remote::Quit | Remote::Uninstall => Reply::Quit,
    }
}

/// Si el valor de la clave Run apunta dentro de `root`, la carpeta del
/// complemento que se va a borrar (D151): solo ese se quita al desinstalar,
/// nunca el de un Notchi instalado aparte.
pub fn run_value_inside(value: &str, root: &Path) -> bool {
    let Some(path) = run_value_path(value) else { return false };
    let p = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let mut r = root.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    if !r.ends_with('\\') {
        r.push('\\');
    }
    p.starts_with(&r)
}

/// Lo más que se lee del `settings.toml` de Rusty Files, que ocupa unos KB.
pub const SETTINGS_MAX: usize = 1 << 20;

/// Lo que hay en `r`, sin leer más que un byte por encima de `max`: así se
/// nota que se pasa. `None` si no se puede leer.
pub(crate) fn read_up_to(r: impl std::io::Read, max: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    r.take(max as u64 + 1).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// El texto del `settings.toml` de Rusty Files, con BOM o sin él. Uno de más
/// de [`SETTINGS_MAX`] no es suyo y cuenta como si no estuviera.
pub fn settings_text(r: impl std::io::Read) -> Option<String> {
    let bytes = read_up_to(r, SETTINGS_MAX)?;
    if bytes.len() > SETTINGS_MAX {
        return None;
    }
    crate::rusty_skin::toml_text(&bytes)
}

/// El valor de `key` en el `settings.toml` de Rusty Files, sin comillas
/// (dobles o simples) ni comentario final: solo el principio del archivo,
/// antes de la primera tabla, donde guarda `language` y `theme` (D147, D149).
pub fn rusty_files_value<'a>(toml: &'a str, key: &str) -> Option<&'a str> {
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            return None;
        }
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        // Entre comillas, hasta la que cierra: un color lleva su `#` dentro.
        let value = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next(),
            _ => value.split('#').next(),
        };
        return value.map(str::trim);
    }
    None
}

/// El valor de `--name x` (o `--name=x`) en los argumentos con que Rusty
/// Files abre un complemento: `--theme system|light|dark|black` y
/// `--lang system|en|tr|es-ES|…` (D149).
pub fn launch_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().map(String::as_str).filter(|v| !v.starts_with("--"));
        }
        if let Some(v) = a.strip_prefix(name).and_then(|r| r.strip_prefix('=')) {
            return Some(v);
        }
    }
    None
}

/// Lo que fija Rusty Files en un ajuste: `None` si sigue al sistema.
pub fn fixed(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("system"))
}

/// Si un tema de Rusty Files es oscuro: `dark` y `black` sí, `light` no;
/// otro (o `system`), lo que diga Windows (D149).
pub fn theme_is_dark(theme: &str) -> Option<bool> {
    match theme.to_ascii_lowercase().as_str() {
        "dark" | "black" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

/// Qué escribir en la clave Run al arrancar (D510). Suelto, el primer
/// arranque pone lo de los ajustes (encendido de serie, D40). Como complemento
/// de Rusty Files nunca: su autor no admite complementos que se pongan a
/// arrancar con Windows sin preguntar; se pregunta en el notch.
pub fn autostart_at_start(first_run: bool, addon: bool, wanted: bool) -> Option<bool> {
    (!addon && first_run).then_some(wanted)
}

/// Si hay que preguntar "¿Iniciar Notchi con Windows?" (D510): como
/// complemento, si el usuario aún no contestó y no arranca ya con Windows.
pub fn should_ask_autostart(addon: bool, asked: bool, enabled: bool) -> bool {
    addon && !asked && !enabled
}

/// "Iniciar con Windows" tras un cambio en la ventana, que enseña lo que dice
/// la clave Run (`shown`) y devuelve `edited`; `saved` es lo guardado. Da el
/// ajuste que queda y la orden para la clave, si el usuario tocó el
/// interruptor. Se compara con lo enseñado, no con lo guardado: en un
/// complemento recién instalado no coinciden (D182).
pub fn autostart_edit(shown: bool, edited: bool, saved: bool) -> (bool, Option<bool>) {
    if edited == shown {
        (saved, None)
    } else {
        (edited, Some(edited))
    }
}

/// La clave Run de Windows, o una de mentira en los tests.
pub trait RunKey {
    type Error;
    /// La abre para escribir; `false`, no existe. Nunca la crea.
    fn open(&mut self) -> Result<bool, Self::Error>;
    fn create(&mut self) -> Result<(), Self::Error>;
    /// Pone el valor `Notchi` en la clave ya abierta.
    fn put(&mut self) -> Result<(), Self::Error>;
    /// Quita el valor `Notchi`, si está.
    fn remove(&mut self) -> Result<(), Self::Error>;
    /// Si el valor está, leído de nuevo.
    fn is_on(&self) -> bool;
}

/// Cómo quedó el arranque con Windows tras [`apply_autostart`].
#[derive(Debug)]
pub struct Applied<E> {
    pub on: bool,
    /// Se pidió un cambio y no quedó hecho (D450).
    pub refused: bool,
    pub error: Option<E>,
}

/// Enciende o apaga. La clave que falta (un Windows recién instalado o un
/// limpiador) se crea solo para encender: sin ella ya está apagado.
pub fn write_autostart<K: RunKey>(key: &mut K, on: bool) -> Result<(), K::Error> {
    if !key.open()? {
        if !on {
            return Ok(());
        }
        key.create()?;
    }
    if on {
        key.put()
    } else {
        key.remove()
    }
}

/// Hace lo pedido, si se pide algo, y lee cómo está de verdad. Decide lo
/// leído y no el error: un antivirus puede deshacerlo sin dar ninguno.
pub fn apply_autostart<K: RunKey>(key: &mut K, asked: Option<bool>) -> Applied<K::Error> {
    let error = asked.and_then(|on| write_autostart(key, on).err());
    let on = key.is_on();
    Applied {
        on,
        refused: asked.is_some_and(|a| a != on),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(files: &'static [(&'static str, &'static str)]) -> impl Fn(&Path) -> Option<String> {
        move |p: &Path| files.iter().find(|(n, _)| Path::new(n) == p).map(|(_, t)| t.to_string())
    }

    const ROOT: &str = r"C:\u\AppData\Local\rustyfiles-addons\notchi";

    #[test]
    fn running_as_an_addon_is_told_once_and_scoped_in_tests() {
        assert!(!running(), "suelto mientras nadie diga otra cosa");
        {
            let _addon = scoped(true);
            assert!(running());
            let _alone = scoped(false);
            assert!(!running());
        }
        assert!(!running());
    }

    #[test]
    fn a_rustyfiles_value_is_read_as_toml_writes_it() {
        let v = |line: &str| rusty_files_value(line, "language").map(str::to_string);
        for line in [
            "language = \"es-ES\"",
            "language = 'es-ES'",
            "language='es-ES'\r\n",
            "language = \"es-ES\" # el mío",
            "language = 'es-ES'# \"otro\"",
            "language = \" es-ES \"",
        ] {
            assert_eq!(v(line).as_deref(), Some("es-ES"), "{line}");
        }
        assert_eq!(v("language = \"system\" # x").as_deref(), Some("system"));
        assert_eq!(v("language = \"\" # x").as_deref(), Some(""));
        // La almohadilla de un color va dentro de las comillas.
        assert_eq!(
            rusty_files_value("accent_color = \"#F7630C\" # naranja", "accent_color"),
            Some("#F7630C")
        );
        assert_eq!(rusty_files_value("hg_frost = 40 # poco", "hg_frost"), Some("40"));
    }

    #[test]
    fn the_rustyfiles_settings_are_read_with_a_bom_and_a_limit() {
        let read = |b: &[u8]| settings_text(b);
        let bom = read(b"\xEF\xBB\xBFlanguage = \"es-ES\"\n").unwrap();
        assert_eq!(rusty_files_value(&bom, "language"), Some("es-ES"), "en la primera línea");
        assert_eq!(read(b"").as_deref(), Some(""));
        assert_eq!(read(&[0xC3, 0x28]), None);
        let mut big = b"language = \"es-ES\"\n".to_vec();
        big.resize(SETTINGS_MAX, b'#');
        assert!(read(&big).is_some(), "justo en el tope");
        big.push(b'#');
        assert_eq!(read(&big), None, "uno más se ignora entero");
        // Uno sin fin no se lee hasta el final.
        assert_eq!(settings_text(std::io::repeat(b'#')), None);
    }

    #[test]
    fn rustyfiles_hands_its_look_and_language() {
        let toml = "theme = \"black\"\nlanguage = \"es-ES\"\n[columns]\ntheme = \"light\"\n";
        assert_eq!(rusty_files_value(toml, "theme"), Some("black"));
        assert_eq!(rusty_files_value(toml, "language"), Some("es-ES"));
        assert_eq!(rusty_files_value("[a]\ntheme = \"dark\"", "theme"), None, "dentro de una tabla no");
        assert_eq!(rusty_files_value("theme_folder = \"x\"\n", "theme"), None);
        let args: Vec<String> = ["--theme", "dark", "--lang", "es-ES"].iter().map(|s| s.to_string()).collect();
        assert_eq!(launch_value(&args, "--theme"), Some("dark"));
        assert_eq!(launch_value(&args, "--lang"), Some("es-ES"));
        assert_eq!(launch_value(&["--lang=en".to_string()], "--lang"), Some("en"));
        assert_eq!(launch_value(&["--lang".to_string(), "--settings".to_string()], "--lang"), None);
        assert_eq!(fixed(Some("system")), None);
        assert_eq!(fixed(Some("")), None);
        assert_eq!(fixed(Some("tr")), Some("tr"));
        assert_eq!(theme_is_dark("black"), Some(true));
        assert_eq!(theme_is_dark("Light"), Some(false));
        assert_eq!(theme_is_dark("system"), None);
    }

    #[test]
    fn the_portable_and_test_copies_of_rustyfiles_count_too() {
        // Con `RUSTYFILES_CONFIG_DIR` o la copia portátil, Rusty Files instala
        // en `<datos>\addons\notchi` (comprobado con su instalador, D151).
        let root = r"C:\p\cfg\addons\notchi";
        let files: &'static [(&'static str, &'static str)] = &[(
            r"C:\p\cfg\addons\notchi\installed.json",
            r#"{"version":"0.2.0","exe":"notchi.exe"}"#,
        )];
        let got = Layout::detect(&Path::new(root).join(r"0.2.0\notchi.exe"), reader(files));
        assert_eq!(
            got,
            Layout::Addon {
                root: PathBuf::from(root),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn uninstall_removes_only_a_run_value_inside_the_add_on() {
        let root = Path::new(ROOT);
        assert!(run_value_inside(&format!("\"{ROOT}\\notchi-start.exe\""), root));
        assert!(run_value_inside(&format!("\"{}\\0.2.0\\notchi.exe\"", ROOT.to_uppercase()), root));
        assert!(
            !run_value_inside(r#""C:\u\AppData\Local\Programs\Notchi\notchi.exe""#, root),
            "otro Notchi"
        );
        assert!(
            !run_value_inside(&format!("\"{ROOT}-otro\\notchi.exe\""), root),
            "carpeta de nombre más largo"
        );
        assert!(!run_value_inside("", root));
        assert_eq!(Remote::from_args(&["--uninstall".to_string()]), Remote::Uninstall);
        assert_eq!(reply(Remote::Uninstall, 0, 0), Reply::Quit);
        assert_eq!(Remote::from_code(4), Some(Remote::Uninstall));
    }

    #[test]
    fn the_order_is_found_after_rustyfiles_arguments() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&["--theme", "dark", "--lang", "en"])), Remote::Open);
        assert_eq!(
            Remote::from_args(&a(&["--theme", "dark", "--lang", "en", "--settings"])),
            Remote::Settings
        );
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
    }

    #[test]
    fn touching_the_switch_always_reaches_the_run_key() {
        // Complemento recién instalado: guardado sí, sin clave Run. Encender
        // no cambia lo guardado, pero hay que escribir la clave (D182).
        assert_eq!(autostart_edit(false, true, true), (true, Some(true)));
        assert_eq!(autostart_edit(true, false, false), (false, Some(false)));
        // Coinciden: como siempre.
        assert_eq!(autostart_edit(false, true, false), (true, Some(true)));
        assert_eq!(autostart_edit(true, false, true), (false, Some(false)));
        // Sin tocarlo, ni orden ni cambio, coincidan o no.
        for shown in [false, true] {
            for saved in [false, true] {
                assert_eq!(autostart_edit(shown, shown, saved), (saved, None));
            }
        }
    }

    /// Una clave Run de mentira.
    #[derive(Default)]
    struct FakeRun {
        exists: bool,
        value: bool,
        /// Windows no deja ni abrirla para escribir ni crearla.
        denied: bool,
        /// Un antivirus deshace lo escrito sin dar error.
        undone: bool,
        created: u32,
    }

    impl RunKey for FakeRun {
        type Error = &'static str;
        fn open(&mut self) -> Result<bool, Self::Error> {
            match (self.exists, self.denied) {
                (true, true) => Err("denegado"),
                (exists, _) => Ok(exists),
            }
        }
        fn create(&mut self) -> Result<(), Self::Error> {
            if self.denied {
                return Err("denegado");
            }
            self.created += 1;
            self.exists = true;
            Ok(())
        }
        fn put(&mut self) -> Result<(), Self::Error> {
            assert!(self.exists);
            self.value |= !self.undone;
            Ok(())
        }
        fn remove(&mut self) -> Result<(), Self::Error> {
            assert!(self.exists);
            self.value &= self.undone;
            Ok(())
        }
        fn is_on(&self) -> bool {
            self.exists && self.value
        }
    }

    #[test]
    fn a_missing_run_key_is_created_only_to_turn_it_on() {
        let mut key = FakeRun::default();
        // Leer y apagar no la crean, y apagar lo que no está no es un fallo.
        for asked in [None, Some(false)] {
            let done = apply_autostart(&mut key, asked);
            assert!(!done.on && !done.refused && done.error.is_none(), "{asked:?}");
            assert_eq!(key.created, 0, "{asked:?}");
        }
        let done = apply_autostart(&mut key, Some(true));
        assert!(done.on && !done.refused && done.error.is_none());
        assert_eq!(key.created, 1);
        // Ya está: ni leer, ni apagar, ni encender la crean otra vez.
        assert!(apply_autostart(&mut key, None).on);
        assert!(!apply_autostart(&mut key, Some(false)).on);
        assert!(apply_autostart(&mut key, Some(true)).on);
        assert_eq!(key.created, 1);
    }

    #[test]
    fn what_windows_does_not_allow_is_refused_and_the_real_state_stays() {
        for (exists, value) in [(false, false), (true, false), (true, true)] {
            let mut key = FakeRun {
                exists,
                value,
                denied: true,
                ..Default::default()
            };
            let done = apply_autostart(&mut key, Some(!value));
            assert_eq!((done.on, done.refused, done.error), (value, true, Some("denegado")));
            // Sin pedir nada, o pidiendo lo que ya hay, no hay de qué avisar.
            assert!(!apply_autostart(&mut key, None).refused);
            assert!(!apply_autostart(&mut key, Some(value)).refused);
        }
        // Sin error, pero no quedó: también.
        for value in [false, true] {
            let mut key = FakeRun {
                exists: true,
                value,
                undone: true,
                ..Default::default()
            };
            let done = apply_autostart(&mut key, Some(!value));
            assert_eq!((done.on, done.refused, done.error), (value, true, None));
        }
    }

    #[test]
    fn as_an_add_on_it_never_starts_with_windows_unasked() {
        assert_eq!(
            autostart_at_start(true, false, true),
            Some(true),
            "suelto, el primer arranque lo pone"
        );
        assert_eq!(autostart_at_start(false, false, true), None, "después solo se lee");
        assert_eq!(autostart_at_start(true, true, true), None, "complemento: no se toca");
        assert!(should_ask_autostart(true, false, false));
        assert!(!should_ask_autostart(true, true, false), "ya contestó");
        assert!(!should_ask_autostart(true, false, true), "ya arranca con Windows");
        assert!(!should_ask_autostart(false, false, false), "suelto no se pregunta");
    }

    #[test]
    fn installed_json_is_read_like_rustyfiles() {
        let i = parse_installed(r#"{"version":"0.2.0","exe":"notchi.exe"}"#).unwrap();
        assert_eq!(
            i,
            Installed {
                version: "0.2.0".into(),
                exe: "notchi.exe".into()
            }
        );
        assert!(
            parse_installed(r#"{"version":"0.2.0","exe":"..\\evil.exe"}"#).is_none(),
            "sin carpetas"
        );
        assert!(parse_installed(r#"{"version":"0..2","exe":"notchi.exe"}"#).is_none(), "parte vacía");
        assert!(parse_installed(r#"{"version":"0.2 0","exe":"notchi.exe"}"#).is_none());
        assert!(parse_installed(r#"{"version":"","exe":"notchi.exe"}"#).is_none());
        assert!(parse_installed("basura").is_none());
    }

    #[test]
    fn a_versioned_exe_with_installed_json_is_the_addon() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.2.0","exe":"notchi.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Addon {
                root: PathBuf::from(ROOT),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn an_older_version_still_running_is_the_addon_too() {
        // Rusty Files actualizó con Notchi en marcha: installed.json ya
        // nombra la nueva, pero esta sigue siendo un complemento.
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.3.0","exe":"notchi.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Addon {
                root: PathBuf::from(ROOT),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn without_installed_json_it_is_standalone() {
        let exe = PathBuf::from(r"C:\Program Files\Notchi\notchi.exe");
        assert_eq!(Layout::detect(&exe, |_| None), Layout::Standalone);
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        assert_eq!(Layout::detect(&exe, |_| None), Layout::Standalone);
        let dev = PathBuf::from(r"D:\dev\notchi\target\release\notchi.exe");
        assert_eq!(
            Layout::detect(&dev, |_| Some("{}".into())),
            Layout::Standalone,
            "un installed.json que no se lee"
        );
    }

    #[test]
    fn the_launcher_points_at_the_installed_version() {
        let exe = PathBuf::from(ROOT).join("notchi-start.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.3.0","exe":"notchi.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Launcher {
                root: PathBuf::from(ROOT),
                target: Some(PathBuf::from(ROOT).join("0.3.0").join("notchi.exe")),
            }
        );
        assert_eq!(
            Layout::detect(&exe, |_| None),
            Layout::Launcher {
                root: PathBuf::from(ROOT),
                target: None
            },
            "sin versión instalada no hay a quién lanzar"
        );
    }

    #[test]
    fn names_are_matched_without_case() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("Notchi.EXE");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.2.0","exe":"notchi.exe"}"#,
        )]);
        assert!(Layout::detect(&exe, read).is_addon());
    }

    #[test]
    fn run_points_at_the_launcher_only_as_an_addon() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        let addon = Layout::Addon {
            root: PathBuf::from(ROOT),
            version: "0.2.0".into(),
        };
        assert_eq!(addon.run_target(&exe), PathBuf::from(ROOT).join("notchi-start.exe"));
        let launcher = Layout::Launcher {
            root: PathBuf::from(ROOT),
            target: None,
        };
        assert_eq!(launcher.run_target(&exe), PathBuf::from(ROOT).join("notchi-start.exe"));
        let own = PathBuf::from(r"C:\Program Files\Notchi\notchi.exe");
        assert_eq!(Layout::Standalone.run_target(&own), own);
    }

    #[test]
    fn run_values_are_quoted_paths() {
        let p = PathBuf::from(r"C:\a b\notchi.exe");
        assert_eq!(run_value(&p), r#""C:\a b\notchi.exe" --startup"#, "con su marca (D182)");
        assert_eq!(run_value_path(r#""C:\a b\notchi.exe""#), Some(p.clone()));
        assert_eq!(run_value_path(r#""C:\a b\notchi.exe" --tray"#), Some(p));
        assert_eq!(run_value_path(r"C:\n\notchi.exe --x"), Some(PathBuf::from(r"C:\n\notchi.exe")));
        assert_eq!(run_value_path("  "), None);
    }

    #[test]
    fn the_run_value_is_healed_only_when_it_should() {
        let wanted = PathBuf::from(ROOT).join("notchi-start.exe");
        let old = format!("\"{ROOT}\\0.1.0\\notchi.exe\"");
        assert!(should_rewrite_run(&old, &wanted, true, |_| true), "complemento: al lanzador");
        assert!(!should_rewrite_run(&run_value(&wanted), &wanted, true, |_| true));
        assert!(
            !should_rewrite_run(&run_value(&wanted).to_uppercase(), &wanted, true, |_| true),
            "Windows no distingue mayúsculas"
        );
        let installed = r#""C:\Program Files\Notchi\notchi.exe""#;
        let dev = PathBuf::from(r"D:\dev\target\release\notchi.exe");
        assert!(!should_rewrite_run(installed, &dev, false, |_| true), "desarrollo no se apropia");
        assert!(
            should_rewrite_run(installed, &dev, false, |_| false),
            "uno que ya no existe se arregla"
        );
    }

    #[test]
    fn a_run_value_without_its_mark_gets_it() {
        // El de una versión anterior: sin la marca, un arranque con Windows
        // parecería del usuario y la bienvenida se abriría sola (D182).
        let own = PathBuf::from(r"C:\Program Files\Notchi\notchi.exe");
        let old = r#""C:\Program Files\Notchi\notchi.exe""#;
        assert!(should_rewrite_run(old, &own, false, |_| true));
        assert!(!should_rewrite_run(&run_value(&own), &own, false, |_| true));
        assert!(should_rewrite_run(old, &own, true, |_| true));
        // El de otro Notchi no se toca, tenga marca o no.
        assert!(!should_rewrite_run(r#""C:\otro\notchi.exe""#, &own, false, |_| true));
    }

    #[test]
    fn versions_pack_like_rustyfiles_compares_them() {
        assert!(pack_version("0.2.0") > pack_version("0.1.9"));
        assert!(pack_version("1.0.0") > pack_version("0.99.99"));
        assert!(pack_version("0.10.0") > pack_version("0.9.0"));
        assert_eq!(pack_version("0.1.0-beta.6"), pack_version("0.1.0"), "el sufijo no cuenta");
        assert_eq!(pack_version("v0.2.0"), pack_version("0.2.0"));
        assert_eq!(pack_version("basura"), 0);
        assert_eq!(pack_version("5000.0.0"), pack_version("1023.0.0"), "se acota, no se desborda");
    }

    #[test]
    fn arguments_name_the_remote_order() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
        assert_eq!(Remote::from_args(&a(&["--settings"])), Remote::Settings);
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&["--otra"])), Remote::Open);
        for r in [Remote::Open, Remote::Settings, Remote::Quit] {
            assert_eq!(Remote::from_code(r as usize), Some(r));
        }
        assert_eq!(Remote::from_code(0), None);
        assert_eq!(Remote::from_code(99), None);
    }

    #[test]
    fn opening_a_newer_version_takes_over() {
        let (old, new) = (pack_version("0.2.0"), pack_version("0.3.0"));
        assert_eq!(reply(Remote::Open, new, old), Reply::Quit, "relevo");
        assert_eq!(reply(Remote::Open, old, old), Reply::OpenSettings);
        assert_eq!(reply(Remote::Open, old, new), Reply::OpenSettings, "una vieja no echa a la nueva");
        assert_eq!(reply(Remote::Settings, new, old), Reply::OpenSettings);
        assert_eq!(reply(Remote::Quit, old, new), Reply::Quit);
    }

    #[test]
    fn settings_request_reads_the_section() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(settings_request(&args(&["--settings=water"])), Some("water"));
        assert_eq!(settings_request(&args(&["--lang", "es", "--settings= music "])), Some("music"));
        assert_eq!(settings_request(&args(&["--settings"])), None);
        assert_eq!(settings_request(&args(&["--settings="])), None);
        assert_eq!(settings_request(&args(&[])), None);
        assert_eq!(Remote::from_args(&args(&["--settings=water"])), Remote::Settings);
    }

    #[test]
    fn remote_codes_carry_the_section() {
        use crate::settings_schema::Section;
        for s in Section::ALL {
            let code = section_code(s.key()).unwrap();
            assert_eq!(section_from_code(code), Some(s));
            // Una versión anterior no la entiende: no es ninguna de sus órdenes.
            assert_eq!(Remote::from_code(code), None);
        }
        assert_eq!(section_code("nada"), None);
        assert_eq!(section_from_code(Remote::Settings as usize), None);
        assert_eq!(section_from_code(SECTION_CODE), None);
        assert_eq!(section_from_code(SECTION_CODE | (99 << 8)), None);
        assert_eq!(Remote::from_code(SECTION_CODE), None);
    }
}
