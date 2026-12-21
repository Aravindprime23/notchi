//! El trabajador del Shelf (spec del Shelf 6.5 y 6.6, D84): un hilo
//! `notchi-shelf`, un STA porque es lo que esperan los extractores de
//! miniaturas del Shell, que comprueba rutas (si existen, si son carpeta y
//! su tamaño) y saca miniaturas. Nada de esto toca el disco en el hilo de
//! UI; las respuestas llegan como `AppEvent::ShelfStat` y
//! `AppEvent::ShelfThumb`.
//!
//! * Duerme en su canal: sin peticiones no gasta nada.
//! * Una miniatura ya pedida no se pide dos veces, y cada petición se
//!   contesta una vez, también si el trabajador falla.
//! * Una ruta de red que falla (o tarda) se deja en paz un rato (60 s, que
//!   dobla hasta 10 min), y todo su recurso compartido o unidad si el fallo
//!   dice que no se llega: un servidor caído no atasca el trabajador. Lo que
//!   está en respiro no se contesta (la app conserva lo que sabía).
//! * Las rutas de red piden solo el icono.
//! * El log no lleva rutas ni nombres.

use crate::events::{AppEvent, EventSink};
use crate::gfx::{Image, ImageData};
use crate::services::imaging::{fit_within, source_size, to_pbgra, wic_factory, ComInit};
use notchi_core::shelf::PathInfo;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{Interface, Result as WinResult, HRESULT, HSTRING};
use windows::Win32::Foundation::{
    ERROR_BAD_NETPATH, ERROR_BAD_NET_NAME, ERROR_CONNECTION_REFUSED, ERROR_DEV_NOT_EXIST, ERROR_HOST_UNREACHABLE, ERROR_NETNAME_DELETED,
    ERROR_NETWORK_BUSY, ERROR_NETWORK_UNREACHABLE, ERROR_NOT_CONNECTED, ERROR_NO_LOGON_SERVERS, ERROR_NO_NETWORK, ERROR_NO_NET_OR_BAD_PATH,
    ERROR_REM_NOT_LIST, ERROR_SEM_TIMEOUT, ERROR_UNEXP_NET_ERR, SIZE, WIN32_ERROR,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{IWICBitmapSource, IWICImagingFactory, WICBitmapUsePremultipliedAlpha};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, PathIsNetworkPathW, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
    SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};

/// Los iconos (archivos sin miniatura) van dentro de la tarjeta con aire
/// alrededor, no de borde a borde.
const ICON_FRACTION: f32 = 0.72;
/// Miniaturas que el trabajador recuerda, para no volver a sacar las de un
/// archivo que no cambió.
const THUMB_CACHE: usize = 64;
/// Primer respiro tras fallar una ruta de red; dobla con cada repetición.
const NET_BACKOFF: Duration = Duration::from_secs(60);
/// Respiro más largo para una ruta o un recurso compartido.
const NET_BACKOFF_MAX: Duration = Duration::from_secs(10 * 60);
/// Un fallo de red al menos así de lento quiere decir que no se llega.
const NET_SLOW: Duration = Duration::from_millis(1500);
/// Respiros que se guardan antes de podar los caducados.
const BACKOFF_CAP: usize = 256;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- peticiones

/// Una miniatura pedida. Se contesta una vez: con [`ThumbJob::reply`] o, si
/// se suelta sin contestar (trabajador caído), sin imagen. Antes de
/// contestar sale de [`PENDING`], así que una petición hecha en respuesta a
/// la contestación vuelve a encolarse.
struct ThumbJob {
    path: String,
    px: u32,
    sink: Option<EventSink>,
}

impl ThumbJob {
    fn reply(mut self, image: Option<Image>) {
        self.finish(image);
    }

    fn finish(&mut self, image: Option<Image>) {
        let Some(sink) = self.sink.take() else { return };
        let path = std::mem::take(&mut self.path);
        lock(&PENDING).remove(&path);
        sink.send(AppEvent::ShelfThumb { path, image });
    }
}

impl Drop for ThumbJob {
    fn drop(&mut self) {
        self.finish(None);
    }
}

