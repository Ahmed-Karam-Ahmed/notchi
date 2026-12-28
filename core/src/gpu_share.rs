//! Quién usa el dispositivo de la GPU, que es uno para todos los notches: cuándo
//! se suelta, a quién se le dice que se perdió y cuándo se deja de intentar.
//! Sin Windows: `app/src/gpu.rs` hace lo que esto contesta.

/// Lo que espera el dispositivo sin que nadie lo use antes de soltarse (D25).
pub const GOODBYE_MS: u32 = 30_000;

/// Fallos seguidos con los que se pinta por software el resto de la sesión.
const MAX_FAILURES: u32 = 3;

/// Frames presentados sin fallar que perdonan los fallos de antes (un reinicio
/// del controlador).
const HEALTHY_FRAMES: u32 = 600;

/// Lo que hay que hacer con el temporizador que suelta el dispositivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goodbye {
    /// Nadie lo usa: soltarlo dentro de estos milisegundos.
    In(u32),
    /// Alguien vuelve a usarlo.
    Cancelled,
}

/// Un dispositivo compartido. A cada notch lo nombra su ventana, y a cada
/// dispositivo, su número: el que se crea tras una pérdida es otro.
#[derive(Debug)]
pub struct GpuShare {
    using: Vec<isize>,
    goodbye: bool,
    current: u32,
    allowed: bool,
    failures: u32,
    frames: u32,
}

impl GpuShare {
    /// `allowed`: si se puede usar la GPU.
    pub const fn new(allowed: bool) -> Self {
        Self {
            using: Vec::new(),
            goodbye: false,
            current: 0,
            allowed,
            failures: 0,
            frames: 0,
        }
    }

    /// Se puede usar la GPU: ni se apagó ni se rindió.
    pub fn allowed(&self) -> bool {
        self.allowed
    }

    /// El número del dispositivo de ahora, o del que toca crear.
    pub fn current(&self) -> u32 {
        self.current
    }

    /// `who` pinta algo que se mueve.
    pub fn uses(&mut self, who: isize) -> Option<Goodbye> {
        if !self.using.contains(&who) {
            self.using.push(who);
        }
        std::mem::take(&mut self.goodbye).then_some(Goodbye::Cancelled)
    }

    /// `who` está cerrado y quieto, o se va: ya no lo usa.
    pub fn rests(&mut self, who: isize) -> Option<Goodbye> {
        self.using.retain(|w| *w != who);
        let nobody = self.using.is_empty() && !self.goodbye;
        self.goodbye |= nobody;
        nobody.then_some(Goodbye::In(GOODBYE_MS))
    }

    /// El adiós está en marcha: nadie lo usa.
    pub fn leaving(&self) -> bool {
        self.goodbye
    }

    /// Venció el plazo. `quiet`: ningún notch lo necesita ahora mismo, tampoco
    /// los que no lo han dicho (un cristal quieto). `true`: hay que soltarlo.
    pub fn goodbye(&mut self, quiet: bool) -> bool {
        self.goodbye = false;
        quiet && self.using.is_empty()
    }

    /// Se soltó: el siguiente es otro.
    pub fn dropped(&mut self) {
        self.current = self.current.wrapping_add(1);
        self.frames = 0;
    }

    /// Un notch vio fallar el dispositivo `device`. `true` solo al primero que
    /// lo dice, que lo suelta y avisa a los demás; a ellos les falla el mismo
    /// después, y eso no es otro fallo. `for_good`: como en [`GpuShare::failed`].
    pub fn lost(&mut self, device: u32, for_good: bool) -> bool {
        let first = device == self.current;
        if first {
            self.dropped();
            self.failed(for_good);
        }
        first
    }

    /// No se pudo crear. `for_good`: aquí no puede haber GPU.
    pub fn failed(&mut self, for_good: bool) {
        self.failures += 1;
        self.allowed &= !for_good && self.failures < MAX_FAILURES;
    }

    /// Un notch presentó un frame con él.
    pub fn presented(&mut self) {
        self.frames = self.frames.saturating_add(1);
        if self.frames > HEALTHY_FRAMES {
            self.failures = 0;
        }
    }
}

/// Los intentos de un notch de tener su superficie en un dispositivo que va
/// bien. Son suyos: si no puede, pinta él por software y los demás siguen con
/// la GPU (D344).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SurfaceTries {
    failures: u32,
}

impl SurfaceTries {
    /// Le falló otra vez.
    pub fn failed(&mut self) {
        self.failures += 1;
    }

    /// La tiene, o el dispositivo se soltó: se empieza de cero.
    pub fn forget(&mut self) {
        self.failures = 0;
    }

    /// Falló tantas veces seguidas que ya no insiste.
    pub fn gave_up(&self) -> bool {
        self.failures >= MAX_FAILURES
    }
}

/// Frames que presenta la GPU, sin enseñarlos, antes del frame del relevo.
/// `Present` solo los deja en la cola: Windows los toma de uno a tres refrescos
/// después. Con uno solo, el notch faltaba un refresco en 12 de 25 aperturas
/// grabadas; con dos, en ninguna.
const FIRST_FRAMES: u32 = 2;

