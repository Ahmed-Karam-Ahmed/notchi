//! Los avisos a medida (plan de Configuración, 6.4 y 7.14; D179): qué avisos
//! hay, qué sonido y cuánto dura cada uno, y si ahora toca silencio (No
//! molestar propio y el de Windows). Puro: la app pregunta al ir a avisar y
//! hace sonar el alias de Windows que se le da.

use crate::i18n::Text;
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use serde_json::Value;

names! {
    /// Un aviso de los que saca el notch cerrado; su nombre, el de
    /// `alerts.each.<nombre>`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Charger = "charger",
        Headphones = "headphones",
        Network = "network",
        /// La batería del equipo baja o llena (nuevo, apagado de serie).
        PcBattery = "pc_battery",
        /// La canción que empieza (nuevo, apagado de serie).
        Song = "song",
        Volume = "volume",
        Brightness = "brightness",
        CapsLock = "caps_lock",
        Language = "language",
        /// El fin de una fase del Pomodoro: suena y abre el notch 3 s.
        PomodoroEnd = "pomodoro",
        Water = "water",
        Task = "task",
        /// La batería baja de un dispositivo.
        LowBattery = "low_battery",
    }
}

impl Kind {
    pub fn is_hud(self) -> bool {
        matches!(self, Kind::Volume | Kind::Brightness | Kind::CapsLock | Kind::Language)
    }

    /// Lo que duraba antes de esta fase, y lo que dura con "Normal": un HUD
    /// 1,5 s (D92), un aviso del sistema 2,5 s (D91), un recordatorio 20 s
    /// (D52) y el notch abierto al acabar una fase, 3 s (D47).
    pub fn base_ms(self) -> u32 {
        match self {
            k if k.is_hud() => 1_500,
            Kind::PomodoroEnd => 3_000,
            Kind::Water | Kind::Task => 20_000,
            _ => 2_500,
        }
    }

    /// Si puede sonar: los HUD responden a lo que hace el usuario y la
    /// canción ya suena; ninguno de los dos lleva sonido.
    pub fn has_sound(self) -> bool {
        !self.is_hud() && self != Kind::Song
    }

    /// Lo que suena de serie: lo de antes de esta fase. Los recordatorios y
    /// el Pomodoro sonaban; los avisos del sistema, no.
    fn default_sound(self) -> Sound {
        match self {
            Kind::PomodoroEnd | Kind::Water | Kind::Task => Sound::General,
            _ => Sound::Off,
        }
    }
}

names! {
    /// Un sonido: sin sonido, el general o uno de los de Windows.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Sound {
        Off = "off" => Text::new("No sound"),
        General = "general" => Text::new("Same as all"),
        /// "Recordatorio": el de siempre (D48).
        Reminder = "reminder" => Text::new("Reminder"),
        Notification = "notification" => Text::new("Notification"),
        Message = "message" => Text::new("Message"),
        Mail = "mail" => Text::new("Mail"),
        TextMessage = "text_message" => Text::new("Text message"),
        Asterisk = "asterisk" => Text::new("Asterisk"),
        Exclamation = "exclamation" => Text::new("Exclamation"),
    }
}

/// Los sonidos de Windows que se pueden elegir (sin "Sin sonido" ni "El
/// general").
pub const SOUNDS: &[Sound] = Sound::ALL.split_at(2).1;

impl Sound {
    /// El alias del esquema de sonidos de Windows (`PlaySound` con
    /// `SND_ALIAS`); vacío para "Sin sonido" y "El general".
    pub fn alias(self) -> &'static str {
        match self {
            Sound::Off | Sound::General => "",
            Sound::Reminder => "Notification.Reminder",
            Sound::Notification => "Notification.Default",
            Sound::Message => "Notification.IM",
            Sound::Mail => "Notification.Mail",
            Sound::TextMessage => "Notification.SMS",
            Sound::Asterisk => "SystemAsterisk",
            Sound::Exclamation => "SystemExclamation",
        }
    }
}

names! {
    /// La duración general.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Length {
        /// La mitad de la normal.
        Short => Text::new("Short"),
        #[default]
        Normal => Text::new("Normal"),
        /// El doble.
        Long => Text::new("Long"),
        /// `length_pct` de la normal.
        Custom => Text::new("Custom"),
    }
}

pub const LENGTHS: [Length; 4] = Length::ALL;

/// La duración personalizada, en % de la normal.
pub const PCT_RANGE: (u32, u32) = (25, 400);
/// La duración propia de un aviso, en ms (0 = la general).
pub const OWN_MS_RANGE: (u32, u32) = (500, 120_000);

/// Lo de cada aviso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Each {
    pub sound: Sound,
    /// Su duración en ms; 0 = la general.
    pub ms: u32,
}