enum Job {
    Stat(Vec<String>, EventSink),
    Thumb(ThumbJob),
    /// Soltar la caché de miniaturas (con el reposo del GPU, D86).
    Forget,
}

/// Miniaturas pedidas que aún no tienen respuesta (rutas exactas).
static PENDING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static QUEUE: Mutex<Option<Sender<Job>>> = Mutex::new(None);

/// Comprueba `paths` en el trabajador; contesta `AppEvent::ShelfStat` con
/// las que no están en respiro.
pub fn request_stat(paths: Vec<String>, sink: EventSink) {
    if !paths.is_empty() {
        send(Job::Stat(paths, sink));
    }
}

/// Saca la miniatura de `path` a `px` píxeles en el trabajador; contesta
/// `AppEvent::ShelfThumb`. Una ruta ya pedida no se vuelve a pedir.
pub fn request_thumb(path: String, px: u32, sink: EventSink) {
    if !lock(&PENDING).insert(path.clone()) {
        return;
    }
    let job = ThumbJob {
        path,
        px,
        sink: Some(sink),
    };
    if net_blocked(&job.path) {
        job.reply(None);
        return;
    }
    send(Job::Thumb(job));
}

/// Suelta las miniaturas que el trabajador recuerda. Sin trabajador en
/// marcha no hay nada que soltar y no se arranca uno.
pub fn forget() {
    if let Some(tx) = lock(&QUEUE).as_ref() {
        let _ = tx.send(Job::Forget);
    }
}

fn send(mut job: Job) {
    let mut queue = lock(&QUEUE);
    if let Some(tx) = queue.as_ref() {
        match tx.send(job) {
            Ok(()) => return,
            // El trabajador ya no está (no sale solo): se arranca otro.
            Err(mpsc::SendError(j)) => job = j,
        }
    }
    let (tx, rx) = mpsc::channel();
    match std::thread::Builder::new().name("notchi-shelf".into()).spawn(move || worker(rx)) {
        Ok(_) => {
            let _ = tx.send(job);
            *queue = Some(tx);
        }
        Err(e) => {
            // Soltar el trabajo contesta la miniatura sin imagen.
            crate::pwarn!("shelf worker failed to start: {e}");
            *queue = None;
        }
    }
}

fn worker(rx: Receiver<Job>) {
    crate::services::background_thread();
    let _com = ComInit::new(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    let mut thumbs = Thumbs::default();
    // Bloquea mientras no hay nada que hacer: sin sondeo.
    while let Ok(job) = rx.recv() {
        match job {
            Job::Stat(paths, sink) => {
                let out: Vec<(String, PathInfo)> = paths
                    .into_iter()
                    .filter(|p| !net_blocked(p))
                    .filter_map(|p| stat_checked(&p).map(|i| (p, i)))
                    .collect();
                sink.send(AppEvent::ShelfStat(out));
            }
            Job::Thumb(job) => {
                let image = if net_blocked(&job.path) {
                    None
                } else {
                    thumbs.get(&job.path, job.px)
                };
                job.reply(image);
            }
            Job::Forget => thumbs.forget(),
        }
        pump_messages();
    }
}

/// Un STA no debe dejar mensajes sin atender: lo que los componentes del
/// Shell hayan encolado mientras sacaban la miniatura.
fn pump_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ---------------------------------------------------------------- rutas

/// Lo que dice el disco de `path`, sin más.
fn stat_path(path: &str) -> PathInfo {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => PathInfo::Folder,
        Ok(m) => PathInfo::File(m.len()),
        Err(_) => PathInfo::Missing,
    }
}

/// [`stat_path`] con el respiro de red: un fallo de una ruta de red que dice
/// que no se llega no se contesta (None) y deja en respiro su recurso.
fn stat_checked(path: &str) -> Option<PathInfo> {
    let Some(root) = network_root(path) else {
        return Some(stat_path(path));
    };
    let key = status_key(path);
    let started = Instant::now();
    match std::fs::metadata(path) {
        Ok(m) => {
            note_net_success(&key, &root);
            Some(if m.is_dir() { PathInfo::Folder } else { PathInfo::File(m.len()) })
        }
        Err(e) => {
            let code = e.raw_os_error().map(|c| c as u32);
            let elapsed = started.elapsed();
            if share_unreachable(code, elapsed) {
                note_net_failure(&key, &root, code, elapsed);
                None
            } else {
                Some(PathInfo::Missing)
            }
        }
    }
}

