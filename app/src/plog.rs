//! Log mínimo a archivo: %LOCALAPPDATA%\Notchi\notchi.log (rotado al pasar de 1 MB).
//!
//! Notchi (O18, O19, D122): el archivo se abre una vez y no por línea; rota
//! también con la app en marcha; una línea igual a la anterior no se repite
//! (se cuenta y se anota "×N" con la siguiente distinta); y `pdebug!` solo
//! escribe con `STABAR_LOG=debug`, sin formatear nada si está apagado.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Al pasar de aquí, el log pasa a `.old.log` y empieza otro.
const MAX_BYTES: u64 = 1_000_000;

static LOG: Mutex<Option<Log>> = Mutex::new(None);
static DEBUG: AtomicBool = AtomicBool::new(false);

struct Log {
    path: PathBuf,
    file: Option<File>,
    bytes: u64,
    repeat: Repeat,
    /// Búferes que se reutilizan: una línea no reserva memoria (O43).
    key: String,
    line: String,
}

/// Las líneas iguales seguidas: cuántas se callaron.
#[derive(Default)]
struct Repeat {
    last: String,
    count: u32,
}

impl Repeat {
    /// Si `key` repite la anterior, se calla (devuelve None). Si no, devuelve
    /// cuántas se callaron de la anterior, para anotarlo antes.
    fn next(&mut self, key: &str) -> Option<u32> {
        if key == self.last {
            self.count += 1;
            return None;
        }
        self.last.clear();
        self.last.push_str(key);
        Some(std::mem::take(&mut self.count))
    }
}

pub fn init(path: PathBuf) {
    DEBUG.store(
        std::env::var("STABAR_LOG").is_ok_and(|v| v.eq_ignore_ascii_case("debug")),
        Ordering::Relaxed,
    );
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
        // El log de antes del cambio de nombre (D115): nadie lo lee ni lo rota.
        let _ = fs::remove_file(dir.join("stabar.log"));
    }
    let mut log = Log {
        path,
        file: None,
        bytes: 0,
        repeat: Repeat::default(),
        key: String::new(),
        line: String::new(),
    };
    log.open();
    if let Ok(mut g) = LOG.lock() {
        *g = Some(log);
    }
}

impl Log {
    /// Abre el archivo para añadir; si ya pasa del tope, lo rota antes.
    fn open(&mut self) {
        let size = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if size > MAX_BYTES {
            self.file = None;
            let _ = fs::rename(&self.path, self.path.with_extension("old.log"));
        }
        self.bytes = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
    }

    fn put(&mut self, line: &str) {
        if self.file.is_none() {
            self.open();
        }
        let ok = self.file.as_mut().is_some_and(|f| f.write_all(line.as_bytes()).is_ok());
        if !ok {
            // Se reabre con la línea siguiente (el archivo pudo desaparecer).
            self.file = None;
            return;
        }
        self.bytes += line.len() as u64;
        if self.bytes > MAX_BYTES {
            self.file = None;
            self.open();
        }
    }
}

/// Si `pdebug!` escribe (`STABAR_LOG=debug`).
pub fn debug_on() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

pub fn write(level: &str, msg: &str) {
    use std::fmt::Write as _;
    let t = crate::clock::local_now();
    let stamp = |s: &mut String| {
        let _ = write!(
            s,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} ",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        );
    };
    if cfg!(debug_assertions) {
        let mut s = String::new();
        stamp(&mut s);
        eprintln!("{s}[{level}] {msg}");
    }
    let Ok(mut g) = LOG.lock() else { return };
    let Some(log) = g.as_mut() else { return };
    // La clave y la línea van en búferes que se reutilizan (O43).
    log.key.clear();
    let _ = write!(log.key, "[{level}] {msg}");
    let Some(quiet) = log.repeat.next(&log.key) else { return };
    let mut line = std::mem::take(&mut log.line);
    line.clear();
    if quiet > 0 {
        stamp(&mut line);
        let _ = writeln!(line, "[INFO] (the previous line repeated ×{quiet})");
    }
    stamp(&mut line);
    line.push_str(&log.key);
    line.push('\n');
    log.put(&line);
    log.line = line;
}

#[macro_export]
macro_rules! pinfo {
    ($($t:tt)*) => { $crate::plog::write("INFO", &format!($($t)*)) };
}

#[macro_export]
macro_rules! pwarn {
    ($($t:tt)*) => { $crate::plog::write("WARN", &format!($($t)*)) };
}

#[macro_export]
macro_rules! perror {
    ($($t:tt)*) => { $crate::plog::write("ERROR", &format!($($t)*)) };
}

/// Detalle para diagnosticar: solo con `STABAR_LOG=debug` (O19). Apagado no
/// formatea nada.
#[macro_export]
macro_rules! pdebug {
    ($($t:tt)*) => {
        if $crate::plog::debug_on() {
            $crate::plog::write("DEBUG", &format!($($t)*))
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_like_the_previous_is_counted_not_written() {
        let mut r = Repeat::default();
        assert_eq!(r.next("a"), Some(0));
        assert_eq!(r.next("a"), None);
        assert_eq!(r.next("a"), None);
        assert_eq!(r.next("b"), Some(2), "con la siguiente distinta, cuántas se callaron");
        assert_eq!(r.next("a"), Some(0));
    }

    #[test]
    fn the_log_rotates_while_running() {
        let dir = std::env::temp_dir().join(format!("notchi-plog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notchi.log");
        let mut log = Log {
            path: path.clone(),
            file: None,
            bytes: 0,
            repeat: Repeat::default(),
            key: String::new(),
            line: String::new(),
        };
        let line = format!("{}\n", "x".repeat(999));
        for _ in 0..1_100 {
            log.put(&line);
        }
        let old = fs::metadata(path.with_extension("old.log")).map(|m| m.len()).unwrap_or(0);
        let cur = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert!(old > MAX_BYTES, "lo de antes pasó a .old.log");
        assert!(cur < MAX_BYTES, "y el log siguió desde cero");
        drop(log);
        let _ = fs::remove_dir_all(&dir);
    }
}
