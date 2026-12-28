//! Si un notch sale en las capturas de pantalla, y quién pide que no. Es un
//! dato de cada notch, que vale para sus dos ventanas (D332). Y de dónde saca
//! el cristal su copia de la pantalla, que es lo que decide si puede salir en
//! ellas (D420).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

/// De dónde sale la copia de la pantalla que dobla el cristal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFrom {
    /// La pantalla sin el notch, que está fuera de todas las capturas: lo pide
    /// el ajuste (D113, D118).
    Hidden,
    /// Una captura propia que deja fuera el notch solo para ella: en las del
    /// usuario sale tal como se ve (D420).
    OwnList,
}

/// La copia que toca. `hidden`: "Ocultar en capturas". `refused`: este Windows
/// no sabe dejar una ventana fuera de una sola captura. `None`: no hay forma
/// de copiar sin verse a sí mismo, y ganan las capturas (D386): el cristal se
/// pinta como el Ahumado.
pub fn copy_from(hidden: bool, refused: bool) -> Option<CopyFrom> {
    match (hidden, refused) {
        (true, _) => Some(CopyFrom::Hidden),
        (false, false) => Some(CopyFrom::OwnList),
        (false, true) => None,
    }
}

static REFUSED: AtomicBool = AtomicBool::new(false);
/// Aún no se ha contado a nadie.
static NEWS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Lo de un hilo en concreto, solo para los tests ([`scoped`]).
    static OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Si ya se intentó y este Windows no sabe dejar el notch fuera de una sola
/// captura. Se pregunta la primera vez que hace falta, no al arrancar.
pub fn list_refused() -> bool {
    OVERRIDE.with(Cell::get).unwrap_or_else(|| REFUSED.load(Ordering::Relaxed))
}

/// Windows dijo que no: vale hasta que Notchi se cierre.
pub fn refuse_list() {
    if !REFUSED.swap(true, Ordering::Relaxed) {
        NEWS.store(true, Ordering::Relaxed);
    }
}

/// Si se acaba de saber, una sola vez: hay que repintar los notches y decirlo
/// en Configuración.
pub fn just_refused() -> bool {
    NEWS.swap(false, Ordering::Relaxed)
}

/// Lo cambia solo en este hilo mientras viva lo que devuelve.
pub fn scoped(refused: bool) -> Scoped {
    Scoped::new(&OVERRIDE, refused)
}

/// Devuelve el hilo a lo de antes al soltarse.
pub type Scoped = crate::scoped::Scoped<bool>;

/// Lo que Windows tiene guardado de un permiso de privacidad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredConsent {
    /// Del equipo, del usuario y de los programas de escritorio: "Allow",
    /// "Deny" o "Prompt"; `None` si nadie lo ha tocado.
    pub values: [Option<String>; 3],
    /// La directiva del administrador: 0 decide el usuario, 1 sí, 2 no.
    pub policy: Option<u32>,
}

/// Si un permiso está concedido ya, sin tener que preguntar. `status`: lo que
/// contesta `AppCapability::CheckAccess` (4, concedido), si contesta. Con
/// cualquier duda, no: un marco o un diálogo que nadie pidió es peor que el
/// Ahumado (D420).
pub fn granted(status: Option<i32>, stored: &StoredConsent) -> bool {
    status == Some(4) && stored.policy != Some(2) && stored.values.iter().flatten().all(|v| v.eq_ignore_ascii_case("Allow"))
}

/// Qué hacer con una copia de la captura propia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Use,
    /// Lleva la marca del cristal: se quita la marca y se pide otra copia.
    Check,
    /// El notch sale en su propia copia aunque esté en la lista.
    Leak,
}

/// Vigila que el notch no salga en su propia copia, por la marca de cuatro
/// píxeles que lleva el cristal. Como ahora sale en las capturas, la marca
/// también puede estar detrás de verdad: una captura vista a pantalla
/// completa. Por eso no se rinde al verla: la quita y vuelve a mirar. Si sigue
/// ahí, no era la suya.
#[derive(Clone, Copy, Debug)]
pub struct LeakWatch {
    marked: bool,
    hits: u8,
    clean: u8,
}

/// Las veces que puede verse, y las copias limpias que lo perdonan: volver a
/// poner la lista lo arregla si Windows la olvidó.
const LEAKS: u8 = 3;
const FORGIVEN: u8 = 10;

impl Default for LeakWatch {
    fn default() -> Self {
        Self {
            marked: true,
            hits: 0,
            clean: 0,
        }
    }
}

impl LeakWatch {
    /// Si el cristal lleva la marca.
    pub fn marked(&self) -> bool {
        self.marked
    }

