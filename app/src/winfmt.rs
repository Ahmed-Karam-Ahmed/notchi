//! Lo que dice Windows de su configuración regional para `core::locale`
//! ([`system_nls`], D173), la región que elija el usuario (D195), y la hora y
//! la fecha del notch, escritas con esos formatos y guardadas por minuto.

use notchi_core::closed_formats::{date_time, Format};
use notchi_core::datetime::{Date, LocalDateTime};
use notchi_core::i18n::{self, Lang};
use notchi_core::locale::{Formats, NlsSource};
use notchi_core::settings::DateFormat;
use std::rc::Rc;
use std::sync::Arc;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, LPARAM, TRUE};
use windows::Win32::Globalization::{
    CompareStringEx, EnumSystemLocalesEx, GetCalendarInfoEx, GetLocaleInfoEx, GetUserDefaultGeoName, GetUserDefaultLocaleName,
    IsValidLocaleName, CAL_GREGORIAN, CSTR_EQUAL, CSTR_GREATER_THAN, CSTR_LESS_THAN, LINGUISTIC_IGNORECASE, LOCALE_SLOCALIZEDDISPLAYNAME,
    LOCALE_SPECIFICDATA, SORT_DIGITSASNUMBERS,
};

/// `LOCALE_NAME_USER_DEFAULT` es un puntero nulo: el locale del usuario.
const USER_LOCALE: PCWSTR = PCWSTR::null();

thread_local! {
    /// El idioma del locale del usuario de Windows (se lee una vez y otra
    /// tras un cambio regional, [`forget`]).
    static USER_LANG: std::cell::Cell<Option<Option<Lang>>> = const { std::cell::Cell::new(None) };
    /// El locale de serie de cada idioma de la interfaz que se ha usado, en
    /// UTF-16 con su nulo, para pasárselo a NLS (unos bytes por idioma, para
    /// siempre).
    static NLS: std::cell::RefCell<Vec<(Lang, &'static [u16])>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// El locale de los nombres de días y meses y del orden alfabético (D147): el
/// del usuario si habla el idioma de la interfaz; si no, uno de ese idioma,
/// para que una interfaz en inglés no enseñe "martes". La fecha, la hora y los
/// números son de la región (D247).
fn locale() -> PCWSTR {
    let ui = i18n::lang();
    let user = USER_LANG.with(|c| {
        c.get().unwrap_or_else(|| {
            let l = user_locale_name().and_then(|s| Lang::from_tag(&s));
            c.set(Some(l));
            l
        })
    });
    if user == Some(ui) {
        return USER_LOCALE;
    }
    NLS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let name = match cache.iter().find(|(l, _)| *l == ui) {
            Some((_, name)) => *name,
            None => {
                let name: &'static [u16] = Vec::leak(ui.nls().encode_utf16().chain([0]).collect());
                cache.push((ui, name));
                name
            }
        };
        PCWSTR(name.as_ptr())
    })
}

/// El nombre del locale del usuario de Windows (`"es-ES"`).
fn user_locale_name() -> Option<String> {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    utf16_to_string(&buf, n)
}

/// Windows cambió su configuración regional (`WM_SETTINGCHANGE` con
/// `"intl"`): se vuelve a mirar el locale del usuario.
pub fn forget() {
    USER_LANG.with(|c| c.set(None));
}

/// Un texto de NLS del locale `loc`.
#[inline(never)]
fn locale_text(loc: PCWSTR, lctype: u32) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetLocaleInfoEx(loc, lctype, Some(&mut buf)) };
    utf16_to_string(&buf, n).unwrap_or_default()
}

/// Un texto del calendario gregoriano del locale `loc`; vacío si no lo tiene.
#[inline(never)]
fn gregorian_text(loc: PCWSTR, caltype: u32) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetCalendarInfoEx(loc, CAL_GREGORIAN, PCWSTR::null(), caltype, Some(&mut buf), None) };
    utf16_to_string(&buf, n).unwrap_or_default()
}

/// NLS para [`notchi_core::locale::Nls::gather`]: el locale de los nombres y la
/// región que eligió el usuario, si eligió una.
struct WinNls {
    names: PCWSTR,
    region: Option<HSTRING>,
}