/// El relevo entre los dos renderizadores de un notch (D522, D529). Cada uno
/// enseña su dibujo en una ventana: el de software, en la del notch; el de la
/// GPU, en la visual, y entonces la del notch lleva solo la máscara de clics,
/// que no se ve. Mientras la GPU llega se pinta por software, y ella presenta lo
/// mismo sin enseñarlo; cuando ya tiene un frame a punto, el suyo aparece y el
/// de software se borra en la misma composición. Ese frame también lo pinta el
/// software: el primero que pinta la GPU es lento, y las dos órdenes caerían
/// cerca del final del refresco, cada una en una composición. Así nunca falta el notch, ni se
/// ven los dos dibujos uno sobre otro.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handover {
    /// La ventana del notch tiene un dibujo por software.
    picture: bool,
    /// Los frames que ha presentado esta GPU.
    frames: u32,
}

impl Handover {
    /// Un frame por software está en la ventana del notch: lo último de la GPU
    /// ya se puede quitar.
    pub fn software_shown(&mut self) {
        self.picture = true;
    }

    /// La GPU presentó un frame, se vea o no.
    pub fn gpu_presented(&mut self) {
        self.frames = self.frames.saturating_add(1);
    }

    /// Si hay que seguir pintando por software: lo que se ve es suyo.
    pub fn warming(&self) -> bool {
        self.picture
    }

    /// La GPU ya tiene un frame a punto: el que se acaba de pintar puede ser el
    /// del relevo.
    pub fn ready(&self) -> bool {
        self.frames >= FIRST_FRAMES
    }

    /// La ventana del notch lleva ya la máscara.
    pub fn mask_shown(&mut self) {
        self.picture = false;
    }