    /// Llega una copia, con la marca o sin ella.
    pub fn saw(&mut self, mark: bool) -> Verdict {
        match (self.marked, mark) {
            (true, true) => {
                self.hits += 1;
                self.clean = 0;
                if self.hits >= LEAKS {
                    return Verdict::Leak;
                }
                self.marked = false;
                return Verdict::Check;
            }
            (true, false) => {
                self.clean = self.clean.saturating_add(1);
                if self.clean >= FORGIVEN {
                    self.hits = 0;
                }
            }
            // Está ahí sin que nadie la dibuje: es de lo de detrás.
            (false, true) => self.hits = 0,
            (false, false) => self.marked = true,
        }
        Verdict::Use
    }
}

/// Quién pide dejarlo fuera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// El ajuste "Ocultar en capturas" (D117).
    User,
    /// El cristal, que copia la pantalla y se vería a sí mismo (D113).
    Glass,
}

/// Fuera si lo pide cualquiera de los dos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    user: bool,
    glass: bool,
    /// Lo que Windows tiene dicho.
    out: bool,
}

impl Capture {
    /// `by` pide dejarlo fuera (`on`) o deja de pedirlo. Si con eso cambia
    /// algo, `apply` se lo dice a Windows y contesta si quedó así. Devuelve si
    /// Windows tiene lo que toca.
    pub fn ask(&mut self, by: By, on: bool, apply: impl FnOnce(bool) -> bool) -> bool {
        match by {
            By::User => self.user = on,
            // Lo dice en cada frame sin cristal: solo cuenta el cambio.
            By::Glass if self.glass == on => return true,
            By::Glass => self.glass = on,
        }
        let want = self.user || self.glass;
        if want == self.out {
            return true;
        }
        let done = apply(want);
        if done {
            self.out = want;
        } else if by == By::Glass && on {
            // Sin quedarse fuera no hay cristal: ya no lo pide.
            self.glass = false;
        }
        done
    }

    /// Windows no deja fuera la ventana visual, y la del notch sí lo está. Con
    /// el ajuste puesto gana la privacidad: `true`, sigue fuera y hay que
    /// pintar por software, sin la visual. Si solo lo pedía el cristal,
    /// `false`: las dos vuelven a las capturas y no hay cristal.
    pub fn visual_refused(&mut self) -> bool {
        self.glass = false;
        self.out &= self.user;
        self.out
    }

    /// Lo pide el ajuste.
    pub fn by_user(&self) -> bool {
        self.user
    }

