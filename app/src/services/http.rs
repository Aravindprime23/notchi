//! Peticiones HTTPS mínimas (GET y POST de JSON) sobre el `HttpClient` de WinRT
//! (`Windows.Web.Http`).
//!
//! Cada llamada bloquea hasta que llega la respuesta (cabeceras y cuerpo) o
//! vence el plazo, así que solo se usa en hilos de servicio, nunca en el de
//! UI. Esperar no cuesta CPU: el hilo duerme en un canal que la devolución
//! `Completed` de la operación señala; al vencer el plazo la operación se
//! cancela.
//!
//! [`Client`] conserva un `HttpClient` (y su pool de conexiones) mientras se
//! usa; el servicio de letras lo suelta tras un minuto sin peticiones (O34).

use std::fmt;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::core::{h, RuntimeType, HSTRING};
use windows::Foundation::{AsyncOperationWithProgressCompletedHandler, AsyncStatus, IAsyncOperationWithProgress, Uri};
use windows::Storage::Streams::{DataReader, IBuffer, UnicodeEncoding};
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior, HttpCookieUsageBehavior};
use windows::Web::Http::{HttpClient, HttpMethod, HttpRequestMessage, HttpResponseMessage, HttpStringContent, IHttpContent};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

pub use pure::parse_retry_after;
use pure::{decode_body, network_detail};

/// Presupuesto de una petición: conexión + cabeceras + cuerpo.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(8);

/// Los cuerpos mayores se rechazan (nada de lo que pide el notch se acerca).
const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

/// Una respuesta completa.
#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    /// El cuerpo decodificado como UTF-8 (sin BOM, bytes inválidos sustituidos).
    pub body: String,
    /// Segundos que el servidor pidió esperar (`Retry-After`, delta o fecha HTTP).
    pub retry_after_s: Option<u64>,
}

/// Por qué una petición no produjo respuesta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// No llegó nada dentro del plazo; la petición se canceló.
    Timeout,
    /// Fallo de DNS, conexión o TLS: no hay camino al servidor.
    Network(String),
    /// Cualquier otra cosa (URL mala, fallo COM, cuerpo enorme o ilegible…).
    Other(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Timeout => f.write_str("timed out"),
            FetchError::Network(s) | FetchError::Other(s) => f.write_str(s),
        }
    }
}

/// Mantiene el hilo en el apartamento COM multihilo mientras vive la guarda.
/// Equilibrada: `CoUninitialize` solo se llama en `drop` si el `CoInitializeEx`
/// correspondiente tuvo éxito (`S_OK` o `S_FALSE`). Un hilo que ya es de un
/// solo hilo (`RPC_E_CHANGED_MODE`) se deja en paz; WinRT también funciona
/// ahí, pero será un hilo de UI y no debe bloquearse.
pub struct MtaGuard {
    initialized: bool,
}

impl MtaGuard {
    pub fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            crate::pwarn!("http: called on a single-threaded apartment thread; requests block this thread");
        } else if let Err(e) = hr.ok() {
            crate::pwarn!("http: CoInitializeEx failed ({e})");
        }
        Self { initialized: hr.is_ok() }
    }
}

impl Default for MtaGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MtaGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { CoUninitialize() };
        }
    }
}

/// Un cliente HTTP reutilizable que envía un `User-Agent` fijo.
///
/// Se crea y se usa en un hilo de servicio que esté en un apartamento COM
/// (ver [`MtaGuard`]); se suelta antes de abandonar ese apartamento.
///
/// Sin la caché HTTP ni las cookies de WinINet (O34): las letras ya tienen su
/// caché en disco, y otra copia debajo solo ocupa sitio; un reintento tiene
/// que llegar al servidor. Con descompresión, si el servidor comprime.
pub struct Client {
    http: HttpClient,
}

/// El filtro del cliente: sin caché, sin cookies y con descompresión. Lo que
/// una versión vieja de Windows no tenga se deja como esté.
fn filter() -> windows::core::Result<HttpBaseProtocolFilter> {
    let f = HttpBaseProtocolFilter::new()?;
    if let Ok(cache) = f.CacheControl() {
        let _ = cache.SetReadBehavior(HttpCacheReadBehavior::NoCache);
        let _ = cache.SetWriteBehavior(HttpCacheWriteBehavior::NoCache);
    }
    let _ = f.SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies);
    let _ = f.SetAutomaticDecompression(true);
    // Un 401 es una respuesta, no una ventana que pida la contraseña.
    let _ = f.SetAllowUI(false);
    Ok(f)
}

