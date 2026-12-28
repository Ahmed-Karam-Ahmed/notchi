//! Lo que llega a una ventana mientras la app está prestada (un bucle de
//! mensajes anidado) y hay que devolverle al soltarla. Cada mensaje vuelve a
//! la ventana a la que iba: con la auxiliar y un notch por pantalla, otra no
//! sabría qué hacer con él (A26 del ROADMAP).

/// Lo más que se recuerda. No se llega nunca con mensajes de verdad: los
/// iguales se guardan una vez.
pub const CAP: usize = 64;

/// Un mensaje de Windows, sin los tipos de Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub window: isize,
    pub msg: u32,
    pub wp: usize,
    pub lp: isize,
}

/// Los mensajes y los frames perdidos, y si cambiaron las pantallas.
#[derive(Debug, Default)]
pub struct Missed {
    messages: Vec<Message>,
    frames: Vec<isize>,
    screens: bool,
}

impl Missed {
    pub const fn new() -> Self {
        Self {
            messages: Vec::new(),
            frames: Vec::new(),
            screens: false,
        }
    }

    /// Recuerda un mensaje. Uno igual para la misma ventana cuenta una vez, y
    /// en el sitio del último: si se bloquea, se desbloquea y se bloquea, lo
    /// que queda es bloqueado.
    pub fn note(&mut self, m: Message) {
        self.messages.retain(|x| *x != m);
        if self.messages.len() < CAP {
            self.messages.push(m);
        }
    }

    /// Recuerda que esa ventana no pudo pintar su frame.
    pub fn note_frame(&mut self, window: isize) {
        if !self.frames.contains(&window) {
            self.frames.push(window);
        }
    }

    /// Recuerda que cambió algo de las pantallas, sin el mensaje: el suyo
    /// lleva a veces un puntero que después no vale.
    pub fn note_screens(&mut self) {
        self.screens = true;
    }

    /// Si hay que repasar las pantallas; queda olvidado.
    pub fn take_screens(&mut self) -> bool {
        std::mem::take(&mut self.screens)
    }

    /// Los mensajes, en su orden; la cola queda vacía.
    pub fn take(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.messages)
    }

    /// Las ventanas con un frame perdido; quedan olvidadas.
    pub fn take_frames(&mut self) -> Vec<isize> {
        std::mem::take(&mut self.frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELPER: isize = 1;
    const NOTCH: isize = 2;
    const OTHER: isize = 3;
    const TIMER: u32 = 0x113;
    const EVENT: u32 = 0x8001;

    fn m(window: isize, msg: u32, wp: usize) -> Message {
        Message { window, msg, wp, lp: 0 }
    }

    #[test]
    fn a_missed_message_goes_back_to_its_window() {
        // El icono de la bandeja llegaba a la ventana del notch, que no lo
        // atiende (A26).
        let mut q = Missed::new();
        let tray = Message {
            lp: 0x205,
            ..m(HELPER, 0x8003, 1)
        };
        q.note(tray);
        q.note(m(NOTCH, TIMER, 1));
        assert_eq!(q.take(), [tray, m(NOTCH, TIMER, 1)]);
        assert!(q.take().is_empty());
    }

    #[test]
    fn a_click_on_the_tray_icon_is_not_the_move_before_it() {
        // El gesto va en `lp`; `wp` es siempre el número del icono.
        let mut q = Missed::new();
        let tray = |lp: isize| Message {
            lp,
            ..m(HELPER, 0x8003, 1)
        };
        let (moved, down, up) = (tray(0x200), tray(0x201), tray(0x202));
        for x in [moved, moved, down, up] {
            q.note(x);
        }
        assert_eq!(q.take(), [moved, down, up]);
    }

    #[test]
    fn the_last_state_is_the_one_that_stays() {
        // Bloquear, desbloquear y bloquear: al acabar, la sesión está
        // bloqueada.
        let mut q = Missed::new();
        let (lock, unlock) = (m(HELPER, 0x2b1, 7), m(HELPER, 0x2b1, 8));
        for x in [lock, unlock, lock] {
            q.note(x);
        }
        assert_eq!(q.take(), [unlock, lock]);
    }

    #[test]
    fn two_windows_do_not_share_a_missed_frame() {
        let mut q = Missed::new();
        q.note_frame(NOTCH);
        q.note_frame(NOTCH);
        assert_eq!(q.take_frames(), [NOTCH]);
        assert!(q.take_frames().is_empty());
        q.note_frame(NOTCH);
        q.note_frame(OTHER);
        assert_eq!(q.take_frames(), [NOTCH, OTHER]);
    }

    #[test]
    fn a_change_of_screens_is_remembered_once() {
        let mut q = Missed::new();
        assert!(!q.take_screens());
        q.note_screens();
        q.note_screens();
        assert!(q.take_screens());
        assert!(!q.take_screens());
        assert!(q.take().is_empty(), "no ocupa sitio en la cola");
    }

    #[test]
    fn the_same_message_for_two_windows_is_two_messages() {
        let mut q = Missed::new();
        q.note(m(NOTCH, TIMER, 1));
        q.note(m(OTHER, TIMER, 1));
        q.note(m(NOTCH, TIMER, 1));
        assert_eq!(q.take(), [m(OTHER, TIMER, 1), m(NOTCH, TIMER, 1)]);
    }

    #[test]
    fn a_timer_that_keeps_firing_does_not_push_the_rest_out() {
        // Sin atender, un temporizador de un disparo vuelve a vencer: antes
        // llenaba la cola, y ahora los eventos de los servicios van en ella.
        let mut q = Missed::new();
        for _ in 0..500 {
            q.note(m(HELPER, TIMER, 10));
        }
        q.note(m(HELPER, EVENT, 0));
        assert_eq!(q.take(), [m(HELPER, TIMER, 10), m(HELPER, EVENT, 0)]);
    }

    #[test]
    fn the_queue_has_a_cap() {
        let mut q = Missed::new();
        for i in 0..200 {
            q.note(m(HELPER, EVENT, i));
        }
        let kept = q.take();
        assert_eq!(kept.len(), 64);
        assert_eq!(kept[63].wp, 63, "se quedan los primeros");
    }
}
