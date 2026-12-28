//! Los guardados de `data.json` y `settings.json`, fuera del hilo de UI (O15).
//!
//! La UI serializa y entrega (ruta, bytes); un hilo corto (`notchi-save`)
//! escribe con `save_bytes_atomic` (temporal, `fsync`, respaldo y renombrado)
//! y termina en cuanto la cola se vacía: en reposo no hay hilo. De cada
//! archivo solo se guarda el último estado pedido. Al salir, `flush` espera
//! a que se escriba todo antes de parar nada. Si un archivo deja de poder
//! guardarse, cambia de causa o vuelve a guardarse, el hilo manda
//! `AppEvent::Saves` (D390); lo demás no despierta a nadie.

use crate::events::{AppEvent, EventSink};
use notchi_core::unsaved::Cause;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Lo pendiente: por archivo, el último contenido pedido, en orden de llegada.
#[derive(Default)]
struct Queue {
    jobs: Vec<(PathBuf, Vec<u8>)>,
    /// Si hay un hilo escribiendo (o a punto de mirar la cola).
    busy: bool,
    /// El archivo que salió de la cola y se está escribiendo.
    writing: Option<PathBuf>,
    /// Los archivos cuyo último guardado falló: la UI no debe darlos por escritos.
    failed: HashSet<PathBuf>,
    /// Por qué no se guarda cada archivo, desde que falla hasta que un guardado
    /// sale bien: pedir otro no lo borra, como a `failed`.
    problems: HashMap<PathBuf, Cause>,
}

impl Queue {
    /// Pone `bytes` para `path`, sustituyendo lo que aún no se escribió.
    fn put(&mut self, path: PathBuf, bytes: Vec<u8>) {
        match self.jobs.iter_mut().find(|(p, _)| *p == path) {
            Some(job) => job.1 = bytes,
            None => self.jobs.push((path, bytes)),
        }
    }

    fn take(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        let job = (!self.jobs.is_empty()).then(|| self.jobs.remove(0));
        self.writing = job.as_ref().map(|(p, _)| p.clone());
        job
    }

    /// Apunta cómo fue un guardado; dice si es una novedad.
    fn settle(&mut self, path: PathBuf, cause: Option<Cause>) -> bool {
        match cause {
            Some(c) => {
                self.failed.insert(path.clone());
                self.problems.insert(path, c) != Some(c)
            }
            None => self.problems.remove(&path).is_some(),
        }
    }
}

/// Cómo va un guardado (`Saver::written`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// En disco, o no se pidió nada.
    Yes,
    /// Esperando su turno o escribiéndose.
    Writing,
    Failed,
}

#[derive(Default)]
pub struct Saver {
    shared: Arc<(Mutex<Queue>, Condvar)>,
    /// A quién se le dice que un archivo ya no se guarda, o que otra vez sí.
    sink: Option<EventSink>,
}

impl Saver {
    pub fn new(sink: EventSink) -> Self {
        Self {
            sink: Some(sink),
            ..Self::default()
        }
    }

    /// Guarda `bytes` en `path` en segundo plano.
    pub fn save(&self, path: PathBuf, bytes: Vec<u8>) {
        let (lock, _) = &*self.shared;
        let Ok(mut q) = lock.lock() else { return };
        q.failed.remove(&path);
        q.put(path, bytes);
        if q.busy {
            return;
        }
        q.busy = true;
        drop(q);
        let (shared, sink) = (Arc::clone(&self.shared), self.sink.clone());
        let spawned = std::thread::Builder::new()
            .name("notchi-save".into())
            .spawn(move || run(&shared, sink.as_ref()));
        if let Err(e) = spawned {
            // Sin hilo, se escribe aquí: perder el guardado sería peor.
            pwarn!("save thread failed to start ({e}); saving on the UI thread");
            run(&self.shared, self.sink.as_ref());
        }
    }

    /// `path` se escribió sin pasar por aquí (al arrancar) y falló.
    pub fn note_failed(&self, path: PathBuf, e: &io::Error) {
        if let Ok(mut q) = self.shared.0.lock() {
            q.settle(path, Some(Cause::of(e)));
        }
    }

    /// Por qué no se guarda `path`; `None` si se guarda.
    pub fn problem(&self, path: &PathBuf) -> Option<Cause> {
        self.shared.0.lock().ok()?.problems.get(path).copied()
    }

    /// Si el último guardado de `path` falló (para volver a intentarlo).
    pub fn failed(&self, path: &PathBuf) -> bool {
        self.shared.0.lock().is_ok_and(|q| q.failed.contains(path))
    }

