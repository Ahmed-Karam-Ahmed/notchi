//! Lo que varios servicios le piden igual a Windows, escrito una vez.
//!
//! Los identificadores que hay que devolver (un `HANDLE`, una clave del
//! registro, un gancho de ventanas…) van en `windows::core::Owned`, que los
//! cierra al soltarlos con la función que toca a cada uno.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{Error, Owned, Result, HRESULT, PWSTR};
use windows::Win32::Foundation::{BOOL, E_FAIL, HMODULE, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{
    CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK, WINEVENTPROC};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, WINEVENT_OUTOFCONTEXT};

/// `CoInitializeEx` equilibrado para el hilo actual, con lo que contestó. Un
/// hilo que ya vive en el otro tipo de apartamento (`RPC_E_CHANGED_MODE`)
/// puede usar COM igual, así que no es un error; solo hay que no
/// desinicializarlo. Se declara antes que los objetos COM, para soltarse
/// después.
pub struct ComInit(pub HRESULT);

impl ComInit {
    fn enter(flags: COINIT) -> Self {
        Self(unsafe { CoInitializeEx(None, flags) })
    }

    /// El apartamento multihilo.
    pub fn mta() -> Self {
        Self::enter(COINIT_MULTITHREADED)
    }

    /// Uno de un solo hilo, como lo quiere el Shell.
    pub fn sta() -> Self {
        Self::enter(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
    }
}

impl Drop for ComInit {
    fn drop(&mut self) {
        // S_OK y S_FALSE necesitan su `CoUninitialize`; un fallo, no.
        if self.0.is_ok() {
            unsafe { CoUninitialize() };
        }
    }
}

/// Deja vivo el apartamento multihilo hasta que el proceso acaba, sin ningún
/// hilo dentro. Los hilos que usan WinRT sin iniciar COM (la copia del fondo,
/// el aviso de Internet) viven en él de prestado, y `windows-core` guarda sus
/// factorías en estáticos: si el último hilo que lo inició se va, Windows lo
/// desmonta con todo eso dentro. Antes lo sostenía, sin decirlo, el hilo de
/// las letras, que ya no vive siempre (D604). `false`: Windows no quiso.
pub fn keep_mta() -> bool {
    // SAFETY: no recibe nada; la cuenta que devuelve no se suelta a propósito.
    unsafe { CoIncrementMTAUsage() }.is_ok()
}

/// Los avisos de ventana de `from` a `to`, en la cola de este hilo: los de un
/// hilo y su proceso (`(hilo, proceso)`) o, con ceros, los de todos. Se quitan
/// al soltarlo. Si Windows no los pone, lo que devuelve es inválido.
pub fn window_events((from, to): (u32, u32), each: WINEVENTPROC, (thread, process): (u32, u32), flags: u32) -> Owned<HWINEVENTHOOK> {
    let flags = WINEVENT_OUTOFCONTEXT | flags;
    unsafe { Owned::new(SetWinEventHook(from, to, HMODULE::default(), each, process, thread, flags)) }
}

/// La clase de una ventana; vacía si ya no está.
pub fn class_name(hwnd: HWND) -> String {
    let mut class = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..n])
}

/// El hilo y el proceso de una ventana; ceros si no existe.
pub fn window_thread(hwnd: HWND) -> (u32, u32) {
    let mut pid = 0;
    (unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) }, pid)
}

/// Todas las ventanas de primer nivel, de delante atrás.
pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, all: LPARAM) -> BOOL {
        (*(all.0 as *mut Vec<HWND>)).push(hwnd);
        TRUE
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// Un texto que Windows reservó con `CoTaskMemAlloc` y hay que liberar.
///
/// # Safety
/// `p` es nulo o acaba en 0, y nadie más lo libera ni lo usa.
pub unsafe fn take_text(p: PWSTR) -> Option<String> {
    let text = (!p.is_null()).then(|| p.to_string().ok()).flatten();
    CoTaskMemFree(Some(p.0 as *const _));
    text
}

/// Quién esconde una ventana que parece verse (`DWMWA_CLOAKED`: está en otro
/// escritorio, o su app está suspendida); 0 si nadie.
pub fn cloaked(hwnd: HWND) -> u32 {
    let mut by = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut by as *mut u32 as *mut _, 4) };
    by
}

/// Un texto de Windows, hasta su 0.
pub fn text(s: &[u16]) -> String {
    String::from_utf16_lossy(s.split(|c| *c == 0).next().unwrap_or_default())
}

/// El cerrojo de unos datos que valen aunque otro hilo cayera con él tomado.
#[inline(never)]
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Un hilo de servicio con su canal. Al soltarlo se le manda `stop` y se le
/// espera como mucho `patience`: puede estar dentro de una consulta, y el hilo
/// de UI no debe quedarse con él. Pasado el plazo se le deja acabar solo.
pub struct Worker<M> {
    tx: Sender<M>,
    done: Receiver<()>,
    /// El hilo y lo que se le manda para que acabe.
    running: Option<(JoinHandle<()>, M)>,
    /// Cómo se llama en el log.
    name: &'static str,
    patience: Duration,
}