/// Los avisos a medida (`settings.json` v11, `alerts`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Alerts {
    /// "Pausar los avisos": hasta que se quite.
    pub paused: bool,
    /// El horario silencioso, por horas (de `quiet_from` a `quiet_to`, que
    /// puede cruzar la medianoche).
    pub quiet: bool,
    pub quiet_from: u8,
    pub quiet_to: u8,
    /// Seguir el No molestar de Windows (decisión 8 del plan).
    pub follow_windows: bool,
    /// Silencio mientras corre la concentración del Pomodoro.
    pub during_focus: bool,
    /// Los dos avisos nuevos, apagados de serie.
    pub song: bool,
    pub pc_battery: bool,
    /// El sonido general: uno de [`SOUNDS`].
    pub sound: Sound,
    pub length: Length,
    pub length_pct: u32,
    #[serde(serialize_with = "each_by_name")]
    pub each: [Each; Kind::ALL.len()],
}

impl Default for Alerts {
    /// Lo de una instalación nueva: como antes, salvo que sigue el No
    /// molestar de Windows (decisión 8 del plan, D163).
    fn default() -> Self {
        Alerts {
            follow_windows: true,
            ..Alerts::migrated(true)
        }
    }
}

impl Alerts {
    /// Lo de quien viene de la v10: todo suena y dura como antes, el
    /// Pomodoro según su `sound`, y sin seguir a Windows.
    pub fn migrated(pomodoro_sound: bool) -> Alerts {
        let mut each = Kind::ALL.map(|k| Each {
            sound: k.default_sound(),
            ms: 0,
        });
        if !pomodoro_sound {
            each[Kind::PomodoroEnd as usize].sound = Sound::Off;
        }
        Alerts {
            paused: false,
            quiet: false,
            quiet_from: 22,
            quiet_to: 8,
            follow_windows: false,
            during_focus: false,
            song: false,
            pc_battery: false,
            sound: Sound::Reminder,
            length: Length::Normal,
            length_pct: 100,
            each,
        }
    }

    pub fn each(&self, k: Kind) -> Each {
        self.each[k as usize]
    }

    pub fn each_mut(&mut self, k: Kind) -> &mut Each {
        &mut self.each[k as usize]
    }

    /// El % de la normal que dura un aviso sin duración propia.
    pub fn pct(&self) -> u32 {
        match self.length {
            Length::Short => 50,
            Length::Normal => 100,
            Length::Long => 200,
            Length::Custom => self.length_pct,
        }
    }

    /// Cuánto dura `k`, en ms.
    pub fn ms(&self, k: Kind) -> u32 {
        match self.each(k).ms {
            0 => k.base_ms() * self.pct() / 100,
            own => own,
        }
    }

    /// El sonido que toca con `k`, ya resuelto (nunca "El general"), o
    /// `None` si no suena.
    pub fn sound(&self, k: Kind) -> Option<Sound> {
        if !k.has_sound() {
            return None;
        }
        match self.each(k).sound {
            Sound::Off => None,
            Sound::General => Some(self.sound),
            s => Some(s),
        }
    }

    /// Si `hour` (0–23) cae en el horario silencioso.
    pub fn in_quiet_hours(&self, hour: u8) -> bool {
        let (from, to) = (self.quiet_from, self.quiet_to);
        self.quiet
            && match from.cmp(&to) {
                std::cmp::Ordering::Equal => false,
                std::cmp::Ordering::Less => (from..to).contains(&hour),
                std::cmp::Ordering::Greater => hour >= from || hour < to,
            }
    }

    /// Si ahora toca silencio: la pausa, el horario, la concentración del
    /// Pomodoro (`focus`) o, solo si se sigue y no lo decide otra cosa
    /// antes, el No molestar de Windows (`windows`, que llama al sistema).
    pub fn quiet_now(&self, hour: u8, focus: bool, windows: impl FnOnce() -> bool) -> bool {
        self.paused || self.in_quiet_hours(hour) || (self.during_focus && focus) || (self.follow_windows && windows())
    }

    /// Lectura tolerante (D103): lo que falta o no se conoce toma el de
    /// serie; los números se acotan con [`Alerts::sanitized`].
    #[inline(never)]
    pub fn from_value(v: &Value) -> Alerts {
        let d = Alerts::default();
        let flag = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        let num = |k: &str, def: u32| v.get(k).and_then(Value::as_u64).map_or(def, |n| n.min(u32::MAX as u64) as u32);
        let mut each = d.each;
        if let Some(map) = v.get("each") {
            for (i, k) in Kind::ALL.iter().enumerate() {
                let Some(e) = map.get(k.name()) else { continue };
                if let Some(s) = Sound::read(e.get("sound")) {
                    each[i].sound = s;
                }
                if let Some(n) = e.get("ms").and_then(Value::as_u64) {
                    each[i].ms = n.min(u32::MAX as u64) as u32;
                }
            }
        }
        Alerts {
            paused: flag("paused", d.paused),
            quiet: flag("quiet", d.quiet),
            quiet_from: num("quiet_from", d.quiet_from as u32).min(255) as u8,
            quiet_to: num("quiet_to", d.quiet_to as u32).min(255) as u8,
            follow_windows: flag("follow_windows", d.follow_windows),
            during_focus: flag("during_focus", d.during_focus),
            song: flag("song", d.song),
            pc_battery: flag("pc_battery", d.pc_battery),
            sound: Sound::read(v.get("sound")).filter(|s| SOUNDS.contains(s)).unwrap_or(d.sound),
            length: Length::read(v.get("length")).unwrap_or(d.length),
            length_pct: num("length_pct", d.length_pct),
            each,
        }
        .sanitized()
    }

