//! Las reglas de repetición de una tarea (spec del planificador, 6.3, y de
//! "Tareas sin corsé", 1): cada N días, semanas o meses desde el día de la
//! tarea. Con semanas, en los días que diga una máscara; con meses, el mismo
//! día del mes (los meses sin ese día usan el último). Las repeticiones de
//! siempre (cada día, laborables, cada semana y cada mes) son casos de la
//! misma regla y dan las mismas fechas que cuando tenían su propio código.

use crate::datetime::{add_months, days_in_month, Date};
use crate::todo::{Custom, Repeat, Unit};

/// Lo que las reglas toman de los formatos del usuario (D173). Pedirlos
/// cuesta un cerrojo: quien recorre muchas tareas los pide una vez.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Week {
    /// El primer día de la semana (0 = domingo).
    pub first_day: u8,
    /// Los laborables (bit 0 = domingo).
    pub workdays: u8,
}

impl Week {
    pub fn current() -> Week {
        let f = crate::locale::current();
        Week {
            first_day: f.first_day,
            workdays: f.workdays,
        }
    }
}

/// La regla de una tarea repetida. El día de la tarea (`anchor`) es su
/// período 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    unit: Unit,
    /// Cada cuántos períodos; 1 o más.
    every: i64,
    /// Los días de la semana (bit 0 = domingo); solo con semanas, y nunca 0.
    days: u8,
    anchor: Date,
    /// El día del mes al que vuelve; solo con meses.
    month_day: u8,
    /// El primer día de la semana del usuario.
    first_day: u8,
}

impl Rule {
    /// La regla de `repeat` (la de `custom` si es a medida) desde `anchor`,
    /// que vuelve al día `month_day` del mes. `None` si no se repite.
    pub fn new(repeat: Repeat, custom: &Custom, anchor: Date, month_day: u8, week: Week) -> Option<Rule> {
        let own_day = 1 << anchor.weekday();
        let (unit, every, days) = match repeat {
            Repeat::Never => return None,
            Repeat::Daily => (Unit::Day, 1, 0),
            // Los laborables de la región de Windows o los del usuario (D173).
            Repeat::Weekdays => (Unit::Week, 1, week.workdays & 0x7F),
            Repeat::Weekly => (Unit::Week, 1, own_day),
            Repeat::Monthly => (Unit::Month, 1, 0),
            Repeat::Custom => (custom.unit, custom.every.max(1), custom.days & 0x7F),
        };
        Some(Rule {
            unit,
            every: every.into(),
            days: if days == 0 { own_day } else { days },
            anchor,
            month_day,
            first_day: week.first_day,
        })
    }

    /// El primer día de la semana de `day`, en días desde 1970.
    fn week_start(&self, day: Date) -> i64 {
        day.days() - (day.weekday() as i64 + 7 - self.first_day as i64) % 7
    }

    /// Cuántos períodos hay del ancla a `day`.
    fn period(&self, day: Date) -> i64 {
        match self.unit {
            Unit::Day => day.days() - self.anchor.days(),
            Unit::Week => (self.week_start(day) - self.week_start(self.anchor)) / 7,
            Unit::Month => (day.year as i64 - self.anchor.year as i64) * 12 + day.month as i64 - self.anchor.month as i64,
        }
    }

    /// Los días de la regla en el período `p`, de menor a mayor: su primer
    /// día posible y una máscara (bit `i` = ese día más `i`).
    fn days_of(&self, p: i64) -> (i64, u8) {
        match self.unit {
            Unit::Day => (self.anchor.days() + p, 1),
            Unit::Week => {
                let turned = (0..7).filter(|i| self.days >> ((self.first_day + i) % 7) & 1 == 1);
                (self.week_start(self.anchor) + 7 * p, turned.fold(0, |m, i| m | 1 << i))
            }
            Unit::Month => {
                let (year, month) = add_months(self.anchor.year, self.anchor.month, p as i32);
                let day = self.month_day.min(days_in_month(year, month));
                (Date { year, month, day }.days(), 1)
            }
        }
    }

    /// Si la regla cae en `day` (sin mirar si es antes del ancla).
    pub fn occurs_on(&self, day: Date) -> bool {
        let p = self.period(day);
        if p % self.every != 0 {
            return false;
        }
        let (start, mask) = self.days_of(p);
        (0..7).contains(&(day.days() - start)) && mask >> (day.days() - start) & 1 == 1
    }