fn status_key(path: &str) -> String {
    path.trim().to_lowercase()
}

// ---------------------------------------------------------------- respiro de red

/// Una clave en respiro: nada antes de `until`; `strikes` fallos seguidos.
#[derive(Clone, Copy, Debug)]
struct Strike {
    until: Instant,
    strikes: u32,
}

/// Rutas y recursos de red que fallaron.
#[derive(Default)]
struct Backoff {
    entries: HashMap<String, Strike>,
}

impl Backoff {
    fn blocked(&self, key: &str, now: Instant) -> bool {
        self.entries.get(key).is_some_and(|s| now < s.until)
    }

    /// Apunta un fallo de `key`; devuelve cuánto queda en respiro.
    fn fail(&mut self, key: &str, now: Instant) -> Duration {
        if self.entries.len() >= BACKOFF_CAP && !self.entries.contains_key(key) {
            self.prune(now);
            if self.entries.len() >= BACKOFF_CAP {
                self.entries.clear();
            }
        }
        let strikes = self.entries.get(key).map_or(1, |s| s.strikes.saturating_add(1));
        let delay = backoff_delay(strikes);
        self.entries.insert(
            key.to_string(),
            Strike {
                until: now.checked_add(delay).unwrap_or(now),
                strikes,
            },
        );
        delay
    }

    fn clear(&mut self, key: &str) {
        self.entries.remove(key);
    }

    /// Olvida los que caducaron hace rato (sus fallos ya no cuentan).
    fn prune(&mut self, now: Instant) {
        self.entries
            .retain(|_, s| s.until.checked_add(NET_BACKOFF_MAX).is_none_or(|t| now < t));
    }
}

/// El respiro tras `strikes` fallos seguidos: 60 s, 120 s, 240 s… hasta 10 min.
fn backoff_delay(strikes: u32) -> Duration {
    let doublings = strikes.saturating_sub(1).min(16);
    NET_BACKOFF.saturating_mul(1u32 << doublings).min(NET_BACKOFF_MAX)
}

static BACKOFF: LazyLock<Mutex<Backoff>> = LazyLock::new(|| Mutex::new(Backoff::default()));

