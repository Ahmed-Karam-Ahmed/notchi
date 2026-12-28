//! Las fases del Pomodoro (sección 5.6 del diseño): concentración, descanso
//! corto y, cada `long_every` concentraciones (o nunca), descanso largo. El
//! tiempo son segundos de reloj de pared que pasa quien llama: si el PC
//! duerme, el tiempo dormido cuenta (D44). Los nombres, el ritmo y lo que
//! arranca solo vienen de los ajustes, con preajustes ([`Preset`], D126).
//!
//! El ciclo también puede ser una lista de fases del usuario (`by_phase`,
//! D189): entonces cada una dice su duración, su color, cómo suena, si
//! empieza sola y si abre el notch, y se recorren en su orden.

use crate::geom::{palette, Color};
use crate::i18n::{minutes, Text};
use crate::notify::Sound;
use crate::settings::{PomodoroSettings, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

names! {
    /// Una fase: cómo se escribe en los archivos y su nombre de siempre (el de
    /// un ajuste vacío).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Phase {
        #[default]
        Focus = "focus" => Text::new("Focus"),
        ShortBreak = "short_break" => Text::new("Break"),
        LongBreak = "long_break" => Text::new("Long break"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunState {
    Idle,
    Running { ends_at: f64 },
    Paused { remaining: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaseEnded {
    pub ended: Phase,
    pub next: Phase,
    /// Si la fase siguiente arrancó sola.
    pub auto_started: bool,
    /// Lo que suena por la que acabó (`General`, lo de Avisos) y si abre el
    /// notch.
    pub sound: Sound,
    pub open: bool,
    /// Cuándo acabó (reloj de pared).
    pub at: f64,
}

/// Una fase del ciclo del usuario (D189).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CyclePhase {
    pub kind: Phase,
    /// Vacío = el de su tipo.
    pub name: String,
    pub min: u32,
    /// `#RRGGBB`; vacío = el de su tipo.
    pub color: String,
    /// Lo que suena cuando acaba.
    pub sound: Sound,
    /// Empieza sola al acabar la anterior.
    pub auto: bool,
    /// Abre el notch cuando acaba.
    pub open: bool,
}

/// Las fases que caben en un ciclo: un límite de seguridad.
pub const PHASES_MAX: usize = 32;
/// Lo que puede durar una fase de la lista (min).
pub const PHASE_MIN_MAX: u32 = 180;
/// Las vueltas que se pueden pedir; 0 = sin fin.
pub const ROUNDS_MAX: u32 = 20;

impl Default for CyclePhase {
    fn default() -> Self {
        Self {
            kind: Phase::Focus,
            name: String::new(),
            min: 25,
            color: String::new(),
            sound: Sound::General,
            auto: true,
            open: true,
        }
    }
}

// Por un `Value`: el mismo código que ya escribe y lee el resto.
impl Serialize for CyclePhase {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(s)
    }
}

/// Campo a campo: lo que no se entiende toma el valor de serie; lo que no es
/// un objeto se salta.
impl<'de> Deserialize<'de> for CyclePhase {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if !v.is_object() {
            return Err(serde::de::Error::custom("phase"));
        }
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let on = |k: &str| v[k].as_bool().unwrap_or(true);
        Ok(Self {
            kind: Phase::read(v.get("kind")).unwrap_or_default(),
            name: text("name"),
            min: v["min"].as_u64().map_or(25, |n| n.min(PHASE_MIN_MAX as u64) as u32),
            color: text("color"),
            sound: Sound::read(v.get("sound")).unwrap_or(Sound::General),
            auto: on("auto"),
            open: on("open"),
        })
    }
}

impl CyclePhase {
    #[inline(never)]
    fn to_value(&self) -> Value {
        json!({
            "kind": self.kind,
            "name": self.name,
            "min": self.min,
            "color": self.color,
            "sound": self.sound,
            "auto": self.auto,
            "open": self.open,
        })
    }

    /// El color de la fase, si tiene uno suyo.
    pub fn own_color(&self) -> Option<Color> {
        crate::skin::parse(&self.color).map(Color::hex)
    }

    pub fn shown_name(&self) -> &str {
        match self.name.trim() {
            "" => self.kind.label(),
            name => name,
        }
    }
}

/// Las filas del desplegable de la lista: "2 · Descanso · 5 min".
#[inline(never)]
pub fn phase_rows(c: &PomodoroSettings) -> Vec<String> {
    let row = |(i, x): (usize, &CyclePhase)| format!("{} · {} · {}", i + 1, x.shown_name(), minutes(x.min as u64));
    c.phases.iter().enumerate().map(row).collect()
}

/// El color con que se ve una fase de la lista con la skin de ahora.
#[inline(never)]
pub fn phase_swatch(s: &Settings, i: usize) -> Color {
    let x = &s.pomodoro.phases[i];
    let usual = || s.shown_color(x.kind.color());
    x.own_color().unwrap_or_else(usual)
}

#[derive(Clone, Debug)]
pub struct Pomodoro {
    pub cfg: PomodoroSettings,
    pub phase: Phase,
    pub run: RunState,
    /// Concentraciones completadas en el ciclo actual (hasta el descanso largo).
    pub cycle_done: u32,
    /// La fase de la lista (con `by_phase`).
    pub at: usize,
    /// Vueltas completas, si se pidió un número de ellas.
    pub round: u32,
}

impl Phase {
    /// El color de su tipo, antes de los acentos de la skin.
    pub fn color(self) -> Color {
        if self.is_break() {
            palette::BREAK
        } else {
            palette::FOCUS
        }
    }

    pub fn is_break(self) -> bool {
        self != Phase::Focus
    }
}

/// El nombre de `phase` con estos ajustes: el puesto por el usuario o el de
/// siempre.
pub fn phase_name(cfg: &PomodoroSettings, phase: Phase) -> &str {
    let custom = match phase {
        Phase::Focus => &cfg.focus_name,
        Phase::ShortBreak => &cfg.short_name,
        Phase::LongBreak => &cfg.long_name,
    };
    match custom.trim() {
        "" => phase.label(),
        name => name,
    }
}

/// Los preajustes de Ajustes > Pomodoro. Rellenan todo menos el sonido y el
/// abrir al terminar; no se guardan: [`Preset::of`] los reconoce en los valores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// 25/5/15 con un descanso largo cada 4 (el de siempre).
    Classic,
    /// 50/10, sin descanso largo.
    LongBlocks,
    /// 55 de trabajo y 5 para descansar la vista, en bucle desde que arranca
    /// Notchi (el caso del propietario).
    ScreenBreak,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Classic, Preset::LongBlocks, Preset::ScreenBreak];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Classic => crate::t!("Classic"),
            Preset::LongBlocks => crate::t!("Long blocks"),
            Preset::ScreenBreak => crate::t!("Screen break"),
        }
    }

    #[inline(never)]
    pub fn apply(self, c: &mut PomodoroSettings) {
        let (focus, short, long, every, auto_focus, start, names) = match self {
            Preset::Classic => (25, 5, 15, 4, false, false, ["", "", ""]),
            Preset::LongBlocks => (50, 10, 15, 0, false, false, ["", "", ""]),
            Preset::ScreenBreak => (55, 5, 15, 0, true, true, [crate::t!("Work"), crate::t!("Rest your eyes"), ""]),
        };
        c.focus_min = focus;
        c.short_min = short;
        c.long_min = long;
        c.long_every = every;
        c.auto_breaks = true;
        // La lista del usuario se queda guardada, apagada (D189).
        c.by_phase = false;
        c.rounds = 0;
        c.auto_focus = auto_focus;
        c.start_on_launch = start;
        c.focus_name = names[0].into();
        c.short_name = names[1].into();
        c.long_name = names[2].into();
    }

    /// El preajuste que dan estos ajustes, o `None` ("Personalizado").
    pub fn of(c: &PomodoroSettings) -> Option<Preset> {
        Self::ALL.into_iter().find(|p| {
            let mut x = c.clone();
            p.apply(&mut x);
            x == *c
        })
    }
}

