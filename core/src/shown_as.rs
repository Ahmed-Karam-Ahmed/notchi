//! Cómo se escribe cada cosa fuera del notch cerrado (D540): el
//! HUD, los avisos y las cifras de las páginas. `shown_as` en `settings.json`:
//! una elección por cosa, cada una el puesto de una lista corta, y la primera
//! es siempre lo de siempre. Las listas no describen: enseñan un ejemplo, que
//! sale de las mismas funciones que pintan lo de verdad.
//!
//! Lo del notch cerrado va aparte, en `closed.formats`.

use crate::counter::{Counter, Remind};
use crate::datetime::{Date, LocalDateTime};
use crate::i18n::{kept, percent, Text};
use crate::locale::current;
use crate::resources::{Kind, RowLook};
use crate::todo::{Priority, Task};
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

/// Lo que dice una opción que no enseña ningún texto.
const ICON: Text = Text::new("Icon");
/// "Ninguno": la que no enseña nada.
const NONE: Text = Text::new("None");

/// Una barra, en los ejemplos.
const BAR: &str = "▬▬▬";

/// La tabla: cada cosa con su nombre en el archivo, el de cada formato y el
/// ejemplo del formato `i`.
macro_rules! things {
    ($($(#[$doc:meta])* $t:ident = $key:literal [$($name:literal),+] $example:expr;)+) => {
        /// Lo que se puede escribir de varias formas.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Thing { $($(#[$doc])* $t),+ }

        impl Thing {
            pub const ALL: [Thing; [$($key),+].len()] = [$(Thing::$t),+];
        }

        static SPECS: [Spec; Thing::ALL.len()] = [$(($key, &[$($name),+], $example)),+];
    };
}

type Spec = (&'static str, &'static [&'static str], fn(usize) -> String);

things! {
    /// El nivel del HUD de volumen y del de brillo.
    HudLevel = "hud_level" ["bar_number", "bar_percent", "bar", "percent"] |i| {
        let (bar, figure) = (hud_bar(i), hud_level(62, i));
        [if bar { BAR } else { "" }, &figure].join(" ").trim().to_string()
    };
    /// El HUD de volumen en silencio.
    HudMute = "hud_mute" ["text", "icon"] |i| word_or_icon(i, crate::t!("Mute"));
    /// El HUD de Bloq Mayús.
    HudCaps = "hud_caps" ["phrase", "name", "icon"] |i| match i {
        0 => crate::t!("Caps Lock on").to_string(),
        i => word_or_icon(i - 1, crate::t!("Caps Lock")),
    };
    /// El HUD del idioma del teclado.
    HudLanguage = "hud_language" ["both", "short", "name"] |i| {
        let (short, name) = hud_language(i);
        [if short { "SPA" } else { "" }, if name { crate::i18n::Lang::ES.native_name() } else { "" }].join("  ").trim().to_string()
    };
    /// La segunda línea de una canción.
    SongLine = "song_line" ["artist_album", "artist", "artist_dot_album", "artist_app"] |i| {
        crate::nowplaying::song_line(ARTIST, "Marea", "Spotify", i)
    };
    /// La segunda línea de un vídeo.
    VideoLine = "video_line" ["channel_app", "channel", "app"] |i| crate::nowplaying::video_line_as("Rutas Lentas", "Edge", i);
    /// El tiempo del final de la barra de Música.
    SongTime = "song_time" ["left", "total", "both", "none"] |i| or_none(crate::music_layout::end_time(83.0, 213.0, i));
    /// El día de una tarea atrasada o de los próximos días.
    TaskDue = "task_due" ["day", "ago", "date"] |i| crate::todo::fmt_due_as(day(26), day(28), i);
    /// Cuándo contestó por última vez un dispositivo que duerme.
    LastSeen = "last_seen" ["ago", "ago_long", "time", "none"] |i| or_none(crate::devices::seen_text(8_100.0, &NOW, i));
    /// Cuándo se copió algo del portapapeles.
    ClipAge = "clip_age" ["ago", "ago_long", "time", "none"] |i| or_none(crate::cliphist::age_label_as(8_100, &NOW, i));
    /// El aviso del cargador.
    ChargerNotice = "charger_notice" ["percent", "plain"] |i| dotted([crate::t!("Charging"), &share(80, i)]);
    /// El de la batería del equipo.
    PcBatteryNotice = "pc_battery_notice" ["percent", "plain"] |i| dotted([LOW_BATTERY.get(), &share(15, i)]);
    /// El de la batería de un dispositivo.
    DeviceNotice = "device_notice" ["full", "percent"] |i| device_low(15, i);
    /// El de los auriculares.
    HeadphonesNotice = "headphones_notice" ["full", "percent", "name"] |i| {
        let (says, battery) = headphones(i);
        let pct = percent(80);
        let says = if says { crate::t!("Connected") } else { "" };
        dotted([&dotted([crate::t!("Headphones"), says]), if battery { &pct } else { "" }])
    };
    /// El de Internet.
    NetworkNotice = "network_notice" ["name", "plain"] |i| {
        dotted([crate::t!("Back online"), if i == 0 { crate::t!("Ethernet") } else { "" }])
    };
    /// El de la canción que empieza.
    SongNotice = "song_notice" ["both", "title", "artist", "artist_title", "title_artist"] |i| {
        let (title, sub) = song_notice("Marea", ARTIST, i);
        dotted([&title, &sub])
    };
    /// Lo de hoy en el recordatorio del agua y en el de un contador.
    CounterNotice = "counter_notice" ["total", "percent", "left", "none"] |i| {
        or_none(WATER_DAY.day_line_as(1_200, i))
    };
    /// Cuándo es lo de "Es la hora".
    TaskNotice = "task_notice" ["time", "left", "both"] |i| {
        let task = Task { date: Some(day(28)), time: Some(NOW.minute_of_day() as u16 + 10), ..Task::default() };
        crate::todo::alert_label(&task, &NOW, i)
    };
    /// La fecha de la barra de las páginas.
    HeaderDate = "header_date" ["short", "closed", "day", "none"] |i| match i {
        0 => current().short_date_of(day(28)),
        1 => crate::t!("Closed notch").to_string(),
        2 => current().date("ddd d", day(28)),
        _ => NONE.to_string(),
    };
    /// La batería del equipo en esa barra.
    HeaderBattery = "header_battery" ["ring", "both", "percent"] |i| ringed(80, [0, 1, 2], i);
    /// Las de los dispositivos.
    HeaderDevices = "header_devices" ["rings", "percent", "lowest"] |i| match i {
        1 => [percent(35), percent(80)].join("  "),
        i => [RING, RING][..2 - i / 2].join(" "),
    };
    /// Cuánto saltan los botones de un vídeo.
    Skip = "skip" ["10", "5", "15", "30"] |i| skip_labels(i).join(" / ");
    /// El volumen de la página Música.
    PageVolume = "page_volume" ["bar", "bar_number", "bar_percent"] |i| {
        [BAR, &page_volume(62, i)].join(" ").trim().to_string()
    };
    /// La fase del Pomodoro y por dónde va el ciclo.
    PomodoroLabel = "pomodoro_label" ["of", "name", "slash", "dots"] |i| {
        phase_line(crate::t!("Focus"), Some((1, 4)), i)
    };
    /// Lo que queda de la fase.
    PomodoroCount = "pomodoro_count" ["clock", "minutes", "ends"] |i| phase_left(1_500.0, &NOW, true, 0.0, i);
    /// La cuenta atrás y el cronómetro.
    TimerCount = "timer_count" ["clock", "words"] |i| crate::timer::Mode::Countdown.fmt_as(3_725.0, i);
    /// Las cantidades de la página Agua.
    WaterAmount = "water_amount" ["liters", "ml", "ml_small"] |i| {
        [750, 1_250].map(|ml| crate::water::fmt_volume_as(ml, i)).join(" / ")
    };
    /// El objetivo, debajo de lo que va.
    GoalLine = "goal_line" ["full", "goal", "percent", "left"] |i| WATER_DAY.goal_line(1_200, 0, i);
    /// Cuánto hay en el Estante.
    ShelfCount = "shelf_count" ["items", "number", "size"] |i| crate::shelf::count_line(3, 12_582_912, i);
    /// Debajo de cada archivo.
    ShelfLine = "shelf_line" ["size", "kind", "both", "none"] |i| or_none(crate::shelf::file_line("a.pdf", Some(1_258_291), i));
    /// Su nombre.
    ShelfName = "shelf_name" ["full", "stem"] |i| crate::shelf::card_name("Notchi.pdf", i).to_string();
    /// Las tareas de hoy.
    TodoCount = "todo_count" ["done", "left", "percent"] |i| crate::todo::day_count(2, 5, i);
    /// La prioridad de una tarea en su fila.
    TaskPriority = "task_priority" ["signs", "dot", "word"] |i| Priority::High.shown(i).to_string();
    /// Y sus etiquetas.
    TaskTags = "task_tags" ["hash", "plain", "none"] |i| or_none(crate::todo::tags_text(&["web".into(), "wifi".into()], i));
    /// El día elegido en el planificador.
    DayTitle = "day_title" ["weekday", "short", "long"] |i| crate::todo::fmt_heading_as(day(28), i);
    /// Su mes.
    MonthTitle = "month_title" ["year", "name", "number"] |i| crate::todo::fmt_month_as(2026, 10, i);
    /// El día en el editor de una tarea.
    EditorDate = "editor_date" ["relative", "date"] |i| crate::todo::fmt_day_as(day(29), day(28), i);
    /// Cuándo avisa.
    TaskLead = "task_lead" ["before", "time"] |i| crate::todo::lead_text(NOW, 10, i);
    /// La batería de una fila de Dispositivos.
    DeviceBattery = "device_battery" ["both", "ring", "percent"] |i| ringed(80, [1, 0, 2], i);
    /// Cuántos textos hay en el portapapeles.
    ClipCount = "clip_count" ["copied", "number", "none"] |i| or_none(crate::cliphist::count_label(4, i));
    /// El nombre de un escritorio.
    DesktopName = "desktop_name" ["name", "number", "windows"] |i| {
        desktop_name(crate::tf!("Desktop {n}", n = current().int(2)), Some(2), 3, i)
    };
    /// Cuántos hay.
    DesktopCount = "desktop_count" ["count", "place", "none"] |i| or_none(desktop_count(3, Some(2), i));
    /// Cómo se llama cada recurso.
    ResourceName = "resource_name" ["full", "short"] |i| [Kind::Cpu, Kind::Memory].map(|k| k.title(i == 1)).join(", ");
    /// Lo que dice la fila de la memoria.
    MemoryRow = "memory_row" ["part", "used", "free"] |i| resource(Kind::Memory, RowLook { memory: i as u8, ..RowLook::default() });
    /// La del disco.
    SpaceRow = "space_row" ["free", "of_total", "used"] |i| resource(Kind::Space, RowLook { space: i as u8, ..RowLook::default() });
    /// La de la red.
    NetworkRow = "network_row" ["both", "down", "up"] |i| resource(Kind::Network, RowLook { network: i as u8, ..RowLook::default() });
    /// Lo que dice cada fila además de su cifra.
    ResourceDetail = "resource_detail" ["shown", "none"] |i| resource(Kind::Cpu, RowLook { bare: i == 1, ..RowLook::default() });
}

const ARTIST: &str = "Alba Ruiz";

/// Cuándo es "ahora" en los ejemplos.
const NOW: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 10,
    day: 28,
    hour: 18,
    minute: 55,
    second: 0,
};

/// Ese día del mes de [`NOW`].
fn day(day: u8) -> Date {
    Date { day, ..Date::of(&NOW) }
}

/// Cuándo fue algo de hace `ago_s` segundos, sin decir cuánto hace: la hora o,
/// si fue otro día, su fecha.
pub fn moment(now: &LocalDateTime, ago_s: f64) -> String {
    let at = now.add_minutes(-(ago_s.max(0.0) / 60.0) as i64);
    let (day, today) = (Date::of(&at), Date::of(now));
    if day == today {
        crate::todo::fmt_time(at.minute_of_day() as u16)
    } else {
        crate::todo::fmt_date(day, today)
    }
}

/// "Ninguno" donde no se enseña nada.
fn or_none(text: String) -> String {
    if text.is_empty() {
        NONE.to_string()
    } else {
        text
    }
}

/// "Título · subtítulo", o lo que haya de los dos.
fn dotted(parts: [&str; 2]) -> String {
    crate::nowplaying::video_line(parts[0], parts[1])
}

const LOW_BATTERY: Text = Text::new("Low battery");

/// La batería de un aviso, o nada.
pub fn share(level: u8, how: usize) -> String {
    if how == 1 {
        String::new()
    } else {
        percent(level)
    }
}

/// Lo que dice el aviso de un dispositivo con poca batería, bajo su nombre.
pub fn device_low(level: u8, how: usize) -> String {
    if how == 1 {
        percent(level)
    } else {
        dotted([LOW_BATTERY.get(), &percent(level)])
    }
}

/// Si el aviso de los auriculares dice "Conectado" y si lleva su batería.
pub fn headphones(how: usize) -> (bool, bool) {
    (how == 0, how != 2)
}

/// Las dos líneas del aviso de una canción. Sin artista, "Reproduciendo" (con
/// los dos) o solo el título.
pub fn song_notice(title: &str, artist: &str, how: usize) -> (String, String) {
    let one = |s: &str| (s.to_string(), String::new());
    match how {
        0 if artist.is_empty() => (title.to_string(), crate::t!("Now playing").to_string()),
        0 => (title.to_string(), artist.to_string()),
        _ if how == 1 || artist.trim().is_empty() => one(title),
        2 => one(artist),
        3 => one(&format!("{artist} – {title}")),
        _ => one(&format!("{title} – {artist}")),
    }
}

/// El agua de los ejemplos: 1,2 L de 2 L.
const WATER_DAY: Counter = Counter {
    id: crate::counter::WATER,
    name: String::new(),
    icon: 0,
    color: String::new(),
    unit: String::new(),
    goal: 2_000,
    steps: [250, 0, 0],
    own_page: false,
    remind: Remind {
        on: false,
        every_min: 60,
        from_hour: 9,
        to_hour: 18,
        days: 0,
        text: String::new(),
    },
};

/// Un anillo, en los ejemplos.
const RING: &str = "○";

/// Un anillo, con su cifra o la cifra sola: cuál de las tres es la opción `i`,
/// en `order`.
fn ringed(level: u8, order: [usize; 3], i: usize) -> String {
    match order[i] {
        0 => RING.to_string(),
        1 => format!("{RING} {}", percent(level)),
        _ => percent(level),
    }
}

/// Los segundos que saltan los botones de un vídeo.
pub fn skip_s(how: usize) -> u32 {
    [10, 5, 15, 30][how % 4]
}

/// Lo que ponen: "−10" y "+10", iguales en todos los idiomas.
pub fn skip_labels(how: usize) -> [String; 2] {
    ['−', '+'].map(|sign| format!("{sign}{}", skip_s(how)))
}

/// La cifra junto al volumen de la página Música.
pub fn page_volume(level: u8, how: usize) -> String {
    match how {
        1 => current().int(level.into()),
        2 => percent(level),
        _ => String::new(),
    }
}

/// Más puntos que estos no se cuentan de un vistazo: en números.
const DOTS_MAX: u32 = 8;

/// La fase del Pomodoro y en cuál del ciclo va (`place`, si se dice): "Focus ·
/// 1 of 4", "Focus", "Focus · 1/4" o "Focus · ●○○○".
pub fn phase_line(name: &str, place: Option<(u32, u32)>, how: usize) -> String {
    let Some((i, n)) = place.filter(|_| how != 1) else {
        return name.to_string();
    };
    let int = |n: u32| current().int(n.into());
    let place = match how {
        3 if n <= DOTS_MAX => ["●".repeat(i as usize), "○".repeat(n.saturating_sub(i) as usize)].concat(),
        2 | 3 => format!("{}/{}", int(i), int(n)),
        _ => crate::tf!("{n} of {total}", n = i, total = n),
    };
    format!("{name} · {place}")
}

/// Lo que le queda a la fase: "25:00", "25 min" o, en marcha, la hora a la que
/// acaba. `fract` es lo que le falta al segundo de `now`.
pub fn phase_left(secs: f64, now: &LocalDateTime, running: bool, fract: f64, how: usize) -> String {
    let mode = crate::timer::Mode::Pomodoro;
    match how {
        1 => crate::i18n::minutes(mode.minutes(secs).into()),
        2 if running => {
            // Al minuto más cercano.
            let end = now.minute_of_day() + (f64::from(now.second) + fract + secs + 30.0) as u32 / 60;
            format!("→ {}", crate::todo::fmt_time((end % 1440) as u16))
        }
        _ => mode.fmt(secs),
    }
}

/// El nombre de un escritorio: el suyo, su número (si se sabe cuál es) o el
/// suyo con las ventanas que tiene.
pub fn desktop_name(name: String, place: Option<usize>, windows: usize, how: usize) -> String {
    let int = |n: usize| current().int(n as u64);
    match (how, place) {
        (1, Some(n)) => int(n),
        (2, _) => format!("{name} · {}", int(windows)),
        _ => name,
    }
}

/// Cuántos escritorios hay, en cuál se está o nada.
pub fn desktop_count(n: usize, current_one: Option<usize>, how: usize) -> String {
    let int = |n: usize| current().int(n as u64);
    match (how, current_one) {
        (1, Some(i)) => format!("{}/{}", int(i), int(n)),
        (2, _) => String::new(),
        _ => crate::tn!("{n} desktop", "{n} desktops", n),
    }
}

/// La fila de `k` con cifras inventadas: "61 % · 9,8 de 16 GB".
fn resource(k: Kind, rows: RowLook) -> String {
    use crate::resources::{Kinds, Monitor, Units, EXAMPLE_AT};
    // La del procesador no tiene detalle: la muestra es la de la gráfica.
    let k = if k == Kind::Cpu { Kind::Disk } else { k };
    let u = Units {
        size: current().file_size,
        bits: false,
        rows,
        ..Units::default()
    };
    let row = Monitor::example(Kinds::NONE).rows(&[k], u, EXAMPLE_AT);
    row.first().map_or(String::new(), |r| dotted([&r.figure, &r.detail]))
}

fn word_or_icon(i: usize, word: &str) -> String {
    if i == 0 { word } else { ICON.get() }.to_string()
}

/// Si el HUD de nivel lleva su barra.
pub fn hud_bar(how: usize) -> bool {
    how != 3
}

/// La cifra del HUD de volumen o brillo: `"62"`, `"62 %"` o nada.
pub fn hud_level(level: u8, how: usize) -> String {
    match how {
        0 => current().int(level.into()),
        2 => String::new(),
        _ => percent(level),
    }
}

/// Si el HUD del idioma enseña su nombre corto y el de la distribución.
pub fn hud_language(how: usize) -> (bool, bool) {
    (how != 2, how != 1)
}

/// Cuántos formatos tiene `t`.
pub fn options(t: Thing) -> usize {
    SPECS[t as usize].1.len()
}

/// `shown_as` de `settings.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownAs([u8; SPECS.len()]);

impl Default for ShownAs {
    fn default() -> Self {
        ShownAs([0; SPECS.len()])
    }
}

impl ShownAs {
    /// El formato elegido: 0, el de siempre.
    pub fn get(&self, t: Thing) -> usize {
        self.0[t as usize].into()
    }

    /// Elige el formato `i`; uno que no está es el de siempre.
    pub fn set(&mut self, t: Thing, i: usize) {
        self.0[t as usize] = if i < options(t) { i as u8 } else { 0 };
    }

    /// Lee `shown_as`: lo que falta o no se conoce es lo de siempre.
    pub fn from_value(v: &Value) -> Self {
        ShownAs(SPECS.each_ref().map(|(key, names, _)| {
            let name = v.get(*key).and_then(Value::as_str);
            names.iter().position(|n| Some(*n) == name).unwrap_or(0) as u8
        }))
    }
}

impl Serialize for ShownAs {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(SPECS.len()))?;
        for (i, (key, names, _)) in self.0.iter().zip(&SPECS) {
            m.serialize_entry(key, names[*i as usize])?;
        }
        m.end()
    }
}

/// Un ejemplo de cada formato de `t`, en su orden.
#[inline(never)]
pub fn labels(t: Thing) -> Vec<&'static str> {
    let (_, names, example) = &SPECS[t as usize];
    (0..names.len()).map(|i| kept(example(i))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{scoped, Lang};

    fn read(text: &str) -> ShownAs {
        ShownAs::from_value(&serde_json::from_str(text).unwrap())
    }

    #[test]
    fn every_format_round_trips_and_shows_something_else() {
        for tag in ["es-ES", "en", "ar"] {
            let _l = scoped(Lang::from_tag(tag).unwrap());
            for t in Thing::ALL {
                // En onzas o en tazas, las cantidades de agua solo tienen una.
                if t == Thing::WaterAmount && current().measure != crate::locale::Measure::Metric {
                    continue;
                }
                let all = labels(t);
                assert!(all.len() > 1, "{t:?}");
                for (i, label) in all.iter().enumerate() {
                    assert!(!label.is_empty() && !all[..i].contains(label), "{tag} {t:?}: {all:?}");
                    let mut s = ShownAs::default();
                    s.set(t, i);
                    assert_eq!((s.get(t), &read(&serde_json::to_string(&s).unwrap())), (i, &s));
                }
                let mut s = ShownAs::default();
                s.set(t, all.len());
                assert_eq!(s, ShownAs::default(), "{t:?}: uno que no está");
            }
        }
    }

    #[test]
    fn a_hostile_file_shows_everything_as_usual() {
        for text in [
            "7",
            "[]",
            "null",
            r#"{"hud_level":3,"song_line":["artist"],"song_time":"Nope","x":"y"}"#,
        ] {
            assert_eq!(read(text), ShownAs::default(), "{text}");
        }
        // Uno que no se conoce no cuesta los demás.
        assert_eq!(read(r#"{"hud_level":"nope","song_time":"total"}"#).get(Thing::SongTime), 1);
    }

    #[test]
    fn the_first_example_is_what_always_was() {
        let first = |t| labels(t)[0];
        assert_eq!(first(Thing::HudLevel), "▬▬▬ 62");
        assert_eq!(first(Thing::HudMute), "Silencio");
        assert_eq!(first(Thing::HudCaps), "Bloq Mayús activado");
        assert_eq!(first(Thing::SongLine), "Alba Ruiz - Marea");
        assert_eq!(first(Thing::VideoLine), "Rutas Lentas · Edge");
    }

    #[test]
    fn the_examples_of_the_hud_and_the_music() {
        assert_eq!(labels(Thing::HudLevel), ["▬▬▬ 62", "▬▬▬ 62 %", "▬▬▬", "62 %"]);
        assert_eq!(labels(Thing::HudLanguage), ["SPA  Español", "SPA", "Español"]);
        assert_eq!(labels(Thing::SongTime), ["-2:10", "3:33", "1:23 / 3:33", "Ninguno"]);
    }

    #[test]
    fn the_examples_of_how_long_ago() {
        assert_eq!(labels(Thing::TaskDue), ["lun 26", "hace 2 días", "26 oct"]);
        assert_eq!(
            labels(Thing::LastSeen),
            ["visto hace 2 h", "visto hace 2 h 15 min", "16:40", "Ninguno"]
        );
        assert_eq!(labels(Thing::ClipAge), ["2 h", "2 h 15 min", "16:40", "Ninguno"]);
    }

    #[test]
    fn the_examples_of_the_notices() {
        assert_eq!(labels(Thing::ChargerNotice), ["Cargando · 80 %", "Cargando"]);
        assert_eq!(labels(Thing::PcBatteryNotice), ["Batería baja · 15 %", "Batería baja"]);
        assert_eq!(labels(Thing::DeviceNotice), ["Batería baja · 15 %", "15 %"]);
        assert_eq!(
            labels(Thing::HeadphonesNotice),
            ["Auriculares · Conectado · 80 %", "Auriculares · 80 %", "Auriculares"]
        );
        assert_eq!(
            labels(Thing::NetworkNotice),
            ["Conectado de nuevo · Ethernet", "Conectado de nuevo"]
        );
        assert_eq!(
            labels(Thing::SongNotice),
            ["Marea · Alba Ruiz", "Marea", "Alba Ruiz", "Alba Ruiz – Marea", "Marea – Alba Ruiz"]
        );
        assert_eq!(
            labels(Thing::CounterNotice),
            ["1,2 L de 2 L hoy", "60 %", "faltan 0,8 L", "Ninguno"]
        );
        assert_eq!(labels(Thing::TaskNotice), ["A las 19:05", "en 10 min", "A las 19:05 · en 10 min"]);
    }

    #[test]
    fn the_examples_of_the_pages() {
        let of = |t: &[Thing]| t.iter().map(|t| labels(*t).join(" | ")).collect::<Vec<_>>();
        use Thing::*;
        assert_eq!(
            of(&[HeaderDate, HeaderBattery, HeaderDevices, Skip, PageVolume]),
            [
                "28/10/2026 | Notch cerrado | mié 28 | Ninguno",
                "○ | ○ 80 % | 80 %",
                "○ ○ | 35 %  80 % | ○",
                "−10 / +10 | −5 / +5 | −15 / +15 | −30 / +30",
                "▬▬▬ | ▬▬▬ 62 | ▬▬▬ 62 %",
            ]
        );
        assert_eq!(
            of(&[PomodoroLabel, PomodoroCount, TimerCount, WaterAmount, GoalLine]),
            [
                "Concentración · 1 de 4 | Concentración | Concentración · 1/4 | Concentración · ●○○○",
                "25:00 | 25 min | → 19:20",
                "1:02:05 | 1 h 3 min",
                "0,75 L / 1,25 L | 750 ml / 1250 ml | 750 ml / 1,25 L",
                "de 2 L · 60 % | de 2 L | 60 % | faltan 0,8 L",
            ]
        );
        assert_eq!(
            of(&[
                ShelfCount,
                ShelfLine,
                ShelfName,
                ClipCount,
                DesktopName,
                DesktopCount,
                DeviceBattery
            ]),
            [
                "3 elementos | 3 | 3 · 12 MB",
                "1,2 MB | PDF | PDF · 1,2 MB | Ninguno",
                "Notchi.pdf | Notchi",
                "4 copiados | 4 | Ninguno",
                "Escritorio 2 | 2 | Escritorio 2 · 3",
                "3 escritorios | 2/3 | Ninguno",
                "○ 80 % | ○ | 80 %",
            ]
        );
        assert_eq!(
            of(&[TodoCount, TaskPriority, TaskTags, DayTitle, MonthTitle, EditorDate, TaskLead]),
            [
                "2/5 hoy | 3 por hacer | 40 %",
                "!!! | ● | Alta",
                "#web #wifi | web, wifi | Ninguno",
                "Miércoles 28 | Mié 28 oct | 28 de octubre",
                "Octubre de 2026 | Octubre | 10/2026",
                "Mañana | jue 29 oct",
                "10 min antes | 18:45",
            ]
        );
        assert_eq!(
            of(&[ResourceName, MemoryRow, SpaceRow, NetworkRow, ResourceDetail]),
            [
                "Procesador, Memoria | CPU, RAM",
                "63 % · 10 de 16 GB | 10 GB · 63 % | 63 % · 6,0 GB libres",
                "78 % · 110 GB libres | 78 % · 390 de 500 GB | 390 GB · 78 %",
                "↓ 684 KB/s · ↑ 78 KB/s | ↓ 684 KB/s | ↑ 78 KB/s",
                "12 % · 8,6 MB/s | 12 %",
            ]
        );
    }

    #[test]
    fn the_end_of_a_phase_goes_past_midnight_and_a_stopped_one_has_none() {
        let late = LocalDateTime {
            hour: 23,
            minute: 50,
            second: 30,
            ..NOW
        };
        assert_eq!(phase_left(1_500.0, &late, true, 0.0, 2), "→ 00:16");
        assert_eq!(phase_left(1_500.0, &late, false, 0.0, 2), "25:00");
        assert_eq!(phase_line("Foco", Some((9, 12)), 3), "Foco · 9/12", "demasiados puntos");
        assert_eq!(phase_line("Paseo", None, 2), "Paseo");
    }

    #[test]
    fn a_song_without_an_artist_still_says_its_title() {
        assert_eq!(song_notice("Marea", "", 0), ("Marea".into(), "Reproduciendo".into()));
        assert!((1..5).all(|how| song_notice("Marea", " ", how) == ("Marea".into(), String::new())));
    }

    #[test]
    fn a_moment_of_another_day_says_the_day() {
        assert_eq!(moment(&NOW, 0.0), "18:55");
        assert_eq!(moment(&NOW, -5.0), "18:55", "un reloj que fue hacia atrás");
        assert_eq!(moment(&NOW, 20.0 * 3600.0), "27 oct");
        assert_eq!(moment(&NOW, 400.0 * 86_400.0), "23 sept 2025");
    }
}
