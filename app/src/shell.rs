//! Abrir archivos y carpetas del Shelf con su programa (spec del Shelf 6.3,
//! D84).
//!
//! `ShellExecuteW` nunca corre en el hilo de UI: un controlador del Shell
//! puede montar ahí un bucle modal que se trague los mensajes del notch, y
//! una ruta UNC puede bloquear muchos segundos mientras la red agota el
//! plazo. Cada llamada va en un hilo `notchi-shell` corto (un STA). Solo se
//! abren rutas absolutas (`C:\…` o `\\servidor\recurso\…`); nada de
//! `ms-settings:`, `http:` ni nombres relativos que se buscarían en `PATH`.
//! El log no lleva rutas.

use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, HSTRING};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY, SW_SHOWNORMAL};

/// Llamadas al Shell a la vez. Las que se quedan colgadas en un recurso de
/// red que no responde ocupan una cada una; pasado esto, se rechazan las
/// nuevas en vez de amontonar hilos.
const MAX_IN_FLIGHT: usize = 8;
/// La ruta más larga que se acepta (el límite de las rutas extendidas).
const MAX_PATH_CHARS: usize = 32_767;

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Si `path` es una ruta absoluta que se puede dar al Shell: una unidad con
/// su separador (`C:\`) o una UNC con servidor y recurso.
fn openable(path: &str) -> bool {
    if path.is_empty() || path.chars().count() > MAX_PATH_CHARS {
        return false;
    }
    let b = path.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return true;
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        let mut parts = rest.split('\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        return !server.is_empty() && !share.is_empty() && !server.starts_with('?') && !server.starts_with('.');
    }
    false
}

/// Abre un archivo o una carpeta con su programa, sin esperar.
pub fn open(path: &str) {
    // Una app de la carpeta "Aplicaciones" (`shell:AppsFolder\id`, D131) no
    // es una ruta, pero el Shell la abre igual; nada más fuera de las rutas.
    let shell_app = notchi_core::shell_app::is_shell_app(path);
    if !openable(path) && !shell_app {
        crate::pwarn!("shell: open refused (not an absolute path)");
        return;
    }
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open refused ({MAX_IN_FLIGHT} calls still running)");
        return;
    }
    let target = path.to_string();
    let spawned = std::thread::Builder::new().name("notchi-shell".into()).spawn(move || {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
            if !shell_app && std::fs::metadata(&target).is_err() {
                crate::pwarn!("shell: open refused (not found)");
            } else {
                // El clic fue en el notch, que nunca se activa: sin esto, lo
                // que se abre podría quedar detrás de la ventana de delante.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let r = ShellExecuteW(None, w!("open"), &HSTRING::from(target.as_str()), None, None, SW_SHOWNORMAL);
                if (r.0 as isize) <= 32 {
                    crate::pwarn!("shelf: open failed ({})", r.0 as isize);
                }
            }
            if com {
                CoUninitialize();
            }
        }
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open thread failed to start: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openable_only_absolute_paths() {
        assert!(openable(r"C:\a.txt"));
        assert!(openable(r"c:/Users/x"));
        assert!(openable(r"\\srv\share\a"));
        assert!(!openable("a.txt"));
        assert!(!openable(r"C:a.txt"));
        assert!(!openable("ms-settings:"));
        assert!(!openable("http://x"));
        assert!(!openable(r"\\srv"));
        assert!(!openable(""));
        assert!(!openable(&format!("C:\\{}", "a".repeat(40_000))));
    }
}
