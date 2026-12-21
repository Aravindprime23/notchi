//! Calendar helpers. The Windows layer supplies the local wall-clock time
//! (`GetLocalTime`); everything here is pure arithmetic. La hora y la fecha
//! visibles las formatea Windows (`winfmt`), así que aquí no hay formatos de reloj.

use serde::{Deserialize, Serialize};

/// Una hora local. Ordena en el tiempo: los campos van de año a segundo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8, // 1..=12
    pub day: u8,   // 1..=31
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalDateTime {
    /// Si es una hora que existe: mes 1–12, un día de ese mes, hora 0–23 y
    /// minuto y segundo 0–59. Las de un archivo editado a mano pueden no
    /// serlo (D77).
    pub fn is_valid(&self) -> bool {
        (1..=12).contains(&self.month)
            && (1..=days_in_month(self.year, self.month)).contains(&self.day)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
    }

    /// 0 = Sunday … 6 = Saturday.
    pub fn weekday(&self) -> u8 {
        weekday_from_days(days_from_civil(self.year, self.month, self.day))
    }
    /// `YYYY-MM-DD`, used as the key for daily logs.
    pub fn day_key(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    /// Minutes since local midnight.
    pub fn minute_of_day(&self) -> u32 {
        self.hour as u32 * 60 + self.minute as u32
    }
    /// The same wall-clock day shifted by `delta` days.
    pub fn add_days(&self, delta: i64) -> LocalDateTime {
        let (y, m, d) = civil_from_days(days_from_civil(self.year, self.month, self.day) + delta);
        LocalDateTime {
            year: y,
            month: m,
            day: d,
            ..*self
        }
    }

    /// La misma hora `m` minutos después (o antes), cruzando la medianoche
    /// y los meses; los segundos no cambian.
    pub fn add_minutes(&self, m: i64) -> LocalDateTime {
        let total = days_from_civil(self.year, self.month, self.day) * 1440 + self.minute_of_day() as i64 + m;
        let mut t = at_minute(Date::from_days(total.div_euclid(1440)), total.rem_euclid(1440) as u16);
        t.second = self.second;
        t
    }
}

/// El día `day` a los `minute` minutos desde medianoche, segundo 0.
pub fn at_minute(day: Date, minute: u16) -> LocalDateTime {
    LocalDateTime {
        year: day.year,
        month: day.month,
        day: day.day,
        hour: (minute / 60) as u8,
        minute: (minute % 60) as u8,
        second: 0,
    }
}

/// Un día del calendario, sin hora: el de una tarea (`data.json` v3, D57).
/// Se guarda como texto `"2026-10-28"`. Ordena por fecha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Date {
    /// El día de una hora local.
    pub fn of(t: &LocalDateTime) -> Date {
        Date {
            year: t.year,
            month: t.month,
            day: t.day,
        }
    }

    /// `"YYYY-MM-DD"` exacto y con un día que existe.
    pub fn parse(s: &str) -> Option<Date> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |r: std::ops::Range<usize>| -> Option<u32> {
            let part = s.get(r)?;
            part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())?
        };
        let (year, month, day) = (num(0..4)? as i32, num(5..7)? as u8, num(8..10)? as u8);
        ((1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)).then_some(Date { year, month, day })
    }

    /// Días desde 1970-01-01.
    pub fn days(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    pub fn from_days(z: i64) -> Date {
        let (year, month, day) = civil_from_days(z);
        Date { year, month, day }
    }

    pub fn add_days(self, n: i64) -> Date {
        Date::from_days(self.days() + n)
    }

    /// 0 = domingo … 6 = sábado.
    pub fn weekday(self) -> u8 {
        weekday_from_days(self.days())
    }
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl From<Date> for String {
    fn from(d: Date) -> String {
        d.to_string()
    }
}

impl TryFrom<String> for Date {
    type Error = String;
    fn try_from(s: String) -> Result<Date, String> {
        Date::parse(&s).ok_or_else(|| format!("not a date (YYYY-MM-DD): {s}"))
    }
}

/// Las seis semanas que muestra el calendario de un mes, de lunes a domingo,
/// desde el lunes de la semana del día 1.
pub fn month_grid(year: i32, month: u8) -> [Date; 42] {
    let first = Date { year, month, day: 1 };
    // Días desde el lunes: el domingo (0) es el séptimo día de la semana.
    let back = (first.weekday() as i64 + 6) % 7;
    let start = first.days() - back;
    std::array::from_fn(|i| Date::from_days(start + i as i64))
}

/// El mes `delta` meses después (o antes) de `year`-`month`.
pub fn add_months(year: i32, month: u8, delta: i32) -> (i32, u8) {
    let m = year as i64 * 12 + (month as i64 - 1) + delta as i64;
    (m.div_euclid(12) as i32, (m.rem_euclid(12) + 1) as u8)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's algorithm).
pub fn days_from_civil(y: i32, m: u8, d: u8) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// 0 = Sunday.
pub fn weekday_from_days(z: i64) -> u8 {
    (if z >= -4 { (z + 4) % 7 } else { (z + 5) % 7 + 6 }) as u8
}

pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// "3:07", "1:02:03" (negative values clamp to 0).
pub fn fmt_duration(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Countdown "24:59" — rounds up so a timer shows 25:00 at start and 0:00 only at the end.
pub fn fmt_countdown(secs: f64) -> String {
    let s = secs.max(0.0).ceil() as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip() {
        for z in [-800_000i64, -1, 0, 1, 19_000, 20_385, 2_000_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
    }

    #[test]
    fn known_weekday() {
        // 24 Oct 2026 is a Saturday.
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 24,
            ..Default::default()
        };
        assert_eq!(t.weekday(), 6);
        // 1 Jan 1970 was a Thursday.
        assert_eq!(weekday_from_days(0), 4);
    }

    #[test]
    fn add_days_crosses_months_and_leap_years() {
        let t = LocalDateTime {
            year: 2028,
            month: 2,
            day: 28,
            ..Default::default()
        };
        assert_eq!(t.add_days(1).day_key(), "2028-02-29");
        assert_eq!(t.add_days(2).day_key(), "2028-03-01");
        assert_eq!(t.add_days(-59).day_key(), "2027-12-31");
    }

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn date_parses_and_prints() {
        assert_eq!(Date::parse("2026-10-28"), Some(d(2026, 10, 28)));
        assert_eq!(d(2026, 10, 28).to_string(), "2026-10-28");
        assert_eq!(Date::parse("2028-02-29"), Some(d(2028, 2, 29)));
        assert_eq!(Date::parse("2026-02-30"), None);
        assert_eq!(Date::parse("2026-13-01"), None);
        assert_eq!(Date::parse("x"), None);
        assert_eq!(Date::parse("2026-1-5"), None);
    }

    #[test]
    fn date_serializes_as_text() {
        let s = serde_json::to_string(&d(2026, 10, 28)).unwrap();
        assert_eq!(s, "\"2026-10-28\"");
        assert_eq!(serde_json::from_str::<Date>(&s).unwrap(), d(2026, 10, 28));
        assert!(serde_json::from_str::<Date>("\"2026-02-30\"").is_err());
    }

    #[test]
    fn date_arithmetic_and_weekday() {
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 23,
            minute: 59,
            second: 0,
        };
        assert_eq!(Date::of(&t), d(2026, 10, 28));
        assert_eq!(d(2026, 10, 28).add_days(4), d(2026, 11, 1));
        assert_eq!(Date::from_days(d(2026, 10, 28).days()), d(2026, 10, 28));
        // El 28 de octubre de 2026 es miércoles.
        assert_eq!(d(2026, 10, 28).weekday(), 3);
        assert!(d(2026, 10, 28) < d(2026, 11, 1) && d(2025, 12, 31) < d(2026, 1, 1));
    }

    #[test]
    fn local_times_order_and_add_minutes() {
        let t = |y, mo, d, h, mi| LocalDateTime {
            year: y,
            month: mo,
            day: d,
            hour: h,
            minute: mi,
            second: 0,
        };
        assert_eq!(t(2026, 10, 28, 23, 55).add_minutes(10), t(2026, 10, 29, 0, 5));
        assert_eq!(t(2026, 12, 31, 23, 59).add_minutes(1), t(2027, 1, 1, 0, 0));
        assert_eq!(t(2026, 10, 28, 0, 5).add_minutes(-10), t(2026, 10, 27, 23, 55));
        assert_eq!(at_minute(d(2026, 10, 28), 545), t(2026, 10, 28, 9, 5));
        assert!(t(2026, 10, 28, 23, 55) < t(2026, 10, 29, 0, 5));
        assert!(t(2026, 10, 28, 9, 5) < t(2026, 10, 28, 9, 6));
    }

    #[test]
    fn month_grid_starts_on_monday() {
        let g = month_grid(2026, 10);
        assert_eq!(g[0], d(2026, 9, 28));
        assert_eq!(g[3], d(2026, 10, 1));
        assert_eq!(g[41], d(2026, 11, 8));
        // Un mes que empieza en lunes no deja una semana vacía delante.
        assert_eq!(month_grid(2026, 6)[0], d(2026, 6, 1));
    }

    #[test]
    fn add_months_wraps_years() {
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(add_months(2026, 10, 0), (2026, 10));
        assert_eq!(add_months(2026, 10, -22), (2024, 12));
    }

    #[test]
    fn formats() {
        assert_eq!(fmt_duration(187.9), "3:07");
        assert_eq!(fmt_duration(3723.0), "1:02:03");
        assert_eq!(fmt_countdown(1500.0), "25:00");
        assert_eq!(fmt_countdown(1499.2), "25:00");
        assert_eq!(fmt_countdown(0.0), "00:00");
    }
}