/// Los preajustes propios que caben (D181).
pub const PRESETS_MAX: usize = 8;

/// Pone un preajuste propio: todo menos "Abrir el notch" y el sonido de
/// antes, que son de quien lo usa y no del ritmo. Uno sin lista no borra la
/// que haya.
pub fn apply_own(p: &PomodoroSettings, c: &mut PomodoroSettings) {
    let (open, sound) = (c.open_on_end, c.sound);
    let phases = std::mem::take(&mut c.phases);
    *c = p.clone();
    if !p.by_phase {
        c.phases = phases;
    }
    c.open_on_end = open;
    c.sound = sound;
}

/// Si `c` es el preajuste propio `p`.
pub(crate) fn is_own(p: &PomodoroSettings, c: &PomodoroSettings) -> bool {
    let mut x = c.clone();
    apply_own(p, &mut x);
    x == *c
}

/// El nombre de un preajuste propio: sus duraciones, con el nombre de la
/// concentración delante si lo tiene (`"Tesis · 40/5/15 min"`); con lista,
/// cuántas fases y cuánto duran (`"Tesis · 6 fases · 150 min"`).
#[inline(never)]
pub fn own_label(p: &PomodoroSettings) -> String {
    if p.by_phase {
        let total: u32 = p.phases.iter().map(|x| x.min).sum();
        let first = p.phases.first().map_or("", |x| x.shown_name());
        let n = crate::tn!("{n} phase", "{n} phases", p.phases.len());
        return format!("{first} · {n} · {}", crate::i18n::minutes(total as u64));
    }
    let times = crate::tf!(
        "{focus}/{short}/{long} min",
        focus = p.focus_min,
        short = p.short_min,
        long = p.long_min
    );
    match p.focus_name.trim() {
        "" => times,
        name => format!("{name} · {times}"),
    }
}

/// La lista Preajuste: los de serie, los propios y "Personalizado".
#[inline(never)]
pub fn preset_labels(s: &crate::settings::Settings) -> Vec<String> {
    let mut l: Vec<String> = Preset::ALL.iter().map(|p| p.label().to_string()).collect();
    l.extend(s.pomodoro_presets.iter().map(own_label));
    l.push(crate::t!("Custom").to_string());
    l
}

/// El preajuste propio que es lo de ahora, si lo es (y no uno de serie).
#[inline(never)]
pub fn own_selected(s: &crate::settings::Settings) -> Option<usize> {
    if Preset::of(&s.pomodoro).is_some() {
        return None;
    }
    s.pomodoro_presets.iter().position(|p| is_own(p, &s.pomodoro))
}

/// La opción elegida de `preset_labels`.
#[inline(never)]
pub fn preset_index(s: &crate::settings::Settings) -> usize {
    if let Some(p) = Preset::of(&s.pomodoro) {
        return Preset::ALL.iter().position(|x| *x == p).unwrap_or(0);
    }
    own_selected(s).map_or(Preset::ALL.len() + s.pomodoro_presets.len(), |i| Preset::ALL.len() + i)
}

/// Elige la opción `i` de `preset_labels`; "Personalizado" no cambia nada.
#[inline(never)]
pub fn choose_preset(s: &mut crate::settings::Settings, i: usize) {
    if let Some(p) = Preset::ALL.get(i) {
        p.apply(&mut s.pomodoro);
    } else if let Some(p) = s.pomodoro_presets.get(i - Preset::ALL.len()).cloned() {
        apply_own(&p, &mut s.pomodoro);
    }
}

/// Ya no cabe ningún preajuste propio más.
pub fn preset_full(s: &crate::settings::Settings) -> bool {
    s.pomodoro_presets.len() >= PRESETS_MAX
}

/// Guarda lo de ahora como preajuste propio; no si ya es uno (de serie o
/// propio) o no caben más.
#[inline(never)]
pub fn save_preset(s: &mut crate::settings::Settings) -> bool {
    if preset_full(s) || preset_index(s) < Preset::ALL.len() + s.pomodoro_presets.len() {
        return false;
    }
    let mut p = s.pomodoro.clone();
    p.open_on_end = true;
    p.sound = true;
    if !p.by_phase {
        p.phases.clear();
    }
    s.pomodoro_presets.push(p);
    true
}

/// Borra el preajuste propio elegido; lo de ahora no cambia.
#[inline(never)]
pub fn delete_preset(s: &mut crate::settings::Settings) -> bool {
    match own_selected(s) {
        Some(i) => {
            s.pomodoro_presets.remove(i);
            true
        }
        None => false,
    }
}