impl Client {
    pub fn new(user_agent: &str) -> Result<Self, FetchError> {
        let http = match filter() {
            Ok(f) => HttpClient::Create(&f),
            Err(_) => HttpClient::new(),
        }
        .map_err(|e| other("could not create an HTTP client", &e))?;
        let headers = http
            .DefaultRequestHeaders()
            .map_err(|e| other("could not set request headers", &e))?;
        let ua = HSTRING::from(user_agent);
        // La colección tipada valida "producto/versión (comentario)"; si un UA
        // futuro no pasara, se envía la cabecera en crudo.
        let parsed = headers.UserAgent().and_then(|c| c.TryParseAdd(&ua)).unwrap_or(false);
        if !parsed && !headers.TryAppendWithoutValidation(h!("User-Agent"), &ua).unwrap_or(false) {
            crate::pwarn!("http: could not set the User-Agent header");
        }
        Ok(Self { http })
    }

    /// GET `url`. Cualquier estado HTTP cuenta como respuesta; solo la falta
    /// de respuesta es un error.
    pub fn get(&self, url: &str, timeout: Duration) -> Result<Response, FetchError> {
        let deadline = Instant::now() + timeout;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| other("invalid URL", &e))?;
        let op = self.http.GetAsync(&uri).map_err(classify)?;
        let resp = wait(&op, deadline)?;
        let out = read_response(&resp, deadline);
        let _ = resp.Close();
        out
    }

    /// POST de `json` (vacío: sin cuerpo) a `url` con un token `Bearer`.
    pub fn post_json(&self, url: &str, token: &str, json: &str, timeout: Duration) -> Result<Response, FetchError> {
        let deadline = Instant::now() + timeout;
        let bad = |e: windows::core::Error| other("invalid request", &e);
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(bad)?;
        let req = HttpRequestMessage::Create(&HttpMethod::Post().map_err(bad)?, &uri).map_err(bad)?;
        let auth = HSTRING::from(format!("Bearer {token}"));
        req.Headers()
            .and_then(|h| h.TryAppendWithoutValidation(h!("Authorization"), &auth))
            .map_err(bad)?;
        if !json.is_empty() {
            let body = HttpStringContent::CreateFromStringWithEncodingAndMediaType(
                &HSTRING::from(json),
                UnicodeEncoding::Utf8,
                h!("application/json"),
            )
            .map_err(bad)?;
            req.SetContent(&body).map_err(bad)?;
        }
        let op = self.http.SendRequestAsync(&req).map_err(classify)?;
        let resp = wait(&op, deadline)?;
        let out = read_response(&resp, deadline);
        let _ = resp.Close();
        out
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.http.Close();
    }
}

fn read_response(resp: &HttpResponseMessage, deadline: Instant) -> Result<Response, FetchError> {
    let status = resp.StatusCode().map_err(|e| other("response without a status", &e))?;
    let status = status.0.clamp(0, u16::MAX as i32) as u16;
    let retry_after_s = header(resp, "Retry-After").and_then(|v| parse_retry_after(&v, crate::clock::unix_now()));
    let body = match resp.Content() {
        Ok(content) => {
            let body = read_body(&content, deadline);
            let _ = content.Close();
            body?
        }
        // Sin objeto de contenido (algunas respuestas 204/304).
        Err(_) => String::new(),
    };
    Ok(Response {
        status,
        body,
        retry_after_s,
    })
}

fn read_body(content: &IHttpContent, deadline: Instant) -> Result<String, FetchError> {
    if let Ok(len) = content.Headers().and_then(|h| h.ContentLength()).and_then(|r| r.Value()) {
        if len > MAX_BODY_BYTES {
            return Err(FetchError::Other(format!("response too large ({len} bytes)")));
        }
    }
    let op = content.ReadAsBufferAsync().map_err(classify)?;
    let buf = wait(&op, deadline)?;
    let len = buf.Length().unwrap_or(0);
    if u64::from(len) > MAX_BODY_BYTES {
        return Err(FetchError::Other(format!("response too large ({len} bytes)")));
    }
    let bytes = buffer_bytes(&buf)?;
    Ok(decode_body(&bytes))
}

