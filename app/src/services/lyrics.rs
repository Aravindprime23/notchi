//! Letras sincronizadas de LRCLIB, con caché en disco y cortesía hacia el
//! servidor.
//!
//! Un hilo `notch-lyrics` duerme en una variable de condición hasta que la
//! app pide la letra de una canción ([`LyricsService::request`]); la petición
//! más nueva gana y una búsqueda en curso para otra canción se abandona en
//! su siguiente paso. Cada paso ([`lookup_plan`]) se detiene en la primera
//! respuesta usable: caché fresca, `/api/get` con y sin álbum, `/api/search`
//! y, en navegadores, las lecturas alternativas del título del vídeo. Una
//! respuesta solo plana se guarda y se sigue buscando una sincronizada.
//!
//! Cortesía: un segundo entre peticiones, `429`/`Retry-After` respetado
//! (hasta 15 min), 8 s de plazo por petición; tras un error de red se
//! reintenta a los 30 s y a los 120 s mientras la canción siga siendo la
//! actual, nunca más de dos veces. Ninguna petición sale a otro sitio que
//! `lrclib.net` (`STABAR_LYRICS_API` cambia la base, para pruebas).

use crate::events::{AppEvent, EventSink, LyricsResult};
use crate::services::http::{self, Client, FetchError};
use crate::state::MediaSession;
use notchi_core::lrclib::{self, LrclibRecord, TrackQuery, API_BASE};
use notchi_core::lyrics_cache::{breaker_wait, duration_secs, is_fresh, lyrics_for, prune_victims, retry_delay, usable, CacheEntry};
use notchi_core::lyrics_lookup::{lookup_plan, Step};
use notchi_core::nowplaying;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Quién pregunta, como pide LRCLIB (nombre, versión y un contacto). Sin
/// repositorio público todavía (asunto A3 de la hoja de ruta). Sin tildes a
/// propósito: las cabeceras HTTP deben ir en ASCII.
const USER_AGENT: &str = concat!("Notchi/", env!("CARGO_PKG_VERSION"), " (Windows; sin URL publica aun)");
const SOURCE: &str = "LRCLIB";
/// Mínimo entre dos peticiones.
const MIN_GAP: Duration = Duration::from_secs(1);
/// Espera tras un 429 sin `Retry-After`, y la máxima que se acepta.
const DEFAULT_BACKOFF: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// Una espera más larga que esto no se hace en línea: se devuelve un error con reintento.
const MAX_INLINE_WAIT: Duration = Duration::from_secs(5);
/// Reintentos diferidos por canción (a 30 s y 120 s).
const MAX_RETRIES: u32 = 2;
/// Poda de la caché cada tantas escrituras, y con la primera.
const PRUNE_EVERY_WRITES: u32 = 50;
/// Sin peticiones durante esto, el cliente HTTP (y sus conexiones) se suelta (O34).
const CLIENT_IDLE: Duration = Duration::from_secs(60);
const CACHE_MAX: usize = 2000;
const CACHE_KEEP: usize = 1600;
const MSG_BUSY: &str = "LRCLIB is busy";

// ----------------------------------------------------------------- servicio

pub struct LyricsService {
    shared: Arc<Shared>,
}

impl LyricsService {
    pub fn start(sink: EventSink) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("notchi-lyrics".into())
            .spawn(move || worker_main(worker, sink))?;
        Ok(Self { shared })
    }

    /// Encender o apagar las peticiones a LRCLIB (la caché sigue sirviendo).
    pub fn set_online(&self, on: bool) {
        self.shared.offline.store(!on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Buscar la letra de `session`. La petición más nueva gana; una
    /// búsqueda en curso de otra canción se abandona en su siguiente paso.
    pub fn request(&self, session: &MediaSession) {
        let job = Job {
            track_key: session.track_key.clone(),
            query: TrackQuery {
                title: session.title.clone(),
                artist: session.artist.clone(),
                album: session.album.clone(),
                duration_s: duration_secs(session.timeline.duration_s),
            },
            browser: nowplaying::is_browser(&session.app_id),
            attempt: 0,
        };
        let mut q = self.shared.lock();
        q.newest_key = job.track_key.clone();
        q.retry = None;
        q.pending = Some(job);
        drop(q);
        self.shared.cv.notify_all();
    }
}

impl Drop for LyricsService {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.cv.notify_all();
    }
}

