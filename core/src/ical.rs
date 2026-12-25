//! Lectura de un calendario iCalendar (RFC 5545), como el de la «dirección
//! secreta» de Google Calendar: los eventos que caen en una ventana de días,
//! con sus repeticiones ya calculadas y en hora local.
//!
//! Se entiende lo que Google escribe: `RRULE` diaria, semanal, mensual y
//! anual, `EXDATE`, cambios de una sola ocurrencia (`RECURRENCE-ID`),
//! eventos cancelados y `VTIMEZONE`. Lo que no se entiende se salta sin
//! perder el resto. La zona del PC la pone quien llama (`to_local`).

use crate::datetime::{add_months, days_in_month, Date, LocalDateTime};
use std::collections::{HashMap, HashSet};

const DAY_S: i64 = 86_400;
/// Filas como mucho de un calendario: un archivo raro no llena la memoria.
const MAX_ROWS: usize = 3000;
/// Un evento anterior a este año no se repite (sería recorrer siglos).
const MIN_YEAR: i32 = 1900;

/// Un evento en un día: uno de varios días da una fila por día.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub day: Date,
    /// Minutos desde medianoche; None si ocupa el día entero.
    pub time: Option<u16>,
    /// El minuto en que acaba, si acaba ese día.
    pub end: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    /// El nombre del calendario (`X-WR-CALNAME`).
    pub name: String,
    pub events: Vec<Event>,
}

// --------------------------------------------------------------- líneas

/// Une las líneas partidas: la que empieza por espacio o tabulador sigue a
/// la anterior.
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        match (line.strip_prefix([' ', '\t']), out.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => out.push(line.to_string()),
        }
    }
    out
}

struct Prop<'a> {
    name: String,
    params: &'a str,
    value: &'a str,
}