impl WinNls {
    /// De dónde salen la fecha, la hora, los números, la semana y las medidas:
    /// la región elegida o la configuración regional del usuario, con lo que
    /// cambió en Windows. Nunca el idioma de la interfaz (D247).
    fn region(&self) -> PCWSTR {
        self.region.as_ref().map_or(USER_LOCALE, |r| PCWSTR(r.as_ptr()))
    }
}

impl NlsSource for WinNls {
    fn locale(&mut self, lctype: u32) -> String {
        locale_text(self.names, lctype)
    }

    fn gregorian(&mut self, caltype: u32) -> String {
        gregorian_text(self.names, caltype)
    }

    fn regional(&mut self, lctype: u32) -> String {
        locale_text(self.region(), lctype)
    }

    fn regional_gregorian(&mut self, caltype: u32) -> String {
        gregorian_text(self.region(), caltype)
    }
}

/// Lo que dice NLS del locale de los nombres (el de D147: el del usuario si
/// habla el idioma de la interfaz; si no, el de serie de ese idioma) y de la
/// región del usuario, para `core::locale` (D173, D247). Qué se
/// pide lo decide `Nls::gather`, en `core`. Con `chosen` (`"ja-JP"`), la
/// región es esa; una que Windows no conoce, la del usuario (D195).
pub fn system_nls(chosen: &str) -> notchi_core::locale::Nls {
    let names = locale();
    let name = if names.is_null() {
        user_locale_name().unwrap_or_default()
    } else {
        i18n::lang().nls().to_string()
    };
    let region = Some(HSTRING::from(chosen)).filter(|r| !r.is_empty() && unsafe { IsValidLocaleName(PCWSTR(r.as_ptr())) }.as_bool());
    let (user, geo) = if region.is_some() {
        // El fin de semana, del país de su nombre.
        (chosen.to_string(), String::new())
    } else {
        let mut geo = [0u16; 16];
        let n = unsafe { GetUserDefaultGeoName(&mut geo) };
        (user_locale_name().unwrap_or_default(), utf16_to_string(&geo, n).unwrap_or_default())
    };
    notchi_core::locale::Nls::gather(name, user, geo, &mut WinNls { names, region })
}

/// Cómo llama Windows a la región `tag` ("Japonés (Japón)"); su etiqueta si no
/// la conoce.
pub fn region_name(tag: &str) -> String {
    let name = locale_text(PCWSTR(HSTRING::from(tag).as_ptr()), LOCALE_SLOCALIZEDDISPLAYNAME);
    if name.is_empty() {
        tag.to_string()
    } else {
        name
    }
}

/// Las regiones que conoce Windows (etiqueta y nombre), por su nombre: cientos,
/// así que solo se piden al abrir su lista (D195).
pub fn regions() -> Vec<(String, String)> {
    unsafe extern "system" fn each(name: PCWSTR, _flags: u32, out: LPARAM) -> BOOL {
        let out = &mut *(out.0 as *mut Vec<(String, String)>);
        if let Ok(tag) = name.to_string() {
            // Las que llevan un orden propio ("de-DE_phoneb") repiten nombre.
            if !tag.is_empty() && !tag.contains('_') {
                let name = region_name(&tag);
                // En su sitio al entrar: ordenarlas al final ocupaba 5 KB del exe.
                let at = out.partition_point(|r| compare(&r.1, &name).is_lt());
                out.insert(at, (tag, name));
            }
        }
        TRUE
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let data = LPARAM(&mut out as *mut _ as isize);
    if let Err(e) = unsafe { EnumSystemLocalesEx(Some(each), LOCALE_SPECIFICDATA, data, None) } {
        pwarn!("formats: Windows did not list its regions: {e}");
    }
    out
}

/// Rehace los formatos de `core::locale` con lo que dice Windows ahora y lo
/// que fijó el usuario, con la fecha de `today` en otro calendario si hace
/// falta, y los deja puestos (D173). Al arrancar, al cambiar el idioma o un
/// ajuste de formato, con un cambio regional de Windows y al cambiar el día.
pub fn install_formats(overrides: &notchi_core::locale::Overrides, today: Date) {
    let lang = i18n::lang();
    let mut f = Formats::from_system(system_nls(&overrides.region), lang).with_overrides(overrides);
    if f.other_due(today) {
        f.ask_other(today, &mut |cal| crate::calendars::days(today, 1, cal, lang.nls()).pop());
    }
    pinfo!(
        "formats: {}{}{} (first day {}, workdays {:07b}, {:?}, {:?}{})",
        f.locale,
        if overrides.region.is_empty() { "" } else { ", region " },
        overrides.region,
        f.first_day,
        f.workdays,
        f.measure,
        f.calendar,
        f.second_calendar.map(|c| format!(", second {c:?}")).unwrap_or_default()
    );
    #[cfg(not(test))]
    notchi_core::locale::install(f);
    // En un test, solo en su hilo: los demás corren a la vez.
    #[cfg(test)]
    std::mem::forget(notchi_core::locale::scoped(f));
}

/// El orden alfabético de Windows con el locale de los formatos: sin
/// mayúsculas y con los números como números ("Mando 2" antes que "Mando
/// 10"). Se lo da la app a `core::locale::set_collator` (D173).
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    let a16: Vec<u16> = a.encode_utf16().collect();
    let b16: Vec<u16> = b.encode_utf16().collect();
    let r = unsafe {
        CompareStringEx(
            locale(),
            LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS,
            &a16,
            &b16,
            None,
            None,
            LPARAM(0),
        )
    };
    match r {
        CSTR_LESS_THAN => std::cmp::Ordering::Less,
        CSTR_EQUAL => std::cmp::Ordering::Equal,
        CSTR_GREATER_THAN => std::cmp::Ordering::Greater,
        // Un error (un locale que no sabe ordenar): sin mayúsculas.
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

fn utf16_to_string(buf: &[u16], len: i32) -> Option<String> {
    // `len` cuenta el terminador nulo.
    let n = len.max(0) as usize;
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n - 1]))
}

