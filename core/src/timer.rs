//! La cuenta atrás suelta y el cronómetro, que comparten página con el
//! Pomodoro (D189), y lo que de los tres se guarda en `data.json` para que
//! cerrar Notchi no lo pierda. Las tres cuentas son independientes; el tiempo
//! son segundos de reloj de pared que pasa quien llama (D44).

use crate::closed_layout::pomodoro_minutes;
use crate::datetime::fmt_countdown;
use crate::notify::{Alerts, Kind, Sound};
use crate::pomodoro::{Phase, Pomodoro, RunState, ROUNDS_MAX};
use serde_json::{Map, Value};

names! {
    /// Lo que se ve en la página, y lo que cuenta en el notch cerrado.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Mode {
        #[default]
        Pomodoro = "pomodoro",
        Countdown = "countdown",
        Stopwatch = "stopwatch",
    }
}

/// La cuenta atrás de serie y la más larga (min).
const COUNT_MIN: u32 = 10;
pub const COUNT_MAX: u32 = 600;
const DAY: f64 = 86_400.0;
/// Lo que acabó hace más con Notchi cerrado es de otra sesión: se olvida.
const STALE: f64 = 4.0 * 3600.0;
/// Hasta cuándo se avisa de lo que acabó con Notchi cerrado.
const LATE: f64 = 300.0;

/// Si es tarde para avisar al arrancar de lo que acabó en `at`.
pub fn late(at: f64, now: f64) -> bool {
    now - at > LATE
}

/// El sonido de lo que acaba: el suyo o el de la fila de Avisos.
pub fn end_sound(alerts: &Alerts, own: Sound) -> Option<Sound> {
    match own {
        Sound::General => alerts.sound(Kind::PomodoroEnd),
        Sound::Off => None,
        s => Some(s),
    }
}

/// Lo que acabó: qué se enseña, qué suena y si abre el notch (D189).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub mode: Mode,
    pub sound: Option<Sound>,
    pub open: bool,
}

impl Ended {
    /// Un solo aviso con lo que ya esperaba: suena si algo sonaba, se abre si
    /// algo se abría, y enseña lo último de lo que se abría. El que no avisa
    /// de nada no tapa al otro.
    #[inline(never)]
    pub fn after(self, first: Option<Ended>) -> Ended {
        let Some(first) = first else {
            return self;
        };
        Ended {
            mode: if first.open && !self.open { first.mode } else { self.mode },
            sound: self.sound.or(first.sound),
            open: self.open || first.open,
        }
    }
}

impl Mode {
    /// `v` segundos escritos como se cuentan: hacia atrás se redondea arriba
    /// y hacia delante, abajo. Desde una hora, con horas, salvo el Pomodoro.
    #[inline(never)]
    pub fn fmt(self, v: f64) -> String {
        let s = match self {
            Mode::Stopwatch => v.floor(),
            _ => v.ceil(),
        };
        if self == Mode::Pomodoro || s < 3600.0 {
            return fmt_countdown(s);
        }
        let hours = crate::locale::current().digits(&(s as u64 / 3600).to_string());
        format!("{hours}:{}", fmt_countdown(s % 3600.0))
    }

    /// [`Mode::fmt`] o, con `Thing::TimerCount`, con palabras: "1 h 2 min", y
    /// los segundos si no llega al minuto.
    pub fn fmt_as(self, v: f64, how: usize) -> String {
        match how {
            1 if v < 60.0 => {
                let s = if self == Mode::Stopwatch { v.floor() } else { v.ceil() };
                crate::tf!("{n} s", n = crate::locale::current().int(s.max(0.0) as u64))
            }
            1 => crate::resources::uptime_text(u64::from(self.minutes(v)) * 60),
            _ => self.fmt(v),
        }
    }

    /// Los minutos que enseña el notch cerrado.
    #[inline(never)]
    pub fn minutes(self, v: f64) -> u32 {
        match self {
            Mode::Stopwatch => (v / 60.0) as u32,
            _ => pomodoro_minutes(v),
        }
    }

