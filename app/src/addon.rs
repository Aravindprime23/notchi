//! Notchi como complemento de Rusty Files, lo que necesita Windows (D141):
//! el lanzador estable, la orden a la instancia que ya corre y la copia del
//! lanzador. Lo que se decide está en `notchi_core::addon`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use notchi_core::addon::{pack_version, Layout, Remote, LAUNCHER_NAME};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{CreateProcessW, WaitForSingleObject, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG,
};

use crate::events::WM_APP_REMOTE;
use crate::window::HELPER_CLASS;

/// Los argumentos con que se abrió Notchi, para `--theme` y `--lang` (D149).
static LAUNCH: OnceLock<Vec<String>> = OnceLock::new();

/// Guarda los argumentos del arranque (una vez, en `main`).
pub fn remember_launch(args: &[String]) {
    let _ = LAUNCH.set(args.to_vec());
}

/// Un ajuste de Rusty Files (`language`, `theme`; D149): de su
/// `settings.toml`, que está siempre al día, y si no se puede leer (copia
/// portátil, edición de la Store), de los argumentos con que Rusty Files abrió
/// Notchi. `None` si sigue al sistema o no hay Rusty Files. Solo se lee.
pub fn rusty_files_setting(key: &str) -> Option<String> {
    let from_file = rusty_files_dir().and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok());
    let value = match &from_file {
        Some(toml) => notchi_core::addon::rusty_files_value(toml, key).map(str::to_string),
        None => {
            let flag = if key == "language" {
                "--lang".to_string()
            } else {
                format!("--{key}")
            };
            LAUNCH
                .get()
                .and_then(|a| notchi_core::addon::launch_value(a, &flag))
                .map(str::to_string)
        }
    };
    notchi_core::addon::fixed(value.as_deref()).map(str::to_string)
}

/// La carpeta de ajustes de Rusty Files: la de `RUSTYFILES_CONFIG_DIR` (sus
/// copias de prueba) o `%APPDATA%\rustyfiles`.
fn rusty_files_dir() -> Option<PathBuf> {
    std::env::var_os("RUSTYFILES_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(|a| Path::new(&a).join("rustyfiles")))
}

/// La skin de Rusty Files (D157): su lado (claro u oscuro, también cuando
/// sigue a Windows) y su énfasis, del tema de la tienda que tenga puesto, de
/// su color propio o de la paleta de Windows. Solo se lee: unos pocos KB del
/// disco y dos valores del registro, cuando se abre el notch o Windows avisa
/// de un cambio.
pub fn rusty_skin() -> notchi_core::rusty_skin::Skin {
    use notchi_core::addon::rusty_files_value;
    use notchi_core::rusty_skin::{parse_hex, theme_accent, theme_folder_ok, toml_text, Accents, HyperGlass, Skin};
    let dark = crate::settings_window::windows_dark(false);
    // El fondo y los deslizadores de su cristal, de una sola lectura; sin
    // archivo (copia portátil, Store), Mica y los de serie.
    let toml = rusty_files_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.toml")).ok())
        .unwrap_or_default();
    let num = |key: &str| rusty_files_value(&toml, key).and_then(|v| v.parse::<u8>().ok());
    let hg = HyperGlass {
        frost: num("hg_frost"),
        tint: num("hg_tint"),
        refraction: num("hg_refraction"),
        saturation: num("hg_saturation"),
    };
    let backdrop = rusty_files_value(&toml, "backdrop").unwrap_or("mica");
    let from_theme = rusty_files_setting("theme_folder")
        .filter(|n| theme_folder_ok(n))
        .and_then(|n| rusty_files_dir().map(|d| d.join("themes").join(n).join("theme.toml")))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| toml_text(&b))
        .and_then(|t| theme_accent(&t, dark));
    let own = rusty_files_setting("accent_color").and_then(|c| parse_hex(&c));
    let accents = Accents {
        from_theme,
        own,
        windows: windows_accent_palette(),
    };
    Skin::new(dark, backdrop, hg, accents)
}

/// Los tonos del énfasis de Windows (`Explorer\Accent\AccentPalette`).
fn windows_accent_palette() -> Option<[u32; 7]> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
    let mut raw = [0u8; 32];
    let mut size = raw.len() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(raw.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if ok.is_err() {
        return None;
    }
    notchi_core::rusty_skin::palette_shades(&raw[..size as usize])
}

/// La versión de este exe, empaquetada para compararla.
pub fn my_version() -> u32 {
    pack_version(env!("CARGO_PKG_VERSION"))
}

/// Cómo está colocado este exe (se mira una vez por proceso).
pub fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| match std::env::current_exe() {
        Ok(exe) => Layout::detect(&exe, |p| std::fs::read_to_string(p).ok()),
        Err(_) => Layout::Standalone,
    })
}

