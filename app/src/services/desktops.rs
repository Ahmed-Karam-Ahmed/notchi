//! Los escritorios virtuales de Windows y las ventanas de cada uno (spec de
//! escritorios, 8 y 9; D361).
//!
//! El hilo `notchi-desktops` vive solo mientras la página se ve: nace al
//! enseñarse, lee una vez y duerme hasta que pasa algo. Lo que lo despierta son
//! los avisos de ventana (una pasa delante, o Windows esconde o enseña alguna por
//! un cambio de escritorio) y, además, el de la clave del registro donde Windows
//! guarda la lista y los nombres; ese no llegó en la prueba al cambiar de
//! escritorio (sonda del 2026-12-24), así que no se cuenta con él. Sin sondeo: con
//! todo quieto no despierta.
//!
//! Los títulos y los nombres son del usuario: van a la página y a ningún otro
//! sitio. Al log, solo cuántos.

use crate::events::{AppEvent, EventSink};
use crate::sys::{self, ComInit};
use notchi_core::desktops::{parse_current, parse_ids, Board, Cloak, DesktopId, Place, Reading, Seen};
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Owned, Result as WinResult, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, TYPE_E_ELEMENTNOTFOUND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Dwm::DWM_CLOAKED_APP;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Registry::{
    RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetShellWindow, IsIconic, MsgWaitForMultipleObjectsEx, PeekMessageW, CHILDID_SELF, EVENT_OBJECT_CLOAKED,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, MSG, MWMO_INPUTAVAILABLE, OBJID_WINDOW, PM_REMOVE, QS_ALLINPUT,
    WINEVENT_SKIPOWNPROCESS,
};

/// Lo mínimo entre dos lecturas: lo que pasa en medio se junta en una al final.
const PACE: Duration = Duration::from_millis(250);
/// Mientras se va a otro escritorio se lee a este ritmo sin esperar avisos: entre
/// dos vacíos puede no llegar ninguno. Dura lo que el viaje (`core::desktops`,
/// `TRIP_S` como mucho).
const TRAVEL: Duration = Duration::from_millis(50);
/// Donde Windows guarda la lista, el actual y los nombres. No es una API: solo se
/// lee, y sin ella los escritorios se deducen de las ventanas.
const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");

/// El hilo, mientras la página se ve. Al soltarlo termina, también a media
/// lectura; no se le espera, porque quien lo suelta es el hilo de la interfaz.
pub struct DesktopsService {
    stop: Arc<Event>,
    travel: Arc<Event>,
}

impl DesktopsService {
    pub fn start(sink: EventSink) -> Option<Self> {
        let stop = Arc::new(Event::new(true)?);
        let travel = Arc::new(Event::new(true)?);
        let theirs = (stop.clone(), travel.clone());
        std::thread::Builder::new()
            .name("notchi-desktops".into())
            .spawn(move || run(&theirs.0, &theirs.1, &sink))
            .map_err(|e| crate::pwarn!("desktops: no thread ({e})"))
            .ok()?;
        Some(Self { stop, travel })
    }

    /// Empieza o acaba un viaje a otro escritorio: mientras dura, se lee sin
    /// esperar a que nada avise.
    pub fn travel(&self, on: bool) {
        if on {
            self.travel.set();
        } else {
            self.travel.clear();
        }
    }
}

impl Drop for DesktopsService {
    fn drop(&mut self) {
        self.stop.set();
        crate::pdebug!("desktops: stopped");
    }
}

/// Un evento de Windows, que se cierra al soltarlo.
struct Event(Owned<HANDLE>);
// Un evento se puede usar desde cualquier hilo.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    /// `latched`: se queda puesto hasta el final; si no, se apaga al atenderlo.
    fn new(latched: bool) -> Option<Self> {
        let event = unsafe { CreateEventW(None, latched, false, PCWSTR::null()) };
        event.ok().map(|h| Self(unsafe { Owned::new(h) }))
    }

    fn set(&self) {
        let _ = unsafe { SetEvent(*self.0) };
    }

    fn clear(&self) {
        let _ = unsafe { ResetEvent(*self.0) };
    }

    fn is_set_within(&self, t: Duration) -> bool {
        unsafe { WaitForSingleObject(*self.0, t.as_millis() as u32) != WAIT_TIMEOUT }
    }
}