/// El ciclo de siempre, fase a fase.
pub fn expand(c: &PomodoroSettings) -> Vec<CyclePhase> {
    let phase = |kind: Phase| {
        let (name, min, auto) = match kind {
            Phase::Focus => (&c.focus_name, c.focus_min, c.auto_focus),
            Phase::ShortBreak => (&c.short_name, c.short_min, c.auto_breaks),
            Phase::LongBreak => (&c.long_name, c.long_min, c.auto_breaks),
        };
        CyclePhase {
            kind,
            name: name.clone(),
            min,
            auto,
            open: c.open_on_end,
            ..Default::default()
        }
    };
    let every = c.long_every.max(1);
    let mut l = Vec::with_capacity(2 * every as usize);
    for i in 1..=every {
        l.push(phase(Phase::Focus));
        l.push(phase(if i == c.long_every { Phase::LongBreak } else { Phase::ShortBreak }));
    }
    l
}

/// "Fase a fase": la primera vez la lista sale del ciclo de siempre; al
/// apagarlo se guarda.
#[inline(never)]
pub fn set_by_phase(c: &mut PomodoroSettings, on: bool) {
    if on && c.phases.is_empty() {
        c.phases = expand(c);
    }
    c.by_phase = on;
}

/// Lo que se hace con un elemento de una lista en Configuración: las fases,
/// los contadores y las reglas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListEdit {
    Up,
    Down,
    /// Una más: en las fases y las reglas, una copia detrás.
    Add,
    Delete,
}

/// Sube, baja o quita el elemento `i` de `l` y devuelve cuál queda elegido.
/// Añadir es de cada lista: aquí no hace nada.
pub fn edit_items<T>(l: &mut Vec<T>, i: usize, e: ListEdit) -> usize {
    let Some(last) = l.len().checked_sub(1) else {
        return 0;
    };
    let i = i.min(last);
    let to = match e {
        ListEdit::Up if i > 0 => i - 1,
        ListEdit::Down if i < last => i + 1,
        ListEdit::Delete => {
            l.remove(i);
            return i.min(last.saturating_sub(1));
        }
        _ => return i,
    };
    l.swap(i, to);
    to
}

/// [`edit_items`] sobre las fases, y añadir una copia detrás. Sin fases,
/// vuelve el ciclo de siempre.
#[inline(never)]
pub fn edit_list(c: &mut PomodoroSettings, i: usize, e: ListEdit) -> usize {
    let l = &mut c.phases;
    if e == ListEdit::Add && i < l.len() && l.len() < PHASES_MAX {
        l.insert(i, l[i].clone());
        return i + 1;
    }
    let to = edit_items(l, i, e);
    c.by_phase &= !c.phases.is_empty();
    to
}

impl Pomodoro {
    #[inline(never)]
    pub fn new(cfg: PomodoroSettings) -> Self {
        let mut p = Self {
            cfg,
            phase: Phase::Focus,
            run: RunState::Idle,
            cycle_done: 0,
            at: 0,
            round: 0,
        };
        p.go(0);
        p
    }

    /// La lista, si el ciclo es una.
    fn list(&self) -> &[CyclePhase] {
        if self.cfg.by_phase {
            &self.cfg.phases
        } else {
            &[]
        }
    }

    /// La fase de la lista en la que está.
    pub fn listed(&self) -> Option<&CyclePhase> {
        self.list().get(self.at)
    }

    /// Pasa a la fase `at` de la lista (con el ciclo de siempre, nada).
    fn go(&mut self, at: usize) {
        self.at = at.min(self.list().len().saturating_sub(1));
        if let Some(k) = self.listed().map(|p| p.kind) {
            self.phase = k;
        }
    }

    /// Vuelve a donde se guardó: la fase `at` de la lista o, con el ciclo de
    /// siempre, `phase`. `false` si la lista ya no llega ahí.
    pub(crate) fn resume(&mut self, at: usize, phase: Option<Phase>) -> bool {
        if self.listed().is_some() {
            let there = at < self.list().len();
            if there {
                self.go(at);
            }
            return there;
        }
        self.phase = phase.unwrap_or_default();
        true
    }

    /// Los ajustes cambiaron: la cuenta sigue como iba, en la misma fase
    /// esté donde esté ahora, o en la que ocupa su sitio si se quitó.
    #[inline(never)]
    pub fn set_cfg(&mut self, cfg: PomodoroSettings) {
        let was = self.list().to_vec();
        let (before, every) = (self.at, cfg.long_every);
        self.cfg = cfg;
        let list = self.list();
        match was.get(before) {
            // De una lista al ciclo de siempre: las concentraciones de antes.
            Some(_) if list.is_empty() => {
                let done = self.cfg.phases.iter().take(before).filter(|p| p.kind == Phase::Focus).count() as u32;
                let most = if self.phase.is_break() { every } else { every.saturating_sub(1) };
                self.cycle_done = done.min(most);
                self.at = 0;
            }
            Some(w) => {
                // Lo que cambió está detrás, delante o es ella misma, movida
                // o editada en su sitio.
                let head = was.iter().zip(list).take_while(|(a, b)| a == b).count();
                let moved = (before + list.len()).checked_sub(was.len()).filter(|n| was[before..] == list[*n..]);
                // Movida: ella está al lado y la de al lado, en su sitio (una
                // copia igual junto a ella no basta).
                let beside = |i: &usize| list.get(*i) == Some(w) && list.get(before) == was.get(*i);
                let swapped = [before + 1, before.wrapping_sub(1)]
                    .into_iter()
                    .find(|i| was.len() == list.len() && list.get(before) != Some(w) && beside(i));
                self.go(if head > before {
                    before
                } else {
                    moved.or(swapped).unwrap_or(before)
                });
            }
            // Del ciclo de siempre a una lista: cada concentración y su
            // descanso son dos.
            None if !list.is_empty() => {
                let at = 2 * self.cycle_done as usize;
                self.go(match (self.phase.is_break(), at) {
                    (false, _) => at,
                    (true, 0) => 1,
                    (true, _) => at - 1,
                });
            }
            None => {}
        }
    }

    /// Lo que dura la fase actual, en segundos.
    #[inline(never)]
    pub fn duration(&self) -> f64 {
        let min = self.listed().map_or(
            match self.phase {
                Phase::Focus => self.cfg.focus_min,
                Phase::ShortBreak => self.cfg.short_min,
                Phase::LongBreak => self.cfg.long_min,
            },
            |p| p.min,
        );
        (min.max(1) as f64) * 60.0
    }

