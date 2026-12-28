//! Las reglas (plan de Configuración, 6.9, decisiones 11 y 14; D186): "cuando
//! pase esto, haz esto". Aquí está todo lo que se decide: qué puede disparar
//! una regla y qué puede hacer, cuándo corre, cuándo se corta una cadena, qué
//! servicios pide y cómo se lee su archivo, que es entrada hostil. Puro: la
//! app traduce lo que ya recibe a [`Event`] y ejecuta los [`Step`].

use crate::actions::{Action, Source};
use crate::i18n::Text;
use crate::notify::{Sound, SOUNDS};
use crate::profiles::Profile;
use crate::settings::{ServiceNeeds, Settings, Style, PAGE_KEYS};
use crate::settings_edit::{style_name, MARK_KEY};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::fmt;

/// Lo más que ocupa `rules.json`.
pub const FILE_MAX: usize = 64 * 1024;
pub const RULES_MAX: usize = 50;
/// Las cosas que puede hacer una regla.
pub const STEPS_MAX: usize = 5;
/// Caracteres del texto de un aviso y de una ruta o un enlace.
pub const NOTICE_MAX: usize = 80;
pub const OPEN_MAX: usize = 512;
/// Los saltos que corren en una cadena de reglas; el siguiente se corta.
pub const HOPS: u8 = 3;
/// Las aperturas de programas, archivos o enlaces en 60 s.
pub const OPENS_PER_MIN: usize = 10;
/// Un trago de una regla o de una orden, en ml (lo de `WaterSettings`).
pub const WATER_RANGE: (u32, u32) = (50, 1_000);
/// "Cada cierto tiempo", en minutos.
pub const EVERY_RANGE: (u16, u16) = (1, 720);

const MARK: &str = "rules";
const FILE_VERSION: u64 = 1;
/// Los segundos en que un evento cuenta como consecuencia de lo que hizo una
/// regla; un programa abierto tarda más en dar señales.
const CAUSE_S: f64 = 10.0;
const CAUSE_OPEN_S: f64 = 30.0;

// --- Cuando ----------------------------------------------------------------

/// Lo que dispara una regla: solo cosas que Notchi ya sabe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Start,
    /// A una hora: minuto del día.
    At(u16),
    /// Cada tantos minutos, contados desde medianoche.
    Every(u16),
    ChargerOn,
    ChargerOff,
    /// La batería del PC baja de este %.
    BatteryBelow(u8),
    HeadphonesOn,
    HeadphonesOff,
    NetLost,
    NetBack,
    FullscreenOn,
    FullscreenOff,
    Locked,
    Unlocked,
    MusicStart,
    MusicStop,
    Song,
    FocusStart,
    FocusEnd,
    BreakStart,
    BreakEnd,
    TaskDue,
    Drank,
    WaterGoal,
    DeviceLow,
    Copied,
    ShelfDrop,
}

/// Todos, en el orden de la lista del editor, con su nombre en el archivo (los
/// que acaban en `=` llevan un valor detrás) y lo que dice en ella.
pub const TRIGGERS: &[(Trigger, &str, Text)] = &[
    (Trigger::Start, "start", Text::new("Notchi starts")),
    (Trigger::At(540), "time=", Text::new("At a time")),
    (Trigger::Every(30), "every=", Text::new("Every so often")),
    (Trigger::ChargerOn, "charger.on", Text::new("The charger is plugged in")),
    (Trigger::ChargerOff, "charger.off", Text::new("The charger is unplugged")),
    (Trigger::BatteryBelow(20), "battery.below=", Text::new("The battery runs low")),
    (Trigger::HeadphonesOn, "headphones.on", Text::new("Headphones connect")),
    (Trigger::HeadphonesOff, "headphones.off", Text::new("Headphones disconnect")),
    (Trigger::NetLost, "net.lost", Text::new("Internet is lost")),
    (Trigger::NetBack, "net.back", Text::new("Internet is back")),
    (Trigger::FullscreenOn, "fullscreen.on", Text::new("An app goes full screen")),
    (Trigger::FullscreenOff, "fullscreen.off", Text::new("Full screen ends")),
    (Trigger::Locked, "locked", Text::new("The PC is locked")),
    (Trigger::Unlocked, "unlocked", Text::new("The PC is unlocked")),
    (Trigger::MusicStart, "music.start", Text::new("Music starts")),
    (Trigger::MusicStop, "music.stop", Text::new("Music stops")),
    (Trigger::Song, "music.song", Text::new("The song changes")),
    (Trigger::FocusStart, "focus.start", Text::new("A focus session starts")),
    (Trigger::FocusEnd, "focus.end", Text::new("A focus session ends")),
    (Trigger::BreakStart, "break.start", Text::new("A break starts")),
    (Trigger::BreakEnd, "break.end", Text::new("A break ends")),
    (Trigger::TaskDue, "task.due", Text::new("A task is due")),
    (Trigger::Drank, "water.drank", Text::new("You drink water")),
    (Trigger::WaterGoal, "water.goal", Text::new("The water goal is reached")),
    (Trigger::DeviceLow, "device.low", Text::new("A device runs low on battery")),
    (Trigger::Copied, "copied", Text::new("Something is copied")),
    (Trigger::ShelfDrop, "shelf.drop", Text::new("Something is dropped on the Shelf")),
];