impl<M: Send + 'static> Worker<M> {
    /// Arranca el hilo `thread` con `run`, que recibe los dos lados del canal.
    pub fn start(
        thread: &str,
        name: &'static str,
        stop: M,
        patience: Duration,
        run: impl FnOnce(Sender<M>, Receiver<M>) + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let theirs = tx.clone();
        let thread = std::thread::Builder::new()
            .name(thread.into())
            .spawn(move || {
                run(theirs, rx);
                let _ = done_tx.send(());
            })
            .map_err(|e| Error::new(E_FAIL, format!("{name} thread: {e}")))?;
        Ok(Self {
            tx,
            done,
            running: Some((thread, stop)),
            name,
            patience,
        })
    }

    /// Nunca bloquea; si el hilo ya acabó, se pierde.
    pub fn send(&self, msg: M) {
        let _ = self.tx.send(msg);
    }

    /// Otro extremo por el que mandarle mensajes.
    pub fn sender(&self) -> Sender<M> {
        self.tx.clone()
    }
}

impl<M> Drop for Worker<M> {
    fn drop(&mut self) {
        let Some((thread, stop)) = self.running.take() else { return };
        let _ = self.tx.send(stop);
        match self.done.recv_timeout(self.patience) {
            // Terminó (o murió): el join es inmediato.
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("{}: worker did not stop in time; detaching it", self.name),
        }
    }
}

/// El siguiente mensaje, esperando como mucho `wait`; sin plazo con `None`.
pub fn recv_within<M>(rx: &Receiver<M>, wait: Option<Duration>) -> std::result::Result<M, RecvTimeoutError> {
    match wait {
        Some(d) => rx.recv_timeout(d),
        None => rx.recv().map_err(RecvTimeoutError::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::Arc;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(50);

    #[test]
    fn a_thread_that_never_entered_com_finds_the_mta_kept() {
        use windows::Win32::System::Com::{CoGetApartmentType, APTTYPE, APTTYPEQUALIFIER, APTTYPEQUALIFIER_IMPLICIT_MTA, APTTYPE_MTA};
        assert!(keep_mta());
        // Un hilo recién nacido, sin `CoInitializeEx`: vive en el multihilo de prestado.
        let seen = std::thread::spawn(|| {
            let (mut kind, mut how) = (APTTYPE::default(), APTTYPEQUALIFIER::default());
            unsafe { CoGetApartmentType(&mut kind, &mut how) }.map(|_| (kind, how))
        })
        .join()
        .unwrap();
        assert_eq!(seen.unwrap(), (APTTYPE_MTA, APTTYPEQUALIFIER_IMPLICIT_MTA));
    }

    /// Un hilo que apunta lo que le llega y, al recibir el 0, tarda `slow` en
    /// acabar.
    fn worker(patience: Duration, slow: Duration) -> (Worker<u8>, Receiver<String>, Arc<AtomicBool>) {
        let (told, news) = mpsc::channel();
        let ended = Arc::new(AtomicBool::new(false));
        let end = ended.clone();
        let w = Worker::start("notchi-prueba", "prueba", 0, patience, move |_, rx| {
            let _ = told.send(std::thread::current().name().unwrap_or_default().to_string());
            for m in rx {
                let _ = told.send(m.to_string());
                if m == 0 {
                    break;
                }
            }
            std::thread::sleep(slow);
            end.store(true, SeqCst);
        });
        (w.unwrap(), news, ended)
    }

    #[test]
    fn dropping_a_worker_tells_it_to_stop_and_waits_for_it() {
        let (w, news, ended) = worker(LONG, SHORT);
        w.send(7);
        drop(w);
        assert!(ended.load(SeqCst), "al volver, el hilo ya acabó");
        assert_eq!(
            news.iter().collect::<Vec<_>>(),
            ["notchi-prueba", "7", "0"],
            "lo pedido, antes de parar"
        );
    }

    #[test]
    fn a_worker_that_does_not_stop_in_time_is_let_go() {
        let (w, news, ended) = worker(SHORT, Duration::from_secs(2));
        let started = Instant::now();
        drop(w);
        let took = started.elapsed();
        assert!(took >= SHORT && took < Duration::from_secs(1), "{took:?}");
        assert!(!ended.load(SeqCst));
        // Suelto, acaba igual.
        assert_eq!(news.iter().last().as_deref(), Some("0"));
        assert!(ended.load(SeqCst));
    }

    #[test]
    fn a_worker_that_already_ended_is_not_waited_for() {
        let w = Worker::start("notchi-prueba", "prueba", 0u8, LONG, |_, _| {}).unwrap();
        std::thread::sleep(SHORT);
        let started = Instant::now();
        drop(w);
        assert!(started.elapsed() < LONG / 2);
    }

    #[test]
    fn waiting_gives_the_message_the_timeout_or_the_end() {
        let (tx, rx) = mpsc::channel();
        tx.send(1).unwrap();
        assert_eq!(recv_within(&rx, Some(Duration::ZERO)), Ok(1), "lo que ya esperaba, aun sin plazo");
        assert_eq!(recv_within(&rx, Some(SHORT)), Err(RecvTimeoutError::Timeout));
        tx.send(2).unwrap();
        assert_eq!(recv_within(&rx, None), Ok(2));
        drop(tx);
        assert_eq!(recv_within(&rx, None), Err(RecvTimeoutError::Disconnected));
        assert_eq!(recv_within(&rx, Some(LONG)), Err(RecvTimeoutError::Disconnected));
    }
}
