//! "Start with Windows": un valor en HKCU\Software\Microsoft\Windows\CurrentVersion\Run.

use crate::events::{AppEvent, EventSink};
use notchi_core::addon::{apply_autostart, write_autostart, RunKey};
use windows::core::{w, Owned, Result, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, E_ACCESSDENIED};
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("Notchi");
/// El nombre de antes (D115).
const LEGACY_VALUE: PCWSTR = w!("StaBar");

/// Ponerlo (si `set` es Some), luego leerlo, en un hilo propio, y enviar lo
/// que es como `AppEvent::Autostart`. El notch sigue dibujando mientras tanto.
pub fn report(sink: EventSink, set: Option<bool>) {
    let back = sink.clone();
    let spawned = std::thread::Builder::new().name("autostart".into()).spawn(move || {
        crate::services::background_thread();
        // Una instancia de prueba solo la lee (D182).
        let ours = !crate::paths::isolated();
        if let (Some(on), false) = (set, ours) {
            crate::pinfo!(
                "autostart: {} asked; a test instance never writes it",
                if on { "on" } else { "off" }
            );
        }
        let set = set.filter(|_| ours);
        let legacy = ours && remove_legacy();
        if legacy {
            crate::pinfo!("autostart: removed the old StaBar value");
        }
        let asked = after_legacy(set, legacy);
        if asked.is_none() && ours && is_enabled() {
            heal();
        }
        let done = apply_autostart(&mut Run::default(), asked);
        if let Some(on) = asked.filter(|_| done.refused || done.error.is_some()) {
            let why = done.error.map_or("the value did not stay".to_string(), |e| e.to_string());
            crate::pwarn!("autostart: turning it {} failed: {why}", if on { "on" } else { "off" });
        }
        sink.send(AppEvent::Autostart {
            on: done.on,
            refused: done.refused,
        });
    });
    if let Err(e) = spawned {
        crate::pwarn!("autostart: no thread to read it on: {e}");
        // Lo pedido no se hizo: que se diga, y que se vea como está.
        let on = is_enabled();
        back.send(AppEvent::Autostart {
            on,
            refused: set.is_some_and(|a| a != on),
        });
    }
}

/// Al desinstalar (D151): quita el valor `Notchi` si apunta dentro de `root`,
/// la carpeta que Rusty Files va a borrar. `true` si lo quitó.
pub fn forget_inside(root: &std::path::Path) -> bool {
    match read_value() {
        Some(v) if notchi_core::addon::run_value_inside(&v, root) => set_enabled(false).is_ok(),
        _ => false,
    }
}

pub fn is_enabled() -> bool {
    Run::default().is_on()
}

/// Adónde debe apuntar el valor: como complemento de Rusty Files, al
/// lanzador estable (que se deja al día aquí; D141); si no, a este exe.
fn wanted_target() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let layout = crate::addon::layout();
    if layout.is_addon() {
        if let Some(launcher) = crate::addon::refresh_launcher() {
            return launcher;
        }
        if matches!(layout, notchi_core::addon::Layout::Addon { .. }) {
            // Sin lanzador (disco lleno, permisos): este exe, que funciona
            // hasta la próxima actualización.
            return exe;
        }
    }
    layout.run_target(&exe)
}

/// Encendido al arrancar: si el valor apunta adonde no debe (otra versión del
/// complemento, un exe que ya no existe) o le falta la marca de arranque
/// (D182), se reescribe (D141).
fn heal() {
    let Some(current) = read_value() else { return };
    let wanted = wanted_target();
    let addon = crate::addon::layout().is_addon();
    if notchi_core::addon::should_rewrite_run(&current, &wanted, addon, |p| p.is_file()) {
        match set_enabled(true) {
            Ok(()) => crate::pinfo!("autostart: value out of date; rewritten"),
            Err(e) => crate::pwarn!("autostart: rewriting the value failed: {e}"),
        }
    }
}

/// El texto del valor `Notchi`, si está.
fn read_value() -> Option<String> {
    let key = open_run_key(false).ok()?;
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let ok = unsafe { RegQueryValueExW(*key, VALUE, None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut size)) }.is_ok();
    if !ok {
        return None;
    }
    let n = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..n]);
    Some(text.trim_end_matches('\0').to_string())
}

pub fn set_enabled(on: bool) -> Result<()> {
    write_autostart(&mut Run::default(), on)
}

/// La clave Run del usuario, abierta para escribir mientras vive.
#[derive(Default)]
struct Run(Option<Owned<HKEY>>);

impl Run {
    fn key(&self) -> Result<HKEY> {
        Ok(**self.0.as_ref().ok_or(E_ACCESSDENIED)?)
    }
}

/// Que algo no exista no es un fallo: `false`.
fn found<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        r => r.map(Some),
    }
}

