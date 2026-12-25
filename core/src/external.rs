//! Lo que viene de otras apps: los eventos de Google Calendar y las tareas
//! de TickTick. Se mezcla con las tareas propias en la página To-do y en el
//! planificador, pero nunca se guarda en `data.json`.

use crate::datetime::{Date, LocalDateTime};
use crate::ical::{Event, RRule};
use crate::todo::{DayEntry, DayMark, EntrySource, EntryState, ListColor, Todo};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// La ventana de días que se piden, alrededor de hoy.
pub const DAYS_BACK: i64 = 62;
pub const DAYS_AHEAD: i64 = 186;
/// Una tarea atrasada más vieja que esto no se trae.
pub const OVERDUE_DAYS: i64 = 365;
/// Calendarios de Google como mucho.
pub const MAX_CALENDARS: usize = 5;
/// Lo más largo que puede ser una dirección o un token.
pub const MAX_SECRET: usize = 1000;

/// Lo que da acceso a las cuentas. Es secreto: se guarda cifrado, y ni su
/// `Debug` lo enseña.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    /// Las direcciones secretas en formato iCal.
    pub google: Vec<String>,
    /// El token personal de la API de TickTick.
    pub ticktick: Option<String>,
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Accounts(google: {}, ticktick: {})", self.google.len(), self.ticktick.is_some())
    }
}

impl Accounts {
    pub fn is_empty(&self) -> bool {
        self.google.is_empty() && self.ticktick.is_none()
    }
}

/// La dirección de un calendario de Google como se pide, o None si lo
/// pegado no es una (`https://calendar.google.com/calendar/ical/….ics`).
pub fn google_url(s: &str) -> Option<String> {
    let s = s.trim();
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("webcal://"))?;
    let ok = rest.starts_with("calendar.google.com/calendar/ical/") && rest.ends_with(".ics") && rest.bytes().all(|b| b.is_ascii_graphic());
    (ok && s.len() <= MAX_SECRET).then(|| format!("https://{rest}"))
}

/// Un token que cabe en una cabecera HTTP.
pub fn ticktick_token(s: &str) -> Option<String> {
    let s = s.trim();
    ((8..=MAX_SECRET).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic())).then(|| s.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Google,
    TickTick,
}

impl Source {
    pub fn color(self) -> ListColor {
        match self {
            Source::Google => ListColor::Sky,
            Source::TickTick => ListColor::Coral,
        }
    }
}

/// Dónde está una tarea de TickTick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRef {
    pub project: String,
    pub task: String,
}

/// Una cosa de otra app en un día.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Distingue también la ocurrencia: la siguiente de una tarea repetida
    /// tiene otro.
    pub id: u64,
    pub source: Source,
    pub title: String,
    pub day: Date,
    pub time: Option<u16>,
    /// El minuto en que acaba un evento, si acaba ese día.
    pub end: Option<u16>,
    /// Solo las tareas; un evento no se marca.
    pub task: Option<TaskRef>,
    /// Una ocurrencia futura calculada de una tarea repetida.
    pub projected: bool,
}