/// El recurso compartido (`\\servidor\recurso`) o la unidad (`z:`) de una
/// ruta, en minúsculas. Solo sintaxis: si una letra es una unidad de red lo
/// decide [`network_root`] en el trabajador.
fn net_root(path: &str) -> Option<String> {
    let p = path.trim();
    let (unc, rest) = if let Some(r) = strip_prefix_ci(p, r"\\?\UNC\") {
        (true, r)
    } else if let Some(r) = p.strip_prefix(r"\\?\").or_else(|| p.strip_prefix(r"\\.\")) {
        (false, r)
    } else if let Some(r) = p.strip_prefix(r"\\").or_else(|| p.strip_prefix("//")) {
        (true, r)
    } else {
        (false, p)
    };
    if unc {
        let mut parts = rest.split(['\\', '/']);
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        if server.is_empty() || share.is_empty() {
            return None;
        }
        return Some(format!(r"\\{}\{}", server.to_lowercase(), share.to_lowercase()));
    }
    let b = rest.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| format!("{}:", b[0].to_ascii_lowercase() as char))
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// [`net_root`] cuando `path` está en la red: las UNC siempre, las letras de
/// unidad si el Shell dice que es una unidad de red. Solo en el trabajador.
fn network_root(path: &str) -> Option<String> {
    let root = net_root(path)?;
    if root.starts_with(r"\\") {
        return Some(root);
    }
    let drive = HSTRING::from(format!(r"{root}\"));
    unsafe { PathIsNetworkPathW(&drive) }.as_bool().then_some(root)
}

/// Errores de Win32 que dicen que no se llega al servidor o al recurso.
const NET_ERRORS: [WIN32_ERROR; 15] = [
    ERROR_REM_NOT_LIST,
    ERROR_BAD_NETPATH,
    ERROR_NETWORK_BUSY,
    ERROR_DEV_NOT_EXIST,
    ERROR_UNEXP_NET_ERR,
    ERROR_NETNAME_DELETED,
    ERROR_BAD_NET_NAME,
    ERROR_SEM_TIMEOUT,
    ERROR_NO_NET_OR_BAD_PATH,
    ERROR_NO_NETWORK,
    ERROR_CONNECTION_REFUSED,
    ERROR_NETWORK_UNREACHABLE,
    ERROR_HOST_UNREACHABLE,
    ERROR_NO_LOGON_SERVERS,
    ERROR_NOT_CONNECTED,
];

/// Si un acceso fallido (error `code`, tras `elapsed`) dice que no se llega
/// al recurso: un error de red, o un fallo lento (el redirector agotando el
/// plazo).
fn share_unreachable(code: Option<u32>, elapsed: Duration) -> bool {
    elapsed >= NET_SLOW || code.is_some_and(|c| NET_ERRORS.iter().any(|e| e.0 == c))
}

/// El error de Win32 dentro de un `HRESULT_FROM_WIN32`.
fn win32_code(hr: HRESULT) -> Option<u32> {
    let v = hr.0 as u32;
    (v & 0xFFFF_0000 == 0x8007_0000).then_some(v & 0xFFFF)
}

/// Si `path` (o su recurso o su unidad) está en respiro. Barato: trabajo de
/// cadenas y dos búsquedas.
fn net_blocked(path: &str) -> bool {
    let key = status_key(path);
    let root = net_root(path);
    let now = Instant::now();
    let b = lock(&BACKOFF);
    b.blocked(&key, now) || root.as_deref().is_some_and(|r| b.blocked(r, now))
}

/// Si `path` (o su recurso o su unidad) está en respiro: no se llega a él.
/// Barato; lo usa el hilo de UI para no sacar lo que congelaría el arrastre
/// (D85).
pub fn is_blocked(path: &str) -> bool {
    net_blocked(path)
}

fn note_net_failure(key: &str, root: &str, code: Option<u32>, elapsed: Duration) {
    let now = Instant::now();
    let share_delay = {
        let mut b = lock(&BACKOFF);
        b.fail(key, now);
        share_unreachable(code, elapsed).then(|| b.fail(root, now))
    };
    if let Some(d) = share_delay {
        crate::pinfo!(
            "shelf: a network share is unreachable (error {}, {} ms); skipping it for {} s",
            code.unwrap_or(0),
            elapsed.as_millis(),
            d.as_secs()
        );
    }
}

fn note_net_success(key: &str, root: &str) {
    let mut b = lock(&BACKOFF);
    b.clear(key);
    b.clear(root);
}

// ---------------------------------------------------------------- miniaturas

/// El tamaño que cubre un cuadrado de `px` sin deformar (el lado corto mide
/// `px`); lo que ya es pequeño se queda.
fn cover(w: u32, h: u32, px: u32) -> (u32, u32) {
    let short = w.min(h);
    if short <= px {
        return (w, h);
    }
    let s = px as f64 / short as f64;
    (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
}

/// Un `HBITMAP` del Shell que se borra al soltarse.
struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0);
            }
        }
    }
}

struct Cached {
    stamp: (Option<SystemTime>, u64),
    image: Image,
    used: u64,
}

#[derive(Default)]
struct Thumbs {
    factory: Option<IWICImagingFactory>,
    cache: HashMap<(String, u32), Cached>,
    tick: u64,
}

impl Thumbs {
    fn factory(&mut self) -> WinResult<IWICImagingFactory> {
        if let Some(f) = &self.factory {
            return Ok(f.clone());
        }
        let f = wic_factory()?;
        self.factory = Some(f.clone());
        Ok(f)
    }

    fn forget(&mut self) {
        self.cache = HashMap::new();
    }

