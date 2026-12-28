//! A quién devuelve Notchi el teclado (D290).
//!
//! Notchi solo lo toma cuando el usuario pulsa un campo de texto, el
//! planificador o el menú de la bandeja, y lo devuelve al soltarlo. Aquí se
//! decide a qué ventana; preguntar a Windows y traerla al frente es de la app
//! ([`Desk`]).

/// Las ventanas del escritorio, como las ve quien pide el teclado.
pub trait Desk {
    type Window: Copy + PartialEq;

    /// La que está en primer plano. Puede no haber ninguna.
    fn front(&self) -> Option<Self::Window>;
    /// Si es la que toma prestado el teclado, o la de otro notch: entre ellos
    /// no se lo prestan (D342).
    fn ours(&self, w: Self::Window) -> bool;
    /// Si se ve y admite el teclado: ni cerrada, ni escondida, ni minimizada,
    /// ni bloqueada por un diálogo. Una ocupada que no responde aún sirve: el
    /// usuario estaba en ella, y lo tecleado le llega cuando acaba.
    fn usable(&self, w: Self::Window) -> bool;
    /// La última que se usó de `w` y sus diálogos; ella misma si no tiene.
    fn popup(&self, w: Self::Window) -> Self::Window;
    /// Las demás a las que se puede dar, de la mejor a la peor. Nunca una de
    /// Notchi: Configuración, la bienvenida y las novedades solo pasan delante
    /// si el usuario las pulsa.
    fn others(&self) -> Vec<Self::Window>;
    /// La trae al frente; si Windows lo aceptó.
    fn bring(&mut self, w: Self::Window) -> bool;
}

/// Cómo es una ventana que se ve, para saber si darle el teclado.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// De Notchi.
    pub own: bool,
    /// No quiere el teclado, no hay nada que ver en ella o no responde: para
    /// elegir una por el usuario, mejor otra.
    pub inert: bool,
    /// Con título: sin él no sale en Alt+Tab.
    pub titled: bool,
    /// De herramienta: fuera de Alt+Tab.
    pub tool: bool,
    /// Fijada encima de las demás.
    pub topmost: bool,
    /// Tapa su pantalla entera.
    pub covers: bool,
    /// Del programa que hace de escritorio (Explorer, Rusty Files).
    pub shell: bool,
}

/// En qué tanda va, de la mejor (0) a la peor (`RANKS - 1`): las normales, las
/// fijadas encima (un vídeo en una esquina) y el escritorio. `None`: a ninguna.
/// Una fijada encima que tapa su pantalla (un juego) va con las normales: las de
/// detrás no se ven.
pub fn rank(w: Look) -> Option<u8> {
    match w {
        Look { own: true, .. } | Look { inert: true, .. } => None,
        Look { tool: false, .. } => w.titled.then_some((w.topmost && !w.covers) as u8),
        // El escritorio es una ventana de herramienta; la barra de tareas
        // también, pero va encima.
        Look { shell, topmost, .. } => (shell && !topmost).then_some(2),
    }
}

/// Cuántas tandas hay.
pub const RANKS: u8 = 3;

/// Cómo acabó una devolución.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back<W> {
    /// El teclado ya no era nuestro: el usuario cambió de ventana.
    Elsewhere,
    /// A la ventana que lo tenía.
    Lender(W),
    /// Esa ya no servía, o no había ninguna: a otra que se ve.
    Other(W),
    /// Windows no aceptó ninguna: el teclado sigue en Notchi.
    Stuck,
}

/// El teclado que se tomó prestado, y de quién.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loan<W> {
    lender: Option<W>,
}

impl<W> Default for Loan<W> {
    fn default() -> Self {
        Self { lender: None }
    }
}

/// Lo que hay que hacer tras cambiar de manos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    Nothing,
    /// Lo tenemos sin haberlo pedido: al cerrarse la ventana de delante,
    /// Windows se lo da a veces al notch, que lo tuvo hace poco.
    PassOn,
    /// Lo pedimos y ya no lo tenemos: el usuario se fue a otra ventana.
    Lost,
}