    pub fn remaining(&self, now: f64) -> f64 {
        self.run.left(now).unwrap_or_else(|| self.duration())
    }

    /// Fracción transcurrida (0..=1) de la fase actual.
    pub fn progress(&self, now: f64) -> f32 {
        (1.0 - self.remaining(now) / self.duration()).clamp(0.0, 1.0) as f32
    }

    pub fn is_running(&self) -> bool {
        matches!(self.run, RunState::Running { .. })
    }

    pub fn start(&mut self, now: f64) {
        self.run = self.run.started(now, self.duration());
    }

    pub fn pause(&mut self, now: f64) {
        self.run = self.run.paused(now);
    }

    pub fn toggle(&mut self, now: f64) {
        if self.is_running() {
            self.pause(now)
        } else {
            self.start(now)
        }
    }

    /// Para y vuelve al principio de la fase actual; en una lista ya parada,
    /// a la primera.
    pub fn reset(&mut self) {
        if self.run == RunState::Idle && self.listed().is_some() {
            self.round = 0;
            self.go(0);
        }
        self.run = RunState::Idle;
    }

    /// Cambia a `phase` (elegida por el usuario), parada al principio.
    /// Elegir otra cosa que el descanso largo cuando toca cuenta como
    /// saltárselo: el ciclo vuelve a empezar, como al terminar uno.
    #[inline(never)]
    pub fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.run = RunState::Idle;
        if phase != Phase::LongBreak && self.cycle_done >= self.cfg.long_every {
            if self.cfg.long_every > 0 {
                self.end_round();
            }
            self.cycle_done = 0;
        }
    }

    /// El índice de la fase de al lado en la lista, dando la vuelta.
    fn next_at(&self, forward: bool) -> usize {
        let n = self.list().len().max(1);
        (self.at + if forward { 1 } else { n - 1 }) % n
    }

    /// La siguiente (o la anterior) de la lista, parada al principio.
    #[inline(never)]
    pub fn step(&mut self, forward: bool) {
        self.run = RunState::Idle;
        self.go(self.next_at(forward));
    }

    /// Los botones de los lados: su fase y su nombre. En una lista, la
    /// anterior y la siguiente; si no, el descanso y la concentración.
    #[inline(never)]
    pub fn beside(&self, forward: bool) -> (Phase, &str) {
        match self.list().get(self.next_at(forward)) {
            Some(p) => (p.kind, p.shown_name()),
            None => {
                let k = if forward { Phase::Focus } else { Phase::ShortBreak };
                (k, phase_name(&self.cfg, k))
            }
        }
    }

    /// El nombre de la fase actual con estos ajustes.
    #[inline(never)]
    pub fn now_name(&self) -> &str {
        self.listed().map_or_else(|| phase_name(&self.cfg, self.phase), |p| p.shown_name())
    }

    /// La sesión de concentración en curso dentro del ciclo y cuántas tiene
    /// (1..=`long_every`), o `None` sin descanso largo. En una lista, la fase.
    pub fn cycle_position(&self) -> Option<(u32, u32)> {
        if self.listed().is_some() {
            return Some((self.at as u32 + 1, self.list().len() as u32));
        }
        let every = self.cfg.long_every;
        (every > 0).then(|| (self.cycle_done.min(every - 1) + 1, every))
    }

    fn next_phase(ended: Phase, cycle_done_after: u32, every: u32) -> Phase {
        match ended {
            Phase::Focus if every > 0 && cycle_done_after >= every => Phase::LongBreak,
            Phase::Focus => Phase::ShortBreak,
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        }
    }

    /// Acabó una vuelta; `true` si era la última que se pidió.
    fn end_round(&mut self) -> bool {
        self.round = if self.cfg.rounds > 0 { self.round + 1 } else { 0 };
        let last = self.cfg.rounds > 0 && self.round >= self.cfg.rounds;
        if last {
            self.round = 0;
        }
        last
    }

    fn advance(&mut self, at: f64) -> PhaseEnded {
        let ended = self.phase;
        let (sound, open) = self.listed().map_or((Sound::General, self.cfg.open_on_end), |p| (p.sound, p.open));
        let every = self.cfg.long_every;
        let around = if self.listed().is_some() {
            self.go(self.next_at(true));
            self.at == 0
        } else {
            if ended == Phase::Focus {
                self.cycle_done += 1;
            }
            self.phase = Self::next_phase(ended, self.cycle_done, every);
            if ended == Phase::LongBreak || every == 0 {
                self.cycle_done = 0;
            }
            ended == Phase::LongBreak || (every == 0 && ended.is_break())
        };
        let next = self.phase;
        let alone = self.listed().map_or(
            if next.is_break() {
                self.cfg.auto_breaks
            } else {
                self.cfg.auto_focus
            },
            |p| p.auto,
        );
        let last = around && self.end_round();
        let auto = alone && !last;
        self.run = RunState::Idle;
        if auto {
            self.start(at);
        }
        PhaseEnded {
            ended,
            next,
            auto_started: auto,
            sound,
            open,
            at,
        }
    }

    /// Termina todas las fases vencidas a `now` y devuelve la última (una
    /// sola, aunque el PC haya dormido varias fases: un solo aviso).
    #[inline(never)]
    pub fn tick(&mut self, now: f64) -> Option<PhaseEnded> {
        let mut last = None;
        while let Some(ends_at) = self.run.due(now) {
            last = Some(self.advance(ends_at));
        }
        last
    }

    /// Como `tick`, al volver a abrir Notchi: solo acaba la fase que iba. Las
    /// siguientes no las vivió nadie, así que la que empieza sola empieza
    /// ahora, o espera si aquella acabó hace rato (D189).
    #[inline(never)]
    pub fn tick_back(&mut self, now: f64) -> Option<PhaseEnded> {
        let mut e = self.advance(self.run.due(now)?);
        self.run = RunState::Idle;
        e.auto_started &= !crate::timer::late(e.at, now);
        if e.auto_started {
            self.start(now);
        }
        Some(e)
    }

    /// Segundos hasta el próximo momento en que hace falta despertar: el
    /// final de la fase y, si la cuenta atrás se ve, el próximo cambio de
    /// segundo. `None` si no corre.
    pub fn next_wake(&self, now: f64, visible: bool) -> Option<f64> {
        self.run.next_wake(now, visible)
    }
}

