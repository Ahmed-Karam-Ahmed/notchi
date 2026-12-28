//! Qué pantallas con notch están tapadas por algo a pantalla completa (D93),
//! sin llamadas a Windows: quien vigila (`services::fullscreen`) trae cómo
//! está cada ventana y aquí se decide, una vez por señal y para todas (D350).

/// Una ventana frente a una pantalla. Por defecto, una que no está en ella.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Ocupa la pantalla entera, y no es de Notchi ni del shell.
    pub spans: bool,
    /// Y además sin marco ni maximizar: a pantalla completa por sí sola.
    pub covers: bool,
    /// Está en esa pantalla.
    pub here: bool,
}

/// Lo que dice el shell, que es de todo el sistema y no de una pantalla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shell {
    #[default]
    Quiet,
    /// Hay algo a pantalla completa, sin decir dónde.
    FullScreen,
    Presentation,
}

/// Por qué está tapada una pantalla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// La ventana en primer plano la cubre.
    Front,
    /// La que la cubría sigue ahí y se trabaja en otra pantalla.
    Kept,
    /// Lo dice el shell, y la ventana en primer plano la ocupa.
    Shell,
    Presentation,
}

/// Una pantalla con notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watched {
    /// Su asa.
    pub display: isize,
    /// `None`: no está tapada.
    pub why: Option<Why>,
    /// La ventana que la cubre por sí sola; 0 si ninguna.
    pub by: isize,
}

/// Las pantallas con notch y lo que se sabe de cada una.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    on: Vec<Watched>,
    missed: bool,
}

impl Cover {
    /// Mira todas otra vez. `displays` son las que tienen notch ahora: de una
    /// que ya no está se olvida todo. `front` es la ventana en primer plano
    /// (0: ninguna); `look`, cómo está una ventana frente a una pantalla;
    /// `shell` se pregunta solo si hace falta.
    ///
    /// Sin respuesta de `look`, Windows ya no conoce el asa de esa pantalla (al
    /// acoplar el portátil o al despertar un monitor): lo que se sabía de ella
    /// se queda hasta que llegue la nueva ([`Cover::missed`]).
    ///
    /// Una pantalla está tapada si:
    /// 1. la cubre la ventana en primer plano;
    /// 2. se trabaja en otra y la que la cubría sigue cubriéndola: un vídeo a
    ///    la izquierda cuenta mientras se escribe a la derecha;
    /// 3. Windows está en modo presentación, que es de todas; o
    /// 4. el shell dice que hay algo a pantalla completa y la ventana en primer
    ///    plano la ocupa entera, aunque tenga marco o esté maximizada. El shell
    ///    no dice dónde: si ya se sabe de otra pantalla tapada, habla de ella.
    pub fn judge(&mut self, displays: &[isize], front: isize, shell: &dyn Fn() -> Shell, look: &dyn Fn(isize, isize) -> Option<Look>) {
        let mut looks = Vec::with_capacity(displays.len());
        let mut now = Vec::with_capacity(displays.len());
        for &display in displays {
            let before = self.on.iter().find(|w| w.display == display).copied();
            let Some(seen) = look(front, display) else {
                looks.push(None);
                now.push(before.unwrap_or(Watched { display, why: None, by: 0 }));
                continue;
            };
            let front_look = match front {
                // Sin ventana en primer plano, con un solo notch se da por
                // libre, como siempre; con más, lo que se veía sigue igual.
                0 => Look {
                    here: displays.len() == 1,
                    ..Default::default()
                },
                _ => seen,
            };
            let by = before.map_or(0, |w| w.by);
            let (why, by) = if front_look.covers {
                (Some(Why::Front), front)
            } else if by != 0 && by != front && !front_look.here && look(by, display).is_some_and(|l| l.covers) {
                (Some(Why::Kept), by)
            } else {
                (None, by)
            };
            looks.push(Some(front_look));
            now.push(Watched { display, why, by });
        }
        self.missed = looks.contains(&None);
        let known = now.iter().any(|w| w.why.is_some());
        if now.iter().any(|w| w.why.is_none()) {
            let shell = shell();
            for (w, l) in now.iter_mut().zip(looks).filter(|(w, _)| w.why.is_none()) {
                let Some(l) = l else { continue };
                w.why = match shell {
                    Shell::Presentation => Some(Why::Presentation),
                    Shell::FullScreen if l.spans && l.here && !known => Some(Why::Shell),
                    _ => None,
                };
                if w.why.is_none() {
                    w.by = 0;
                }
            }
        }
        self.on = now;
    }

