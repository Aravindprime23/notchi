//! La ventana de ajustes (spec de ajustes, 5; D106): una ventana normal de
//! Windows con aire de iOS, dibujada con el mismo `Ui` que el notch pero por
//! software, a un DIB que se copia en `WM_PAINT`. Una sola; cerrada no deja
//! nada (su `Gfx` y su ventana se sueltan con ella). Sigue el modo claro u
//! oscuro de Windows. No guarda nada por su cuenta: cada cambio sale de
//! `paint` como unos ajustes nuevos que la app aplica (`App::apply_settings`).

mod controls;
mod sections;

use crate::gfx::{Gfx, TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid_n, CursorKind, Hit, Input, MouseButton, Ui};
use crate::window::{displays, Display, MonitorInfo, SETTINGS_CLASS};
use controls::{Ctl, CtlKey};
use notchi_core::geom::{Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::settings::Settings;
use notchi_core::settings_layout::{clamp_scroll, sidebar_items};
use notchi_core::settings_theme::{colors, SettingsColors};
use notchi_core::t;
use windows::core::{w, Result};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tamaño inicial y mínimo de la ventana (dp).
const SIZE: (f32, f32) = (880.0, 600.0);
/// Alto suficiente para las 12 secciones de la columna izquierda (D130).
const MIN: (f32, f32) = (700.0, 480.0);
/// Columna izquierda.
const SIDEBAR_W: f32 = notchi_core::settings_layout::SIDEBAR_W;
/// Lo que baja el panel por cada paso de la rueda (dp).
const WHEEL_STEP: f32 = 48.0;
/// Temporizador de las animaciones (interruptores, cambio de sección).
const TIMER_ANIM: usize = 1;
/// `DWMWA_USE_IMMERSIVE_DARK_MODE`: barra de título oscura.
const DWMWA_DARK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
/// No lo exporta windows-rs 0.58.
const WM_MOUSELEAVE: u32 = 0x02A3;

const TITLE: Text = Text::new("Configuración", "Settings");

/// Las secciones de la columna izquierda (spec de ajustes, 5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Display,
    Appearance,
    Pages,
    Notices,
    /// La batería de los dispositivos (spec de dispositivos, 6.3).
    Devices,
    Mascot,
    Music,
    Pomodoro,
    Water,
    Todo,
    /// Google Calendar y TickTick.
    Calendars,
    About,
}

impl Section {
    pub const ALL: [Section; 13] = [
        Section::General,
        Section::Display,
        Section::Appearance,
        Section::Pages,
        Section::Notices,
        Section::Devices,
        Section::Mascot,
        Section::Music,
        Section::Pomodoro,
        Section::Water,
        Section::Todo,
        Section::Calendars,
        Section::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Display => t!("Pantalla", "Display"),
            Section::Appearance => t!("Apariencia", "Appearance"),
            Section::Pages => t!("Páginas", "Pages"),
            Section::Notices => t!("Avisos y HUD", "Notifications and HUD"),
            Section::Devices => t!("Dispositivos", "Devices"),
            Section::Mascot => t!("Mascota", "Mascot"),
            Section::Music => t!("Música y vídeo", "Music & video"),
            Section::Pomodoro => "Pomodoro",
            Section::Water => t!("Agua", "Water"),
            Section::Todo => t!("Tareas", "Tasks"),
            Section::Calendars => t!("Calendarios", "Calendars"),
            Section::About => t!("Acerca de", "About"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Section::General => Icon::Gear,
            Section::Display => Icon::Monitor,
            Section::Appearance => Icon::Palette,
            Section::Pages => Icon::Copy,
            Section::Notices => Icon::Bell,
            Section::Devices => Icon::Battery,
            Section::Mascot => Icon::Face,
            Section::Music => Icon::Music,
            Section::Pomodoro => Icon::Timer,
            Section::Water => Icon::Drop,
            Section::Todo => Icon::ListChecks,
            Section::Calendars => Icon::Calendar,
            Section::About => Icon::Info,
        }
    }
}