    /// Acota lo que esté fuera de rango.
    pub fn sanitized(mut self) -> Alerts {
        if !SOUNDS.contains(&self.sound) {
            self.sound = Sound::Reminder;
        }
        self.quiet_from = self.quiet_from.min(23);
        self.quiet_to = self.quiet_to.min(23);
        self.length_pct = self.length_pct.clamp(PCT_RANGE.0, PCT_RANGE.1);
        for e in &mut self.each {
            if e.ms != 0 {
                e.ms = e.ms.clamp(OWN_MS_RANGE.0, OWN_MS_RANGE.1);
            }
        }
        self
    }
}

/// Un aviso sin sonido (los HUD, la canción) solo escribe su duración.
struct EachOut(Kind, Each);

impl Serialize for EachOut {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let EachOut(k, e) = self;
        let mut st = s.serialize_struct("Each", 2)?;
        if k.has_sound() {
            st.serialize_field("sound", e.sound.name())?;
        } else {
            st.skip_field("sound")?;
        }
        st.serialize_field("ms", &e.ms)?;
        st.end()
    }
}

/// `each` como un objeto por nombre de aviso.
fn each_by_name<S: Serializer>(each: &[Each; Kind::ALL.len()], s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(Kind::ALL.iter().zip(each).map(|(k, e)| (k, EachOut(*k, *e))))
}

/// Lo que dice `SHQueryUserNotificationState` cuenta como No molestar de
/// Windows: la sesión no presente (bloqueo, salvapantallas, 1), una
/// aplicación a pantalla completa (2), Direct3D a pantalla completa (3), el
/// modo presentación (4) y las horas tranquilas (6). Acepta avisos (5) y una
/// aplicación de la Tienda en primer plano (7), no.
pub fn windows_quiet(state: i32) -> bool {
    matches!(state, 1..=4 | 6)
}

/// Las listas de sonido de la tabla de avisos: sin la primera opción
/// ("Apagado"), "Sin sonido", "El general" y los de Windows.
pub fn sound_labels(with_off: bool) -> Vec<&'static str> {
    let mut l = Vec::with_capacity(10);
    if with_off {
        l.push(crate::t!("Off"));
    }
    l.extend(Sound::ALL.iter().map(|s| s.label()));
    l
}

/// La posición de un sonido en esas listas (sin "Apagado").
pub fn sound_index(s: Sound) -> usize {
    s as usize
}

