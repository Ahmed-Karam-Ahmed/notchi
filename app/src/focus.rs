//! Tomar el teclado prestado y devolverlo, con Windows (D290). A quién se
//! devuelve lo decide `notchi_core::focus`; aquí se le pregunta a Windows, se
//! trae la ventana al frente y se apunta en el log: solo la clase, ni el título
//! ni el programa.

use crate::sys::{self, class_name, cloaked};
use notchi_core::focus::{rank, Back, Desk, Loan, Look, RANKS};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GetDesktopWindow, GetForegroundWindow, GetLastActivePopup, GetShellWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

/// El teclado que toma `ours` (el notch, o la auxiliar para el menú).
pub struct Keyboard {
    ours: HWND,
    loan: Loan<HWND>,
}

impl Keyboard {
    pub fn new(ours: HWND) -> Self {
        Self {
            ours,
            loan: Loan::default(),
        }
    }

    /// Si lo tiene ahora.
    pub fn held(&self) -> bool {
        unsafe { GetForegroundWindow() == self.ours }
    }

    /// Si no se le debe a nadie.
    #[cfg(test)]
    pub fn owes_nothing(&self) -> bool {
        self.loan == Loan::default()
    }

    /// Apunta de quién es ahora, sin tomarlo.
    pub fn note(&mut self) {
        self.loan.take(&Windows(self.ours));
    }

    /// Lo toma para `what`, apuntando de quién era.
    pub fn take(&mut self, what: &str) {
        let from = self.loan.take(&Windows(self.ours));
        let accepted = unsafe { SetForegroundWindow(self.ours).as_bool() };
        let from = from.map_or("no other window".to_string(), class_name);
        if accepted || self.held() {
            crate::pinfo!("focus: taken for {what}, from {from}");
        } else {
            // Sin aviso: al menú le pasa si Windows no ve un clic detrás.
            crate::pinfo!("focus: Windows did not give it for {what}; it stays with {from}");
        }
    }

    /// Lo devuelve, si aún lo tiene.
    pub fn give_back(&mut self) {
        let back = self.loan.give_back(&mut Windows(self.ours));
        self.report(back);
    }

    /// Lo da a otra ventana: Windows lo dejó aquí sin que nadie lo pidiera.
    pub fn pass_on(&mut self) {
        crate::pinfo!("focus: Windows left it here");
        let back = self.loan.pass_on(&mut Windows(self.ours));
        self.report(back);
    }

    fn report(&self, back: Back<HWND>) {
        match back {
            Back::Elsewhere => crate::pinfo!("focus: already in another window"),
            Back::Lender(w) => crate::pinfo!("focus: back to {}", class_name(w)),
            Back::Other(w) => crate::pinfo!("focus: no window to go back to; given to {}", class_name(w)),
            Back::Stuck => crate::pwarn!("focus: Windows did not accept any window; it stays here"),
        }
    }
}

/// Las ventanas de Windows, para la que toma el teclado.
struct Windows(HWND);

impl Desk for Windows {
    type Window = HWND;

    fn front(&self) -> Option<HWND> {
        let w = unsafe { GetForegroundWindow() };
        (!w.is_invalid()).then_some(w)
    }

    /// También la de otro notch: con el teclado en uno y pasando a otro, se
    /// devuelve a quien lo prestó, y a un notch nunca se le da (D342).
    fn ours(&self, w: HWND) -> bool {
        w == self.0 || crate::window::is_notch(w)
    }

    fn usable(&self, w: HWND) -> bool {
        unsafe { IsWindow(w).as_bool() && IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() && cloaked(w) == 0 && takes_keys(w) }
    }

    fn popup(&self, w: HWND) -> HWND {
        unsafe { GetLastActivePopup(w) }
    }

    /// Las que saldrían en Alt+Tab, de delante atrás, y al final el escritorio
    /// (`core::focus::rank`).
    fn others(&self) -> Vec<HWND> {
        let mut all = sys::windows();
        let shell = pid(unsafe { GetShellWindow() });
        all.retain(|&w| self.usable(w));
        let ranked: Vec<_> = all.into_iter().map(|w| (w, rank(look(w, shell)))).collect();
        // Una pasada por tanda, sin ordenar: 6 KB menos de exe.
        let mut out: Vec<HWND> = Vec::new();
        for r in 0..RANKS {
            out.extend(ranked.iter().filter(|x| x.1 == Some(r)).map(|x| x.0));
        }
        out.push(unsafe { GetDesktopWindow() });
        out
    }

    fn bring(&mut self, w: HWND) -> bool {
        // Windows puede decir que sí y dejarlo donde estaba.
        unsafe { SetForegroundWindow(w).as_bool() && !self.ours(GetForegroundWindow()) }
    }
}

