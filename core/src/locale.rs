//! Los formatos del mundo (internacionalización, fase 2; D173): fechas,
//! horas, números, porcentajes, semana, unidades y orden alfabético.
//!
//! Windows los dice y `core` los aplica. La app lee NLS y rellena [`Nls`]
//! con los nombres del locale de D147 (el del usuario si habla el idioma de la
//! interfaz; si no, el de serie de ese idioma) y todo lo demás de la región
//! (D247); [`Formats::from_system`] lo convierte en
//! lo que formatea y [`Formats::with_overrides`] pisa, campo a campo, lo que
//! el usuario fijó en Configuración ("Sistema" no pisa nada). La app lo deja
//! puesto con [`install`] y `core` formatea siempre con [`current`]: lo
//! instalado si es del idioma activo y, si no, un fijo por idioma
//! ([`Formats::es_es`], [`Formats::en_us`], [`Formats::fr_fr`]), que es lo que
//! ven los tests. [`scoped`] cambia los formatos solo en el hilo de un test.

use crate::datetime::{days_from_civil, Date, LocalDateTime};
use crate::i18n::{self, Lang};
use crate::patterns::{
    hour_digits, in_words, order_of, pieces, separator_of, shorten, strip_weekday, tidy, with_seconds, DateStyle, Piece,
};
use crate::settings::DateFormat;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

/// Lo que Windows dice de un locale y de la región del usuario, tal cual
/// (lo rellena la app desde `GetLocaleInfoEx`, `GetCalendarInfoEx` y
/// `GetUserDefaultGeoName`). Días con el domingo primero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nls {
    /// El nombre del locale (`"es-ES"`).
    pub locale: String,
    /// La región donde vive el usuario, ISO 3166 (`"ES"`): decide el fin de
    /// semana. Vacía, la del locale.
    pub region: String,
    /// El locale de la configuración regional del usuario (`"es-ES"`), del
    /// que salen fechas, horas, números, medidas, semana y calendario aunque
    /// la interfaz hable otro idioma; vacío, el mismo que `locale`.
    pub user_locale: String,
    pub days: [String; 7],
    pub days_short: [String; 7],
    /// Los más cortos (`"L"`, `"Mo"`): las cabeceras del calendario.
    pub days_min: [String; 7],
    pub months: [String; 12],
    /// Los meses junto a un día ("de octubre" en ruso o polaco cambia de
    /// forma); igual que `months` donde no hay genitivo.
    pub months_genitive: [String; 12],
    pub months_short: [String; 12],
    /// Patrones de la región (`LOCALE_SSHORTDATE`, `SLONGDATE`, `SMONTHDAY`,
    /// `SYEARMONTH`, `SSHORTTIME`); los que llevan palabras, en el idioma de
    /// los nombres ([`in_words`]).
    pub short_date: String,
    pub long_date: String,
    pub month_day: String,
    pub year_month: String,
    pub short_time: String,
    pub am: String,
    pub pm: String,
    /// `LOCALE_IFIRSTDAYOFWEEK`: 0 = lunes … 6 = domingo.
    pub first_day: u32,
    pub decimal: String,
    pub thousands: String,
    /// `LOCALE_SGROUPING`: `"3;0"`, `"3;2;0"` (a la india), `"0;0"`.
    pub grouping: String,
    /// `LOCALE_SNATIVEDIGITS`: los diez dígitos del locale.
    pub native_digits: String,
    /// `LOCALE_IDIGITSUBSTITUTION`: 0 según el contexto, 1 nunca, 2 siempre.
    pub digit_substitution: u32,
    /// `LOCALE_IPOSITIVEPERCENT`: 0 `"50 %"`, 1 `"50%"`, 2 `"%50"`, 3 `"% 50"`.
    pub positive_percent: u32,
    /// `LOCALE_IMEASURE`: 0 métrico, 1 EE. UU.
    pub measure: u32,
    /// `LOCALE_ICALENDARTYPE` (`CAL_GREGORIAN` = 1…).
    pub calendar: u32,
}

/// Cómo se escribe un porcentaje.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Percent {
    /// `"50 %"`.
    Space,
    /// `"50%"`.
    Tight,
    /// `"%50"`.
    Before,
    /// `"% 50"`.
    BeforeSpace,
}

impl Percent {
    fn from_nls(n: u32) -> Percent {
        match n {
            0 => Percent::Space,
            2 => Percent::Before,
            3 => Percent::BeforeSpace,
            _ => Percent::Tight,
        }
    }
}

/// El sistema de medida del agua.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    /// ml y L.
    #[default]
    Metric,
    /// Onzas líquidas de EE. UU.
    Us,
    /// Onzas líquidas imperiales.
    Imperial,
    /// Tazas de 240 ml, las de las etiquetas de alimentos.
    Cups,
}

/// El número de semana del planificador.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeekNumber {
    #[default]
    None,
    /// ISO 8601: la semana es del año de su jueves.
    Iso,
    /// EE. UU.: la 1 es la del 1 de enero.
    Us,
}

/// Cómo se escribe el tamaño de un archivo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileSize {
    /// 1 MB = 1024 KB, como el Explorador.
    #[default]
    Windows,
    /// 1 MB = 1000 KB.
    Decimal,
    /// 1 MiB = 1024 KiB.
    Binary,
}

/// Cómo se escriben unos minutos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Durations {
    /// "25 min".
    #[default]
    Words,
    /// "0:25".
    Clock,
    /// "25m".
    Letter,
}

/// Un juego de dígitos que se puede elegir (plan de Configuración, 6.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigitSet {
    Latin,
    ArabicIndic,
    Persian,
    Devanagari,
    Bengali,
    Thai,
}

impl DigitSet {
    /// Sus diez dígitos; `None` para los latinos.
    pub fn chars(self) -> Option<[char; 10]> {
        let zero = match self {
            DigitSet::Latin => return None,
            DigitSet::ArabicIndic => 0x0660,
            DigitSet::Persian => 0x06F0,
            DigitSet::Devanagari => 0x0966,
            DigitSet::Bengali => 0x09E6,
            DigitSet::Thai => 0x0E50,
        };
        Some(std::array::from_fn(|i| char::from_u32(zero + i as u32).unwrap_or('0')))
    }
}

/// Los calendarios que sabe Windows (plan maestro, decisión 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calendar {
    Gregorian,
    Hijri,
    UmAlQura,
    Persian,
    Hebrew,
    Thai,
    Japanese,
    Korean,
    Taiwan,
}

impl Calendar {
    /// El de `LOCALE_ICALENDARTYPE` (los gregorianos de cada idioma son el
    /// mismo calendario).
    pub fn from_nls(cal_type: u32) -> Calendar {
        match cal_type {
            3 => Calendar::Japanese,
            4 => Calendar::Taiwan,
            5 => Calendar::Korean,
            6 => Calendar::Hijri,
            7 => Calendar::Thai,
            8 => Calendar::Hebrew,
            22 => Calendar::Persian,
            23 => Calendar::UmAlQura,
            _ => Calendar::Gregorian,
        }
    }

    /// El identificador de `Windows.Globalization.CalendarIdentifiers`.
    pub fn winrt_id(self) -> &'static str {
        match self {
            Calendar::Gregorian => "GregorianCalendar",
            Calendar::Hijri => "HijriCalendar",
            Calendar::UmAlQura => "UmAlQuraCalendar",
            Calendar::Persian => "PersianCalendar",
            Calendar::Hebrew => "HebrewCalendar",
            Calendar::Thai => "ThaiCalendar",
            Calendar::Japanese => "JapaneseCalendar",
            Calendar::Korean => "KoreanCalendar",
            Calendar::Taiwan => "TaiwanCalendar",
        }
    }

    /// Si sus años se cuentan por eras y sin ella no dicen nada ("8" es 2026).
    fn needs_era(self) -> bool {
        matches!(self, Calendar::Japanese | Calendar::Taiwan)
    }
}

/// Un día en un calendario que no es el gregoriano, como lo da Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OtherDay {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub month_name: String,
    pub month_short: String,
    pub era: String,
}

/// Lo que se escribe de un día, en el calendario que sea.
struct Parts<'a> {
    weekday: usize,
    year: i32,
    month: u8,
    day: u8,
    /// El mes: su nombre, en genitivo y abreviado.
    names: [&'a str; 3],
    /// La era que va delante del año; vacía, ninguna.
    era: &'a str,
}

/// Lo que el usuario fija a mano en Idioma y región; `None` (o el valor de
/// serie) es "Como Windows".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overrides {
    /// La región elegida (`"ja-JP"`), de la que lee la app en vez de la de
    /// Windows; vacía, la de Windows.
    pub region: String,
    /// 24 h (`true`) o 12 h.
    pub h24: Option<bool>,
    /// Un patrón de hora escrito a mano (`"HH:mm"`), ya comprobado
    /// (`patterns::check`); gana a `h24` y a `hour_zero`.
    pub time_pattern: Option<String>,
    /// La hora con dos cifras siempre (`"09:05"`) o no.
    pub hour_zero: Option<bool>,
    /// Las palabras de AM y PM.
    pub am_pm: Option<[&'static str; 2]>,
    /// Un patrón de fecha escrito a mano (`"yyyy-MM-dd"`), ya comprobado:
    /// sustituye a todas las fechas.
    pub date_pattern: Option<String>,
    /// El orden, el separador, el mes y el año de las fechas de Windows.
    pub style: DateStyle,
    /// El calendario de la fecha de hoy.
    pub calendar: Option<Calendar>,
    /// El que se escribe junto al gregoriano; `Gregorian`, ninguno.
    pub second_calendar: Option<Calendar>,
    /// 0 = domingo … 6 = sábado.
    pub first_day: Option<u8>,
    /// Máscara de los laborables: bit `d` = día `d` (0 = domingo).
    pub workdays: Option<u8>,
    pub week_number: WeekNumber,
    pub decimal: Option<&'static str>,
    pub thousands: Option<&'static str>,
    pub grouping: Option<(u8, u8)>,
    pub digits: Option<DigitSet>,
    pub percent: Option<Percent>,
    pub measure: Option<Measure>,
    pub file_size: FileSize,
    pub durations: Durations,
}

/// Con lo que formatea `core`.
#[derive(Clone, Debug, PartialEq)]
pub struct Formats {
    /// El idioma de la interfaz para el que se hizo.
    pub lang: Lang,
    pub locale: String,
    pub days: [String; 7],
    pub days_short: [String; 7],
    pub days_min: [String; 7],
    pub months: [String; 12],
    pub months_genitive: [String; 12],
    pub months_short: [String; 12],
    pub short_date: String,
    pub long_date: String,
    pub month_day: String,
    pub year_month: String,
    /// La fecha corta del notch cerrado, con el día de la semana.
    pub weekday_short: String,
    /// La hora sin segundos y con ellos.
    pub short_time: String,
    pub long_time: String,
    pub am: String,
    pub pm: String,
    /// El patrón de fecha que fijó el usuario, si fijó uno.
    pub date_pattern: Option<String>,
    /// 0 = domingo … 6 = sábado (como `Date::weekday`).
    pub first_day: u8,
    /// Bit `d` = el día `d` es laborable.
    pub workdays: u8,
    pub decimal: String,
    pub thousands: String,
    /// Tamaño del primer grupo de cifras y de los siguientes (0, sin más).
    pub grouping: (u8, u8),
    /// Cuántas cifras tiene que haber por encima del primer grupo para
    /// agruparlas (CLDR: 2 en español, "1500" y "15.000").
    pub min_grouping: u8,
    /// Los dígitos propios; `None`, los latinos.
    pub digits: Option<[char; 10]>,
    pub percent: Percent,
    pub measure: Measure,
    pub week_number: WeekNumber,
    pub file_size: FileSize,
    pub durations: Durations,
    /// El calendario de la fecha de hoy: el elegido o el de Windows.
    pub calendar: Calendar,
    /// El que se escribe junto al gregoriano de Tareas: el elegido o, si no,
    /// el primero que no sea el gregoriano entre el de hoy y el de Windows.
    pub second_calendar: Option<Calendar>,
    /// El día para el que se pidieron las fechas en `calendar` y en
    /// `second_calendar`, y lo que dio Windows (lo pone la app al instalar los
    /// formatos y al cambiar el día); `None` dentro si no hacía falta o no
    /// supo: no se vuelve a pedir hasta el día siguiente.
    pub other: Option<(Date, [Option<OtherDay>; 2])>,
}