/// Si este exe es el lanzador y hay una versión instalada que lanzar, la
/// lanza con los mismos argumentos y devuelve el código de salida. `None`:
/// arrancar como un Notchi normal.
pub fn delegate_if_launcher(args: &[String]) -> Option<i32> {
    let Layout::Launcher { target, .. } = layout() else { return None };
    let Some(target) = target.as_ref().filter(|t| t.is_file()) else {
        pwarn!("addon: launcher without an installed version; starting as is");
        return None;
    };
    match spawn(target, args) {
        Ok(()) => {
            pinfo!("addon: launcher started the installed version");
            Some(0)
        }
        Err(e) => {
            pwarn!("addon: launcher could not start the installed version ({e}); starting as is");
            None
        }
    }
}

/// Lanza `exe` con `args` (cada uno entre comillas) y no espera. Con
/// `CreateProcessW` y no `std::process::Command`, que añade unos KB al exe.
fn spawn(exe: &Path, args: &[String]) -> windows::core::Result<()> {
    let mut line = format!("\"{}\"", exe.display());
    for a in args {
        line.push_str(&format!(" \"{}\"", a.replace('"', "")));
    }
    let mut wide: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: `wide` vive durante la llamada y termina en 0; los handles que
    // devuelve se cierran enseguida.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            PWSTR(wide.as_mut_ptr()),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

/// Manda `remote` a la instancia que corre. `Some(true)` si va a salir (un
/// relevo o `--quit`), `Some(false)` si atendió la orden, `None` si no se la
/// encontró o no contestó.
pub fn signal_running(remote: Remote) -> Option<bool> {
    // SAFETY: llamadas Win32 sin punteros que vivan más que la llamada.
    unsafe {
        let hwnd = FindWindowW(HELPER_CLASS, PCWSTR::null()).ok()?;
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            // La orden viene de un clic del usuario (Abrir, el exe): la
            // instancia que corre puede traer Ajustes al frente.
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut result = 0usize;
        let ok = SendMessageTimeoutW(
            hwnd,
            WM_APP_REMOTE,
            WPARAM(remote as usize),
            LPARAM(my_version() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        );
        (ok.0 != 0).then_some(result == 1)
    }
}

/// `--uninstall` (D151), antes de cualquier ventana: como complemento, quita
/// el valor de la clave Run que apunta a su carpeta y cierra la instancia que
/// corre (que guarda al salir), esperando como mucho 3 s a que se vaya. Suelto
/// no toca nada. Devuelve el código de salida.
pub fn uninstall() -> i32 {
    let root = match layout() {
        Layout::Addon { root, .. } | Layout::Launcher { root, .. } => root.clone(),
        Layout::Standalone => {
            crate::pinfo!("--uninstall outside Rusty Files' add-ons folder; nothing to do");
            return 0;
        }
    };
    if crate::autostart::forget_inside(&root) {
        crate::pinfo!("uninstall: autostart value removed");
    }
    if signal_running(Remote::Uninstall).is_some() {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        // SAFETY: solo busca una ventana por su clase.
        while unsafe { FindWindowW(HELPER_CLASS, PCWSTR::null()) }.is_ok() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        crate::pinfo!("uninstall: running instance closed");
    }
    0
}

/// Espera a que la instancia que sale suelte el mutex `handle` (como mucho
/// `ms`). `true` si ya es nuestro.
pub fn wait_for_mutex(handle: HANDLE, ms: u32) -> bool {
    // SAFETY: `handle` es el mutex que acabamos de abrir y sigue abierto.
    let r = unsafe { WaitForSingleObject(handle, ms) };
    r == WAIT_OBJECT_0 || r == WAIT_ABANDONED
}

/// En modo complemento, deja el lanzador al día: copia este exe a
/// `<raíz>\notchi-start.exe` si falta o si su contenido es otro. Para el
/// hilo `autostart` (lee y escribe unos 2 MB). Devuelve la ruta del
/// lanzador si existe al terminar.
pub fn refresh_launcher() -> Option<PathBuf> {
    let Layout::Addon { root, .. } = layout() else { return None };
    let exe = std::env::current_exe().ok()?;
    let launcher = root.join(LAUNCHER_NAME);
    if !same_contents(&exe, &launcher) {
        let tmp = root.join(".notchi-start.tmp");
        let copied = std::fs::copy(&exe, &tmp).and_then(|_| std::fs::rename(&tmp, &launcher));
        match copied {
            Ok(()) => pinfo!("addon: launcher refreshed"),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                // (un lanzador en marcha no se puede reemplazar: el viejo
                // sigue sirviendo, solo lanza la versión instalada)
                pwarn!("addon: launcher not refreshed ({e})");
            }
        }
    }
    launcher.is_file().then_some(launcher)
}

/// Si dos archivos tienen el mismo contenido (primero el tamaño, que es lo
/// barato).
fn same_contents(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(ma), Ok(mb)) if ma.len() == mb.len() => matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y),
        _ => false,
    }
}
