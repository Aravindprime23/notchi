//! Abrir archivos y carpetas del Shelf con su programa (spec del Shelf 6.3,
//! D84), y traer al frente la ventana de lo que suena (D159, al final).
//!
//! `ShellExecuteW` nunca corre en el hilo de UI: un controlador del Shell
//! puede montar ahí un bucle modal que se trague los mensajes del notch, y
//! una ruta UNC puede bloquear muchos segundos mientras la red agota el
//! plazo. Cada llamada va en un hilo `notchi-shell` corto (un STA). Solo se
//! abren rutas absolutas (`C:\…` o `\\servidor\recurso\…`); nada de
//! `ms-settings:`, `http:` ni nombres relativos que se buscarían en `PATH`.
//! El log no lleva rutas.

use notchi_core::nowplaying::{pick_window, WindowInfo};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetLastActivePopup, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, ASFW_ANY, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, SW_SHOWNORMAL,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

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

/// Las páginas que se pueden abrir en el navegador.
fn is_calendar_page(url: &str) -> bool {
    let site = ["https://ticktick.com/", "https://calendar.google.com/"];
    site.iter().any(|s| url.starts_with(s)) && url.bytes().all(|b| b.is_ascii_graphic() && b != b'"')
}

/// Abre en el navegador una página de TickTick o de Google Calendar.
pub fn open_calendar_page(url: &str) {
    if is_calendar_page(url) {
        launch(url, false);
    } else {
        crate::pwarn!("shell: open refused (not a calendar page)");
    }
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
    launch(path, !shell_app);
}

/// `ShellExecute` en un hilo; con `on_disk`, solo si `path` existe.
fn launch(path: &str, on_disk: bool) {
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        crate::pwarn!("shell: open refused ({MAX_IN_FLIGHT} calls still running)");
        return;
    }
    let target = path.to_string();
    let spawned = std::thread::Builder::new().name("notchi-shell".into()).spawn(move || {
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
            if on_disk && std::fs::metadata(&target).is_err() {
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

/// `System.AppUserModel.ID`: la app a la que pertenece una ventana.
const PKEY_APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

/// Trae al frente la ventana de la app `app_id` que reproduce `media_title`
/// (D159). Recorre las ventanas solo aquí, al pulsar el botón, y en el hilo de
/// UI: Windows deja cambiar la ventana de delante a quien recibió el clic. Al
/// log no va ningún título.
pub fn show_media_window(app_id: &str, media_title: &str) {
    let mut windows = desktop_windows();
    // Detrás, las que no se ven aquí (otro escritorio, una app suspendida) y
    // las fijadas encima (imagen en imagen): solo si no hay otra mejor.
    windows.sort_by_key(|w| w.aside);
    let infos: Vec<WindowInfo> = windows.iter().map(|w| w.info.clone()).collect();
    let Some(i) = pick_window(&infos, app_id, media_title) else {
        crate::pinfo!("shell: media window not found");
        return;
    };
    let root = windows[i].hwnd;
    let shown = unsafe {
        if IsIconic(root).as_bool() {
            // Sin esperar: la ventana de otro programa puede estar colgada.
            let _ = ShowWindowAsync(root, SW_RESTORE);
        }
        // Con un diálogo abierto, la que atiende es la del diálogo.
        let popup = GetLastActivePopup(root);
        let target = if IsWindowVisible(popup).as_bool() { popup } else { root };
        SetForegroundWindow(target).as_bool()
    };
    if shown {
        crate::pinfo!("shell: media window shown");
    } else {
        crate::pwarn!("shell: Windows did not let the media window come to the front");
    }
}

struct DesktopWindow {
    hwnd: HWND,
    info: WindowInfo,
    aside: bool,
}

/// Las ventanas de otros programas que saldrían en la barra de tareas, de
/// arriba abajo.
fn desktop_windows() -> Vec<DesktopWindow> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        let out = &mut *(out.0 as *mut Vec<DesktopWindow>);
        out.extend(describe(hwnd));
        TRUE
    }
    // El almacén de propiedades de una ventana es un objeto COM: sin un
    // apartamento propio usaría el de otro hilo, que puede cerrarse a medias.
    let _com = crate::services::imaging::ComInit::new(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    let mut out: Vec<DesktopWindow> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

unsafe fn describe(hwnd: HWND) -> Option<DesktopWindow> {
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
    if !IsWindowVisible(hwnd).as_bool() || owned || style & WS_EX_TOOLWINDOW.0 != 0 {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return None;
    }
    // Entre procesos no manda mensajes: no se queda esperando a una ventana
    // colgada.
    let mut title = [0u16; 512];
    let n = GetWindowTextW(hwnd, &mut title).max(0) as usize;
    if n == 0 {
        return None;
    }
    let (exe_stem, package_id) = process_identity(pid).unwrap_or_default();
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
    Some(DesktopWindow {
        hwnd,
        info: WindowInfo {
            title: String::from_utf16_lossy(&title[..n]),
            exe_stem,
            app_id: window_app_id(hwnd).or(package_id).unwrap_or_default(),
        },
        aside: cloaked != 0 || style & WS_EX_TOPMOST.0 != 0,
    })
}

/// El programa del proceso `pid`, sin carpeta ni extensión, y su
/// identificador de app si viene en un paquete (Spotify de la Store).
fn process_identity(pid: u32) -> Option<(String, Option<String>)> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let mut id = [0u16; 256];
    let mut id_len = id.len() as u32;
    let packaged = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let packaged = GetApplicationUserModelId(process, &mut id_len, PWSTR(id.as_mut_ptr())).is_ok();
        let _ = CloseHandle(process);
        read.ok()?;
        packaged
    };
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let stem = std::path::Path::new(&path).file_stem()?.to_string_lossy().into_owned();
    // `id_len` cuenta el nulo final.
    let id = packaged.then(|| String::from_utf16_lossy(&id[..id_len.saturating_sub(1) as usize]));
    Some((stem, id))
}

/// El identificador de app que lleva puesto la ventana (las de la Store, que
/// viven todas en `ApplicationFrameHost`, y algunas de escritorio).
unsafe fn window_app_id(hwnd: HWND) -> Option<String> {
    let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
    let id = store.GetValue(&PKEY_APP_ID).ok()?.to_string();
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_of_this_process_is_never_offered() {
        // Recorre el escritorio de verdad (puede no haber ninguna ventana):
        // las que da son de otros programas, con título y con su exe.
        let (me, _) = process_identity(std::process::id()).expect("el exe de los tests");
        assert!(!me.is_empty() && !me.ends_with(".exe"));
        for w in desktop_windows() {
            assert!(!w.info.title.is_empty());
            assert_ne!(w.info.exe_stem, me);
        }
    }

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