/// Los días de fin de semana de una región (CLDR `weekData`), como máscara
/// (bit 0 = domingo).
pub fn weekend(region: &str) -> u8 {
    const FRI_SAT: &[&str] = &["BH", "DZ", "EG", "IL", "IQ", "JO", "KW", "LY", "OM", "QA", "SA", "SD", "SY", "YE"];
    let r = region.to_ascii_uppercase();
    let has = |list: &[&str]| list.contains(&r.as_str());
    if has(FRI_SAT) {
        0b110_0000
    } else if has(&["AF"]) {
        // Jueves y viernes.
        0b011_0000
    } else if has(&["IR"]) {
        0b010_0000
    } else if has(&["IN", "UG"]) {
        0b000_0001
    } else {
        0b100_0001
    }
}

/// La región de un nombre de locale (`"es-ES"` → `"ES"`, `"sr-Latn-RS"` →
/// `"RS"`); vacía si no lleva.
fn region_of(locale: &str) -> &str {
    locale
        .split(['-', '_'])
        .skip(1)
        .find(|p| (p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic())) || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())))
        .unwrap_or("")
}

/// Los idiomas con agrupación mínima de 2 en CLDR.
fn min_grouping_of(locale: &str) -> u8 {
    let lower = locale.to_ascii_lowercase();
    let primary = lower.split(['-', '_']).next().unwrap_or("");
    if primary == "es" || primary == "pl" || lower.starts_with("pt-pt") {
        2
    } else {
        1
    }
}

/// `"3;0"` → (3, 3); `"3;2;0"` → (3, 2); `"3"` → (3, 0); `"0;0"` → (0, 0).
fn parse_grouping(s: &str) -> (u8, u8) {
    let parts: Vec<u8> = s.split(';').filter_map(|p| p.trim().parse().ok()).collect();
    match parts.as_slice() {
        [] | [0, ..] => (0, 0),
        [a] => (*a, 0),
        [a, 0] => (*a, *a),
        [a, b, 0, ..] => (*a, *b),
        [a, b, ..] => (*a, *b),
    }
}

fn digits_of(native: &str, substitution: u32) -> Option<[char; 10]> {
    let chars: Vec<char> = native.chars().collect();
    (substitution == 2 && chars.len() == 10 && chars[0] != '0').then(|| std::array::from_fn(|i| chars[i]))
}

/// Si `s` empieza por una letra de las que se escriben de derecha a izquierda.
fn rtl(s: &str) -> bool {
    s.starts_with(|c: char| ('\u{590}'..='\u{8ff}').contains(&c))
}

impl Formats {
    /// Lo que dice Windows, para la interfaz en `lang`.
    // Sin copiarlo en quien lo llama: la app se compila para velocidad y
    // lo desenrollaría (D173).
    #[inline(never)]
    pub fn from_system(nls: Nls, lang: Lang) -> Formats {
        // Lo que se calcula antes de mover las cadenas de `nls`.
        let user = if nls.user_locale.is_empty() {
            &nls.locale
        } else {
            &nls.user_locale
        };
        let region = if nls.region.is_empty() { region_of(user) } else { &nls.region };
        let workdays = 0x7F & !weekend(region);
        let grouping = parse_grouping(&nls.grouping);
        let min_grouping = min_grouping_of(user);
        let digits = digits_of(&nls.native_digits, nls.digit_substitution);
        let calendar = Calendar::from_nls(nls.calendar);
        let weekday_short = DateStyle {
            order: order_of(&nls.month_day),
            ..DateStyle::default()
        }
        .apply("ddd d MMM", "/");
        Formats {
            lang,
            locale: nls.locale,
            days: nls.days,
            days_short: nls.days_short,
            days_min: nls.days_min,
            months: nls.months,
            months_genitive: nls.months_genitive,
            months_short: nls.months_short,
            short_date: nls.short_date,
            long_date: nls.long_date,
            month_day: nls.month_day,
            year_month: nls.year_month,
            weekday_short,
            long_time: with_seconds(&nls.short_time, true),
            short_time: with_seconds(&nls.short_time, false),
            am: nls.am,
            pm: nls.pm,
            date_pattern: None,
            // NLS cuenta desde el lunes; aquí, desde el domingo.
            first_day: ((nls.first_day.min(6) + 1) % 7) as u8,
            workdays,
            decimal: nls.decimal,
            thousands: nls.thousands,
            grouping,
            min_grouping,
            digits,
            percent: Percent::from_nls(nls.positive_percent),
            measure: if nls.measure == 1 { Measure::Us } else { Measure::Metric },
            week_number: WeekNumber::None,
            file_size: FileSize::Windows,
            durations: Durations::Words,
            calendar,
            second_calendar: Some(calendar).filter(|c| *c != Calendar::Gregorian),
            other: None,
        }
    }

    /// Lo de Windows con lo que fijó el usuario encima.
    // Sin copiarlo en quien lo llama: la app se compila para velocidad y
    // lo desenrollaría (D173).
    #[inline(never)]
    pub fn with_overrides(mut self, o: &Overrides) -> Formats {
        let time = match (&o.time_pattern, o.h24) {
            (Some(p), _) => p.clone(),
            (None, h24) => {
                let p = match h24 {
                    Some(true) => "HH:mm",
                    Some(false) => "h:mm tt",
                    None => &self.short_time,
                };
                o.hour_zero.map_or_else(|| p.to_string(), |zero| hour_digits(p, zero))
            }
        };
        self.long_time = with_seconds(&time, true);
        self.short_time = with_seconds(&time, false);
        if let Some([am, pm]) = o.am_pm {
            (self.am, self.pm) = (am.to_string(), pm.to_string());
        }
        if o.date_pattern.is_some() {
            self.date_pattern = o.date_pattern.clone();
        }
        if o.style != DateStyle::default() {
            let sep = separator_of(&self.short_date);
            for p in [
                &mut self.short_date,
                &mut self.long_date,
                &mut self.month_day,
                &mut self.weekday_short,
            ] {
                *p = o.style.apply(p, &sep);
            }
        }
        if let Some(d) = o.first_day {
            self.first_day = d % 7;
        }
        // Ningún día laborable no es una semana: se queda la de Windows.
        if let Some(w) = o.workdays.map(|w| w & 0x7F).filter(|w| *w != 0) {
            self.workdays = w;
        }
        self.week_number = o.week_number;
        self.file_size = o.file_size;
        self.durations = o.durations;
        if let Some(m) = o.measure {
            self.measure = m;
        }
        if let Some(d) = o.digits {
            self.digits = d.chars();
        }
        if let Some(s) = o.decimal {
            self.decimal = s.to_string();
        }
        if let Some(s) = o.thousands {
            self.thousands = s.to_string();
        }
        // "1.234.5" no se sabría leer: el de miles cede.
        if self.thousands == self.decimal {
            self.thousands = if self.decimal == "." { "," } else { "." }.to_string();
        }
        if let Some(g) = o.grouping {
            (self.grouping, self.min_grouping) = (g, 1);
        }
        if let Some(p) = o.percent {
            self.percent = p;
        }
        let windows = self.calendar;
        self.calendar = o.calendar.unwrap_or(windows);
        let other = |c: &Calendar| *c != Calendar::Gregorian;
        self.second_calendar = match o.second_calendar {
            Some(c) => Some(c).filter(other),
            None => [self.calendar, windows].into_iter().find(other),
        };
        self.other = None;
        self
    }

    /// Los formatos de siempre de Notchi en español: los tests que había
    /// los esperan así (sin el punto que pone Windows a las abreviaturas).
    pub fn es_es() -> Formats {
        Formats::from_system(fixture_es(), Lang::ES)
    }

    /// Los formatos de siempre de Notchi en inglés. No son los del en-US de
    /// Windows (domingo, 12 h y onzas, que prueban los tests de
    /// `from_system`): son los que enseñaba Notchi hasta la fase 2 (lunes,
    /// 24 h en Tareas y métrico), para que los tests que había no cambien.
    pub fn en_us() -> Formats {
        Formats::from_system(fixture_en(), Lang::EN)
    }

    /// El francés de la fase 1 de internacionalización.
    pub fn fr_fr() -> Formats {
        let lang = Lang::from_tag("fr-FR").unwrap_or(Lang::EN);
        Formats::from_system(fixture_fr(), lang)
    }

    /// El fijo que toca a `lang` mientras la app no instale los de Windows.
    pub fn fallback(lang: Lang) -> Formats {
        let primary = lang.tag().split('-').next().unwrap_or("");
        let mut f = match primary {
            "es" => Formats::es_es(),
            "fr" => Formats::fr_fr(),
            _ => Formats::en_us(),
        };
        f.lang = lang;
        #[cfg(any(test, feature = "pseudo"))]
        if let Some(p) = lang.as_pseudo() {
            for s in f.days.iter_mut().chain(&mut f.months).chain(&mut f.months_genitive) {
                *s = crate::pseudo::write(p, s);
            }
            let short = f.days_short.iter_mut().chain(&mut f.days_min).chain(&mut f.months_short);
            for s in short.chain([&mut f.am, &mut f.pm]) {
                *s = crate::pseudo::short(p, s);
            }
        }
        f
    }

    // --------------------------------------------------------- números

    /// Los dígitos de `s` con los del locale.
    pub fn digits(&self, s: &str) -> String {
        match self.digits {
            None => s.to_string(),
            Some(d) => s
                .chars()
                .map(|c| c.to_digit(10).filter(|_| c.is_ascii_digit()).map_or(c, |n| d[n as usize]))
                .collect(),
        }
    }

    /// Un entero con los separadores de miles del locale.
    #[inline(never)]
    pub fn int(&self, n: u64) -> String {
        self.digits(&self.group(&n.to_string()))
    }

    /// Agrupa las cifras de un entero escrito en ASCII.
    fn group(&self, int: &str) -> String {
        let (first, then) = self.grouping;
        let n = int.len();
        if first == 0 || self.thousands.is_empty() || n < first as usize + self.min_grouping as usize {
            return int.to_string();
        }
        // Los cortes, de derecha a izquierda.
        let mut cuts = Vec::new();
        let mut at = n - first as usize;
        cuts.push(at);
        if then > 0 {
            while at > then as usize {
                at -= then as usize;
                cuts.push(at);
            }
        }
        let mut s = String::with_capacity(n + cuts.len() * self.thousands.len());
        for (i, c) in int.chars().enumerate() {
            if i > 0 && cuts.contains(&i) {
                s.push_str(&self.thousands);
            }
            s.push(c);
        }
        s
    }

    /// Un número con `decimals` decimales: `"1,5"`.
    pub fn decimal(&self, value: f64, decimals: usize) -> String {
        let s = format!("{value:.decimals$}");
        let (sign, s) = s.strip_prefix('-').map_or(("", s.as_str()), |r| ("-", r));
        let (int, frac) = s.split_once('.').unwrap_or((s, ""));
        let mut out = format!("{sign}{}", self.group(int));
        if !frac.is_empty() {
            out.push_str(&self.decimal);
            out.push_str(frac);
        }
        self.digits(&out)
    }