    /// Con un solo notch, que cambie de pantalla no cambia lo que se sabe hasta
    /// que algo haga mirar otra vez: `true`, y no hay más que hacer. Salvo que
    /// una señal llegara con el asa de antes, ya sin valor: hay que mirar.
    pub fn follow(&mut self, displays: &[isize]) -> bool {
        match (&mut self.on[..], displays) {
            ([one], [now]) => {
                one.display = *now;
                !self.missed
            }
            _ => false,
        }
    }

    /// Alguna de las pantallas no se pudo mirar la última vez.
    pub fn missed(&self) -> bool {
        self.missed
    }

    /// Si ya se miró `display` alguna vez y se sigue vigilando.
    pub fn knows(&self, display: isize) -> bool {
        self.on.iter().any(|w| w.display == display)
    }

    /// De `display`, recién llegada, solo se sabe qué ventana puede cubrirla:
    /// si lo hace, lo dice [`Cover::judge`]. Así, un notch que nace debajo de
    /// un vídeo no espera a que el usuario pase por él.
    pub fn suspect(&mut self, display: isize, window: isize) {
        self.on.push(Watched {
            display,
            why: None,
            by: window,
        });
    }

    pub fn covers(&self, display: isize) -> bool {
        self.why(display).is_some()
    }

    pub fn why(&self, display: isize) -> Option<Why> {
        self.on.iter().find(|w| w.display == display).and_then(|w| w.why)
    }

    pub fn displays(&self) -> &[Watched] {
        &self.on
    }

