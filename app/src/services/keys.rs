//! Bloq Mayús y la distribución de teclado (spec de avisos y HUDs, 6.4; D98).
//!
//! Un gancho `WH_KEYBOARD_LL` en su propio hilo, `notchi-keys`, que no hace
//! nada más: así una tecla nunca espera al hilo de UI (un frame pesado, un
//! menú abierto) y Windows no lo da por colgado. El gancho no guarda, no
//! cuenta y no anota ninguna tecla: mira si es Bloq Mayús o un modificador
//! que suelta, se lo dice a su hilo con un mensaje y llama a
//! `CallNextHookEx` al momento. Nunca se traga una tecla.
//!
//! El hilo lee el estado después (un temporizador de 40 ms deja que Windows
//! procese la pulsación) y manda `AppEvent::CapsLock` o
//! `AppEvent::Language`. Al arrancar manda los valores de ahora, que la app
//! guarda sin avisar.

use crate::events::{AppEvent, EventSink};
use notchi_core::sysnews::{klid_from_hkl, short_lang, KeyEdge, Klid, LayoutWatch};
use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SENGLISHLANGUAGENAME, LOCALE_SLOCALIZEDLANGUAGENAME};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, VK_CAPITAL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
    VK_SPACE,
};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_QUIT,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};

/// Del gancho a su hilo: se pulsó Bloq Mayús / se soltó un modificador.
const WM_CAPS: u32 = WM_APP + 20;
const WM_LANG: u32 = WM_APP + 21;
/// Del gancho a su hilo: se pulsó un modificador; mirar la distribución de
/// ahora, antes del posible cambio (si cambió por otra vía, como la barra de
/// tareas, también es noticia).
const WM_LANG_BEFORE: u32 = WM_APP + 22;
/// El tiempo que se deja a Windows para procesar la pulsación.
const SETTLE_MS: u32 = 40;
/// `LOCALE_SISO639LANGNAME2` ("spa", "eng"); windows 0.58 no lo exporta.
const LOCALE_SISO639LANGNAME2: u32 = 0x67;

thread_local! {
    /// El estado del hilo de teclas (solo lo toca ese hilo).
    static KEYS: RefCell<Keys> = RefCell::new(Keys::default());
}

#[derive(Default)]
struct Keys {
    tid: u32,
    caps: KeyEdge,
    caps_timer: usize,
    lang_timer: usize,
    layout: LayoutWatch,
}

pub struct KeysService {
    tid: u32,
    thread: Option<JoinHandle<()>>,
}

impl KeysService {
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchi-keys".into())
            .spawn(move || run(sink, ready_tx))
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("keys thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(tid)) => Ok(Self { tid, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "keys thread died")),
        }
    }
}

impl Drop for KeysService {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(sink: EventSink, ready: mpsc::Sender<windows::core::Result<u32>>) {
    let tid = unsafe { GetCurrentThreadId() };
    // El hilo apenas trabaja, pero cada tecla del sistema lo espera: con la
    // CPU llena (un juego), no debe quedarse sin turno ni pasarse del
    // `LowLevelHooksTimeout`, o Windows quita el gancho sin avisar (D98).
    if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) } {
        crate::pwarn!("keys: could not raise the hook thread priority ({e})");
    }
    let hook = unsafe {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), hmod, 0)
    };
    let hook = match hook {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    KEYS.with(|k| k.borrow_mut().tid = tid);
    let _ = ready.send(Ok(tid));
    // Los valores de ahora: la app los guarda sin avisar.
    sink.send(AppEvent::CapsLock(caps_on()));
    if let Some((hwnd, hkl)) = foreground_layout() {
        KEYS.with(|k| k.borrow_mut().layout.update(hwnd, hkl));
        if let Some((short, layout)) = layout_names(hkl) {
            sink.send(AppEvent::Language { short, layout });
        }
    }
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.as_bool() {
        match msg.message {
            WM_CAPS => KEYS.with(|k| {
                let mut k = k.borrow_mut();
                let t = k.caps_timer;
                k.caps_timer = unsafe { SetTimer(HWND::default(), t, SETTLE_MS, None) };
            }),
            WM_LANG => KEYS.with(|k| {
                let mut k = k.borrow_mut();
                let t = k.lang_timer;
                k.lang_timer = unsafe { SetTimer(HWND::default(), t, SETTLE_MS * 4, None) };
            }),
            WM_LANG_BEFORE => lang_check(&sink),
            WM_TIMER => {
                let id = msg.wParam.0;
                let (caps, lang) = KEYS.with(|k| {
                    let k = k.borrow();
                    (id == k.caps_timer, id == k.lang_timer)
                });
                unsafe {
                    let _ = KillTimer(HWND::default(), id);
                }
                if caps {
                    KEYS.with(|k| k.borrow_mut().caps_timer = 0);
                    sink.send(AppEvent::CapsLock(caps_on()));
                } else if lang {
                    KEYS.with(|k| k.borrow_mut().lang_timer = 0);
                    lang_check(&sink);
                }
            }
            _ => unsafe {
                DispatchMessageW(&msg);
            },
        }
    }
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
}