    /// La ocurrencia más cercana a `from`, sin contarlo, hacia delante o
    /// hacia atrás.
    fn step(&self, from: Date, forward: bool) -> Date {
        let day = from.days();
        // El período que toca justo antes de `from` o el suyo; si en él no
        // queda ninguna, la del siguiente (o el anterior) que toca.
        let p = self.period(from).div_euclid(self.every) * self.every;
        let near = |p: i64| {
            let (start, mask) = self.days_of(p);
            let mut days = (0..7).filter(|i| mask >> i & 1 == 1).map(|i| start + i);
            if forward {
                days.find(|d| *d > day)
            } else {
                days.rfind(|d| *d < day)
            }
        };
        let other = if forward { p + self.every } else { p - self.every };
        // Todo período tiene al menos un día, así que nunca faltan los dos.
        Date::from_days(near(p).or_else(|| near(other)).unwrap_or(day + if forward { 1 } else { -1 }))
    }

    /// La última ocurrencia estrictamente antes de `before`: deshacer una
    /// marca vuelve a ella (D76).
    pub fn prev_before(&self, before: Date) -> Date {
        self.step(before, false)
    }

    /// La primera ocurrencia estrictamente después de `after`.
    pub fn next_after(&self, after: Date) -> Date {
        self.step(after, true)
    }