/// FNV-1a de las partes, con el bit alto puesto: así nunca coincide con el
/// id de una tarea propia, que cuenta desde 1.
fn item_id(parts: &[&str], day: Date, time: Option<u16>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let when = format!("{day}/{time:?}");
    for p in parts.iter().copied().chain([when.as_str()]) {
        for b in p.bytes().chain([0]) {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h | 1 << 63
}

/// Los eventos de un calendario; `calendar` separa los de varios.
pub fn google_items(calendar: usize, events: Vec<Event>) -> Vec<Item> {
    let calendar = calendar.to_string();
    events
        .into_iter()
        .map(|e| Item {
            id: item_id(&["google", &calendar, &e.uid, &e.title], e.day, e.time),
            source: Source::Google,
            title: titled(e.title),
            day: e.day,
            time: e.time,
            end: e.end,
            task: None,
            projected: false,
        })
        .collect()
}

fn titled(s: String) -> String {
    if s.is_empty() {
        crate::t!("(sin título)", "(no title)").into()
    } else {
        s
    }
}

/// `2026-03-05T00:00:00.000+0000` → segundos Unix.
fn parse_iso(s: &str) -> Option<i64> {
    let day = Date::parse(s.get(..10)?)?;
    let rest = s.get(10..)?.strip_prefix('T')?;
    let num = |s: Option<&str>| -> Option<i64> { s.filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?.parse().ok() };
    let (h, m, sec) = (num(rest.get(..2))?, num(rest.get(3..5))?, num(rest.get(6..8))?);
    let zone = rest.get(8..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = if zone == "Z" {
        0
    } else {
        let sign = match zone.get(..1)? {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        let z = zone[1..].replace(':', "");
        sign * (num(z.get(..2))? * 3600 + num(z.get(2..4))? * 60)
    };
    Some(day.days() * 86_400 + h * 3600 + m * 60 + sec - offset)
}

/// Segundos Unix → la fecha y hora que pide la API.
pub fn fmt_iso(secs: i64) -> String {
    let (day, s) = (Date::from_days(secs.div_euclid(86_400)), secs.rem_euclid(86_400));
    format!("{day}T{:02}:{:02}:{:02}.000+0000", s / 3600, s / 60 % 60, s % 60)
}

/// El día de una tarea de día entero: medianoche en *su* zona, que puede no
/// ser la del PC. Si aquí también es medianoche, el de aquí; si no, el más
/// cercano, que acierta con cualquier desfase de menos de 12 h.
fn all_day(secs: i64, to_local: &dyn Fn(i64) -> LocalDateTime) -> Date {
    let l = to_local(secs);
    if l.minute_of_day() == 0 {
        Date::of(&l)
    } else {
        Date::from_days((secs + 43_200).div_euclid(86_400))
    }
}

/// Las tareas abiertas y con fecha de una respuesta de `task/filter`. None
/// si no es una lista.
pub fn ticktick_items(json: &str, today: Date, to_local: &dyn Fn(i64) -> LocalDateTime) -> Option<Vec<Item>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let mut out = Vec::new();
    for t in v.as_array()? {
        let text = |k: &str| t.get(k).and_then(Value::as_str).unwrap_or_default();
        let (task, project) = (text("id"), text("projectId"));
        let open = t.get("status").and_then(Value::as_i64).unwrap_or(0) == 0;
        if task.is_empty() || project.is_empty() || !open || text("kind") == "NOTE" {
            continue;
        }
        let whole = t.get("isAllDay").and_then(Value::as_bool).unwrap_or(false);
        let at = |k: &str| {
            let s = parse_iso(text(k))?;
            Some(if whole {
                (all_day(s, to_local), None)
            } else {
                let l = to_local(s);
                (Date::of(&l), Some(l.minute_of_day() as u16))
            })
        };
        let Some(start) = at("startDate").or_else(|| at("dueDate")) else {
            continue;
        };
        // Una que dura varios días está en hoy mientras dure, no atrasada.
        let due = at("dueDate").map_or(start.0, |d| d.0.max(start.0));
        let day = today.clamp(start.0, due);
        let time = start.1.filter(|_| day == start.0);
        let title = titled(text("title").split_whitespace().collect::<Vec<_>>().join(" "));
        let item = |day: Date, projected: bool| Item {
            id: item_id(&["ticktick", project, task], day, time),
            source: Source::TickTick,
            title: title.clone(),
            day,
            time,
            end: None,
            task: Some(TaskRef {
                project: project.into(),
                task: task.into(),
            }),
            projected,
        };
        out.push(item(day, false));
        if let Some(rule) = RRule::parse(text("repeatFlag")).filter(|_| due == start.0) {
            let next = rule.days_after(start.0, today.add_days(DAYS_AHEAD));
            out.extend(next.into_iter().filter(|d| *d > today).map(|d| item(d, true)));
        }
    }
    Some(out)
}

/// Lo que se sabe ahora de las otras apps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct External {
    google: Vec<Item>,
    ticktick: Vec<Item>,
    /// Las tareas de TickTick marcadas desde el notch y el día en que se
    /// marcaron: se ven hechas ese día, y una respuesta pedida antes de
    /// marcarlas no las devuelve.
    done: Vec<(Item, Date)>,
}

/// Orden dentro de un día: atrasadas, lo del día por hora, lo calculado y lo
/// hecho; dentro de lo hecho, como venga.
fn rank(e: &DayEntry) -> (u8, Option<Date>, u16) {
    let time = e.time.unwrap_or(u16::MAX);
    match e.state {
        EntryState::Overdue(d) => (0, Some(d), time),
        EntryState::Open | EntryState::Event => (1, None, time),
        EntryState::Projected => (2, None, time),
        EntryState::Done => (3, None, 0),
    }
}

impl External {
    pub fn set(&mut self, source: Source, items: Vec<Item>) {
        match source {
            Source::Google => self.google = items,
            Source::TickTick => {
                self.ticktick = items;
                let done = &self.done;
                self.ticktick.retain(|i| !done.iter().any(|(d, _)| d.id == i.id));
            }
        }
    }

    /// Olvida lo de una app que se desconectó.
    pub fn clear(&mut self, source: Source) {
        self.set(source, Vec::new());
        self.done.retain(|(i, _)| i.source != source);
    }

    fn items(&self) -> impl Iterator<Item = &Item> {
        self.google.iter().chain(&self.ticktick)
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items().chain(self.done.iter().map(|(i, _)| i)).find(|i| i.id == id)
    }

    /// Da por hecha una tarea; devuelve qué hay que completar en TickTick.
    pub fn check(&mut self, id: u64, today: Date) -> Option<TaskRef> {
        let i = self.ticktick.iter().position(|i| i.id == id && !i.projected)?;
        let item = self.ticktick.remove(i);
        let task = item.task.clone();
        // Lo hecho otros días ya no hace falta aquí.
        self.done.retain(|(_, day)| *day == today);
        self.done.push((item, today));
        task
    }

    /// TickTick no la completó: vuelve a estar abierta.
    pub fn uncheck(&mut self, id: u64) -> bool {
        let Some(i) = self.done.iter().position(|(i, _)| i.id == id) else {
            return false;
        };
        let (item, _) = self.done.remove(i);
        self.ticktick.push(item);
        true
    }

    /// `entries` (lo propio de `day`) con lo de las otras apps en su sitio.
    /// Con `now`, sin los eventos de hoy que ya acabaron.
    fn merge<'a>(&'a self, mut entries: Vec<DayEntry<'a>>, day: Date, today: Date, now: Option<u16>) -> Vec<DayEntry<'a>> {
        let entry = |i: &'a Item, state| DayEntry {
            source: EntrySource::External(i.id),
            title: &i.title,
            time: i.time,
            color: i.source.color(),
            state,
        };
        for i in self.items() {
            let state = match &i.task {
                None if i.day == day => EntryState::Event,
                Some(_) if i.projected && i.day == day => EntryState::Projected,
                Some(_) if i.day < today && !i.projected && (i.day == day || day == today) => EntryState::Overdue(i.day),
                Some(_) if i.day == day && !i.projected => EntryState::Open,
                _ => continue,
            };
            let over = state == EntryState::Event && day == today && i.end.is_some_and(|e| now.is_some_and(|n| e <= n));
            if !over {
                entries.push(entry(i, state));
            }
        }
        entries.extend(self.done.iter().filter(|(_, d)| *d == day).map(|(i, _)| entry(i, EntryState::Done)));
        entries.sort_by_key(rank);
        entries
    }

    /// Lo de hoy para la página To-do, a las `now` (minutos).
    pub fn today_view<'a>(&'a self, todo: &'a Todo, today: Date, now: u16) -> Vec<DayEntry<'a>> {
        self.merge(todo.today_view(today), today, today, Some(now))
    }

    /// Lo de un día del planificador.
    pub fn day_view<'a>(&'a self, todo: &'a Todo, day: Date, today: Date) -> Vec<DayEntry<'a>> {
        self.merge(todo.day_view(day, today), day, today, None)
    }

    /// Los `days` días desde hoy, sin los vacíos.
    pub fn agenda<'a>(&'a self, todo: &'a Todo, today: Date, days: usize) -> Vec<(Date, Vec<DayEntry<'a>>)> {
        (0..days as i64)
            .map(|n| today.add_days(n))
            .map(|d| (d, self.day_view(todo, d, today)))
            .filter(|(_, e)| !e.is_empty())
            .collect()
    }

    /// El contador de la página To-do: también las tareas de TickTick; los
    /// eventos no se hacen, así que no cuentan.
    pub fn counter(&self, todo: &Todo, today: Date) -> (usize, usize) {
        let (done, total) = todo.counter(today);
        let mine = self.done.iter().filter(|(_, d)| *d == today).count();
        let open = self.ticktick.iter().filter(|i| !i.projected && i.day <= today).count();
        (done + mine, total + mine + open)
    }

    /// Las marcas del calendario: lo propio manda; donde no hay nada, lo de
    /// las otras apps. Los eventos pasados no dejan punto.
    pub fn marks(&self, todo: &Todo, first: Date, n: usize, today: Date) -> Vec<DayMark> {
        let mut out = todo.marks(first, n, today);
        for (item, day) in &self.done {
            if let Some(m) = slot(&mut out, first, *day) {
                m.did |= item.task.is_some();
            }
        }
        for i in self.items() {
            let Some(m) = slot(&mut out, first, i.day) else { continue };
            let color = Some(i.source.color());
            if i.projected {
                m.ghost = m.ghost.or(color);
            } else if i.task.is_some() || i.day >= today {
                m.dot = m.dot.or(color);
            }
        }
        for m in &mut out {
            if m.dot.is_some() {
                m.ghost = None;
            }
        }
        out
    }
}