#[derive(Clone)]
struct Job {
    track_key: String,
    query: TrackQuery,
    /// Una pestaña de navegador: el título es el de un vídeo ("Artista - Canción").
    browser: bool,
    /// 0 en una petición nueva, n en el n-ésimo reintento diferido.
    attempt: u32,
}

#[derive(Default)]
struct Queue {
    /// El siguiente trabajo; una petición nueva lo sustituye.
    pending: Option<Job>,
    /// Un reintento diferido de la canción actual, cuando llegue su hora.
    retry: Option<(Instant, Job)>,
    /// Clave de la petición más nueva; lo demás está caducado.
    newest_key: String,
    shutdown: bool,
}

#[derive(Default)]
struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    /// Con las letras apagadas en los ajustes: solo la caché, sin pedir
    /// nada a LRCLIB (D105).
    offline: std::sync::atomic::AtomicBool,
}

impl Shared {
    /// La cola son datos planos: un fallo en otro hilo no la deja
    /// inconsistente, así que se recupera del envenenamiento.
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.q.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn wait_for<'a>(&self, g: MutexGuard<'a, Queue>, timeout: Option<Duration>) -> MutexGuard<'a, Queue> {
        match timeout {
            Some(d) => match self.cv.wait_timeout(g, d) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            },
            None => self.cv.wait(g).unwrap_or_else(|p| p.into_inner()),
        }
    }
}

// ----------------------------------------------------------------- hilo

/// Por qué una búsqueda paró sin respuesta.
enum Halt {
    /// La sustituyó una canción más nueva, o se apaga: no decir nada.
    Abandoned,
    /// Mostrar `msg`; reintentar en `retry_at` si la canción sigue siendo la actual.
    Failed { msg: String, retry_at: Option<Instant> },
}

enum Fetched {
    Found(LrclibRecord),
    Missing,
}

fn worker_main(shared: Arc<Shared>, sink: EventSink) {
    crate::services::background_thread();
    // Declarado primero para soltarse el último, tras el cliente HTTP.
    let _com = http::MtaGuard::new();
    let cache_dir = crate::paths::lyrics_cache_dir();
    if let Err(e) = fs::create_dir_all(&cache_dir) {
        crate::pwarn!("lyrics cache: cannot create {}: {e}", cache_dir.display());
    }
    // La poda va con la primera escritura, no al arrancar (O33): una sesión
    // que solo lee de la caché no recorre la carpeta.
    let api_base = std::env::var("STABAR_LYRICS_API")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| API_BASE.to_string());
    let mut w = Worker {
        shared,
        sink,
        cache_dir,
        api_base,
        client: None,
        last_request: None,
        blocked_until: None,
        server_fails: 0,
        writes: PRUNE_EVERY_WRITES - 1,
    };
    while let Some(job) = w.next_job() {
        w.process(job);
    }
}

struct Worker {
    shared: Arc<Shared>,
    sink: EventSink,
    cache_dir: PathBuf,
    api_base: String,
    /// Se crea al primer uso y se reutiliza (pool de conexiones).
    client: Option<Client>,
    /// Cuándo terminó la última petición a LRCLIB.
    last_request: Option<Instant>,
    /// Sin peticiones antes de esto (el servidor pidió esperar o falla).
    blocked_until: Option<Instant>,
    /// Fallos seguidos del servidor o de la red, sin una respuesta buena en
    /// medio: abren el disyuntor (`breaker_wait`, O4).
    server_fails: u32,
    /// Escrituras en la caché desde la última poda.
    writes: u32,
}