fn run(stop: &Event, travel: &Event, sink: &EventSink) {
    crate::services::background_thread();
    let _com = ComInit::sta();
    let manager: Option<IVirtualDesktopManager> = unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok();
    let hook = |range| sys::window_events(range, Some(on_window), (0, 0), WINEVENT_SKIPOWNPROCESS);
    // Los avisos de ventana de los demás programas, en la cola de este hilo.
    let hooks = [
        hook((EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND)),
        hook((EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)),
    ];
    let hooked = hooks.iter().all(|h| !h.is_invalid());
    if manager.is_none() || !hooked {
        crate::pwarn!(
            "desktops: the page may be wrong or late (manager {}, hooks {})",
            manager.is_some(),
            hooked
        );
    }
    let changed = Event::new(false);
    let key = Key::open();
    let mut last: Option<Arc<Board>> = None;
    watch(stop, travel, changed.as_ref(), PACE, |fired| {
        // Antes de leer: un cambio a media lectura pide otra. Y solo si el de
        // antes ya saltó, que vale una vez: si no, se amontonarían.
        if let (true, Some(k), Some(e)) = (fired, &key, &changed) {
            k.notify(e);
        }
        let Some(reading) = read(manager.as_ref(), key.as_ref(), stop) else {
            return false;
        };
        let board = Arc::new(Board::new(reading));
        if last.is_none() {
            crate::pinfo!("{}", summary(&board));
        }
        if last.as_ref() != Some(&board) {
            sink.send(AppEvent::Desktops(board.clone()));
            last = Some(board);
        }
        true
    });
}

/// Lo que va al log: ni nombres, ni títulos, ni programas.
fn summary(b: &Board) -> String {
    let windows: usize = b.desktops.iter().map(|d| d.windows.len()).sum();
    format!("desktops: {} desktops, {windows} windows, listed: {}", b.desktops.len(), b.ordered)
}

/// Llama a `look` al empezar y cada vez que hay algo nuevo, con `pace` de por
/// medio como poco, hasta que lo paren o `look` diga que no; con `travel` puesto,
/// cada [`TRAVEL`], haya algo nuevo o no. Le dice si toca volver a pedir el aviso
/// de `changed`: al empezar, y cuando ha saltado.
fn watch(stop: &Event, travel: &Event, changed: Option<&Event>, pace: Duration, mut look: impl FnMut(bool) -> bool) {
    let mut handles = vec![*stop.0, *travel.0];
    handles.extend(changed.map(|e| *e.0));
    let mut fired = true;
    loop {
        // Lo que ya esperaba en la cola lo cubre esta lectura.
        pump();
        let started = Instant::now();
        if !look(fired) {
            return;
        }
        fired = false;
        // COM atiende mensajes mientras se lee: un aviso que llegó entonces ya
        // no está en la cola, y sin mirarlo aquí se perdería.
        let mut due = WOKEN.take();
        while !due {
            let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            match r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize {
                0 => return,
                1 => due = true,
                n if n < handles.len() => (fired, due) = (true, true),
                n if n == handles.len() => due = pump(),
                _ => return,
            }
        }
        // Un viaje que empieza en medio de la espera la corta.
        let left = pace.saturating_sub(started.elapsed()).as_millis() as u32;
        let r = unsafe { WaitForMultipleObjects(&handles[..2], false, left) };
        if r == WAIT_OBJECT_0 || (r != WAIT_TIMEOUT && stop.is_set_within(TRAVEL.saturating_sub(started.elapsed()))) {
            return;
        }
    }
}

