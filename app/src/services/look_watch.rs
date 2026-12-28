//! El vigilante del aspecto de Rusty Files (D383): Windows avisa cuando cambia
//! un nombre en la carpeta del `look.json`, que es lo que pasa cuando Rusty
//! Files pone encima el nuevo. Solo existe con `ServiceNeeds::look`.
//!
//! No tiene hilo ni temporizador: espera el grupo de hilos de Windows, y
//! dormido no gasta. El aviso es de un solo uso. La app espera un momento a
//! que acabe la ráfaga, lo vuelve a armar ([`LookWatch::rearm`]) y lee; hasta
//! entonces, por muchos nombres que cambien en la carpeta, no se despierta
//! nadie. Se arma antes de leer: un cambio posterior a la lectura avisa.

use crate::events::{AppEvent, EventSink};
use std::ffi::c_void;
use std::path::Path;
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{BOOLEAN, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
};
use windows::Win32::System::Threading::{
    RegisterWaitForSingleObject, UnregisterWaitEx, INFINITE, WT_EXECUTEINWAITTHREAD, WT_EXECUTEONLYONCE,
};

pub struct LookWatch {
    /// La vigilancia de la carpeta (sin sus subcarpetas).
    changes: HANDLE,
    /// La espera, si está armada.
    wait: Option<HANDLE>,
    /// En una caja: la espera guarda su dirección.
    sink: Box<EventSink>,
}

// SAFETY: los dos `HANDLE` valen en cualquier hilo, y el `EventSink` se puede
// usar desde varios.
unsafe impl Send for LookWatch {}

/// Lo llama el hilo de espera de Windows.
unsafe extern "system" fn changed(sink: *mut c_void, _: BOOLEAN) {
    // SAFETY: es la caja de `LookWatch`, que no se suelta sin antes esperar a
    // que esta función acabe (`disarm`).
    if let Some(sink) = unsafe { (sink as *const EventSink).as_ref() } {
        sink.send(AppEvent::RustyLook);
    }
}

impl LookWatch {
    /// Vigila la carpeta `dir`. El primer aviso llega solo: pudo cambiar algo
    /// entre la última lectura y ahora.
    pub fn start(dir: &Path, sink: EventSink) -> Result<Self> {
        // SAFETY: la ruta vive durante la llamada.
        let changes = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME) }?;
        sink.send(AppEvent::RustyLook);
        Ok(LookWatch {
            changes,
            wait: None,
            sink: Box::new(sink),
        })
    }

    /// Vuelve a esperar el siguiente cambio. Si no se puede (se borró la
    /// carpeta), hay que soltarlo.
    pub fn rearm(&mut self) -> Result<()> {
        self.disarm();
        let mut wait = HANDLE::default();
        // SAFETY: `changes` está abierto, y la caja de `sink` vive hasta después
        // de `disarm`.
        unsafe {
            FindNextChangeNotification(self.changes)?;
            RegisterWaitForSingleObject(
                &mut wait,
                self.changes,
                Some(changed),
                Some(&*self.sink as *const EventSink as *const c_void),
                INFINITE,
                WT_EXECUTEINWAITTHREAD | WT_EXECUTEONLYONCE,
            )?;
        }
        self.wait = Some(wait);
        Ok(())
    }

    /// Quita la espera; al volver, `changed` ni corre ni correrá.
    fn disarm(&mut self) {
        if let Some(wait) = self.wait.take() {
            // SAFETY: es la espera que registró `rearm`, y se quita una vez.
            // Falla con la que ya avisó, que se quita igual.
            let _ = unsafe { UnregisterWaitEx(wait, INVALID_HANDLE_VALUE) };
        }
    }
}

