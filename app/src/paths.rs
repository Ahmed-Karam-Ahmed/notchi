//! Dónde guarda Notchi sus archivos.
//!
//! - Ajustes y datos: `%APPDATA%\Notchi\` (viaja con el perfil del usuario)
//! - Caché y log:     `%LOCALAPPDATA%\Notchi\`
//!
//! `STABAR_HOME` sustituye a ambos (para pruebas aisladas). Las variables de
//! prueba conservan el prefijo `STABAR_` de antes del cambio de nombre (D115).
//! Las carpetas de StaBar se mudan a las de Notchi al arrancar (`migrate_from_stabar`).

use crate::window::HELPER_CLASS;
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

const APP_DIR: &str = "Notchi";
const HELPER_TITLE: &str = "Notchi Helper";

fn home_override() -> Option<PathBuf> {
    std::env::var_os("STABAR_HOME").map(PathBuf::from)
}

/// Si es una instancia de prueba, con su propia carpeta: nunca escribe la
/// clave Run del usuario (D182).
pub fn isolated() -> bool {
    home_override().is_some()
}

/// El título de la ventana oculta que atiende a otras instancias. El de una
/// de prueba lleva su carpeta: así `--do` y `--quit` lanzados desde una prueba
/// no llegan nunca al Notchi del usuario.
pub fn helper_title() -> String {
    helper_title_of(home_override().as_deref())
}

fn helper_title_of(home: Option<&Path>) -> String {
    match home {
        Some(h) => format!("{HELPER_TITLE} {}", h.display()),
        None => HELPER_TITLE.to_string(),
    }
}

/// La ventana con la que habla esta instancia: con `STABAR_HOME`, solo la de
/// su misma carpeta; sin ella, la que haya (también una versión anterior).
pub fn find_helper() -> windows::core::Result<HWND> {
    let own = isolated().then(|| HSTRING::from(helper_title()));
    let title = own.as_ref().map_or(PCWSTR::null(), |t| PCWSTR(t.as_ptr()));
    // SAFETY: `own` vive durante la llamada; solo busca una ventana.
    unsafe { FindWindowW(HELPER_CLASS, title) }
}

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn data_dir() -> PathBuf {
    home_override().unwrap_or_else(|| env_dir("APPDATA").join(APP_DIR))
}

