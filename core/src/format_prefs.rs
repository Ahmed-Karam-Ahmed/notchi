//! Los formatos que elige el usuario (6.18 del plan de Configuración, D195):
//! `formats` en `settings.json`. Cada elección es el puesto de una lista corta
//! ([`Pick`]) y el primero es siempre lo de siempre ("Como Windows"); los
//! textos son la región y los dos patrones. Aquí se leen, se acotan y se pasan
//! a `locale::Overrides`; los preajustes son funciones sobre `Settings`.

use crate::i18n::Text;
use crate::locale::{Calendar, DigitSet, Durations, FileSize, Overrides, Percent, WeekNumber};
use crate::patterns::{check, DateStyle, Kind, Problem, PATTERN_KEPT};
use crate::settings::{DateFormat, FirstWeekday, Settings, TimeFormat, Units};
use crate::settings_edit::changed_keys;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

/// Lo que se elige de una lista. El orden es el de [`FormatPrefs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    HourZero,
    AmPm,
    DateOrder,
    DateSeparator,
    DateMonth,
    DateYear,
    Calendar,
    SecondCalendar,
    WeekNumber,
    Decimal,
    Thousands,
    Grouping,
    Digits,
    Percent,
    FileSize,
    Durations,
}

/// Lo que dice una opción: lo mismo en todos los idiomas, o del catálogo.
enum Word {
    Same(&'static str),
    Say(Text),
}

use Word::{Same, Say};

const fn say(t: Text) -> Word {
    Say(t)
}

const WINDOWS: Word = say(Text::new("Like Windows"));

/// Los calendarios, con su nombre en el archivo; el primero, el gregoriano.
const CALENDARS: [Calendar; 9] = [
    Calendar::Gregorian,
    Calendar::Hijri,
    Calendar::UmAlQura,
    Calendar::Persian,
    Calendar::Hebrew,
    Calendar::Thai,
    Calendar::Japanese,
    Calendar::Korean,
    Calendar::Taiwan,
];

/// Su clave en `formats` y sus opciones: el nombre en el archivo y lo que dice.
type Spec = (&'static str, &'static [(&'static str, Word)]);

static SPECS: [Spec; 16] = [
    ("hour_zero", &[("System", WINDOWS), ("On", Same("09:05")), ("Off", Same("9:05"))]),
    (
        "am_pm",
        &[
            ("System", WINDOWS),
            ("Upper", Same("AM, PM")),
            ("Lower", Same("am, pm")),
            ("Dots", Same("a. m., p. m.")),
        ],
    ),
    (
        "date_order",
        &[
            ("System", WINDOWS),
            ("DayMonthYear", say(Text::new("Day, month, year"))),
            ("MonthDayYear", say(Text::new("Month, day, year"))),
            ("YearMonthDay", say(Text::new("Year, month, day"))),
        ],
    ),
    (
        "date_separator",
        &[
            ("System", WINDOWS),
            ("Slash", Same("22/12")),
            ("Dash", Same("22-12")),
            ("Dot", Same("22.12")),
            ("Space", Same("22 12")),
        ],
    ),
    (
        "date_month",
        &[
            ("System", WINDOWS),
            ("Name", say(Text::new("With its name"))),
            ("Number", say(Text::new("With a number"))),
        ],
    ),
    ("date_year", &[("System", WINDOWS), ("Four", Same("2026")), ("Two", Same("26"))]),
    (
        "calendar",
        &[
            ("System", WINDOWS),
            ("Gregorian", say(Text::new("Gregorian"))),
            ("Hijri", say(Text::new("Islamic (Hijri)"))),
            ("UmAlQura", say(Text::new("Islamic (Umm al-Qura)"))),
            ("Persian", say(Text::new("Persian"))),
            ("Hebrew", say(Text::new("Hebrew"))),
            ("Thai", say(Text::new("Thai Buddhist"))),
            ("Japanese", say(Text::new("Japanese"))),
            ("Korean", say(Text::new("Korean"))),
            ("Taiwan", say(Text::new("Taiwan"))),
        ],
    ),
    (
        "second_calendar",
        &[
            ("System", WINDOWS),
            ("None", say(Text::new("None"))),
            ("Hijri", say(Text::new("Islamic (Hijri)"))),
            ("UmAlQura", say(Text::new("Islamic (Umm al-Qura)"))),
            ("Persian", say(Text::new("Persian"))),
            ("Hebrew", say(Text::new("Hebrew"))),
            ("Thai", say(Text::new("Thai Buddhist"))),
            ("Japanese", say(Text::new("Japanese"))),
            ("Korean", say(Text::new("Korean"))),
            ("Taiwan", say(Text::new("Taiwan"))),
        ],
    ),
    (
        "week_number",
        &[
            ("None", say(Text::new("None"))),
            ("Iso", Same("ISO 8601")),
            ("Us", say(Text::new("US (week 1 has January 1)"))),
        ],
    ),
    ("decimal", &[("System", WINDOWS), ("Comma", Same("0,5")), ("Point", Same("0.5"))]),
    (
        "thousands",
        &[
            ("System", WINDOWS),
            ("Point", Same("12.345")),
            ("Comma", Same("12,345")),
            ("Space", Same("12 345")),
            ("Apostrophe", Same("12’345")),
        ],
    ),
    (
        "grouping",
        &[
            ("System", WINDOWS),
            ("Three", Same("1 234 567")),
            ("Indian", Same("12 34 567")),
            ("None", Same("1234567")),
        ],
    ),
    (
        "digits",
        &[
            ("System", WINDOWS),
            ("Latin", Same("0123456789")),
            ("ArabicIndic", Same("٠١٢٣٤٥٦٧٨٩")),
            ("Persian", Same("۰۱۲۳۴۵۶۷۸۹")),
            ("Devanagari", Same("०१२३४५६७८९")),
            ("Bengali", Same("০১২৩৪৫৬৭৮৯")),
            ("Thai", Same("๐๑๒๓๔๕๖๗๘๙")),
        ],
    ),
    (
        "percent",
        &[
            ("System", WINDOWS),
            ("Space", Same("50 %")),
            ("Tight", Same("50%")),
            ("Before", Same("%50")),
            ("BeforeSpace", Same("% 50")),
        ],
    ),
    (
        "file_size",
        &[
            ("System", Same("1 MB = 1024 KB")),
            ("Decimal", Same("1 MB = 1000 KB")),
            ("Binary", Same("1 MiB = 1024 KiB")),
        ],
    ),
    (
        "durations",
        &[
            ("Words", say(Text::new("25 min"))),
            ("Clock", Same("0:25")),
            ("Letter", Same("25m")),
        ],
    ),
];

/// Un nombre de región de Windows, como mucho (`LOCALE_NAME_MAX_LENGTH`).
const REGION_MAX: usize = 84;

/// `formats` de `settings.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormatPrefs {
    /// La región de la que salen los formatos (`"ja-JP"`); vacía, la de
    /// Windows.
    pub region: String,
    /// Los patrones escritos a mano, tal cual: valen con "Personalizado" y si
    /// pasan [`check`].
    pub time_pattern: String,
    pub date_pattern: String,
    picks: [u8; SPECS.len()],
}

const TEXTS: [&str; 3] = ["region", "time_pattern", "date_pattern"];

impl FormatPrefs {
    pub fn get(&self, p: Pick) -> usize {
        self.picks[p as usize] as usize
    }

    /// Elige la opción `i`; una que no está es la primera.
    pub fn set(&mut self, p: Pick, i: usize) {
        self.picks[p as usize] = if i < SPECS[p as usize].1.len() { i as u8 } else { 0 };
    }

    /// Lo elegido, menos lo de siempre: el puesto en la lista de valores.
    fn chosen(&self, p: Pick) -> Option<usize> {
        self.get(p).checked_sub(1)
    }

    /// Lee `formats`: lo que falta o no se conoce es lo de siempre.
    pub fn from_value(v: &Value) -> Self {
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        FormatPrefs {
            region: text(TEXTS[0]),
            time_pattern: text(TEXTS[1]),
            date_pattern: text(TEXTS[2]),
            picks: SPECS.each_ref().map(|(key, options)| {
                let name = v.get(*key).and_then(Value::as_str);
                options.iter().position(|(n, _)| Some(*n) == name).unwrap_or(0) as u8
            }),
        }
    }

    /// Una región con forma de nombre de Windows y unos patrones que no
    /// crecen sin fin ni llevan saltos de línea.
    pub fn sanitized(mut self) -> Self {
        let name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if self.region.len() > REGION_MAX || !self.region.chars().all(name) {
            self.region.clear();
        }
        for p in [&mut self.time_pattern, &mut self.date_pattern] {
            if p.chars().count() > PATTERN_KEPT || p.contains(char::is_control) {
                *p = p.chars().filter(|c| !c.is_control()).take(PATTERN_KEPT).collect();
            }
        }
        self
    }
}

impl Serialize for FormatPrefs {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(TEXTS.len() + SPECS.len()))?;
        for (k, v) in TEXTS.iter().zip([&self.region, &self.time_pattern, &self.date_pattern]) {
            m.serialize_entry(k, v)?;
        }
        for (i, (key, options)) in self.picks.iter().zip(&SPECS) {
            m.serialize_entry(key, options[*i as usize].0)?;
        }
        m.end()
    }
}

/// Lo que dicen las opciones de `p`, en su orden.
#[inline(never)]
pub fn labels(p: Pick) -> Vec<&'static str> {
    SPECS[p as usize]
        .1
        .iter()
        .map(|(_, w)| match w {
            Same(s) => s,
            Say(t) => t.get(),
        })
        .collect()
}