/// Un número escrito solo con cifras (ni signo, ni espacios, ni miles).
fn number(s: &str) -> Option<u32> {
    (!s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn within(s: &str, (lo, hi): (u32, u32)) -> Option<u32> {
    number(s).filter(|n| (lo..=hi).contains(n))
}

/// `"09:30"` como minuto del día.
fn clock(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    if m.len() != 2 {
        return None;
    }
    Some((within(h, (0, 23))? * 60 + within(m, (0, 59))?) as u16)
}

fn clock_name(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60 % 24, minute % 60)
}

impl Trigger {
    /// Su puesto en [`TRIGGERS`], sin mirar el valor.
    pub fn index(self) -> usize {
        TRIGGERS
            .iter()
            .position(|(t, ..)| std::mem::discriminant(t) == std::mem::discriminant(&self))
            .unwrap_or(0)
    }

    pub fn from_name(s: &str) -> Option<Trigger> {
        let (trigger, name, _) = TRIGGERS
            .iter()
            .find(|(_, n, _)| if n.ends_with('=') { s.starts_with(n) } else { s == *n })?;
        let v = &s[name.len()..];
        Some(match *trigger {
            Trigger::At(_) => Trigger::At(clock(v)?),
            Trigger::Every(_) => Trigger::Every(within(v, (EVERY_RANGE.0 as u32, EVERY_RANGE.1 as u32))? as u16),
            Trigger::BatteryBelow(_) => Trigger::BatteryBelow(within(v, (1, 99))? as u8),
            t => t,
        })
    }

    /// Lo que dice su regla en la lista.
    pub fn label(self) -> String {
        match self {
            Trigger::At(m) => crate::tf!("At {time}", time = crate::locale::current().short_time_of(m)),
            Trigger::Every(n) => crate::tf!("Every {n}", n = crate::i18n::minutes(n as u64)),
            Trigger::BatteryBelow(p) => crate::tf!("Battery below {percent}", percent = crate::i18n::percent(p)),
            t => TRIGGERS[t.index()].2.get().to_string(),
        }
    }

    /// Si `ev` lo dispara.
    pub fn matches(self, ev: Event) -> bool {
        match (self, ev) {
            (Trigger::At(m), Event::Minute(now)) => m == now,
            (Trigger::Every(n), Event::Minute(now)) => now.is_multiple_of(n.max(1)),
            (Trigger::BatteryBelow(p), Event::Battery { before, now }) => before >= p && now < p,
            (t, Event::Is(x)) => t == x,
            _ => false,
        }
    }

    /// Lo que gasta oírlo, para la fila; vacío si no gasta nada.
    pub fn cost(self) -> &'static str {
        match self {
            Trigger::MusicStart | Trigger::MusicStop | Trigger::Song => crate::t!("Watches what's playing"),
            Trigger::HeadphonesOn | Trigger::HeadphonesOff => crate::t!("Watches Bluetooth"),
            Trigger::NetLost | Trigger::NetBack => crate::t!("Watches the Internet connection"),
            Trigger::DeviceLow => crate::t!("Reads the battery of your devices"),
            Trigger::Copied => crate::t!("Knows when you copy, not what you copy"),
            Trigger::FullscreenOn | Trigger::FullscreenOff => crate::t!("Watches for full screen"),
            _ => "",
        }
    }
}

impl fmt::Display for Trigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(TRIGGERS[self.index()].1)?;
        match *self {
            Trigger::At(m) => f.write_str(&clock_name(m)),
            Trigger::Every(n) => write!(f, "{n}"),
            Trigger::BatteryBelow(p) => write!(f, "{p}"),
            _ => Ok(()),
        }
    }
}

/// Algo que ha pasado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Is(Trigger),
    /// Empieza este minuto del día.
    Minute(u16),
    /// La batería del PC pasa de un % a otro.
    Battery {
        before: u8,
        now: u8,
    },
}

/// Los minutos (absolutos, en hora local) que hay que dar por empezados
/// cuando el temporizador de minuto llega a `now` y el último fue `last`. Un
/// retraso corto se recupera; tras una suspensión solo cuenta el de ahora, y
/// si el reloj fue hacia atrás, ninguno.
pub fn minutes_due(last: Option<i64>, now: i64) -> Vec<i64> {
    match last {
        Some(l) if now > l && now - l <= 5 => (l + 1..=now).collect(),
        Some(l) if now > l => vec![now],
        _ => Vec::new(),
    }
}

// --- Si --------------------------------------------------------------------

/// Lo que además tiene que cumplirse. Vacío, siempre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cond {
    /// Desde un minuto del día hasta otro, sin incluirlo; puede cruzar la
    /// medianoche. Los dos iguales, todo el día.
    pub hours: Option<(u16, u16)>,
    /// Los días (bit 0 = domingo); 0, todos.
    pub days: u8,
    /// Enchufado (`true`) o con batería.
    pub power: Option<bool>,
    /// El perfil en uso.
    pub profile: Option<Profile>,
}