    /// Está fuera: una ventana nueva suya tiene que nacer fuera.
    pub fn is_out(&self) -> bool {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un Windows que hace lo que se le pide y apunta qué se le pidió.
    fn ask(c: &mut Capture, by: By, on: bool) -> Option<bool> {
        let mut told = None;
        assert!(c.ask(by, on, |out| {
            told = Some(out);
            true
        }));
        told
    }

    #[test]
    fn a_permission_counts_only_if_nothing_says_no() {
        let with = |values: [Option<&str>; 3], policy| StoredConsent {
            values: values.map(|v| v.map(String::from)),
            policy,
        };
        let yes = Some("Allow");
        assert!(granted(Some(4), &with([yes; 3], None)));
        assert!(granted(Some(4), &StoredConsent::default()), "nadie lo ha tocado");
        assert!(granted(Some(4), &with([yes; 3], Some(0))) && granted(Some(4), &with([yes; 3], Some(1))));
        assert!(!granted(Some(4), &with([yes; 3], Some(2))), "lo prohíbe el administrador");
        for at in 0..3 {
            for no in ["Deny", "Prompt", ""] {
                let mut v = [yes; 3];
                v[at] = Some(no);
                assert!(!granted(Some(4), &with(v, None)), "{at} {no}");
            }
        }
        for status in [None, Some(0), Some(1), Some(2), Some(3)] {
            assert!(!granted(status, &StoredConsent::default()), "{status:?}");
        }
    }

    #[test]
    fn the_glass_copies_without_hiding_the_notch_if_windows_can() {
        assert_eq!(copy_from(false, false), Some(CopyFrom::OwnList));
        // Quien lo oculta sigue como siempre, sepa Windows o no.
        assert_eq!(copy_from(true, false), Some(CopyFrom::Hidden));
        assert_eq!(copy_from(true, true), Some(CopyFrom::Hidden));
        assert_eq!(copy_from(false, true), None, "ganan las capturas (D386)");
    }

    #[test]
    fn a_refusal_is_told_once_and_scoped_in_tests() {
        assert!(!list_refused(), "hasta que Windows diga que no, se intenta");
        {
            let _no = scoped(true);
            assert!(list_refused());
            assert!(!std::thread::spawn(list_refused).join().unwrap(), "solo en este hilo");
        }
        assert!(!list_refused());
    }

    /// Lo que decide cada copia, si la marca se ve cuando dice `seen` con el
    /// cristal marcado o no.
    fn watch(copies: usize, seen: impl Fn(usize, bool) -> bool) -> Vec<Verdict> {
        let mut w = LeakWatch::default();
        (0..copies).map(|i| w.saw(seen(i, w.marked()))).collect()
    }

    #[test]
    fn a_notch_that_keeps_leaking_gives_up() {
        let got = watch(5, |_, marked| marked);
        use Verdict::*;
        assert_eq!(got, [Check, Use, Check, Use, Leak]);
    }

    #[test]
    fn a_screenshot_of_the_notch_behind_it_is_not_a_leak() {
        // Con la captura delante la marca se ve siempre; antes y después, no.
        let got = watch(60, |i, _| (10..50).contains(&i));
        let bad: Vec<usize> = (0..60).filter(|&i| got[i] != Verdict::Use).collect();
        assert_eq!(bad, [10], "se comprueba una vez y se sigue");
        // Pasando de una a otra, tampoco.
        let got = watch(600, |i, _| i % 5 > 0);
        assert!(!got.contains(&Verdict::Leak));
    }

    #[test]
    fn a_leak_fixed_by_the_new_list_is_forgiven() {
        let got = watch(200, |i, marked| marked && i % 50 == 0);
        assert!(!got.contains(&Verdict::Leak));
        assert_eq!(got.iter().filter(|v| **v == Verdict::Check).count(), 4);
    }

    #[test]
    fn glass_and_user_can_both_ask() {
        let mut c = Capture::default();
        assert_eq!(ask(&mut c, By::User, true), Some(true));
        assert_eq!(ask(&mut c, By::Glass, true), None, "ya estaba fuera");
        assert!(c.is_out());
        assert_eq!(ask(&mut c, By::Glass, false), None);
        assert_eq!(ask(&mut c, By::User, false), Some(false));
        assert!(!c.is_out());
    }

    #[test]
    fn one_leaving_does_not_uncover_the_other() {
        for (first, second) in [(By::User, By::Glass), (By::Glass, By::User)] {
            let mut c = Capture::default();
            ask(&mut c, first, true);
            ask(&mut c, second, true);
            assert_eq!(ask(&mut c, first, false), None);
            assert!(c.is_out(), "{second:?} lo sigue pidiendo");
            assert_eq!(ask(&mut c, second, false), Some(false));
        }
    }

    #[test]
    fn a_new_window_is_born_hidden() {
        let mut c = Capture::default();
        assert!(!c.is_out());
        ask(&mut c, By::Glass, true);
        assert!(c.is_out());
        // Con dos notches, lo de uno no dice nada del otro.
        assert!(!Capture::default().is_out());
    }

    #[test]
    fn a_refusal_leaves_it_in_and_the_glass_gives_up() {
        let mut c = Capture::default();
        assert!(!c.ask(By::Glass, true, |_| false));
        assert!(!c.is_out(), "una ventana nueva sale, como la otra");
        // Parar el cristal en cada frame no vuelve a preguntar.
        assert_eq!(ask(&mut c, By::Glass, false), None);
        // El ajuste sí sigue pedido, y se intenta con lo siguiente.
        assert!(!c.ask(By::User, true, |_| false));
        assert_eq!(ask(&mut c, By::Glass, true), Some(true));
    }

    #[test]
    fn without_the_visual_window_the_setting_still_holds() {
        let mut c = Capture::default();
        ask(&mut c, By::User, true);
        ask(&mut c, By::Glass, true);
        assert!(c.visual_refused() && c.is_out(), "la del notch sigue fuera");
        assert_eq!(ask(&mut c, By::User, false), Some(false), "el cristal ya no lo pide");
    }

    #[test]
    fn without_the_visual_window_the_glass_alone_gives_up() {
        let mut c = Capture::default();
        ask(&mut c, By::Glass, true);
        assert!(!c.visual_refused() && !c.is_out(), "no se dice fuera lo que sale");
        assert_eq!(ask(&mut c, By::Glass, false), None);
        assert_eq!(ask(&mut c, By::User, true), Some(true), "el ajuste sí se intenta");
    }

    #[test]
    fn failing_to_put_it_back_is_not_asked_every_frame() {
        let mut c = Capture::default();
        ask(&mut c, By::Glass, true);
        assert!(!c.ask(By::Glass, false, |_| false));
        assert!(c.is_out(), "Windows lo sigue teniendo fuera");
        assert_eq!(ask(&mut c, By::Glass, false), None);
        assert_eq!(ask(&mut c, By::User, false), Some(false), "el ajuste lo vuelve a intentar");
    }
}