    /// La ocurrencia `n` (1, la primera) después de `after`, sin pasar por
    /// todas: salta los períodos enteros y anda el resto (como mucho siete).
    pub fn nth_after(&self, after: Date, n: u32) -> Date {
        let first = self.next_after(after);
        let more = n.saturating_sub(1);
        let per_period = if self.unit == Unit::Week { self.days.count_ones() } else { 1 };
        let skip = (more / per_period) as i64 * self.every;
        let mut day = match self.unit {
            Unit::Day => first.add_days(skip),
            Unit::Week => first.add_days(7 * skip),
            Unit::Month => Date::from_days(self.days_of(self.period(first) + skip).0),
        };
        for _ in 0..more % per_period {
            day = self.next_after(day);
        }
        day
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    fn rule(repeat: Repeat, anchor: Date) -> Rule {
        Rule::new(repeat, &Custom::default(), anchor, anchor.day, Week::current()).unwrap()
    }

    fn every(every: u16, unit: Unit, days: &[u8], anchor: Date) -> Rule {
        let custom = Custom {
            every,
            unit,
            days: days.iter().fold(0, |m, d| m | 1 << d),
            ..Default::default()
        };
        Rule::new(Repeat::Custom, &custom, anchor, anchor.day, Week::current()).unwrap()
    }

    /// El código de las repeticiones de siempre antes de la regla única
    /// (`f292cbe`), para compararlo fecha a fecha.
    mod before {
        use super::*;

        fn is_weekday(day: Date) -> bool {
            crate::locale::current().is_workday(day.weekday())
        }

        fn month_day_in(month_day: u8, year: i32, month: u8) -> u8 {
            month_day.min(days_in_month(year, month))
        }

        pub fn occurs_on(repeat: Repeat, anchor: Date, month_day: u8, day: Date) -> bool {
            match repeat {
                Repeat::Weekdays => is_weekday(day),
                Repeat::Weekly => day.weekday() == anchor.weekday(),
                Repeat::Monthly => day.day == month_day_in(month_day, day.year, day.month),
                _ => true,
            }
        }

        pub fn prev_before(repeat: Repeat, anchor: Date, month_day: u8, before: Date) -> Date {
            match repeat {
                Repeat::Weekdays => (1..=7).map(|n| before.add_days(-n)).find(|d| is_weekday(*d)).unwrap(),
                Repeat::Weekly => {
                    let back = (before.weekday() as i64 + 7 - anchor.weekday() as i64) % 7;
                    before.add_days(if back == 0 { -7 } else { -back })
                }
                Repeat::Monthly => {
                    let this = month_day_in(month_day, before.year, before.month);
                    if this < before.day {
                        Date { day: this, ..before }
                    } else {
                        let (year, month) = add_months(before.year, before.month, -1);
                        let day = month_day_in(month_day, year, month);
                        Date { year, month, day }
                    }
                }
                _ => before.add_days(-1),
            }
        }

        pub fn next_after(repeat: Repeat, anchor: Date, month_day: u8, after: Date) -> Date {
            match repeat {
                Repeat::Weekdays => (1..=7).map(|n| after.add_days(n)).find(|d| is_weekday(*d)).unwrap(),
                Repeat::Weekly => {
                    let ahead = (anchor.weekday() as i64 + 7 - after.weekday() as i64) % 7;
                    after.add_days(if ahead == 0 { 7 } else { ahead })
                }
                Repeat::Monthly => {
                    let this = month_day_in(month_day, after.year, after.month);
                    if this > after.day {
                        Date { day: this, ..after }
                    } else {
                        let (year, month) = add_months(after.year, after.month, 1);
                        let day = month_day_in(month_day, year, month);
                        Date { year, month, day }
                    }
                }
                _ => after.add_days(1),
            }
        }
    }

    #[test]
    fn the_usual_repeats_fall_on_the_same_days_as_before() {
        use crate::locale::{scoped, Formats, Overrides};
        for (first_day, workdays) in [(1, 0b011_1110), (0, 0b001_1111), (6, 0b000_0010), (1, 0b111_1111)] {
            let _f = scoped(Formats::es_es().with_overrides(&Overrides {
                first_day: Some(first_day),
                workdays: Some(workdays),
                ..Default::default()
            }));
            for repeat in [Repeat::Daily, Repeat::Weekdays, Repeat::Weekly, Repeat::Monthly] {
                for anchor in [d(2026, 10, 28), d(2027, 1, 31), d(2028, 2, 29), d(2026, 11, 1), d(2026, 12, 30)] {
                    // El día del mes puede ser mayor que el de la fecha: un
                    // 31 que hoy cae en 28 o en 30 (D66).
                    for month_day in [anchor.day, 31] {
                        let r = Rule::new(repeat, &Custom::default(), anchor, month_day, Week::current()).unwrap();
                        for n in -800..1600 {
                            let day = anchor.add_days(n);
                            let what = format!("{repeat:?} desde {anchor} ({month_day}), {day}, semana {first_day}/{workdays:b}");
                            assert_eq!(r.occurs_on(day), before::occurs_on(repeat, anchor, month_day, day), "{what}");
                            assert_eq!(r.next_after(day), before::next_after(repeat, anchor, month_day, day), "{what}");
                            assert_eq!(r.prev_before(day), before::prev_before(repeat, anchor, month_day, day), "{what}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_n_days_counts_from_the_tasks_day() {
        let r = every(3, Unit::Day, &[], d(2026, 12, 23));
        assert_eq!(r.next_after(d(2026, 12, 23)), d(2026, 12, 26));
        // Atrasada cinco días: la siguiente de la serie, no tres días desde hoy.
        assert_eq!(r.next_after(d(2026, 12, 28)), d(2026, 12, 29));
        assert_eq!(r.next_after(d(2026, 12, 30)), d(2027, 1, 1));
        assert_eq!(r.prev_before(d(2026, 12, 29)), d(2026, 12, 26));
        assert_eq!(r.prev_before(d(2026, 12, 28)), d(2026, 12, 26));
        assert_eq!(r.prev_before(d(2026, 12, 23)), d(2026, 12, 20));
        assert!(r.occurs_on(d(2027, 1, 1)) && !r.occurs_on(d(2027, 1, 2)));
    }

    #[test]
    fn every_two_weeks_on_some_days_skips_the_week_between() {
        use crate::locale::{scoped, Formats, Overrides};
        // Miércoles 23; lunes y miércoles, una semana sí y otra no.
        let r = every(2, Unit::Week, &[1, 3], d(2026, 12, 23));
        assert!(r.occurs_on(d(2026, 12, 21)) && !r.occurs_on(d(2026, 12, 28)));
        assert_eq!(r.next_after(d(2026, 12, 23)), d(2027, 1, 4));
        assert_eq!(r.next_after(d(2027, 1, 4)), d(2027, 1, 6));
        assert_eq!(r.next_after(d(2027, 1, 6)), d(2027, 1, 18));
        assert_eq!(r.prev_before(d(2027, 1, 4)), d(2026, 12, 23));
        // Desde la semana que no toca, la siguiente que toca.
        assert_eq!(r.next_after(d(2026, 12, 30)), d(2027, 1, 4));
        assert_eq!(r.prev_before(d(2026, 12, 30)), d(2026, 12, 23));
        // El domingo es el primero o el último según la semana del usuario.
        let sunday = |first_day| {
            let _f = scoped(Formats::es_es().with_overrides(&Overrides {
                first_day: Some(first_day),
                ..Default::default()
            }));
            every(2, Unit::Week, &[0, 3], d(2026, 12, 27)).next_after(d(2026, 12, 27))
        };
        assert_eq!(sunday(0), d(2026, 12, 30));
        assert_eq!(sunday(1), d(2027, 1, 6));
    }

    #[test]
    fn every_n_months_keeps_its_day() {
        let r = every(3, Unit::Month, &[], d(2026, 11, 30));
        assert_eq!(r.next_after(d(2026, 11, 30)), d(2027, 2, 28));
        assert_eq!(r.next_after(d(2027, 2, 28)), d(2027, 5, 30));
        assert_eq!(r.prev_before(d(2027, 2, 28)), d(2026, 11, 30));
        assert!(!r.occurs_on(d(2026, 12, 30)));
        let yearly = every(12, Unit::Month, &[], d(2028, 2, 29));
        assert_eq!(yearly.next_after(d(2028, 2, 29)), d(2029, 2, 28));
        assert_eq!(yearly.next_after(d(2031, 5, 1)), d(2032, 2, 29));
    }

    #[test]
    fn stepping_and_jumping_agree() {
        for unit in [Unit::Day, Unit::Week, Unit::Month] {
            for n in [1, 2, 5, 365] {
                for days in [&[][..], &[1], &[0, 3, 6], &[0, 1, 2, 3, 4, 5, 6]] {
                    // El último ancla no cae en los días de la regla.
                    for anchor in [d(2026, 12, 23), d(2027, 1, 31), d(2026, 12, 25)] {
                        let r = every(n, unit, days, anchor);
                        // Desde el ancla y desde un día cualquiera de después.
                        for after in [anchor, anchor.add_days(11)] {
                            let mut day = after;
                            for i in 1..40 {
                                let next = r.next_after(day);
                                let which = format!("{i} de cada {n} {unit:?} {days:?} tras {after}, desde {anchor}");
                                assert_eq!(r.nth_after(after, i), next, "{which}");
                                assert!(next > day && r.occurs_on(next), "{next} tras {day}");
                                if r.occurs_on(day) {
                                    assert_eq!(r.prev_before(next), day);
                                }
                                day = next;
                            }
                        }
                    }
                }
            }
        }
        // Lo más que admite un archivo: no da la vuelta ni se queda colgado.
        let day = d(2026, 12, 23);
        assert!(every(365, Unit::Month, &[], day).nth_after(day, 998).year > 30_000);
    }

    #[test]
    fn what_never_repeats_has_no_rule() {
        assert_eq!(
            Rule::new(Repeat::Never, &Custom::default(), d(2026, 10, 28), 28, Week::current()),
            None
        );
    }

    #[test]
    fn monthly_keeps_its_day_across_short_months() {
        let r = rule(Repeat::Monthly, d(2027, 1, 31));
        assert_eq!(r.next_after(d(2027, 1, 31)), d(2027, 2, 28));
        assert_eq!(r.next_after(d(2027, 2, 28)), d(2027, 3, 31));
        assert_eq!(r.next_after(d(2027, 3, 31)), d(2027, 4, 30));
        assert_eq!(r.next_after(d(2027, 12, 31)), d(2028, 1, 31));
        assert_eq!(rule(Repeat::Monthly, d(2028, 1, 31)).next_after(d(2028, 1, 31)), d(2028, 2, 29));
        // Desde la mitad del mes, la ocurrencia de ese mismo mes.
        assert_eq!(rule(Repeat::Monthly, d(2026, 10, 1)).next_after(d(2026, 10, 15)), d(2026, 11, 1));
        assert_eq!(rule(Repeat::Monthly, d(2026, 10, 20)).next_after(d(2026, 10, 15)), d(2026, 10, 20));
    }

    #[test]
    fn weekly_and_weekdays_cross_weekends_and_years() {
        assert_eq!(rule(Repeat::Weekly, d(2026, 12, 30)).next_after(d(2026, 12, 30)), d(2027, 1, 6));
        assert_eq!(rule(Repeat::Weekly, d(2026, 10, 30)).next_after(d(2026, 10, 28)), d(2026, 10, 30));
        assert_eq!(rule(Repeat::Weekdays, d(2026, 10, 30)).next_after(d(2026, 10, 30)), d(2026, 11, 2));
        assert_eq!(rule(Repeat::Weekdays, d(2026, 10, 26)).next_after(d(2026, 10, 26)), d(2026, 10, 27));
        assert_eq!(rule(Repeat::Daily, d(2026, 12, 31)).next_after(d(2026, 12, 31)), d(2027, 1, 1));
    }

    #[test]
    fn prev_before_is_the_occurrence_before() {
        assert_eq!(rule(Repeat::Daily, d(2026, 10, 28)).prev_before(d(2027, 1, 1)), d(2026, 12, 31));
        assert_eq!(rule(Repeat::Weekdays, d(2026, 11, 2)).prev_before(d(2026, 11, 2)), d(2026, 10, 30));
        assert_eq!(rule(Repeat::Weekly, d(2026, 11, 6)).prev_before(d(2026, 11, 6)), d(2026, 10, 30));
        assert_eq!(rule(Repeat::Weekly, d(2027, 1, 6)).prev_before(d(2027, 1, 6)), d(2026, 12, 30));
        let r = Rule::new(Repeat::Monthly, &Custom::default(), d(2026, 11, 30), 31, Week::current()).unwrap();
        assert_eq!(r.prev_before(d(2026, 11, 30)), d(2026, 10, 31));
        assert_eq!(r.prev_before(d(2027, 3, 31)), d(2027, 2, 28));
        assert_eq!(r.prev_before(d(2027, 1, 31)), d(2026, 12, 31));
        // Desde la mitad del mes, la ocurrencia de ese mismo mes.
        assert_eq!(rule(Repeat::Monthly, d(2026, 10, 1)).prev_before(d(2026, 10, 15)), d(2026, 10, 1));
    }

    #[test]
    fn weekdays_follow_the_region_and_the_user() {
        use crate::locale::{scoped, Formats, Overrides};
        // Domingo a jueves (Arabia Saudí, Israel): el jueves 29 lleva al domingo 1.
        let sun_thu = Formats::es_es().with_overrides(&Overrides {
            workdays: Some(0b001_1111),
            ..Default::default()
        });
        let _f = scoped(sun_thu);
        let r = rule(Repeat::Weekdays, d(2026, 10, 29));
        assert_eq!(r.next_after(d(2026, 10, 29)), d(2026, 11, 1));
        assert!(r.occurs_on(d(2026, 11, 1)) && !r.occurs_on(d(2026, 10, 30)));
        assert_eq!(r.prev_before(d(2026, 11, 1)), d(2026, 10, 29));
        // Un solo laborable (el lunes): una semana entera hasta el siguiente.
        let _one = scoped(Formats::es_es().with_overrides(&Overrides {
            workdays: Some(0b000_0010),
            ..Default::default()
        }));
        let r = rule(Repeat::Weekdays, d(2026, 10, 26));
        assert_eq!(r.next_after(d(2026, 10, 26)), d(2026, 11, 2));
        assert_eq!(r.prev_before(d(2026, 11, 2)), d(2026, 10, 26));
    }

    #[test]
    fn occurs_on_matches_the_rule() {
        let any = d(2026, 10, 28);
        assert!(!rule(Repeat::Weekdays, any).occurs_on(d(2026, 10, 31)));
        assert!(rule(Repeat::Weekdays, any).occurs_on(d(2026, 10, 30)));
        assert!(rule(Repeat::Weekly, any).occurs_on(d(2026, 11, 4)));
        assert!(!rule(Repeat::Weekly, any).occurs_on(d(2026, 11, 5)));
        let r = Rule::new(Repeat::Monthly, &Custom::default(), d(2026, 10, 31), 31, Week::current()).unwrap();
        assert!(r.occurs_on(d(2026, 11, 30)));
        assert!(!r.occurs_on(d(2026, 11, 29)));
        assert!(rule(Repeat::Daily, any).occurs_on(d(2026, 11, 29)));
    }
}