    /// Si `window` es una de las que cubren una pantalla.
    pub fn kept(&self, window: isize) -> bool {
        window != 0 && self.on.iter().any(|w| w.by == window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::cover_edge;

    const LEFT: isize = 1;
    const RIGHT: isize = 2;
    const VIDEO: isize = 10;
    const EDITOR: isize = 20;
    const GAME: isize = 30;

    /// Un escritorio: en qué pantalla está cada ventana y si la cubre o solo la
    /// ocupa.
    #[derive(Default)]
    struct Desk {
        windows: Vec<(isize, isize, Look)>,
        front: isize,
        shell: Shell,
        /// Las asas que Windows ya no conoce.
        gone: Vec<isize>,
    }

    fn full() -> Look {
        Look {
            spans: true,
            covers: true,
            here: true,
        }
    }

    fn plain() -> Look {
        Look {
            here: true,
            ..Default::default()
        }
    }

    fn maximized() -> Look {
        Look { covers: false, ..full() }
    }

    impl Desk {
        fn put(&mut self, window: isize, display: isize, look: Look) {
            self.windows.retain(|w| w.0 != window);
            self.windows.push((window, display, look));
            self.front = window;
        }

        fn close(&mut self, window: isize) {
            self.windows.retain(|w| w.0 != window);
        }

        /// Las tapadas, tras mirar `displays`.
        fn seen(&self, cover: &mut Cover, displays: &[isize]) -> Vec<isize> {
            let look = |w: isize, d: isize| {
                let found = self.windows.iter().find(|x| x.0 == w && x.1 == d);
                found.map_or(Look::default(), |x| x.2)
            };
            cover.judge(displays, self.front, &|| self.shell, &|w, d| {
                (!self.gone.contains(&d)).then(|| look(w, d))
            });
            displays.iter().copied().filter(|&d| cover.covers(d)).collect()
        }
    }

    #[test]
    fn one_display_behaves_as_before() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        assert!(d.seen(&mut c, &[LEFT]).is_empty(), "sin ninguna ventana");
        d.put(EDITOR, LEFT, maximized());
        assert!(d.seen(&mut c, &[LEFT]).is_empty(), "maximizada no es a pantalla completa");
        // Salvo que el shell lo diga.
        d.shell = Shell::FullScreen;
        assert_eq!(d.seen(&mut c, &[LEFT]), [LEFT]);
        assert_eq!(c.why(LEFT), Some(Why::Shell));
        d.shell = Shell::Quiet;
        d.put(VIDEO, LEFT, full());
        assert_eq!(d.seen(&mut c, &[LEFT]), [LEFT]);
        assert!(c.kept(VIDEO) && !c.kept(EDITOR) && !c.kept(0));
        // Otra ventana delante, en la misma pantalla.
        d.put(EDITOR, LEFT, plain());
        assert!(d.seen(&mut c, &[LEFT]).is_empty() && !c.kept(VIDEO));
        // En otra sin notch, el vídeo sigue contando.
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT]);
        d.put(EDITOR, RIGHT, plain());
        assert_eq!(d.seen(&mut c, &[LEFT]), [LEFT]);
        // Ninguna en primer plano.
        d.front = 0;
        assert!(d.seen(&mut c, &[LEFT]).is_empty());
    }

    #[test]
    fn a_video_on_the_left_covers_only_the_left() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        // Tampoco si el shell avisa, que no dice de cuál habla.
        d.shell = Shell::FullScreen;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
    }

    #[test]
    fn what_the_shell_says_is_for_the_display_of_the_front_window() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.shell = Shell::FullScreen;
        // Con marco y sobre las dos, pero en la izquierda.
        d.windows = vec![
            (EDITOR, LEFT, maximized()),
            (
                EDITOR,
                RIGHT,
                Look {
                    here: false,
                    ..maximized()
                },
            ),
        ];
        d.front = EDITOR;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
    }

    #[test]
    fn it_still_counts_while_working_on_the_right() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT, RIGHT]);
        d.put(EDITOR, RIGHT, plain());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        assert_eq!(c.why(LEFT), Some(Why::Kept));
        // Maximizada en una pantalla sin barra la ocupa entera: lo que dice el
        // shell es por el vídeo.
        d.shell = Shell::FullScreen;
        d.put(EDITOR, RIGHT, maximized());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        // Al cerrar la de la derecha puede no quedar ninguna en primer plano.
        d.close(EDITOR);
        d.front = 0;
        d.shell = Shell::Quiet;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        d.close(VIDEO);
        assert!(d.seen(&mut c, &[LEFT, RIGHT]).is_empty());
    }

    #[test]
    fn two_at_once() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT, RIGHT]);
        d.put(GAME, RIGHT, full());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT, RIGHT]);
        assert!(c.kept(VIDEO) && c.kept(GAME));
        // Una sola ventana sobre las dos.
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.windows = vec![(GAME, LEFT, full()), (GAME, RIGHT, Look { here: false, ..full() })];
        d.front = GAME;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT, RIGHT]);
    }

    #[test]
    fn leaving_one_frees_only_that_one() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT, RIGHT]);
        d.put(GAME, RIGHT, full());
        d.seen(&mut c, &[LEFT, RIGHT]);
        // F11 en la de la derecha: la misma ventana, ya sin cubrir.
        d.put(GAME, RIGHT, plain());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        d.put(VIDEO, LEFT, plain());
        assert!(d.seen(&mut c, &[LEFT, RIGHT]).is_empty());
    }

    #[test]
    fn presentation_mode_covers_all() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(EDITOR, RIGHT, plain());
        d.shell = Shell::Presentation;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT, RIGHT]);
        // También con una ya tapada por lo suyo.
        d.put(VIDEO, LEFT, full());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT, RIGHT]);
        d.shell = Shell::Quiet;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
    }

    #[test]
    fn unplugging_the_covered_one_forgets_it() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT, RIGHT]);
        d.put(EDITOR, RIGHT, plain());
        d.close(VIDEO);
        assert!(d.seen(&mut c, &[RIGHT]).is_empty());
        assert!(!c.kept(VIDEO) && !c.covers(LEFT) && c.displays().len() == 1);
        // Al volver, empieza de cero.
        assert!(d.seen(&mut c, &[LEFT, RIGHT]).is_empty());
    }

    /// Lo que oyen las reglas de pantalla completa en cada paso.
    fn heard(c: &mut Cover, d: &Desk, displays: &[isize], before: &mut usize) -> Option<bool> {
        let now = d.seen(c, displays).len();
        cover_edge(std::mem::replace(before, now), now)
    }

    #[test]
    fn two_films_do_not_fire_twice() {
        let (mut c, mut d, mut n) = (Cover::default(), Desk::default(), 0);
        d.put(VIDEO, LEFT, full());
        assert_eq!(heard(&mut c, &d, &[LEFT, RIGHT], &mut n), Some(true));
        d.put(GAME, RIGHT, full());
        assert_eq!(heard(&mut c, &d, &[LEFT, RIGHT], &mut n), None);
        d.put(GAME, RIGHT, plain());
        assert_eq!(heard(&mut c, &d, &[LEFT, RIGHT], &mut n), None, "queda la otra");
        d.close(VIDEO);
        assert_eq!(heard(&mut c, &d, &[LEFT, RIGHT], &mut n), Some(false));
    }

    #[test]
    fn unplugging_the_last_covered_one_fires_off() {
        let (mut c, mut d, mut n) = (Cover::default(), Desk::default(), 0);
        d.put(VIDEO, LEFT, full());
        assert_eq!(heard(&mut c, &d, &[LEFT, RIGHT], &mut n), Some(true));
        d.put(EDITOR, RIGHT, plain());
        assert_eq!(heard(&mut c, &d, &[RIGHT], &mut n), Some(false));
        assert_eq!(heard(&mut c, &d, &[RIGHT], &mut n), None);
    }

    #[test]
    fn a_notch_born_under_a_video_knows_it() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.put(EDITOR, RIGHT, plain());
        assert!(d.seen(&mut c, &[RIGHT]).is_empty());
        assert!(c.knows(RIGHT) && !c.knows(LEFT));
        // Enciende las dos desde la derecha, con el vídeo en la izquierda.
        c.suspect(LEFT, VIDEO);
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        // La sospecha sola no basta.
        let mut c = Cover::default();
        c.suspect(LEFT, EDITOR);
        assert!(d.seen(&mut c, &[LEFT, RIGHT]).is_empty() && !c.kept(EDITOR));
    }

    #[test]
    fn the_only_notch_takes_what_is_known_with_it() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        assert!(!c.follow(&[LEFT]), "sin haber mirado nada");
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT]);
        d.put(EDITOR, RIGHT, plain());
        // Windows le da otra asa a la misma pantalla.
        const AGAIN: isize = 3;
        assert!(c.follow(&[AGAIN]) && c.covers(AGAIN) && c.kept(VIDEO));
        d.windows.push((VIDEO, AGAIN, full()));
        assert_eq!(d.seen(&mut c, &[AGAIN]), [AGAIN], "el vídeo sigue ahí");
        assert!(!c.follow(&[LEFT, RIGHT]));
    }

    #[test]
    fn a_signal_before_the_new_handle_changes_nothing() {
        const AGAIN: isize = 3;
        // Con el vídeo delante, trabajando en otra pantalla o sin ninguna
        // ventana en primer plano.
        for front in [VIDEO, EDITOR, 0] {
            let (mut c, mut d) = (Cover::default(), Desk::default());
            d.put(VIDEO, LEFT, full());
            d.seen(&mut c, &[LEFT]);
            assert!(!c.missed());
            d.put(EDITOR, RIGHT, plain());
            d.windows.push((VIDEO, AGAIN, full()));
            (d.gone, d.front) = (vec![LEFT], front);
            assert_eq!(d.seen(&mut c, &[LEFT]), [LEFT], "el vídeo no se da por ido ({front})");
            assert!(c.missed() && c.kept(VIDEO));
            assert!(!c.follow(&[AGAIN]), "hay que mirar una vez");
            assert!(c.covers(AGAIN) && !c.covers(LEFT));
        }
        // Lo que se cerró entretanto se nota al mirar esa vez.
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.seen(&mut c, &[LEFT]);
        d.close(VIDEO);
        d.gone = vec![LEFT];
        assert_eq!(d.seen(&mut c, &[LEFT]), [LEFT]);
        assert!(!c.follow(&[AGAIN]) && d.seen(&mut c, &[AGAIN]).is_empty());
        assert!(!c.missed() && c.follow(&[LEFT]), "ya se miró");
        // Y lo que empezó.
        d.gone = vec![LEFT];
        d.put(VIDEO, AGAIN, full());
        assert!(d.seen(&mut c, &[LEFT]).is_empty());
        assert!(!c.follow(&[AGAIN]));
        assert_eq!(d.seen(&mut c, &[AGAIN]), [AGAIN]);
    }

    #[test]
    fn with_two_only_the_lost_handle_waits() {
        let (mut c, mut d) = (Cover::default(), Desk::default());
        d.put(VIDEO, LEFT, full());
        d.put(GAME, RIGHT, full());
        c.suspect(LEFT, VIDEO);
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT, RIGHT]);
        d.gone = vec![LEFT];
        d.put(GAME, RIGHT, plain());
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
        // Ni el modo presentación dice nada de una que no se puede mirar.
        d.gone = vec![RIGHT];
        d.shell = Shell::Presentation;
        assert_eq!(d.seen(&mut c, &[LEFT, RIGHT]), [LEFT]);
    }

    /// La regla de antes de D350 para el único notch, tal cual: `culprit` es la
    /// ventana que lo tapaba.
    fn before(culprit: &mut isize, front: isize, shell: Shell, look: &dyn Fn(isize) -> Look) -> bool {
        let fg = match front {
            0 => Look {
                here: true,
                ..Look::default()
            },
            w => look(w),
        };
        if fg.covers {
            *culprit = front;
            return true;
        }
        if shell == Shell::Presentation || (fg.spans && fg.here && shell == Shell::FullScreen) {
            return true;
        }
        if !fg.here && *culprit != 0 && *culprit != front && look(*culprit).covers {
            return true;
        }
        *culprit = 0;
        false
    }

    /// Con un solo notch, la regla de ahora dice lo que decía la de antes, tras
    /// cualquier serie de señales: aquí, 200 000 con ventanas al azar.
    #[test]
    fn one_notch_is_judged_as_before() {
        const LOOKS: [fn() -> Look; 5] = [full, maximized, plain, Look::default, || Look { here: false, ..full() }];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut any = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 33) as usize % n
        };
        let (mut c, mut culprit) = (Cover::default(), 0);
        let mut seen = [0; 2];
        for step in 0..200_000 {
            let looks = [0; 3].map(|_| LOOKS[any(LOOKS.len())]());
            let look = |w: isize| looks[w as usize / 10 - 1];
            let front = [0, VIDEO, EDITOR, GAME][any(4)];
            let shell = [Shell::Quiet, Shell::Quiet, Shell::FullScreen, Shell::Presentation][any(4)];
            let kept = culprit;
            let old = before(&mut culprit, front, shell, &look);
            c.judge(&[LEFT], front, &|| shell, &|w, _| {
                Some(if w == 0 { Look::default() } else { look(w) })
            });
            assert_eq!(c.covers(LEFT), old, "{step}: {front} {shell:?} {looks:?}, antes {kept}");
            assert_eq!(c.displays()[0].by, culprit, "{step}: {front} {shell:?} {looks:?}, antes {kept}");
            seen[usize::from(old)] += 1;
        }
        assert!(seen.iter().all(|&n| n > 20_000), "{seen:?}");
    }

    #[test]
    fn the_shell_is_asked_only_when_a_display_is_in_doubt() {
        let mut c = Cover::default();
        let asked = std::cell::Cell::new(0);
        let shell = || {
            asked.set(asked.get() + 1);
            Shell::Quiet
        };
        c.judge(&[LEFT], VIDEO, &shell, &|_, _| Some(full()));
        assert_eq!(asked.get(), 0);
        c.judge(&[LEFT, RIGHT], EDITOR, &shell, &|_, _| Some(plain()));
        assert_eq!(asked.get(), 1, "una vez para todas");
    }
}