    /// Un porcentaje: `"50 %"`, `"50%"`, `"%50"`.
    pub fn percent(&self, n: i64) -> String {
        let n = self.digits(&n.to_string());
        // Donde los miles se separan con un espacio que no se parte (francés),
        // el del porcentaje tampoco se parte.
        let gap = if self.thousands.contains(['\u{a0}', '\u{202f}']) {
            '\u{a0}'
        } else {
            ' '
        };
        match self.percent {
            Percent::Space => format!("{n}{gap}%"),
            Percent::Tight => format!("{n}%"),
            Percent::Before => format!("%{n}"),
            Percent::BeforeSpace => format!("%{gap}{n}"),
        }
    }

    // --------------------------------------------------------- fechas

    fn num(&self, n: i64, width: usize) -> String {
        self.digits(&format!("{n:0width$}"))
    }

    /// `date` con un patrón de Windows (`"ddd d MMM yyyy"`). El mes con
    /// nombre completo va en genitivo si el patrón lleva el día en número.
    pub fn date(&self, pattern: &str, date: Date) -> String {
        let m = (date.month.clamp(1, 12) - 1) as usize;
        self.write(
            pattern,
            &Parts {
                weekday: date.weekday() as usize % 7,
                year: date.year,
                month: date.month,
                day: date.day,
                names: [&self.months[m], &self.months_genitive[m], &self.months_short[m]],
                era: "",
            },
        )
    }

    /// `date` en `cal`, con lo que dio Windows para ese día.
    fn other_date(&self, pattern: &str, date: Date, cal: Calendar, o: &OtherDay) -> String {
        self.write(
            pattern,
            &Parts {
                weekday: date.weekday() as usize % 7,
                year: o.year,
                month: o.month,
                day: o.day,
                names: [&o.month_name, &o.month_name, &o.month_short],
                era: if cal.needs_era() { &o.era } else { "" },
            },
        )
    }

    /// Lo que dio Windows para `date` en el calendario de hoy (0) o en el
    /// segundo (1).
    fn other_day(&self, i: usize, date: Date) -> Option<&OtherDay> {
        self.other.as_ref().filter(|(d, _)| *d == date).and_then(|(_, o)| o[i].as_ref())
    }

    /// La fecha de hoy en el calendario elegido (el notch cerrado y la
    /// cabecera); la gregoriana si Windows no dio otra.
    #[inline(never)]
    pub fn today(&self, pattern: &str, date: Date) -> String {
        match self.other_day(0, date) {
            Some(o) => self.other_date(pattern, date, self.calendar, o),
            None => self.date(pattern, date),
        }
    }

    /// La fecha del notch cerrado (D126, D128): "martes, 3 de noviembre",
    /// "mar 3 nov", "3 de noviembre", en números o con el patrón propio.
    #[inline(never)]
    pub fn closed_date(&self, date: Date, format: DateFormat) -> String {
        let full;
        let pattern = match (format, &self.date_pattern) {
            (DateFormat::Custom, Some(p)) => p,
            (DateFormat::Full | DateFormat::Custom, _) => {
                full = format!("dddd, {}", self.month_day);
                &full
            }
            (DateFormat::Short, _) => &self.weekday_short,
            (DateFormat::DayMonth, _) => &self.month_day,
            (DateFormat::Numeric, _) => &self.short_date,
        };
        self.today(pattern, date)
    }

    /// El día y el mes en números ("22/12"), para donde no cabe más.
    pub fn closed_day(&self, date: Date) -> String {
        self.today(&crate::patterns::without_year(&self.short_date), date)
    }

    /// La fecha de la cabecera: la del patrón propio o la corta.
    pub fn short_date_of(&self, date: Date) -> String {
        self.today(self.date_pattern.as_ref().unwrap_or(&self.short_date), date)
    }

    /// Todo lo elegido en una línea, para Configuración: "martes, 22 de
    /// diciembre de 2026 · 18:55 · 12.345,6 · 50 %".
    #[inline(never)]
    pub fn sample(&self, now: &LocalDateTime) -> String {
        let day = Date::of(now);
        let mut parts = vec![
            self.today(self.date_pattern.as_ref().unwrap_or(&self.long_date), day),
            self.clock(now, false),
            self.decimal(12_345.6, 1),
            self.percent(50),
        ];
        // El segundo puede ser el mismo: no se repite.
        if self.second_calendar != Some(self.calendar) {
            parts.extend(self.second_date_of(day));
        }
        parts.join(" · ")
    }

    fn write(&self, pattern: &str, d: &Parts) -> String {
        let p = pieces(pattern);
        let has = |f: &dyn Fn(char, usize) -> bool| p.iter().any(|x| matches!(x, Piece::Field(c, n) if f(*c, *n)));
        let genitive = has(&|c, n| c == 'd' && n <= 2);
        let era_written = has(&|c, _| c == 'g');
        let year = d.year as i64;
        let mut s = String::new();
        for x in &p {
            let (c, n) = match x {
                Piece::Field(c, n) => (*c, *n),
                Piece::Lit(t, _) => {
                    s.push_str(t);
                    continue;
                }
            };
            match (c, n) {
                ('d', 1 | 2) => s.push_str(&self.num(d.day as i64, n)),
                ('d', 3) => s.push_str(&self.days_short[d.weekday]),
                ('d', _) => s.push_str(&self.days[d.weekday]),
                ('M', 1 | 2) => s.push_str(&self.num(d.month as i64, n)),
                ('M', _) => {
                    let name = d.names[if n == 3 { 2 } else { usize::from(genitive) }];
                    s.push_str(name);
                    // Un mes que Windows da en hebreo o en árabe, en un idioma
                    // que se escribe al revés: sin la marca, el año se le pone
                    // delante.
                    if rtl(name) && !rtl(&self.days[0]) {
                        s.push('\u{200e}');
                    }
                }
                ('y', _) => {
                    if !era_written && !d.era.is_empty() {
                        s.push_str(d.era);
                        // "Reiwa 8", pero "令和8".
                        if d.era.is_ascii() {
                            s.push(' ');
                        }
                    }
                    // Un año de era va entero: el 115 de Taiwán no es "15".
                    if n <= 2 && !d.era.is_empty() {
                        s.push_str(&self.num(year, n));
                    } else if n <= 2 {
                        s.push_str(&self.num(year % 100, n));
                    } else {
                        s.push_str(&self.num(year, 1));
                    }
                }
                // La era: el gregoriano no la escribe.
                ('g', _) => s.push_str(d.era),
                _ => s.extend(std::iter::repeat_n(c, n)),
            }
        }
        tidy(s)
    }

    /// Una hora (`hour` 0–23) con un patrón de Windows (`"H:mm"`, `"h:mm tt"`).
    pub fn time(&self, pattern: &str, hour: u8, minute: u8) -> String {
        self.time_at(pattern, hour, minute, 0)
    }

    /// La hora de `t`, con segundos o sin ellos (el reloj del notch).
    pub fn clock(&self, t: &LocalDateTime, seconds: bool) -> String {
        let pattern = if seconds { &self.long_time } else { &self.short_time };
        self.time_at(pattern, t.hour, t.minute, t.second)
    }

    #[inline(never)]
    fn time_at(&self, pattern: &str, hour: u8, minute: u8, second: u8) -> String {
        let h12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        let ampm = || {
            // Las 24 son las 12 de la noche.
            let morning = hour % 24 < 12;
            let w = if morning { &self.am } else { &self.pm };
            if w.trim().is_empty() {
                // Hay regiones sin palabras de AM y PM: entonces, las nuestras.
                if morning {
                    crate::t!("AM").to_string()
                } else {
                    crate::t!("PM").to_string()
                }
            } else {
                w.clone()
            }
        };
        let mut s = String::new();
        for x in &pieces(pattern) {
            match x {
                Piece::Field('h', 1) => s.push_str(&self.num(h12 as i64, 1)),
                Piece::Field('h', _) => s.push_str(&self.num(h12 as i64, 2)),
                Piece::Field('H', 1) => s.push_str(&self.num(hour as i64, 1)),
                Piece::Field('H', _) => s.push_str(&self.num(hour as i64, 2)),
                Piece::Field('m', 1) => s.push_str(&self.num(minute as i64, 1)),
                Piece::Field('m', _) => s.push_str(&self.num(minute as i64, 2)),
                Piece::Field('s', n) => s.push_str(&self.num(second as i64, (*n).min(2))),
                Piece::Field('t', 1) => s.extend(ampm().chars().next()),
                Piece::Field('t', _) => s.push_str(&ampm()),
                Piece::Field(c, n) => s.extend(std::iter::repeat_n(*c, *n)),
                Piece::Lit(t, _) => s.push_str(t),
            }
        }
        tidy(s)
    }

    /// La hora corta de un minuto del día (`545` → `"09:05"`).
    pub fn short_time_of(&self, minute_of_day: u16) -> String {
        self.time(&self.short_time, (minute_of_day / 60 % 24) as u8, (minute_of_day % 60) as u8)
    }

    /// Una hora en punto, de 0 a 24 (los horarios de Configuración): `"09:00"`,
    /// `"9:00 AM"`. El final del día es `"24:00"`, o las 12 de la noche.
    pub fn hour(&self, hour: u32) -> String {
        self.time(&self.short_time, hour.min(24) as u8, 0)
    }

    /// La hora `hour` en el eje de un gráfico: `"18"`, `"6 PM"`.
    pub fn axis_hour(&self, hour: u32) -> String {
        let p = pieces(&self.short_time);
        let at = |c: char| p.iter().position(|x| matches!(x, Piece::Field(f, _) if *f == c));
        let pattern = match (at('h'), at('t')) {
            (Some(h), Some(t)) if t < h => "tt h",
            (Some(_), _) => "h tt",
            _ => "H",
        };
        self.time(pattern, hour.min(24) as u8, 0)
    }

    /// El patrón de día y mes abreviado: `"d MMM"`, `"MMM d"`, `"M月d日"`.
    pub fn day_month(&self) -> String {
        self.date_pattern.clone().unwrap_or_else(|| shorten(&self.month_day))
    }

    /// Lo mismo con el año: `"d MMM yyyy"`, `"MMM d, yyyy"`.
    pub fn day_month_year(&self) -> String {
        self.date_pattern
            .clone()
            .unwrap_or_else(|| shorten(&strip_weekday(&self.long_date)))
    }

    /// Con el día de la semana abreviado: detrás si la fecha larga de Windows
    /// lo lleva detrás (coreano); si no, delante, con coma solo si la fecha
    /// empieza por el mes (`"ddd, MMM d"`, `"ddd d MMM"`).
    pub fn weekday_day_month(&self, with_year: bool) -> String {
        let base = if with_year { self.day_month_year() } else { self.day_month() };
        let weekday = |x: &Piece| matches!(x, Piece::Field('d', n) if *n >= 3);
        if self.date_pattern.is_some() {
            // Un patrón propio puede llevarlo ya.
            if pieces(&base).iter().any(weekday) {
                return base;
            }
            return format!("ddd {base}");
        }
        let long = pieces(&self.long_date);
        let weekday_at = long.iter().position(weekday);
        let other_field_before = weekday_at.is_some_and(|i| long[..i].iter().any(|x| matches!(x, Piece::Field(..))));
        if other_field_before {
            format!("{base} ddd")
        } else if matches!(pieces(&base).first(), Some(Piece::Field('M', 3))) {
            format!("ddd, {base}")
        } else {
            format!("ddd {base}")
        }
    }

    /// La primera letra en mayúscula (la i con punto en turco y azerí).
    pub fn capitalized(&self, s: &str) -> String {
        let mut chars = s.chars();
        let Some(c) = chars.next() else {
            return String::new();
        };
        let lower = self.locale.to_ascii_lowercase();
        let dotted = c == 'i' && (lower.starts_with("tr") || lower.starts_with("az"));
        if dotted {
            std::iter::once('İ').chain(chars).collect()
        } else {
            c.to_uppercase().chain(chars).collect()
        }
    }

    /// Si `weekday` (0 = domingo) es laborable.
    #[cfg(test)]
    pub fn is_workday(&self, weekday: u8) -> bool {
        self.workdays >> (weekday % 7) & 1 == 1
    }