/// `NOMBRE;PARAM=X:valor`; los dos puntos entre comillas no separan.
fn prop(line: &str) -> Option<Prop<'_>> {
    let mut quoted = false;
    let colon = line.char_indices().find_map(|(i, c)| {
        if c == '"' {
            quoted = !quoted;
        }
        (c == ':' && !quoted).then_some(i)
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let (name, params) = head.split_once(';').unwrap_or((head, ""));
    Some(Prop {
        name: name.to_ascii_uppercase(),
        params,
        value,
    })
}

impl Prop<'_> {
    fn param(&self, key: &str) -> Option<&str> {
        self.params.split(';').find_map(|p| {
            let (k, v) = p.split_once('=')?;
            k.eq_ignore_ascii_case(key).then(|| v.trim_matches('"'))
        })
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some(c) => out.push(c),
                None => {}
            },
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

// --------------------------------------------------------------- momentos

#[derive(Clone, Debug, PartialEq)]
enum When {
    Day(Date),
    /// Segundos Unix.
    Utc(i64),
    /// Hora de pared (segundos desde 1970 sin zona) y su zona; sin zona, la
    /// del PC.
    Wall(i64, Option<String>),
}

fn digits(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

fn parse_day(s: &str) -> Option<Date> {
    if s.len() != 8 || !s.is_ascii() {
        return None;
    }
    let (year, month, day) = (digits(&s[..4])? as i32, digits(&s[4..6])? as u8, digits(&s[6..])? as u8);
    ((1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)).then_some(Date { year, month, day })
}

/// `20261028`, `20261028T093000` o `20261028T093000Z`.
fn parse_when(value: &str, tzid: Option<&str>) -> Option<When> {
    let v = value.trim();
    let Some((d, t)) = v.split_once('T') else {
        return parse_day(v).map(When::Day);
    };
    let (t, utc) = t.strip_suffix('Z').map_or((t, false), |t| (t, true));
    if t.len() != 6 || !t.is_ascii() {
        return None;
    }
    let (h, m, s) = (digits(&t[..2])?, digits(&t[2..4])?, digits(&t[4..])?);
    if h > 23 || m > 59 || s > 60 {
        return None;
    }
    let secs = parse_day(d)?.days() * DAY_S + h * 3600 + m * 60 + s;
    Some(if utc {
        When::Utc(secs)
    } else {
        When::Wall(secs, tzid.map(str::to_string))
    })
}

fn date_of(secs: i64) -> Date {
    Date::from_days(secs.div_euclid(DAY_S))
}

fn local_secs(t: &LocalDateTime) -> i64 {
    Date::of(t).days() * DAY_S + t.minute_of_day() as i64 * 60 + t.second as i64
}

/// `P1D`, `PT1H30M`, `P1W` en segundos.
fn parse_duration(s: &str) -> Option<i64> {
    let rest = s.trim().trim_start_matches('+').strip_prefix('P')?;
    let (mut total, mut n) = (0i64, 0i64);
    for c in rest.chars() {
        let unit = match c {
            '0'..='9' => {
                n = n.checked_mul(10)?.checked_add(c as i64 - '0' as i64)?;
                continue;
            }
            'T' => 0,
            'W' => 7 * DAY_S,
            'D' => DAY_S,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(unit)?)?;
        n = 0;
    }
    Some(total)
}

// ------------------------------------------------------------ repeticiones

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// Una `RRULE`. Trabaja con días: la hora es siempre la del primer evento.
#[derive(Clone, Debug, PartialEq)]
pub struct RRule {
    freq: Freq,
    interval: i64,
    count: Option<u32>,
    until: Option<When>,
    /// (ordinal o 0, día de la semana con 0 = domingo).
    by_day: Vec<(i32, u8)>,
    by_month_day: Vec<i32>,
    by_month: Vec<u8>,
    by_set_pos: Vec<i32>,
    week_start: u8,
}

fn weekday(s: &str) -> Option<u8> {
    ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]
        .iter()
        .position(|d| s.eq_ignore_ascii_case(d))
        .map(|i| i as u8)
}

fn list<T>(v: &str, f: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    v.split(',').map(|x| f(x.trim())).collect()
}

impl RRule {
    /// None si no se entiende entera: enseñar días equivocados sería peor
    /// que enseñar solo el primero.
    pub fn parse(s: &str) -> Option<RRule> {
        let s = s.trim();
        let s = s.strip_prefix("RRULE:").unwrap_or(s);
        let mut freq = None;
        let mut r = RRule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            week_start: 1,
        };
        for part in s.split(';').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=')?;
            match k.to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return None,
                    })
                }
                "INTERVAL" => r.interval = v.parse().ok().filter(|n| (1..=10_000).contains(n))?,
                "COUNT" => r.count = Some(v.parse().ok()?),
                "UNTIL" => r.until = Some(parse_when(v, None)?),
                "BYDAY" => {
                    r.by_day = list(v, |x| {
                        let at = x.len().checked_sub(2).filter(|_| x.is_ascii())?;
                        let n = if at == 0 { 0 } else { x[..at].parse().ok()? };
                        Some((n, weekday(&x[at..])?))
                    })?
                }
                "BYMONTHDAY" => r.by_month_day = list(v, |x| x.parse().ok())?,
                "BYMONTH" => r.by_month = list(v, |x| x.parse().ok().filter(|m| (1..=12).contains(m)))?,
                "BYSETPOS" => r.by_set_pos = list(v, |x| x.parse().ok())?,
                "WKST" => r.week_start = weekday(v)?,
                // BYHOUR, BYWEEKNO, BYYEARDAY…
                k if k.starts_with("BY") => return None,
                _ => {}
            }
        }
        r.freq = freq?;
        // "El lunes número 20 del año": sin mes, el ordinal es del año.
        if r.freq == Freq::Yearly && r.by_month.is_empty() && !r.by_day.is_empty() {
            return None;
        }
        Some(r)
    }

    /// Los días de un mes que elige la regla, en orden.
    fn in_month(&self, year: i32, month: u8, start: Date) -> Vec<Date> {
        let n = days_in_month(year, month) as i32;
        let mut days: Vec<i32> = if !self.by_month_day.is_empty() {
            self.by_month_day.iter().map(|d| if *d < 0 { n + 1 + d } else { *d }).collect()
        } else if !self.by_day.is_empty() {
            (1..=n).collect()
        } else {
            vec![start.day as i32]
        };
        days.retain(|d| (1..=n).contains(d));
        let mut out: Vec<Date> = days
            .into_iter()
            .map(|d| Date { year, month, day: d as u8 })
            .filter(|d| {
                self.by_day.is_empty()
                    || self.by_day.iter().any(|(nth, wd)| {
                        let day = d.day as i32;
                        *wd == d.weekday() && (*nth == 0 || *nth == (day - 1) / 7 + 1 || *nth == -((n - day) / 7 + 1))
                    })
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Las ocurrencias del periodo `k` (día, semana, mes o año), en orden.
    fn period(&self, k: i64, start: Date) -> Vec<Date> {
        let step = k * self.interval;
        let mut v = match self.freq {
            Freq::Daily => vec![start.add_days(step)],
            Freq::Weekly => {
                let back = (start.weekday() as i64 + 7 - self.week_start as i64) % 7;
                let first = start.add_days(step * 7 - back);
                (0..7)
                    .map(|i| first.add_days(i))
                    .filter(|d| {
                        if self.by_day.is_empty() {
                            d.weekday() == start.weekday()
                        } else {
                            self.by_day.iter().any(|(_, w)| *w == d.weekday())
                        }
                    })
                    .collect()
            }
            Freq::Monthly => {
                let (y, m) = add_months(start.year, start.month, step as i32);
                self.in_month(y, m, start)
            }
            Freq::Yearly => {
                let mut months = self.by_month.clone();
                if months.is_empty() {
                    months.push(start.month);
                }
                months.sort_unstable();
                months.dedup();
                let y = start.year + step as i32;
                months.into_iter().flat_map(|m| self.in_month(y, m, start)).collect()
            }
        };
        if self.freq == Freq::Daily {
            v.retain(|d| {
                let n = days_in_month(d.year, d.month) as i32;
                (self.by_day.is_empty() || self.by_day.iter().any(|(_, w)| *w == d.weekday()))
                    && (self.by_month_day.is_empty() || self.by_month_day.iter().any(|x| *x == d.day as i32 || n + 1 + x == d.day as i32))
            });
        }
        if self.freq != Freq::Yearly && !self.by_month.is_empty() {
            v.retain(|d| self.by_month.contains(&d.month));
        }
        if !self.by_set_pos.is_empty() {
            let n = v.len() as i32;
            v = (1..=n)
                .filter(|i| self.by_set_pos.contains(i) || self.by_set_pos.contains(&(i - n - 1)))
                .map(|i| v[i as usize - 1])
                .collect();
        }
        v
    }

    /// Llama a `f` con cada ocurrencia desde `start` hasta `to`, en orden,
    /// hasta que se acaben o `f` devuelva false.
    fn each(&self, start: Date, to: Date, mut f: impl FnMut(Date) -> bool) {
        let mut left = self.count.unwrap_or(u32::MAX);
        let span = match self.freq {
            Freq::Daily => to.days() - start.days(),
            Freq::Weekly => (to.days() - start.days()) / 7 + 1,
            Freq::Monthly => (to.year as i64 - start.year as i64) * 12 + 12,
            Freq::Yearly => to.year as i64 - start.year as i64,
        };
        for k in 0..=(span / self.interval).max(0) {
            for d in self.period(k, start) {
                if d < start {
                    continue;
                }
                if d > to || left == 0 || !f(d) {
                    return;
                }
                left -= 1;
            }
        }
    }

    /// Los días de la regla después de `start` y hasta `to`, sin mirar la
    /// hora de `UNTIL` (para las tareas).
    pub fn days_after(&self, start: Date, to: Date) -> Vec<Date> {
        let last = match &self.until {
            Some(When::Day(d)) => *d,
            Some(When::Utc(s) | When::Wall(s, _)) => date_of(*s),
            None => to,
        };
        let mut out = Vec::new();
        if start.year >= MIN_YEAR {
            self.each(start, to.min(last), |d| {
                if d > start {
                    out.push(d);
                }
                out.len() < MAX_ROWS
            });
        }
        out
    }
}

// ------------------------------------------------------------------ zonas

/// Un tramo de una zona (`STANDARD` o `DAYLIGHT`).
#[derive(Clone, Debug, Default)]
struct Observance {
    start: i64,
    rule: Option<RRule>,
    from: i64,
    to: i64,
}

type Zones = HashMap<String, Vec<Observance>>;

/// `+0100`, `-053000`.
fn parse_offset(s: &str) -> Option<i64> {
    let s = s.trim();
    let sign = if s.starts_with('-') { -1 } else { 1 };
    let d = s.trim_start_matches(['+', '-']);
    if !(d.len() == 4 || d.len() == 6) || !d.is_ascii() {
        return None;
    }
    let secs = if d.len() == 6 { digits(&d[4..])? } else { 0 };
    Some(sign * (digits(&d[..2])? * 3600 + digits(&d[2..4])? * 60 + secs))
}

/// El desfase con UTC de una hora de pared: el del último cambio anterior.
fn offset_at(zone: &[Observance], wall: i64) -> i64 {
    let year = date_of(wall).year;
    let mut best: Option<(i64, i64)> = None;
    for o in zone {
        let mut consider = |at: i64| {
            if at <= wall && at >= o.start && best.is_none_or(|b| at > b.0) {
                best = Some((at, o.to));
            }
        };
        consider(o.start);
        if let Some(rule) = &o.rule {
            let start = date_of(o.start);
            let until = match &rule.until {
                Some(When::Utc(s) | When::Wall(s, _)) => *s,
                Some(When::Day(d)) => (d.days() + 1) * DAY_S,
                None => i64::MAX,
            };
            for y in [year - 1, year] {
                for month in rule.by_month.iter().copied().chain(rule.by_month.is_empty().then_some(start.month)) {
                    for d in rule.in_month(y, month, start) {
                        let at = d.days() * DAY_S + o.start.rem_euclid(DAY_S);
                        if at - o.from <= until {
                            consider(at);
                        }
                    }
                }
            }
        }
    }
    best.map(|b| b.1)
        .or_else(|| zone.iter().min_by_key(|o| o.start).map(|o| o.from))
        .unwrap_or(0)
}

// ----------------------------------------------------------------- eventos

#[derive(Default)]
struct Raw {
    uid: String,
    title: String,
    start: Option<When>,
    end: Option<When>,
    duration: Option<i64>,
    rule: Option<RRule>,
    excluded: Vec<When>,
    replaces: Option<When>,
    cancelled: bool,
}

struct Ctx<'a> {
    zones: Zones,
    to_local: &'a dyn Fn(i64) -> LocalDateTime,
    from: Date,
    to: Date,
}

impl Ctx<'_> {
    fn zone<'z>(&'z self, w: &When) -> Option<&'z [Observance]> {
        match w {
            When::Wall(_, Some(tz)) => self.zones.get(tz).map(Vec::as_slice),
            _ => None,
        }
    }

    /// Un número que ordena y compara momentos del mismo evento: UTC si se
    /// conoce la zona; si no, la hora de pared.
    fn instant(&self, w: &When) -> i64 {
        match w {
            When::Day(d) => d.days() * DAY_S,
            When::Utc(s) => *s,
            When::Wall(s, _) => self.zone(w).map_or(*s, |z| s - offset_at(z, *s)),
        }
    }

    /// `instant` como hora de pared del PC.
    fn local(&self, like: &When, instant: i64) -> i64 {
        match like {
            When::Day(_) => instant,
            When::Wall(..) if self.zone(like).is_none() => instant,
            _ => local_secs(&(self.to_local)(instant)),
        }
    }

    /// Las filas de una ocurrencia que empieza en `start` y dura `len`.
    fn rows(&self, raw: &Raw, start: &When, len: i64, out: &mut Vec<Event>) {
        let begin = self.instant(start);
        let (s, e) = (self.local(start, begin), self.local(start, begin + len.max(0)));
        let all_day = matches!(start, When::Day(_));
        // Acabar a medianoche es acabar el día anterior.
        let (first, last) = (date_of(s), date_of((e - 1).max(s)));
        let mut day = first.max(self.from);
        while day <= last.min(self.to) && out.len() < MAX_ROWS {
            let minute = |secs: i64| (secs.rem_euclid(DAY_S) / 60) as u16;
            let ends_here = day == last && !all_day;
            out.push(Event {
                uid: raw.uid.clone(),
                title: raw.title.clone(),
                day,
                time: (!all_day && day == first).then(|| minute(s)),
                // La medianoche del final es el minuto 1440 de este día.
                end: ends_here.then(|| ((e - day.days() * DAY_S) / 60).clamp(0, 1440) as u16),
            });
            day = day.add_days(1);
        }
    }

    fn expand(&self, raw: &Raw, replaced: Option<&HashSet<i64>>, out: &mut Vec<Event>) {
        let Some(start) = &raw.start else { return };
        let default = if matches!(start, When::Day(_)) { DAY_S } else { 0 };
        let len = match (&raw.end, raw.duration) {
            (Some(end), _) => self.instant(end) - self.instant(start),
            (None, Some(d)) => d,
            (None, None) => default,
        }
        .max(default);
        let first = match start {
            When::Day(d) => *d,
            When::Utc(s) | When::Wall(s, _) => date_of(*s),
        };
        let Some(rule) = raw.rule.as_ref().filter(|_| raw.replaces.is_none() && first.year >= MIN_YEAR) else {
            self.rows(raw, start, len, out);
            return;
        };
        let excluded: HashSet<i64> = raw.excluded.iter().map(|w| self.instant(w)).collect();
        let earliest = self.from.add_days(-(len / DAY_S) - 2);
        rule.each(first, self.to.add_days(1), |d| {
            let shift = (d.days() - first.days()) * DAY_S;
            let at = match start {
                When::Day(_) => When::Day(d),
                When::Utc(s) => When::Utc(s + shift),
                When::Wall(s, tz) => When::Wall(s + shift, tz.clone()),
            };
            let key = self.instant(&at);
            let over = match &rule.until {
                Some(When::Day(last)) => d > *last,
                Some(When::Utc(s)) => key > *s,
                Some(w @ When::Wall(..)) => key > self.instant(w),
                None => false,
            };
            if over {
                return false;
            }
            if d >= earliest && !excluded.contains(&key) && !replaced.is_some_and(|r| r.contains(&key)) {
                self.rows(raw, &at, len, out);
            }
            out.len() < MAX_ROWS
        });
    }
}

