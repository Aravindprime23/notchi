//! Las reglas de repetición de una tarea (spec del planificador, 6.3): cada
//! día, días laborables, cada semana (el mismo día de la semana) y cada mes
//! (el mismo día del mes; los meses sin ese día usan el último).

use crate::datetime::{days_in_month, Date};
use crate::todo::Repeat;

/// La regla de una tarea repetida: su regla, su día (`anchor`) y el día del
/// mes al que vuelve "Every month".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub repeat: Repeat,
    pub anchor: Date,
    pub month_day: u8,
}

/// Lunes a viernes (`Date::weekday`: 0 = domingo).
fn is_weekday(day: Date) -> bool {
    (1..=5).contains(&day.weekday())
}

impl Rule {
    /// El día del mes en que cae "Every month" en `year`-`month`.
    fn month_day_in(&self, year: i32, month: u8) -> u8 {
        self.month_day.min(days_in_month(year, month))
    }

    /// Si la regla cae en `day` (sin mirar si es antes del ancla).
    pub fn occurs_on(&self, day: Date) -> bool {
        match self.repeat {
            Repeat::Never => day == self.anchor,
            Repeat::Daily => true,
            Repeat::Weekdays => is_weekday(day),
            Repeat::Weekly => day.weekday() == self.anchor.weekday(),
            Repeat::Monthly => day.day == self.month_day_in(day.year, day.month),
        }
    }

    /// La última ocurrencia estrictamente antes de `before`: deshacer una
    /// marca vuelve a ella (D76).
    pub fn prev_before(&self, before: Date) -> Date {
        match self.repeat {
            Repeat::Never | Repeat::Daily => before.add_days(-1),
            Repeat::Weekdays => (1..=3)
                .map(|n| before.add_days(-n))
                .find(|d| is_weekday(*d))
                .unwrap_or(before.add_days(-1)),
            Repeat::Weekly => {
                let back = (before.weekday() as i64 + 7 - self.anchor.weekday() as i64) % 7;
                before.add_days(-(if back == 0 { 7 } else { back }))
            }
            Repeat::Monthly => {
                let this = self.month_day_in(before.year, before.month);
                if this < before.day {
                    Date { day: this, ..before }
                } else {
                    let (year, month) = crate::datetime::add_months(before.year, before.month, -1);
                    Date {
                        year,
                        month,
                        day: self.month_day_in(year, month),
                    }
                }
            }
        }
    }

    /// La primera ocurrencia estrictamente después de `after`.
    pub fn next_after(&self, after: Date) -> Date {
        match self.repeat {
            Repeat::Never | Repeat::Daily => after.add_days(1),
            Repeat::Weekdays => (1..=3)
                .map(|n| after.add_days(n))
                .find(|d| is_weekday(*d))
                .unwrap_or(after.add_days(1)),
            Repeat::Weekly => {
                let ahead = (self.anchor.weekday() as i64 + 7 - after.weekday() as i64) % 7;
                after.add_days(if ahead == 0 { 7 } else { ahead })
            }
            Repeat::Monthly => {
                let this = self.month_day_in(after.year, after.month);
                if this > after.day {
                    Date { day: this, ..after }
                } else {
                    let (year, month) = crate::datetime::add_months(after.year, after.month, 1);
                    Date {
                        year,
                        month,
                        day: self.month_day_in(year, month),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    fn rule(repeat: Repeat, anchor: Date) -> Rule {
        Rule {
            repeat,
            anchor,
            month_day: anchor.day,
        }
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
        let r = Rule {
            repeat: Repeat::Monthly,
            anchor: d(2026, 11, 30),
            month_day: 31,
        };
        assert_eq!(r.prev_before(d(2026, 11, 30)), d(2026, 10, 31));
        assert_eq!(r.prev_before(d(2027, 3, 31)), d(2027, 2, 28));
        assert_eq!(r.prev_before(d(2027, 1, 31)), d(2026, 12, 31));
        // Desde la mitad del mes, la ocurrencia de ese mismo mes.
        assert_eq!(rule(Repeat::Monthly, d(2026, 10, 1)).prev_before(d(2026, 10, 15)), d(2026, 10, 1));
    }

    #[test]
    fn occurs_on_matches_the_rule() {
        let any = d(2026, 10, 28);
        assert!(!rule(Repeat::Weekdays, any).occurs_on(d(2026, 10, 31)));
        assert!(rule(Repeat::Weekdays, any).occurs_on(d(2026, 10, 30)));
        assert!(rule(Repeat::Weekly, any).occurs_on(d(2026, 11, 4)));
        assert!(!rule(Repeat::Weekly, any).occurs_on(d(2026, 11, 5)));
        let r = Rule {
            repeat: Repeat::Monthly,
            anchor: d(2026, 10, 31),
            month_day: 31,
        };
        assert!(r.occurs_on(d(2026, 11, 30)));
        assert!(!r.occurs_on(d(2026, 11, 29)));
        assert!(rule(Repeat::Daily, any).occurs_on(d(2026, 11, 29)));
        assert!(rule(Repeat::Never, any).occurs_on(any));
        assert!(!rule(Repeat::Never, any).occurs_on(d(2026, 10, 29)));
    }
}