    /// Los siete días desde el primero de la semana (0 = domingo).
    pub fn week_order(&self) -> [u8; 7] {
        std::array::from_fn(|i| ((self.first_day as usize + i) % 7) as u8)
    }

    /// El número de la semana que empieza el día `first` (una fila del
    /// planificador): lo da su jueves (ISO) o su último día (EE. UU., donde la
    /// 1 es la del 1 de enero).
    #[inline(never)] // D178: el bucle de las filas lo copiaba seis veces
    pub fn week_number_of(&self, first: Date) -> Option<u8> {
        let decides = match self.week_number {
            WeekNumber::None => return None,
            WeekNumber::Iso => (4 + 7 - first.weekday()) % 7,
            WeekNumber::Us => 6,
        };
        let day = first.add_days(decides as i64);
        Some(((day.days() - days_from_civil(day.year, 1, 1)) / 7 + 1) as u8)
    }

    /// La fecha de `date` en el segundo calendario, si se calculó para él.
    pub fn second_date_of(&self, date: Date) -> Option<String> {
        Some(self.second_date(date, self.other_day(1, date)?))
    }

    /// `date` entera en el segundo calendario, con lo que dio Windows de él.
    #[inline(never)]
    pub fn second_date(&self, date: Date, o: &OtherDay) -> String {
        self.other_date("d MMMM yyyy", date, self.second_calendar.unwrap_or(Calendar::Gregorian), o)
    }

    /// Pide con `ask` la fecha de `today` en el calendario de hoy y en el
    /// segundo, si son otros. Se recuerda el día aunque falle: no se reintenta
    /// hasta mañana.
    #[inline(never)]
    pub fn ask_other(&mut self, today: Date, ask: &mut dyn FnMut(Calendar) -> Option<OtherDay>) {
        let first = Some(self.calendar).filter(|c| *c != Calendar::Gregorian);
        let one = first.and_then(&mut *ask);
        let two = if self.second_calendar == first {
            one.clone()
        } else {
            self.second_calendar.and_then(ask)
        };
        self.other = Some((today, [one, two]));
    }

    /// Si hay que pedir a Windows la fecha de `today` en otro calendario: hay
    /// uno y aún no se pidió para ese día (haya salido bien o no), para no
    /// rehacer los formatos cada minuto en reposo cuando Windows falla.
    pub fn other_due(&self, today: Date) -> bool {
        let any = self.calendar != Calendar::Gregorian || self.second_calendar.is_some();
        any && self.other.as_ref().is_none_or(|(d, _)| *d != today)
    }
}

/// Los fijos, en texto, tal como los daría NLS: la primera línea, el locale
/// y la región; luego un campo por línea en el orden de [`FIXTURE_FIELDS`]
/// (los días desde el lunes, como cuenta NLS), y las listas con `|`. Se leen
/// con [`Nls::gather`], como lo de Windows: ocupa en el exe mucho menos que
/// un `Nls` escrito a mano (D173).
const FIXTURE_ES: &str = "es-ES|ES
lunes|martes|mi\u{e9}rcoles|jueves|viernes|s\u{e1}bado|domingo
lun|mar|mi\u{e9}|jue|vie|s\u{e1}b|dom
L|M|X|J|V|S|D
enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre
ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic
dd/MM/yyyy\ndddd, d' de 'MMMM' de 'yyyy\nd' de 'MMMM\nMMMM' de 'yyyy\nHH:mm\na. m.\np. m.
0\n,\n.\n3;0\n0123456789\n1\n0\n0\n1";

const FIXTURE_EN: &str = "en-US|US
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday
Mon|Tue|Wed|Thu|Fri|Sat|Sun
M|T|W|T|F|S|S
January|February|March|April|May|June|July|August|September|October|November|December
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec
M/d/yyyy\ndddd, MMMM d, yyyy\nMMMM d\nMMMM yyyy\nHH:mm\nAM\nPM
0\n.\n,\n3;0\n0123456789\n1\n1\n0\n1";

const FIXTURE_FR: &str = "fr-FR|FR
lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche
lun.|mar.|mer.|jeu.|ven.|sam.|dim.
L|M|M|J|V|S|D
janvier|f\u{e9}vrier|mars|avril|mai|juin|juillet|ao\u{fb}t|septembre|octobre|novembre|d\u{e9}cembre
janv.|f\u{e9}vr.|mars|avr.|mai|juin|juil.|ao\u{fb}t|sept.|oct.|nov.|d\u{e9}c.
dd/MM/yyyy\ndddd d MMMM yyyy\nd MMMM\nMMMM yyyy\nHH:mm\nAM\nPM
0\n,\n\u{202F}\n3;0\n0123456789\n1\n0\n0\n1";

/// Los `LOCALE_…` de cada línea de un fijo (el primero y cuántos seguidos).
const FIXTURE_FIELDS: [(u32, u32); 21] = [
    (LOCALE_SDAYNAME1, 7),
    (LOCALE_SABBREVDAYNAME1, 7),
    (LOCALE_SSHORTESTDAYNAME1, 7),
    (LOCALE_SMONTHNAME1, 12),
    (LOCALE_SABBREVMONTHNAME1, 12),
    (LOCALE_SSHORTDATE, 1),
    (LOCALE_SLONGDATE, 1),
    (LOCALE_SMONTHDAY, 1),
    (LOCALE_SYEARMONTH, 1),
    (LOCALE_SSHORTTIME, 1),
    (LOCALE_S1159, 1),
    (LOCALE_S2359, 1),
    (LOCALE_IFIRSTDAYOFWEEK, 1),
    (LOCALE_SDECIMAL, 1),
    (LOCALE_STHOUSAND, 1),
    (LOCALE_SGROUPING, 1),
    (LOCALE_SNATIVEDIGITS, 1),
    (LOCALE_IDIGITSUBSTITUTION, 1),
    (LOCALE_IPOSITIVEPERCENT, 1),
    (LOCALE_IMEASURE, 1),
    (LOCALE_ICALENDARTYPE, 1),
];