impl RunKey for Run {
    type Error = windows::core::Error;

    fn open(&mut self) -> Result<bool> {
        self.0 = found(open_run_key(true))?;
        Ok(self.0.is_some())
    }

    fn create(&mut self) -> Result<()> {
        self.0 = Some(create_run_key()?);
        Ok(())
    }

    fn put(&mut self) -> Result<()> {
        let key = self.key()?;
        let value = notchi_core::addon::run_value(&wanted_target());
        let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        unsafe { RegSetValueExW(key, VALUE, 0, REG_SZ, Some(bytes)).ok() }
    }

    fn remove(&mut self) -> Result<()> {
        found(unsafe { RegDeleteValueW(self.key()?, VALUE) }.ok()).map(|_| ())
    }

    fn is_on(&self) -> bool {
        let Ok(key) = open_run_key(false) else { return false };
        let mut size = 0u32;
        let ok = unsafe { RegQueryValueExW(*key, VALUE, None, None, None, Some(&mut size)) }.is_ok();
        ok && size > 0
    }
}

/// Con qué permiso se abre o se crea la clave Run; `None`, ninguna de las dos.
/// Es el único paso hacia ella: sin permiso de escritura, Windows rechaza escribir y borrar.
///
/// Una instancia de prueba (`STABAR_HOME`) no la escribe por ningún camino: es
/// la del usuario (D182).
fn run_access(write: bool, isolated: bool) -> Option<REG_SAM_FLAGS> {
    match (write, isolated) {
        (true, true) => None,
        (true, false) => Some(KEY_READ | KEY_WRITE),
        (false, _) => Some(KEY_READ),
    }
}

fn open_run_key(write: bool) -> Result<Owned<HKEY>> {
    let access = run_access(write, crate::paths::isolated()).ok_or(E_ACCESSDENIED)?;
    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, access, &mut key).ok()? };
    Ok(unsafe { Owned::new(key) })
}

/// Crea la clave Run, que puede faltar. Solo al encender (D451).
fn create_run_key() -> Result<Owned<HKEY>> {
    let access = run_access(true, crate::paths::isolated()).ok_or(E_ACCESSDENIED)?;
    let mut key = HKEY::default();
    let kind = REG_OPTION_NON_VOLATILE;
    unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, None, kind, access, None, &mut key, None).ok()? };
    Ok(unsafe { Owned::new(key) })
}

/// Lo que hay que poner en la clave Run sabiendo si estaba el valor viejo
/// de StaBar: si arrancaba con Windows, Notchi también (D115).
fn after_legacy(set: Option<bool>, legacy_found: bool) -> Option<bool> {
    set.or(legacy_found.then_some(true))
}

/// El valor que dejaba StaBar en la clave Run: se quita, y dice si estaba.
fn remove_legacy() -> bool {
    let Ok(key) = open_run_key(true) else {
        return false;
    };
    unsafe { RegDeleteValueW(*key, LEGACY_VALUE) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_stabar_value_carries_over() {
        assert_eq!(after_legacy(None, true), Some(true), "StaBar arrancaba: Notchi también");
        assert_eq!(after_legacy(None, false), None);
        assert_eq!(after_legacy(Some(false), true), Some(false), "lo que se pide manda");
    }

    #[test]
    fn a_test_instance_cannot_write_the_run_key() {
        assert_eq!(run_access(true, true), None, "con STABAR_HOME no se escribe ni se borra");
        assert_eq!(run_access(false, true), Some(KEY_READ), "leerla sí");
        assert_eq!(run_access(false, false), Some(KEY_READ));
        assert_eq!(run_access(true, false), Some(KEY_READ | KEY_WRITE));
        // Y no hay otro camino: la clave se abre en un solo sitio y se crea en
        // otro, que solo llama quien enciende.
        let code = include_str!("autostart.rs").split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("RegOpenKeyExW(").count(), 1);
        assert_eq!(code.matches("RegCreateKeyExW(").count(), 1);
        assert_eq!(code.matches("create_run_key()").count(), 2, "su definición y `Run::create`");
        assert_eq!(code.matches("run_access(").count(), 3, "su definición, quien abre y quien crea");
    }

    #[test]
    fn what_is_not_there_is_not_a_failure() {
        let missing: Result<()> = Err(ERROR_FILE_NOT_FOUND.to_hresult().into());
        assert_eq!(found(missing), Ok(None));
        assert_eq!(found(Ok(1)), Ok(Some(1)));
        assert_eq!(found::<()>(Err(E_ACCESSDENIED.into())), Err(E_ACCESSDENIED.into()));
    }

    #[test]
    fn run_value_is_the_product_name() {
        assert_eq!(unsafe { VALUE.to_string() }.unwrap(), "Notchi");
    }
}