/// Lo que se escribe de una hora.
#[derive(Clone, Copy, PartialEq)]
enum What {
    /// "18:55" o "6:55 PM".
    Time,
    /// La hora con segundos (la pieza "Hora con segundos", D175).
    Seconds,
    /// La fecha de la cabecera.
    ShortDate,
    /// El día de la semana y el del mes ("mié 28").
    Weekday,
    /// La fecha en números, para donde no cabe la del patrón propio.
    Numeric,
    /// La fecha del notch cerrado, con su forma.
    Date(DateFormat),
    /// Esa y la hora.
    DateTime(DateFormat, Format),
    /// El día y el mes en números, y con la hora.
    Day,
    DayTime(Format),
}

/// Un texto ya escrito: de qué momento, con qué formatos y qué dice.
struct Written {
    what: What,
    at: LocalDateTime,
    formats: Arc<Formats>,
    text: Rc<str>,
}

thread_local! {
    /// Lo último que se escribió de cada cosa que se ve a la vez (O14). La
    /// cabecera y el reloj lo piden en cada frame (8 por segundo con el
    /// ecualizador, todo el día); solo se rehace, y solo entonces pide memoria,
    /// con otro minuto (o segundo) u otros formatos: los `Arc` de `core::locale`
    /// se comparan por su puntero, y el de aquí lo mantiene vivo.
    static WRITTEN: std::cell::RefCell<Vec<Written>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn written(what: What, t: &LocalDateTime) -> Rc<str> {
    let f = notchi_core::locale::current();
    let at = LocalDateTime {
        second: if what == What::Seconds { t.second } else { 0 },
        ..*t
    };
    WRITTEN.with(|c| {
        let c = &mut c.borrow_mut();
        // Uno por forma: al notch cerrado le puede hacer falta probar varias
        // en cada frame (D201). Son una docena como mucho.
        let old = c.iter().position(|w| w.what == what);
        if let Some(w) = old.map(|i| &c[i]) {
            if w.at == at && Arc::ptr_eq(&w.formats, &f) {
                return w.text.clone();
            }
        }
        let day = Date::of(&at);
        let text: Rc<str> = match what {
            What::Time => f.clock(&at, false),
            What::Seconds => f.clock(&at, true),
            What::ShortDate => f.short_date_of(day),
            What::Weekday => f.date("ddd d", day),
            What::Numeric => f.today(&f.short_date, day),
            What::Date(d) => f.closed_date(day, d),
            What::DateTime(d, how) => date_time(how, &f.closed_date(day, d), &f.clock(&at, false)),
            What::Day => f.closed_day(day),
            What::DayTime(how) => date_time(how, &f.closed_day(day), &f.clock(&at, false)),
        }
        .into();
        if let Some(i) = old {
            c.swap_remove(i);
        }
        c.push(Written {
            what,
            at,
            formats: f,
            text: text.clone(),
        });
        text
    })
}

/// La fecha de la cabecera, según `Thing::HeaderDate`: la de siempre, "mié 28" o
/// ninguna.
pub fn date_as(t: &LocalDateTime, how: usize) -> Rc<str> {
    match how {
        2 => written(What::Weekday, t),
        3 => "".into(),
        _ => date_short(t),
    }
}

/// La hora sin segundos ("18:55" o "6:55 PM"), con los formatos de ahora.
pub fn time_short(t: &LocalDateTime) -> Rc<str> {
    written(What::Time, t)
}

/// La hora con segundos, que solo se pide mientras se ve.
pub fn time_seconds(t: &LocalDateTime) -> Rc<str> {
    written(What::Seconds, t)
}

/// "27/10/2026" o "10/27/2026", o la del patrón propio: la de la cabecera.
pub fn date_short(t: &LocalDateTime) -> Rc<str> {
    written(What::ShortDate, t)
}

/// La fecha en números, para donde no cabe la del patrón propio.
pub fn date_numeric(t: &LocalDateTime) -> Rc<str> {
    written(What::Numeric, t)
}

/// La fecha del notch cerrado (D126, D128): "martes, 3 de noviembre", "mar 3
/// nov", "3 de noviembre", en números o con el patrón propio.
pub fn date_long(t: &LocalDateTime, d: DateFormat) -> Rc<str> {
    written(What::Date(d), t)
}

/// Esa fecha y la hora, en una pieza y como diga su formato.
pub fn date_and_time(t: &LocalDateTime, d: DateFormat, how: Format) -> Rc<str> {
    written(What::DateTime(d, how), t)
}

/// El día y el mes en números ("22/12"), con la hora (en su
/// formato) o sin ella: la forma más corta de la fecha del notch cerrado (D201).
pub fn day_only(t: &LocalDateTime, with_time: Option<Format>) -> Rc<str> {
    written(with_time.map_or(What::Day, What::DayTime), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_date_has_weekday_day_and_month_but_no_year() {
        let t = LocalDateTime {
            year: 2026,
            month: 11,
            day: 3,
            hour: 9,
            minute: 5,
            second: 0,
        };
        let s = date_long(&t, DateFormat::Full);
        assert!(s.contains('3') && s.contains(", "), "{s}");
        assert!(!s.contains("2026"), "sin año: {s}");
        let short = date_long(&t, DateFormat::Short);
        assert!(short.contains('3') && short.len() < s.len(), "{short}");
        let day_month = date_long(&t, DateFormat::DayMonth);
        assert!(s.ends_with(&*day_month), "{s} / {day_month}");
        assert!(date_long(&t, DateFormat::Numeric).contains("2026"));
        assert_eq!(
            date_long(&t, DateFormat::Full),
            s,
            "cambiar de formato no deja el anterior en la caché"
        );
    }

    /// Con lo de serie se escribe lo mismo que escribe Windows en la región del
    /// usuario, hable Notchi lo que hable (D195, D247); la fecha con nombres,
    /// si además los dos hablan el mismo idioma. La de este PC y unas cuantas
    /// elegidas: lo que se prueba no depende de dónde corra.
    #[test]
    fn the_clock_says_what_windows_says() {
        use windows::Win32::Foundation::SYSTEMTIME;
        use windows::Win32::Globalization::{
            GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS, LOCALE_SMONTHDAY, LOCALE_SSHORTTIME,
            TIME_FORMAT_FLAGS,
        };
        let japanese = Lang::from_tag("ja-JP").expect("el japonés va en el exe");
        let user = user_locale_name().unwrap_or_default();
        let both = [Lang::EN, Lang::ES, japanese]
            .into_iter()
            .flat_map(|l| ["", "en-US", "en-GB", "es-ES", "ja-JP"].map(|r| (l, r)));
        for (lang, region) in both {
            let _l = i18n::scoped(lang);
            let _f = notchi_core::locale::scoped(Formats::from_system(system_nls(region), lang));
            let tag = HSTRING::from(region);
            let loc = if region.is_empty() { USER_LOCALE } else { PCWSTR(tag.as_ptr()) };
            let names = if locale().is_null() { user.as_str() } else { lang.nls() };
            let same_names = names == if region.is_empty() { user.as_str() } else { region };
            for (month, day, hour, minute) in [(1u8, 1u8, 0u8, 0u8), (12, 22, 18, 5), (6, 30, 12, 59), (11, 3, 9, 5)] {
                let t = LocalDateTime {
                    year: 2026,
                    month,
                    day,
                    hour,
                    minute,
                    second: 7,
                };
                let st = SYSTEMTIME {
                    wYear: 2026,
                    wMonth: month as u16,
                    wDay: day as u16,
                    wHour: hour as u16,
                    wMinute: minute as u16,
                    wSecond: 7,
                    ..Default::default()
                };
                let mut buf = [0u16; 96];
                let pattern = HSTRING::from(locale_text(loc, LOCALE_SSHORTTIME));
                let n = unsafe { GetTimeFormatEx(loc, TIME_FORMAT_FLAGS(0), Some(&st), PCWSTR(pattern.as_ptr()), Some(&mut buf)) };
                assert_eq!(Some(&*time_short(&t)), utf16_to_string(&buf, n).as_deref());
                let mut date = |picture: Option<&str>| {
                    let p = picture.map(HSTRING::from);
                    let (flags, p) = match &p {
                        Some(p) => (ENUM_DATE_FORMATS_FLAGS(0), PCWSTR(p.as_ptr())),
                        None => (DATE_SHORTDATE, PCWSTR::null()),
                    };
                    let n = unsafe { GetDateFormatEx(loc, flags, Some(&st), p, Some(&mut buf), PCWSTR::null()) };
                    utf16_to_string(&buf, n).unwrap()
                };
                let month_day = locale_text(loc, LOCALE_SMONTHDAY);
                assert_eq!(*date_short(&t), *date(None));
                assert_eq!(*date_long(&t, DateFormat::Numeric), *date(None));
                if !same_names {
                    continue;
                }
                assert_eq!(*date_long(&t, DateFormat::Full), *date(Some(&format!("dddd, {month_day}"))));
                // Windows no tiene un patrón para la corta: va en el orden del
                // suyo de día y mes, "Thu Jan 1" en EE. UU. y "Thu 1 Jan" en
                // el Reino Unido.
                let short = if month_day.find('M') < month_day.find('d') {
                    "ddd MMM d"
                } else {
                    "ddd d MMM"
                };
                assert_eq!(*date_long(&t, DateFormat::Short), *date(Some(short)), "{region}");
                assert_eq!(*date_long(&t, DateFormat::DayMonth), *date(Some(&month_day)));
            }
        }
    }

    #[test]
    fn other_formats_never_leave_the_old_text() {
        use notchi_core::locale::{scoped, Overrides};
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let with = |o: Overrides| scoped(Formats::es_es().with_overrides(&o));
        for _ in 0..2 {
            for (h24, time, seconds) in [(true, "18:55", "18:55:09"), (false, "6:55 p. m.", "6:55:09 p. m.")] {
                let _f = with(Overrides {
                    h24: Some(h24),
                    ..Default::default()
                });
                assert_eq!((&*time_short(&t), &*time_seconds(&t)), (time, seconds));
            }
            let _f = with(Overrides {
                date_pattern: Some("yyyy-MM-dd".into()),
                ..Default::default()
            });
            assert_eq!(&*date_short(&t), "2026-10-27");
            assert_eq!(&*date_long(&t, DateFormat::Custom), "2026-10-27");
            assert_eq!(&*date_numeric(&t), "27/10/2026");
        }
    }

    #[test]
    fn a_chosen_region_speaks_for_windows() {
        let _es = i18n::scoped(Lang::ES);
        let ja = system_nls("ja-JP");
        assert_eq!((ja.user_locale.as_str(), ja.short_date.as_str()), ("ja-JP", "yyyy/MM/dd"));
        assert_eq!(ja.days[1], "lunes", "los nombres, en el idioma de la interfaz");
        assert_eq!(ja.month_day, "MMMM d", "en el orden de allí, sin sus palabras");
        let us = system_nls("en-US");
        assert_eq!((us.decimal.as_str(), us.measure), (".", 1));
        // El fin de semana sale del país de la etiqueta.
        let sa = Formats::from_system(system_nls("ar-SA"), Lang::ES);
        assert_eq!(sa.workdays & 0b110_0000, 0, "viernes y sábado");
        // Una que no existe es la de Windows: la regional, no la del idioma.
        for tag in ["", "esto no es una región", "zz_ZZ"] {
            assert_eq!(system_nls(tag), system_nls(""), "{tag}");
        }
    }

    #[test]
    fn windows_lists_its_regions_by_name() {
        let list = regions();
        assert!(list.len() > 100, "{}", list.len());
        assert!(list.iter().all(|(tag, name)| tag.contains('-') || !name.is_empty()));
        assert!(list.iter().any(|(tag, _)| tag == "ja-JP"));
        assert!(list.is_sorted_by(|a, b| compare(&a.1, &b.1).is_le()));
        assert_eq!(region_name("zz-tag"), region_name("zz-tag"));
    }

    #[test]
    fn windows_tells_the_formats_of_its_locale() {
        let nls = system_nls("");
        assert!(!nls.locale.is_empty());
        assert!(nls.days.iter().chain(&nls.months).all(|s| !s.is_empty()), "{nls:?}");
        assert!(nls.months_genitive.iter().all(|s| !s.is_empty()));
        assert!(!nls.short_time.is_empty() && !nls.long_date.is_empty() && !nls.month_day.is_empty());
        assert!(nls.first_day <= 6);
        assert!(!nls.decimal.is_empty());
        // `Nls::gather` pide lo mismo que dicen las constantes de winnls.h:
        // el lunes, enero, la hora corta y la agrupación (en este PC el
        // calendario es el gregoriano, así que salen de `LOCALE_S…`).
        use windows::Win32::Globalization::{LOCALE_SDAYNAME1, LOCALE_SGROUPING, LOCALE_SMONTHNAME1, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME};
        let loc = locale();
        assert_eq!(nls.days[1], locale_text(loc, LOCALE_SDAYNAME1));
        assert_eq!(nls.months[0], locale_text(loc, LOCALE_SMONTHNAME1));
        // La hora y la fecha, de la región del usuario (D247).
        assert_eq!(nls.short_time, locale_text(USER_LOCALE, LOCALE_SSHORTTIME));
        assert_eq!(nls.short_date, locale_text(USER_LOCALE, LOCALE_SSHORTDATE));
        // Lo de la región, de la configuración regional del usuario aunque
        // la interfaz hable otro idioma.
        use windows::Win32::Globalization::{LOCALE_IFIRSTDAYOFWEEK, LOCALE_IMEASURE};
        assert_eq!(nls.grouping, locale_text(PCWSTR::null(), LOCALE_SGROUPING));
        assert_eq!(nls.measure.to_string(), locale_text(PCWSTR::null(), LOCALE_IMEASURE));
        assert_eq!(nls.first_day.to_string(), locale_text(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK));
        assert_eq!(Some(nls.user_locale.clone()), user_locale_name());
        // Lo que sale se puede formatear.
        let f = notchi_core::locale::Formats::from_system(nls, i18n::lang());
        let d = notchi_core::datetime::Date {
            year: 2026,
            month: 10,
            day: 28,
        };
        assert!(f.date(&f.day_month(), d).contains("28") || f.digits("28") != "28");
    }

    #[test]
    fn windows_sorts_names_without_case_and_numbers_as_numbers() {
        use std::cmp::Ordering;
        assert_eq!(compare("Mando 2", "mando 10"), Ordering::Less);
        assert_eq!(compare("ratón", "Ratón"), Ordering::Equal);
        assert_eq!(compare("Auriculares", "teclado"), Ordering::Less);
    }

    #[test]
    fn date_short_names_the_day_and_year() {
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let s = date_short(&t);
        assert!(s.contains("27"), "{s}");
        assert!(s.contains("26"), "{s}");
    }

    #[test]
    fn a_frame_does_not_write_the_clock_again() {
        let _f = notchi_core::locale::scoped(Formats::es_es());
        let mut t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let all = |t: &LocalDateTime| {
            [
                time_short(t),
                date_short(t),
                date_long(t, DateFormat::Full),
                date_and_time(t, DateFormat::Full, Format::Full),
                time_seconds(t),
            ]
        };
        let first = all(&t);
        let same = |b: &[Rc<str>; 5]| [0, 1, 2, 3, 4].map(|i| Rc::ptr_eq(&first[i], &b[i]));
        assert_eq!(same(&all(&t)), [true; 5]);
        t.second = 10;
        assert_eq!(same(&all(&t)), [true, true, true, true, false], "solo los segundos");
        t.minute = 56;
        assert_eq!(same(&all(&t)), [false; 5]);
    }
}