/// Qué le pasa al patrón de la hora o de la fecha, si está en uso.
pub fn problem(s: &Settings, kind: Kind) -> Option<Problem> {
    let (used, text) = match kind {
        Kind::Time => (s.time_format == TimeFormat::Custom, &s.formats.time_pattern),
        Kind::Date => (s.date_format == DateFormat::Custom, &s.formats.date_pattern),
    };
    used.then(|| check(text, kind).1).flatten()
}

/// Lo que cambian los formatos de Windows estos ajustes (D173, D195).
#[inline(never)]
pub fn overrides(s: &Settings) -> Overrides {
    use crate::locale::Measure;
    let f = &s.formats;
    let own_time = s.time_format == TimeFormat::Custom;
    let own_date = s.date_format == DateFormat::Custom;
    let one = |p: Pick, i: usize| f.chosen(p).map(|n| n == i);
    Overrides {
        region: f.region.clone(),
        h24: match s.time_format {
            TimeFormat::System | TimeFormat::Custom => None,
            TimeFormat::H24 => Some(true),
            TimeFormat::H12 => Some(false),
        },
        time_pattern: own_time.then(|| check(&f.time_pattern, Kind::Time).0).flatten(),
        // Con un patrón propio, aunque no valga, las filas de su grupo no
        // cuentan: salen atenuadas.
        hour_zero: one(Pick::HourZero, 0).filter(|_| !own_time),
        am_pm: f.chosen(Pick::AmPm).map(|i| [["AM", "PM"], ["am", "pm"], ["a. m.", "p. m."]][i]),
        date_pattern: own_date.then(|| check(&f.date_pattern, Kind::Date).0).flatten(),
        style: if own_date {
            DateStyle::default()
        } else {
            DateStyle {
                order: f.chosen(Pick::DateOrder).map(|i| ["dMy", "Mdy", "yMd"][i]),
                separator: f.chosen(Pick::DateSeparator).map(|i| ["/", "-", ".", " "][i]),
                named: one(Pick::DateMonth, 0),
                long_year: one(Pick::DateYear, 0),
            }
        },
        calendar: f.chosen(Pick::Calendar).map(|i| CALENDARS[i]),
        // En la lista, "Ninguno" va donde estaría el gregoriano.
        second_calendar: f.chosen(Pick::SecondCalendar).map(|i| CALENDARS[i]),
        first_day: match s.first_weekday {
            FirstWeekday::System => None,
            FirstWeekday::Sunday => Some(0),
            FirstWeekday::Monday => Some(1),
            FirstWeekday::Tuesday => Some(2),
            FirstWeekday::Wednesday => Some(3),
            FirstWeekday::Thursday => Some(4),
            FirstWeekday::Friday => Some(5),
            FirstWeekday::Saturday => Some(6),
        },
        workdays: Some(s.workdays & 0x7F).filter(|w| *w != 0),
        week_number: [WeekNumber::None, WeekNumber::Iso, WeekNumber::Us][f.get(Pick::WeekNumber)],
        decimal: f.chosen(Pick::Decimal).map(|i| [",", "."][i]),
        thousands: f.chosen(Pick::Thousands).map(|i| [".", ",", "\u{a0}", "’"][i]),
        grouping: f.chosen(Pick::Grouping).map(|i| [(3, 3), (3, 2), (0, 0)][i]),
        digits: f.chosen(Pick::Digits).map(|i| {
            [
                DigitSet::Latin,
                DigitSet::ArabicIndic,
                DigitSet::Persian,
                DigitSet::Devanagari,
                DigitSet::Bengali,
                DigitSet::Thai,
            ][i]
        }),
        percent: f
            .chosen(Pick::Percent)
            .map(|i| [Percent::Space, Percent::Tight, Percent::Before, Percent::BeforeSpace][i]),
        measure: match s.units {
            Units::System => None,
            Units::Metric => Some(Measure::Metric),
            Units::Us => Some(Measure::Us),
            Units::Imperial => Some(Measure::Imperial),
            Units::Cups => Some(Measure::Cups),
        },
        file_size: [FileSize::Windows, FileSize::Decimal, FileSize::Binary][f.get(Pick::FileSize)],
        durations: [Durations::Words, Durations::Clock, Durations::Letter][f.get(Pick::Durations)],
    }
}

