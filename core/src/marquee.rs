//! El título que no cabe se desplaza una vez (D248): espera, corre hasta el
//! final, se para a leerlo, vuelve al principio y se queda quieto, con "…".
//! Nunca en bucle: quien lo pinta pide frames mientras [`step`] dice que se
//! mueve, unos pocos mientras espera y ninguno después.

/// Lo que se espera antes de empezar y al llegar al final, en segundos.
const WAIT: f64 = 1.2;
const END: f64 = 1.0;
/// Lo que corre (dp por segundo) y lo que tarda como mucho en llegar al final:
/// uno larguísimo corre más.
const SPEED: f64 = 36.0;
const LONGEST: f64 = 12.0;
/// Lo que tarda en volver.
const BACK: f64 = 0.5;
/// Frames por segundo que bastan mientras espera.
pub const WAIT_FPS: f64 = 8.0;

/// Cómo está el texto en un momento de su pasada.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Quieto en el principio: antes de empezar (`true`) o ya para siempre.
    Start(bool),
    /// Quieto en el final, a esta distancia del principio.
    End(f32),
    /// En marcha, a esta distancia del principio.
    Moving(f32),
}

/// Cómo está a los `t` segundos un texto que se sale `over` dp de su sitio.
pub fn step(t: f64, over: f32) -> Step {
    // Se pone en marcha un frame de los lentos antes, para no empezar de golpe.
    let lead = 1.0 / WAIT_FPS;
    let run = f64::from(over) / SPEED.max(f64::from(over) / LONGEST);
    let arrive = WAIT + run;
    let leave = arrive + END;
    if over <= 0.0 || t >= leave + BACK {
        Step::Start(false)
    } else if t < WAIT - lead {
        Step::Start(true)
    } else if t < arrive {
        Step::Moving(over * ((t - WAIT).max(0.0) / run) as f32)
    } else if t < leave - lead {
        Step::End(over)
    } else {
        let k = ((t - leave) / BACK).max(0.0) as f32;
        Step::Moving(over * (1.0 - k * k * (3.0 - 2.0 * k)))
    }
}

/// La pasada de un texto: de cuál es y cuándo empezó.
#[derive(Clone, Debug, Default)]
pub struct Pass {
    text: String,
    since: Option<f64>,
}

impl Pass {
    /// Otra vez desde el principio, la próxima vez que se pinte.
    pub fn restart(&mut self) {
        self.since = None;
    }

    /// Los segundos que lleva `text`; otro texto empieza de nuevo.
    pub fn seconds(&mut self, text: &str, now: f64) -> f64 {
        if self.text != text {
            self.text = text.to_string();
            self.since = None;
        }
        now - *self.since.get_or_insert(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_to_the_end_once_comes_back_and_stays() {
        let over = 72.0;
        assert_eq!(step(0.0, over), Step::Start(true));
        assert_eq!(step(WAIT, over), Step::Moving(0.0));
        assert_eq!(step(WAIT + 1.0, over), Step::Moving(36.0));
        assert_eq!(step(WAIT + 2.0, over), Step::End(over));
        assert!(matches!(step(WAIT + 2.0 + END + BACK / 2.0, over), Step::Moving(x) if (x - 36.0).abs() < 0.01));
        for t in [WAIT + 2.0 + END + BACK, 60.0, 86_400.0] {
            assert_eq!(step(t, over), Step::Start(false), "{t}");
        }
    }

    #[test]
    fn it_never_jumps_nor_leaves_its_way() {
        for over in [0.4, 20.0, 300.0, 9_000.0] {
            let at = |t: f64| match step(t, over) {
                Step::Start(_) => 0.0,
                Step::End(x) | Step::Moving(x) => x,
            };
            let (mut t, mut before) = (0.0, 0.0);
            while t < 20.0 {
                let x = at(t);
                assert!((0.0..=over).contains(&x), "{over} a los {t}: {x}");
                assert!((x - before).abs() <= over * 0.06 + 1.0, "{over} a los {t}: de {before} a {x}");
                (before, t) = (x, t + 1.0 / 60.0);
            }
            assert_eq!(step(WAIT + LONGEST + END + BACK, over), Step::Start(false), "{over}: acaba siempre");
        }
    }

    #[test]
    fn a_text_that_fits_never_moves() {
        for t in [0.0, 1.0, 2.0, 5.0] {
            assert_eq!((step(t, 0.0), step(t, -30.0)), (Step::Start(false), Step::Start(false)));
        }
    }

    #[test]
    fn another_text_or_opening_the_notch_starts_again() {
        let mut p = Pass::default();
        assert_eq!(p.seconds("a", 10.0), 0.0);
        assert_eq!(p.seconds("a", 13.0), 3.0);
        assert_eq!(p.seconds("b", 14.0), 0.0);
        assert_eq!(p.seconds("b", 15.0), 1.0);
        p.restart();
        assert_eq!(p.seconds("b", 50.0), 0.0);
    }
}