/// La cuenta atrás de una fase y la suelta (`crate::timer`) son la misma.
impl RunState {
    /// Lo que queda, o `None` parada.
    pub fn left(self, now: f64) -> Option<f64> {
        match self {
            RunState::Idle => None,
            RunState::Running { ends_at } => Some((ends_at - now).max(0.0)),
            RunState::Paused { remaining } => Some(remaining),
        }
    }

    /// En marcha: desde el principio (`total` segundos) o donde se pausó.
    pub fn started(self, now: f64, total: f64) -> RunState {
        match self {
            RunState::Idle => RunState::Running { ends_at: now + total },
            RunState::Paused { remaining } => RunState::Running { ends_at: now + remaining },
            r @ RunState::Running { .. } => r,
        }
    }

    pub fn paused(self, now: f64) -> RunState {
        match (self, self.left(now)) {
            (RunState::Running { .. }, Some(remaining)) => RunState::Paused { remaining },
            _ => self,
        }
    }

    /// Cuándo acabó, si ya venció.
    pub fn due(self, now: f64) -> Option<f64> {
        match self {
            RunState::Running { ends_at } if now >= ends_at => Some(ends_at),
            _ => None,
        }
    }

    pub fn next_wake(self, now: f64, visible: bool) -> Option<f64> {
        let RunState::Running { ends_at } = self else {
            return None;
        };
        let to_end = (ends_at - now).max(0.0);
        if !visible {
            return Some(to_end);
        }
        let frac = to_end - to_end.floor();
        let second = if frac < 1e-3 { 1.0 } else { frac };
        Some(second.min(to_end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pomo() -> Pomodoro {
        Pomodoro::new(PomodoroSettings::default())
    }

    #[test]
    fn start_pause_resume() {
        let mut p = pomo();
        assert_eq!(p.remaining(0.0), 1500.0);
        p.start(0.0);
        assert_eq!(p.remaining(100.0), 1400.0);
        p.pause(100.0);
        assert_eq!(p.remaining(500.0), 1400.0);
        p.start(500.0);
        assert_eq!(p.remaining(600.0), 1300.0);
        assert!((p.progress(600.0) - (200.0 / 1500.0) as f32).abs() < 1e-6);
    }

    #[test]
    fn set_phase_stops_at_start_of_phase() {
        let mut p = pomo();
        p.start(0.0);
        p.set_phase(Phase::ShortBreak);
        assert_eq!(p.phase, Phase::ShortBreak);
        assert_eq!(p.run, RunState::Idle);
        assert_eq!(p.remaining(50.0), 300.0);
        assert!(p.tick(99999.0).is_none());
        p.start(10.0);
        p.pause(20.0);
        p.set_phase(Phase::Focus);
        assert_eq!(p.run, RunState::Idle);
        assert_eq!(p.remaining(30.0), 1500.0);
    }

    #[test]
    fn durations_follow_settings() {
        let p = Pomodoro::new(PomodoroSettings {
            focus_min: 50,
            ..Default::default()
        });
        assert_eq!(p.remaining(0.0), 3000.0);
    }

    #[test]
    fn breaks_start_alone_focus_waits() {
        let mut p = pomo();
        p.start(0.0);
        let e = p.tick(1500.0).unwrap();
        assert_eq!((e.ended, e.next, e.auto_started), (Phase::Focus, Phase::ShortBreak, true));
        assert_eq!((e.sound, e.open, e.at), (Sound::General, true, 1500.0));
        assert!(p.is_running());
        let e = p.tick(1800.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::Focus, false));
        assert_eq!(p.run, RunState::Idle);
    }

    #[test]
    fn long_break_after_four_focus() {
        let mut p = pomo();
        let mut t = 0.0;
        for i in 0..4 {
            p.start(t);
            let e = p.tick(t + 1500.0).unwrap();
            if i < 3 {
                assert_eq!(e.next, Phase::ShortBreak, "concentración {i}");
                assert_eq!(p.tick(t + 1800.0).unwrap().next, Phase::Focus);
                t += 1800.0;
            } else {
                assert_eq!(e.next, Phase::LongBreak);
                let e = p.tick(t + 1500.0 + 900.0).unwrap();
                assert_eq!(e.ended, Phase::LongBreak);
                assert_eq!(p.cycle_done, 0);
            }
        }
    }

    #[test]
    fn a_long_gap_ends_every_elapsed_phase_in_one_tick() {
        let mut p = pomo();
        p.start(0.0);
        let e = p.tick(7200.0).unwrap();
        assert_eq!((e.ended, e.next, e.auto_started), (Phase::ShortBreak, Phase::Focus, false));
        assert_eq!(e.at, 1800.0, "acabó a su hora, no al despertar");
        assert_eq!(p.phase, Phase::Focus);
        assert_eq!(p.run, RunState::Idle);
        assert_eq!(p.cycle_done, 1);
        assert_eq!(p.tick(7201.0), None);
    }

    #[test]
    fn next_wake_only_while_running() {
        let mut p = pomo();
        assert_eq!(p.next_wake(0.0, true), None);
        p.start(0.0);
        assert_eq!(p.next_wake(100.0, false), Some(1400.0));
        let w = p.next_wake(100.3, true).unwrap();
        assert!(w > 0.0 && w <= 1.0, "{w}");
        p.pause(200.0);
        assert_eq!(p.next_wake(300.0, true), None);
    }

    #[test]
    fn cycle_position_counts_focus_sessions() {
        let mut p = pomo();
        assert_eq!(p.cycle_position(), Some((1, 4)));
        p.start(0.0);
        p.tick(1500.0);
        p.tick(1800.0);
        assert_eq!(p.phase, Phase::Focus);
        assert_eq!(p.cycle_position(), Some((2, 4)));
    }

    #[test]
    fn auto_breaks_off_waits() {
        let mut p = Pomodoro::new(PomodoroSettings {
            auto_breaks: false,
            ..PomodoroSettings::default()
        });
        p.start(0.0);
        let e = p.tick(1500.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::ShortBreak, false));
        assert_eq!(p.run, RunState::Idle);
    }

    #[test]
    fn phase_labels_in_spanish() {
        assert_eq!(Phase::Focus.label(), "Concentración");
        assert_eq!(Phase::ShortBreak.label(), "Descanso");
        assert_eq!(Phase::LongBreak.label(), "Descanso largo");
    }

    #[test]
    fn a_phase_takes_its_custom_name_or_the_usual_one() {
        let mut c = PomodoroSettings::default();
        assert_eq!(phase_name(&c, Phase::Focus), "Concentración");
        c.focus_name = "Trabajo".into();
        c.short_name = "  ".into();
        assert_eq!(phase_name(&c, Phase::Focus), "Trabajo");
        assert_eq!(phase_name(&c, Phase::ShortBreak), "Descanso", "en blanco es el de siempre");
    }

    #[test]
    fn without_long_breaks_it_loops_focus_and_short_break() {
        let mut p = Pomodoro::new(PomodoroSettings {
            long_every: 0,
            ..Default::default()
        });
        assert_eq!(p.cycle_position(), None);
        let mut t = 0.0;
        for _ in 0..6 {
            p.start(t);
            t += p.duration();
            assert_eq!(p.tick(t).unwrap().next, Phase::ShortBreak);
            t += p.duration();
            assert_eq!(p.tick(t).unwrap().next, Phase::Focus);
        }
    }

    #[test]
    fn a_long_break_every_two() {
        let mut p = Pomodoro::new(PomodoroSettings {
            long_every: 2,
            ..Default::default()
        });
        let mut t = 0.0;
        let mut seen = Vec::new();
        for _ in 0..4 {
            p.start(t);
            t += p.duration();
            let e = p.tick(t).unwrap();
            seen.push(e.next);
            t += p.duration();
            p.tick(t);
        }
        assert_eq!(seen, [Phase::ShortBreak, Phase::LongBreak, Phase::ShortBreak, Phase::LongBreak]);
    }

    #[test]
    fn screen_break_runs_by_itself_forever() {
        let mut c = PomodoroSettings::default();
        Preset::ScreenBreak.apply(&mut c);
        assert!(c.start_on_launch && c.auto_focus && c.auto_breaks);
        let mut p = Pomodoro::new(c);
        assert_eq!((p.now_name(), p.beside(false).1), ("Trabajo", "Descanse la vista"));
        p.start(0.0);
        // Diez horas sin tocar nada: sigue en bucle, 55 + 5.
        let e = p.tick(55.0 * 60.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::ShortBreak, true));
        let e = p.tick(60.0 * 60.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::Focus, true));
        p.tick(10.0 * 3600.0);
        assert!(p.is_running());
        assert_eq!(p.phase, Phase::Focus, "a las 10 h justas empieza otra hora de trabajo");
    }

    #[test]
    fn presets_are_recognised_and_any_change_is_custom() {
        let mut c = PomodoroSettings::default();
        assert_eq!(Preset::of(&c), Some(Preset::Classic), "lo de serie es el clásico");
        for p in Preset::ALL {
            p.apply(&mut c);
            assert_eq!(Preset::of(&c), Some(p));
        }
        c.short_min += 1;
        assert_eq!(Preset::of(&c), None);
        // El sonido y el abrir al terminar no cuentan.
        let mut c = PomodoroSettings::default();
        c.sound = false;
        c.open_on_end = false;
        assert_eq!(Preset::of(&c), Some(Preset::Classic));
    }

    #[test]
    fn phases_and_presets_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        assert_eq!(Phase::Focus.label(), "Focus");
        assert_eq!(Phase::LongBreak.label(), "Long break");
        assert_eq!(Preset::ScreenBreak.label(), "Screen break");
        let mut c = PomodoroSettings::default();
        Preset::ScreenBreak.apply(&mut c);
        assert_eq!((c.focus_name.as_str(), c.short_name.as_str()), ("Work", "Rest your eyes"));
    }

    #[test]
    fn an_own_preset_is_saved_chosen_and_deleted() {
        use crate::settings::Settings;
        let mut s = Settings::default();
        // El de serie es "Clásico": ya está, no se guarda otra vez.
        assert!(!save_preset(&mut s));
        assert_eq!(preset_index(&s), 0);
        s.pomodoro.focus_min = 40;
        s.pomodoro.focus_name = "Tesis".into();
        s.pomodoro.open_on_end = false;
        let custom = preset_labels(&s).len() - 1;
        assert_eq!(preset_index(&s), custom, "Personalizado");
        assert!(save_preset(&mut s));
        assert!(!save_preset(&mut s), "uno igual no se repite");
        assert_eq!(s.pomodoro_presets.len(), 1);
        let labels = preset_labels(&s);
        assert_eq!(labels[Preset::ALL.len()], "Tesis · 40/5/15 min");
        assert_eq!(preset_index(&s), Preset::ALL.len());
        assert_eq!(own_selected(&s), Some(0));
        // Otro preajuste y vuelta al propio: "Abrir el notch" no viaja.
        choose_preset(&mut s, 1);
        assert_eq!(s.pomodoro.focus_min, 50);
        assert_eq!(own_selected(&s), None);
        choose_preset(&mut s, Preset::ALL.len());
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.focus_name.as_str()), (40, "Tesis"));
        assert!(!s.pomodoro.open_on_end, "lo suyo se queda");
        // "Personalizado" no cambia nada.
        let before = s.clone();
        choose_preset(&mut s, custom + 1);
        assert_eq!(s, before);
        assert!(delete_preset(&mut s));
        assert!(s.pomodoro_presets.is_empty());
        assert_eq!(s.pomodoro.focus_min, 40, "borrarlo no toca lo de ahora");
        assert!(!delete_preset(&mut s));
    }

    #[test]
    fn own_presets_stop_at_the_cap() {
        use crate::settings::Settings;
        let mut s = Settings::default();
        for n in 0..PRESETS_MAX as u32 + 2 {
            s.pomodoro.focus_min = 30 + n;
            let saved = save_preset(&mut s);
            assert_eq!(saved, (n as usize) < PRESETS_MAX, "{n}");
        }
        assert_eq!(s.pomodoro_presets.len(), PRESETS_MAX);
        assert!(preset_full(&s));
        // Sin nombre, solo las duraciones.
        assert_eq!(own_label(&s.pomodoro_presets[0]), "30/5/15 min");
    }

    /// Una lista de `(tipo, minutos, empieza sola)`.
    fn listed(phases: &[(Phase, u32, bool)]) -> PomodoroSettings {
        PomodoroSettings {
            by_phase: true,
            phases: phases
                .iter()
                .map(|(kind, min, auto)| CyclePhase {
                    kind: *kind,
                    min: *min,
                    auto: *auto,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    const F: Phase = Phase::Focus;
    const S: Phase = Phase::ShortBreak;
    const L: Phase = Phase::LongBreak;

    #[test]
    fn the_usual_cycle_turns_into_the_same_list() {
        let mut c = PomodoroSettings {
            focus_name: "Tesis".into(),
            open_on_end: false,
            ..Default::default()
        };
        let mut simple = Pomodoro::new(c.clone());
        set_by_phase(&mut c, true);
        assert_eq!(c.phases.len(), 8);
        assert_eq!(c.phases[0].name, "Tesis");
        assert!(c.phases.iter().all(|p| !p.open));
        let mut list = Pomodoro::new(c);
        // Las dos formas dan lo mismo durante dos ciclos y pico.
        let mut t = 0.0;
        for i in 0..20 {
            simple.start(t);
            list.start(t);
            assert_eq!(
                (simple.phase, simple.duration(), simple.now_name()),
                (list.phase, list.duration(), list.now_name()),
                "{i}"
            );
            t += simple.duration();
            assert_eq!(simple.tick(t), list.tick(t), "{i}");
        }
    }

    #[test]
    fn turning_the_list_off_keeps_it_for_the_next_time() {
        let mut c = PomodoroSettings::default();
        set_by_phase(&mut c, true);
        c.phases[0].min = 40;
        let mine = c.phases.clone();
        set_by_phase(&mut c, false);
        assert!(!c.by_phase);
        c.focus_min = 30;
        set_by_phase(&mut c, true);
        assert_eq!(c.phases, mine);
        // Sin descanso largo, dos fases.
        let mut c = PomodoroSettings {
            long_every: 0,
            ..Default::default()
        };
        set_by_phase(&mut c, true);
        assert_eq!(c.phases.iter().map(|p| p.kind).collect::<Vec<_>>(), [F, S]);
        // El máximo de hoy cabe.
        let mut c = PomodoroSettings {
            long_every: 8,
            ..Default::default()
        };
        set_by_phase(&mut c, true);
        assert_eq!(c.phases.len(), 16);
    }

    #[test]
    fn a_list_runs_in_its_order_and_each_phase_says_how_it_starts() {
        let mut c = listed(&[(F, 50, false), (F, 10, true), (L, 20, false)]);
        c.phases[0].sound = Sound::Mail;
        c.phases[0].open = false;
        c.phases[1].name = "Repaso".into();
        let mut p = Pomodoro::new(c);
        assert_eq!((p.duration(), p.cycle_position()), (3000.0, Some((1, 3))));
        p.start(0.0);
        let e = p.tick(3000.0).unwrap();
        assert_eq!((e.next, e.auto_started, e.sound, e.open), (F, true, Sound::Mail, false));
        assert_eq!((p.now_name(), p.cycle_position()), ("Repaso", Some((2, 3))));
        let e = p.tick(3600.0).unwrap();
        assert_eq!((e.next, e.auto_started, e.sound, e.open), (L, false, Sound::General, true));
        p.start(4000.0);
        assert_eq!(p.tick(5200.0).unwrap().next, F);
        assert_eq!(p.cycle_position(), Some((1, 3)), "vuelve a empezar");
    }

    #[test]
    fn the_cycle_repeats_as_many_times_as_asked() {
        // De siempre: dos vueltas de concentración y descanso, todo solo.
        let c = PomodoroSettings {
            long_every: 0,
            auto_focus: true,
            rounds: 2,
            ..Default::default()
        };
        let mut p = Pomodoro::new(c.clone());
        p.start(0.0);
        let e = p.tick(1e6).unwrap();
        assert_eq!((e.at, e.auto_started), (3600.0, false));
        assert_eq!((p.phase, p.run, p.round), (F, RunState::Idle, 0));
        // Con descanso largo, la vuelta acaba con él.
        let mut p = Pomodoro::new(PomodoroSettings {
            long_every: 2,
            rounds: 1,
            ..c
        });
        p.start(0.0);
        let e = p.tick(1e6).unwrap();
        assert_eq!((e.ended, e.at), (L, (25.0 + 5.0 + 25.0 + 15.0) * 60.0));
        assert!(!p.is_running());
        // La lista, igual; y otra vez desde cero al volver a darle.
        let mut c = listed(&[(F, 1, true), (S, 1, true)]);
        c.rounds = 3;
        let mut p = Pomodoro::new(c);
        for t in [0.0, 1000.0] {
            p.start(t);
            assert_eq!(p.tick(1e6).unwrap().at, t + 360.0);
            assert_eq!((p.at, p.run), (0, RunState::Idle));
        }
    }

    #[test]
    fn skipping_the_long_break_ends_the_round() {
        let mut p = Pomodoro::new(PomodoroSettings {
            long_every: 1,
            auto_focus: true,
            rounds: 2,
            ..Default::default()
        });
        p.start(0.0);
        p.tick(1500.0);
        assert_eq!((p.phase, p.round), (L, 0));
        p.set_phase(F);
        assert_eq!((p.cycle_done, p.round), (0, 1));
        p.start(2000.0);
        p.tick(1e6);
        assert!(!p.is_running(), "la segunda vuelta es la última");
    }

    #[test]
    fn stepping_and_resetting_a_list() {
        let mut p = Pomodoro::new(listed(&[(F, 5, true), (S, 1, true), (L, 2, true)]));
        p.start(0.0);
        p.step(true);
        assert_eq!((p.at, p.phase, p.run), (1, S, RunState::Idle));
        p.step(false);
        p.step(false);
        assert_eq!((p.at, p.phase), (2, L), "da la vuelta");
        assert_eq!((p.beside(false).0, p.beside(true).0), (S, F));
        p.start(0.0);
        p.reset();
        assert_eq!((p.at, p.run), (2, RunState::Idle), "primero, la fase");
        p.reset();
        assert_eq!((p.at, p.phase), (0, F), "parada, el ciclo");
        // El de siempre se queda en su fase.
        let mut p = pomo();
        p.set_phase(L);
        p.reset();
        p.reset();
        assert_eq!(p.phase, L);
    }

    #[test]
    fn changing_the_settings_never_stops_the_count() {
        let mut c = PomodoroSettings::default();
        let mut p = Pomodoro::new(c.clone());
        // Tercera concentración en marcha.
        for t in [0.0, 1800.0] {
            p.start(t);
            p.tick(t + 1800.0);
        }
        p.start(3600.0);
        let run = p.run;
        assert_eq!(p.cycle_position(), Some((3, 4)));
        set_by_phase(&mut c, true);
        p.set_cfg(c.clone());
        assert_eq!((p.at, p.phase, p.run), (4, F, run), "la tercera concentración de la lista");
        // Se quita una de antes: sigue en la suya.
        c.phases[4].name = "Esta".into();
        p.set_cfg(c.clone());
        assert_eq!((p.at, p.now_name()), (4, "Esta"));
        c.phases.remove(0);
        p.set_cfg(c.clone());
        assert_eq!((p.at, p.now_name(), p.run), (3, "Esta", run));
        c.phases.swap(3, 2);
        p.set_cfg(c.clone());
        assert_eq!((p.at, p.now_name()), (2, "Esta"));
        // Se quita la suya: la que ocupa su sitio, sin parar.
        c.phases.truncate(2);
        p.set_cfg(c.clone());
        assert_eq!((p.at, p.phase, p.run), (1, c.phases[1].kind, run));
        // Y de vuelta al de siempre.
        c.phases = expand(&c);
        p.set_cfg(c.clone());
        p.at = 5;
        p.phase = S;
        set_by_phase(&mut c, false);
        p.set_cfg(c);
        assert_eq!((p.phase, p.cycle_done, p.run), (S, 3, run));
        assert_eq!(p.tick(1e6).unwrap().next, F);
    }

    #[test]
    fn editing_the_phase_in_progress_is_not_moving_it() {
        // "Añadir una fase" deja dos iguales seguidas; se vuelve a la que
        // corre y se le escribe una letra.
        for at in [0, 1] {
            let mut c = listed(&[(F, 25, true), (F, 25, true)]);
            let mut p = Pomodoro::new(c.clone());
            p.at = at;
            p.start(0.0);
            c.phases[at].name = "T".into();
            p.set_cfg(c.clone());
            assert_eq!((p.at, p.now_name()), (at, "T"));
            // Intercambiarlas de verdad sí la mueve.
            c.phases.swap(0, 1);
            p.set_cfg(c);
            assert_eq!((p.at, p.now_name()), (1 - at, "T"));
        }
    }

    #[test]
    fn a_wrong_list_is_the_usual_cycle() {
        let p = Pomodoro::new(PomodoroSettings {
            by_phase: true,
            ..Default::default()
        });
        assert_eq!((p.duration(), p.cycle_position()), (1500.0, Some((1, 4))));
    }

    #[test]
    fn a_phase_is_read_field_by_field() {
        use serde_json::json;
        let read = |v| serde_json::from_value::<CyclePhase>(v);
        let p = read(
            json!({"kind": "long_break", "name": "Comer", "min": 45, "color": "#112233", "sound": "mail", "auto": false, "open": false}),
        )
        .unwrap();
        assert_eq!(p.kind, L);
        assert_eq!(
            (p.name.as_str(), p.min, p.color.as_str(), p.sound, p.auto, p.open),
            ("Comer", 45, "#112233", Sound::Mail, false, false)
        );
        assert_eq!(read(serde_json::to_value(&p).unwrap()).unwrap(), p, "ida y vuelta");
        let odd = read(json!({"kind": 3, "name": [], "min": "x", "color": 1, "sound": "beep", "auto": "si"})).unwrap();
        assert_eq!(odd, CyclePhase::default());
        assert!(read(json!("focus")).is_err(), "lo que no es un objeto se salta");
    }

    #[test]
    fn own_presets_carry_their_list() {
        use crate::settings::Settings;
        let mut s = Settings::default();
        set_by_phase(&mut s.pomodoro, true);
        assert_eq!(Preset::of(&s.pomodoro), None, "la lista es personalizada");
        s.pomodoro.phases.truncate(6);
        s.pomodoro.phases[0].name = "Tesis".into();
        assert!(save_preset(&mut s));
        let mine = s.pomodoro.clone();
        assert_eq!(own_label(&s.pomodoro_presets[0]), "Tesis · 6 fases · 90 min");
        // El de serie apaga la lista y las vueltas, sin perderla.
        s.pomodoro.rounds = 3;
        choose_preset(&mut s, 0);
        assert_eq!((s.pomodoro.by_phase, s.pomodoro.rounds, s.pomodoro.phases.len()), (false, 0, 6));
        assert_eq!(preset_index(&s), 0);
        // Un propio sin lista tampoco la pierde, y se reconoce.
        s.pomodoro.focus_min = 41;
        assert!(save_preset(&mut s));
        assert!(s.pomodoro_presets[1].phases.is_empty());
        assert_eq!(own_selected(&s), Some(1));
        s.pomodoro.phases[1].min = 9;
        let list = s.pomodoro.phases.clone();
        choose_preset(&mut s, 4);
        assert_eq!(s.pomodoro.phases, list);
        choose_preset(&mut s, 3);
        assert_eq!(s.pomodoro, mine);
    }

    #[test]
    fn the_list_is_edited_and_the_choice_follows() {
        let mut c = listed(&[(F, 1, true), (S, 2, true), (L, 3, true)]);
        let mins = |c: &PomodoroSettings| c.phases.iter().map(|p| p.min).collect::<Vec<_>>();
        assert_eq!(edit_list(&mut c, 0, ListEdit::Add), 1);
        assert_eq!(mins(&c), [1, 1, 2, 3], "una copia, detrás");
        assert_eq!(edit_list(&mut c, 1, ListEdit::Down), 2);
        assert_eq!(mins(&c), [1, 2, 1, 3]);
        assert_eq!(edit_list(&mut c, 2, ListEdit::Up), 1);
        assert_eq!(edit_list(&mut c, 0, ListEdit::Up), 0, "la primera no sube");
        assert_eq!(edit_list(&mut c, 3, ListEdit::Down), 3);
        assert_eq!(edit_list(&mut c, 3, ListEdit::Delete), 2);
        assert_eq!(mins(&c), [1, 1, 2]);
        for _ in 0..3 {
            edit_list(&mut c, 9, ListEdit::Delete);
        }
        assert!(c.phases.is_empty() && !c.by_phase, "sin fases, el de siempre");
        let mut c = listed(&[(F, 1, true)]);
        for _ in 0..PHASES_MAX + 5 {
            edit_list(&mut c, 0, ListEdit::Add);
        }
        assert_eq!(c.phases.len(), PHASES_MAX);
    }
}