impl Worker {
    /// Duerme hasta que hay trabajo: una petición encolada o un reintento
    /// que ya toca; `None` al apagar. Con un minuto sin peticiones suelta el
    /// cliente HTTP (O34).
    fn next_job(&mut self) -> Option<Job> {
        let shared = Arc::clone(&self.shared);
        let mut q = shared.lock();
        loop {
            if q.shutdown {
                return None;
            }
            if let Some(job) = q.pending.take() {
                return Some(job);
            }
            let timeout = match &q.retry {
                Some((at, _)) => {
                    let now = Instant::now();
                    if *at <= now {
                        return q.retry.take().map(|(_, job)| job);
                    }
                    Some(*at - now)
                }
                None => None,
            };
            let timeout = match self.client.as_ref().map(|_| client_left(self.last_request.map(|t| t.elapsed()))) {
                Some(None) => {
                    self.client = None;
                    crate::pdebug!("lyrics: HTTP client released");
                    timeout
                }
                Some(Some(left)) => Some(timeout.map_or(left, |t| t.min(left))),
                None => timeout,
            };
            q = shared.wait_for(q, timeout);
        }
    }

    fn is_current(&self, job: &Job) -> bool {
        let q = self.shared.lock();
        !q.shutdown && q.newest_key == job.track_key
    }

    fn deliver(&self, job: &Job, result: LyricsResult) {
        if self.is_current(job) {
            self.sink.send(AppEvent::Lyrics {
                track_key: job.track_key.clone(),
                result,
            });
        }
    }

    fn process(&mut self, job: Job) {
        match self.lookup(&job) {
            Ok(result) => self.deliver(&job, result),
            Err(Halt::Abandoned) => {}
            Err(Halt::Failed { msg, retry_at }) => {
                self.deliver(&job, LyricsResult::Error(msg));
                if let Some(at) = retry_at {
                    self.schedule_retry(job, at);
                }
            }
        }
    }

    fn schedule_retry(&self, job: Job, at: Instant) {
        if job.attempt >= MAX_RETRIES {
            return;
        }
        let mut q = self.shared.lock();
        if q.shutdown || q.newest_key != job.track_key || q.pending.is_some() {
            return;
        }
        crate::pinfo!(
            "lyrics: retry {} in {} s",
            job.attempt + 1,
            at.saturating_duration_since(Instant::now()).as_secs()
        );
        q.retry = Some((
            at,
            Job {
                attempt: job.attempt + 1,
                ..job
            },
        ));
        // El único que espera es este mismo hilo, y ahora no está esperando.
    }

    fn lookup(&mut self, job: &Job) -> Result<LyricsResult, Halt> {
        let q = lrclib::normalize_query(&job.query);
        if q.title.trim().is_empty() {
            // Nada que buscar; contestar para que la UI no se quede en "cargando".
            return Ok(LyricsResult::NotFound);
        }
        let key = lrclib::cache_key(&q);
        let path = self.cache_dir.join(format!("{key}.json"));
        let cached = read_cache(&path);
        if let Some(entry) = &cached {
            if is_fresh(entry, crate::clock::unix_now()) {
                crate::pdebug!("lyrics {key}: from cache");
                return Ok(to_result(entry.record.as_ref(), job));
            }
        }
        if self.shared.offline.load(std::sync::atomic::Ordering::Relaxed) {
            // Sin Internet por los ajustes: lo que haya en la caché, aunque
            // haya caducado, o nada.
            crate::pinfo!("lyrics {key}: offline (settings)");
            return Ok(to_result(cached.as_ref().and_then(|e| e.record.as_ref()), job));
        }
        match self.fetch(job, &q) {
            Ok(Fetched::Found(record)) => {
                crate::pinfo!(
                    "lyrics {key}: {}",
                    if record.instrumental {
                        "instrumental"
                    } else if record.has_synced() {
                        "synced"
                    } else {
                        "plain"
                    }
                );
                self.store(&path, &CacheEntry::new(Some(record.clone()), crate::clock::unix_now()));
                Ok(to_result(Some(&record), job))
            }
            Ok(Fetched::Missing) => {
                crate::pinfo!("lyrics {key}: not on LRCLIB");
                self.store(&path, &CacheEntry::new(None, crate::clock::unix_now()));
                Ok(LyricsResult::NotFound)
            }
            Err(Halt::Failed { msg, retry_at }) => match cached.as_ref().and_then(|e| e.record.as_ref()) {
                // Un acierto caducado vale más que un error.
                Some(record) => Ok(to_result(Some(record), job)),
                None => Err(Halt::Failed { msg, retry_at }),
            },
            Err(Halt::Abandoned) => Err(Halt::Abandoned),
        }
    }