    /// La miniatura de `path` a `px` píxeles (o el icono de su tipo), del
    /// caché si el archivo no cambió.
    fn get(&mut self, path: &str, px: u32) -> Option<Image> {
        // Una app de la carpeta "Aplicaciones" (D131): no está en el disco;
        // su icono sale del Shell igual.
        if notchi_core::shell_app::is_shell_app(path) {
            return unsafe { self.extract(path, px, true) }.ok();
        }
        let net = network_root(path);
        let meta = std::fs::metadata(path).ok()?;
        let key = (status_key(path), px);
        let stamp = (meta.modified().ok(), meta.len());
        self.tick += 1;
        if let Some(c) = self.cache.get_mut(&key).filter(|c| c.stamp == stamp) {
            c.used = self.tick;
            return Some(c.image.clone());
        }
        let started = Instant::now();
        match unsafe { self.extract(path, px, meta.is_dir() || net.is_some()) } {
            Ok(image) => {
                if let Some(root) = &net {
                    note_net_success(&key.0, root);
                }
                if self.cache.len() >= THUMB_CACHE && !self.cache.contains_key(&key) {
                    if let Some(oldest) = self.cache.iter().min_by_key(|(_, c)| c.used).map(|(k, _)| k.clone()) {
                        self.cache.remove(&oldest);
                    }
                }
                self.cache.insert(
                    key,
                    Cached {
                        stamp,
                        image: image.clone(),
                        used: self.tick,
                    },
                );
                Some(image)
            }
            Err(e) => {
                if let Some(root) = &net {
                    note_net_failure(&key.0, root, win32_code(e.code()), started.elapsed());
                }
                None
            }
        }
    }

