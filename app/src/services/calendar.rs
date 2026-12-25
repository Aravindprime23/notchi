//! Google Calendar y TickTick: un hilo `notchi-calendar` que pregunta cada
//! diez minutos (y cuando se le pide) y completa en TickTick las tareas que
//! se marcan en el notch. Solo existe con alguna cuenta conectada.
//!
//! Google Calendar se lee por su dirección secreta en formato iCal, que no
//! deja escribir; TickTick, por su API con un token personal. Ni las
//! direcciones, ni el token, ni los títulos van nunca al log.

use crate::clock;
use crate::events::{AppEvent, EventSink};
use crate::services::http::{self, Client, FetchError, Response};
use notchi_core::datetime::{Date, LocalDateTime};
use notchi_core::external::{fmt_iso, google_items, ticktick_items, Accounts, Item, TaskRef, DAYS_AHEAD, DAYS_BACK, OVERDUE_DAYS};
use notchi_core::urlenc::encode;
use notchi_core::{ical, t, tf};
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const USER_AGENT: &str = concat!("Notchi/", env!("CARGO_PKG_VERSION"), " (Windows)");
const TICKTICK_API: &str = "https://api.ticktick.com/open/v1";
const EVERY: Duration = Duration::from_secs(10 * 60);
/// Sin red (al despertar el PC, por ejemplo) se vuelve a probar antes.
const RETRY: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);
/// Un calendario de años puede pesar varios MB.
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    Offline,
    /// La dirección o el token ya no valen.
    Denied,
    /// El servidor pide esperar estos segundos.
    Busy(u64),
    Server(u16),
    /// Contestó algo que no se entiende.
    Unreadable,
}

impl SyncError {
    pub fn text(self) -> String {
        match self {
            SyncError::Offline => t!("Sin conexión; se reintentará", "No connection; will retry").into(),
            SyncError::Denied => t!("Acceso denegado: vuelva a conectarlo", "Access denied: connect it again").into(),
            SyncError::Busy(_) => t!("El servidor pide esperar; se reintentará", "The server is busy; will retry").into(),
            SyncError::Server(n) => tf!("Error {n} del servidor; se reintentará", "Server error {n}; will retry"),
            SyncError::Unreadable => t!("Respuesta ilegible", "Unreadable answer").into(),
        }
    }
}

/// Lo que el hilo cuenta. `gen` es la de las cuentas con que preguntó: lo de
/// unas cuentas que ya cambiaron se ignora.
#[derive(Clone, Debug)]
pub enum CalendarNews {
    Google {
        gen: u64,
        items: Vec<Item>,
        /// Cada calendario, en el orden de `Accounts`: su nombre y su error.
        calendars: Vec<(String, Option<SyncError>)>,
    },
    TickTick {
        gen: u64,
        result: Result<Vec<Item>, SyncError>,
    },
    /// TickTick no completó esta tarea.
    CompleteFailed {
        gen: u64,
        id: u64,
        error: SyncError,
    },
}

#[derive(Default)]
struct Queue {
    accounts: Accounts,
    gen: u64,
    sync: bool,
    complete: Vec<(u64, TaskRef)>,
    shutdown: bool,
}

#[derive(Default)]
struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.q.lock().unwrap_or_else(|p| p.into_inner())
    }
}

pub struct CalendarService {
    shared: Arc<Shared>,
}

impl CalendarService {
    pub fn start(sink: EventSink, accounts: Accounts, gen: u64) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        *shared.lock() = Queue {
            accounts,
            gen,
            sync: true,
            ..Queue::default()
        };
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("notchi-calendar".into())
            .spawn(move || worker_main(&worker, &sink))?;
        Ok(Self { shared })
    }

    /// Cambia las cuentas y pregunta ya.
    pub fn set_accounts(&self, accounts: Accounts, gen: u64) {
        let mut q = self.shared.lock();
        q.accounts = accounts;
        q.gen = gen;
        q.sync = true;
        drop(q);
        self.shared.cv.notify_all();
    }

    pub fn sync(&self) {
        self.shared.lock().sync = true;
        self.shared.cv.notify_all();
    }

    /// Completa una tarea de TickTick; `id` es el de su `Item`.
    pub fn complete(&self, id: u64, task: TaskRef) {
        self.shared.lock().complete.push((id, task));
        self.shared.cv.notify_all();
    }
}

impl Drop for CalendarService {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.cv.notify_all();
    }
}

struct Job {
    accounts: Accounts,
    gen: u64,
    complete: Vec<(u64, TaskRef)>,
}