/// Los eventos de `text` que caen entre `from` y `to` (incluidos). None si
/// no es un calendario (por ejemplo, una página de error).
pub fn parse(text: &str, from: Date, to: Date, to_local: &dyn Fn(i64) -> LocalDateTime) -> Option<Feed> {
    let mut feed = Feed::default();
    let mut zones = Zones::new();
    let mut raws: Vec<Raw> = Vec::new();
    // Los componentes abiertos: un VALARM dentro de un VEVENT no le cambia nada.
    let mut open: Vec<String> = Vec::new();
    let (mut ev, mut tzid, mut obs) = (Raw::default(), String::new(), Observance::default());
    let mut seen = false;
    for line in unfold(text.trim_start_matches('\u{feff}')) {
        let Some(p) = prop(&line) else { continue };
        if p.name == "BEGIN" {
            let kind = p.value.trim().to_ascii_uppercase();
            seen |= kind == "VCALENDAR";
            match kind.as_str() {
                "VEVENT" => ev = Raw::default(),
                "VTIMEZONE" => tzid.clear(),
                "STANDARD" | "DAYLIGHT" => obs = Observance::default(),
                _ => {}
            }
            open.push(kind);
            continue;
        }
        let Some(kind) = open.last() else { continue };
        if p.name == "END" {
            match kind.as_str() {
                "VEVENT" => raws.push(std::mem::take(&mut ev)),
                "STANDARD" | "DAYLIGHT" => zones.entry(tzid.clone()).or_default().push(obs.clone()),
                _ => {}
            }
            open.pop();
            continue;
        }
        let when = || parse_when(p.value, p.param("TZID"));
        match (kind.as_str(), p.name.as_str()) {
            ("VCALENDAR", "X-WR-CALNAME") => feed.name = unescape(p.value),
            ("VTIMEZONE", "TZID") => tzid = p.value.trim().to_string(),
            ("STANDARD" | "DAYLIGHT", "DTSTART") => {
                if let Some(When::Wall(s, _) | When::Utc(s)) = when() {
                    obs.start = s;
                }
            }
            ("STANDARD" | "DAYLIGHT", "RRULE") => obs.rule = RRule::parse(p.value),
            ("STANDARD" | "DAYLIGHT", "TZOFFSETFROM") => obs.from = parse_offset(p.value).unwrap_or(0),
            ("STANDARD" | "DAYLIGHT", "TZOFFSETTO") => obs.to = parse_offset(p.value).unwrap_or(0),
            ("VEVENT", "UID") => ev.uid = p.value.trim().to_string(),
            ("VEVENT", "SUMMARY") => ev.title = unescape(p.value),
            ("VEVENT", "DTSTART") => ev.start = when(),
            ("VEVENT", "DTEND") => ev.end = when(),
            ("VEVENT", "DURATION") => ev.duration = parse_duration(p.value),
            ("VEVENT", "RRULE") => ev.rule = RRule::parse(p.value),
            ("VEVENT", "RECURRENCE-ID") => ev.replaces = when(),
            ("VEVENT", "EXDATE") => ev
                .excluded
                .extend(p.value.split(',').filter_map(|v| parse_when(v, p.param("TZID")))),
            ("VEVENT", "STATUS") => ev.cancelled = p.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    if !seen {
        return None;
    }
    let ctx = Ctx { zones, to_local, from, to };
    // Las ocurrencias cambiadas o canceladas una a una: la serie las salta.
    let mut replaced: HashMap<&str, HashSet<i64>> = HashMap::new();
    for r in &raws {
        if let Some(w) = &r.replaces {
            replaced.entry(&r.uid).or_default().insert(ctx.instant(w));
        }
    }
    for r in raws.iter().filter(|r| !r.cancelled) {
        ctx.expand(r, replaced.get(r.uid.as_str()), &mut feed.events);
    }
    feed.events
        .sort_by(|a, b| (a.day, a.time, &a.title).cmp(&(b.day, b.time, &b.title)));
    Some(feed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datetime::at_minute;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    /// Un PC en UTC+`h`.
    fn plus(h: i64) -> impl Fn(i64) -> LocalDateTime {
        move |s| {
            let s = s + h * 3600;
            at_minute(date_of(s), (s.rem_euclid(DAY_S) / 60) as u16)
        }
    }

    const NY: &str = "BEGIN:VTIMEZONE\r\nTZID:America/New_York\r\n\
BEGIN:DAYLIGHT\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nDTSTART:19700308T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\r\nEND:DAYLIGHT\r\n\
BEGIN:STANDARD\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nDTSTART:19701101T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\nEND:STANDARD\r\n\
END:VTIMEZONE\r\n";

    fn feed(events: &str, from: &str, to: &str, h: i64) -> Vec<(String, Option<u16>, Option<u16>)> {
        let text = format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:Work\r\n{NY}{events}END:VCALENDAR\r\n");
        let f = parse(&text, d(from), d(to), &plus(h)).unwrap();
        assert_eq!(f.name, "Work");
        f.events.into_iter().map(|e| (e.day.to_string(), e.time, e.end)).collect()
    }

    fn event(body: &str) -> String {
        format!("BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:x\r\n{body}\r\nEND:VEVENT\r\n")
    }

    fn days(rule: &str, start: &str, to: &str) -> Vec<String> {
        let mut v = Vec::new();
        RRule::parse(rule).unwrap().each(d(start), d(to), |x| {
            v.push(x.to_string());
            true
        });
        v
    }

    #[test]
    fn utc_events_land_on_the_local_day() {
        let e = event("DTSTART:20261028T233000Z\r\nDTEND:20261029T003000Z");
        assert_eq!(feed(&e, "2026-10-01", "2026-10-31", 1), [("2026-10-29".into(), Some(30), Some(90))]);
        // En UTC cruza la medianoche: el segundo día, sin hora de inicio.
        assert_eq!(
            feed(&e, "2026-10-01", "2026-10-31", 0),
            [("2026-10-28".into(), Some(1410), None), ("2026-10-29".into(), None, Some(30))]
        );
    }

    #[test]
    fn ending_at_midnight_stays_on_its_day() {
        let e = event("DTSTART:20261028T220000Z\r\nDTEND:20261029T000000Z");
        assert_eq!(
            feed(&e, "2026-10-01", "2026-10-31", 0),
            [("2026-10-28".into(), Some(1320), Some(1440))]
        );
    }

    #[test]
    fn a_weekly_event_follows_its_zone_through_dst() {
        // 9:00 en Nueva York: 13:00 UTC en verano y 14:00 en invierno.
        let e = event("DTSTART;TZID=America/New_York:20261026T090000\r\nDTEND;TZID=America/New_York:20261026T100000\r\nRRULE:FREQ=WEEKLY");
        let v = feed(&e, "2026-10-26", "2026-11-09", 0);
        let times: Vec<_> = v.iter().map(|x| x.1.unwrap() / 60).collect();
        assert_eq!(times, [13, 14, 14]);
    }

    #[test]
    fn all_day_events_cover_each_day_and_ignore_the_zone() {
        let e = event("DTSTART;VALUE=DATE:20261028\r\nDTEND;VALUE=DATE:20261030");
        let want = [("2026-10-28".to_string(), None, None), ("2026-10-29".to_string(), None, None)];
        for h in [-11, 0, 13] {
            assert_eq!(feed(&e, "2026-10-01", "2026-10-31", h), want);
        }
        // Solo lo que cae en la ventana.
        assert_eq!(feed(&e, "2026-10-29", "2026-10-31", 0), want[1..]);
    }

    #[test]
    fn exdates_overrides_and_cancellations_change_the_series() {
        let master = event(
            "DTSTART;TZID=America/New_York:20261201T090000\r\nDURATION:PT30M\r\nRRULE:FREQ=DAILY;COUNT=5\r\nEXDATE;TZID=America/New_York:20261202T090000",
        );
        // El día 3 pasa a las 11:00 y el 4 se cancela.
        let moved =
            event("RECURRENCE-ID;TZID=America/New_York:20261203T090000\r\nDTSTART;TZID=America/New_York:20261203T110000\r\nDURATION:PT30M");
        let gone = event("RECURRENCE-ID:20261204T140000Z\r\nDTSTART:20261204T140000Z\r\nSTATUS:CANCELLED");
        assert_eq!(
            feed(&format!("{master}{moved}{gone}"), "2026-11-30", "2026-12-31", 0),
            [
                ("2026-12-01".into(), Some(840), Some(870)),
                ("2026-12-03".into(), Some(960), Some(990)),
                ("2026-12-05".into(), Some(840), Some(870)),
            ]
        );
    }

    #[test]
    fn until_is_inclusive_in_utc() {
        let e = event("DTSTART:20261201T090000Z\r\nRRULE:FREQ=DAILY;UNTIL=20261203T090000Z");
        assert_eq!(feed(&e, "2026-12-01", "2026-12-31", 0).len(), 3);
        let e = event("DTSTART:20261201T090000Z\r\nRRULE:FREQ=DAILY;UNTIL=20261203T085959Z");
        assert_eq!(feed(&e, "2026-12-01", "2026-12-31", 0).len(), 2);
    }

    #[test]
    fn rules_pick_the_right_days() {
        assert_eq!(
            days("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE", "2026-12-02", "2026-12-31"),
            ["2026-12-02", "2026-12-14", "2026-12-16", "2026-12-28", "2026-12-30"]
        );
        // Los meses sin día 31 se saltan.
        assert_eq!(
            days("FREQ=MONTHLY", "2026-10-31", "2027-03-31"),
            ["2026-10-31", "2026-12-31", "2027-01-31", "2027-03-31"]
        );
        assert_eq!(
            days("FREQ=MONTHLY;BYDAY=-1FR", "2026-10-30", "2026-12-31"),
            ["2026-10-30", "2026-11-27", "2026-12-25"]
        );
        assert_eq!(
            days("FREQ=MONTHLY;BYDAY=2TU;COUNT=2", "2026-10-13", "2027-12-31"),
            ["2026-10-13", "2026-11-10"]
        );
        // El último día laborable del mes.
        assert_eq!(
            days("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "2026-10-30", "2026-12-31"),
            ["2026-10-30", "2026-11-30", "2026-12-31"]
        );
        assert_eq!(
            days("FREQ=MONTHLY;BYMONTHDAY=-1", "2027-01-31", "2027-02-28"),
            ["2027-01-31", "2027-02-28"]
        );
        assert_eq!(
            days("FREQ=YEARLY", "2024-02-29", "2032-12-31"),
            ["2024-02-29", "2028-02-29", "2032-02-29"]
        );
    }

    #[test]
    fn unknown_rules_are_not_guessed() {
        assert_eq!(RRule::parse("FREQ=HOURLY"), None);
        assert_eq!(RRule::parse("FREQ=DAILY;BYHOUR=9"), None);
        assert_eq!(RRule::parse("FREQ=DAILY;INTERVAL=0"), None);
        assert_eq!(RRule::parse("FREQ=WEEKLY;BYDAY=é"), None);
        assert_eq!(RRule::parse("INTERVAL=2"), None);
        // El evento sigue estando, una vez.
        let e = event("DTSTART:20261201T090000Z\r\nRRULE:FREQ=HOURLY");
        assert_eq!(feed(&e, "2026-12-01", "2026-12-31", 0).len(), 1);
    }

    #[test]
    fn text_is_unfolded_unescaped_and_alarms_do_not_leak() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261201T090000Z\r\nSUMMARY:Lunch\\, with \r\n  Ana\\; 1\\n2\r\nBEGIN:VALARM\r\nSUMMARY:alarm\r\nDURATION:P9D\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let f = parse(text, d("2026-12-01"), d("2026-12-31"), &plus(0)).unwrap();
        assert_eq!(f.events.len(), 1);
        assert_eq!(f.events[0].title, "Lunch, with  Ana; 1 2");
    }

    #[test]
    fn garbage_is_rejected_or_skipped() {
        let p = |s: &str| parse(s, d("2026-12-01"), d("2026-12-31"), &plus(0));
        assert_eq!(p("<html>Not found</html>"), None);
        assert_eq!(p(""), None);
        let bad =
            "BEGIN:VCALENDAR\nEND:X\nEND:Y\nBEGIN:VEVENT\nDTSTART:2026é201T0900\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:99999999\nEND:VEVENT";
        assert_eq!(p(bad), None.or(Some(Feed::default())));
        // Una serie desde el año 1 no cuelga nada.
        let old = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:00010101T000000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\nEND:VCALENDAR";
        assert!(p(old).unwrap().events.is_empty());
    }
}