/// `shell`: el proceso que hace de escritorio (0, ninguno).
fn look(w: HWND, shell: u32) -> Look {
    let pid = pid(w);
    if pid == unsafe { GetCurrentProcessId() } {
        // Ni se le pregunta el título: a una propia le llegaría un mensaje.
        return Look {
            own: true,
            ..Look::default()
        };
    }
    unsafe {
        let style = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
        let mut r = RECT::default();
        let _ = GetWindowRect(w, &mut r);
        Look {
            own: false,
            inert: style & WS_EX_NOACTIVATE.0 != 0 || r.left >= r.right || r.top >= r.bottom || IsHungAppWindow(w).as_bool(),
            titled: GetWindowTextLengthW(w) > 0,
            tool: style & WS_EX_TOOLWINDOW.0 != 0,
            topmost: style & WS_EX_TOPMOST.0 != 0,
            // Una capa que deja pasar los clics no tapa nada.
            covers: style & WS_EX_TRANSPARENT.0 == 0 && covers(w, &r),
            shell: shell != 0 && pid == shell,
        }
    }
}

/// Si `r`, de la ventana `w`, tapa su pantalla entera.
fn covers(w: HWND, r: &RECT) -> bool {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let known = unsafe { GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool();
    let m = mi.rcMonitor;
    known && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
}

/// Si un diálogo no la tiene bloqueada. Que responda no cuenta: para Windows
/// está colgada cualquiera que lleve 5 s sin mirar sus mensajes, aunque solo
/// esté ocupada.
fn takes_keys(w: HWND) -> bool {
    unsafe { IsWindowEnabled(w).as_bool() }
}

/// El proceso de una ventana; 0 si no existe.
fn pid(w: HWND) -> u32 {
    sys::window_thread(w).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};

    // Sin enseñar ninguna ventana ni tomar el foco: solo se pregunta.
    fn hidden() -> HWND {
        hidden_of(w!("STATIC"))
    }

    fn hidden_of(class: PCWSTR) -> HWND {
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .expect("ventana")
    }

    #[test]
    fn a_hidden_or_closed_window_does_not_get_the_keyboard() {
        let (desk, w) = (Windows(HWND::default()), hidden());
        assert!(!desk.usable(w), "escondida");
        assert!(!desk.others().contains(&w));
        unsafe { DestroyWindow(w) }.unwrap();
        assert!(!desk.usable(w), "cerrada");
        assert!(!desk.usable(HWND::default()));
    }

    #[test]
    fn the_desktop_is_the_last_one() {
        let all = Windows(HWND::default()).others();
        assert_eq!(all.last(), Some(&unsafe { GetDesktopWindow() }));
    }

    #[test]
    fn the_log_names_a_window_only_by_its_class() {
        let w = hidden();
        let said = class_name(w);
        unsafe { DestroyWindow(w) }.unwrap();
        assert_eq!(said, "Static");
    }

    #[test]
    fn a_window_blocked_by_a_dialog_does_not_take_keys() {
        let w = hidden();
        let before = takes_keys(w);
        unsafe {
            let _ = EnableWindow(w, false);
        }
        let blocked = takes_keys(w);
        unsafe { DestroyWindow(w) }.unwrap();
        assert!(before && !blocked);
    }

    #[test]
    fn another_notch_is_ours_too() {
        crate::window::register_quiet_classes();
        let notch = crate::window::ISLAND_CLASS;
        let (this, other, foreign) = (hidden_of(notch), hidden_of(notch), hidden());
        let desk = Windows(this);
        let ours = [this, other, foreign].map(|w| desk.ours(w));
        for w in [this, other, foreign] {
            unsafe { DestroyWindow(w) }.unwrap();
        }
        assert_eq!(ours, [true, true, false]);
    }

    #[test]
    fn a_busy_window_still_takes_keys() {
        // Su hilo no mira los mensajes: a los 5 s, Windows la da por colgada.
        let (made, window) = std::sync::mpsc::channel();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let owner = std::thread::spawn(move || {
            let w = hidden();
            made.send(w.0 as isize).unwrap();
            let _ = wait.recv();
            unsafe { DestroyWindow(w) }.unwrap();
        });
        let w = HWND(window.recv().unwrap() as _);
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !unsafe { IsHungAppWindow(w) }.as_bool() && std::time::Instant::now() < limit {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let (hung, takes) = (unsafe { IsHungAppWindow(w) }.as_bool(), takes_keys(w));
        drop(done);
        owner.join().unwrap();
        assert!(hung, "Windows no la dio por colgada en 20 s");
        assert!(takes);
    }

    #[test]
    fn a_window_of_ours_is_never_the_next_one() {
        // Como Configuración o las novedades: del mismo proceso que el notch.
        let w = hidden();
        let seen = look(w, 0);
        unsafe { DestroyWindow(w) }.unwrap();
        assert!(seen.own);
        assert_eq!(rank(seen), None);
    }

    #[test]
    fn only_a_window_as_big_as_its_screen_covers_it() {
        let desktop = unsafe { GetDesktopWindow() };
        let mut r = RECT::default();
        unsafe { GetWindowRect(desktop, &mut r) }.unwrap();
        assert!(covers(desktop, &r));
        r.bottom -= 1;
        assert!(!covers(desktop, &r));
    }
}