/// Cómo están las cosas al dispararse una regla.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub minute: u16,
    /// 0 = domingo.
    pub weekday: u8,
    pub on_battery: bool,
    pub profile: Option<Profile>,
}

pub(crate) const DAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Los días de una máscara (bit 0 = domingo), en el orden de la semana del
/// usuario: "lun, mar". 0 son todos.
pub fn day_names(days: u8) -> String {
    let f = crate::locale::current();
    if days == 0 {
        return crate::t!("Every day").to_string();
    }
    let on = f.week_order().into_iter().filter(|d| days >> d & 1 == 1);
    on.map(|d| f.days_short[d as usize].as_str()).collect::<Vec<_>>().join(", ")
}

impl Cond {
    pub fn holds(&self, c: &Context) -> bool {
        let hours = self.hours.is_none_or(|(from, to)| {
            if from <= to {
                from == to || (from..to).contains(&c.minute)
            } else {
                c.minute >= from || c.minute < to
            }
        });
        hours
            && (self.days == 0 || self.days >> (c.weekday % 7) & 1 == 1)
            && self.power.is_none_or(|plugged| plugged != c.on_battery)
            && self.profile.is_none_or(|p| c.profile == Some(p))
    }

    /// Lo que dice en la lista: "09:00–18:00 · lun, mar · Con batería".
    #[inline(never)]
    pub fn label(&self) -> String {
        let f = crate::locale::current();
        let mut out = Vec::new();
        if let Some((a, b)) = self.hours {
            out.push(format!("{}–{}", f.short_time_of(a), f.short_time_of(b)));
        }
        if self.days != 0 {
            out.push(day_names(self.days));
        }
        if let Some(plugged) = self.power {
            out.push(power_label(plugged).to_string());
        }
        if let Some(p) = self.profile {
            out.push(p.title().to_string());
        }
        out.join(" · ")
    }

    fn to_json(self) -> Value {
        let mut m = Map::new();
        if let Some((a, b)) = self.hours {
            m.insert("from".into(), clock_name(a).into());
            m.insert("to".into(), clock_name(b).into());
        }
        if self.days != 0 {
            let days: Vec<Value> = (0..7).filter(|d| self.days >> d & 1 == 1).map(|d| DAY_NAMES[d].into()).collect();
            m.insert("days".into(), days.into());
        }
        if let Some(plugged) = self.power {
            m.insert("power".into(), if plugged { "plugged" } else { "battery" }.into());
        }
        if let Some(p) = self.profile {
            m.insert("profile".into(), p.key().into());
        }
        Value::Object(m)
    }

    /// `None` si algo no se entiende: una condición que se ignora sería un
    /// límite que desaparece.
    fn from_json(v: Option<&Value>) -> Option<Cond> {
        let mut c = Cond::default();
        let Some(v) = v else { return Some(c) };
        let m = v.as_object()?;
        for (k, v) in m {
            match k.as_str() {
                "from" | "to" => {
                    c.hours = Some((clock(m.get("from")?.as_str()?)?, clock(m.get("to")?.as_str()?)?));
                }
                "days" => {
                    for d in v.as_array()? {
                        let i = DAY_NAMES.iter().position(|n| Some(*n) == d.as_str())?;
                        c.days |= 1 << i;
                    }
                }
                "power" => {
                    c.power = Some(match v.as_str()? {
                        "plugged" => true,
                        "battery" => false,
                        _ => return None,
                    })
                }
                "profile" => c.profile = Some(Profile::from_name(v.as_str()?)?),
                _ => return None,
            }
        }
        Some(c)
    }
}

/// "Enchufado" o "Con batería".
pub fn power_label(plugged: bool) -> &'static str {
    if plugged {
        crate::t!("Plugged in")
    } else {
        crate::t!("On battery")
    }
}

// --- Entonces --------------------------------------------------------------

/// Una cosa que hace una regla (y, menos avisar, sonar y abrir, una orden de
/// `--do`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Do(Action),
    /// Apuntar estos ml de agua.
    Water(u32),
    /// Poner o quitar No molestar.
    Alerts(bool),
    Profile(Profile),
    Skin(Style),
    /// Encender o apagar una página o una función: su puesto en [`SWITCHES`].
    Switch(u8, bool),
    /// Un aviso en el notch con este texto.
    Notice(String),
    Sound(Sound),
    /// Abrir un programa, un archivo o un enlace (decisión 11).
    Open(String),
}

/// Los estilos por su nombre en el archivo. El orden es el de las órdenes de
/// fuera (`command`): solo se añade por el final.
pub const SKINS: [(&str, Style); 5] = [
    ("classic", Style::Classic),
    ("smoke", Style::Smoke),
    ("frost", Style::Frost),
    ("liquid", Style::Liquid),
    ("light", Style::Light),
];