    fn store(&mut self, path: &Path, entry: &CacheEntry) {
        write_cache(path, entry);
        self.writes += 1;
        if self.writes >= PRUNE_EVERY_WRITES {
            self.writes = 0;
            prune_cache(&self.cache_dir);
        }
    }

    /// Recorre los pasos del plan tras la caché. Una respuesta solo plana se
    /// guarda y se sigue buscando una sincronizada; un 5xx se anota y, si al
    /// final no hay nada, se devuelve como error (no se cachea el fallo).
    fn fetch(&mut self, job: &Job, q: &TrackQuery) -> Result<Fetched, Halt> {
        let mut server_failed = None;
        let mut plain: Option<LrclibRecord> = None;
        let guesses = lrclib::title_guesses(q);
        for step in lookup_plan(q, job.browser) {
            let found = match step {
                Step::Cache => continue,
                // `/api/get` necesita artista.
                Step::Get { .. } if q.artist.is_empty() => continue,
                Step::Get { with_album } => {
                    let gq = if with_album {
                        q.clone()
                    } else {
                        TrackQuery {
                            album: String::new(),
                            ..q.clone()
                        }
                    };
                    match self.get(job, &gq, &mut server_failed)? {
                        GetOutcome::Record(r) => Some(r),
                        GetOutcome::Missing => None,
                        // LRCLIB rechazó la forma de la consulta: el get sin álbum también fallaría.
                        GetOutcome::Rejected => None,
                    }
                }
                Step::Search => self.search(job, q, false, &mut server_failed)?,
                Step::SearchTitle => self.search(job, q, true, &mut server_failed)?,
                Step::Guess(n) => match guesses.get(n) {
                    Some(gq) => self.search(job, gq, false, &mut server_failed)?,
                    None => None,
                },
            };
            if let Some(record) = found {
                if complete(&record) {
                    return Ok(Fetched::Found(record));
                }
                plain.get_or_insert(record);
            }
        }
        match plain {
            Some(record) => Ok(Fetched::Found(record)),
            None => server_failed.map_or(Ok(Fetched::Missing), Err),
        }
    }