/// Los colores de la ventana, con el énfasis de Rusty Files si se sigue su
/// skin (D157). `Ctl` los quiere `'static`: cada color se guarda una vez
/// (unos cien bytes) y se reutiliza; solo crece si el usuario va cambiando de
/// énfasis.
fn colors_with(dark: bool, accent: Option<u32>) -> &'static SettingsColors {
    let base = colors(dark);
    let Some(a) = accent else { return base };
    type Kept = Vec<(bool, u32, &'static SettingsColors)>;
    static KEPT: std::sync::Mutex<Kept> = std::sync::Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, _, c)) = kept.iter().find(|(d, x, _)| *d == dark && *x == a) {
        return c;
    }
    let c: &'static SettingsColors = Box::leak(Box::new(notchi_core::rusty_skin::settings_colors(base, a)));
    kept.push((dark, a, c));
    c
}

/// Si la ventana va en oscuro: el tema de Rusty Files si fija uno (oscuro y
/// negro, oscuro; D149) y si no, el modo de Windows para las apps
/// (`AppsUseLightTheme` = 0). Con `STABAR_SIMULATE=1`,
/// `STABAR_THEME=light|dark` lo fuerza (pruebas).
pub fn windows_dark(simulate: bool) -> bool {
    if simulate {
        match std::env::var("STABAR_THEME").as_deref() {
            Ok("dark") => return true,
            Ok("light") => return false,
            _ => {}
        }
    }
    if !simulate {
        if let Some(dark) = crate::addon::rusty_files_setting("theme").and_then(|t| notchi_core::addon::theme_is_dark(&t)) {
            return dark;
        }
    }
    let mut value = 1u32;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    ok.is_ok() && value == 0
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    gfx: Gfx,
    input: Input,
    hits: Vec<Hit>,
    section: Section,
    dark: bool,
    /// La skin de Rusty Files, si el notch la sigue (D157).
    skin: Option<notchi_core::rusty_skin::Skin>,
    simulate: bool,
    tracking: bool,
    ctl: Ctl,
    /// Los ajustes provisionales del último pintado (D133).
    preview: Option<Settings>,
    /// Cuánto se ha desplazado el panel derecho (dp).
    scroll: f32,
    /// El alto del contenido de la sección en el último frame: la rueda se
    /// acota con él antes de dibujar (D117).
    content_h: f32,
    /// Los monitores conectados (se releen con `WM_DISPLAYCHANGE`).
    displays: Vec<Display>,
    /// Los dispositivos con batería que ve la app (`set_devices`).
    devices: Vec<notchi_core::devices::Device>,
    calendars: sections::CalendarPane,
    /// El foco del teclado acaba de moverse: el panel se desplaza hasta él.
    focus_moved: bool,
    /// Se está usando el teclado: con el foco en la lista de secciones, la
    /// elegida lleva el anillo. Un clic lo quita.
    keyboard: bool,
}

