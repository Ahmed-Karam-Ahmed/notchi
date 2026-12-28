//! Entrar y salir de pantalla completa por el gancho del shell
//! (`RegisterShellHookWindow`), para cuando el shell no admite AppBars: Rusty
//! Files en lugar del Explorador (D184).
//!
//! El gancho trae también cada ventana que se crea, se cierra o cambia de
//! título, y no se puede filtrar en el origen. Por eso va en su propio hilo y
//! con un ritmo máximo: atiende el primer mensaje al momento, vacía la cola y
//! no vuelve a mirar en [`PACE`]. Con ventanas naciendo y muriendo sin parar
//! despierta una vez por segundo; sin nada, duerme. El hilo de la interfaz
//! solo se entera de lo que le importa.

use crate::events::{SendHwnd, WM_APP_SHELL_FULLSCREEN};
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, PeekMessageW, PostMessageW, PostThreadMessageW, RegisterShellHookWindow,
    RegisterWindowMessageW, HWND_MESSAGE, MSG, PM_REMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_QUIT,
};

/// Lo mínimo entre dos vistazos a la cola: es lo más que puede tardar en
/// notarse F11 si justo antes otra ventana hizo ruido.
const PACE: Duration = Duration::from_secs(1);

/// Los códigos con los que Windows avisa al shell de que una ventana cubre su
/// monitor o deja de cubrirlo. No están en los SDK; comprobados en Windows 11
/// 26300 (D184).
const HSHELL_FULLSCREENENTER: usize = 53;
const HSHELL_FULLSCREENEXIT: usize = 54;

/// El hilo del gancho; al soltarlo termina (como mucho [`PACE`] después).
pub struct ShellHook {
    thread: u32,
}

impl ShellHook {
    /// Manda `WM_APP_SHELL_FULLSCREEN` a `target` cuando una ventana entra o
    /// sale de pantalla completa. `None` si Windows no pone el gancho.
    pub fn start(target: SendHwnd) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("notchi-shell-hook".into())
            .spawn(move || {
                crate::services::background_thread();
                let hook = register();
                let _ = tx.send(hook.map(|_| unsafe { GetCurrentThreadId() }));
                let Some((hwnd, msg)) = hook else { return };
                pump(msg, PACE, || unsafe {
                    let _ = PostMessageW(target.hwnd(), WM_APP_SHELL_FULLSCREEN, WPARAM(0), LPARAM(0));
                });
                // Con la ventana se va su registro.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            })
            .ok()?;
        rx.recv().ok().flatten().map(|thread| Self { thread })
    }
}

impl Drop for ShellHook {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

/// Una ventana oculta del hilo actual apuntada al gancho, y el mensaje con el
/// que llega.
fn register() -> Option<(HWND, u32)> {
    unsafe {
        let msg = RegisterWindowMessageW(w!("SHELLHOOK"));
        let hwnd = hidden_window()?;
        if msg != 0 && RegisterShellHookWindow(hwnd).as_bool() {
            return Some((hwnd, msg));
        }
        let _ = DestroyWindow(hwnd);
        None
    }
}

/// De solo mensajes: el gancho le llega igual (comprobado, D184) y no recibe
/// los avisos que otros programas mandan a todas las ventanas y esperan, a los
/// que este hilo tardaría en contestar mientras descansa.
fn hidden_window() -> Option<HWND> {
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("Static"),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            None,
            None,
        )
    }
    .ok()
}

fn is_full_screen(code: usize) -> bool {
    matches!(code, HSHELL_FULLSCREENENTER | HSHELL_FULLSCREENEXIT)
}

/// Atiende la cola del hilo hasta `WM_QUIT`: `signal` una vez por vistazo si
/// alguno de los mensajes `hook` era de pantalla completa, y a descansar
/// `pace`. Devuelve los vistazos que dio.
fn pump(hook: u32, pace: Duration, mut signal: impl FnMut()) -> u32 {
    let mut m = MSG::default();
    let mut looks = 0;
    while unsafe { GetMessageW(&mut m, None, 0, 0) }.0 > 0 {
        looks += 1;
        let mut full = false;
        loop {
            if m.message == WM_QUIT {
                return looks;
            }
            if m.message == hook {
                full |= is_full_screen(m.wParam.0);
            } else {
                unsafe { DispatchMessageW(&m) };
            }
            if !unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
        }
        if full {
            signal();
        }
        std::thread::sleep(pace);
    }
    looks
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const HOOK: u32 = 0xC123;

    /// `pump` en su hilo, con una ventana; al acabar, los vistazos y los avisos.
    fn running(pace: Duration, act: impl FnOnce(HWND)) -> (u32, u32) {
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let hwnd = hidden_window().unwrap();
            tx.send((SendHwnd::new(hwnd), unsafe { GetCurrentThreadId() })).unwrap();
            let mut signals = 0;
            let looks = pump(HOOK, pace, || signals += 1);
            (looks, signals)
        });
        let (hwnd, thread) = rx.recv().unwrap();
        act(hwnd.hwnd());
        unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        t.join().unwrap()
    }

    fn post(hwnd: HWND, code: usize) {
        unsafe { PostMessageW(hwnd, HOOK, WPARAM(code), LPARAM(0)) }.unwrap();
    }

    #[test]
    fn only_full_screen_codes_count() {
        assert!(is_full_screen(53) && is_full_screen(54));
        // Ventanas creadas, cerradas, activadas, con otro título, que parpadean.
        for code in [1, 2, 4, 6, 16, 0x8004, 0x8006] {
            assert!(!is_full_screen(code), "{code}");
        }
    }

    #[test]
    fn a_storm_of_windows_does_not_wake_it_every_time() {
        // 100 mensajes en 500 ms o más, con descansos de 200 ms.
        let t0 = Instant::now();
        let (looks, signals) = running(Duration::from_millis(200), |h| {
            for _ in 0..100 {
                post(h, 6);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let most = t0.elapsed().as_millis() as u32 / 200 + 2;
        assert!(looks <= most, "{looks} vistazos, como mucho {most}");
        assert_eq!(signals, 0);
    }

    #[test]
    fn full_screen_in_the_middle_of_the_noise_is_told_once() {
        let (_, signals) = running(Duration::from_millis(100), |h| {
            for code in [6, 53, 6, 2] {
                post(h, code);
            }
            std::thread::sleep(Duration::from_millis(400));
        });
        assert_eq!(signals, 1);
    }
}