impl Drop for LookWatch {
    fn drop(&mut self) {
        self.disarm();
        // SAFETY: nadie lo espera ya.
        let _ = unsafe { FindCloseChangeNotification(self.changes) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::SendHwnd;
    use std::path::PathBuf;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    /// Lo que se espera un aviso que tiene que llegar, y uno que no.
    const SOON: Duration = Duration::from_secs(5);
    const QUIET: Duration = Duration::from_millis(250);

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notchi-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, text: &str) {
        let tmp = dir.join("look.json.tmp");
        std::fs::write(&tmp, text).unwrap();
        std::fs::rename(&tmp, dir.join("look.json")).unwrap();
    }

    /// Armado, y con el primer aviso ya atendido.
    fn watch(dir: &Path) -> (LookWatch, Receiver<AppEvent>) {
        let (tx, rx) = channel();
        let mut w = LookWatch::start(dir, EventSink::new(tx, SendHwnd(0))).unwrap();
        assert!(matches!(rx.try_recv(), Ok(AppEvent::RustyLook)), "el primero, solo");
        w.rearm().unwrap();
        assert!(rx.recv_timeout(QUIET).is_err(), "sin cambios, nada");
        (w, rx)
    }

    #[test]
    fn a_new_look_tells_once_until_it_is_armed_again() {
        let dir = folder("burst");
        write(&dir, "0");
        let (mut w, rx) = watch(&dir);
        for i in 0..20 {
            write(&dir, &i.to_string());
        }
        assert!(matches!(rx.recv_timeout(SOON), Ok(AppEvent::RustyLook)));
        assert!(rx.recv_timeout(QUIET).is_err(), "una ráfaga, un aviso");
        w.rearm().unwrap();
        while rx.recv_timeout(QUIET).is_ok() {
            w.rearm().unwrap();
        }
        write(&dir, "otra vez");
        assert!(rx.recv_timeout(SOON).is_ok(), "armado, avisa del siguiente");
        drop(w);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn going_away_and_coming_back_tells_too() {
        let dir = folder("back");
        write(&dir, "0");
        let (mut w, rx) = watch(&dir);
        std::fs::remove_file(dir.join("look.json")).unwrap();
        assert!(rx.recv_timeout(SOON).is_ok());
        w.rearm().unwrap();
        while rx.recv_timeout(QUIET).is_ok() {
            w.rearm().unwrap();
        }
        write(&dir, "1");
        assert!(rx.recv_timeout(SOON).is_ok());
        drop(w);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn writing_inside_a_file_or_a_subfolder_does_not_tell() {
        let dir = folder("inside");
        write(&dir, "0");
        std::fs::create_dir(dir.join("otro")).unwrap();
        std::fs::write(dir.join("addons.log"), "a").unwrap();
        let (w, rx) = watch(&dir);
        std::fs::write(dir.join("addons.log"), "ab").unwrap();
        std::fs::write(dir.join("otro").join("nuevo.txt"), "x").unwrap();
        assert!(rx.recv_timeout(QUIET).is_err());
        drop(w);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn once_dropped_nobody_tells_and_the_folder_is_free() {
        let dir = folder("drop");
        let (w, rx) = watch(&dir);
        drop(w);
        write(&dir, "1");
        assert!(rx.recv_timeout(QUIET).is_err(), "y el canal queda cerrado");
        std::fs::remove_dir_all(&dir).unwrap();
        // Sin armar, y armado dos veces: soltarlo no falla.
        let dir = folder("drop");
        let (tx, _rx) = channel();
        let mut twice = LookWatch::start(&dir, EventSink::new(tx.clone(), SendHwnd(0))).unwrap();
        drop(LookWatch::start(&dir, EventSink::new(tx, SendHwnd(0))).unwrap());
        twice.rearm().unwrap();
        twice.rearm().unwrap();
        drop(twice);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_there_gives_an_error() {
        let (tx, rx) = channel();
        let gone = std::env::temp_dir().join("notchi-look-no-existe");
        assert!(LookWatch::start(&gone, EventSink::new(tx, SendHwnd(0))).is_err());
        assert!(rx.try_recv().is_err());
    }
}