/// Las claves de `settings.json` que cambian un preajuste y la región: las que
/// repone "Deshacer".
#[cfg(test)]
pub const KEYS: [&str; 6] = ["formats", "time_format", "date_format", "first_weekday", "workdays", "units"];

/// "Como Windows", o como la región `region` si se da una: todas las filas de
/// formato vuelven a lo de siempre. Los patrones escritos se guardan, y la
/// forma de la fecha del notch cerrado (Completa, Corta…) no viene de Windows:
/// se queda, salvo "Personalizado".
#[inline(never)]
pub fn follow(s: &mut Settings, region: &str) {
    s.formats = FormatPrefs {
        region: region.to_string(),
        time_pattern: std::mem::take(&mut s.formats.time_pattern),
        date_pattern: std::mem::take(&mut s.formats.date_pattern),
        ..Default::default()
    };
    s.time_format = TimeFormat::System;
    if s.date_format == DateFormat::Custom {
        s.date_format = DateFormat::Full;
    }
    s.first_weekday = FirstWeekday::System;
    s.workdays = 0;
    s.units = Units::System;
}

/// ISO 8601: `2026-12-22`, 24 h con dos cifras, la semana desde el lunes y con
/// su número, punto decimal, el calendario gregoriano y las cifras 0-9 (con
/// los de Tailandia o Irán el año sería otro). Lo demás se queda.
#[inline(never)]
pub fn iso(s: &mut Settings) {
    s.time_format = TimeFormat::H24;
    s.date_format = DateFormat::Custom;
    s.formats.date_pattern = "yyyy-MM-dd".to_string();
    s.first_weekday = FirstWeekday::Monday;
    s.formats.set(Pick::HourZero, 1);
    s.formats.set(Pick::WeekNumber, 1);
    s.formats.set(Pick::Decimal, 2);
    s.formats.set(Pick::Calendar, 1);
    s.formats.set(Pick::Digits, 1);
}

