//! "Start with Windows": un valor en HKCU\Software\Microsoft\Windows\CurrentVersion\Run.

use crate::events::{AppEvent, EventSink};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("Notchi");
/// El nombre de antes (D115).
const LEGACY_VALUE: PCWSTR = w!("StaBar");

/// Ponerlo (si `set` es Some), luego leerlo, en un hilo propio, y enviar lo
/// que es como `AppEvent::Autostart`. El notch sigue dibujando mientras tanto.
pub fn report(sink: EventSink, set: Option<bool>) {
    let spawned = std::thread::Builder::new().name("autostart".into()).spawn(move || {
        crate::services::background_thread();
        let legacy = remove_legacy();
        if legacy {
            crate::pinfo!("autostart: removed the old StaBar value");
        }
        if let Some(on) = after_legacy(set, legacy) {
            if let Err(e) = set_enabled(on) {
                crate::pwarn!("autostart: turning it {} failed: {e}", if on { "on" } else { "off" });
            }
        } else if is_enabled() {
            heal();
        }
        sink.send(AppEvent::Autostart(is_enabled()));
    });
    if let Err(e) = spawned {
        crate::pwarn!("autostart: no thread to read it on: {e}");
    }
}

/// Al desinstalar (D151): quita el valor `Notchi` si apunta dentro de `root`,
/// la carpeta que Rusty Files va a borrar. `true` si lo quitó.
pub fn forget_inside(root: &std::path::Path) -> bool {
    match read_value() {
        Some(v) if notchi_core::addon::run_value_inside(&v, root) => set_enabled(false).is_ok(),
        _ => false,
    }
}

pub fn is_enabled() -> bool {
    let Ok(key) = open_run_key(KEY_READ) else { return false };
    let mut size = 0u32;
    let ok = unsafe { RegQueryValueExW(key, VALUE, None, None, None, Some(&mut size)) }.is_ok();
    unsafe {
        let _ = RegCloseKey(key);
    }
    ok && size > 0
}

/// Adónde debe apuntar el valor: como complemento de Rusty Files, al
/// lanzador estable (que se deja al día aquí; D141); si no, a este exe.
fn wanted_target() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let layout = crate::addon::layout();
    if layout.is_addon() {
        if let Some(launcher) = crate::addon::refresh_launcher() {
            return launcher;
        }
        if matches!(layout, notchi_core::addon::Layout::Addon { .. }) {
            // Sin lanzador (disco lleno, permisos): este exe, que funciona
            // hasta la próxima actualización.
            return exe;
        }
    }
    layout.run_target(&exe)
}

/// Encendido al arrancar: si el valor apunta adonde no debe (otra versión del
/// complemento, un exe que ya no existe), se reescribe (D141).
fn heal() {
    let Some(current) = read_value() else { return };
    let wanted = wanted_target();
    let addon = crate::addon::layout().is_addon();
    if notchi_core::addon::should_rewrite_run(&current, &wanted, addon, |p| p.is_file()) {
        match set_enabled(true) {
            Ok(()) => crate::pinfo!("autostart: value pointed elsewhere; rewritten"),
            Err(e) => crate::pwarn!("autostart: rewriting the value failed: {e}"),
        }
    }
}

/// El texto del valor `Notchi`, si está.
fn read_value() -> Option<String> {
    let key = open_run_key(KEY_READ).ok()?;
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let ok = unsafe { RegQueryValueExW(key, VALUE, None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut size)) }.is_ok();
    unsafe {
        let _ = RegCloseKey(key);
    }
    if !ok {
        return None;
    }
    let n = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..n]);
    Some(text.trim_end_matches('\0').to_string())
}

pub fn set_enabled(on: bool) -> Result<()> {
    let key = open_run_key(KEY_READ | KEY_WRITE)?;
    let res = if on {
        let value = notchi_core::addon::run_value(&wanted_target());
        let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        unsafe { RegSetValueExW(key, VALUE, 0, REG_SZ, Some(bytes)).ok() }
    } else {
        match unsafe { RegDeleteValueW(key, VALUE) }.ok() {
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
            r => r,
        }
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    res
}

fn open_run_key(access: REG_SAM_FLAGS) -> Result<HKEY> {
    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, access, &mut key).ok()? };
    Ok(key)
}

/// Lo que hay que poner en la clave Run sabiendo si estaba el valor viejo
/// de StaBar: si arrancaba con Windows, Notchi también (D115).
fn after_legacy(set: Option<bool>, legacy_found: bool) -> Option<bool> {
    set.or(legacy_found.then_some(true))
}

/// El valor que dejaba StaBar en la clave Run: se quita, y dice si estaba.
fn remove_legacy() -> bool {
    let Ok(key) = open_run_key(KEY_READ | KEY_WRITE) else {
        return false;
    };
    let found = unsafe { RegDeleteValueW(key, LEGACY_VALUE) }.is_ok();
    unsafe {
        let _ = RegCloseKey(key);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_stabar_value_carries_over() {
        assert_eq!(after_legacy(None, true), Some(true), "StaBar arrancaba: Notchi también");
        assert_eq!(after_legacy(None, false), None);
        assert_eq!(after_legacy(Some(false), true), Some(false), "lo que se pide manda");
    }

    #[test]
    fn run_value_is_the_product_name() {
        assert_eq!(unsafe { VALUE.to_string() }.unwrap(), "Notchi");
    }
}