type Switch = (&'static str, Text, fn(&mut Settings) -> &mut bool);

/// Lo que se puede encender o apagar. Es una lista cerrada, sin nada que
/// guarde o mande algo del usuario (el portapapeles, las letras) ni que baje
/// una protección. El orden es el de las órdenes de fuera: solo se añade por
/// el final.
pub const SWITCHES: [Switch; 12] = [
    (PAGE_KEYS[0], Text::new("Music page"), |s| &mut s.pages.music),
    (PAGE_KEYS[1], Text::new("Pomodoro page"), |s| &mut s.pages.pomodoro),
    (PAGE_KEYS[2], Text::new("Water page"), |s| &mut s.pages.water),
    (PAGE_KEYS[3], Text::new("Shelf page"), |s| &mut s.pages.shelf),
    (PAGE_KEYS[4], Text::new("Tasks page"), |s| &mut s.pages.todo),
    (PAGE_KEYS[5], Text::new("Devices page"), |s| &mut s.pages.devices),
    ("mascot", Text::new("Mascot"), |s| &mut s.mascot),
    ("minimal", Text::new("Minimal"), |s| &mut s.minimal),
    ("water.reminders", Text::new("Water reminders"), |s| &mut s.water.reminders),
    ("todo.alerts", Text::new("Task alerts"), |s| &mut s.todo.alerts),
    (PAGE_KEYS[7], Text::new("Desktops page"), |s| &mut s.pages.desktops),
    (PAGE_KEYS[8], Text::new("System resources page"), |s| &mut s.pages.resources),
];

#[cfg(test)]
pub fn switch(s: &Settings, i: u8) -> bool {
    *SWITCHES[i as usize % SWITCHES.len()].2(&mut s.clone())
}

pub fn set_switch(s: &mut Settings, i: u8, on: bool) {
    *SWITCHES[i as usize % SWITCHES.len()].2(s) = on;
}

/// Todas, en el orden de la lista del editor y con lo que dice en ella. Las
/// que abren una ventana con foco no están (decisión 14).
pub const STEPS: &[(Step, Text)] = &[
    (Step::Notice(String::new()), Text::new("Show a notice")),
    (Step::Sound(Sound::Reminder), Text::new("Play a sound")),
    (Step::Do(Action::Page(0)), Text::new("Open a page")),
    (Step::Profile(Profile::Light), Text::new("Switch profile")),
    (Step::Skin(Style::Smoke), Text::new("Change the style")),
    (Step::Do(Action::LookBack), Text::new("Go back to your look")),
    (Step::Alerts(true), Text::new("Turn Do not disturb on or off")),
    (Step::Switch(6, true), Text::new("Turn a page or feature on or off")),
    (Step::Do(Action::Minimal), Text::new("Minimal")),
    (Step::Do(Action::Toggle), Text::new("Open or close the notch")),
    (Step::Do(Action::NextDisplay), Text::new("Next display")),
    (Step::Do(Action::PlayPause), Text::new("Play or pause")),
    (Step::Do(Action::NextTrack), Text::new("Next song")),
    (Step::Do(Action::PrevTrack), Text::new("Previous song")),
    (Step::Do(Action::VolumeUp), Text::new("Volume up")),
    (Step::Do(Action::VolumeDown), Text::new("Volume down")),
    (Step::Do(Action::Pomodoro), Text::new("Start or pause the Pomodoro")),
    (Step::Do(Action::Drink), Text::new("Drink")),
    (Step::Water(250), Text::new("Add an amount of water")),
    (Step::Do(Action::PauseAlerts), Text::new("Pause notifications")),
    (Step::Do(Action::NextPage), Text::new("Next page")),
    (Step::Do(Action::PrevPage), Text::new("Previous page")),
    (Step::Open(String::new()), Text::new("Open a program, file or link")),
];

fn on_off(s: &str) -> Option<bool> {
    match s {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

impl Step {
    /// Su puesto en [`STEPS`], sin mirar el valor.
    pub fn index(&self) -> usize {
        STEPS
            .iter()
            .position(|(s, _)| match (s, self) {
                (Step::Do(Action::Page(_)), Step::Do(Action::Page(_))) => true,
                (Step::Do(a), Step::Do(b)) => a == b,
                (Step::Do(_), _) | (_, Step::Do(_)) => false,
                (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
            })
            .unwrap_or(0)
    }

    /// Lo que se puede escribir en una regla, con su valor acotado; lo demás
    /// no es nada.
    pub fn from_name(s: &str) -> Option<Step> {
        let step = match s.split_once('=') {
            None | Some(("page", _)) => {
                let a = Action::from_name(s)?;
                // Ni los nombres de antes de la v10 ni "nada".
                (a != Action::Nothing && a.to_string() == s).then_some(Step::Do(a))?
            }
            Some(("water.add", v)) => Step::Water(within(v, WATER_RANGE)?),
            Some(("dnd", v)) => Step::Alerts(on_off(v)?),
            Some(("profile", v)) => Step::Profile(Profile::from_name(v)?),
            Some(("skin", v)) => Step::Skin(SKINS.iter().find(|(n, _)| *n == v)?.1),
            Some((k, v)) if on_off(k).is_some() => Step::Switch(SWITCHES.iter().position(|(n, ..)| *n == v)? as u8, on_off(k)?),
            Some(("notice", v)) => Step::Notice(v.to_string()),
            Some(("sound", v)) => Step::Sound(Sound::from_name(v)?),
            Some(("open", v)) => Step::Open(v.to_string()),
            Some(_) => return None,
        };
        step.valid().then_some(step)
    }

    /// Si se puede guardar y hacer desde una regla.
    #[inline(never)]
    pub fn valid(&self) -> bool {
        match self {
            Step::Do(a) => *a != Action::Nothing && a.allowed_from(Source::Rule),
            Step::Water(ml) => (WATER_RANGE.0..=WATER_RANGE.1).contains(ml),
            Step::Switch(i, _) => (*i as usize) < SWITCHES.len(),
            Step::Notice(t) => !t.trim().is_empty() && t.chars().count() <= NOTICE_MAX && !t.chars().any(steers),
            Step::Sound(s) => SOUNDS.contains(s),
            Step::Open(t) => openable(t),
            Step::Alerts(_) | Step::Profile(_) | Step::Skin(_) => true,
        }
    }

    /// Lo que dice en la lista. La ruta, entera (decisión 11).
    #[inline(never)]
    pub fn label(&self) -> String {
        match self {
            Step::Do(Action::Page(i)) => {
                let key = PAGE_KEYS.get(*i as usize).copied().unwrap_or(PAGE_KEYS[0]);
                crate::tf!("Open {what}", what = crate::settings_schema::page_title(key))
            }
            Step::Water(ml) => crate::tf!("Add {amount} of water", amount = crate::water::fmt_amount(*ml)),
            Step::Alerts(true) => crate::t!("Turn on Do not disturb").to_string(),
            Step::Alerts(false) => crate::t!("Turn off Do not disturb").to_string(),
            Step::Profile(p) => crate::tf!("Profile: {name}", name = p.title()),
            Step::Skin(s) => crate::tf!("Style: {name}", name = style_name(*s)),
            Step::Switch(i, on) => {
                let name = SWITCHES[*i as usize % SWITCHES.len()].1.get();
                if *on {
                    crate::tf!("Turn on: {name}", name)
                } else {
                    crate::tf!("Turn off: {name}", name)
                }
            }
            Step::Notice(t) => crate::tf!("Notice: {text}", text = t.trim()),
            Step::Sound(s) => crate::tf!("Sound: {name}", name = s.label()),
            Step::Open(t) => crate::tf!("Open {what}", what = t),
            Step::Do(_) => STEPS[self.index()].1.get().to_string(),
        }
    }

    /// El nombre para el registro: sin textos ni rutas del usuario.
    pub fn log_name(&self) -> String {
        match self {
            Step::Notice(_) => "notice".into(),
            Step::Open(_) => "open".into(),
            s => s.to_string(),
        }
    }

    /// Si pudo causar `ev`: para contar los saltos de una cadena.
    fn may_cause(&self, ev: Event) -> bool {
        let Event::Is(t) = ev else { return false };
        match t {
            Trigger::MusicStart | Trigger::MusicStop | Trigger::Song => match self {
                Step::Do(a) => a.needs_media(),
                s => matches!(s, Step::Open(_)),
            },
            Trigger::FocusStart | Trigger::FocusEnd | Trigger::BreakStart | Trigger::BreakEnd => *self == Step::Do(Action::Pomodoro),
            Trigger::Drank | Trigger::WaterGoal => matches!(self, Step::Water(_) | Step::Do(Action::Drink)),
            Trigger::DeviceLow => matches!(self, Step::Profile(_) | Step::Switch(..) | Step::Do(Action::LookBack)),
            Trigger::FullscreenOn
            | Trigger::FullscreenOff
            | Trigger::Copied
            | Trigger::HeadphonesOn
            | Trigger::HeadphonesOff
            | Trigger::NetLost
            | Trigger::NetBack
            | Trigger::Locked
            | Trigger::Unlocked => matches!(self, Step::Open(_)),
            _ => false,
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = |on: bool| if on { "on" } else { "off" };
        match self {
            Step::Do(a) => write!(f, "{a}"),
            Step::Water(ml) => write!(f, "water.add={ml}"),
            Step::Alerts(on) => write!(f, "dnd={}", word(*on)),
            Step::Profile(p) => write!(f, "profile={}", p.key()),
            Step::Skin(s) => write!(f, "skin={}", SKINS.iter().find(|(_, x)| x == s).map_or("", |(n, _)| n)),
            Step::Switch(i, on) => write!(f, "{}={}", word(*on), SWITCHES[*i as usize % SWITCHES.len()].0),
            Step::Notice(t) => write!(f, "notice={t}"),
            Step::Sound(s) => write!(f, "sound={}", s.name()),
            Step::Open(t) => write!(f, "open={t}"),
        }
    }
}

/// Un carácter que cambia cómo se lee el texto de al lado: de control o de
/// dirección forzada.
fn steers(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2028}' | '\u{2029}' | '\u{2066}'..='\u{2069}')
}

/// Uno que además no se ve: en una ruta, lo que se lee tiene que ser lo que
/// se abre.
fn unseen(c: char) -> bool {
    steers(c)
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2065}' | '\u{206a}'..='\u{206f}')
        || matches!(c, '\u{feff}' | '\u{fff0}'..='\u{fffd}' | '\u{e0000}'..='\u{e0fff}')
        // Rellenos y selectores de variante: anchos, pero sin dibujo.
        || matches!(c, '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}')
        || matches!(c, '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}')
}

/// Si `s` se puede abrir desde una regla (decisión 11): la ruta absoluta de
/// algo en un disco, sin nada que la lleve a otro sitio ni argumentos, o un
/// enlace web de los que se leen tal cual son.
pub fn openable(s: &str) -> bool {
    if s.chars().count() > OPEN_MAX || s.trim() != s || s.chars().any(unseen) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if let Some(n) = ["https://", "http://"].iter().find(|p| lower.starts_with(**p)).map(|p| p.len()) {
        let rest = &s[n..];
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        // Con `@`, lo que parece el sitio es un usuario.
        return !host.is_empty() && !host.contains('@') && rest.bytes().all(|b| b.is_ascii_graphic() && !br#""<>\^`{|}"#.contains(&b));
    }
    let b = s.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || &b[1..3] != br":\" {
        return false;
    }
    let rest = &s[3..];
    let rest = rest.strip_suffix('\\').unwrap_or(rest);
    !rest.contains(['/', ':', '*', '?', '"', '<', '>', '|'])
        && rest.split('\\').all(|p| !p.is_empty() && !p.ends_with([' ', '.']))
        && !lower
            .trim_end_matches('\\')
            .rsplit_once('.')
            .is_some_and(|(_, ext)| NOT_OPENED.contains(&ext))
}

/// Las extensiones que no abre una regla: las que llevan a otro sitio (un
/// acceso directo tiene su destino, sus argumentos y su "ejecutar como
/// administrador") y las que Windows abre con permisos de administrador.
const NOT_OPENED: [&str; 29] = [
    "lnk",
    "url",
    "pif",
    "scf",
    "website",
    "appref-ms",
    "application",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "msc",
    "msi",
    "msp",
    "msix",
    "msu",
    "appinstaller",
    "msixbundle",
    "appx",
    "appxbundle",
    "scr",
    "evtx",
    "blg",
    "perfmoncfg",
    "resmoncfg",
    "vhd",
    "vhdx",
    "reg",
    "cpl",
    "inf",
];

/// Si es un enlace web y no una ruta.
pub fn is_link(s: &str) -> bool {
    !s.get(1..3).is_some_and(|x| x == r":\")
}

// --- La regla y su archivo -------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub on: bool,
    pub when: Trigger,
    pub cond: Cond,
    pub then: Vec<Step>,
}

impl Rule {
    /// La que sale con "Regla nueva".
    pub fn new() -> Rule {
        Rule {
            on: true,
            when: Trigger::At(540),
            cond: Cond::default(),
            then: vec![Step::Notice(String::new())],
        }
    }

    #[inline(never)]
    pub fn valid(&self) -> bool {
        (1..=STEPS_MAX).contains(&self.then.len()) && self.then.iter().all(Step::valid)
    }

    /// Si abre un programa, un archivo o un enlace.
    pub fn opens(&self) -> bool {
        self.then.iter().any(|s| matches!(s, Step::Open(_)))
    }

    /// Lo que hace, sin su interruptor: con esto se reconoce la que el
    /// usuario dio por buena. Se compara entera, no por una huella.
    #[inline(never)]
    pub fn text(&self) -> String {
        let mut v = self.to_json();
        if let Some(m) = v.as_object_mut() {
            m.remove("on");
        }
        v.to_string()
    }

    /// Si una que abre algo espera que el usuario la vea y diga que sí.
    pub fn waits(&self, approved: &[String]) -> bool {
        self.opens() && !approved.contains(&self.text())
    }

    /// Si corre: encendida y, si abre algo, con el sí del usuario.
    #[inline(never)]
    pub fn live(&self, approved: &[String]) -> bool {
        self.on && self.valid() && !self.waits(approved)
    }

    /// Lo que hace, en una línea.
    #[inline(never)]
    pub fn then_label(&self) -> String {
        self.then.iter().map(Step::label).collect::<Vec<_>>().join(" · ")
    }

    fn to_json(&self) -> Value {
        let then: Vec<Value> = self.then.iter().map(|s| s.to_string().into()).collect();
        let mut v = json!({ "on": self.on, "when": self.when.to_string(), "then": then });
        if self.cond != Cond::default() {
            v["if"] = self.cond.to_json();
        }
        v
    }

    fn from_json(v: &Value) -> Option<Rule> {
        let then = v.get("then")?.as_array()?;
        if !(1..=STEPS_MAX).contains(&then.len()) {
            return None;
        }
        Some(Rule {
            on: v.get("on") == Some(&Value::Bool(true)),
            when: Trigger::from_name(v.get("when")?.as_str()?)?,
            cond: Cond::from_json(v.get("if"))?,
            then: then.iter().map(|s| s.as_str().and_then(Step::from_name)).collect::<Option<_>>()?,
        })
    }
}

impl Default for Rule {
    fn default() -> Self {
        Rule::new()
    }
}

/// Las cinco de ejemplo (6.9), apagadas: salen mientras no hay archivo.
pub fn examples() -> Vec<Rule> {
    let rule = |when, cond, then| Rule {
        on: false,
        when,
        cond,
        then,
    };
    let any = Cond::default();
    let work = Cond {
        hours: Some((540, 1080)),
        ..any
    };
    vec![
        rule(
            Trigger::Every(60),
            work,
            vec![Step::Notice(crate::t!("Stand up and stretch for a moment").to_string())],
        ),
        rule(Trigger::HeadphonesOn, any, vec![Step::Do(Action::Page(0))]),
        rule(Trigger::ChargerOff, any, vec![Step::Profile(Profile::Light)]),
        rule(Trigger::ChargerOn, any, vec![Step::Do(Action::LookBack)]),
        rule(Trigger::FocusStart, any, vec![Step::Alerts(true)]),
        rule(Trigger::FocusEnd, any, vec![Step::Alerts(false), Step::Sound(Sound::Reminder)]),
    ]
}

/// Por qué no se lee un archivo de reglas. Con cualquiera, no corre ninguna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileError {
    TooBig,
    Broken,
    Foreign,
    Newer,
}

/// Lo leído y cuántas reglas se dejaron fuera por no entenderlas.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub rules: Vec<Rule>,
    pub skipped: usize,
}

/// Lee `rules.json`: hasta [`FILE_MAX`] bytes, con su marca y de una versión
/// que esta entiende.
pub fn read(bytes: &[u8]) -> Result<Loaded, FileError> {
    if bytes.len() > FILE_MAX {
        return Err(FileError::TooBig);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| FileError::Broken)?;
    let v: Value = crate::store::parse_json(text).map_err(|_| FileError::Broken)?;
    if v.get(MARK_KEY).and_then(Value::as_str) != Some(MARK) {
        return Err(FileError::Foreign);
    }
    if v.get("version").and_then(Value::as_u64).unwrap_or(FILE_VERSION) > FILE_VERSION {
        return Err(FileError::Newer);
    }
    let list = v.get("rules").and_then(Value::as_array).ok_or(FileError::Foreign)?;
    let rules: Vec<Rule> = list.iter().take(RULES_MAX).filter_map(Rule::from_json).collect();
    Ok(Loaded {
        skipped: list.len() - rules.len(),
        rules,
    })
}

pub fn write(rules: &[Rule]) -> String {
    let list: Vec<Value> = rules.iter().map(Rule::to_json).collect();
    format!("{:#}\n", json!({ MARK_KEY: MARK, "version": FILE_VERSION, "rules": list }))
}

/// Si estas reglas caben en su archivo.
#[inline(never)]
pub fn fits(rules: &[Rule]) -> bool {
    rules.len() <= RULES_MAX && write(rules).len() <= FILE_MAX
}

/// La lista del motor: las que no corren, por el interruptor general, por el
/// suyo o porque abren algo sin el sí del usuario, van apagadas y en su sitio.
#[inline(never)]
pub fn runnable(list: &[Rule], all_on: bool, approved: &[String]) -> Vec<Rule> {
    let mut out = list.to_vec();
    for r in &mut out {
        r.on = all_on && r.live(approved);
    }
    out
}

/// Las que el usuario dio por buenas y siguen en la lista, una vez cada una.
#[inline(never)]
pub fn prune_approvals(approved: Vec<String>, rules: &[Rule]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in rules.iter().filter(|r| r.opens()) {
        let t = r.text();
        if approved.contains(&t) && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

// --- Servicios -------------------------------------------------------------

/// Lo que las reglas encendidas piden que esté en marcha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub services: ServiceNeeds,
    /// Saber si hay algo a pantalla completa.
    pub fullscreen: bool,
}

#[inline(never)]
pub fn needs(rules: &[Rule], approved: &[String]) -> Needs {
    let mut n = Needs::default();
    for r in rules.iter().filter(|r| r.live(approved)) {
        let s = &mut n.services;
        match r.when {
            Trigger::MusicStart | Trigger::MusicStop | Trigger::Song => s.media = true,
            Trigger::HeadphonesOn | Trigger::HeadphonesOff => s.bluetooth = true,
            Trigger::NetLost | Trigger::NetBack => s.network = true,
            Trigger::DeviceLow => s.devices = true,
            Trigger::Copied => s.clipboard = true,
            Trigger::FullscreenOn | Trigger::FullscreenOff => n.fullscreen = true,
            _ => {}
        }
        for step in &r.then {
            if let Step::Do(a) = step {
                s.media |= a.needs_media();
                s.audio |= a.needs_audio();
            }
        }
    }
    n
}

impl Needs {
    /// Los servicios que piden ahora. El ahorro con batería manda también
    /// sobre las reglas: si apaga la lectura de los dispositivos, ninguna la
    /// enciende.
    pub fn now(&self, s: &Settings, on_battery: bool) -> ServiceNeeds {
        let mut r = self.services;
        r.devices &= !s.saver_now(on_battery).devices;
        // Los vigilantes Bluetooth dicen qué dispositivos hay.
        r.bluetooth |= r.devices;
        r
    }
}

/// Los servicios que tienen que estar en marcha ahora: los de los ajustes
/// (con el ahorro con batería si toca) y los de las reglas.
#[inline(never)]
pub fn all_needs(s: &Settings, on_battery: bool, rules: &Needs) -> ServiceNeeds {
    crate::settings::needs(&s.live(on_battery)).or(rules.now(s, on_battery))
}

// --- El motor --------------------------------------------------------------

/// Qué hizo el motor con un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Ninguna regla lo oye.
    Ignored,
    Queued,
    /// Sería el cuarto salto de una cadena.
    Cut,
}

/// Una regla que toca correr: su puesto en la lista y en qué salto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub rule: usize,
    pub hop: u8,
}