    /// La miniatura del Shell (fotos, vídeos, documentos) o, si no hay o
    /// `icon_only`, el icono de su tipo.
    unsafe fn extract(&mut self, path: &str, px: u32, icon_only: bool) -> WinResult<Image> {
        let factory = self.factory()?;
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        // 96×96 al 100 %; más en pantallas densas para que una miniatura 3:2
        // siga cubriendo la tarjeta.
        let req = ((px as f32 * 1.5).ceil() as i32).max(96);
        let size = SIZE { cx: req, cy: req };
        let get = |flags: SIIGBF| item.GetImage(size, SIIGBF_BIGGERSIZEOK | flags);
        let (hbmp, is_icon) = if icon_only {
            (get(SIIGBF_ICONONLY)?, true)
        } else {
            match get(SIIGBF_THUMBNAILONLY) {
                Ok(h) => (h, false),
                Err(_) => (get(SIIGBF_ICONONLY)?, true),
            }
        };
        // Declarado antes que los objetos de WIC, para borrarlo después.
        let hbmp = OwnedBitmap(hbmp);
        let bitmap = factory.CreateBitmapFromHBITMAP(hbmp.0, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
        let source: IWICBitmapSource = bitmap.cast()?;
        let (w, h) = source_size(&source)?;
        let icon_px = ((px as f32 * ICON_FRACTION).round() as u32).max(16);
        let target = if is_icon { fit_within(w, h, icon_px) } else { cover(w, h, px) };
        let mut pixels = to_pbgra(&factory, &source, (w, h), target)?;
        // Algunos dan DIB de 32 bits con el alfa todo a cero ("sin alfa"):
        // se tratan como opacos.
        if pixels.iter().skip(3).step_by(4).all(|&a| a == 0) {
            for a in pixels.iter_mut().skip(3).step_by(4) {
                *a = 255;
            }
        }
        let (tw, th) = target;
        if is_icon {
            let (cw, ch) = (px.max(tw), px.max(th));
            return Ok(ImageData::new(cw, ch, center_on_canvas(&pixels, tw, th, cw, ch)));
        }
        Ok(ImageData::new(tw, th, pixels))
    }
}

/// Copia una imagen BGRA de `w`×`h` en el centro de un lienzo transparente
/// de `cw`×`ch`.
fn center_on_canvas(src: &[u8], w: u32, h: u32, cw: u32, ch: u32) -> Vec<u8> {
    let mut out = vec![0u8; (cw * ch * 4) as usize];
    let ox = ((cw - w) / 2) as usize;
    let oy = ((ch - h) / 2) as usize;
    let row = (w * 4) as usize;
    for y in 0..h as usize {
        let s = y * row;
        let d = ((oy + y) * cw as usize + ox) * 4;
        out[d..d + row].copy_from_slice(&src[s..s + row]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_path_reports_missing_and_folders() {
        let dir = std::env::temp_dir().join(format!("notchi-shelf-stat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(stat_path(file.to_str().unwrap()), PathInfo::File(3));
        assert_eq!(stat_path(dir.to_str().unwrap()), PathInfo::Folder);
        assert_eq!(stat_path(dir.join("no.txt").to_str().unwrap()), PathInfo::Missing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn network_roots() {
        assert_eq!(net_root(r"\\Server\Share\dir\f.txt").as_deref(), Some(r"\\server\share"));
        assert_eq!(net_root(r"\\server\share").as_deref(), Some(r"\\server\share"));
        assert_eq!(net_root(r"\\server\share\").as_deref(), Some(r"\\server\share"));
        assert_eq!(net_root("//server/share/x").as_deref(), Some(r"\\server\share"));
        assert_eq!(net_root(r"\\?\UNC\Server\Share\x").as_deref(), Some(r"\\server\share"));
        assert_eq!(net_root(r"Z:\photos\a.jpg").as_deref(), Some("z:"));
        assert_eq!(net_root(r"\\?\Z:\photos").as_deref(), Some("z:"));
        assert_eq!(net_root(r"\\server"), None);
        assert_eq!(net_root(r"\\"), None);
        assert_eq!(net_root(r"\\?\Volume{1234}\x"), None);
        assert_eq!(net_root("relative"), None);
        assert_eq!(net_root(""), None);
    }

    #[test]
    fn network_backoff_doubles() {
        assert_eq!(backoff_delay(0), NET_BACKOFF);
        assert_eq!(backoff_delay(1), NET_BACKOFF);
        assert_eq!(backoff_delay(2), NET_BACKOFF * 2);
        assert_eq!(backoff_delay(3), NET_BACKOFF * 4);
        assert_eq!(backoff_delay(5), NET_BACKOFF_MAX);
        assert_eq!(backoff_delay(u32::MAX), NET_BACKOFF_MAX);
        assert!(NET_BACKOFF >= Duration::from_secs(60));
    }

    #[test]
    fn network_backoff_blocks_until_it_expires() {
        let t0 = Instant::now();
        let mut b = Backoff::default();
        assert!(!b.blocked("k", t0));
        assert_eq!(b.fail("k", t0), NET_BACKOFF);
        assert!(b.blocked("k", t0));
        assert!(b.blocked("k", t0 + NET_BACKOFF - Duration::from_secs(1)));
        assert!(!b.blocked("k", t0 + NET_BACKOFF));
        assert!(!b.blocked("other", t0));
        let t1 = t0 + NET_BACKOFF;
        assert_eq!(b.fail("k", t1), NET_BACKOFF * 2);
        assert!(b.blocked("k", t1 + NET_BACKOFF));
        b.clear("k");
        assert!(!b.blocked("k", t1));
        assert_eq!(b.fail("k", t1), NET_BACKOFF);
    }

    #[test]
    fn network_backoff_stays_bounded() {
        let t0 = Instant::now();
        let mut b = Backoff::default();
        for i in 0..BACKOFF_CAP * 3 {
            b.fail(&format!("k{i}"), t0);
        }
        assert!(b.entries.len() <= BACKOFF_CAP);
        let late = t0 + NET_BACKOFF + NET_BACKOFF_MAX;
        b.fail("fresh", late);
        assert!(b.blocked("fresh", late));
        assert_eq!(b.entries.len(), 1);
    }

    #[test]
    fn forget_empties_the_cache() {
        let mut t = Thumbs::default();
        t.cache.insert(
            ("c:/a.png".into(), 40),
            Cached {
                stamp: (None, 1),
                image: ImageData::new(1, 1, vec![0; 4]),
                used: 1,
            },
        );
        t.forget();
        assert!(t.cache.is_empty());
    }

    #[test]
    fn cover_fills_the_tile() {
        assert_eq!(cover(400, 200, 52), (104, 52));
        assert_eq!(cover(40, 30, 52), (40, 30));
    }
}