    /// Este notch deja la GPU. `true`: su último frame es lo único que se ve, y
    /// se queda hasta el primero por software.
    pub fn gpu_gone(&mut self) -> bool {
        let seen = self.frames > 0 && !self.picture;
        self.frames = 0;
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: isize = 10;
    const B: isize = 20;

    #[test]
    fn the_device_lives_while_someone_uses_it() {
        let mut g = GpuShare::new(true);
        assert_eq!((g.uses(A), g.uses(B), g.uses(A)), (None, None, None));
        // Uno se queda quieto y el otro sigue.
        assert_eq!(g.rests(A), None);
        assert!(!g.leaving());
        assert!(!g.goodbye(true), "un aviso que ya no toca no lo suelta");
        // Con uno solo pasa lo de siempre.
        assert_eq!(g.rests(B), Some(Goodbye::In(GOODBYE_MS)));
    }

    #[test]
    fn a_notch_without_its_surface_gives_up_alone() {
        let g = GpuShare::new(true);
        let (mut a, b) = (SurfaceTries::default(), SurfaceTries::default());
        a.failed();
        a.failed();
        assert!(!a.gave_up(), "un tropiezo no basta");
        a.failed();
        assert!(a.gave_up() && !b.gave_up() && g.allowed());
        // Con el dispositivo siguiente vuelve a probar.
        a.forget();
        assert!(!a.gave_up());
        // Los fallos cuentan seguidos: uno que salió bien borra los de antes.
        a.failed();
        a.failed();
        a.forget();
        a.failed();
        assert!(!a.gave_up());
    }

    #[test]
    fn it_goes_30_s_after_the_last_one() {
        let mut g = GpuShare::new(true);
        g.uses(A);
        g.uses(B);
        g.rests(B);
        assert_eq!(g.rests(A), Some(Goodbye::In(30_000)));
        // Los frames sueltos de un notch quieto no mueven el plazo.
        assert_eq!((g.rests(A), g.rests(B)), (None, None));
        assert!(g.leaving());
        assert!(g.goodbye(true));
        assert!(!g.leaving());
    }

    #[test]
    fn a_goodbye_waits_for_who_needs_it_without_moving() {
        // Un cristal quieto necesita el dispositivo y no ha dicho nada. Con el
        // siguiente frame de un notch cerrado se vuelve a contar.
        let mut g = GpuShare::new(true);
        g.uses(A);
        g.rests(A);
        assert!(!g.goodbye(false));
        assert_eq!(g.rests(A), Some(Goodbye::In(GOODBYE_MS)));
    }

    #[test]
    fn a_new_user_cancels_the_goodbye() {
        let mut g = GpuShare::new(true);
        g.uses(A);
        g.rests(A);
        assert_eq!(g.uses(B), Some(Goodbye::Cancelled));
        assert_eq!(g.uses(B), None, "se cancela una vez");
        assert!(!g.leaving());
        // Y vuelve a contar desde el principio.
        assert_eq!(g.rests(B), Some(Goodbye::In(GOODBYE_MS)));
    }

    #[test]
    fn losing_it_is_told_once_to_everyone() {
        let mut g = GpuShare::new(true);
        let first = g.current();
        assert!(g.lost(first, false));
        // A otro notch le falla después el mismo dispositivo.
        assert!(!g.lost(first, false));
        assert_ne!(g.current(), first, "lo que tenía cada uno ya no vale");
        // Dos veces más seguían valiendo: solo contó un fallo.
        let second = g.current();
        assert!(g.lost(second, false) && g.allowed());
        assert!(!g.lost(first, false) && g.allowed());
    }

    #[test]
    fn a_failure_paints_in_software_and_does_not_loop() {
        let mut g = GpuShare::new(true);
        g.failed(false);
        g.failed(false);
        assert!(g.allowed(), "se reintenta");
        g.failed(false);
        assert!(!g.allowed(), "a la tercera, por software");
        // Perderlo cuenta igual que no poder crearlo.
        let mut g = GpuShare::new(true);
        g.failed(false);
        for _ in 0..2 {
            assert!(g.allowed());
            assert!(g.lost(g.current(), false));
        }
        assert!(!g.allowed());
        // Sin DirectComposition no se insiste.
        let mut g = GpuShare::new(true);
        g.failed(true);
        assert!(!g.allowed());
        let mut g = GpuShare::new(true);
        assert!(g.lost(g.current(), true) && !g.allowed());
        // Y lo que se apagó no vuelve.
        assert!(!GpuShare::new(false).allowed());
    }

    #[test]
    fn a_long_healthy_run_forgives_the_failures() {
        let mut g = GpuShare::new(true);
        g.failed(false);
        g.failed(false);
        for _ in 0..=HEALTHY_FRAMES {
            g.presented();
        }
        g.failed(false);
        g.failed(false);
        assert!(g.allowed());
        // La cuenta es de un dispositivo: al soltarlo empieza otra.
        g.dropped();
        for _ in 0..HEALTHY_FRAMES {
            g.presented();
        }
        g.dropped();
        g.presented();
        g.failed(false);
        assert!(!g.allowed());
    }

    /// Lo que se ve en cada refresco: el dibujo por software, mientras la
    /// ventana del notch lo tenga, y el de la GPU, si se enseña, desde `late`
    /// refrescos después del siguiente a presentar el primero.
    #[derive(Default)]
    struct Screen {
        refresh: u32,
        software: bool,
        revealed: bool,
        gpu_since: Option<u32>,
    }

    impl Screen {
        /// Llega el refresco siguiente: se ve uno de los dos dibujos, y solo uno.
        fn next(&mut self, what: &str) {
            self.refresh += 1;
            let gpu = self.revealed && self.gpu_since.is_some_and(|t| t <= self.refresh);
            assert!(self.software || gpu, "sin notch: {what}");
            assert!(!(self.software && gpu), "los dos, uno sobre otro: {what}");
        }
    }

    /// Un frame de la app con la GPU ya creada. Da si queda otro pendiente.
    fn frame(h: &mut Handover, s: &mut Screen, late: u32) -> bool {
        let more = h.warming() && !h.ready();
        if more {
            h.software_shown();
            s.software = true;
        }
        h.gpu_presented();
        s.gpu_since.get_or_insert(s.refresh + 1 + late);
        if !more {
            h.mask_shown();
            (s.software, s.revealed) = (false, true);
        }
        more
    }

    #[test]
    fn every_refresh_shows_one_picture_when_the_renderer_changes() {
        for late in 0..=FIRST_FRAMES {
            let (mut h, mut s) = (Handover::default(), Screen::default());
            h.software_shown();
            s.software = true;
            s.next("al arrancar");
            // Se suelta a los 30 s y vuelve con lo que el usuario abre.
            for round in 0..3 {
                let what = format!("vuelta {round}, {late} tarde");
                let mut left = 0;
                while frame(&mut h, &mut s, late) {
                    s.next(&what);
                    left += 1;
                    assert!(left < 10, "no acaba nunca");
                }
                for _ in 0..4 {
                    s.next(&what);
                    assert!(!frame(&mut h, &mut s, late), "con la GPU ya a la vista no se espera");
                }
                assert!(h.gpu_gone(), "se queda su último frame");
                s.next(&what);
                // El primero por software está puesto y la visual se esconde.
                h.software_shown();
                s = Screen {
                    refresh: s.refresh,
                    software: true,
                    ..Screen::default()
                };
                s.next(&what);
            }
        }
    }

    #[test]
    fn a_gpu_that_goes_before_it_is_seen_leaves_the_software_picture() {
        let mut h = Handover::default();
        h.software_shown();
        h.gpu_presented();
        assert!(h.warming());
        assert!(!h.gpu_gone(), "el dibujo por software sigue ahí");
        // La siguiente empieza a contar de cero.
        for _ in 0..FIRST_FRAMES {
            assert!(h.warming() && !h.ready());
            h.gpu_presented();
        }
        assert!(h.warming() && h.ready());
        h.mask_shown();
        assert!(!h.warming(), "ya pinta la GPU");
        // Una que no presentó nada no tiene nada que dejar.
        assert!(!Handover::default().gpu_gone());
        assert!(!Handover::default().warming(), "sin dibujo por software no hay qué esperar");
    }
}