    /// Cómo va lo último pedido para `path`, sin esperar.
    pub fn written(&self, path: &PathBuf) -> Written {
        let Ok(q) = self.shared.0.lock() else { return Written::Failed };
        if q.writing.as_ref() == Some(path) || q.jobs.iter().any(|(p, _)| p == path) {
            Written::Writing
        } else if q.failed.contains(path) {
            Written::Failed
        } else {
            Written::Yes
        }
    }

    /// Espera a que todo lo pedido esté en disco, como mucho `limit`.
    pub fn flush(&self, limit: Duration) {
        let (lock, cv) = &*self.shared;
        let end = Instant::now() + limit;
        let Ok(mut q) = lock.lock() else { return };
        while q.busy {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                pwarn!("save: still writing after {} ms; leaving", limit.as_millis());
                return;
            }
            match cv.wait_timeout(q, left) {
                Ok((g, _)) => q = g,
                Err(_) => return,
            }
        }
    }
}

/// El hilo: escribe hasta vaciar la cola y se va.
fn run(shared: &(Mutex<Queue>, Condvar), sink: Option<&EventSink>) {
    let (lock, cv) = shared;
    loop {
        let job = match lock.lock() {
            Ok(mut q) => match q.take() {
                Some(j) => j,
                None => {
                    q.busy = false;
                    cv.notify_all();
                    return;
                }
            },
            Err(_) => return,
        };
        let (path, bytes) = job;
        let failed = notchi_core::store::save_bytes_atomic(&path, &bytes).err();
        if let Some(e) = &failed {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            pwarn!("saving {name} failed: {e}");
        }
        let news = lock.lock().is_ok_and(|mut q| q.settle(path, failed.as_ref().map(Cause::of)));
        if let Some(sink) = sink.filter(|_| news) {
            sink.send(AppEvent::Saves);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_the_last_state_of_each_file_is_kept() {
        let mut q = Queue::default();
        q.put("a".into(), b"1".to_vec());
        q.put("b".into(), b"x".to_vec());
        q.put("a".into(), b"2".to_vec());
        assert_eq!(q.take(), Some(("a".into(), b"2".to_vec())));
        assert_eq!(q.take(), Some(("b".into(), b"x".to_vec())));
        assert_eq!(q.take(), None);
    }

    #[test]
    fn saves_land_on_disk_and_the_thread_goes_away() {
        let dir = std::env::temp_dir().join(format!("notchi-saver-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("data.json");
        let saver = Saver::default();
        for i in 0..20 {
            saver.save(path.clone(), format!("{{\"n\":{i}}}").into_bytes());
        }
        saver.flush(Duration::from_secs(5));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"n\":19}");
        assert!(!saver.shared.0.lock().unwrap().busy, "sin trabajo no queda hilo");
        assert!(!saver.failed(&path));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_read_only_file_is_never_taken_for_saved() {
        // Con `settings.json` de solo lectura, las novedades no se abren
        // (D200): `written` lo dice, y el archivo queda como estaba.
        let dir = std::env::temp_dir().join(format!("notchi-saver-ro-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, "{}").unwrap();
        let saver = Saver::default();
        let after = |s: &Saver| {
            s.flush(Duration::from_secs(5));
            s.written(&path)
        };
        saver.save(path.clone(), b"{\"a\":1}".to_vec());
        assert_eq!(after(&saver), Written::Yes);
        let set = |ro: bool| {
            let mut p = fs::metadata(&path).unwrap().permissions();
            p.set_readonly(ro);
            fs::set_permissions(&path, p).unwrap();
        };
        set(true);
        saver.save(path.clone(), b"{\"a\":2}".to_vec());
        assert_eq!(after(&saver), Written::Failed);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"a\":1}");
        set(false);
        saver.save(path.clone(), b"{\"a\":3}".to_vec());
        assert_eq!(after(&saver), Written::Yes);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Un guardador que avisa, y lo que avisa.
    fn heard() -> (Saver, std::sync::mpsc::Receiver<AppEvent>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let nobody = crate::events::SendHwnd::new(windows::Win32::Foundation::HWND::default());
        (Saver::new(EventSink::new(tx, nobody)), rx)
    }

    /// Lo que se ha avisado desde la última vez.
    fn news(rx: &std::sync::mpsc::Receiver<AppEvent>) -> usize {
        rx.try_iter().inspect(|e| assert!(matches!(e, AppEvent::Saves), "{e:?}")).count()
    }

    #[test]
    fn a_problem_is_told_once_and_lasts_until_a_save_works() {
        // Un archivo de solo lectura, en cada guardado: una sola noticia, y
        // otra cuando se arregla (D390).
        let dir = std::env::temp_dir().join(format!("notchi-saver-told-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.json");
        fs::write(&path, "{}").unwrap();
        let (saver, rx) = heard();
        let save = |text: &str| {
            saver.save(path.clone(), text.as_bytes().to_vec());
            saver.flush(Duration::from_secs(5));
        };
        save("1");
        assert_eq!((saver.problem(&path), news(&rx)), (None, 0), "lo normal no despierta a nadie");
        let set = |ro: bool| {
            let mut p = fs::metadata(&path).unwrap().permissions();
            p.set_readonly(ro);
            fs::set_permissions(&path, p).unwrap();
        };
        set(true);
        for text in ["2", "3", "4"] {
            save(text);
            assert_eq!(saver.problem(&path), Some(Cause::Protected));
        }
        assert_eq!(news(&rx), 1);
        // Pedir otro no lo da por arreglado hasta que está en disco.
        saver.shared.0.lock().unwrap().busy = true;
        saver.save(path.clone(), b"5".to_vec());
        assert!(!saver.failed(&path) && saver.problem(&path).is_some());
        set(false);
        run(&saver.shared, saver.sink.as_ref());
        assert_eq!((saver.problem(&path), news(&rx)), (None, 1));
        assert_eq!(fs::read_to_string(&path).unwrap(), "5");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_made_and_a_missing_drive_is_a_problem() {
        let dir = std::env::temp_dir().join(format!("notchi-saver-gone-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (saver, rx) = heard();
        // La carpeta que alguien borró vuelve sola: no hay nada que decir.
        let path = dir.join("a").join("settings.json");
        saver.save(path.clone(), b"{}".to_vec());
        saver.flush(Duration::from_secs(5));
        assert!(path.is_file() && saver.problem(&path).is_none());
        let _ = fs::remove_dir_all(&dir);
        // La unidad que no está (un USB, una de red) no se puede hacer.
        let Some(gone) = ('D'..='Z').map(|l| PathBuf::from(format!("{l}:\\"))).find(|d| !d.exists()) else {
            return;
        };
        let path = gone.join("Notchi").join("settings.json");
        saver.save(path.clone(), b"{}".to_vec());
        saver.flush(Duration::from_secs(5));
        assert_eq!((saver.problem(&path), news(&rx)), (Some(Cause::NoFolder), 1));
    }

    #[test]
    fn a_failure_at_the_start_counts_and_is_tried_again() {
        let (saver, rx) = heard();
        let path = PathBuf::from("settings.json");
        saver.note_failed(path.clone(), &io::Error::from_raw_os_error(112));
        assert!(saver.failed(&path), "el próximo guardado se intenta aunque nada cambie");
        assert_eq!((saver.problem(&path), news(&rx)), (Some(Cause::DiskFull), 0));
    }

    #[test]
    fn what_is_still_being_written_is_neither_done_nor_failed() {
        // Un disco lento no para la interfaz ni pasa por un fallo (D200).
        let dir = std::env::temp_dir().join(format!("notchi-saver-slow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (path, other) = (dir.join("settings.json"), dir.join("data.json"));
        let saver = Saver::default();
        assert_eq!(saver.written(&path), Written::Yes, "nadie lo ha pedido");
        // Como con el hilo ocupado: lo pedido espera en la cola.
        saver.shared.0.lock().unwrap().busy = true;
        saver.save(path.clone(), b"{}".to_vec());
        let start = Instant::now();
        assert_eq!(saver.written(&path), Written::Writing);
        assert!(start.elapsed() < Duration::from_millis(500), "sin esperar");
        assert_eq!(saver.written(&other), Written::Yes, "cada archivo, lo suyo");
        // Y mientras se escribe, ya fuera de la cola.
        let job = saver.shared.0.lock().unwrap().take().unwrap();
        assert_eq!(saver.written(&path), Written::Writing);
        saver.shared.0.lock().unwrap().put(job.0, job.1);
        run(&saver.shared, None);
        assert_eq!(saver.written(&path), Written::Yes);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_save_is_reported() {
        // Un directorio donde va el archivo: no se puede escribir.
        let dir = std::env::temp_dir().join(format!("notchi-saver-fail-{}", std::process::id()));
        let path = dir.join("data.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(path.join("x")).unwrap();
        let saver = Saver::default();
        saver.save(path.clone(), b"{}".to_vec());
        saver.flush(Duration::from_secs(5));
        assert!(saver.failed(&path));
        let _ = fs::remove_dir_all(&dir);
    }
}