fn buffer_bytes(buf: &IBuffer) -> Result<Vec<u8>, FetchError> {
    let len = buf.Length().map_err(|e| other("unreadable response body", &e))?;
    if len == 0 {
        return Ok(Vec::new());
    }
    let reader = DataReader::FromBuffer(buf).map_err(|e| other("unreadable response body", &e))?;
    let mut bytes = vec![0u8; len as usize];
    reader.ReadBytes(&mut bytes).map_err(|e| other("unreadable response body", &e))?;
    // Devolver el buffer en vez de cerrarlo con el lector.
    let _ = reader.DetachBuffer();
    Ok(bytes)
}

fn header(resp: &HttpResponseMessage, name: &str) -> Option<String> {
    let headers = resp.Headers().ok()?;
    let key = HSTRING::from(name);
    // `Lookup` falla si la clave no existe, así que se pregunta antes.
    if !headers.HasKey(&key).unwrap_or(false) {
        return None;
    }
    headers.Lookup(&key).ok().map(|v| v.to_string_lossy())
}

/// Bloquea hasta que `op` termina o pasa `deadline` (y entonces la cancela).
fn wait<T, P>(op: &IAsyncOperationWithProgress<T, P>, deadline: Instant) -> Result<T, FetchError>
where
    T: RuntimeType + 'static,
    P: RuntimeType + 'static,
{
    if op.Status().map_err(classify)? == AsyncStatus::Started {
        let (tx, rx) = mpsc::channel::<()>();
        // Corre en un hilo del pool, o al momento si `op` ya terminó.
        let done = AsyncOperationWithProgressCompletedHandler::new(move |_, _| {
            let _ = tx.send(());
            Ok(())
        });
        op.SetCompleted(&done).map_err(classify)?;
        let left = deadline.saturating_duration_since(Instant::now());
        if let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(left) {
            let _ = op.Cancel();
            return Err(FetchError::Timeout);
        }
    }
    match op.Status().map_err(classify)? {
        // Con `Error`, GetResults devuelve el código de fallo de la operación.
        AsyncStatus::Completed | AsyncStatus::Error => op.GetResults().map_err(classify),
        AsyncStatus::Canceled => Err(FetchError::Other("request cancelled".into())),
        _ => {
            // El manejador de finalización desapareció sin dispararse.
            let _ = op.Cancel();
            Err(FetchError::Timeout)
        }
    }
}

fn classify(e: windows::core::Error) -> FetchError {
    let code = e.code().0 as u32;
    // Los errores de WinINet / WinHTTP son códigos Win32 12001..=12199 (HRESULT 0x80072EE1..).
    let win32 = if code & 0xFFFF_0000 == 0x8007_0000 { code & 0xFFFF } else { 0 };
    match win32 {
        12002 => FetchError::Timeout,
        12001..=12199 => FetchError::Network(format!("{} (0x{code:08X})", network_detail(win32))),
        _ => other("request failed", &e),
    }
}

fn other(what: &str, e: &windows::core::Error) -> FetchError {
    let msg = e.message();
    let msg = msg.trim();
    if msg.is_empty() {
        FetchError::Other(format!("{what} (0x{:08X})", e.code().0 as u32))
    } else {
        FetchError::Other(format!("{what}: {msg} (0x{:08X})", e.code().0 as u32))
    }
}

/// Ayudantes sin sistema operativo (con tests en cualquier host).
mod pure {
    use notchi_core::datetime::{days_from_civil, days_in_month};

    /// Segundos de espera según un valor `Retry-After`: delta en segundos
    /// (`"120"`) o una fecha HTTP (IMF-fixdate o la forma obsoleta RFC 850),
    /// relativa a `now_unix`. Una fecha pasada significa "ahora" (0).
    pub fn parse_retry_after(value: &str, now_unix: i64) -> Option<u64> {
        let v = value.trim();
        if v.is_empty() {
            return None;
        }
        if v.bytes().all(|b| b.is_ascii_digit()) {
            // Un delta absurdo satura; quien llama lo acota de todos modos.
            return Some(v.parse::<u64>().unwrap_or(u64::MAX));
        }
        let at = parse_http_date(v)?;
        Some(at.saturating_sub(now_unix).max(0) as u64)
    }

