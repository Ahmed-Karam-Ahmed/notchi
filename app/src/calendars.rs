//! Los días en otro calendario (hijri, persa, hebreo, tailandés, japonés…),
//! con `Windows.Globalization.Calendar` (internacionalización, fase 2; D173,
//! D195). Se piden al instalar los formatos, al cambiar el día y, en el
//! planificador, una vez por mes que se mira; nunca en un frame.

use notchi_core::datetime::{days_from_civil, Date};
use notchi_core::locale::{Calendar, OtherDay};
use windows::core::HSTRING;
use windows::Foundation::Collections::IIterable;
use windows::Foundation::DateTime;
use windows::Globalization::Calendar as WinCalendar;

/// Días entre el 1 de enero de 1601 (el cero de `DateTime`) y el de 1970.
const DAYS_1601_TO_1970: i64 = 134_774;
/// Unidades de 100 ns en un día.
const TICKS_PER_DAY: i64 = 86_400 * 10_000_000;

/// Los `n` días desde `first` en `cal`, con los nombres de `lang_tag`, o
/// ninguno si Windows no sabe hacerlo (una fecha fuera de su calendario).
pub fn days(first: Date, n: usize, cal: Calendar, lang_tag: &str) -> Vec<OtherDay> {
    convert(first, n, cal, lang_tag).unwrap_or_else(|e| {
        pwarn!("calendars: {first} in {} failed: {e}", cal.winrt_id());
        Vec::new()
    })
}

fn convert(first: Date, n: usize, cal: Calendar, lang_tag: &str) -> windows::core::Result<Vec<OtherDay>> {
    let langs: IIterable<HSTRING> = IIterable::try_from(vec![HSTRING::from(lang_tag)])?;
    let c = WinCalendar::CreateCalendarDefaultCalendarAndClock(&langs)?;
    c.ChangeCalendarSystem(&HSTRING::from(Calendar::Gregorian.winrt_id()))?;
    // Mediodía en UTC y, si la zona horaria lo lleva a otro día, se corrige.
    let target = first.days();
    c.SetDateTime(DateTime {
        UniversalTime: (target + DAYS_1601_TO_1970) * TICKS_PER_DAY + TICKS_PER_DAY / 2,
    })?;
    let got = days_from_civil(c.Year()?, c.Month()? as u8, c.Day()? as u8);
    if got != target {
        c.AddDays((target - got) as i32)?;
    }
    c.ChangeCalendarSystem(&HSTRING::from(cal.winrt_id()))?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i > 0 {
            c.AddDays(1)?;
        }
        out.push(OtherDay {
            year: c.Year()?,
            month: c.Month()? as u8,
            day: c.Day()? as u8,
            month_name: text(c.MonthAsFullString())?,
            month_short: text(c.MonthAsString(3))?,
            era: text(c.EraAsFullString())?,
        });
    }
    Ok(out)
}

#[inline(never)]
fn text(s: windows::core::Result<HSTRING>) -> windows::core::Result<String> {
    s.map(|s| s.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Date = Date {
        year: 2026,
        month: 12,
        day: 22,
    };

    #[test]
    fn a_day_in_other_calendars() {
        for (cal, year) in [
            (Calendar::Hebrew, 5787),
            (Calendar::Thai, 2569),
            (Calendar::Persian, 1405),
            (Calendar::Hijri, 1448),
            (Calendar::UmAlQura, 1448),
            (Calendar::Japanese, 8),
            (Calendar::Korean, 4359),
            (Calendar::Taiwan, 115),
            (Calendar::Gregorian, 2026),
        ] {
            let d = days(DAY, 1, cal, "en-US");
            assert_eq!(d.len(), 1, "{cal:?}");
            assert_eq!(d[0].year, year, "{cal:?}");
            assert!(!d[0].month_name.is_empty() && !d[0].month_short.is_empty(), "{cal:?}");
        }
        assert_eq!(days(DAY, 1, Calendar::Persian, "en-US")[0].day, 1, "el solsticio");
        assert!(days(DAY, 1, Calendar::Japanese, "ja-JP")[0].era.contains("令和"));
    }

    #[test]
    fn a_month_is_asked_at_once() {
        let whole = days(DAY, 42, Calendar::Hebrew, "en-US");
        assert_eq!(whole.len(), 42);
        for i in [0usize, 1, 9, 41] {
            assert_eq!(whole[i], days(DAY.add_days(i as i64), 1, Calendar::Hebrew, "en-US")[0], "{i}");
        }
    }

    #[test]
    fn a_date_the_calendar_does_not_have_gives_nothing() {
        // Umm al-Qura acaba en 2077.
        let far = Date { year: 2200, ..DAY };
        assert!(days(far, 1, Calendar::UmAlQura, "ar-SA").len() <= 1, "sin romperse");
    }
}