/// Duerme hasta que toque preguntar o haya algo que completar.
fn next_job(shared: &Shared, due: Instant) -> Option<Job> {
    let mut q = shared.lock();
    loop {
        if q.shutdown {
            return None;
        }
        let left = due.saturating_duration_since(Instant::now());
        if q.sync || !q.complete.is_empty() || left.is_zero() {
            q.sync = false;
            return Some(Job {
                accounts: q.accounts.clone(),
                gen: q.gen,
                complete: std::mem::take(&mut q.complete),
            });
        }
        q = match shared.cv.wait_timeout(q, left) {
            Ok((g, _)) => g,
            Err(p) => p.into_inner().0,
        };
    }
}

/// Lo último bueno de cada calendario, por su dirección: un fallo de red no
/// vacía el planificador.
type Feeds = HashMap<String, (String, Vec<ical::Event>)>;

fn worker_main(shared: &Shared, sink: &EventSink) {
    crate::services::background_thread();
    // Declarado primero para soltarse el último, tras el cliente HTTP.
    let _com = http::MtaGuard::new();
    let mut feeds = Feeds::new();
    let mut due = Instant::now();
    while let Some(job) = next_job(shared, due) {
        // Un cliente por ronda: entre una y otra no queda nada abierto (O34).
        let wait = match Client::new(USER_AGENT) {
            Ok(client) => round(&client, job, &mut feeds, sink),
            Err(e) => {
                crate::pwarn!("calendar: no HTTP client ({e})");
                for (id, _) in job.complete {
                    sink.send(AppEvent::Calendar(CalendarNews::CompleteFailed {
                        gen: job.gen,
                        id,
                        error: SyncError::Offline,
                    }));
                }
                EVERY
            }
        };
        due = Instant::now() + wait;
    }
}

/// Completa lo pendiente y pregunta a todo; devuelve cuánto esperar.
fn round(client: &Client, job: Job, feeds: &mut Feeds, sink: &EventSink) -> Duration {
    let Job { accounts, gen, complete } = job;
    let send = |n| sink.send(AppEvent::Calendar(n));
    let mut wait = EVERY;
    let mut failed = |e: SyncError| wait = wait_after(wait, e);
    if let Some(token) = &accounts.ticktick {
        for (id, task) in complete {
            if let Err(error) = complete_task(client, token, &task) {
                crate::pwarn!("calendar: ticktick task not completed ({error:?})");
                send(CalendarNews::CompleteFailed { gen, id, error });
            }
        }
        let result = ticktick(client, token);
        match &result {
            Ok(v) => crate::pinfo!("calendar: ticktick, {} items", v.len()),
            Err(e) => {
                crate::pwarn!("calendar: ticktick failed ({e:?})");
                failed(*e);
            }
        }
        send(CalendarNews::TickTick { gen, result });
    }
    feeds.retain(|url, _| accounts.google.contains(url));
    if !accounts.google.is_empty() {
        let mut items = Vec::new();
        let mut calendars = Vec::new();
        for (i, url) in accounts.google.iter().enumerate() {
            let error = match google(client, url) {
                Ok(feed) => {
                    crate::pinfo!("calendar: google #{i}, {} items", feed.events.len());
                    feeds.insert(url.clone(), (feed.name, feed.events));
                    None
                }
                Err(e) => {
                    crate::pwarn!("calendar: google #{i} failed ({e:?})");
                    failed(e);
                    Some(e)
                }
            };
            let (name, events) = feeds.get(url).cloned().unwrap_or_default();
            items.extend(google_items(i, events));
            calendars.push((name, error));
        }
        send(CalendarNews::Google { gen, items, calendars });
    }
    wait
}

/// La espera tras un fallo: antes si no hay red, más si el servidor lo pide.
fn wait_after(wait: Duration, e: SyncError) -> Duration {
    match e {
        SyncError::Offline => wait.min(RETRY),
        SyncError::Busy(s) => wait.max(Duration::from_secs(s)).min(MAX_BACKOFF),
        SyncError::Denied | SyncError::Server(_) | SyncError::Unreadable => wait,
    }
}

/// Una respuesta buena, o por qué no lo es.
fn good(r: Result<Response, FetchError>) -> Result<Response, SyncError> {
    match r {
        Ok(r) => match r.status {
            200..=299 => Ok(r),
            // Una dirección secreta restablecida da 404.
            401 | 403 | 404 => Err(SyncError::Denied),
            429 | 503 => Err(SyncError::Busy(r.retry_after_s.unwrap_or(0))),
            n => Err(SyncError::Server(n)),
        },
        Err(FetchError::Timeout | FetchError::Network(_)) => Err(SyncError::Offline),
        Err(FetchError::Other(_)) => Err(SyncError::Unreadable),
    }
}