    /// `v` como si quedara: el cronómetro cambia de segundo y de minuto
    /// cuando lo haría una cuenta atrás de muchos minutos justos.
    pub fn as_left(self, v: f64) -> f64 {
        match self {
            Mode::Stopwatch => 1e6 * 60.0 - v,
            _ => v,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timer {
    pub mode: Mode,
    /// Lo que dura la cuenta atrás.
    pub min: u32,
    /// La cuenta atrás; acabada, en pausa a cero.
    pub count: RunState,
    /// El cronómetro: desde cuándo corre y lo que llevaba.
    pub since: Option<f64>,
    pub base: f64,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            mode: Mode::Pomodoro,
            min: COUNT_MIN,
            count: RunState::Idle,
            since: None,
            base: 0.0,
        }
    }
}

impl Timer {
    fn total(&self) -> f64 {
        self.min as f64 * 60.0
    }

    /// Lo que le queda a la cuenta atrás.
    pub fn left(&self, now: f64) -> f64 {
        self.count.left(now).unwrap_or_else(|| self.total())
    }

    pub fn progress(&self, now: f64) -> f32 {
        (1.0 - self.left(now) / self.total()).clamp(0.0, 1.0) as f32
    }

    /// La cuenta atrás acabó y nadie la ha vuelto a tocar.
    pub fn is_over(&self) -> bool {
        self.count == RunState::Paused { remaining: 0.0 }
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        self.base + self.since.map_or(0.0, |s| (now - s).max(0.0))
    }

    /// Si el reloj de Windows quedó antes de cuando arrancó el cronómetro,
    /// arranca ahora: si no, se pararía hasta volver a esa hora. `true` si
    /// cambió algo.
    pub fn clock_moved(&mut self, now: f64) -> bool {
        let back = self.since > Some(now);
        if back {
            self.since = Some(now);
        }
        back
    }

    /// Si corre la cuenta que se ve (la suelta o el cronómetro).
    pub fn is_running(&self) -> bool {
        match self.mode {
            Mode::Stopwatch => self.since.is_some(),
            _ => matches!(self.count, RunState::Running { .. }),
        }
    }

    /// Arranca o pausa la que se ve.
    #[inline(never)]
    pub fn toggle(&mut self, now: f64) {
        if self.mode == Mode::Stopwatch {
            self.base = self.elapsed(now);
            self.since = if self.since.is_some() { None } else { Some(now) };
        } else if self.is_running() {
            self.count = self.count.paused(now);
        } else {
            let from = if self.is_over() { RunState::Idle } else { self.count };
            self.count = from.started(now, self.total());
        }
    }

    /// Para y vuelve al principio la que se ve.
    pub fn reset(&mut self) {
        if self.mode == Mode::Stopwatch {
            (self.since, self.base) = (None, 0.0);
        } else {
            self.count = RunState::Idle;
        }
    }

    /// Lo para todo (se apagó la página).
    pub fn stop(&mut self) {
        *self = Timer {
            mode: self.mode,
            min: self.min,
            ..Default::default()
        };
    }

    /// Más o menos cuenta atrás: lo puesto, a saltos que crecen; empezada, un
    /// minuto a lo que queda, sin acabarla.
    #[inline(never)]
    pub fn step(&mut self, up: bool, now: f64) {
        if self.is_over() {
            self.count = RunState::Idle;
        }
        let by = if up { 60.0 } else { -60.0 };
        let fits = |left: f64| left + by > 0.0 && left + by <= COUNT_MAX as f64 * 60.0;
        match &mut self.count {
            RunState::Idle => {
                let m = self.min;
                let unit = match if up { m } else { m - 1 } {
                    0..=9 => 1,
                    10..=59 => 5,
                    _ => 15,
                };
                let next = if up { (m / unit + 1) * unit } else { (m - 1) / unit * unit };
                self.min = next.clamp(1, COUNT_MAX);
            }
            RunState::Running { ends_at } if fits(*ends_at - now) => *ends_at += by,
            RunState::Paused { remaining } if fits(*remaining) => *remaining += by,
            _ => {}
        }
    }

    /// Si la cuenta atrás venció, cuándo; se queda acabada.
    #[inline(never)]
    pub fn tick(&mut self, now: f64) -> Option<f64> {
        let at = self.count.due(now)?;
        self.count = RunState::Paused { remaining: 0.0 };
        Some(at)
    }