/// `held`: si el teclado es nuestro; `wanted`: si lo pidió el usuario.
pub fn settle(held: bool, wanted: bool) -> Settle {
    match (held, wanted) {
        (true, false) => Settle::PassOn,
        (false, true) => Settle::Lost,
        _ => Settle::Nothing,
    }
}

impl<W: Copy + PartialEq> Loan<W> {
    /// Nos lo dio Windows, no el usuario: no se le debe a nadie en concreto.
    pub fn pass_on(&mut self, desk: &mut impl Desk<Window = W>) -> Back<W> {
        self.lender = None;
        self.give_back(desk)
    }

    /// Apunta quién tiene el teclado, justo antes de tomarlo. Si ya es nuestro,
    /// sigue siendo de quien lo prestó la primera vez.
    pub fn take(&mut self, desk: &impl Desk<Window = W>) -> Option<W> {
        let front = desk.front();
        if !front.is_some_and(|w| desk.ours(w)) {
            self.lender = front;
        }
        self.lender
    }

    /// Lo devuelve, si aún es nuestro: a quien lo prestó o, si ya no puede ser,
    /// a la siguiente ventana que se ve. Quedárselo dejaría al usuario
    /// tecleando en el vacío.
    pub fn give_back(&mut self, desk: &mut impl Desk<Window = W>) -> Back<W> {
        let lender = self.lender.take();
        if !desk.front().is_some_and(|w| desk.ours(w)) {
            return Back::Elsewhere;
        }
        // Con un diálogo abierto, quien atiende es el diálogo.
        let heir = lender.and_then(|w| [desk.popup(w), w].into_iter().find(|w| desk.usable(*w)));
        if let Some(w) = heir {
            if desk.bring(w) {
                return Back::Lender(w);
            }
        }
        for w in desk.others() {
            if Some(w) != lender && !desk.ours(w) && desk.bring(w) {
                return Back::Other(w);
            }
        }
        Back::Stuck
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTCH: u32 = 1;
    /// El de otra pantalla.
    const OTHER_NOTCH: u32 = 3;
    const EDITOR: u32 = 10;
    const BROWSER: u32 = 11;
    /// Una ventana de Notchi: no sale entre las demás.
    const SETTINGS: u32 = 2;
    const DIALOG: u32 = 100;

    /// Un escritorio de mentira: las ventanas que se ven, de delante atrás.
    struct Fake {
        front: Option<u32>,
        seen: Vec<u32>,
        /// Las que Windows no deja traer al frente.
        denied: Vec<u32>,
        /// Las bloqueadas por un diálogo.
        deaf: Vec<u32>,
        /// Las que no responden.
        busy: Vec<u32>,
        /// El diálogo abierto de una ventana.
        dialog: Option<(u32, u32)>,
    }

    impl Fake {
        fn new(front: Option<u32>) -> Self {
            Self {
                front,
                seen: vec![EDITOR, BROWSER],
                denied: vec![],
                deaf: vec![],
                busy: vec![],
                dialog: None,
            }
        }
    }

    impl Desk for Fake {
        type Window = u32;
        fn front(&self) -> Option<u32> {
            self.front
        }
        fn ours(&self, w: u32) -> bool {
            w == NOTCH || w == OTHER_NOTCH
        }
        fn usable(&self, w: u32) -> bool {
            (w == NOTCH || self.seen.contains(&w)) && !self.deaf.contains(&w)
        }
        fn popup(&self, w: u32) -> u32 {
            self.dialog.filter(|d| d.0 == w).map_or(w, |d| d.1)
        }
        fn others(&self) -> Vec<u32> {
            self.seen
                .iter()
                .copied()
                .filter(|w| *w != SETTINGS && !self.deaf.contains(w) && !self.busy.contains(w))
                .collect()
        }
        fn bring(&mut self, w: u32) -> bool {
            let ok = !self.denied.contains(&w);
            if ok {
                self.front = Some(w);
            }
            ok
        }
    }

    /// Un campo pulsado con `front` delante: el notch tiene ya el teclado.
    fn typing(front: Option<u32>) -> (Loan<u32>, Fake) {
        let (mut loan, mut desk) = (Loan::default(), Fake::new(front));
        loan.take(&desk);
        desk.front = Some(NOTCH);
        (loan, desk)
    }

    #[test]
    fn the_keyboard_goes_back_to_whoever_had_it() {
        let (mut loan, mut desk) = typing(Some(BROWSER));
        assert_eq!(loan.give_back(&mut desk), Back::Lender(BROWSER));
        assert_eq!(desk.front, Some(BROWSER));
    }

    #[test]
    fn with_no_window_in_front_the_notch_does_not_keep_it() {
        let (mut loan, mut desk) = typing(None);
        assert_eq!(loan.give_back(&mut desk), Back::Other(EDITOR));
        assert_eq!(desk.front, Some(EDITOR));
    }

    #[test]
    fn a_window_closed_hidden_or_minimized_meanwhile_gives_way_to_the_next() {
        let (mut loan, mut desk) = typing(Some(EDITOR));
        desk.seen.retain(|w| *w != EDITOR);
        assert_eq!(loan.give_back(&mut desk), Back::Other(BROWSER));
    }

    #[test]
    fn a_window_with_a_dialog_open_gives_the_keyboard_to_the_dialog() {
        let (mut loan, mut desk) = typing(Some(BROWSER));
        desk.seen.push(DIALOG);
        desk.dialog = Some((BROWSER, DIALOG));
        desk.deaf = vec![BROWSER];
        assert_eq!(loan.give_back(&mut desk), Back::Lender(DIALOG));
        // Un diálogo que ya no se ve no se lo quita a la suya.
        let (mut loan, mut desk) = typing(Some(BROWSER));
        desk.dialog = Some((BROWSER, DIALOG));
        assert_eq!(loan.give_back(&mut desk), Back::Lender(BROWSER));
    }

    #[test]
    fn a_blocked_window_gives_way_to_the_next() {
        let (mut loan, mut desk) = typing(Some(BROWSER));
        desk.deaf = vec![BROWSER];
        assert_eq!(loan.give_back(&mut desk), Back::Other(EDITOR));
    }

    #[test]
    fn a_busy_window_gets_it_back_but_is_never_the_next() {
        let (mut loan, mut desk) = typing(Some(BROWSER));
        desk.busy = vec![BROWSER, EDITOR];
        assert_eq!(loan.give_back(&mut desk), Back::Lender(BROWSER));
        let (mut loan, mut desk) = typing(None);
        desk.busy = vec![EDITOR];
        assert_eq!(loan.give_back(&mut desk), Back::Other(BROWSER));
    }

    #[test]
    fn a_window_of_ours_only_gets_it_back_if_the_user_was_there() {
        // Las novedades, abiertas solas: al cerrarse la de delante, no pasan.
        let (mut loan, mut desk) = (Loan::default(), Fake::new(Some(NOTCH)));
        desk.seen = vec![SETTINGS, BROWSER];
        assert_eq!(loan.pass_on(&mut desk), Back::Other(BROWSER));
        // Configuración, con el usuario en ella: vuelve a ella.
        let (mut loan, mut desk) = typing(Some(SETTINGS));
        desk.seen = vec![BROWSER, SETTINGS];
        assert_eq!(loan.give_back(&mut desk), Back::Lender(SETTINGS));
        // `others` no es la única que lo impide: tampoco sale de la lista.
        let ours = Look {
            own: true,
            titled: true,
            ..Look::default()
        };
        assert_eq!(rank(ours), None);
    }

    #[test]
    fn asking_twice_does_not_make_the_notch_its_own_lender() {
        let (mut loan, mut desk) = typing(Some(BROWSER));
        assert_eq!(loan.take(&desk), Some(BROWSER));
        assert_eq!(loan.give_back(&mut desk), Back::Lender(BROWSER));
        // Y sin nadie antes, tampoco: ya lo tenía al pulsar el campo.
        let (mut loan, mut desk) = (Loan::default(), Fake::new(Some(NOTCH)));
        assert_eq!(loan.take(&desk), None);
        assert_eq!(loan.give_back(&mut desk), Back::Other(EDITOR));
    }

    #[test]
    fn focus_goes_back_to_the_window_before_the_first() {
        // Del planificador de un notch al del otro: el primero devuelve el
        // teclado al cerrarse, y el segundo lo toma de quien lo tenía antes.
        let (mut first, mut desk) = typing(Some(BROWSER));
        assert_eq!(first.give_back(&mut desk), Back::Lender(BROWSER));
        let mut second = Loan::default();
        assert_eq!(second.take(&desk), Some(BROWSER));
        desk.front = Some(OTHER_NOTCH);
        assert_eq!(second.give_back(&mut desk), Back::Lender(BROWSER));
        // Si el primero no pudo soltarlo, el segundo no se lo debe a él.
        let (_, desk) = typing(Some(BROWSER));
        let mut second = Loan::default();
        assert_eq!(second.take(&desk), None);
        let mut desk = Fake {
            front: Some(OTHER_NOTCH),
            seen: vec![OTHER_NOTCH, NOTCH, EDITOR],
            ..desk
        };
        assert_eq!(second.give_back(&mut desk), Back::Other(EDITOR));
    }

    #[test]
    fn nothing_moves_if_the_user_went_to_another_window() {
        for now in [Some(EDITOR), None] {
            let (mut loan, mut desk) = typing(Some(BROWSER));
            desk.front = now;
            assert_eq!(loan.give_back(&mut desk), Back::Elsewhere);
            assert_eq!(desk.front, now);
        }
    }

    #[test]
    fn one_that_windows_refuses_is_not_the_end() {
        let (mut loan, mut desk) = typing(Some(EDITOR));
        desk.denied = vec![EDITOR];
        assert_eq!(loan.give_back(&mut desk), Back::Other(BROWSER));
        let (mut loan, mut desk) = typing(Some(EDITOR));
        desk.denied = vec![EDITOR, BROWSER];
        assert_eq!(loan.give_back(&mut desk), Back::Stuck);
    }

    #[test]
    fn the_next_one_is_what_alt_tab_shows_and_then_the_desktop() {
        let w = Look {
            titled: true,
            ..Look::default()
        };
        assert_eq!(rank(w), Some(0));
        assert_eq!(rank(Look { titled: false, ..w }), None);
        let pinned = Look { topmost: true, ..w };
        assert_eq!(rank(pinned), Some(1));
        assert_eq!(rank(Look { covers: true, ..pinned }), Some(0), "un juego a pantalla completa");
        // El de Rusty Files puede no tener título.
        let desktop = Look {
            titled: false,
            tool: true,
            shell: true,
            covers: true,
            ..w
        };
        assert_eq!(rank(desktop), Some(RANKS - 1));
        // La barra de tareas, una ventanita de herramienta ajena y las que no
        // atienden el teclado, nunca.
        assert_eq!(rank(Look { topmost: true, ..desktop }), None);
        assert_eq!(rank(Look { shell: false, ..desktop }), None);
        assert_eq!(rank(Look { inert: true, ..w }), None);
        // Una carpeta abierta es del mismo programa que el escritorio, pero es
        // una ventana como las demás.
        assert_eq!(rank(Look { shell: true, ..w }), Some(0));
    }

    #[test]
    fn a_keyboard_nobody_asked_for_goes_to_the_next_window() {
        assert_eq!(settle(true, false), Settle::PassOn);
        // El de un préstamo viejo no cuenta: ya no es el de delante.
        let (mut loan, mut desk) = typing(Some(BROWSER));
        assert_eq!(loan.pass_on(&mut desk), Back::Other(EDITOR));
    }

    #[test]
    fn what_changes_hands_as_expected_needs_nothing() {
        assert_eq!(settle(true, true), Settle::Nothing, "escribiendo");
        assert_eq!(settle(false, false), Settle::Nothing, "ya devuelto");
        assert_eq!(settle(false, true), Settle::Lost, "el usuario pulsó otra ventana");
    }

    #[test]
    fn a_loan_is_paid_once() {
        // Un préstamo nuevo sin nadie delante no usa la ventana del anterior.
        let (mut loan, mut desk) = typing(Some(BROWSER));
        loan.give_back(&mut desk);
        desk.front = Some(NOTCH);
        assert_eq!(loan.take(&desk), None);
    }
}