    fn get(&mut self, job: &Job, q: &TrackQuery, server_failed: &mut Option<Halt>) -> Result<GetOutcome, Halt> {
        let resp = self.call(job, &lrclib::get_url(q))?;
        match resp.status {
            200 => match lrclib::parse_get(&resp.body) {
                Ok(record) if usable(&record) => Ok(GetOutcome::Record(record)),
                Ok(_) => Ok(GetOutcome::Missing),
                Err(e) => Err(self.bad_reply(job, "/api/get", &e)),
            },
            // No existe esa firma: probar la siguiente, más laxa.
            404 => Ok(GetOutcome::Missing),
            400 => Ok(GetOutcome::Rejected),
            // Una firma que LRCLIB no tiene la manda a fuentes externas, que
            // pueden dar 503 cuando están ocupadas; la búsqueda solo lee su
            // propia base y suele funcionar.
            s if s >= 500 => {
                server_failed.get_or_insert(self.http_error(job, s));
                Ok(GetOutcome::Missing)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    /// `/api/search` por título y artista principal (o solo por título,
    /// `title_only`, D119); la mejor coincidencia usable. Un 5xx se anota en
    /// `server_failed` y aquí cuenta como nada.
    fn search(
        &mut self,
        job: &Job,
        q: &TrackQuery,
        title_only: bool,
        server_failed: &mut Option<Halt>,
    ) -> Result<Option<LrclibRecord>, Halt> {
        let search = TrackQuery {
            title: q.title.clone(),
            artist: if title_only {
                String::new()
            } else {
                lrclib::primary_artist(&q.artist)
            },
            album: String::new(),
            duration_s: q.duration_s,
        };
        let resp = self.call(job, &lrclib::search_url(&search))?;
        match resp.status {
            200 => match lrclib::parse_search(&resp.body) {
                Ok(records) => {
                    let best = if title_only {
                        lrclib::best_title_match(&records, q)
                    } else {
                        lrclib::best_match(&records, q)
                    };
                    Ok(best.filter(|r| usable(r)).cloned())
                }
                Err(e) => Err(self.bad_reply(job, "/api/search", &e)),
            },
            400 | 404 => Ok(None),
            s if s >= 500 => {
                let failed = self.http_error(job, s);
                server_failed.get_or_insert(failed);
                Ok(None)
            }
            s => Err(self.http_error(job, s)),
        }
    }

    /// Una petición con su espera de cortesía. Un 429 fija la espera
    /// compartida; si es corta se aguanta y se repite la petición una vez.
    fn call(&mut self, job: &Job, url: &str) -> Result<http::Response, Halt> {
        let url = url.replacen(API_BASE, &self.api_base, 1);
        for _ in 0..2 {
            self.pace(job)?;
            let client = match self.client.take() {
                Some(c) => c,
                None => Client::new(USER_AGENT).map_err(|e| {
                    crate::pwarn!("lyrics: {e}");
                    Halt::Failed {
                        msg: "Lyrics are unavailable".into(),
                        retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                    }
                })?,
            };
            let res = client.get(&url, http::DEFAULT_TIMEOUT);
            self.client = Some(client);
            self.last_request = Some(Instant::now());
            match res {
                Ok(r) if r.status == 429 => {
                    let wait = r.retry_after_s.map(Duration::from_secs).unwrap_or(DEFAULT_BACKOFF).min(MAX_BACKOFF);
                    crate::pwarn!("lyrics: LRCLIB rate limit, backing off {} s", wait.as_secs());
                    self.blocked_until = Some(Instant::now() + wait);
                    // `pace` aguanta una espera corta o falla con reintento.
                }
                Ok(r) => {
                    if r.status >= 500 {
                        self.server_failed(r.retry_after_s);
                    } else {
                        self.server_fails = 0;
                    }
                    return Ok(r);
                }
                Err(e) => {
                    crate::pwarn!("lyrics: request failed: {e}");
                    self.server_failed(None);
                    let msg = match e {
                        FetchError::Timeout => "LRCLIB didn't answer in time",
                        FetchError::Network(_) => "Can't reach LRCLIB",
                        FetchError::Other(_) => "Lyrics are unavailable",
                    };
                    return Err(Halt::Failed {
                        msg: msg.into(),
                        retry_at: Some(Instant::now() + retry_delay(job.attempt)),
                    });
                }
            }
        }
        Err(self.busy())
    }

    /// Espera el hueco de cortesía o la pausa pedida por el servidor. Aborta
    /// si la canción cambia o el servicio se apaga; falla (con reintento) si
    /// la espera sería larga.
    fn pace(&self, job: &Job) -> Result<(), Halt> {
        let mut until = self.last_request.map(|t| t + MIN_GAP);
        if let Some(b) = self.blocked_until {
            until = Some(until.map_or(b, |u| u.max(b)));
        }
        let Some(until) = until else {
            return if self.is_current(job) { Ok(()) } else { Err(Halt::Abandoned) };
        };
        if until.saturating_duration_since(Instant::now()) > MAX_INLINE_WAIT {
            return Err(self.busy());
        }
        let mut q = self.shared.lock();
        loop {
            if q.shutdown || q.newest_key != job.track_key {
                return Err(Halt::Abandoned);
            }
            let now = Instant::now();
            if now >= until {
                return Ok(());
            }
            q = self.shared.wait_for(q, Some(until - now));
        }
    }

    /// Un fallo del servidor o de la red: con el segundo seguido, ninguna
    /// petición (de esta canción ni de las siguientes) hasta que pase el
    /// respiro (O4); los reintentos caen al final de él con `busy`.
    fn server_failed(&mut self, retry_after_s: Option<u64>) {
        self.server_fails += 1;
        if let Some(wait) = breaker_wait(self.server_fails, retry_after_s) {
            let until = Instant::now() + wait;
            self.blocked_until = Some(self.blocked_until.map_or(until, |b| b.max(until)));
            crate::pwarn!("lyrics: LRCLIB keeps failing; no requests for {} s", wait.as_secs());
        }
    }

    fn busy(&self) -> Halt {
        let at = self.blocked_until.unwrap_or_else(Instant::now).max(Instant::now() + MIN_GAP);
        Halt::Failed {
            msg: MSG_BUSY.into(),
            retry_at: Some(at),
        }
    }

    fn http_error(&self, job: &Job, status: u16) -> Halt {
        crate::pwarn!("lyrics: LRCLIB answered HTTP {status}");
        // Un fallo del servidor merece reintento; otros errores de cliente no.
        let retry_at = (status >= 500).then(|| Instant::now() + retry_delay(job.attempt));
        Halt::Failed {
            msg: format!("LRCLIB error {status}"),
            retry_at,
        }
    }

    /// Un 200 que no es JSON de LRCLIB (portal cautivo, proxy, cambio de
    /// API): nunca se cachea como fallo.
    fn bad_reply(&self, job: &Job, endpoint: &str, err: &str) -> Halt {
        crate::pwarn!("lyrics: unreadable {endpoint} reply: {err}");
        Halt::Failed {
            msg: "Unexpected reply from LRCLIB".into(),
            retry_at: Some(Instant::now() + retry_delay(job.attempt)),
        }
    }
}

enum GetOutcome {
    Record(LrclibRecord),
    Missing,
    Rejected,
}

/// Un registro que cierra la búsqueda: letra sincronizada o "instrumental".
fn complete(r: &LrclibRecord) -> bool {
    r.instrumental || r.has_full_synced()
}

fn to_result(record: Option<&LrclibRecord>, job: &Job) -> LyricsResult {
    if record.is_some_and(|r| r.instrumental) {
        return LyricsResult::Instrumental;
    }
    match record.and_then(|r| lyrics_for(r, job.query.duration_s)) {
        Some(lyrics) => LyricsResult::Found {
            lyrics,
            source: SOURCE.into(),
        },
        None => LyricsResult::NotFound,
    }
}

// ------------------------------------------------------------------ caché

fn read_cache(path: &Path) -> Option<CacheEntry> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            crate::pwarn!("lyrics cache: cannot read {}: {e}", path.display());
            // UTF-8 inválido es un archivo dañado; lo demás puede ser pasajero.
            if e.kind() == io::ErrorKind::InvalidData {
                let _ = fs::remove_file(path);
            }
            return None;
        }
    };
    match serde_json::from_str::<CacheEntry>(&text) {
        Ok(entry) if entry.v == CacheEntry::VERSION => Some(entry),
        Ok(_) => None,
        Err(e) => {
            crate::pwarn!("lyrics cache: dropping unreadable {}: {e}", path.display());
            let _ = fs::remove_file(path);
            None
        }
    }
}