pub fn cache_dir() -> PathBuf {
    home_override()
        .map(|h| h.join("cache"))
        .unwrap_or_else(|| env_dir("LOCALAPPDATA").join(APP_DIR))
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn store_path() -> PathBuf {
    data_dir().join("data.json")
}

/// El historial del portapapeles, solo con "Guardar el historial" (D142).
pub fn clipboard_path() -> PathBuf {
    data_dir().join("clipboard.json")
}

pub fn log_path() -> PathBuf {
    cache_dir().join("notchi.log")
}

pub fn lyrics_cache_dir() -> PathBuf {
    cache_dir().join("lyrics")
}

/// Borra de `dir` lo que Notchi hizo solo y puede volver a hacer (D402): las
/// letras guardadas, los sombreadores del cristal y el log; y la carpeta, si
/// queda vacía. Nada más: lo que no conoce se queda.
pub fn forget_cache(dir: &Path) {
    // Las letras van sueltas en su carpeta. Si fuera un enlace a otra, solo se
    // quita el enlace; `remove_dir_all` haría lo mismo con 2 KB más de exe.
    let lyrics = dir.join("lyrics");
    if std::fs::symlink_metadata(&lyrics).is_ok_and(|m| m.is_dir()) {
        for e in std::fs::read_dir(&lyrics).into_iter().flatten().flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::remove_dir(&lyrics);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        let ours = matches!(name.as_str(), "notchi.log" | "notchi.old.log") || (name.starts_with("glass-") && name.ends_with(".cso"));
        if ours && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Mueve `old` a `new` si existe la vieja y no la nueva; dice si la movió.
fn migrate_dir(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<bool> {
    if new.exists() || !old.is_dir() {
        return Ok(false);
    }
    std::fs::rename(old, new)?;
    Ok(true)
}

/// Al pasar de StaBar a Notchi (D115): las carpetas de ajustes y datos y de
/// caché y log de StaBar pasan a ser las de Notchi, una sola vez. Se llama
/// antes de abrir el log; devuelve qué se movió para anotarlo después.
pub fn migrate_from_stabar() -> Vec<String> {
    if home_override().is_some() {
        return Vec::new();
    }
    let mut moved = Vec::new();
    for var in ["APPDATA", "LOCALAPPDATA"] {
        let base = env_dir(var);
        match migrate_dir(&base.join("StaBar"), &base.join(APP_DIR)) {
            Ok(true) => moved.push(format!("%{var}%\\StaBar moved to Notchi")),
            Ok(false) => {}
            Err(e) => moved.push(format!("%{var}%\\StaBar could not move: {e}")),
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_folder_moves_once() {
        let base = std::env::temp_dir().join(format!("notchi-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (old, new) = (base.join("StaBar"), base.join("Notchi"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("data.json"), "{}").unwrap();
        assert!(migrate_dir(&old, &new).unwrap(), "se mueve");
        assert!(new.join("data.json").is_file() && !old.exists());
        // Si ya existe la nueva, no se toca nada.
        std::fs::create_dir_all(&old).unwrap();
        assert!(!migrate_dir(&old, &new).unwrap());
        assert!(old.exists());
        // Sin la vieja, nada.
        assert!(!migrate_dir(&base.join("nada"), &base.join("otra")).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_what_notchi_can_make_again_is_forgotten() {
        let dir = std::env::temp_dir().join(format!("notchi-forget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let fill = || {
            std::fs::create_dir_all(dir.join("lyrics")).unwrap();
            for f in ["lyrics/a.json", "notchi.log", "notchi.old.log", "glass-55a14416f51c3ada.cso"] {
                std::fs::write(dir.join(f), "x").unwrap();
            }
        };
        fill();
        // Con el log aún abierto, como lo tiene quien desinstala.
        let log = std::fs::OpenOptions::new().append(true).open(dir.join("notchi.log")).unwrap();
        forget_cache(&dir);
        drop(log);
        assert!(!dir.exists());
        // Algo que no es suyo se queda, y con ello la carpeta.
        fill();
        std::fs::write(dir.join("otra-cosa.txt"), "x").unwrap();
        forget_cache(&dir);
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["otra-cosa.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
        forget_cache(&dir);
    }

    #[test]
    fn a_test_instance_has_its_own_name() {
        assert_eq!(helper_title_of(None), "Notchi Helper", "el de siempre");
        let a = helper_title_of(Some(Path::new(r"C:\Temp\a")));
        let b = helper_title_of(Some(Path::new(r"C:\Temp\b")));
        assert!(a != b && a != helper_title_of(None), "{a} {b}");
    }

    #[test]
    fn folders_carry_the_product_name() {
        assert_eq!(APP_DIR, "Notchi");
    }

    #[test]
    fn default_dirs_end_with_app_folder() {
        // Sin STABAR_HOME (los tests no la definen), las rutas cuelgan de la carpeta de la app.
        if std::env::var_os("STABAR_HOME").is_some() {
            return;
        }
        assert!(data_dir().ends_with(APP_DIR), "{:?}", data_dir());
        assert!(cache_dir().ends_with(APP_DIR), "{:?}", cache_dir());
        assert_eq!(settings_path().file_name().unwrap(), "settings.json");
        assert_eq!(store_path().file_name().unwrap(), "data.json");
        assert_eq!(log_path().file_name().unwrap(), "notchi.log");
        assert_eq!(lyrics_cache_dir().file_name().unwrap(), "lyrics");
    }
}