/// El sonido de una posición de esas listas (sin "Apagado").
pub fn sound_at(i: usize) -> Sound {
    Sound::ALL.get(i).copied().unwrap_or(Sound::Off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for s in Sound::ALL {
            assert_eq!(Sound::from_name(s.name()), Some(s));
        }
        assert_eq!(Sound::from_name("beep"), None);
        let names: Vec<_> = Kind::ALL.iter().map(|k| k.name()).collect();
        let mut dedup = names.clone();
        dedup.dedup();
        assert_eq!(names.len(), dedup.len());
        let a = Alerts {
            paused: true,
            sound: Sound::Mail,
            length: Length::Custom,
            length_pct: 150,
            ..Alerts::default()
        };
        let mut b = a.clone();
        b.each_mut(Kind::Charger).sound = Sound::Asterisk;
        b.each_mut(Kind::Water).ms = 30_000;
        let json = serde_json::to_value(&b).unwrap();
        assert_eq!(json["each"]["charger"]["sound"], "asterisk");
        assert_eq!(Alerts::from_value(&json), b);
    }

    #[test]
    fn migrated_sounds_and_lasts_as_before() {
        for pomo in [true, false] {
            let a = Alerts::migrated(pomo);
            assert!(!a.follow_windows && !a.paused && !a.quiet && !a.during_focus);
            assert!(!a.song && !a.pc_battery, "los avisos nuevos nacen apagados");
            for k in Kind::ALL {
                let want = match k {
                    Kind::Volume | Kind::Brightness | Kind::CapsLock | Kind::Language => 1_500,
                    Kind::PomodoroEnd => 3_000,
                    Kind::Water | Kind::Task => 20_000,
                    _ => 2_500,
                };
                assert_eq!(a.ms(k), want, "{k:?}");
                let sounds = match k {
                    Kind::Water | Kind::Task => true,
                    Kind::PomodoroEnd => pomo,
                    _ => false,
                };
                assert_eq!(a.sound(k), sounds.then_some(Sound::Reminder), "{k:?}");
            }
        }
        // Una instalación nueva sigue además el No molestar de Windows.
        let d = Alerts::default();
        assert!(d.follow_windows);
        assert_eq!(
            Alerts {
                follow_windows: false,
                ..d
            },
            Alerts::migrated(true)
        );
    }

    #[test]
    fn lengths_general_and_own() {
        let mut a = Alerts::default();
        a.length = Length::Short;
        assert_eq!(a.ms(Kind::Charger), 1_250);
        a.length = Length::Long;
        assert_eq!(a.ms(Kind::Water), 40_000);
        a.length = Length::Custom;
        a.length_pct = 9_999;
        a = a.sanitized();
        assert_eq!(a.length_pct, 400);
        a.each_mut(Kind::Volume).ms = 1;
        a.each_mut(Kind::Task).ms = 9_999_000;
        a = a.sanitized();
        assert_eq!(a.ms(Kind::Volume), 500);
        assert_eq!(a.ms(Kind::Task), 120_000);
        // Sin sonido en los HUD ni en la canción, digan lo que digan.
        a.each_mut(Kind::Song).sound = Sound::Mail;
        a.each_mut(Kind::Volume).sound = Sound::Mail;
        assert_eq!(a.sound(Kind::Song), None);
        assert_eq!(a.sound(Kind::Volume), None);
        a.each_mut(Kind::Charger).sound = Sound::General;
        a.sound = Sound::Exclamation;
        assert_eq!(a.sound(Kind::Charger), Some(Sound::Exclamation));
    }

    #[test]
    fn a_broken_alerts_reads_what_it_can() {
        let v: Value = serde_json::from_str(
            r#"{"paused": "yes", "quiet_from": 99, "sound": "general", "length": "Huge",
                "each": {"water": {"sound": "mail", "ms": "x"}, "nope": {}, "task": 3}}"#,
        )
        .unwrap();
        let a = Alerts::from_value(&v);
        let d = Alerts::default();
        assert!(!a.paused);
        assert_eq!(a.quiet_from, 23);
        assert_eq!(a.sound, Sound::Reminder, "el general no puede ser «el general»");
        assert_eq!(a.length, Length::Normal);
        assert_eq!(a.each(Kind::Water), Each { sound: Sound::Mail, ms: 0 });
        assert_eq!(a.each(Kind::Task), d.each(Kind::Task));
        assert_eq!(Alerts::from_value(&Value::Null), d);
    }

    #[test]
    fn quiet_in_each_case() {
        let mut a = Alerts::migrated(true);
        let ask = |_: bool| panic!("no hace falta preguntar a Windows");
        assert!(!a.quiet_now(12, true, || ask(true)));
        a.paused = true;
        assert!(a.quiet_now(12, false, || ask(true)));
        a.paused = false;
        a.quiet = true;
        // De 22 a 8: cruza la medianoche.
        assert!(a.quiet_now(23, false, || ask(true)) && a.quiet_now(0, false, || ask(true)) && a.quiet_now(7, false, || ask(true)));
        assert!(!a.quiet_now(8, false, || ask(true)) && !a.quiet_now(21, false, || ask(true)));
        (a.quiet_from, a.quiet_to) = (9, 17);
        assert!(a.quiet_now(9, false, || ask(true)) && !a.quiet_now(17, false, || ask(true)));
        (a.quiet_from, a.quiet_to) = (9, 9);
        assert!(!a.quiet_now(9, false, || ask(true)), "un horario vacío no calla nada");
        a.during_focus = true;
        assert!(a.quiet_now(12, true, || ask(true)));
        assert!(!a.quiet_now(12, false, || ask(true)));
        a.follow_windows = true;
        assert!(a.quiet_now(12, false, || true));
        assert!(!a.quiet_now(12, false, || false));
    }

    #[test]
    fn windows_states() {
        let quiet: Vec<i32> = (0..9).filter(|s| windows_quiet(*s)).collect();
        assert_eq!(quiet, [1, 2, 3, 4, 6]);
    }

    #[test]
    fn sound_lists() {
        assert_eq!(sound_labels(true).len(), 10);
        assert_eq!(sound_labels(false).len(), 9);
        for s in Sound::ALL {
            assert_eq!(sound_at(sound_index(s)), s);
        }
        assert!(SOUNDS.iter().all(|s| !s.alias().is_empty()));
    }
}