/// Decide qué reglas corren y corta las cadenas. La app le ofrece cada
/// evento, hace lo que va dando [`Engine::next`] y apunta cada cosa hecha
/// con [`Engine::did`], antes de hacerla.
#[derive(Default)]
pub struct Engine {
    /// La lista entera, para que los puestos sean los de la ventana; las que
    /// no corren van apagadas.
    rules: Vec<Rule>,
    /// Lo hecho hace poco: qué, en qué salto y cuándo. Una vez cada cosa.
    done: Vec<(Step, u8, f64)>,
    /// Lo que espera; el mismo evento, una sola vez.
    queue: VecDeque<(Event, u8)>,
    ready: VecDeque<Run>,
    opened: Vec<f64>,
}

impl Engine {
    /// Las reglas que corren son las encendidas de `rules`.
    #[inline(never)]
    pub fn set(&mut self, rules: Vec<Rule>) {
        self.rules = rules;
        self.queue.clear();
        self.ready.clear();
    }

    pub fn listens(&self, ev: Event) -> bool {
        self.rules.iter().any(|r| r.on && r.when.matches(ev))
    }

    /// Si alguna regla encendida se dispara por la hora.
    pub fn watches_time(&self) -> bool {
        self.rules
            .iter()
            .any(|r| r.on && matches!(r.when, Trigger::At(_) | Trigger::Every(_)))
    }