fn slot(marks: &mut [DayMark], first: Date, day: Date) -> Option<&mut DayMark> {
    marks.get_mut(usize::try_from(day.days() - first.days()).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datetime::at_minute;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    fn plus(h: i64) -> impl Fn(i64) -> LocalDateTime {
        move |s| {
            let s = s + h * 3600;
            at_minute(Date::from_days(s.div_euclid(86_400)), (s.rem_euclid(86_400) / 60) as u16)
        }
    }

    const TODAY: &str = "2026-12-25";

    fn event(title: &str, day: &str, time: Option<u16>, end: Option<u16>) -> Event {
        Event {
            uid: title.into(),
            title: title.into(),
            day: d(day),
            time,
            end,
        }
    }

    fn tick(tasks: &str) -> Vec<Item> {
        ticktick_items(tasks, d(TODAY), &plus(0)).unwrap()
    }

    fn task(id: &str, extra: &str) -> String {
        format!(r#"{{"id":"{id}","projectId":"p","title":"{id}","status":0,{extra}}}"#)
    }

    fn names(v: &[DayEntry]) -> Vec<String> {
        v.iter().map(|e| e.title.to_string()).collect()
    }

    #[test]
    fn secrets_are_checked_and_never_printed() {
        let url = "https://calendar.google.com/calendar/ical/a%40gmail.com/private-123/basic.ics";
        assert_eq!(google_url(&format!(" {url}\n")).as_deref(), Some(url));
        assert_eq!(google_url(&url.replace("https", "webcal")).as_deref(), Some(url));
        for bad in [
            "",
            "https://calendar.google.com/calendar/u/0/r",
            "https://evil.com/calendar.google.com/calendar/ical/x.ics",
            "http://calendar.google.com/calendar/ical/x/basic.ics",
            "https://calendar.google.com/calendar/ical/x y/basic.ics",
        ] {
            assert_eq!(google_url(bad), None, "{bad}");
        }
        assert_eq!(ticktick_token(" tp_12345678 ").as_deref(), Some("tp_12345678"));
        assert_eq!(ticktick_token("tp_1234\r\nX-Evil: 1"), None);
        assert_eq!(ticktick_token("corto"), None);
        let a = Accounts {
            google: vec![url.into()],
            ticktick: Some("tp_12345678".into()),
        };
        let shown = format!("{a:?}");
        assert!(!shown.contains("private") && !shown.contains("tp_"), "{shown}");
    }

    #[test]
    fn iso_times_with_and_without_millis() {
        assert_eq!(parse_iso("1970-01-02T00:00:00.000+0000"), Some(86_400));
        assert_eq!(parse_iso("1970-01-01T01:00:00+0100"), Some(0));
        assert_eq!(parse_iso("1970-01-01T00:00:05Z"), Some(5));
        assert_eq!(parse_iso("1970-01-01"), None);
        assert_eq!(parse_iso("ayer, a las tres é"), None);
        assert_eq!(fmt_iso(86_400 + 3_723), "1970-01-02T01:02:03.000+0000");
        assert_eq!(parse_iso(&fmt_iso(1_798_000_000)), Some(1_798_000_000));
    }

    #[test]
    fn all_day_tasks_keep_their_day_in_any_zone() {
        // Medianoche del 25 en Los Ángeles (UTC-8), leída desde otras zonas.
        let t = format!("[{}]", task("a", r#""isAllDay":true,"startDate":"2026-12-25T08:00:00.000+0000""#));
        for h in [-8, 0, 1, 9] {
            let v = ticktick_items(&t, d(TODAY), &plus(h)).unwrap();
            assert_eq!((v[0].day, v[0].time), (d(TODAY), None), "UTC{h:+}");
        }
        // Y en Auckland (UTC+13), la suya.
        let t = format!("[{}]", task("a", r#""isAllDay":true,"startDate":"2026-12-24T11:00:00.000+0000""#));
        assert_eq!(ticktick_items(&t, d(TODAY), &plus(13)).unwrap()[0].day, d(TODAY));
    }

    #[test]
    fn only_open_dated_tasks_come_in() {
        let list = [
            task("timed", r#""startDate":"2026-12-25T09:30:00.000+0000""#),
            task("due", r#""dueDate":"2026-12-26T09:30:00.000+0000""#),
            task("undated", r#""priority":1"#),
            task("note", r#""kind":"NOTE","startDate":"2026-12-25T09:30:00.000+0000""#),
            r#"{"id":"x","projectId":"p","status":2,"startDate":"2026-12-25T09:30:00.000+0000"}"#.into(),
            "7".into(),
        ];
        let v = tick(&format!("[{}]", list.join(",")));
        let got: Vec<_> = v.iter().map(|i| (i.title.as_str(), i.day.to_string(), i.time)).collect();
        assert_eq!(
            got,
            [
                ("timed", "2026-12-25".to_string(), Some(570)),
                ("due", "2026-12-26".to_string(), Some(570))
            ]
        );
        assert_eq!(ticktick_items(r#"{"error":1}"#, d(TODAY), &plus(0)), None);
    }

    #[test]
    fn a_running_task_is_today_and_a_repeated_one_is_projected() {
        let v = tick(&format!(
            "[{}]",
            task(
                "trip",
                r#""startDate":"2026-12-20T09:00:00.000+0000","dueDate":"2026-12-28T09:00:00.000+0000""#
            )
        ));
        assert_eq!((v.len(), v[0].day, v[0].time), (1, d(TODAY), None));
        let v = tick(&format!(
            "[{}]",
            task(
                "gym",
                r#""startDate":"2026-12-23T09:00:00.000+0000","repeatFlag":"RRULE:FREQ=DAILY;COUNT=5""#
            )
        ));
        let got: Vec<_> = v.iter().map(|i| (i.day.day, i.projected)).collect();
        assert_eq!(got, [(23, false), (26, true), (27, true)]);
    }

    fn mixed() -> (Todo, External) {
        let mut todo = Todo::default();
        let id = todo.add("mine", Some(d(TODAY)), at_minute(d(TODAY), 0)).unwrap();
        todo.set_time(id, Some(600));
        let mut ext = External::default();
        ext.set(
            Source::Google,
            google_items(
                0,
                vec![
                    event("standup", TODAY, Some(540), Some(555)),
                    event("lunch", TODAY, Some(780), Some(840)),
                    event("holiday", TODAY, None, None),
                    event("past", "2026-12-20", Some(540), Some(600)),
                    event("next", "2026-12-28", Some(540), Some(600)),
                ],
            ),
        );
        let late = task("late", r#""startDate":"2026-12-22T09:00:00.000+0000""#);
        let now = task("now", r#""startDate":"2026-12-25T11:00:00.000+0000""#);
        ext.set(Source::TickTick, tick(&format!("[{late},{now}]")));
        (todo, ext)
    }

    #[test]
    fn a_day_mixes_everything_in_order() {
        let (todo, ext) = mixed();
        let v = ext.day_view(&todo, d(TODAY), d(TODAY));
        assert_eq!(names(&v), ["late", "standup", "mine", "now", "lunch", "holiday"]);
        assert_eq!(v[0].state, EntryState::Overdue(d("2026-12-22")));
        assert_eq!(v[1].state, EntryState::Event);
        // En la página, sin lo que ya acabó.
        assert_eq!(names(&ext.today_view(&todo, d(TODAY), 555))[1], "mine");
        // Un evento pasado no está atrasado: solo se ve en su día.
        assert_eq!(names(&ext.day_view(&todo, d("2026-12-20"), d(TODAY))), ["past"]);
        let days: Vec<_> = ext.agenda(&todo, d(TODAY), 7).into_iter().map(|(d, _)| d.day).collect();
        assert_eq!(days, [25, 28]);
    }

    #[test]
    fn without_accounts_nothing_changes() {
        let (todo, _) = mixed();
        let ext = External::default();
        let today = d(TODAY);
        assert_eq!(ext.day_view(&todo, today, today), todo.day_view(today, today));
        assert_eq!(ext.counter(&todo, today), todo.counter(today));
        assert_eq!(ext.marks(&todo, today, 42, today), todo.marks(today, 42, today));
    }

    #[test]
    fn checking_a_task_survives_a_stale_answer_and_can_fail() {
        let (todo, mut ext) = mixed();
        let today = d(TODAY);
        let stale = ext.ticktick.clone();
        assert_eq!(ext.counter(&todo, today), (0, 3));
        let id = ext.ticktick.iter().find(|i| i.title == "now").unwrap().id;
        let t = ext.check(id, today).unwrap();
        assert_eq!((t.project.as_str(), t.task.as_str()), ("p", "now"));
        assert_eq!(ext.check(id, today), None, "una vez");
        ext.set(Source::TickTick, stale);
        assert_eq!(ext.counter(&todo, today), (1, 3));
        let v = ext.day_view(&todo, today, today);
        assert_eq!((v.last().unwrap().title, v.last().unwrap().state), ("now", EntryState::Done));
        // TickTick dijo que no: vuelve.
        assert!(ext.uncheck(id));
        assert_eq!(ext.counter(&todo, today), (0, 3));
        // Un evento no se marca.
        let g = ext.google[0].id;
        assert_eq!(ext.check(g, today), None);
        ext.clear(Source::TickTick);
        assert_eq!(ext.counter(&todo, today), (0, 1));
        assert!(ext.item(g).is_some());
    }

    #[test]
    fn marks_fill_the_free_days() {
        let (todo, ext) = mixed();
        let first = d("2026-12-20");
        let m = ext.marks(&todo, first, 10, d(TODAY));
        assert_eq!(m[0].dot, None, "un evento pasado");
        assert_eq!(m[2].dot, Some(ListColor::Coral), "una tarea atrasada");
        assert_eq!(m[5].dot, Some(ListColor::Violet), "manda lo propio");
        assert_eq!(m[8].dot, Some(ListColor::Sky));
    }

    #[test]
    fn ids_never_meet_the_ones_of_own_tasks() {
        let (_, ext) = mixed();
        let ids: std::collections::HashSet<u64> = ext.items().map(|i| i.id).collect();
        assert_eq!(ids.len(), ext.items().count());
        assert!(ids.iter().all(|i| *i >= 1 << 63));
    }
}