    /// `"Sun, 06 Nov 1994 08:49:37 GMT"` o `"Sunday, 06-Nov-94 08:49:37 GMT"`
    /// → segundos unix.
    pub fn parse_http_date(s: &str) -> Option<i64> {
        let (_weekday, rest) = s.split_once(',')?;
        let mut parts = rest.split_whitespace();
        let first = parts.next()?;
        let (day, mon, year) = if first.contains('-') {
            // RFC 850: 06-Nov-94
            let mut dmy = first.split('-');
            let day = dmy.next()?;
            let mon = dmy.next()?;
            let yy: i32 = dmy.next()?.parse().ok()?;
            let year = if yy < 100 {
                if yy < 70 {
                    2000 + yy
                } else {
                    1900 + yy
                }
            } else {
                yy
            };
            (day, mon, year)
        } else {
            (first, parts.next()?, parts.next()?.parse().ok()?)
        };
        let day: u8 = day.parse().ok()?;
        let month = month_number(mon)?;
        let mut hms = parts.next()?.split(':');
        let hour: i64 = hms.next()?.parse().ok()?;
        let minute: i64 = hms.next()?.parse().ok()?;
        let second: i64 = hms.next()?.parse().ok()?;
        if hms.next().is_some() || !matches!(parts.next()?, "GMT" | "UTC") || parts.next().is_some() {
            return None;
        }
        if !(1970..=9999).contains(&year) || day == 0 || day > days_in_month(year, month) || hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
    }

    fn month_number(m: &str) -> Option<u8> {
        const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let m = m.to_ascii_lowercase();
        MONTHS.iter().position(|x| *x == m).map(|i| i as u8 + 1)
    }

    /// Bytes de la respuesta → texto: UTF-8 con BOM opcional; las secuencias
    /// inválidas pasan a U+FFFD en vez de tumbar la respuesta entera.
    pub fn decode_body(bytes: &[u8]) -> String {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// Descripción corta de un error WinINet/WinHTTP (Win32 12001..=12199).
    pub fn network_detail(win32: u32) -> &'static str {
        match win32 {
            12007 => "server not found",
            12029 => "could not connect",
            12030 => "connection aborted",
            12031 => "connection reset",
            12152 => "invalid server response",
            12157 | 12175 => "secure connection failed",
            12037 | 12038 | 12044 | 12045 => "certificate problem",
            _ => "network error",
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn retry_after_delta_seconds() {
            assert_eq!(parse_retry_after("120", 0), Some(120));
            assert_eq!(parse_retry_after("  7 ", 0), Some(7));
            assert_eq!(parse_retry_after("0", 0), Some(0));
            assert_eq!(parse_retry_after("99999999999999999999999", 0), Some(u64::MAX));
            assert_eq!(parse_retry_after("", 0), None);
            assert_eq!(parse_retry_after("-5", 0), None);
            assert_eq!(parse_retry_after("soon", 0), None);
        }

        #[test]
        fn retry_after_http_dates() {
            // La fecha de ejemplo de la RFC 9110.
            let t = parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT");
            assert_eq!(t, Some(784_111_777));
            assert_eq!(parse_http_date("Sunday, 06-Nov-94 08:49:37 GMT"), Some(784_111_777));
            assert_eq!(parse_retry_after("Sun, 06 Nov 1994 08:49:57 GMT", 784_111_777), Some(20));
            // Ya pasada → esperar 0.
            assert_eq!(parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", 784_200_000), Some(0));
            assert_eq!(parse_http_date("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199));
        }

        #[test]
        fn rejects_malformed_dates() {
            assert_eq!(parse_http_date("Sun 06 Nov 1994 08:49:37 GMT"), None);
            assert_eq!(parse_http_date("Sun, 31 Feb 2023 08:49:37 GMT"), None);
            assert_eq!(parse_http_date("Sun, 06 Nov 1994 25:00:00 GMT"), None);
            assert_eq!(parse_http_date("Sun, 06 Foo 1994 08:49:37 GMT"), None);
            assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 PST"), None);
            assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49 GMT"), None);
        }

        #[test]
        fn decodes_utf8_with_bom_and_garbage() {
            assert_eq!(decode_body(b"\xEF\xBB\xBF{\"a\":1}"), "{\"a\":1}");
            assert_eq!(decode_body("caf\u{e9}".as_bytes()), "caf\u{e9}");
            assert_eq!(decode_body(b"ok\xFF"), "ok\u{FFFD}");
            assert_eq!(decode_body(b""), "");
        }

        #[test]
        fn names_common_network_errors() {
            assert_eq!(network_detail(12007), "server not found");
            assert_eq!(network_detail(12029), "could not connect");
            assert_eq!(network_detail(12100), "network error");
        }
    }
}