fn today() -> Date {
    Date::of(&clock::local_now())
}

fn google(client: &Client, url: &str) -> Result<ical::Feed, SyncError> {
    let r = good(client.get(url, TIMEOUT))?;
    let (from, to) = (today().add_days(-DAYS_BACK), today().add_days(DAYS_AHEAD));
    ical::parse(&r.body, from, to, &clock::local_from_unix).ok_or(SyncError::Unreadable)
}

fn ticktick(client: &Client, token: &str) -> Result<Vec<Item>, SyncError> {
    const DAY: i64 = 86_400;
    let now = clock::unix_now();
    let split = now - DAY;
    let mut out: Vec<Item> = Vec::new();
    // Cada respuesta trae 200 como mucho: por separado, lo atrasado no deja
    // fuera lo que viene.
    for (from, to) in [(split, now + DAYS_AHEAD * DAY), (now - OVERDUE_DAYS * DAY, split - 1)] {
        let body = serde_json::json!({ "startDate": fmt_iso(from), "endDate": fmt_iso(to), "status": [0] }).to_string();
        let r = good(client.post_json(&format!("{TICKTICK_API}/task/filter"), token, &body, TIMEOUT))?;
        for i in ticktick_items(&r.body, today(), &clock::local_from_unix).ok_or(SyncError::Unreadable)? {
            if out.iter().all(|o| o.id != i.id) {
                out.push(i);
            }
        }
    }
    Ok(out)
}

fn complete_task(client: &Client, token: &str, t: &TaskRef) -> Result<(), SyncError> {
    let url = format!("{TICKTICK_API}/project/{}/task/{}/complete", encode(&t.project), encode(&t.task));
    good(client.post_json(&url, token, "", TIMEOUT)).map(|_| ())
}

/// La página de TickTick o de Google Calendar que enseña `item`.
pub fn web_page(item: &Item) -> String {
    match &item.task {
        Some(t) => format!("https://ticktick.com/webapp/#p/{}/tasks/{}", encode(&t.project), encode(&t.task)),
        None => {
            let d = item.day;
            format!("https://calendar.google.com/calendar/r/day/{}/{}/{}", d.year, d.month, d.day)
        }
    }
}

// ------------------------------------------------------------- lo que se ve

/// Cómo va una cuenta, para la ventana de ajustes.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Syncing,
    /// Al día desde esta hora.
    Ok(LocalDateTime),
    Failed(SyncError),
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Status::Syncing => t!("Sincronizando…", "Syncing…").into(),
            Status::Ok(at) => {
                let at = notchi_core::todo::fmt_time(at.minute_of_day() as u16);
                tf!("Sincronizado a las {at}", "Synced at {at}")
            }
            Status::Failed(e) => e.text(),
        }
    }
}

/// Las cuentas conectadas, sin sus secretos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalendarView {
    /// El nombre de cada calendario (vacío hasta que se lee) y cómo va.
    pub google: Vec<(String, Status)>,
    pub ticktick: Option<Status>,
}

/// Lo que pide la ventana de ajustes. Sin `Debug`: lleva secretos.
pub enum CalendarCmd {
    AddGoogle(String),
    RemoveGoogle(usize),
    TickTick(Option<String>),
    Sync,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, retry_after_s: Option<u64>) -> Result<Response, FetchError> {
        Ok(Response {
            status,
            body: String::new(),
            retry_after_s,
        })
    }

    #[test]
    fn answers_become_the_right_error() {
        assert!(good(answer(201, None)).is_ok());
        assert_eq!(good(answer(401, None)).unwrap_err(), SyncError::Denied);
        assert_eq!(good(answer(404, None)).unwrap_err(), SyncError::Denied);
        assert_eq!(good(answer(429, Some(7))).unwrap_err(), SyncError::Busy(7));
        assert_eq!(good(answer(500, None)).unwrap_err(), SyncError::Server(500));
        assert_eq!(good(Err(FetchError::Timeout)).unwrap_err(), SyncError::Offline);
    }

    #[test]
    fn the_wait_follows_the_failure() {
        assert_eq!(wait_after(EVERY, SyncError::Offline), RETRY);
        assert_eq!(wait_after(EVERY, SyncError::Busy(1200)), Duration::from_secs(1200));
        assert_eq!(wait_after(EVERY, SyncError::Busy(5)), EVERY);
        assert_eq!(wait_after(EVERY, SyncError::Busy(u64::MAX)), MAX_BACKOFF);
        assert_eq!(wait_after(EVERY, SyncError::Denied), EVERY);
    }
}