impl SettingsWindow {
    /// Crea la ventana centrada en el monitor del notch y la trae al frente.
    pub fn open(monitor: &MonitorInfo, simulate: bool) -> Result<Self> {
        let s = monitor.dpi as f32 / 96.0;
        let (w, h) = ((SIZE.0 * s) as i32, (SIZE.1 * s) as i32);
        let r = monitor.work;
        let x = r.left + ((r.right - r.left) - w) / 2;
        let y = r.top + ((r.bottom - r.top) - h) / 2;
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                SETTINGS_CLASS,
                w!("Notchi"),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                w,
                h,
                None,
                None,
                GetModuleHandleW(None)?,
                None,
            )?
        };
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let gfx = Gfx::software(dpi as f32, hwnd)?;
        let win = Self {
            hwnd,
            gfx,
            input: Input::default(),
            hits: Vec::new(),
            section: Section::General,
            dark: windows_dark(simulate),
            skin: None,
            simulate,
            tracking: false,
            ctl: Ctl::default(),
            preview: None,
            scroll: 0.0,
            content_h: 0.0,
            displays: displays(),
            devices: Vec::new(),
            calendars: Default::default(),
            focus_moved: false,
            keyboard: false,
        };
        win.apply_title_bar();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(win)
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    fn apply_title_bar(&self) {
        let on = BOOL::from(self.dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_DARK,
                &on as *const BOOL as *const _,
                std::mem::size_of::<BOOL>() as u32,
            );
        }
    }

    /// La skin de Rusty Files que sigue el notch (D157): la Configuración toma
    /// su énfasis.
    pub fn set_skin(&mut self, skin: Option<notchi_core::rusty_skin::Skin>) {
        if skin != self.skin {
            self.skin = skin;
            self.invalidate();
        }
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn scale(&self) -> f32 {
        self.gfx.scale()
    }

    fn dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.scale();
        Point::new(x / s, y / s)
    }

    fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Lo que atiende la propia ventana; `Some(true)` en `.1` = el usuario
    /// pidió cerrarla. La pintura la pide la app (`paint`), que tiene los
    /// ajustes.
    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> (Option<LRESULT>, bool) {
        match msg {
            WM_MOUSEMOVE => {
                if !self.tracking {
                    self.tracking = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                let before = self.input.mouse.and_then(|p| self.hit_at(p)).map(|h| h.id);
                let p = self.dip(lp);
                self.input.mouse = Some(p);
                // O9: solo si cambia el control bajo el puntero o se arrastra.
                if move_needs_paint(before, self.hit_at(p).map(|h| h.id), self.input.down) {
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                if !self.input.down {
                    self.input.mouse = None;
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                // Con el ratón, el anillo del teclado sobra.
                self.ctl.focus = None;
                self.keyboard = false;
                let p = self.dip(lp);
                // Un clic fuera del campo enfocado lo suelta.
                if self.input.focused.is_some() && self.hit_at(p).map(|h| h.id) != self.input.focused {
                    self.input.focused = None;
                    self.input.edit = None;
                }
                self.input.mouse = Some(p);
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                self.input.pressed_id = self.hit_at(p).map(|h| h.id);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_LBUTTONUP => {
                let p = self.dip(lp);
                self.input.mouse = Some(p);
                if let Some(id) = self.input.pressed_id.take() {
                    if self.hit_at(p).map(|h| h.id) == Some(id) {
                        self.input.clicked = Some((id, MouseButton::Left));
                    }
                    self.input.released = Some((id, p));
                }
                self.input.down = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                self.input.wheel += delta;
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_SETCURSOR => {
                let hand = self
                    .input
                    .mouse
                    .and_then(|p| self.hit_at(p))
                    .is_some_and(|h| h.cursor == CursorKind::Hand);
                if (lp.0 & 0xffff) as u32 == HTCLIENT {
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                            SetCursor(c);
                        }
                    }
                    return (Some(LRESULT(1)), false);
                }
                (None, false)
            }
            WM_KEYDOWN => self.key(wp.0 as u16),
            // Un campo de texto enfocado (los nombres del Pomodoro, D126).
            WM_CHAR if self.input.edit.is_some() => {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) {
                    self.input.keys.push(crate::ui::KeyInput::Char(c));
                    self.invalidate();
                }
                (Some(LRESULT(0)), false)
            }
            WM_CLOSE => (Some(LRESULT(0)), true),
            WM_TIMER if wp.0 == TIMER_ANIM => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_ANIM);
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            WM_SIZE => {
                self.invalidate();
                (None, false)
            }
            WM_GETMINMAXINFO => {
                // SAFETY: con WM_GETMINMAXINFO, lParam apunta a un MINMAXINFO válido.
                if let Some(mmi) = unsafe { (lp.0 as *mut MINMAXINFO).as_mut() } {
                    let s = self.scale();
                    mmi.ptMinTrackSize = POINT {
                        x: (MIN.0 * s) as i32,
                        y: (MIN.1 * s) as i32,
                    };
                }
                (Some(LRESULT(0)), false)
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xffff) as f32;
                self.gfx.set_dpi(dpi);
                // SAFETY: con WM_DPICHANGED, lParam apunta al rectángulo sugerido.
                if let Some(r) = unsafe { (lp.0 as *const RECT).as_ref() } {
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                self.invalidate();
                (Some(LRESULT(0)), false)
            }
            // Otra ventana se llevó el ratón con el botón abajo: sin esto, un
            // deslizador o un contador seguirían "pulsados" para siempre.
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if msg == WM_CANCELMODE || HWND(lp.0 as _) != self.hwnd {
                    cancel_press(&mut self.input);
                    self.invalidate();
                }
                (None, false)
            }
            WM_DISPLAYCHANGE => {
                self.displays = displays();
                self.invalidate();
                (None, false)
            }
            WM_SETTINGCHANGE => {
                let dark = windows_dark(self.simulate);
                if dark != self.dark {
                    self.dark = dark;
                    self.apply_title_bar();
                    self.invalidate();
                }
                (None, false)
            }
            _ => (None, false),
        }
    }

    /// Una tecla (D107): Tab y Mayús+Tab mueven el foco; Espacio o Enter
    /// activan; izquierda y derecha mueven el control; arriba y abajo, sin
    /// control con el foco, cambian de sección. Escape cierra la lista
    /// desplegada y, si no hay, la ventana.
    fn key(&mut self, vk: u16) -> (Option<LRESULT>, bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let done = (Some(LRESULT(0)), false);
        let k = VIRTUAL_KEY(vk);
        // Con un campo de texto enfocado, las teclas son suyas; Escape, Enter
        // y Tab lo sueltan (D126).
        if self.input.edit.is_some() {
            if matches!(k, VK_ESCAPE | VK_RETURN | VK_TAB) {
                self.input.focused = None;
                self.input.edit = None;
                self.invalidate();
                if k != VK_TAB {
                    return done;
                }
            } else {
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let key = if ctrl && k == VIRTUAL_KEY(0x56) {
                    crate::services::clipboard::read_text(self.hwnd).map(crate::ui::KeyInput::Paste)
                } else {
                    crate::ui::map_key(k, ctrl, shift)
                };
                if let Some(key) = key {
                    self.input.keys.push(key);
                }
                self.invalidate();
                return done;
            }
        }
        if k == VK_ESCAPE {
            if self.ctl.menu_open() {
                self.ctl.close_menu();
                self.invalidate();
                return done;
            }
            return (Some(LRESULT(0)), true);
        }
        match k {
            VK_TAB => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                self.ctl.move_focus(shift);
                self.focus_moved = true;
            }
            VK_SPACE | VK_RETURN => self.ctl.key = Some(CtlKey::Activate),
            VK_LEFT => self.ctl.key = Some(CtlKey::Prev),
            VK_RIGHT => self.ctl.key = Some(CtlKey::Next),
            VK_UP | VK_DOWN if self.ctl.focus.is_none() => {
                let i = Section::ALL.iter().position(|s| *s == self.section).unwrap_or(0);
                let n = Section::ALL.len();
                let j = if k == VK_UP { (i + n - 1) % n } else { (i + 1) % n };
                self.section = Section::ALL[j];
                self.scroll = 0.0;
                self.content_h = 0.0;
                self.ctl.close_menu();
            }
            _ => return (None, false),
        }
        self.keyboard = true;
        self.invalidate();
        done
    }

    /// Los ajustes provisionales del último pintado: un deslizador del
    /// cristal arrastrándose (D133). None al soltarlo.
    pub fn take_preview(&mut self) -> Option<Settings> {
        self.preview.take()
    }

    /// Pinta la ventana (en `WM_PAINT`) con los ajustes de ahora; devuelve
    /// los ajustes nuevos si el usuario cambió algo.
    /// La lista de dispositivos de la sección Dispositivos; antes de `paint`.
    pub fn set_devices(&mut self, devices: Vec<notchi_core::devices::Device>) {
        self.devices = devices;
    }

    /// Cómo van las cuentas de la sección Calendarios; antes de `paint`.
    pub fn set_calendars(&mut self, view: crate::services::calendar::CalendarView) {
        self.calendars.view = view;
    }

    /// Lo que se pidió en esa sección en el último pintado.
    pub fn take_calendar_cmd(&mut self) -> Option<crate::services::calendar::CalendarCmd> {
        self.calendars.cmd.take()
    }

    pub fn paint(&mut self, settings: &Settings, now: f64) -> Option<Settings> {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let (pw, ph) = (rc.right - rc.left, rc.bottom - rc.top);
        let mut out = None;
        let mut anim = false;
        let mut again = false;
        if self.gfx.set_surface(pw, ph).is_ok() {
            let s = self.scale();
            let size = (pw as f32 / s, ph as f32 / s);
            let full = RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            };
            let accent = self.skin.filter(|s| s.dark == self.dark).map(|s| s.accent);
            let c = colors_with(self.dark, accent);
            self.hits.clear();
            if let Ok(mut canvas) = self.gfx.begin(full) {
                let mut ui = Ui::new(&mut canvas, &mut self.input, &mut self.hits, now);
                self.ctl.begin(c, now, size);
                let mut section = self.section;
                draw_window(&mut ui, c, size, &mut section);
                if self.keyboard && self.ctl.focus.is_none() {
                    let i = Section::ALL.iter().position(|s| *s == section).unwrap_or(0);
                    if let Some(r) = sidebar_items(Section::ALL.len()).get(i) {
                        ui.c.stroke_rrect(r.inset(-3.0, -3.0), 7.0, c.text, 2.0);
                    }
                }
                if section != self.section {
                    self.section = section;
                    self.scroll = 0.0;
                    self.content_h = 0.0;
                    self.ctl.close_menu();
                }
                let panel = Rect::new(SIDEBAR_W, 0.0, size.0 - SIDEBAR_W, size.1);
                // Acotada antes de dibujar: si no, una sección que cabe entera
                // (o el final de una que no) se veía saltar un frame y volver.
                let wheel = ui.wheel_in(panel);
                if wheel != 0.0 {
                    self.scroll = clamp_scroll(self.scroll - wheel * WHEEL_STEP, self.content_h, size.1);
                }
                ui.c.clip(panel);
                let (new, content_h) = sections::draw(
                    &mut ui,
                    &mut self.ctl,
                    panel,
                    self.scroll,
                    section,
                    settings,
                    &self.displays,
                    &self.devices,
                    &mut self.calendars,
                );
                ui.c.unclip();
                self.ctl.finish(&mut ui);
                // Un deslizador del cristal que se arrastra: la app lo enseña ya (D133).
                self.preview = self.ctl.preview.take();
                // Si el foco del teclado cayó fuera de la vista, el panel baja o sube hasta él.
                let before = self.scroll;
                if std::mem::take(&mut self.focus_moved) {
                    if let Some(f) = self.ctl.focus_rect {
                        if f.y < 12.0 {
                            self.scroll += f.y - 24.0;
                        } else if f.bottom() > size.1 - 12.0 {
                            self.scroll += f.bottom() - size.1 + 24.0;
                        }
                    }
                }
                self.content_h = content_h;
                let clamped = clamp_scroll(self.scroll, content_h, size.1);
                again = clamped != before || ui.repaint_requested();
                self.scroll = clamped;
                out = new;
                anim = ui.anim_requested();
                let _ = self.gfx.end();
            }
        }
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            self.gfx.blit_to(hdc, ps.rcPaint);
            let _ = EndPaint(self.hwnd, &ps);
        }
        // Lo que copió o cortó un campo de texto, al portapapeles.
        if let Some(t) = self.input.copy_out.take() {
            crate::services::clipboard::set_text(self.hwnd, &t);
        }
        self.input.end_frame();
        if again {
            self.invalidate();
        }
        if anim {
            unsafe {
                SetTimer(self.hwnd, TIMER_ANIM, 16, None);
            }
        }
        out
    }
}