thread_local! {
    /// Llegó un aviso de ventana.
    static WOKEN: Cell<bool> = const { Cell::new(false) };
}

/// Vacía la cola del hilo; `true` si había algún aviso de ventana.
fn pump() -> bool {
    let mut m = MSG::default();
    while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&m) };
    }
    WOKEN.take()
}

unsafe extern "system" fn on_window(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if !hwnd.is_invalid() && object == OBJID_WINDOW.0 && child == CHILDID_SELF as i32 {
        WOKEN.set(true);
    }
}

struct Key(Owned<HKEY>);

impl Key {
    fn open() -> Option<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, KEY, 0, KEY_READ, &mut key) }.ok().ok()?;
        Some(Self(unsafe { Owned::new(key) }))
    }

    /// Un aviso en `event` con el próximo cambio de la lista, del actual o de un
    /// nombre. Vale una vez.
    fn notify(&self, event: &Event) {
        let what = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        let _ = unsafe { RegNotifyChangeKeyValue(*self.0, true, what, *event.0, true) };
    }

    fn bytes(&self, value: PCWSTR) -> Vec<u8> {
        let mut buf = vec![0u8; 4096];
        let mut len = buf.len() as u32;
        let out = Some(buf.as_mut_ptr() as *mut _);
        let r = unsafe { RegGetValueW(*self.0, PCWSTR::null(), value, RRF_RT_REG_BINARY, None, out, Some(&mut len)) };
        buf.truncate(if r.is_ok() { len as usize } else { 0 });
        buf
    }

    fn name(&self, id: DesktopId) -> Option<String> {
        let mut buf = [0u16; 512];
        let mut len = std::mem::size_of_val(&buf) as u32;
        let sub = HSTRING::from(format!(r"Desktops\{}", id.key()));
        let out = Some(buf.as_mut_ptr() as *mut _);
        let r = unsafe { RegGetValueW(*self.0, &sub, w!("Name"), RRF_RT_REG_SZ, None, out, Some(&mut len)) };
        r.ok().ok()?;
        Some(sys::text(&buf))
    }
}

/// Una lectura entera, o `None` si la pararon por el camino.
fn read(manager: Option<&IVirtualDesktopManager>, key: Option<&Key>, stop: &Event) -> Option<Reading> {
    let mut r = Reading::default();
    if let Some(k) = key {
        r.listed = parse_ids(&k.bytes(w!("VirtualDesktopIDs")));
        r.current = parse_current(&k.bytes(w!("CurrentVirtualDesktop")));
        for id in &r.listed {
            r.names.extend(k.name(*id).map(|n| (*id, n)));
        }
    }
    // El escritorio con sus iconos no es una ventana abierta, sea del shell que
    // sea; el de Rusty Files es de herramienta y ya no sale (visto el 2026-12-24).
    let shell = unsafe { GetShellWindow() };
    for w in crate::shell::desktop_windows() {
        if stop.is_set_within(Duration::ZERO) {
            return None;
        }
        if w.hwnd == shell {
            continue;
        }
        r.windows.push(Seen {
            hwnd: w.hwnd.0 as isize,
            pid: w.pid,
            app: w.app,
            title: w.info.title,
            place: manager.map_or(Place::Unknown, |m| place(unsafe { m.GetWindowDesktopId(w.hwnd) })),
            here: manager.and_then(|m| Some(unsafe { m.IsWindowOnCurrentVirtualDesktop(w.hwnd) }.ok()?.as_bool())),
            minimized: unsafe { IsIconic(w.hwnd) }.as_bool(),
            cloak: cloak(w.cloaked),
        });
    }
    Some(r)
}

/// Un id a cero se pasa tal cual: `core::desktops` sabe qué es.
fn place(r: WinResult<GUID>) -> Place {
    match r {
        Ok(id) => Place::On(desktop_id(id)),
        Err(e) if e.code() == TYPE_E_ELEMENTNOTFOUND => Place::Nowhere,
        Err(_) => Place::Unknown,
    }
}