    #[inline(never)]
    pub fn offer(&mut self, ev: Event, now: f64) -> Offer {
        if !self.listens(ev) {
            return Offer::Ignored;
        }
        self.done.retain(|(s, _, at)| {
            let window = if matches!(s, Step::Open(_)) { CAUSE_OPEN_S } else { CAUSE_S };
            (0.0..window).contains(&(now - at))
        });
        let hop = 1 + self.done.iter().filter(|(s, ..)| s.may_cause(ev)).map(|d| d.1).max().unwrap_or(0);
        if hop > HOPS {
            return Offer::Cut;
        }
        match self.queue.iter_mut().find(|(e, _)| *e == ev) {
            Some(q) => q.1 = q.1.max(hop),
            None => self.queue.push_back((ev, hop)),
        }
        Offer::Queued
    }

    #[inline(never)]
    pub fn next(&mut self, c: &Context) -> Option<Run> {
        loop {
            if let Some(r) = self.ready.pop_front() {
                return Some(r);
            }
            let (ev, hop) = self.queue.pop_front()?;
            let hit = |r: &Rule| r.on && r.when.matches(ev) && r.cond.holds(c);
            self.ready
                .extend((0..self.rules.len()).filter(|i| hit(&self.rules[*i])).map(|rule| Run { rule, hop }));
        }
    }

    #[inline(never)]
    pub fn steps(&self, rule: usize) -> Vec<Step> {
        self.rules.get(rule).map(|r| r.then.clone()).unwrap_or_default()
    }

    #[inline(never)]
    pub fn did(&mut self, step: &Step, hop: u8, now: f64) {
        match self.done.iter_mut().find(|(s, ..)| s == step) {
            Some(d) => *d = (d.0.clone(), d.1.max(hop), now),
            None => self.done.push((step.clone(), hop, now)),
        }
    }

    /// Si se puede abrir algo ahora sin pasar de [`OPENS_PER_MIN`]; si sí,
    /// cuenta.
    #[inline(never)]
    pub fn may_open(&mut self, now: f64) -> bool {
        self.opened.retain(|t| (0.0..60.0).contains(&(now - t)));
        let ok = self.opened.len() < OPENS_PER_MIN;
        if ok {
            self.opened.push(now);
        }
        ok
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