/// La primera de las claves de un "Deshacer" de [`set_all`]: no es ninguna de
/// `settings.json`, solo dice de quién es.
const ALL_FORMATS: &str = "formats.all";

/// Pone todos los formatos de golpe, los de `region` (vacía, la de Windows) o
/// los ISO 8601, y devuelve con qué deshacerlo; `None` si no cambia nada.
/// `last` es el "Deshacer" a la vista: si es de otra región y nadie ha tocado
/// los formatos después, se sigue volviendo a lo de antes de ella. Con el
/// teclado, cada flecha y cada letra eligen una, y si no se perdería lo que
/// hubiera a medida.
#[inline(never)]
pub fn set_all(
    s: &mut Settings,
    region: Option<&str>,
    last: Option<&(Settings, Vec<&'static str>)>,
) -> Option<(Settings, Vec<&'static str>)> {
    let now = s.clone();
    match region {
        Some(r) => follow(s, r),
        None => iso(s),
    }
    let step = changed_keys(&now, s);
    if step.is_empty() {
        return None;
    }
    let (before, mut keys) = match last {
        Some((before, keys)) if keys.first() == Some(&ALL_FORMATS) && follows(&now) => (before.clone(), keys.clone()),
        _ => (now, vec![ALL_FORMATS]),
    };
    for k in step {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    Some((before, keys))
}

/// Si ya está todo como lo deja [`follow`] con la región de ahora.
pub fn follows(s: &Settings) -> bool {
    s.formats.picks.iter().all(|i| *i == 0)
        && s.time_format == TimeFormat::System
        && s.date_format != DateFormat::Custom
        && s.first_weekday == FirstWeekday::System
        && s.workdays == 0
        && s.units == Units::System
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datetime::Date;
    use crate::locale::Formats;

    const ALL: [Pick; 16] = [
        Pick::HourZero,
        Pick::AmPm,
        Pick::DateOrder,
        Pick::DateSeparator,
        Pick::DateMonth,
        Pick::DateYear,
        Pick::Calendar,
        Pick::SecondCalendar,
        Pick::WeekNumber,
        Pick::Decimal,
        Pick::Thousands,
        Pick::Grouping,
        Pick::Digits,
        Pick::Percent,
        Pick::FileSize,
        Pick::Durations,
    ];

    fn read(text: &str) -> FormatPrefs {
        FormatPrefs::from_value(&serde_json::from_str(text).unwrap()).sanitized()
    }

    #[test]
    fn every_choice_round_trips_and_changes_something() {
        let usual = Settings::default();
        assert_eq!(overrides(&usual), Overrides::default(), "de serie no cambia nada");
        for (n, p) in ALL.into_iter().enumerate() {
            assert_eq!(p as usize, n, "el orden es el de la tabla");
            let options = labels(p).len();
            let mut seen = vec![overrides(&usual)];
            for i in 1..options {
                let mut s = usual.clone();
                s.formats.set(p, i);
                let text = serde_json::to_string(&s.formats).unwrap();
                assert_eq!(read(&text), s.formats, "{text}");
                let o = overrides(&s);
                assert!(!seen.contains(&o), "{p:?} {i}: dice algo y hace otra cosa");
                seen.push(o);
            }
            let mut f = FormatPrefs::default();
            f.set(p, options);
            assert_eq!(f, FormatPrefs::default(), "{p:?}: una opción que no está");
        }
    }

    #[test]
    fn a_hostile_file_reads_like_windows() {
        for text in [
            "7",
            "[]",
            "null",
            r#"{"digits":7,"calendar":["Hebrew"],"percent":"Nope","region":5,"time_pattern":{}}"#,
            r#"{"region":"../../x","date_order":"dMy"}"#,
            r#"{"region":"es ES"}"#,
        ] {
            assert_eq!(read(text), FormatPrefs::default(), "{text}");
        }
        let long = serde_json::json!({
            "region": "a".repeat(200),
            "time_pattern": "H".repeat(5_000),
            "date_pattern": format!("d\n{}", "ñ".repeat(5_000)),
        });
        let f = FormatPrefs::from_value(&long).sanitized();
        assert!(f.region.is_empty());
        assert_eq!(f.time_pattern.chars().count(), PATTERN_KEPT);
        assert_eq!(f.date_pattern.chars().count(), PATTERN_KEPT);
        assert!(!f.date_pattern.contains('\n'));
    }

    #[test]
    fn a_pattern_counts_only_with_custom_and_only_if_it_works() {
        let mut s = Settings::default();
        s.formats.time_pattern = "HH.mm".into();
        s.formats.date_pattern = "d de MMMM".into();
        s.formats.set(Pick::HourZero, 2);
        s.formats.set(Pick::DateOrder, 1);
        let o = overrides(&s);
        assert_eq!((o.time_pattern, o.date_pattern, o.hour_zero), (None, None, Some(false)));
        assert_eq!((problem(&s, Kind::Time), problem(&s, Kind::Date)), (None, None));
        s.time_format = TimeFormat::Custom;
        s.date_format = DateFormat::Custom;
        let o = overrides(&s);
        assert_eq!(o.time_pattern.as_deref(), Some("HH.mm"));
        assert_eq!((o.date_pattern, o.hour_zero, o.style), (None, None, DateStyle::default()));
        assert_eq!((problem(&s, Kind::Time), problem(&s, Kind::Date)), (None, Some(Problem::Invalid)));
        s.formats.date_pattern.clear();
        assert_eq!(problem(&s, Kind::Date), Some(Problem::Empty));
    }

    #[test]
    fn iso_and_following_windows() {
        let mut s = Settings::default();
        iso(&mut s);
        let f = Formats::es_es().with_overrides(&overrides(&s));
        let day = Date {
            year: 2026,
            month: 12,
            day: 22,
        };
        assert_eq!(f.short_date_of(day), "2026-12-22");
        assert_eq!(f.short_time_of(545), "09:05");
        assert_eq!(f.decimal(12345.6, 1), "12,345.6");
        assert_eq!((f.first_day, f.week_number_of(day.add_days(-1))), (1, Some(52)));
        // Con un Windows en otro calendario y otras cifras, también: es el
        // año gregoriano, en 0-9.
        let mut thai = Formats::en_us();
        thai.calendar = crate::locale::Calendar::Thai;
        thai.digits = DigitSet::Thai.chars();
        let mut thai = thai.with_overrides(&overrides(&s));
        thai.ask_other(day, &mut |_| {
            Some(crate::locale::OtherDay {
                year: 2569,
                month: 12,
                day: 22,
                ..Default::default()
            })
        });
        assert_eq!(
            (thai.short_date_of(day), thai.short_time_of(545)),
            ("2026-12-22".into(), "09:05".into())
        );
        assert!(!follows(&s));
        let mut back = s.clone();
        follow(&mut back, "");
        assert!(follows(&back));
        assert_eq!(overrides(&back), Overrides::default());
        assert_eq!(back.formats.date_pattern, "yyyy-MM-dd", "lo escrito no se pierde");
        // La forma de la fecha del notch no es de Windows: se queda.
        s.date_format = DateFormat::Short;
        follow(&mut s, "ja-JP");
        assert_eq!((s.date_format, s.formats.region.as_str()), (DateFormat::Short, "ja-JP"));
        assert!(follows(&s));
        // `KEYS` cubre todo lo que tocan.
        let mut t = Settings::default();
        t.workdays = 0x85;
        t.units = Units::Cups;
        iso(&mut t);
        let (a, b) = (crate::settings_edit::json(&Settings::default()), crate::settings_edit::json(&t));
        for (k, v) in b.as_object().unwrap() {
            assert!(a[k] == *v || KEYS.contains(&k.as_str()), "{k}");
        }
    }

    #[test]
    fn walking_the_regions_undoes_to_before_the_first() {
        use crate::settings_edit::undo;
        let mut own = Settings::default();
        own.formats.set(Pick::Decimal, 1);
        own.formats.set(Pick::DateOrder, 3);
        own.formats.set(Pick::Calendar, 5);
        own.time_format = TimeFormat::H12;
        own.units = Units::Cups;
        // Dos flechas en la lista de regiones, o dos letras.
        let mut s = own.clone();
        let one = set_all(&mut s, Some("ja-JP"), None).unwrap();
        let two = set_all(&mut s, Some("ko-KR"), Some(&one)).unwrap();
        assert_eq!((s.formats.region.as_str(), follows(&s)), ("ko-KR", true));
        let mut back = s.clone();
        back.scale = 1.4;
        undo(&mut back, &two.0, &two.1);
        assert_eq!(back, Settings { scale: 1.4, ..own.clone() });
        assert!(two.1.iter().all(|k| KEYS.iter().any(|own| k.starts_with(own))), "{:?}", two.1);
        // La misma no cambia nada: el aviso que había sigue valiendo.
        assert!(set_all(&mut s, Some("ko-KR"), Some(&two)).is_none());
        // Con algo a medida después, se vuelve a eso y no a lo de antes.
        s.formats.set(Pick::Percent, 2);
        let touched = s.clone();
        let three = set_all(&mut s, Some("fr-FR"), Some(&two)).unwrap();
        undo(&mut s, &three.0, &three.1);
        assert_eq!(s, touched);
        // El "Deshacer" de otra cosa no cuenta.
        let mut s = Settings::default();
        let other = (own, vec!["units"]);
        let four = set_all(&mut s, Some("fr-FR"), Some(&other)).unwrap();
        assert_eq!(four.0, Settings::default());
    }

    #[test]
    fn follows_is_what_follow_leaves() {
        let left = |s: &Settings| {
            let mut t = s.clone();
            follow(&mut t, &s.formats.region);
            t == *s
        };
        let mut all = vec![Settings::default()];
        let mut with = |f: &dyn Fn(&mut Settings)| {
            let mut s = Settings::default();
            s.formats.region = "ja-JP".into();
            f(&mut s);
            all.push(s);
        };
        for p in ALL {
            with(&|s| s.formats.set(p, 1));
        }
        with(&|_| {});
        with(&|s| s.formats.time_pattern = "HH".into());
        with(&|s| s.time_format = TimeFormat::H24);
        with(&|s| s.date_format = DateFormat::Short);
        with(&|s| s.date_format = DateFormat::Custom);
        with(&|s| s.first_weekday = FirstWeekday::Friday);
        with(&|s| s.workdays = 0b11);
        with(&|s| s.units = Units::Cups);
        for s in &all {
            assert_eq!(follows(s), left(s), "{s:?}");
        }
        assert_eq!(all.iter().filter(|s| follows(s)).count(), 4);
    }
}