    /// Como `Pomodoro::next_wake`. El cronómetro solo despierta a la vista.
    #[inline(never)]
    pub fn next_wake(&self, now: f64, visible: bool) -> Option<f64> {
        let count = self.count.next_wake(now, visible && self.mode == Mode::Countdown);
        let watch = visible && self.mode == Mode::Stopwatch && self.since.is_some();
        let second = watch.then(|| {
            // Con el reloj por detrás no avanza: sin prisa.
            if self.since > Some(now) {
                1.0
            } else {
                1.0 - self.elapsed(now).fract()
            }
        });
        match (count, second) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Lo que cuenta ahora y su tiempo: el Pomodoro, si no la cuenta atrás y
    /// si no el cronómetro.
    #[inline(never)]
    pub fn counting(&self, p: &Pomodoro, now: f64) -> Option<(Mode, f64)> {
        if p.is_running() {
            Some((Mode::Pomodoro, p.remaining(now)))
        } else if let RunState::Running { .. } = self.count {
            Some((Mode::Countdown, self.left(now)))
        } else {
            self.since.map(|_| (Mode::Stopwatch, self.elapsed(now)))
        }
    }

    /// Lo que va a `data.json` (`timer`): solo lo que está en marcha o en
    /// pausa y lo que no es de serie; `null` si no hay nada.
    #[inline(never)]
    pub fn save(&self, p: &Pomodoro) -> Value {
        let mut m = Map::new();
        if self.mode != Mode::Pomodoro {
            m.insert("mode".into(), self.mode.name().into());
        }
        if self.min != COUNT_MIN {
            put(&mut m, "min", self.min as f64);
        }
        let run = put_run(p.run);
        if !run.is_empty() {
            let mut run = run;
            run.insert("phase".into(), p.phase.name().into());
            put(&mut run, "at", p.at as f64);
            put(&mut run, "done", p.cycle_done as f64);
            put(&mut run, "round", p.round as f64);
            m.insert("pomodoro".into(), run.into());
        }
        let mut watch = Map::new();
        if let Some(s) = self.since {
            put(&mut watch, "since", s);
        }
        if self.base > 0.0 {
            put(&mut watch, "base", self.base);
        }
        for (k, v) in [("countdown", put_run(self.count)), ("stopwatch", watch)] {
            if !v.is_empty() {
                m.insert(k.into(), v.into());
            }
        }
        if m.is_empty() {
            Value::Null
        } else {
            m.into()
        }
    }

    /// Lo guardado, con el Pomodoro puesto en `p` (recién hecho). Lo que no
    /// se entiende, es de otra sesión o de una fase que ya no está se olvida.
    /// Lo que venció lo cierra `Pomodoro::tick_back`. Con `launch` ("Empezar
    /// al iniciar Notchi") el Pomodoro solo vuelve si su fase no ha acabado o
    /// acabó hace nada: si no, el usuario se acaba de sentar (D126). En pausa
    /// no se sabe desde cuándo, así que tampoco.
    #[inline(never)]
    pub fn load(v: &Value, p: &mut Pomodoro, now: f64, launch: bool) -> Timer {
        let ran = &v["pomodoro"];
        let run = run_from(ran, now);
        let n = |k: &str, max: u32| (ran[k].as_f64().unwrap_or(0.0) as u32).min(max);
        let recent = matches!(run, RunState::Running { ends_at } if !late(ends_at, now));
        if (recent || !launch) && run != RunState::Idle && p.resume(n("at", u32::MAX) as usize, Phase::read(ran.get("phase"))) {
            p.run = run;
            p.cycle_done = n("done", p.cfg.long_every);
            p.round = n("round", ROUNDS_MAX);
        }
        let watch = &v["stopwatch"];
        let year = 366.0 * DAY;
        let mut t = Timer {
            mode: Mode::read(v.get("mode")).unwrap_or_default(),
            min: v["min"].as_f64().map_or(COUNT_MIN, |m| (m as u32).clamp(1, COUNT_MAX)),
            count: run_from(&v["countdown"], now),
            since: within(&watch["since"], now - year, now + DAY),
            base: within(&watch["base"], 0.0, year).unwrap_or(0.0),
        };
        t.clock_moved(now);
        t
    }
}

/// Un número de un archivo, si cae entre `lo` y `hi`.
fn within(v: &Value, lo: f64, hi: f64) -> Option<f64> {
    v.as_f64().filter(|t| (lo..=hi).contains(t))
}

#[inline(never)]
fn put(m: &mut Map<String, Value>, key: &str, n: f64) {
    m.insert(key.into(), n.into());
}

fn put_run(r: RunState) -> Map<String, Value> {
    let mut m = Map::new();
    match r {
        RunState::Idle => {}
        RunState::Running { ends_at } => put(&mut m, "ends_at", ends_at),
        RunState::Paused { remaining } => put(&mut m, "left", remaining),
    }
    m
}

fn run_from(v: &Value, now: f64) -> RunState {
    if let Some(ends_at) = within(&v["ends_at"], now - STALE, now + DAY) {
        return RunState::Running { ends_at };
    }
    within(&v["left"], 0.0, DAY).map_or(RunState::Idle, |remaining| RunState::Paused { remaining })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pomodoro::{set_by_phase, CyclePhase, Phase, PhaseEnded, Preset};
    use crate::settings::PomodoroSettings;
    use serde_json::json;

    const NOW: f64 = 1_766_500_000.0;

    fn pomo() -> Pomodoro {
        Pomodoro::new(PomodoroSettings::default())
    }

    fn at(mode: Mode) -> Timer {
        Timer {
            mode,
            ..Default::default()
        }
    }

    /// Guarda, cierra Notchi y vuelve en `later`.
    fn restart(p: &Pomodoro, t: &Timer, later: f64) -> (Pomodoro, Timer) {
        let saved = serde_json::to_string(&t.save(p)).unwrap();
        let mut q = Pomodoro::new(p.cfg.clone());
        let back = Timer::load(&serde_json::from_str(&saved).unwrap(), &mut q, later, false);
        (q, back)
    }

    #[test]
    fn a_phase_sounds_like_itself_or_like_the_notices() {
        let mut a = Alerts::default();
        assert_eq!(end_sound(&a, Sound::General), a.sound(Kind::PomodoroEnd));
        assert_eq!(end_sound(&a, Sound::Mail), Some(Sound::Mail));
        assert_eq!(end_sound(&a, Sound::Off), None);
        a.each_mut(Kind::PomodoroEnd).sound = Sound::Off;
        assert_eq!(
            (end_sound(&a, Sound::General), end_sound(&a, Sound::Mail)),
            (None, Some(Sound::Mail))
        );
    }

    #[test]
    fn what_waits_for_the_fullscreen_to_end_adds_up() {
        let e = |mode, sound, open| Ended { mode, sound, open };
        let count = e(Mode::Countdown, Some(Sound::Reminder), true);
        let hushed = e(Mode::Pomodoro, None, false);
        assert_eq!(hushed.after(None), hushed);
        // Una fase sin sonido y que no abre no se come la cuenta atrás.
        assert_eq!(hushed.after(Some(count)), count);
        assert_eq!(count.after(Some(hushed)), count);
        // Si avisan los dos, el último.
        let phase = e(Mode::Pomodoro, Some(Sound::Mail), true);
        assert_eq!(phase.after(Some(count)), phase);
        // Uno suena y el otro abre: las dos cosas, en la página del que abre.
        let rings = e(Mode::Pomodoro, Some(Sound::Mail), false);
        let opens = e(Mode::Countdown, None, true);
        let both = e(Mode::Countdown, Some(Sound::Mail), true);
        assert_eq!((rings.after(Some(opens)), opens.after(Some(rings))), (both, both));
    }

    #[test]
    fn a_countdown_runs_pauses_and_ends_once() {
        let mut t = at(Mode::Countdown);
        assert_eq!(t.left(0.0), 600.0);
        t.toggle(0.0);
        assert_eq!((t.left(60.0), t.progress(300.0)), (540.0, 0.5));
        t.toggle(100.0);
        assert_eq!((t.left(9e9), t.tick(9e9)), (500.0, None));
        t.toggle(200.0);
        assert_eq!(t.tick(699.0), None);
        assert_eq!(t.tick(900.0), Some(700.0), "a su hora");
        assert!(t.is_over() && !t.is_running());
        assert_eq!((t.tick(901.0), t.left(901.0)), (None, 0.0));
        // Otra vez, entera.
        t.toggle(1000.0);
        assert_eq!(t.left(1000.0), 600.0);
        t.reset();
        assert_eq!((t.left(2000.0), t.is_over()), (600.0, false));
    }

    #[test]
    fn the_steps_grow_with_the_time() {
        let mut t = at(Mode::Countdown);
        let mut seen = Vec::new();
        for _ in 0..13 {
            t.step(true, 0.0);
            seen.push(t.min);
        }
        assert_eq!(seen, [15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 75, 90, 105]);
        t.min = 62;
        t.step(false, 0.0);
        assert_eq!(t.min, 60);
        t.step(false, 0.0);
        assert_eq!(t.min, 55);
        t.min = 11;
        for want in [10, 9, 8] {
            t.step(false, 0.0);
            assert_eq!(t.min, want);
        }
        t.min = 1;
        t.step(false, 0.0);
        assert_eq!(t.min, 1);
        t.min = COUNT_MAX;
        t.step(true, 0.0);
        assert_eq!(t.min, COUNT_MAX);
    }

    #[test]
    fn while_it_counts_a_step_is_one_minute_and_never_ends_it() {
        let mut t = at(Mode::Countdown);
        t.toggle(0.0);
        t.step(true, 0.0);
        assert_eq!((t.left(0.0), t.min), (660.0, 10), "lo puesto no cambia");
        for _ in 0..20 {
            t.step(false, 0.0);
        }
        assert_eq!(t.left(0.0), 60.0);
        t.toggle(30.0);
        t.step(false, 30.0);
        assert_eq!(t.left(0.0), 30.0);
        t.step(true, 30.0);
        assert_eq!((t.left(0.0), t.is_running()), (90.0, false));
        // Acabada, vuelve a lo puesto.
        t.toggle(30.0);
        t.tick(500.0);
        t.step(true, 500.0);
        assert_eq!((t.left(500.0), t.is_over()), (900.0, false));
    }

    #[test]
    fn a_stopwatch_adds_up_its_stretches() {
        let mut t = at(Mode::Stopwatch);
        assert_eq!(t.elapsed(5.0), 0.0);
        t.toggle(10.0);
        t.toggle(25.5);
        assert_eq!(t.elapsed(99.0), 15.5);
        t.toggle(100.0);
        assert_eq!(t.elapsed(110.0), 25.5);
        assert_eq!(t.elapsed(50.0), 15.5, "un reloj que va atrás no resta");
        t.reset();
        assert_eq!((t.elapsed(200.0), t.is_running()), (0.0, false));
    }

    #[test]
    fn the_three_do_not_touch_each_other() {
        let mut p = pomo();
        p.start(0.0);
        let mut t = at(Mode::Countdown);
        t.toggle(0.0);
        t.mode = Mode::Stopwatch;
        t.toggle(0.0);
        t.reset();
        assert!(p.is_running() && t.count != RunState::Idle);
        assert_eq!(t.tick(600.0), Some(600.0), "acaba aunque no se mire");
        t.stop();
        assert_eq!(t, at(Mode::Stopwatch));
    }

    #[test]
    fn a_hidden_stopwatch_wakes_nothing() {
        let mut t = at(Mode::Stopwatch);
        assert_eq!(t.next_wake(0.0, true), None, "parado");
        t.toggle(0.25);
        assert_eq!(t.next_wake(10.0, false), None);
        assert_eq!(t.next_wake(10.0, true), Some(0.25), "al cambiar el segundo");
        t.mode = Mode::Pomodoro;
        assert_eq!(t.next_wake(10.0, true), None);
        // La cuenta atrás, a su final, y a cada segundo si se ve.
        let mut t = at(Mode::Countdown);
        t.toggle(0.0);
        assert_eq!((t.next_wake(100.0, false), t.next_wake(100.5, true)), (Some(500.0), Some(0.5)));
        t.mode = Mode::Pomodoro;
        assert_eq!(t.next_wake(100.5, true), Some(499.5));
    }

    #[test]
    fn a_clock_set_back_does_not_freeze_the_stopwatch() {
        let mut t = at(Mode::Stopwatch);
        (t.since, t.base) = (Some(NOW), 12.75);
        // Mientras no avanza, no hay que despertar sin parar.
        assert_eq!(t.next_wake(NOW - 3600.0, true), Some(1.0));
        let saved = t.save(&pomo());
        assert!(!t.clock_moved(NOW), "nada que mover");
        assert!(t.clock_moved(NOW - 3600.0));
        assert_eq!(t.elapsed(NOW - 3590.0), 22.75);
        assert!(!at(Mode::Stopwatch).clock_moved(0.0), "parado");
        // Igual si el reloj cambió con Notchi cerrado.
        let t = Timer::load(&saved, &mut pomo(), NOW - 3600.0, false);
        assert_eq!(t.elapsed(NOW - 3590.0), 22.75);
    }

    #[test]
    fn what_counts_is_the_pomodoro_first() {
        let (mut p, mut t) = (pomo(), at(Mode::Stopwatch));
        assert_eq!(t.counting(&p, 0.0), None);
        t.toggle(0.0);
        assert_eq!(t.counting(&p, 65.0), Some((Mode::Stopwatch, 65.0)));
        t.mode = Mode::Countdown;
        t.toggle(0.0);
        assert_eq!(t.counting(&p, 60.0), Some((Mode::Countdown, 540.0)));
        p.start(0.0);
        assert_eq!(t.counting(&p, 60.0), Some((Mode::Pomodoro, 1440.0)));
        p.pause(60.0);
        assert_eq!(t.counting(&p, 60.0).unwrap().0, Mode::Countdown);
    }

    #[test]
    fn the_time_is_written_as_it_is_counted() {
        assert_eq!(Mode::Pomodoro.fmt(7200.0), "120:00", "como siempre");
        assert_eq!(Mode::Countdown.fmt(59.2), "01:00");
        assert_eq!(Mode::Countdown.fmt(5400.0), "1:30:00");
        assert_eq!(Mode::Stopwatch.fmt(59.9), "00:59");
        assert_eq!(Mode::Stopwatch.fmt(36_061.0), "10:01:01");
        assert_eq!((Mode::Countdown.minutes(61.0), Mode::Stopwatch.minutes(119.0)), (2, 1));
        // Lo que falta para que cambie: el cronómetro sube.
        assert_eq!(Mode::Countdown.as_left(61.5), 61.5);
        assert!((Mode::Stopwatch.as_left(61.5).rem_euclid(60.0) - 58.5).abs() < 1e-6);
    }

    #[test]
    fn nothing_is_written_until_something_counts() {
        let (mut p, mut t) = (pomo(), Timer::default());
        assert!(t.save(&p).is_null());
        p.start(NOW);
        assert_eq!(
            t.save(&p),
            json!({"pomodoro": {"phase": "focus", "at": 0.0, "done": 0.0, "round": 0.0, "ends_at": NOW + 1500.0}})
        );
        p.reset();
        t.mode = Mode::Countdown;
        t.min = 20;
        assert_eq!(t.save(&p), json!({"mode": "countdown", "min": 20.0}));
    }

    #[test]
    fn what_was_running_goes_on_after_a_restart() {
        let (mut p, mut t) = (pomo(), at(Mode::Stopwatch));
        t.toggle(NOW);
        t.mode = Mode::Countdown;
        t.min = 45;
        t.toggle(NOW);
        // Segunda concentración.
        p.start(NOW - 1800.0);
        p.tick(NOW);
        p.start(NOW);
        let (q, u) = restart(&p, &t, NOW + 100.0);
        assert_eq!(u, t);
        assert_eq!((q.phase, q.run, q.cycle_done), (p.phase, p.run, 1));
        assert_eq!((q.remaining(NOW + 100.0), u.elapsed(NOW + 100.0)), (1400.0, 100.0));
        // En pausa, igual, aunque pase una semana.
        p.pause(NOW + 200.0);
        t.toggle(NOW + 200.0);
        let (q, u) = restart(&p, &t, NOW + 7.0 * 86400.0);
        assert_eq!((q.remaining(0.0), u.left(0.0)), (1300.0, 2500.0));
        assert!(!q.is_running() && !u.is_running());
    }

    #[test]
    fn a_list_comes_back_to_its_phase_and_round() {
        let mut c = PomodoroSettings::default();
        set_by_phase(&mut c, true);
        c.rounds = 3;
        let mut p = Pomodoro::new(c);
        p.step(false);
        p.round = 1;
        p.start(NOW);
        let (q, _) = restart(&p, &Timer::default(), NOW + 1.0);
        assert_eq!((q.at, q.phase, q.round, q.run), (7, Phase::LongBreak, 1, p.run));
        // Si la lista ya no llega ahí, esa cuenta se olvida.
        let v = Timer::default().save(&p);
        let mut short = p.cfg.clone();
        short.phases.truncate(3);
        let mut q = Pomodoro::new(short);
        Timer::load(&v, &mut q, NOW + 1.0, false);
        assert_eq!((q.at, q.run), (0, RunState::Idle));
    }

    #[test]
    fn what_ended_while_closed_ends_or_is_forgotten() {
        let (mut p, mut t) = (pomo(), at(Mode::Countdown));
        p.start(NOW);
        t.toggle(NOW);
        let (mut q, mut u) = restart(&p, &t, NOW + 3600.0);
        assert_eq!(u.tick(NOW + 3600.0), Some(NOW + 600.0));
        assert_eq!(q.tick_back(NOW + 3600.0).unwrap().ended, Phase::Focus);
        assert!(late(NOW + 600.0, NOW + 3600.0) && !late(NOW + 600.0, NOW + 800.0));
        // Al día siguiente es otra sesión.
        let (q, u) = restart(&p, &t, NOW + 86400.0);
        assert_eq!((q.run, u.count), (RunState::Idle, RunState::Idle));
    }

    /// Cierra Notchi con `p`, vuelve en `later` y cierra lo vencido, como al
    /// arrancar; `launch`, con "Empezar al iniciar Notchi".
    fn reopen(p: &Pomodoro, later: f64, launch: bool) -> (Pomodoro, Option<PhaseEnded>) {
        let mut q = Pomodoro::new(p.cfg.clone());
        Timer::load(&Timer::default().save(p), &mut q, later, launch);
        let e = q.tick_back(later);
        (q, e)
    }

    /// "Pausa de pantalla" (55/5, todo solo), con el trabajo acabando en `NOW`.
    fn screen_break() -> Pomodoro {
        let mut c = PomodoroSettings::default();
        Preset::ScreenBreak.apply(&mut c);
        let mut p = Pomodoro::new(c);
        p.start(NOW - 3300.0);
        p
    }

    #[test]
    fn starting_with_notchi_only_goes_on_with_what_is_recent() {
        let mut p = screen_break();
        // Acababa a las 14:20 y el equipo se enciende a las 17:21: se acaba de
        // sentar, empieza de cero y no acaba nada.
        let (mut q, e) = reopen(&p, NOW + 10_860.0, true);
        assert_eq!((e, q.run, q.phase), (None, RunState::Idle, Phase::Focus));
        q.start(NOW + 10_860.0);
        assert_eq!(q.remaining(NOW + 10_860.0), 3300.0);
        // Un reinicio a media fase, o que acaba de vencer, sigue.
        let (q, e) = reopen(&p, NOW - 60.0, true);
        assert_eq!((e, q.remaining(NOW - 60.0)), (None, 60.0));
        let (q, e) = reopen(&p, NOW + 120.0, true);
        assert_eq!((e.unwrap().ended, q.phase, q.is_running()), (Phase::Focus, Phase::ShortBreak, true));
        assert_eq!(reopen(&p, NOW + 301.0, true).0.run, RunState::Idle);
        // En pausa no se sabe desde cuándo: también de cero.
        p.pause(NOW - 180.0);
        assert_eq!(reopen(&p, NOW + DAY, true).0.run, RunState::Idle);
        assert_eq!(reopen(&p, NOW + DAY, false).0.run, RunState::Paused { remaining: 180.0 });
        // De cero es la primera fase del ciclo.
        let mut p = pomo();
        p.start(NOW - 4000.0);
        p.tick(NOW - 2500.0);
        assert_eq!((p.phase, p.cycle_done), (Phase::ShortBreak, 1));
        let (q, _) = reopen(&p, NOW, true);
        assert_eq!((q.phase, q.cycle_done), (Phase::Focus, 0));
    }

    #[test]
    fn with_notchi_closed_only_the_phase_in_progress_ends() {
        let p = screen_break();
        // Hace rato: pasa a la siguiente, que espera; no hay bucle a oscuras.
        let (q, e) = reopen(&p, NOW + 10_860.0, false);
        let e = e.unwrap();
        assert_eq!((e.ended, e.at, e.auto_started), (Phase::Focus, NOW, false));
        assert!(late(e.at, NOW + 10_860.0));
        assert_eq!((q.phase, q.run), (Phase::ShortBreak, RunState::Idle));
        // Hace nada: la siguiente empieza al volver, entera.
        let (q, e) = reopen(&p, NOW + 120.0, false);
        assert!(e.unwrap().auto_started);
        assert_eq!((q.phase, q.remaining(NOW + 120.0)), (Phase::ShortBreak, 300.0));
        // Con fases de un minuto, igual: una sola.
        let mut c = PomodoroSettings {
            by_phase: true,
            ..Default::default()
        };
        c.phases = vec![
            CyclePhase {
                min: 1,
                ..Default::default()
            };
            6
        ];
        let mut p = Pomodoro::new(c);
        p.start(NOW);
        let (q, e) = reopen(&p, NOW + 290.0, false);
        assert_eq!((e.unwrap().at, q.at, q.remaining(NOW + 290.0)), (NOW + 60.0, 1, 60.0));
        // La última vuelta sigue siendo la última.
        let mut p = screen_break();
        p.cfg.rounds = 1;
        p.phase = Phase::ShortBreak;
        let (q, e) = reopen(&p, NOW + 60.0, false);
        assert!(!e.unwrap().auto_started && !q.is_running());
    }

    #[test]
    fn a_timer_edited_by_hand_never_breaks() {
        let load = |v: Value| {
            let mut p = pomo();
            let t = Timer::load(&v, &mut p, NOW, false);
            // Y nunca se queda dando vueltas.
            p.tick(NOW);
            (p, t)
        };
        for v in [
            json!(null),
            json!(3),
            json!([1]),
            json!({"mode": 4, "min": "x", "pomodoro": 5, "countdown": [], "stopwatch": "x"}),
        ] {
            let (p, t) = load(v);
            assert_eq!((p.run, t), (RunState::Idle, Timer::default()));
        }
        for bad in [
            json!({"ends_at": -1e300}),
            json!({"ends_at": 1e300}),
            json!({"ends_at": "x"}),
            json!({"left": -5}),
            json!({"left": 1e12}),
            json!({}),
        ] {
            let (p, t) = load(json!({"pomodoro": bad, "countdown": bad}));
            assert_eq!((p.run, t), (RunState::Idle, Timer::default()), "{bad}");
        }
        for bad in [
            json!({"since": 1e300}),
            json!({"since": 0}),
            json!({"base": -3}),
            json!({"base": 1e300}),
        ] {
            assert_eq!(load(json!({"stopwatch": bad})).1, Timer::default(), "{bad}");
        }
        assert_eq!(load(json!({"min": 0})).1.min, 1);
        assert_eq!(load(json!({"min": 1e9 as u64})).1.min, COUNT_MAX);
        let (p, _) = load(json!({"pomodoro": {"phase": "siesta", "at": 99, "done": 4_000_000_000u32, "round": 9, "left": 60}}));
        assert_eq!((p.phase, p.remaining(0.0), p.cycle_position()), (Phase::Focus, 60.0, Some((4, 4))));
    }
}