/// El gancho: mira la tecla, avisa a su hilo y la deja pasar. Nada más.
unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: con HC_ACTION, lParam apunta a un KBDLLHOOKSTRUCT válido
        // mientras dura la llamada; solo se lee el código de tecla.
        let vk = unsafe { (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let up = matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP);
        if vk == VK_CAPITAL.0 as u32 && (down || up) {
            KEYS.with(|k| {
                let mut k = k.borrow_mut();
                if k.caps.press(down) {
                    let _ = unsafe { PostThreadMessageW(k.tid, WM_CAPS, WPARAM(0), LPARAM(0)) };
                }
            });
        } else if (up || down) && is_switch_key(vk) {
            let msg = if up { WM_LANG } else { WM_LANG_BEFORE };
            KEYS.with(|k| {
                let _ = unsafe { PostThreadMessageW(k.borrow().tid, msg, WPARAM(0), LPARAM(0)) };
            });
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Mira la distribución de la ventana en primer plano y, si cambió dentro
/// de la misma ventana, la manda.
fn lang_check(sink: &EventSink) {
    if let Some((hwnd, hkl)) = foreground_layout() {
        let news = KEYS.with(|k| k.borrow_mut().layout.update(hwnd, hkl));
        if let Some((short, layout)) = news.then(|| layout_names(hkl)).flatten() {
            sink.send(AppEvent::Language { short, layout });
        }
    }
}

/// Las teclas que, al soltarlas, pueden haber cambiado la distribución
/// (Alt+Mayús, Ctrl+Mayús, Win+Espacio).
fn is_switch_key(vk: u32) -> bool {
    [
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LMENU,
        VK_RMENU,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LWIN,
        VK_RWIN,
        VK_SPACE,
    ]
    .iter()
    .any(|k| k.0 as u32 == vk)
}

fn caps_on() -> bool {
    let state = unsafe { GetKeyState(VK_CAPITAL.0 as i32) };
    state & 1 != 0
}

/// La ventana en primer plano y la distribución de su hilo.
fn foreground_layout() -> Option<(isize, u64)> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    let tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
    let hkl = unsafe { GetKeyboardLayout(tid) };
    Some((hwnd.0 as isize, hkl.0 as usize as u64))
}

/// "SPA" y el nombre de la distribución ("Spanish", "Latin American").
fn layout_names(hkl: u64) -> Option<(String, String)> {
    let lang = (hkl & 0xFFFF) as u32;
    let mut name = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(lang, Some(&mut name), 0) };
    if n <= 1 {
        return None;
    }
    let locale = PCWSTR(name.as_ptr());
    let info = |kind: u32| -> Option<String> {
        let mut buf = [0u16; 128];
        let n = unsafe { GetLocaleInfoEx(locale, kind, Some(&mut buf)) };
        (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
    };
    let short = short_lang(&info(LOCALE_SISO639LANGNAME2)?);
    // La subclave se busca una vez y sirve para los dos nombres.
    let key = layout_key(klid_from_hkl(hkl));
    let layout = pick_layout_name(
        key.as_deref().and_then(layout_display_name),
        info(LOCALE_SLOCALIZEDLANGUAGENAME),
        key.as_deref()
            .and_then(|k| reg_string(k, "Layout Text"))
            .or_else(|| info(LOCALE_SENGLISHLANGUAGENAME)),
    )?;
    Some((short, layout))
}

const LAYOUTS: &str = "SYSTEM\\CurrentControlSet\\Control\\Keyboard Layouts";

/// La subclave de la distribución en el registro.
fn layout_key(klid: Klid) -> Option<String> {
    let key = match klid {
        Klid::Direct(k) => k,
        Klid::LayoutId(id) => find_layout_id(id)?,
    };
    Some(format!("{LAYOUTS}\\{key}"))
}

/// `Layout Display Name` (`@%SystemRoot%\system32\input.dll,-5030`), que
/// Windows resuelve en su idioma: "Español" (D111). `Layout Text` está
/// siempre en inglés.
fn layout_display_name(key: &str) -> Option<String> {
    let raw = reg_string(key, "Layout Display Name")?;
    let mut buf = [0u16; 128];
    unsafe { SHLoadIndirectString(&HSTRING::from(raw.as_str()), &mut buf, None) }.ok()?;
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// La subclave cuyo `Layout Id` vale `id` ("0002").
fn find_layout_id(id: u16) -> Option<String> {
    let want = format!("{id:04x}");
    let mut root = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(LAYOUTS), 0, KEY_READ, &mut root) }
        .ok()
        .ok()?;
    let mut found = None;
    for i in 0.. {
        let mut buf = [0u16; 16];
        let mut len = buf.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(
                root,
                i,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                windows::core::PWSTR::null(),
                None,
                None,
            )
        };
        if r.is_err() {
            break;
        }
        let sub = String::from_utf16_lossy(&buf[..len as usize]);
        if reg_string(&format!("{LAYOUTS}\\{sub}"), "Layout Id").is_some_and(|v| v.eq_ignore_ascii_case(&want)) {
            found = Some(sub);
            break;
        }
    }
    unsafe {
        let _ = RegCloseKey(root);
    }
    found
}

fn reg_string(path: &str, value: &str) -> Option<String> {
    let mut buf = [0u16; 128];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let n = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n])).filter(|s| !s.is_empty())
}

/// El nombre de la distribución que se enseña: el de Windows en su idioma
/// ("Español"); si no lo da, el del idioma en el de Windows; y si tampoco,
/// el `Layout Text` del registro, que siempre está en inglés.
fn pick_layout_name(display: Option<String>, language: Option<String>, layout_text: Option<String>) -> Option<String> {
    [display, language, layout_text]
        .into_iter()
        .flatten()
        .find(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_name_wins_over_the_english_one() {
        let s = |x: &str| Some(x.to_string());
        assert_eq!(pick_layout_name(s("Español"), s("español"), s("Spanish")), s("Español"));
        assert_eq!(pick_layout_name(None, s("español (España)"), s("Spanish")), s("español (España)"));
        assert_eq!(pick_layout_name(None, None, s("Spanish")), s("Spanish"));
        assert_eq!(
            pick_layout_name(Some(String::new()), None, s("Spanish")),
            s("Spanish"),
            "vacío no cuenta"
        );
    }
}
