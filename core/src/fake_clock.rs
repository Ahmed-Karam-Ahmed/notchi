//! La hora simulada de una instancia de prueba (D285): `tools/verify.py` fija
//! con ella las 10:00 de un martes y sus pruebas valen a cualquier hora del
//! día. Echa a andar al arrancar y avanza al ritmo del reloj de verdad.
//!
//! Solo existe con `STABAR_HOME`: sin una carpeta de prueba, la variable no
//! cuenta, así que el Notchi de un usuario nunca tiene la hora falseada.

use crate::datetime::{Date, LocalDateTime};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FakeClock {
    /// La hora de salida, en segundos desde 1970-01-01 00:00 de su mismo reloj:
    /// sin zona horaria ni cambios de hora que la muevan.
    start: i64,
}

impl FakeClock {
    /// El de `now` (`2026-12-15T10:00:00`, exacto), si `isolated`: con carpeta
    /// de prueba. `None`, la hora de verdad.
    pub fn new(isolated: bool, now: Option<&str>) -> Option<FakeClock> {
        let (day, time) = now.filter(|_| isolated)?.split_once('T')?;
        let day = Date::parse(day)?;
        let mut parts = time
            .split(':')
            .map(|p| (p.len() == 2 && p.bytes().all(|c| c.is_ascii_digit())).then(|| p.parse::<i64>().ok())?);
        let (hour, minute, second) = (parts.next()??, parts.next()??, parts.next()??);
        let ok = parts.next().is_none() && hour < 24 && minute < 60 && second < 60;
        ok.then_some(FakeClock {
            start: day.days() * 86_400 + hour * 3600 + minute * 60 + second,
        })
    }

    /// La hora local cuando han pasado `elapsed` desde el arranque.
    pub fn local(&self, elapsed: Duration) -> LocalDateTime {
        let t = self.start + elapsed.as_secs() as i64;
        let (day, secs) = (Date::from_days(t.div_euclid(86_400)), t.rem_euclid(86_400));
        LocalDateTime {
            year: day.year,
            month: day.month,
            day: day.day,
            hour: (secs / 3600) as u8,
            minute: (secs / 60 % 60) as u8,
            second: (secs % 60) as u8,
        }
    }

    /// Lo mismo en segundos con fracción, como el reloj de pared.
    pub fn wall(&self, elapsed: Duration) -> f64 {
        self.start as f64 + elapsed.as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u8, hour: u8, minute: u8, second: u8) -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month: 12,
            day,
            hour,
            minute,
            second,
        }
    }

    #[test]
    fn without_a_test_folder_there_is_no_fake_clock() {
        assert_eq!(
            FakeClock::new(false, Some("2026-12-15T10:00:00")),
            None,
            "la hora de un usuario es siempre la de Windows"
        );
        assert_eq!(FakeClock::new(false, None), None);
        assert_eq!(FakeClock::new(true, None), None, "una instancia de prueba que no la pide, tampoco");
        assert!(FakeClock::new(true, Some("2026-12-15T10:00:00")).is_some());
    }

    #[test]
    fn it_starts_at_the_given_time_and_runs_at_the_real_pace() {
        let clock = FakeClock::new(true, Some("2026-12-15T10:00:00")).unwrap();
        assert_eq!(clock.local(Duration::ZERO), at(15, 10, 0, 0));
        assert_eq!(clock.local(Duration::from_millis(61_900)), at(15, 10, 1, 1));
        assert_eq!(clock.local(Duration::from_secs(14 * 3600)), at(16, 0, 0, 0), "cruza la medianoche");
        assert_eq!(clock.local(Duration::from_secs(17 * 86_400)).year, 2027);
    }

    #[test]
    fn the_wall_clock_goes_with_it() {
        // Segundos desde 1970 de esa hora como si fuera UTC: ni la zona ni un
        // cambio de hora la mueven.
        let clock = FakeClock::new(true, Some("1970-01-02T00:00:05")).unwrap();
        assert_eq!(clock.wall(Duration::ZERO), 86_405.0);
        assert_eq!(clock.wall(Duration::from_millis(1_500)), 86_406.5);
    }

    #[test]
    fn what_is_not_a_time_is_not_taken() {
        for bad in [
            "",
            "hoy",
            "2026-12-15",
            "2026-12-15 10:00:00",
            "2026-02-30T10:00:00",
            "2026-12-15T24:00:00",
            "2026-12-15T10:60:00",
            "2026-12-15T10:00:00Z",
            "2026-12-15T10:00",
            "2026-12-15T+1:00:00",
        ] {
            assert_eq!(FakeClock::new(true, Some(bad)), None, "{bad:?}");
        }
    }
}