/// Con los bytes como en el registro.
fn desktop_id(g: GUID) -> DesktopId {
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&g.data1.to_le_bytes());
    b[4..6].copy_from_slice(&g.data2.to_le_bytes());
    b[6..8].copy_from_slice(&g.data3.to_le_bytes());
    b[8..].copy_from_slice(&g.data4);
    DesktopId(b)
}

fn cloak(by: u32) -> Cloak {
    match by {
        0 => Cloak::No,
        by if by & DWM_CLOAKED_APP != 0 => Cloak::App,
        _ => Cloak::Shell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchi_core::desktops::{Desktop, Label, Window};

    #[test]
    fn a_window_and_the_registry_name_a_desktop_the_same() {
        let g = GUID::from_u128(0xaa509086_5ca9_4c25_8f95_589d3c07b48a);
        assert_eq!(desktop_id(g).key(), "{AA509086-5CA9-4C25-8F95-589D3C07B48A}");
        assert_eq!(place(Ok(GUID::zeroed())), Place::On(DesktopId::default()));
        assert_eq!(place(Err(TYPE_E_ELEMENTNOTFOUND.into())), Place::Nowhere);
        assert_eq!(place(Err(windows::Win32::Foundation::E_FAIL.into())), Place::Unknown);
    }

    #[test]
    fn who_hides_a_window() {
        assert_eq!(
            [0, 1, 2, 3, 4].map(cloak),
            [Cloak::No, Cloak::App, Cloak::Shell, Cloak::App, Cloak::Shell]
        );
    }

    #[test]
    fn the_log_says_how_many_and_nothing_else() {
        let window = Window {
            hwnd: 7,
            pid: 8,
            app: "secreto.exe".into(),
            title: "Título secreto".into(),
            minimized: false,
        };
        let b = Board {
            desktops: vec![Desktop {
                id: DesktopId([3; 16]),
                label: Label::Name("Nombre secreto".into()),
                windows: vec![window],
            }],
            current: Some(0),
            ordered: true,
        };
        assert_eq!(summary(&b), "desktops: 1 desktops, 1 windows, listed: true");
        // Y todo lo que este archivo manda al log es eso o un aviso fijo.
        let code = include_str!("desktops.rs").split("#[cfg(test)]").next().unwrap();
        let logged: Vec<&str> = code.lines().map(str::trim).filter(|l| l.contains("crate::p")).collect();
        assert_eq!(logged.len(), 4, "{logged:?}");
        assert!(logged.contains(&r#"crate::pdebug!("desktops: stopped");"#));
        let bare: String = code.split_whitespace().collect();
        assert!(
            bare.contains(r#"(manager{},hooks{})",manager.is_some(),hooked);"#) && bare.contains("lethooked=hooks.iter().all("),
            "solo dos sí o no"
        );
        assert!(code.contains(r#"crate::pinfo!("{}", summary(&board));"#));
    }

    /// Sin ningún viaje.
    fn quiet() -> Event {
        Event::new(true).unwrap()
    }

    #[test]
    fn during_a_trip_it_reads_without_waiting_and_then_sleeps_again() {
        let (stop, travel) = (Event::new(true).unwrap(), quiet());
        let looks = std::sync::atomic::AtomicU32::new(0);
        let count = || looks.load(std::sync::atomic::Ordering::SeqCst);
        std::thread::scope(|s| {
            s.spawn(|| {
                watch(&stop, &travel, None, Duration::from_secs(30), |_| {
                    looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    true
                })
            });
            std::thread::sleep(Duration::from_millis(150));
            let still = count();
            travel.set();
            std::thread::sleep(Duration::from_millis(500));
            travel.clear();
            std::thread::sleep(Duration::from_millis(120));
            let moving = count();
            std::thread::sleep(Duration::from_millis(300));
            let after = count();
            stop.set();
            assert_eq!(still, 1);
            assert!((4..=13).contains(&moving), "{moving} en medio segundo");
            assert_eq!(after, moving, "acabado el viaje, a dormir");
        });
    }

    /// `watch` en su hilo; devuelve las lecturas que dio.
    fn looks(pace: Duration, act: impl FnOnce(&Event, &Event)) -> u32 {
        let (stop, changed) = (Arc::new(Event::new(true).unwrap()), Arc::new(Event::new(false).unwrap()));
        let theirs = (stop.clone(), changed.clone());
        let t = std::thread::spawn(move || {
            let mut n = 0;
            watch(&theirs.0, &quiet(), Some(&theirs.1), pace, |_| {
                n += 1;
                true
            });
            n
        });
        act(&stop, &changed);
        stop.set();
        t.join().unwrap()
    }

    #[test]
    fn it_reads_once_and_sleeps_until_something_changes() {
        assert_eq!(looks(PACE, |_, _| std::thread::sleep(Duration::from_millis(120))), 1);
        let n = looks(Duration::from_millis(10), |_, changed| {
            std::thread::sleep(Duration::from_millis(100));
            changed.set();
            std::thread::sleep(Duration::from_millis(100));
        });
        assert_eq!(n, 2);
    }

    /// Llama a `f` y pone `stop` al rato: si `f` se queda durmiendo, acaba.
    fn or_stop(stop: &Event, f: impl FnOnce()) {
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                stop.set();
            });
            f();
        });
    }

    #[test]
    fn a_window_that_changes_in_the_middle_of_a_reading_asks_for_another() {
        // Lo que hace COM al atender la cola mientras contesta: el aviso ya no
        // está en ella, solo queda apuntado.
        let stop = Event::new(true).unwrap();
        let mut n = 0;
        or_stop(&stop, || {
            watch(&stop, &quiet(), None, Duration::ZERO, |_| {
                n += 1;
                WOKEN.set(n == 1);
                true
            })
        });
        assert_eq!(n, 2);
    }

    #[test]
    fn the_registry_is_asked_again_only_after_it_answered() {
        let (stop, changed) = (Event::new(true).unwrap(), Event::new(false).unwrap());
        let mut asked = Vec::new();
        or_stop(&stop, || {
            watch(&stop, &quiet(), Some(&changed), Duration::ZERO, |fired| {
                asked.push(fired);
                match asked.len() {
                    1 | 3 => WOKEN.set(true),
                    2 => changed.set(),
                    _ => {}
                }
                true
            })
        });
        assert_eq!(asked, [true, false, true, false], "una ventana no la vuelve a pedir");
    }

    #[test]
    fn a_storm_of_changes_is_read_at_its_pace() {
        let t0 = Instant::now();
        let n = looks(Duration::from_millis(100), |_, changed| {
            for _ in 0..60 {
                changed.set();
                std::thread::sleep(Duration::from_millis(5));
            }
            // La última queda recogida.
            std::thread::sleep(Duration::from_millis(150));
        });
        let most = t0.elapsed().as_millis() as u32 / 100 + 2;
        assert!((3..=most).contains(&n), "{n} lecturas, como mucho {most}");
    }

    #[test]
    fn it_ends_when_told_also_in_the_middle_of_a_reading() {
        let stop = Event::new(true).unwrap();
        stop.set();
        assert!(read(None, None, &stop).is_none_or(|r| r.windows.is_empty()));
        let mut n = 0;
        watch(&stop, &quiet(), None, PACE, |_| {
            n += 1;
            true
        });
        assert_eq!(n, 1, "acaba sin esperar a nada");
    }

    #[test]
    fn a_real_reading_makes_sense() {
        // La lista de verdad, si este Windows la enseña: sin nombres en el error.
        let Some(key) = Key::open() else { return };
        let stop = Event::new(true).unwrap();
        let r = read(None, Some(&key), &stop).unwrap();
        let b = Board::new(r);
        assert!(b.current.is_none_or(|c| c < b.desktops.len()), "{}", summary(&b));
    }
}