/// Cuánto le queda al cliente HTTP sin peticiones antes de soltarse, o
/// `None` si ya toca (también si nunca hizo ninguna).
fn client_left(idle: Option<Duration>) -> Option<Duration> {
    CLIENT_IDLE.checked_sub(idle?).filter(|d| !d.is_zero())
}

fn write_cache(path: &Path, entry: &CacheEntry) {
    if let Err(e) = notchi_core::store::write_json_atomic(path, entry) {
        crate::pwarn!("lyrics cache: cannot write {}: {e}", path.display());
    }
}

/// Quita restos de escrituras interrumpidas y acota la carpeta (las entradas
/// más viejas se van primero).
fn prune_cache(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("tmp") => {
                let _ = fs::remove_file(&path);
            }
            Some("json") => {
                let modified = entry.metadata().and_then(|m| m.modified()).ok();
                files.push((modified, path));
            }
            _ => {}
        }
    }
    let victims = prune_victims(files, CACHE_MAX, CACHE_KEEP);
    if !victims.is_empty() {
        crate::pinfo!("lyrics cache: pruning {} old entries", victims.len());
    }
    for path in victims {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_http_client_goes_after_a_quiet_minute() {
        assert_eq!(client_left(Some(Duration::from_secs(10))), Some(Duration::from_secs(50)));
        assert_eq!(client_left(Some(CLIENT_IDLE)), None);
        assert_eq!(client_left(Some(Duration::from_secs(600))), None);
        assert_eq!(client_left(None), None, "sin peticiones no hay por qué tenerlo");
    }

    #[test]
    fn user_agent_names_the_product_in_ascii() {
        assert!(
            USER_AGENT.starts_with(concat!("Notchi/", env!("CARGO_PKG_VERSION"), " ")),
            "{USER_AGENT}"
        );
        assert!(USER_AGENT.is_ascii());
    }
}
