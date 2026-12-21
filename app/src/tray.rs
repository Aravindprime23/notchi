//! Icono del área de notificación y su menú (también con clic derecho sobre el notch).

use crate::events::WM_APP_TRAY;
use notchi_core::settings::Settings;
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Tray {
    hwnd: HWND,
}

impl Tray {
    pub fn add(hwnd: HWND) -> Result<Tray> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            // Pedir el tamaño de icono pequeño para que Windows elija los
            // fotogramas de 16-24 px del .ico; LoadIconW da el de 32 y lo encoge.
            let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let icon = LoadImageW(hinst, PCWSTR(1 as _), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .or_else(|_| LoadIconW(hinst, PCWSTR(1 as _)))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_APP_TRAY,
                hIcon: icon,
                ..Default::default()
            };
            let tip: Vec<u16> = format!("Notchi {}", env!("CARGO_PKG_VERSION")).encode_utf16().collect();
            nid.szTip[..tip.len()].copy_from_slice(&tip);
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                return Err(windows::core::Error::from_win32());
            }
        }
        Ok(Tray { hwnd })
    }

    pub fn remove(self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCmd {
    /// Abrir la ventana de ajustes (D106).
    Settings,
    /// Start with Windows: ponerlo a este valor.
    Autostart(bool),
    /// La mascota en reposo (D102).
    Mascot(bool),
    /// El notch cerrado como una raya de 150×6 (D102).
    Minimal(bool),
    Exit,
}

#[derive(Debug, PartialEq)]
pub enum MenuItem {
    Item { label: String, cmd: MenuCmd, checked: bool },
    Separator,
}

fn item(label: &str, cmd: MenuCmd, checked: bool) -> MenuItem {
    MenuItem::Item {
        label: label.to_string(),
        cmd,
        checked,
    }
}

/// El menú (en el idioma activo, D147): Ajustes…, Arrancar con Windows (marcado según `autostart`, lo
/// que dice la clave Run o, hasta leerla, los ajustes), Mascota, Minimalista
/// y Salir (D102, D111).
pub fn menu_items(s: &Settings, autostart: Option<bool>) -> Vec<MenuItem> {
    let on = autostart.unwrap_or(s.autostart);
    vec![
        item(
            notchi_core::t!("Configuración\u{2026}", "Settings\u{2026}"),
            MenuCmd::Settings,
            false,
        ),
        MenuItem::Separator,
        item(
            notchi_core::t!("Iniciar con Windows", "Start with Windows"),
            MenuCmd::Autostart(!on),
            on,
        ),
        item(notchi_core::t!("Mascota", "Mascot"), MenuCmd::Mascot(!s.mascot), s.mascot),
        item(notchi_core::t!("Minimalista", "Minimal"), MenuCmd::Minimal(!s.minimal), s.minimal),
        MenuItem::Separator,
        item(notchi_core::t!("Salir", "Quit"), MenuCmd::Exit, false),
    ]
}

fn build(menu: HMENU, items: &[MenuItem], cmds: &mut Vec<MenuCmd>) {
    for it in items {
        unsafe {
            match it {
                MenuItem::Item { label, cmd, checked } => {
                    cmds.push(*cmd);
                    let id = cmds.len();
                    let w: Vec<u16> = label.encode_utf16().chain(Some(0)).collect();
                    let flags = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
                }
                MenuItem::Separator => {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
    }
}

/// Muestra el menú en `pt` (píxeles de pantalla); devuelve el comando elegido.
pub fn show_menu(owner: HWND, pt: POINT, items: &[MenuItem]) -> Option<MenuCmd> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let mut cmds = Vec::new();
        build(menu, items, &mut cmds);
        // Necesario para que el menú se cierre al hacer clic fuera; después
        // la app anterior recupera el foco.
        let prev = GetForegroundWindow();
        let _ = SetForegroundWindow(owner);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, owner, None);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let idx = chosen.0 as usize;
        let cmd = if idx == 0 { None } else { cmds.get(idx - 1).copied() };
        if !prev.is_invalid() && prev != owner && IsWindow(prev).as_bool() && GetForegroundWindow() == owner {
            let _ = SetForegroundWindow(prev);
        }
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_starts_with_settings() {
        let items = menu_items(&Settings::default(), None);
        assert_eq!(items[0], item("Configuración\u{2026}", MenuCmd::Settings, false));
        assert_eq!(items[1], MenuItem::Separator);
        assert_eq!(items.len(), 7);
    }

    #[test]
    fn menu_has_autostart_mascot_minimal_then_exit() {
        let s = Settings::default();
        let items = &menu_items(&s, None)[2..];
        assert_eq!(items.len(), 5);
        assert_eq!(
            items[0],
            item("Iniciar con Windows", MenuCmd::Autostart(false), true),
            "on by default, so clicking turns it off"
        );
        assert_eq!(items[1], item("Mascota", MenuCmd::Mascot(false), true));
        assert_eq!(items[2], item("Minimalista", MenuCmd::Minimal(true), false));
        assert_eq!(items[3], MenuItem::Separator);
        assert_eq!(items[4], item("Salir", MenuCmd::Exit, false));
    }

    #[test]
    fn the_menu_speaks_english_too() {
        let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::En);
        let labels: Vec<String> = menu_items(&Settings::default(), None)
            .into_iter()
            .filter_map(|i| match i {
                MenuItem::Item { label, .. } => Some(label),
                MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(labels, ["Settings\u{2026}", "Start with Windows", "Mascot", "Minimal", "Quit"]);
    }

    #[test]
    fn the_run_key_wins_over_the_settings() {
        let s = Settings::default();
        let items = menu_items(&s, Some(false));
        assert_eq!(items[2], item("Iniciar con Windows", MenuCmd::Autostart(true), false));
    }
}