/// Otra ventana se llevó el ratón con el botón abajo (Alt+Tab, Win, UAC):
/// no llegará el `WM_LBUTTONUP`, así que se suelta aquí.
/// Un movimiento del ratón repinta solo si cambia el control bajo el
/// puntero (su resalte) o hay un botón pulsado (arrastre del deslizador, de
/// la barra). Pintar la ventana entera por software cuesta milisegundos, y
/// un ratón manda cientos de movimientos por segundo (O9).
fn move_needs_paint(before: Option<crate::ui::WidgetId>, after: Option<crate::ui::WidgetId>, down: bool) -> bool {
    down || before != after
}

fn cancel_press(input: &mut Input) {
    input.down = false;
    input.pressed_id = None;
    input.press_pos = None;
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// El fondo y la columna izquierda con las secciones.
fn draw_window(ui: &mut Ui, c: &SettingsColors, size: (f32, f32), section: &mut Section) {
    // Como la Configuración de Rusty Files (D145): un solo fondo, el título
    // arriba y la lista con iconos monocromos; la elegida, resaltada y con
    // la raya de énfasis a la izquierda.
    ui.c.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), c.window);
    let title = TextStyle::new(20.0).weight(Weight::Semibold).color(c.text);
    ui.c.text(&TITLE, Rect::new(22.0, 16.0, SIDEBAR_W - 34.0, 32.0), &title);
    for (i, (s, r)) in Section::ALL.iter().zip(sidebar_items(Section::ALL.len())).enumerate() {
        let resp = ui.interact(wid_n("set.sec", i as u64), r, CursorKind::Hand);
        let selected = *s == *section;
        if selected {
            ui.c.fill_rrect(r, 4.0, c.hover);
            ui.c.fill_rrect(r, 4.0, c.hover);
            ui.c.fill_rrect(Rect::new(r.x, r.center().y - 8.0, 3.0, 16.0), 1.5, c.selected);
        } else if resp.hovered {
            ui.c.fill_rrect(r, 4.0, c.hover);
        }
        ui.c.icon(s.icon(), Rect::new(r.x + 14.0, r.center().y - 8.0, 16.0, 16.0), c.text);
        ui.c.text(
            s.title(),
            Rect::new(r.x + 44.0, r.y, r.w - 48.0, r.h),
            &TextStyle::new(14.0).color(c.text),
        );
        if resp.clicked {
            *section = *s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_repaints_only_when_what_is_under_the_pointer_changes() {
        // O9: antes cada WM_MOUSEMOVE repintaba la ventana entera.
        let (a, b) = (crate::ui::wid("a"), crate::ui::wid("b"));
        assert!(!move_needs_paint(Some(a), Some(a), false), "dentro del mismo control");
        assert!(!move_needs_paint(None, None, false), "por el fondo");
        assert!(move_needs_paint(Some(a), Some(b), false));
        assert!(move_needs_paint(None, Some(a), false));
        assert!(move_needs_paint(Some(a), None, false));
        assert!(move_needs_paint(Some(a), Some(a), true), "arrastrando (el deslizador)");
    }

    #[test]
    fn losing_the_capture_lets_go() {
        let mut input = Input {
            down: true,
            pressed_id: Some(7),
            ..Input::default()
        };
        cancel_press(&mut input);
        assert!(!input.down);
        assert_eq!(input.pressed_id, None);
    }

    #[test]
    fn devices_section_after_notices() {
        let i = Section::ALL.iter().position(|s| *s == Section::Notices).unwrap();
        assert_eq!(Section::ALL[i + 1], Section::Devices);
        assert_eq!(Section::Devices.title(), "Dispositivos");
    }

    #[test]
    fn sections_in_english_have_their_own_titles() {
        let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::En);
        let t: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            t,
            [
                "General",
                "Display",
                "Appearance",
                "Pages",
                "Notifications and HUD",
                "Devices",
                "Mascot",
                "Music & video",
                "Pomodoro",
                "Water",
                "Tasks",
                "Calendars",
                "About"
            ]
        );
    }

    #[test]
    fn sections_have_a_title_and_an_icon() {
        assert_eq!(Section::Display.title(), "Pantalla");
        assert_eq!(Section::Todo.title(), "Tareas");
        assert_eq!(Section::About.title(), "Acerca de");
        assert!(
            Section::ALL.iter().all(|s| s.title() != "Aplicaciones"),
            "sin el cajón de aplicaciones (D146)"
        );
        for (i, a) in Section::ALL.iter().enumerate() {
            assert!(!a.title().is_empty());
            for b in &Section::ALL[i + 1..] {
                assert_ne!(a.title(), b.title());
                assert_ne!(a.icon(), b.icon(), "{a:?} y {b:?}");
            }
        }
    }
}