/// Un fijo como si fuera NLS (gregoriano y sin genitivo).
struct Fixture(&'static str);

impl NlsSource for Fixture {
    fn locale(&mut self, lctype: u32) -> String {
        let found = FIXTURE_FIELDS
            .iter()
            .zip(self.0.lines())
            .find(|((first, n), _)| (*first..first + n).contains(&lctype))
            .and_then(|((first, _), line)| line.split('|').nth((lctype - first) as usize));
        found.unwrap_or("").to_string()
    }

    fn gregorian(&mut self, _caltype: u32) -> String {
        String::new()
    }

    fn regional(&mut self, lctype: u32) -> String {
        self.locale(lctype)
    }
}

fn fixture(text: &'static str) -> Nls {
    let (head, rest) = text.split_once('\n').unwrap_or((text, ""));
    let (locale, region) = head.split_once('|').unwrap_or((head, ""));
    Nls::gather(locale.to_string(), String::new(), region.to_string(), &mut Fixture(rest))
}

fn fixture_es() -> Nls {
    fixture(FIXTURE_ES)
}

fn fixture_en() -> Nls {
    fixture(FIXTURE_EN)
}

fn fixture_fr() -> Nls {
    fixture(FIXTURE_FR)
}

/// Rellena `out` con lo que da `f` para cada posición.
fn fill(out: &mut [String], f: &mut dyn FnMut(usize) -> String) {
    for (i, s) in out.iter_mut().enumerate() {
        *s = f(i);
    }
}

/// De dónde lee la app lo que dice Windows: `GetLocaleInfoEx` del locale y
/// `GetCalendarInfoEx` de su calendario gregoriano. [`Nls::gather`] decide
/// qué pedir; así ese código vive en `core`, compilado para tamaño.
pub trait NlsSource {
    /// `GetLocaleInfoEx` con `lctype`; vacío si falla.
    fn locale(&mut self, lctype: u32) -> String;
    /// `GetCalendarInfoEx` del calendario gregoriano con `caltype`; vacío si
    /// no lo tiene.
    fn gregorian(&mut self, caltype: u32) -> String;
    /// `GetLocaleInfoEx` de la región con `lctype`: la configuración regional
    /// del usuario (`LOCALE_NAME_USER_DEFAULT`) o la que eligió en Notchi.
    /// Fechas, horas, números, dígitos, porcentaje, medidas, semana y
    /// calendario la siguen aunque la interfaz hable otro idioma (D247).
    fn regional(&mut self, lctype: u32) -> String;
    /// `GetCalendarInfoEx` del calendario gregoriano de la región.
    fn regional_gregorian(&mut self, _caltype: u32) -> String {
        String::new()
    }
}

// Los `LOCALE_…` y `CAL_…` de NLS (winnls.h) que lee `gather`.
const LOCALE_SDAYNAME1: u32 = 42;
const LOCALE_SABBREVDAYNAME1: u32 = 49;
const LOCALE_SSHORTESTDAYNAME1: u32 = 96;
const LOCALE_SMONTHNAME1: u32 = 56;
const LOCALE_SABBREVMONTHNAME1: u32 = 68;
const LOCALE_SSHORTDATE: u32 = 31;
const LOCALE_SLONGDATE: u32 = 32;
const LOCALE_SMONTHDAY: u32 = 120;
const LOCALE_SYEARMONTH: u32 = 4102;
const LOCALE_SSHORTTIME: u32 = 121;
const LOCALE_S1159: u32 = 40;
const LOCALE_S2359: u32 = 41;
const LOCALE_IFIRSTDAYOFWEEK: u32 = 4108;
const LOCALE_SDECIMAL: u32 = 14;
const LOCALE_STHOUSAND: u32 = 15;
const LOCALE_SGROUPING: u32 = 16;
const LOCALE_SNATIVEDIGITS: u32 = 19;
const LOCALE_IDIGITSUBSTITUTION: u32 = 4116;
const LOCALE_IPOSITIVEPERCENT: u32 = 117;
const LOCALE_IMEASURE: u32 = 13;
const LOCALE_ICALENDARTYPE: u32 = 4105;
const CAL_SDAYNAME1: u32 = 7;
const CAL_SABBREVDAYNAME1: u32 = 14;
const CAL_SSHORTESTDAYNAME1: u32 = 49;
const CAL_SMONTHNAME1: u32 = 21;
const CAL_SABBREVMONTHNAME1: u32 = 34;
const CAL_SSHORTDATE: u32 = 5;
const CAL_SLONGDATE: u32 = 6;
const CAL_SMONTHDAY: u32 = 56;
const CAL_SYEARMONTH: u32 = 47;
const CAL_RETURN_GENITIVE_NAMES: u32 = 0x1000_0000;

impl Nls {
    /// Lo que dice Windows del locale `locale` (los nombres, en el idioma de
    /// la interfaz) y de la región, `user_locale` y `region` (los patrones de
    /// fecha y hora, AM/PM, números, dígitos, porcentaje, medidas, primer día
    /// y calendario), leído de `src`. Con un calendario de Windows que no es el gregoriano,
    /// los nombres y los patrones de fecha se leen del gregoriano (`LOCALE_S…`
    /// darían los suyos, y `core` cuenta en gregoriano); con el gregoriano,
    /// de `LOCALE_S…`, que llevan lo que el usuario cambió en Windows.
    // Sin copiarlo en quien lo llama: la app se compila para velocidad y
    // lo desenrollaría (D173).
    #[inline(never)]
    pub fn gather(locale: String, user_locale: String, region: String, src: &mut dyn NlsSource) -> Nls {
        let number = |src: &mut dyn NlsSource, lc: u32| -> u32 { src.regional(lc).trim().parse().unwrap_or(0) };
        let calendar = number(src, LOCALE_ICALENDARTYPE);
        let gregorian = matches!(calendar, 0..=2 | 9..=12);
        let text = |src: &mut dyn NlsSource, lc: u32, cal: u32| -> String {
            if !gregorian {
                let s = src.gregorian(cal);
                if !s.is_empty() {
                    return s;
                }
            }
            src.locale(lc)
        };
        let mut nls = Nls {
            locale,
            user_locale,
            region,
            calendar,
            ..Nls::default()
        };
        // NLS cuenta los días desde el lunes (1) hasta el domingo (7).
        for (out, lc, cal) in [
            (&mut nls.days, LOCALE_SDAYNAME1, CAL_SDAYNAME1),
            (&mut nls.days_short, LOCALE_SABBREVDAYNAME1, CAL_SABBREVDAYNAME1),
            (&mut nls.days_min, LOCALE_SSHORTESTDAYNAME1, CAL_SSHORTESTDAYNAME1),
        ] {
            fill(out, &mut |i| {
                let k = ((i + 6) % 7) as u32;
                text(src, lc + k, cal + k)
            });
        }
        for (out, lc, cal) in [
            (&mut nls.months, LOCALE_SMONTHNAME1, CAL_SMONTHNAME1),
            (&mut nls.months_short, LOCALE_SABBREVMONTHNAME1, CAL_SABBREVMONTHNAME1),
        ] {
            fill(out, &mut |i| text(src, lc + i as u32, cal + i as u32));
        }
        let plain = &nls.months;
        fill(&mut nls.months_genitive, &mut |i| {
            let g = src.gregorian((CAL_SMONTHNAME1 + i as u32) | CAL_RETURN_GENITIVE_NAMES);
            if g.is_empty() {
                plain[i].clone()
            } else {
                g
            }
        });
        // Las fechas con palabras de una región que habla otro idioma se
        // escriben como en el de los nombres, en el orden de ella (D247).
        let primary = |tag: &str| tag.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        let foreign = !nls.user_locale.is_empty() && primary(&nls.user_locale) != primary(&nls.locale);
        let mut short = String::new();
        for (out, lc, cal) in [
            (&mut nls.short_date, LOCALE_SSHORTDATE, CAL_SSHORTDATE),
            (&mut nls.long_date, LOCALE_SLONGDATE, CAL_SLONGDATE),
            (&mut nls.month_day, LOCALE_SMONTHDAY, CAL_SMONTHDAY),
            (&mut nls.year_month, LOCALE_SYEARMONTH, CAL_SYEARMONTH),
        ] {
            *out = if gregorian { src.regional(lc) } else { src.regional_gregorian(cal) };
            if out.is_empty() {
                *out = src.regional(lc);
            }
            if foreign && lc != LOCALE_SSHORTDATE {
                *out = in_words(&text(src, lc, cal), out, &separator_of(&short));
            }
            if lc == LOCALE_SSHORTDATE {
                short = out.clone();
            }
        }
        nls.short_time = src.regional(LOCALE_SSHORTTIME);
        // AM y PM, de la región si los escribe; si su hora es de 24, los de
        // la interfaz, para quien elija 12 h.
        let own = pieces(&nls.short_time).iter().any(|x| matches!(x, Piece::Field('t', _)));
        let mut word = |lc: u32| if own { src.regional(lc) } else { src.locale(lc) };
        nls.am = word(LOCALE_S1159);
        nls.pm = word(LOCALE_S2359);
        nls.first_day = number(src, LOCALE_IFIRSTDAYOFWEEK);
        nls.decimal = src.regional(LOCALE_SDECIMAL);
        nls.thousands = src.regional(LOCALE_STHOUSAND);
        nls.grouping = src.regional(LOCALE_SGROUPING);
        nls.native_digits = src.regional(LOCALE_SNATIVEDIGITS);
        nls.digit_substitution = number(src, LOCALE_IDIGITSUBSTITUTION);
        nls.positive_percent = number(src, LOCALE_IPOSITIVEPERCENT);
        nls.measure = number(src, LOCALE_IMEASURE);
        nls
    }
}

// ------------------------------------------------------- los de ahora

static INSTALLED: Mutex<Option<Arc<Formats>>> = Mutex::new(None);

thread_local! {
    /// Los de un hilo en concreto, solo para los tests ([`scoped`]).
    static OVERRIDE: Cell<Option<Arc<Formats>>> = const { Cell::new(None) };
    /// El fijo del idioma activo, hecho una vez por idioma.
    static FALLBACK: RefCell<Option<Arc<Formats>>> = const { RefCell::new(None) };
}

/// Los formatos con los que se escribe ahora.
pub fn current() -> Arc<Formats> {
    if let Some(f) = OVERRIDE.take() {
        OVERRIDE.set(Some(f.clone()));
        return f;
    }
    let lang = i18n::lang();
    let installed = INSTALLED.lock().ok().and_then(|g| g.clone());
    if let Some(f) = installed.filter(|f| f.lang == lang) {
        return f;
    }
    FALLBACK.with(|c| {
        let mut c = c.borrow_mut();
        match c.as_ref() {
            Some(f) if f.lang == lang => f.clone(),
            _ => {
                let f = Arc::new(Formats::fallback(lang));
                *c = Some(f.clone());
                f
            }
        }
    })
}

/// Deja `f` como los formatos de todo el proceso.
pub fn install(f: Formats) {
    if let Ok(mut g) = INSTALLED.lock() {
        *g = Some(Arc::new(f));
    }
}

/// Mientras vive, los formatos de este hilo son `f` (solo tests).
pub fn scoped(f: Formats) -> Scoped {
    Scoped::new(&OVERRIDE, Arc::new(f))
}

/// Devuelve el hilo a sus formatos de antes al soltarse.
pub type Scoped = crate::scoped::Scoped<Arc<Formats>>;

// ------------------------------------------------------------- orden

static COLLATOR: OnceLock<fn(&str, &str) -> Ordering> = OnceLock::new();

/// La app pone el comparador de Windows (`CompareStringEx`, con las reglas
/// del idioma y los números como números).
pub fn set_collator(f: fn(&str, &str) -> Ordering) {
    let _ = COLLATOR.set(f);
}

/// El orden alfabético de dos nombres; sin el de Windows, sin mayúsculas.
pub fn compare(a: &str, b: &str) -> Ordering {
    match COLLATOR.get() {
        Some(f) => f(a, b),
        None => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings<const N: usize>(list: [&str; N]) -> [String; N] {
        list.map(str::to_string)
    }

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    /// El en-US de Windows de verdad.
    fn us() -> Nls {
        Nls {
            days_min: strings(["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]),
            short_time: "h:mm tt".into(),
            first_day: 6,
            measure: 1,
            ..fixture_en()
        }
    }

    fn ja() -> Nls {
        let months: [String; 12] = std::array::from_fn(|i| format!("{}月", i + 1));
        Nls {
            locale: "ja-JP".into(),
            user_locale: String::new(),
            region: "JP".into(),
            days: strings(["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"]),
            days_short: strings(["日", "月", "火", "水", "木", "金", "土"]),
            days_min: strings(["日", "月", "火", "水", "木", "金", "土"]),
            months_genitive: months.clone(),
            months_short: months.clone(),
            months,
            short_date: "yyyy/MM/dd".into(),
            long_date: "yyyy'年'M'月'd'日'".into(),
            month_day: "M月d日".into(),
            year_month: "yyyy年M月".into(),
            short_time: "H:mm".into(),
            am: "午前".into(),
            pm: "午後".into(),
            first_day: 6,
            decimal: ".".into(),
            thousands: ",".into(),
            grouping: "3;0".into(),
            native_digits: "0123456789".into(),
            digit_substitution: 1,
            positive_percent: 1,
            measure: 0,
            calendar: 1,
        }
    }

    #[test]
    fn date_patterns_follow_windows_pictures() {
        let f = Formats::es_es();
        let t = d(2026, 10, 3);
        assert_eq!(f.date("dddd, d' de 'MMMM' de 'yyyy", t), "sábado, 3 de octubre de 2026");
        assert_eq!(f.date("dd/MM/yy", t), "03/10/26");
        assert_eq!(f.date("ddd d MMM", t), "sáb 3 oct");
        assert_eq!(f.date("'It''s' d", t), "It's 3");
        assert_eq!(f.date("yyyy-MM-dd", t), "2026-10-03");
    }

    #[test]
    fn the_full_month_goes_in_genitive_next_to_a_day() {
        let mut nls = fixture_es();
        nls.months[9] = "октябрь".into();
        nls.months_genitive[9] = "октября".into();
        let f = Formats::from_system(nls.clone(), Lang::ES);
        assert_eq!(f.date("d MMMM", d(2026, 10, 3)), "3 октября");
        assert_eq!(f.date("MMMM yyyy", d(2026, 10, 3)), "октябрь 2026");
    }

    #[test]
    fn time_patterns_follow_windows_pictures() {
        let es = Formats::es_es();
        assert_eq!(es.short_time_of(545), "09:05");
        assert_eq!(es.time("H:mm", 9, 5), "9:05");
        let us = Formats::from_system(us(), Lang::EN);
        assert_eq!(us.short_time_of(545), "9:05 AM");
        assert_eq!(us.short_time_of(0), "12:00 AM");
        assert_eq!(us.short_time_of(23 * 60 + 45), "11:45 PM");
        let mut none = us.clone();
        none.am.clear();
        assert_eq!(none.time("h:mm tt", 13, 0), "1:00 PM", "sin palabras de AM y PM, las nuestras");
    }

    #[test]
    fn short_patterns_come_from_the_windows_ones() {
        let cases = [
            // (locale, month_day, long_date, corto, con año, con día de la semana)
            (
                "es-ES",
                "d' de 'MMMM",
                "dddd, d' de 'MMMM' de 'yyyy",
                "d MMM",
                "d MMM yyyy",
                "ddd d MMM",
            ),
            ("en-US", "MMMM d", "dddd, MMMM d, yyyy", "MMM d", "MMM d, yyyy", "ddd, MMM d"),
            ("de-DE", "d. MMMM", "dddd, d. MMMM yyyy", "d. MMM", "d. MMM yyyy", "ddd d. MMM"),
            ("fr-FR", "d MMMM", "dddd d MMMM yyyy", "d MMM", "d MMM yyyy", "ddd d MMM"),
            (
                "pt-BR",
                "d 'de' MMMM",
                "dddd, d 'de' MMMM 'de' yyyy",
                "d MMM",
                "d MMM yyyy",
                "ddd d MMM",
            ),
            ("ru-RU", "d MMMM", "d MMMM yyyy 'г.'", "d MMM", "d MMM yyyy", "ddd d MMM"),
            ("hu-HU", "MMMM d.", "yyyy. MMMM d., dddd", "MMM d.", "yyyy. MMM d.", "MMM d. ddd"),
            (
                "ja-JP",
                "M月d日",
                "yyyy'年'M'月'd'日'",
                "M月d日",
                "yyyy'年'M'月'd'日'",
                "ddd M月d日",
            ),
            (
                "ko-KR",
                "MMMM d일",
                "yyyy'년' M'월' d'일' dddd",
                "MMM d일",
                "yyyy'년' M'월' d'일'",
                "MMM d일 ddd",
            ),
        ];
        for (loc, md, long, short, year, wd) in cases {
            let nls = Nls {
                locale: loc.into(),
                month_day: md.into(),
                long_date: long.into(),
                ..fixture_en()
            };
            let f = Formats::from_system(nls.clone(), Lang::EN);
            assert_eq!(f.day_month(), short, "{loc}");
            assert_eq!(f.day_month_year(), year, "{loc}");
            assert_eq!(f.weekday_day_month(false), wd, "{loc}");
        }
    }

    #[test]
    fn numbers_use_the_separators_grouping_and_digits() {
        let es = Formats::es_es();
        assert_eq!(es.decimal(1.5, 1), "1,5");
        assert_eq!(es.int(1500), "1500", "en español, 4 cifras sin punto");
        assert_eq!(es.int(15000), "15.000");
        assert_eq!(es.percent(50), "50 %");
        let en = Formats::en_us();
        assert_eq!(en.int(1500), "1,500");
        assert_eq!(en.decimal(-1234.25, 2), "-1,234.25");
        assert_eq!(en.percent(50), "50%");
        let india = Formats::from_system(
            Nls {
                grouping: "3;2;0".into(),
                ..fixture_en()
            },
            Lang::EN,
        );
        assert_eq!(india.int(1_234_567), "12,34,567");
        let ar = Formats::from_system(
            Nls {
                native_digits: "٠١٢٣٤٥٦٧٨٩".into(),
                digit_substitution: 2,
                positive_percent: 2,
                ..fixture_en()
            },
            Lang::EN,
        );
        assert_eq!(ar.percent(50), "%٥٠");
        assert_eq!(ar.int(2026), "٢,٠٢٦");
        // Con sustitución "según el contexto" (0), los dígitos se quedan.
        let ctx = Formats::from_system(
            Nls {
                native_digits: "٠١٢٣٤٥٦٧٨٩".into(),
                digit_substitution: 0,
                ..fixture_en()
            },
            Lang::EN,
        );
        assert_eq!(ctx.int(7), "7");
        assert_eq!(parse_grouping("0;0"), (0, 0));
        assert_eq!(parse_grouping("3"), (3, 0));
        assert_eq!(
            Formats::from_system(
                Nls {
                    grouping: "3".into(),
                    ..fixture_en()
                },
                Lang::EN
            )
            .int(1_234_567),
            "1234,567"
        );
    }

    #[test]
    fn the_week_follows_windows_and_the_region() {
        let us = Formats::from_system(us(), Lang::EN);
        assert_eq!(us.first_day, 0, "domingo");
        assert_eq!(us.week_order(), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(Formats::es_es().week_order(), [1, 2, 3, 4, 5, 6, 0]);
        assert!(us.is_workday(1) && us.is_workday(5) && !us.is_workday(6) && !us.is_workday(0));
        let sa = Formats::from_system(
            Nls {
                region: "SA".into(),
                ..fixture_en()
            },
            Lang::EN,
        );
        assert!(sa.is_workday(0) && sa.is_workday(4), "domingo a jueves");
        assert!(!sa.is_workday(5) && !sa.is_workday(6));
        // Sin región propia, la del locale.
        let il = Formats::from_system(
            Nls {
                locale: "he-IL".into(),
                region: String::new(),
                ..fixture_en()
            },
            Lang::EN,
        );
        assert!(!il.is_workday(6) && il.is_workday(0));
        assert_eq!(weekend("in"), 0b000_0001);
        assert_eq!(weekend("IR"), 0b010_0000);
        assert_eq!(weekend("AF"), 0b011_0000);
        assert_eq!(region_of("sr-Latn-RS"), "RS");
        assert_eq!(region_of("es-419"), "419");
        assert_eq!(region_of("ja"), "");
    }

    #[test]
    fn overrides_win_value_by_value() {
        let o = Overrides {
            date_pattern: Some("yyyy-MM-dd".into()),
            digits: Some(DigitSet::Persian),
            first_day: Some(6),
            ..Default::default()
        };
        let f = Formats::from_system(ja(), Lang::EN).with_overrides(&o);
        assert_eq!(f.date(&f.day_month(), d(2026, 10, 12)), "۲۰۲۶-۱۰-۱۲");
        assert_eq!(f.date(&f.weekday_day_month(true), d(2026, 10, 12)), "月 ۲۰۲۶-۱۰-۱۲");
        // Un patrón que ya dice el día de la semana no lo repite.
        for (pattern, says) in [
            ("ddd d MMM yyyy", "vie 30 oct 2026"),
            ("d MMM (dddd)", "30 oct (viernes)"),
            ("d MMM 'ddd'", "vie 30 oct ddd"),
        ] {
            let f = Formats::es_es().with_overrides(&Overrides {
                date_pattern: Some(pattern.into()),
                ..Default::default()
            });
            assert_eq!(f.date(&f.weekday_day_month(false), d(2026, 10, 30)), says);
        }
        assert_eq!(f.week_order()[0], 6, "la semana empieza el sábado");
        assert_eq!(f.days_min[f.week_order()[0] as usize], "土");
        assert_eq!(f.short_time_of(545), "۹:۰۵", "la hora de Windows (H:mm), con los dígitos elegidos");
        assert_eq!(f.percent(50), "۵۰%");
        assert_eq!(f.date(&f.year_month, d(2026, 10, 1)), "۲۰۲۶年۱۰月");
        // Lo que no se pisó sigue siendo lo de Windows.
        assert_eq!(f.measure, Measure::Metric);
        assert_eq!(f.decimal, ".");
        let h12 = Formats::es_es().with_overrides(&Overrides {
            h24: Some(false),
            ..Default::default()
        });
        assert_eq!(h12.short_time_of(13 * 60 + 5), "1:05 p. m.");
        let pattern = h12.with_overrides(&Overrides {
            time_pattern: Some("HH'h'mm".into()),
            h24: Some(false),
            ..Default::default()
        });
        assert_eq!(pattern.short_time_of(9 * 60 + 5), "09h05");
        // Ningún laborable no vale: se queda la semana de Windows.
        let none = Formats::es_es().with_overrides(&Overrides {
            workdays: Some(0),
            ..Default::default()
        });
        assert_eq!(none.workdays, Formats::es_es().workdays);
        let latin = Formats::from_system(
            Nls {
                native_digits: "٠١٢٣٤٥٦٧٨٩".into(),
                digit_substitution: 2,
                ..fixture_en()
            },
            Lang::EN,
        )
        .with_overrides(&Overrides {
            digits: Some(DigitSet::Latin),
            ..Default::default()
        });
        assert_eq!(latin.int(12), "12");
    }

    #[test]
    fn a_non_gregorian_windows_calendar_becomes_the_second_one() {
        let hijri = Formats::from_system(
            Nls {
                calendar: 23,
                ..fixture_en()
            },
            Lang::EN,
        );
        assert_eq!(hijri.calendar, Calendar::UmAlQura);
        assert_eq!(hijri.second_calendar, Some(Calendar::UmAlQura));
        assert_eq!(Formats::es_es().second_calendar, None);
        let chosen = Formats::es_es().with_overrides(&Overrides {
            second_calendar: Some(Calendar::Hebrew),
            ..Default::default()
        });
        assert_eq!(chosen.second_calendar, Some(Calendar::Hebrew));
        assert_eq!(Calendar::Hebrew.winrt_id(), "HebrewCalendar");
        let mut with = chosen.clone();
        assert!(with.other_due(d(2026, 12, 22)));
        with.other = Some((d(2026, 12, 22), [None, Some(other(5787, 4, 12, "Tevet", "AM"))]));
        assert_eq!(with.second_date_of(d(2026, 12, 22)).as_deref(), Some("12 Tevet 5787"));
        assert_eq!(with.second_date_of(d(2026, 12, 23)), None);
        assert!(!with.other_due(d(2026, 12, 22)));
        assert!(with.other_due(d(2026, 12, 23)));
        assert!(!Formats::es_es().other_due(d(2026, 12, 22)));
    }

    #[test]
    fn a_second_date_windows_cannot_write_waits_for_the_next_day() {
        let mut f = Formats::es_es().with_overrides(&Overrides {
            second_calendar: Some(Calendar::Hebrew),
            ..Default::default()
        });
        // WinRT falló hoy: no hay fecha y no se vuelve a pedir hasta mañana
        // (antes se rehacían los formatos cada minuto en reposo).
        f.other = Some((d(2026, 12, 22), [None, None]));
        assert_eq!(f.second_date_of(d(2026, 12, 22)), None);
        assert!(!f.other_due(d(2026, 12, 22)));
        assert!(f.other_due(d(2026, 12, 23)));
    }

    /// Un NLS de mentira: devuelve el número pedido, con "g" delante si es
    /// del calendario gregoriano; `calendar` es lo que da `LOCALE_ICALENDARTYPE`.
    struct Fake {
        calendar: &'static str,
        genitive: bool,
    }

    impl NlsSource for Fake {
        fn locale(&mut self, lctype: u32) -> String {
            match lctype {
                LOCALE_ICALENDARTYPE => self.calendar.to_string(),
                LOCALE_IFIRSTDAYOFWEEK => "6".to_string(),
                LOCALE_SDECIMAL => ",".to_string(),
                n => format!("l{n}"),
            }
        }

        fn gregorian(&mut self, caltype: u32) -> String {
            if caltype & CAL_RETURN_GENITIVE_NAMES != 0 {
                return if self.genitive {
                    format!("gen{}", caltype & 0xFFFF)
                } else {
                    String::new()
                };
            }
            format!("g{caltype}")
        }

        fn regional(&mut self, lctype: u32) -> String {
            self.locale(lctype)
        }

        fn regional_gregorian(&mut self, caltype: u32) -> String {
            self.gregorian(caltype)
        }
    }

    /// La interfaz en un idioma (un fijo) y la configuración regional de
    /// otro: lo que es de la región sale de `region`.
    struct Mixed {
        ui: Fixture,
        region: Fixture,
    }

    impl NlsSource for Mixed {
        fn locale(&mut self, lctype: u32) -> String {
            self.ui.locale(lctype)
        }

        fn gregorian(&mut self, caltype: u32) -> String {
            self.ui.gregorian(caltype)
        }

        fn regional(&mut self, lctype: u32) -> String {
            self.region.locale(lctype)
        }
    }

    fn rest(text: &'static str) -> &'static str {
        text.split_once('\n').unwrap().1
    }

    #[test]
    fn region_fields_follow_windows_regional_settings_not_the_interface() {
        // Interfaz en inglés (el en-US de Windows: domingo, onzas) viviendo
        // en España: métrico, lunes, coma decimal; los nombres, en inglés.
        const US_REAL: &str = "en-US|US
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday
Mon|Tue|Wed|Thu|Fri|Sat|Sun
Mo|Tu|We|Th|Fr|Sa|Su
January|February|March|April|May|June|July|August|September|October|November|December
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec
M/d/yyyy\ndddd, MMMM d, yyyy\nMMMM d\nMMMM yyyy\nh:mm tt\nAM\nPM
6\n.\n,\n3;0\n0123456789\n1\n1\n1\n1";
        let mut src = Mixed {
            ui: Fixture(rest(US_REAL)),
            region: Fixture(rest(FIXTURE_ES)),
        };
        let nls = Nls::gather("en-US".into(), "es-ES".into(), "ES".into(), &mut src);
        let f = Formats::from_system(nls, Lang::EN);
        assert_eq!(f.measure, Measure::Metric);
        assert_eq!(f.first_day, 1);
        assert_eq!(f.days[1], "Monday");
        // La hora y la fecha, de la región (D247), sin sus palabras ("de").
        assert_eq!(f.clock(&when(0), false), "18:05");
        let day = d(2026, 12, 22);
        assert_eq!(f.short_date_of(day), "22/12/2026");
        assert_eq!(f.closed_date(day, DateFormat::Full), "Tuesday, 22 December");
        assert_eq!(f.closed_date(day, DateFormat::Short), "Tue 22 Dec");
        assert_eq!(f.date(&f.long_date, day), "Tuesday, 22 December 2026");
        assert_eq!(f.date(&f.year_month, day), "December 2026");
        // Quien elige 12 h donde se escribe en 24 lee las palabras de Notchi.
        let h12 = f.clone().with_overrides(&Overrides {
            h24: Some(false),
            ..Default::default()
        });
        assert_eq!(h12.clock(&when(0), false), "6:05 PM");
        assert_eq!(f.decimal(1.5, 1), "1,5");
        // Mínimo de agrupación del español (2): "1500".
        assert_eq!(f.int(1500), "1500");

        // Interfaz en árabe de Arabia Saudí (hijri, semana desde el sábado,
        // cifras árabes) viviendo en Alemania: ni calendario ni primer día ni
        // cifras de Arabia Saudí; el fin de semana, el alemán.
        const SA: &str = "ar-SA|SA
a|b|c|d|e|f|g
a|b|c|d|e|f|g
a|b|c|d|e|f|g
m1|m2|m3|m4|m5|m6|m7|m8|m9|m10|m11|m12
m1|m2|m3|m4|m5|m6|m7|m8|m9|m10|m11|m12
dd/MM/yy\ndd MMMM, yyyy\ndd MMMM\nMMMM, yyyy\nhh:mm tt\n\u{635}\n\u{645}
5\n\u{66b}\n\u{66c}\n3;0\n\u{660}\u{661}\u{662}\u{663}\u{664}\u{665}\u{666}\u{667}\u{668}\u{669}\n2\n2\n0\n6";
        const DE: &str = "de-DE|DE
Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag
Mo|Di|Mi|Do|Fr|Sa|So
Mo|Di|Mi|Do|Fr|Sa|So
Januar|Februar|M\u{e4}rz|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember
Jan|Feb|M\u{e4}r|Apr|Mai|Jun|Jul|Aug|Sep|Okt|Nov|Dez
dd.MM.yyyy\ndddd, d. MMMM yyyy\nd. MMMM\nMMMM yyyy\nHH:mm\n\n
0\n,\n.\n3;0\n0123456789\n1\n0\n0\n1";
        let mut src = Mixed {
            ui: Fixture(rest(SA)),
            region: Fixture(rest(DE)),
        };
        let nls = Nls::gather("ar-SA".into(), "de-DE".into(), "DE".into(), &mut src);
        let f = Formats::from_system(nls, Lang::EN);
        assert_eq!(f.calendar, Calendar::Gregorian);
        assert_eq!(f.second_calendar, None);
        assert_eq!(f.first_day, 1);
        assert_eq!(f.workdays, 0b011_1110);
        assert_eq!(f.int(2026), "2.026");
        assert_eq!(f.months[0], "m1");
        assert_eq!(f.am, "\u{635}");
    }

    #[test]
    fn gather_asks_windows_for_each_field() {
        let mut src = Fake {
            calendar: "1",
            genitive: false,
        };
        let nls = Nls::gather("es-ES".into(), String::new(), "ES".into(), &mut src);
        // El domingo es el 7.º día de NLS; el lunes, el 1.º.
        assert_eq!(nls.days[0], format!("l{}", LOCALE_SDAYNAME1 + 6));
        assert_eq!(nls.days[1], format!("l{LOCALE_SDAYNAME1}"));
        assert_eq!(nls.days_min[2], format!("l{}", LOCALE_SSHORTESTDAYNAME1 + 1));
        assert_eq!(nls.months[11], format!("l{}", LOCALE_SMONTHNAME1 + 11));
        assert_eq!(nls.months_short[0], format!("l{LOCALE_SABBREVMONTHNAME1}"));
        // Sin genitivo, los meses de siempre.
        assert_eq!(nls.months_genitive, nls.months);
        assert_eq!(nls.long_date, format!("l{LOCALE_SLONGDATE}"));
        assert_eq!((nls.first_day, nls.decimal.as_str(), nls.calendar), (6, ",", 1));
        assert_eq!((nls.locale.as_str(), nls.region.as_str()), ("es-ES", "ES"));
        // Con otro calendario (hijri, 6), nombres y fechas del gregoriano, y
        // el genitivo cuando lo hay.
        let mut src = Fake {
            calendar: "6",
            genitive: true,
        };
        let nls = Nls::gather("ar-SA".into(), String::new(), "SA".into(), &mut src);
        assert_eq!(nls.days[1], format!("g{CAL_SDAYNAME1}"));
        assert_eq!(nls.months[0], format!("g{CAL_SMONTHNAME1}"));
        assert_eq!(nls.months_genitive[3], format!("gen{}", CAL_SMONTHNAME1 + 3));
        assert_eq!(nls.short_date, format!("g{CAL_SSHORTDATE}"));
        assert_eq!(nls.short_time, format!("l{LOCALE_SSHORTTIME}"));
        assert_eq!(nls.calendar, 6);
    }

    #[test]
    fn the_fixtures_read_every_field() {
        let es = fixture_es();
        assert_eq!(es.days[3], "mi\u{e9}rcoles");
        assert_eq!(es.months_genitive, es.months);
        assert_eq!(es.months_short[8], "sept");
        assert_eq!((es.am.as_str(), es.pm.as_str()), ("a. m.", "p. m."));
        assert_eq!(
            (es.decimal.as_str(), es.thousands.as_str(), es.grouping.as_str()),
            (",", ".", "3;0")
        );
        assert_eq!(
            (es.first_day, es.digit_substitution, es.positive_percent, es.measure, es.calendar),
            (0, 1, 0, 0, 1)
        );
        let fr = fixture_fr();
        assert_eq!(fr.thousands, "\u{202F}");
        assert_eq!(fr.months_short[11], "d\u{e9}c.");
        let en = fixture_en();
        assert_eq!((en.long_date.as_str(), en.positive_percent), ("dddd, MMMM d, yyyy", 1));
    }

    #[test]
    fn titles_capitalize_like_the_language() {
        let es = Formats::es_es();
        assert_eq!(es.capitalized("miércoles"), "Miércoles");
        let tr = Formats::from_system(
            Nls {
                locale: "tr-TR".into(),
                ..fixture_en()
            },
            Lang::EN,
        );
        assert_eq!(tr.capitalized("ilkbahar"), "İlkbahar");
        assert_eq!(es.capitalized(""), "");
    }

    #[test]
    fn current_follows_the_language_and_scoped_wins() {
        {
            let _es = i18n::scoped(Lang::ES);
            assert_eq!(current().decimal, ",");
        }
        {
            let _en = i18n::scoped(Lang::EN);
            assert_eq!(current().decimal, ".");
            let _f = scoped(Formats::es_es());
            assert_eq!(current().decimal, ",");
        }
        let fr = Lang::from_tag("fr-FR").expect("el francés va en el exe");
        let _fr = i18n::scoped(fr);
        assert_eq!(current().months[0], "janvier");
        assert_eq!(current().lang, fr);
    }

    #[test]
    fn without_the_windows_collator_names_compare_without_case() {
        assert_eq!(
            "mouse".to_lowercase().cmp(&"Mouse".to_lowercase()),
            Ordering::Equal,
            "la comparación de reserva"
        );
        // El de Windows no está en los tests de `core`.
        assert_eq!(compare("alpha", "Beta"), Ordering::Less);
    }

    fn when(second: u8) -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month: 12,
            day: 22,
            hour: 18,
            minute: 5,
            second,
        }
    }

    fn other(year: i32, month: u8, day: u8, name: &str, era: &str) -> OtherDay {
        OtherDay {
            year,
            month,
            day,
            month_name: name.into(),
            month_short: name.chars().take(3).collect(),
            era: era.into(),
        }
    }

    /// Plan de Configuración, sección 11, caso 9: idioma japonés con fecha
    /// ISO, dígitos persas, semana desde el sábado y segundo calendario hebreo.
    #[test]
    fn mixed_formats_never_fall_back_to_windows() {
        let mut f = Formats::from_system(ja(), Lang::EN).with_overrides(&Overrides {
            date_pattern: Some("yyyy-MM-dd".into()),
            digits: Some(DigitSet::Persian),
            first_day: Some(6),
            second_calendar: Some(Calendar::Hebrew),
            week_number: WeekNumber::Iso,
            decimal: Some(","),
            percent: Some(Percent::Before),
            ..Default::default()
        });
        let day = d(2026, 12, 22);
        assert!(f.other_due(day));
        f.other = Some((day, [None, Some(other(5787, 4, 12, "Tevet", ""))]));
        assert!(!f.other_due(day) && f.other_due(d(2026, 12, 23)));
        let iso = "۲۰۲۶-۱۲-۲۲";
        assert_eq!(f.date(&f.day_month(), day), iso);
        assert_eq!(f.date(&f.day_month_year(), day), iso);
        assert_eq!(f.short_date_of(day), iso);
        assert_eq!(f.closed_date(day, DateFormat::Custom), iso);
        assert_eq!(f.second_date_of(day).as_deref(), Some("۱۲ Tevet ۵۷۸۷"));
        assert_eq!(f.week_order(), [6, 0, 1, 2, 3, 4, 5]);
        assert_eq!(f.clock(&when(9), false), "۱۸:۰۵");
        assert_eq!(f.clock(&when(9), true), "۱۸:۰۵:۰۹");
        assert_eq!(f.sample(&when(9)), format!("{iso} · ۱۸:۰۵ · ۱۲.۳۴۵,۶ · %۵۰ · ۱۲ Tevet ۵۷۸۷"));
    }

    #[test]
    fn the_sample_says_everything_in_spanish() {
        let f = Formats::es_es();
        assert_eq!(f.sample(&when(0)), "martes, 22 de diciembre de 2026 · 18:05 · 12.345,6 · 50 %");
    }

    #[test]
    fn the_closed_date_is_the_one_of_always() {
        let f = Formats::es_es();
        let day = d(2026, 11, 3);
        assert_eq!(f.closed_date(day, DateFormat::Full), "martes, 3 de noviembre");
        assert_eq!(f.closed_date(day, DateFormat::Short), "mar 3 nov");
        assert_eq!(f.closed_date(day, DateFormat::DayMonth), "3 de noviembre");
        assert_eq!(f.closed_date(day, DateFormat::Numeric), "03/11/2026");
        // Personalizado sin un patrón que valga: el de serie.
        assert_eq!(f.closed_date(day, DateFormat::Custom), "martes, 3 de noviembre");
        let us = f.with_overrides(&Overrides {
            style: DateStyle {
                order: Some("Mdy"),
                separator: Some("-"),
                named: Some(false),
                long_year: Some(false),
            },
            ..Default::default()
        });
        assert_eq!(us.closed_date(day, DateFormat::Full), "martes, 11-3");
        assert_eq!(us.closed_date(day, DateFormat::Short), "mar 11-3");
        assert_eq!(us.closed_date(day, DateFormat::Numeric), "11-03-26");
        assert_eq!(us.date(&us.day_month(), day), "11-3");
        assert_eq!(us.date(&us.weekday_day_month(true), day), "mar 11-3-26");
    }

    #[test]
    fn another_calendar_writes_today_with_its_own_date() {
        let day = d(2026, 12, 22);
        let mut f = Formats::es_es().with_overrides(&Overrides {
            calendar: Some(Calendar::Hijri),
            ..Default::default()
        });
        assert_eq!(
            f.second_calendar,
            Some(Calendar::Hijri),
            "el planificador, en gregoriano, enseña el otro"
        );
        // Sin la fecha de Windows, la gregoriana: nunca en blanco.
        assert_eq!(f.closed_date(day, DateFormat::Full), "martes, 22 de diciembre");
        f.other = Some((day, [Some(other(1448, 7, 12, "rajab", "AH")), None]));
        assert_eq!(f.closed_date(day, DateFormat::Full), "martes, 12 de rajab");
        assert_eq!(f.short_date_of(day), "12/07/1448", "sin era: solo la llevan los que la necesitan");
        assert_eq!(f.date(&f.day_month(), day), "22 dic", "Tareas sigue en gregoriano");
        assert_eq!(
            f.closed_date(d(2026, 12, 23), DateFormat::Numeric),
            "23/12/2026",
            "otro día, el suyo"
        );
        assert_eq!(f.second_date_of(day), None);
        // El segundo es el mismo: se pide una vez y la línea de ejemplo no lo
        // repite; con otro, los dos.
        let ask = |f: &mut Formats| {
            let mut asked = Vec::new();
            f.ask_other(day, &mut |c| {
                asked.push(c);
                Some(other(1448, 7, 12, "rajab", ""))
            });
            asked
        };
        assert_eq!(ask(&mut f), [Calendar::Hijri]);
        assert_eq!(f.sample(&when(0)), "martes, 12 de rajab de 1448 · 18:05 · 12.345,6 · 50 %");
        assert_eq!(
            f.second_date_of(day).as_deref(),
            Some("12 rajab 1448"),
            "el planificador lo sigue teniendo"
        );
        f.second_calendar = Some(Calendar::Hebrew);
        assert_eq!(ask(&mut f), [Calendar::Hijri, Calendar::Hebrew]);
        assert!(f.sample(&when(0)).ends_with(" · 12 rajab 1448"));
        (f.calendar, f.second_calendar) = (Calendar::Gregorian, None);
        assert_eq!(ask(&mut f), []);
        // Los que cuentan desde cada emperador llevan la era delante del año.
        let mut ja = Formats::from_system(ja(), Lang::EN).with_overrides(&Overrides {
            calendar: Some(Calendar::Japanese),
            ..Default::default()
        });
        ja.other = Some((day, [Some(other(8, 12, 22, "12月", "令和")), None]));
        assert_eq!(ja.today(&ja.long_date, day), "令和8年12月22日");
        assert_eq!(ja.today("gg y", day), "令和 8", "si el patrón ya la lleva, una vez");
        // Un año de era va entero también con dos cifras: 115 no es 15.
        let mut tw = ja.clone();
        tw.calendar = Calendar::Taiwan;
        tw.other = Some((day, [Some(other(115, 12, 22, "12月", "民國")), None]));
        assert_eq!(tw.today("yy/M/d", day), "民國115/12/22");
        assert_eq!(ja.today("yy/M/d", day), "令和08/12/22");
        // Gregoriano elegido con un Windows en otro: el de Windows, de segundo.
        let sa = Nls {
            calendar: 23,
            ..fixture_en()
        };
        let sa = Formats::from_system(sa, Lang::EN).with_overrides(&Overrides {
            calendar: Some(Calendar::Gregorian),
            ..Default::default()
        });
        assert_eq!((sa.calendar, sa.second_calendar), (Calendar::Gregorian, Some(Calendar::UmAlQura)));
        let none = sa.with_overrides(&Overrides {
            second_calendar: Some(Calendar::Gregorian),
            ..Default::default()
        });
        assert_eq!(none.second_calendar, None);
    }

    #[test]
    fn hours_take_their_zero_their_words_and_their_seconds() {
        let with = |o: Overrides| Formats::es_es().with_overrides(&o);
        let none = with(Overrides {
            hour_zero: Some(false),
            ..Default::default()
        });
        assert_eq!(none.short_time_of(545), "9:05");
        let h12 = with(Overrides {
            h24: Some(false),
            hour_zero: Some(true),
            am_pm: Some(["am", "pm"]),
            ..Default::default()
        });
        assert_eq!(h12.short_time_of(545), "09:05 am");
        assert_eq!(h12.clock(&when(7), true), "06:05:07 pm");
        // Un patrón propio manda sobre el cero, y sus segundos solo salen en
        // la pieza que los pide.
        let own = with(Overrides {
            time_pattern: Some("H.mm.ss".into()),
            hour_zero: Some(true),
            ..Default::default()
        });
        assert_eq!(own.short_time_of(545), "9.05");
        assert_eq!(own.clock(&when(7), true), "18.05.07");
    }

    #[test]
    fn a_whole_hour_follows_the_clock() {
        let hours = |f: &Formats| [0, 9, 12, 18, 24].map(|h| f.hour(h)).join(" ");
        assert_eq!(hours(&Formats::es_es()), "00:00 09:00 12:00 18:00 24:00");
        let us = Formats::from_system(us(), Lang::EN);
        assert_eq!(hours(&us), "12:00 AM 9:00 AM 12:00 PM 6:00 PM 12:00 AM");
    }

    #[test]
    fn numbers_are_never_ambiguous() {
        let with = |f: Formats, o: Overrides| f.with_overrides(&o).decimal(12345.6, 1);
        let point = Overrides {
            decimal: Some("."),
            ..Default::default()
        };
        assert_eq!(with(Formats::es_es(), point), "12,345.6", "el de miles cede");
        let comma = Overrides {
            decimal: Some(","),
            ..Default::default()
        };
        assert_eq!(with(Formats::en_us(), comma), "12.345,6");
        let same = Overrides {
            decimal: Some("."),
            thousands: Some("."),
            ..Default::default()
        };
        assert_eq!(with(Formats::es_es(), same), "12,345.6");
        let india = Overrides {
            grouping: Some((3, 2)),
            ..Default::default()
        };
        assert_eq!(Formats::en_us().with_overrides(&india).int(1_234_567), "12,34,567");
        let four = Overrides {
            grouping: Some((3, 3)),
            ..Default::default()
        };
        assert_eq!(
            Formats::es_es().with_overrides(&four).int(1500),
            "1.500",
            "elegida, también con 4 cifras"
        );
        let off = Overrides {
            grouping: Some((0, 0)),
            ..Default::default()
        };
        assert_eq!(Formats::en_us().with_overrides(&off).int(1_234_567), "1234567");
    }

    #[test]
    fn weeks_are_numbered_by_the_day_that_decides() {
        let week = |k: WeekNumber, first_day: u8, y, m, day| {
            let f = Formats::es_es().with_overrides(&Overrides {
                week_number: k,
                first_day: Some(first_day),
                ..Default::default()
            });
            f.week_number_of(d(y, m, day))
        };
        assert_eq!(week(WeekNumber::None, 1, 2026, 12, 21), None);
        // ISO: la del jueves. 2026 tiene 53; el 1 de enero de 2027 aún es suya.
        for (y, m, day, n) in [
            (2026, 12, 21, 52),
            (2026, 12, 28, 53),
            (2027, 1, 4, 1),
            (2025, 12, 29, 1),
            (2026, 6, 1, 23),
        ] {
            assert_eq!(week(WeekNumber::Iso, 1, y, m, day), Some(n), "{y}-{m}-{day}");
        }
        assert_eq!(
            week(WeekNumber::Iso, 0, 2026, 12, 27),
            Some(53),
            "la fila desde el domingo, por su jueves"
        );
        // EE. UU.: la 1 es la del 1 de enero.
        for (y, m, day, n) in [(2026, 12, 20, 52), (2026, 12, 27, 1), (2027, 1, 3, 2)] {
            assert_eq!(week(WeekNumber::Us, 0, y, m, day), Some(n), "{y}-{m}-{day}");
        }
        // Empiece cuando empiece la semana, decide el último día de la fila.
        for (first, y, m, day, n) in [
            (1, 2022, 12, 26, 1),
            (1, 2022, 12, 19, 52),
            (1, 2023, 1, 2, 2),
            (6, 2025, 12, 27, 1),
            (6, 2025, 12, 20, 52),
            (6, 2026, 1, 3, 2),
        ] {
            assert_eq!(week(WeekNumber::Us, first, y, m, day), Some(n), "{first}: {y}-{m}-{day}");
        }
    }

    /// La región pone el orden y la hora; el idioma de Notchi, los nombres, y
    /// ninguna frase sale a medias en dos idiomas (D247).
    #[test]
    fn the_region_brings_its_patterns_and_keeps_the_names() {
        let mixed = |ui: &'static str, names: &str, region: &'static str, user: &str, lang: Lang| {
            let mut src = Mixed {
                ui: Fixture(rest(ui)),
                region: Fixture(rest(region)),
            };
            let nls = Nls::gather(names.into(), user.into(), String::new(), &mut src);
            Formats::from_system(nls, lang)
        };
        const US: &str = "en-US|US
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday
Mon|Tue|Wed|Thu|Fri|Sat|Sun
Mo|Tu|We|Th|Fr|Sa|Su
January|February|March|April|May|June|July|August|September|October|November|December
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec
M/d/yyyy\ndddd, MMMM d, yyyy\nMMMM d\nMMMM yyyy\nh:mm tt\nAM\nPM
6\n.\n,\n3;0\n0123456789\n1\n1\n1\n1";
        const JA: &str = "ja-JP|JP
月曜日|火曜日|水曜日|木曜日|金曜日|土曜日|日曜日
月|火|水|木|金|土|日
月|火|水|木|金|土|日
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月
yyyy/MM/dd\nyyyy'年'M'月'd'日'\nM'月'd'日'\nyyyy'年'M'月'\nH:mm\n午前\n午後
6\n.\n,\n3;0\n0123456789\n1\n1\n0\n1";
        const DE: &str = "de-DE|DE
Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag
Mo|Di|Mi|Do|Fr|Sa|So
Mo|Di|Mi|Do|Fr|Sa|So
Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember
Jan|Feb|Mär|Apr|Mai|Jun|Jul|Aug|Sep|Okt|Nov|Dez
dd.MM.yyyy\ndddd, d. MMMM yyyy\nd. MMMM\nMMMM yyyy\nHH:mm\nAM\nPM
0\n,\n.\n3;0\n0123456789\n1\n0\n0\n1";
        let day = d(2026, 11, 3);
        let seen = |f: &Formats| {
            [
                f.closed_date(day, DateFormat::Full),
                f.closed_date(day, DateFormat::Short),
                f.date(&f.long_date, day),
                f.date(&f.day_month_year(), day),
                f.short_date_of(day),
                f.clock(&when(0), false),
            ]
            .join(" | ")
        };
        let es_us = mixed(FIXTURE_ES, "es-ES", US, "en-US", Lang::ES);
        assert_eq!(
            seen(&es_us),
            "martes, noviembre 3 | mar nov 3 | martes, noviembre 3, 2026 | nov 3, 2026 | 11/3/2026 | 6:05 PM"
        );
        let numbers = (es_us.decimal(1234.5, 1), es_us.percent(50));
        assert_eq!((numbers.0.as_str(), numbers.1.as_str()), ("1,234.5", "50%"));
        assert_eq!(
            seen(&mixed(US, "en-US", DE, "de-DE", Lang::EN)),
            "Tuesday, 3 November | Tue 3 Nov | Tuesday, 3 November 2026 | 3 Nov 2026 | 03.11.2026 | 18:05"
        );
        assert_eq!(
            seen(&mixed(US, "en-US", JA, "ja-JP", Lang::EN)),
            "Tuesday, November 3 | Tue Nov 3 | Tuesday, 2026 November 3 | 2026 Nov 3 | 2026/11/03 | 18:05"
        );
        let ja = Lang::from_tag("ja-JP").expect("el japonés va en el exe");
        assert_eq!(
            seen(&mixed(JA, "ja-JP", DE, "de-DE", ja)),
            "火曜日, 3.11 | 火 3 11月 | 3.11.2026 | 3.11.2026 | 03.11.2026 | 18:05"
        );
        // El mismo idioma en otra región: los patrones de ella, tal cual.
        assert_eq!(
            seen(&mixed(DE, "de-DE", DE, "de-CH", Lang::EN)),
            "Dienstag, 3. November | Di 3 Nov | Dienstag, 3. November 2026 | 3. Nov 2026 | 03.11.2026 | 18:05"
        );
        // Las palabras de AM y PM, de la región si las escribe en su hora.
        assert_eq!(
            (es_us.pm.as_str(), mixed(US, "en-US", JA, "ja-JP", Lang::EN).pm.as_str()),
            ("PM", "PM")
        );
    }

    #[test]
    fn a_month_written_backwards_keeps_the_year_behind() {
        let day = Date {
            year: 2026,
            month: 12,
            day: 22,
        };
        let o = OtherDay {
            year: 5787,
            month: 4,
            day: 12,
            month_name: "טבת".into(),
            month_short: "טבת".into(),
            era: String::new(),
        };
        let mut f = Formats::es_es();
        f.second_calendar = Some(Calendar::Hebrew);
        assert_eq!(f.second_date(day, &o), "12 טבת\u{200e} 5787");
        f.days[0] = "יום ראשון".into();
        assert_eq!(f.second_date(day, &o), "12 טבת 5787");
    }
}
