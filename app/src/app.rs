//! La app: posee la ventana del notch, el estado, el renderer y los
//! servicios; enruta mensajes de ventana, eventos de servicio y comandos de
//! las páginas.

use crate::activities;
use crate::clock;
use crate::commands::{ClipCmd, Command, MediaCmd, PomodoroCmd, ShelfCmd, TodoCmd};
use crate::events::{
    AppEvent, EventSink, SendHwnd, WM_APP_APPBAR, WM_APP_EVENT, WM_APP_FRAME, WM_APP_GPU_READY, WM_APP_REMOTE, WM_APP_TRAY,
};
use crate::gfx::{px_rect, px_union, scale_about, union_rect, Canvas, Gfx, HitMask, Renderer};
use crate::island::{shoulder_for, Geom, Island, HIT_MARGIN, MAX_SHOULDER};
use crate::pages::{self, PageKind};
use crate::saver::Saver;
use crate::services;
use crate::services::calendar::{CalendarCmd, CalendarNews, CalendarService, CalendarView, Status};
use crate::services::shelf_worker;
use crate::state::{self, AppState, HudKind, LyricsStatus, Mode, PeekKind};
use crate::tray::{self, Tray};
use crate::ui::{map_key, CursorKind, Hit, Input, KeyInput, MouseButton, Ui};
use crate::window::{self, FrameClock, FrameTick, MonitorInfo};
use crate::{autostart, dragdrop, paths, shell, sim};
use notchi_core::activity::{arrive, HudTag, Incoming, Showing, Verdict};
use notchi_core::alerts::{next_alert, Alert, TaskAlerts};
use notchi_core::datetime::Date;
use notchi_core::datetime::LocalDateTime;
use notchi_core::equalizer;
use notchi_core::external::Source;
use notchi_core::frametime::ambient_divisor;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::glass_prefs::GlassPrefs;
use notchi_core::hover::{HoverEvent, HoverFsm};
use notchi_core::mascot::{can_rest, rest_wait, Mascot, RestBlockers, SLEEP_AFTER_S};
use notchi_core::settings::{needs, next_monitor, RightClick, Settings};
use notchi_core::shelf::PathInfo;
use notchi_core::store::{load_json, save_json_atomic, LoadOutcome, Store};
use notchi_core::sysnews::{quiet, ChargerWatch, NetNews, NetWatch, BRIGHTNESS_QUIET_S, RESUME_QUIET_S};
use notchi_core::timeline::Timeline;
use notchi_core::water::{self, ReminderQueue, WaterEntry};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{self, Receiver};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE};
use windows::Win32::UI::WindowsAndMessaging::*;

/// No lo exporta el módulo WindowsAndMessaging de windows-rs 0.58.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED_: u32 = 0x0215;

/// Temporizador del autómata de hover (abrir / cerrar).
const TIMER_HOVER: usize = 1;
/// El siguiente cambio visible (plan posterior: HUD, cuenta atrás).
const TIMER_WAKE: usize = 3;
/// Guardado con debounce.
const TIMER_SAVE: usize = 4;
/// El minuto cambia (reloj).
const TIMER_MINUTE: usize = 6;
/// Reintento del icono de bandeja.
pub const TIMER_TRAY: usize = 8;
/// Soltar el dispositivo GPU tras un rato cerrado y quieto.
const TIMER_GPU_IDLE: usize = 9;
/// `WM_WTSSESSION_CHANGE` y sus avisos de bloqueo (wtsapi32).
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
/// Cuánto reposo (cerrado, sin animar) antes de soltar el dispositivo GPU.
const GPU_IDLE_MS: u32 = 30_000;
/// El Pomodoro: el final de la fase o, con su página a la vista, el próximo
/// segundo. Solo existe mientras la cuenta corre.
const TIMER_POMODORO: usize = 10;
/// Cerrar el notch que abrió el final de una fase (D47).
const TIMER_AUTO_CLOSE: usize = 11;
/// Cuánto se queda abierto el notch al terminar una fase.
const AUTO_OPEN_MS: u32 = 3_000;
/// Caducidad del aviso que se ve (D52).
const TIMER_PEEK: usize = 12;
/// Las comprobaciones de los archivos sacados del Shelf (1, 5, 20 y 60 s
/// tras el arrastre, `RECHECK_S`; D85).
const TIMER_SHELF_RECHECK: usize = 13;
/// El HUD a la vista caduca (D92).
const TIMER_HUD: usize = 14;
/// Entrar en reposo cuando toque (`schedule_rest`, D101).
const TIMER_REST: usize = 16;
/// El siguiente cambio de la mascota (`Mascot::next_change`, D101).
const TIMER_MASCOT: usize = 17;
/// Tope de los frames de la mascota: se dibuja por software (O47).
const MASCOT_FPS: f64 = 30.0;
/// Volver a mirar la pantalla completa (`fullscreen_recheck_ms`, D93).
const TIMER_FULLSCREEN_RECHECK: usize = 18;
/// Guardado de `settings.json` con debounce (O10).
const TIMER_SAVE_SETTINGS: usize = 19;
/// Arranca los servicios poco después del primer frame (O41).
const TIMER_SERVICES: usize = 20;
/// Vence la espera de un cambio de lado del cristal (D133): un frame.
const TIMER_GLASS_FLIP: usize = 21;
const SERVICES_DELAY_MS: u32 = 300;
/// `data.json` a partir del cual el log sugiere sacar el historial aparte (O42).
const BIG_STORE: usize = 256 * 1024;
/// Al salir o al cerrar sesión, lo más que se espera a que acaben los guardados.
const SAVE_FLUSH: std::time::Duration = std::time::Duration::from_secs(3);
/// Confirmar una pérdida de Internet (`NetWatch::due`, D95).
const TIMER_NET: usize = 15;
/// Lo que dura un HUD; otro del mismo tipo lo reinicia (D92).
const HUD_S: f64 = 1.5;
/// Cuánto dura un aviso (el de agua o "Time's up") si nadie lo toca.
const PEEK_S: f64 = 20.0;
/// Lo que dura un aviso del sistema (spec de avisos y HUDs, 5.1; D91).
const SYSTEM_PEEK_S: f64 = 2.5;
/// Lo que queda como mínimo al quitar el puntero de encima del aviso.
const PEEK_LEAVE_S: f64 = 3.0;

/// Los muelles de crecimiento sobrepasan un 3 %; la superficie deja un 5 %.
const OVERSHOOT: f32 = 1.05;
/// Cadencia de la máscara de clics mientras el notch se mueve (es invisible,
/// así que puede ir uno o dos frames por detrás del contorno).
const MASK_INTERVAL: f64 = 1.0 / 30.0;
/// Cuánto tarda en desaparecer el contenido saliente (segundos).
const OUTGOING_FADE: f64 = 0.14;
/// El puntero vuelve al notch tan poco después de salir (mientras aún se
/// encoge) que se reabre al instante.
const REOPEN_S: f64 = 0.3;
/// Crecimiento del notch cerrado (ancho, alto, radio) mientras el puntero está encima.
const HOVER_LIFT: (f32, f32, f32) = (12.0, 4.0, 2.0);
/// El contenido entrante empieza a esta escala y estos dp más arriba, y se
/// asienta desde el borde mientras aparece.
const CONTENT_SCALE_FROM: f32 = 0.94;
const CONTENT_DROP: f32 = 6.0;
/// Escala mínima a la que encoge el contenido saliente al estrecharse el contorno.
const GHOST_MIN_SCALE: f32 = 0.6;

/// Cuánto del contenido saliente queda a los `age` segundos de su fundido
/// (un smoothstep: aguanta, luego se va).
fn outgoing_left(age: f64) -> f32 {
    let t = ((age / OUTGOING_FADE) as f32).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Mensajes enviados mientras la app estaba prestada (un bucle de
    /// mensajes anidado corrió dentro de un handler). Se reenvían al soltarla.
    static MISSED: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
    /// Se perdió un WM_APP_FRAME: volver a armar el reloj de frames.
    static FRAME_MISSED: Cell<bool> = const { Cell::new(false) };
}

/// Trabajo modal que debe correr sin la App prestada (bombea mensajes).
pub enum Deferred {
    Menu(POINT),
    /// Sacar estas tarjetas del Shelf con `DoDragDrop` (D85).
    DragOut(Vec<u64>),
}

pub fn main_entry() -> i32 {
    match run() {
        Ok(code) => code,
        Err(e) => {
            perror!("fatal: {e}");
            3
        }
    }
}

fn run() -> Result<i32> {
    window::register_classes(island_wndproc, helper_wndproc, settings_wndproc)?;
    let hwnd = window::create_island_window()?;
    let helper = window::create_helper_window()?;
    // Bloquear y desbloquear la sesión llega a la auxiliar (el cristal, D116).
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            helper,
            windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        );
    }
    pinfo!("windows created");

    let (raw_settings, s_out): (Settings, _) = load_json(&paths::settings_path());
    if let Some(m) = s_out.message() {
        pwarn!("settings: {m}");
    }
    let settings = raw_settings.clone().sanitized();
    // El idioma, antes de pintar nada ni crear el menú (D147).
    crate::language::apply(settings.language_chosen, settings.language);
    // Un archivo de una versión más nueva se lee pero nunca se reescribe:
    // perdería los campos que esta versión no conoce.
    let settings_writable = s_out.writable() && !raw_settings.from_a_newer_version();
    if raw_settings.from_a_newer_version() {
        pwarn!(
            "settings.json is from a newer version (v{}); using it read-only",
            raw_settings.settings_version
        );
    }
    // Escribir el archivo nuevo, y los valores saneados, para que la
    // migración ocurra una vez y se quede.
    if s_out == LoadOutcome::Missing || (settings != raw_settings && settings_writable) {
        if let Err(e) = save_json_atomic(&paths::settings_path(), &settings) {
            pwarn!("saving settings failed: {e}");
        }
    }
    let (raw_store, d_out): (Store, _) = load_json(&paths::store_path());
    if let Some(m) = d_out.message() {
        pwarn!("data: {m}");
    }
    // Igual que los ajustes: uno más nuevo se usa sin reescribirlo.
    let store_writable = d_out.writable() && !raw_store.from_a_newer_version();
    if raw_store.from_a_newer_version() {
        pwarn!("data.json is from a newer version (v{}); using it read-only", raw_store.version);
    }
    let store = raw_store.migrated();

    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, SendHwnd::new(hwnd));
    let first_run = s_out == LoadOutcome::Missing;
    let app = App::new(
        hwnd,
        helper,
        sink,
        rx,
        settings,
        store,
        settings_writable,
        store_writable,
        first_run,
    )?;
    APP.with(|c| *c.borrow_mut() = Some(app));
    with_app(|app| app.start());
    // Después de poner la app: el destino de arrastre le pregunta con `with_app`.
    if let Err(e) = dragdrop::register(hwnd) {
        pwarn!("drop target failed ({e}); the Shelf only takes items from the page");
    }
    pinfo!("started; entering message loop");

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let code = APP.with(|c| c.borrow_mut().take().map(|mut a| a.shutdown()).unwrap_or(0));
    Ok(code)
}

/// Ejecuta `f` con la app si no está ya prestada (a prueba de reentradas).
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let (r, hwnd) = APP.with(|c| match c.try_borrow_mut() {
        Ok(mut g) => match g.as_mut() {
            Some(app) => {
                let r = f(app);
                if FRAME_MISSED.with(|m| m.replace(false)) {
                    app.clock.frame_handled();
                    app.request_frame();
                }
                (Some(r), Some(app.hwnd))
            }
            None => (None, None),
        },
        Err(_) => (None, None),
    });
    if let Some(hwnd) = hwnd {
        let missed = MISSED.with(|m| std::mem::take(&mut *m.borrow_mut()));
        for (msg, wp, lp) in missed {
            unsafe {
                let _ = PostMessageW(hwnd, msg, wp, lp);
            }
        }
    }
    r
}

/// Lee `clipboard.json` (D142). Uno dañado o que no se lee da un historial
/// vacío; el archivo se reescribe al salir.
fn load_clips() -> notchi_core::cliphist::ClipHistory {
    let (mut h, out): (notchi_core::cliphist::ClipHistory, _) = load_json(&paths::clipboard_path());
    if let Some(m) = out.message() {
        pwarn!("clipboard: {m}");
    }
    h.sanitize();
    h
}

/// Recuerda un mensaje que no pudo atenderse porque la app estaba prestada.
fn note_missed(msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    match msg {
        WM_APP_FRAME => {
            FRAME_MISSED.with(|f| f.set(true));
            true
        }
        WM_APP_EVENT | WM_MOUSELEAVE | WM_TIMER | WM_LBUTTONUP | WM_APP_TRAY | WM_APP_APPBAR | WM_APP_GPU_READY => {
            MISSED.with(|m| {
                let mut v = m.borrow_mut();
                if v.len() < 64 && !(msg != WM_TIMER && v.iter().any(|x| x.0 == msg && x.1 == wp)) {
                    v.push((msg, wp, lp));
                }
            });
            true
        }
        _ => false,
    }
}

unsafe extern "system" fn island_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| app.handle_island(msg, wp, lp, &mut deferred));
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if note_missed(msg, wp, lp) => LRESULT(0),
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn helper_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mut deferred = Vec::new();
    let res = with_app(|app| app.handle_helper(msg, wp, lp, &mut deferred));
    for d in deferred {
        run_deferred(d);
    }
    match res {
        Some(Some(r)) => r,
        Some(None) => DefWindowProcW(hwnd, msg, wp, lp),
        None if matches!(msg, WM_APP_TRAY | WM_APP_APPBAR) => {
            let _ = note_missed(msg, wp, lp);
            LRESULT(0)
        }
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// La ventana de ajustes: sus mensajes van a `App::handle_settings` (D106).
unsafe extern "system" fn settings_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match with_app(|app| app.handle_settings(msg, wp, lp)) {
        Some(Some(r)) => r,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn run_deferred(d: Deferred) {
    match d {
        Deferred::DragOut(ids) => {
            let Some(paths) = with_app(|app| app.begin_drag_out(&ids)).flatten() else {
                return;
            };
            let outcome = dragdrop::drag_out(&paths).unwrap_or_else(|e| {
                pwarn!("shelf: drag out failed: {e}");
                dragdrop::DragOutcome::default()
            });
            with_app(|app| app.end_drag_out(&ids, &outcome));
        }
        Deferred::Menu(pt) => {
            let Some((helper, items)) = with_app(|app| (app.helper, tray::menu_items(&app.st.settings, app.st.autostart))) else {
                return;
            };
            let cmd = tray::show_menu(helper, pt, &items);
            with_app(|app| {
                if let Some(cmd) = cmd {
                    app.on_menu(cmd);
                }
                app.request_frame();
            });
        }
    }
}

/// La ventana del notch: posición y tamaño en píxeles de pantalla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Surface {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

pub struct App {
    hwnd: HWND,
    helper: HWND,
    gfx: Gfx,
    pub st: AppState,
    island: Island,
    mode: Mode,
    input: Input,
    hits: Vec<Hit>,
    /// El puntero está sobre la parte de la ventana que coge el ratón.
    hovering: bool,
    hover: HoverFsm,
    expanded: bool,
    /// El planificador está abierto (`Mode::Planner`).
    planner_open: bool,
    /// La ventana tiene el tamaño del planificador: desde que se abre hasta
    /// que el contorno se asienta tras cerrarlo (D62).
    big_surface: bool,
    text_focus: bool,
    /// El cursor del campo enfocado en el último frame (dp), para el IME.
    ime_caret: Option<Rect>,
    prev_foreground: HWND,
    monitor: MonitorInfo,
    clock: FrameClock,
    /// El último frame tuvo movimiento real (contorno, animación, comandos).
    last_motion: bool,
    /// `TIMER_GPU_IDLE` está armado.
    gpu_idle_armed: bool,
    /// Último volumen anotado en el log.
    volume_logged: f32,
    /// El aviso que se ve con el notch cerrado, y hasta cuándo (`clock::mono`).
    peek: Option<PeekKind>,
    peek_until: f64,
    /// Los recordatorios de agua que esperan al cierre del notch (D52).
    water_queue: ReminderQueue,
    /// Los avisos "Time's up" que esperan su turno (D75).
    task_alerts: TaskAlerts,
    /// El último recordatorio de agua (para no repetirlo, D46).
    last_water_reminder: Option<LocalDateTime>,
    sink: EventSink,
    /// Hilos de servicio (medios, volumen, letras); se sueltan en `shutdown`.
    services: Option<services::Services>,
    rx: Receiver<AppEvent>,
    /// Tiempo de animación del último frame (el vblank en que se mostró).
    last_frame_t: f64,
    surface: Surface,
    /// Centro de la superficie en dp (de donde cuelga el notch).
    cx: f32,
    /// Píxeles del lienzo dibujados el frame anterior (el siguiente los limpia).
    prev_canvas_px: Option<RECT>,
    /// Renderer GPU: la última máscara de clics enviada a la ventana, y cuándo.
    mask: Option<(HitMask, f64)>,
    shown: bool,
    exit_code: i32,
    /// Ajustes tal como se escribieron por última vez (para detectar cambios).
    saved_settings: Settings,
    /// False si el archivo existía pero no pudo leerse: no sobrescribirlo nunca.
    settings_writable: bool,
    store_writable: bool,
    /// Huella de lo último que se escribió en `data.json`: un guardado con
    /// los mismos bytes no toca el disco (O16).
    saved_store_hash: Option<u64>,
    /// Escribe `data.json` y `settings.json` en un hilo corto (O15).
    saver: Saver,
    /// Si la ventana auxiliar escucha `WM_CLIPBOARDUPDATE` (D142).
    clip_listening: bool,
    /// Las cuentas de Google Calendar y TickTick, y cuántas veces cambiaron:
    /// lo que llegue de las de antes se ignora.
    accounts: notchi_core::external::Accounts,
    accounts_gen: u64,
    /// En marcha solo con alguna cuenta.
    calendar: Option<CalendarService>,
    /// Ya se anotó que `data.json` es grande (O42).
    big_store_logged: bool,
    /// Cuándo vence el `TIMER_POMODORO` armado (reloj de pared), para no
    /// rearmarlo en cada frame (O32).
    pomodoro_due: Option<f64>,
    /// La pulsación actual empezó como doble clic (su clic se ignora).
    dbl_press: bool,
    /// Una pulsación fuera de un campo quitó el cursor: el teclado vuelve a
    /// la otra ventana al terminar el clic, no al pulsar (D79).
    blur_on_release: bool,
    /// El aviso se sostiene porque el puntero quieto sigue encima (D78).
    peek_held: bool,
    /// Dónde estaba el puntero cuando terminó el último aviso: un
    /// `WM_MOUSEMOVE` en ese mismo punto no es un movimiento (D78).
    peek_end_at: Option<Point>,
    /// La página Shelf se veía en el frame anterior (al pasar a verse se
    /// comprueban sus rutas, D84).
    shelf_visible: bool,
    /// Trabajo modal que pidió un comando del frame; sale con `WM_APP_FRAME`.
    pending_deferred: Vec<Deferred>,
    /// Tarjetas sacadas que se vigilan: si su archivo deja de estar en su
    /// ruta (el destino lo movió), salen del Shelf (D85). Solo en memoria.
    moved_watch: Vec<u64>,
    /// Cuándo terminó el último arrastre hacia fuera (`clock::mono`).
    drag_out_at: f64,
    /// Surrogate alto pendiente de WM_CHAR.
    high_surrogate: Option<u16>,
    /// Muescas de rueda acumuladas para cambiar de página.
    wheel_acc: f32,
    wheel_t: f64,
    page_switch_t: f64,
    /// Contenido del modo anterior, desapareciendo mientras el contorno cambia:
    /// (modo, instante de inicio, su geometría, la opacidad desde la que se funde).
    outgoing: Option<(Mode, f64, Geom, f32)>,
    /// Cuándo cerró el notch por última vez el puntero al salir.
    left_at: f64,
    tray: Option<Tray>,
    tray_retries: u32,
    taskbar_created_msg: u32,
    /// Primer arranque con este archivo de ajustes: la clave Run se pone como dicen.
    first_run: bool,
    /// Una ventana a pantalla completa cubre el monitor del notch (D93).
    fullscreen: bool,
    /// La sesión está bloqueada (pantalla de bloqueo): el cristal se para (D116).
    locked: bool,
    /// El HUD a la vista con el notch cerrado (D92).
    hud: Option<HudKind>,
    /// La ventana de ajustes, mientras está abierta (D106).
    settings_win: Option<crate::settings_window::SettingsWindow>,
    /// Los ajustes del cristal que se arrastran en Ajustes, sin guardar
    /// todavía: el notch se dibuja con ellos (D133).
    glass_preview: Option<GlassPrefs>,
    /// El último cristal dibujado era claro: tinta oscura, también mientras
    /// está congelado (D133).
    glass_dark_ink: bool,
    /// La skin de Rusty Files que se sigue (D157); None sin ella: suelto, con
    /// el interruptor apagado o en simulación.
    skin: Option<notchi_core::rusty_skin::Skin>,
    /// Vigila la pantalla completa y el primer plano (D93, D94); None si
    /// `hide_fullscreen` está apagado o no arrancó.
    fullscreen_watch: Option<services::fullscreen::FullscreenWatcher>,
    /// Una fase del Pomodoro terminó a pantalla completa: suena y se abre al
    /// salir (D93).
    pomodoro_pending: bool,
    /// Cuántas veces se volvió a mirar la pantalla completa desde que se
    /// escondió el notch (D93).
    fullscreen_rechecks: u32,
    /// El cargador, para avisar solo cuando cambia (D89).
    charger: ChargerWatch,
    /// Internet, con su espera de 3 s (D89, D95).
    net: NetWatch,
    /// La última Wi-Fi conocida, para "Back online" (D95).
    last_wifi: Option<String>,
    /// El último brillo conocido (el primero se guarda sin HUD, D97).
    brightness: Option<u8>,
    /// Bloq Mayús y la distribución de teclado conocidos (D98).
    caps: Option<bool>,
    lang: Option<(String, String)>,
    /// Cuándo cambió el cargador por última vez (la calma del brillo, D89).
    charger_changed_at: Option<f64>,
    /// Cuándo volvió el PC de suspensión por última vez (D89).
    resumed_at: Option<f64>,
    /// `STABAR_SIMULATE=1` al arrancar: se aceptan eventos de prueba (D90).
    simulate: bool,
    /// El cristal del Esmerilado y el Líquido: la copia de la pantalla y la
    /// exclusión de las capturas (D113).
    glass: crate::glass::Glass,
    /// Segundos sin entrada para el reposo y de reposo para dormirse (90 y
    /// 60; con `simulate`, `STABAR_REST_S` y `STABAR_SLEEP_S`; D101).
    rest_after: f64,
    /// `STABAR_REST_S` manda sobre el ajuste de la mascota (solo pruebas).
    rest_env: bool,
    sleep_after: f64,
    /// Ya se anotó `rest: asleep` en este reposo.
    asleep_logged: bool,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn new(
        hwnd: HWND,
        helper: HWND,
        sink: EventSink,
        rx: Receiver<AppEvent>,
        settings: Settings,
        store: Store,
        settings_writable: bool,
        store_writable: bool,
        first_run: bool,
    ) -> Result<Self> {
        let monitor = window::pick_monitor(&settings.monitor);
        // El tamaño del notch de los ajustes multiplica la escala del monitor.
        let gfx = Gfx::new(monitor.dpi as f32 * settings.scale, hwnd)?;
        let rest_after = settings.mascot_after_s as f64;
        let mut st = AppState::new(settings, store);
        if st.settings.keep_clipboard {
            st.clips = load_clips();
        }
        st.now = clock::mono();
        st.local = clock::local_now();
        let mode = Mode::Closed;
        let clock = FrameClock::start(SendHwnd::new(hwnd), monitor.handle);
        let saved_settings = st.settings.clone();
        let island = Island::new(geom_for_mode(&mode, &st, false));
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        Ok(Self {
            hwnd,
            helper,
            gfx,
            st,
            island,
            mode,
            input: Input::default(),
            hits: Vec::new(),
            hovering: false,
            hover: HoverFsm::new(),
            expanded: false,
            planner_open: false,
            big_surface: false,
            text_focus: false,
            ime_caret: None,
            prev_foreground: HWND::default(),
            monitor,
            clock,
            last_motion: false,
            gpu_idle_armed: false,
            volume_logged: -1.0,
            peek: None,
            peek_until: 0.0,
            water_queue: ReminderQueue::default(),
            task_alerts: TaskAlerts::default(),
            last_water_reminder: None,
            sink,
            services: None,
            rx,
            last_frame_t: 0.0,
            surface: Surface::default(),
            cx: 0.0,
            prev_canvas_px: None,
            mask: None,
            shown: false,
            exit_code: 0,
            saved_settings,
            settings_writable,
            store_writable,
            saved_store_hash: None,
            saver: Saver::default(),
            clip_listening: false,
            accounts: Default::default(),
            accounts_gen: 0,
            calendar: None,
            big_store_logged: false,
            pomodoro_due: None,
            dbl_press: false,
            blur_on_release: false,
            peek_held: false,
            peek_end_at: None,
            shelf_visible: false,
            pending_deferred: Vec::new(),
            moved_watch: Vec::new(),
            drag_out_at: 0.0,
            high_surrogate: None,
            wheel_acc: 0.0,
            wheel_t: 0.0,
            page_switch_t: 0.0,
            outgoing: None,
            left_at: f64::NEG_INFINITY,
            tray: None,
            tray_retries: 0,
            taskbar_created_msg,
            first_run,
            fullscreen: false,
            locked: false,
            hud: None,
            settings_win: None,
            glass_preview: None,
            glass_dark_ink: false,
            skin: None,
            fullscreen_watch: None,
            pomodoro_pending: false,
            fullscreen_rechecks: 0,
            charger: ChargerWatch::default(),
            net: NetWatch::default(),
            last_wifi: None,
            brightness: None,
            caps: None,
            lang: None,
            charger_changed_at: None,
            resumed_at: None,
            simulate: std::env::var("STABAR_SIMULATE").is_ok_and(|v| v == "1"),
            glass: crate::glass::Glass::new(glass_capture_test(
                std::env::var("STABAR_SIMULATE").ok().as_deref(),
                std::env::var("STABAR_GLASS_CAPTURE").ok().as_deref(),
            )),
            rest_after,
            rest_env: false,
            sleep_after: SLEEP_AFTER_S,
            asleep_logged: false,
        })
    }

    fn start(&mut self) {
        self.layout_surface();
        self.refresh_skin();
        self.st.power = services::power::query();
        // El primer valor se guarda sin avisar (D89).
        self.charger.update(self.st.power.has_battery, self.st.power.ac_online);
        services::power::register(self.helper);
        if self.simulate {
            pinfo!("sim: test events accepted (STABAR_SIMULATE)");
            let secs = |var: &str| std::env::var(var).ok().and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > 0.0);
            self.rest_env = secs("STABAR_REST_S").is_some();
            self.rest_after = secs("STABAR_REST_S").unwrap_or(self.st.settings.mascot_after_s as f64);
            self.sleep_after = secs("STABAR_SLEEP_S").unwrap_or(SLEEP_AFTER_S);
        }
        if self.st.settings.hide_in_capture {
            window::hide_in_capture(self.hwnd, true);
        }
        if self.st.settings.hide_fullscreen {
            match services::fullscreen::FullscreenWatcher::start(self.helper, self.sink.clone()) {
                Ok(w) => self.fullscreen_watch = Some(w),
                Err(e) => pwarn!("fullscreen: service not started ({e})"),
            }
        }
        self.accounts = crate::accounts::load();
        self.reset_calendar_view();
        // Los servicios, cuando el primer frame ya salió (O41): crearlos
        // (COM, WinRT, sus hilos) no compite con él.
        unsafe {
            SetTimer(self.hwnd, TIMER_SERVICES, SERVICES_DELAY_MS, None);
        }
        self.hover.set_open_delay(self.st.settings.hover.open_delay_s());
        self.try_add_tray();
        // `notchi.exe --settings` sin otra instancia: arranca y abre Ajustes
        // (con otra, la orden va a esa; D141).
        self.sync_clip_listener();
        if std::env::args().skip(1).any(|a| a == "--settings") {
            self.open_settings();
        }
        // La primera vez, la clave Run queda como dicen los ajustes (activada
        // por defecto); después solo se lee, por si la cambiaron fuera.
        let addon = crate::addon::layout().is_addon();
        autostart::report(
            self.sink.clone(),
            notchi_core::addon::autostart_at_start(self.first_run, addon, self.st.settings.autostart),
        );
        self.schedule_minute_timer();
        // "Empezar al iniciar Notchi" (D126): Notchi arranca con Windows, y
        // entonces se entiende que el usuario se acaba de sentar.
        if launch_starts_pomodoro(&self.st.settings) {
            self.st.pomodoro.start(clock::wall());
            pinfo!("pomodoro: started at launch");
        }
        // Primero las tareas: si vencen a la vez, el agua espera (D75).
        self.check_tasks();
        self.check_water();
        self.schedule_rest();
        self.request_frame();
    }

    /// Añade el icono de bandeja; Explorer puede estar ocupado al iniciar
    /// sesión, así que reintenta unas cuantas veces.
    fn try_add_tray(&mut self) {
        if self.tray.is_some() {
            return;
        }
        match Tray::add(self.helper) {
            Ok(t) => {
                self.tray = Some(t);
                self.tray_retries = 0;
            }
            Err(e) => {
                self.tray_retries += 1;
                if self.tray_retries <= 15 {
                    pwarn!("tray icon failed ({e}); retry {} in 2 s", self.tray_retries);
                    unsafe {
                        SetTimer(self.hwnd, TIMER_TRAY, 2000, None);
                    }
                } else {
                    pwarn!("tray icon failed ({e}); giving up");
                }
            }
        }
    }

    fn on_menu(&mut self, cmd: tray::MenuCmd) {
        match cmd {
            tray::MenuCmd::Autostart(on) => {
                self.st.settings.autostart = on;
                self.st.cmd(Command::SetAutostart(on));
                self.st.cmd(Command::SaveSettings);
            }
            tray::MenuCmd::Mascot(on) => {
                pinfo!("tray: mascot {}", if on { "on" } else { "off" });
                self.st.settings.mascot = on;
                self.st.cmd(Command::SaveSettings);
                self.check_rest();
                self.request_frame();
            }
            tray::MenuCmd::Minimal(on) => self.set_minimal(on, "tray"),
            tray::MenuCmd::Settings => self.open_settings(),
            tray::MenuCmd::Exit => self.st.cmd(Command::Quit),
        }
        self.refresh_settings_window();
    }

    /// Enciende o apaga el modo minimalista (desde la bandeja o con el clic
    /// derecho, `from`). Al encenderlo con el notch abierto, se cierra para
    /// que se vea la raya.
    fn set_minimal(&mut self, on: bool, from: &str) {
        pinfo!("{from}: minimal {}", if on { "on" } else { "off" });
        self.st.settings.minimal = on;
        self.st.cmd(Command::SaveSettings);
        if on && self.expanded {
            self.collapse();
        }
        self.check_rest();
        self.request_frame();
        self.refresh_settings_window();
    }

    /// El clic derecho sobre el notch, según `settings.right_click` (D135).
    /// Con una sola pantalla, "Otra pantalla" no hace nada.
    fn on_right_click(&mut self) {
        match self.st.settings.right_click {
            RightClick::Minimal => self.set_minimal(!self.st.settings.minimal, "click"),
            RightClick::NextMonitor => {
                let list: Vec<(String, String, bool)> = window::displays().into_iter().map(|d| (d.id, d.name, d.primary)).collect();
                match next_monitor(&self.st.settings.monitor, &list) {
                    Some(m) => {
                        pinfo!("click: next monitor");
                        let mut s = self.st.settings.clone();
                        s.monitor = m;
                        self.apply_settings(s);
                    }
                    None => pinfo!("click: next monitor, but only one"),
                }
            }
        }
    }

    fn shutdown(&mut self) -> i32 {
        dragdrop::revoke(self.hwnd);
        self.glass.stop(self.hwnd, &mut self.gfx);
        // Antes de destruir la auxiliar: quita su registro AppBar y los ganchos.
        if let Some(w) = self.fullscreen_watch.take() {
            w.stop();
        }
        // Primero lo que no se puede perder (O27); parar los servicios espera.
        self.save_now();
        self.save_settings_now();
        self.save_clips();
        self.saver.flush(SAVE_FLUSH);
        if self.clip_listening {
            services::clipboard::listen(self.helper, false);
        }
        self.services = None;
        if let Some(t) = self.tray.take() {
            t.remove();
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyWindow(self.helper);
        }
        self.exit_code
    }

    /// Salir del bucle de mensajes. Nunca llamar a DestroyWindow con la app
    /// prestada: WM_DESTROY reentraría y se perdería.
    fn quit(&mut self, code: i32) {
        self.exit_code = code;
        self.clock.set_active(false);
        unsafe { PostQuitMessage(code) };
    }

    pub fn request_frame(&mut self) {
        self.clock.set_active(true);
    }

    /// Cambia el renderer a `dpi` y dimensiona la ventana para esa escala.
    fn set_dpi(&mut self, dpi: u32) {
        // El tamaño del notch de los ajustes multiplica la escala del monitor.
        self.gfx.set_dpi(dpi as f32 * self.st.settings.scale);
        services::media::set_art_scale(self.gfx.scale());
        self.layout_surface();
    }

    /// Dimensiona y coloca la ventana para el notch más grande que puede
    /// mostrar: el modo Letras, o el planificador mientras está abierto o
    /// encogiendo (`big_surface`, D62), más el rebote del muelle. El notch se
    /// dibuja centrado en ella y siempre en el mismo sitio de la pantalla. Se
    /// llama al principio de cada frame: si el tamaño no cambia, no hace nada.
    fn layout_surface(&mut self) {
        let s = self.gfx.scale();
        let mon_w = self.monitor.rect.right - self.monitor.rect.left;
        let avail_h = (self.monitor.work.bottom - self.monitor.top()) as f32 / s;
        self.st.planner_size = planner_size(mon_w as f32 / s, avail_h);
        let (bw, bh) = if self.big_surface {
            let (pw, ph) = self.st.planner_size;
            (pages::LYRICS_W.max(pw), pages::PAGE_H.max(ph))
        } else {
            (pages::LYRICS_W, pages::PAGE_H)
        };
        let (w, h) = surface_size(&self.island, bw, bh, s, mon_w);
        let surface = Surface {
            x: self.monitor.rect.left + (mon_w - w) / 2,
            y: self.monitor.top(),
            w,
            h,
        };
        if surface != self.surface {
            self.surface = surface;
            self.cx = w as f32 / 2.0 / s;
            self.prev_canvas_px = None;
            self.mask = None;
            if let Err(e) = self.gfx.set_surface(w, h) {
                pwarn!("window surface {w}x{h} failed: {e}");
            }
        }
    }

    /// Escribe los ajustes solo si cambiaron y el archivo se puede sobrescribir.
    /// Guarda `settings.json` dentro de medio segundo, una vez por ráfaga de
    /// cambios (un contador mantenido, el interruptor que empieza una
    /// animación): nunca dentro del frame (O10, A18). Al salir y al cerrar
    /// sesión se guarda al momento con `save_settings_now`.
    fn save_settings(&mut self) {
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE_SETTINGS, 500, None);
        }
    }

    fn save_settings_now(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SAVE_SETTINGS);
        }
        let path = paths::settings_path();
        if self.st.settings == self.saved_settings && !self.saver.failed(&path) {
            return;
        }
        if !self.settings_writable {
            pwarn!("settings.json couldn't be read at start; not overwriting it");
            return;
        }
        // Con sangría: es el que se toca a mano. Lo escribe `saver` (O15).
        match serde_json::to_vec_pretty(&self.st.settings) {
            Ok(bytes) => {
                self.saver.save(path, bytes);
                self.saved_settings = self.st.settings.clone();
            }
            Err(e) => pwarn!("saving settings failed: {e}"),
        }
    }

    /// Algo de `store` cambió: las vistas de las tareas se rehacen (O25) y
    /// se guarda dentro de medio segundo.
    fn store_changed(&mut self) {
        self.st.store_rev += 1;
        unsafe {
            SetTimer(self.hwnd, TIMER_SAVE, 500, None);
        }
    }

    fn save_now(&mut self) {
        if !self.store_writable {
            pwarn!("data.json is read-only this session (unreadable or from a newer version); not overwriting it");
            return;
        }
        // Compacto (O17) y solo si cambió algo desde el último guardado (O16).
        let bytes = match serde_json::to_vec(&self.st.store) {
            Ok(b) => b,
            Err(e) => {
                pwarn!("saving data failed: {e}");
                return;
            }
        };
        let hash = fnv64(&bytes);
        let path = paths::store_path();
        if self.saved_store_hash == Some(hash) && !self.saver.failed(&path) {
            return;
        }
        if bytes.len() > BIG_STORE && !self.big_store_logged {
            // Cuando pase de aquí, compensa sacar el historial a su archivo (O42, A11).
            self.big_store_logged = true;
            pinfo!(
                "data.json is {} KB; the task history could move to its own file",
                bytes.len() / 1024
            );
        }
        // El disco, en el hilo de `saver` (O15).
        self.saver.save(path, bytes);
        self.saved_store_hash = Some(hash);
    }

    fn release_mouse(&mut self) {
        self.input.down = false;
        self.input.pressed_id = None;
        unsafe {
            let _ = ReleaseCapture();
        }
    }

    // ------------------------------------------------------------ mensajes

    fn handle_island(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        match msg {
            WM_APP_FRAME => {
                // Limpiar `pending` después del frame, para que un frame lento
                // no deje la cola siempre ocupada (eso mataría WM_TIMER).
                let tick = self.clock.tick();
                self.frame(Some(tick));
                self.clock.frame_handled();
                // Lo modal que pidió un comando del frame (sacar del Shelf).
                deferred.append(&mut self.pending_deferred);
                Some(LRESULT(0))
            }
            WM_APP_EVENT => {
                while let Ok(ev) = self.rx.try_recv() {
                    self.on_event(ev);
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.on_timer(wp.0);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let p = self.mouse_dip(lp);
                if self.over_stale_mask(p) {
                    // El puntero está sobre una parte de la máscara que el
                    // contorno ya dejó: no está sobre el notch.
                    if self.hovering {
                        self.pointer_left();
                    }
                    return Some(LRESULT(0));
                }
                self.input.mouse = Some(p);
                if !self.hovering && !is_real_move(p, self.peek_end_at) {
                    // El reenvío de Windows tras terminar un aviso, sin que el
                    // puntero se mueva: no cuenta como entrar (D78).
                    self.input.mouse = None;
                    return Some(LRESULT(0));
                }
                self.peek_end_at = None;
                if !self.hovering
                    && !counts_as_entering(
                        self.expanded,
                        self.peek.is_some(),
                        clock::mono() - self.left_at,
                        self.target_hover_rect().contains(p),
                    )
                {
                    // Sobre lo que queda de un aviso que se encoge (D78).
                    self.input.mouse = None;
                    return Some(LRESULT(0));
                }
                if !self.hovering {
                    self.hovering = true;
                    self.track_leave();
                    let now = clock::mono();
                    if !self.expanded && self.peek.is_some() {
                        // Sobre el aviso: no abre la página y no caduca mientras se lee.
                        self.peek_held = false;
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_PEEK);
                        }
                    } else if !self.expanded && now - self.left_at < REOPEN_S {
                        // De vuelta al notch mientras aún se cierra.
                        self.expand();
                    } else {
                        self.hover.pointer_inside(now);
                        self.sync_hover_timer();
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.pointer_left();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let p = self.mouse_dip(lp);
                self.dbl_press = msg == WM_LBUTTONDBLCLK;
                self.input.mouse = Some(p);
                self.input.down = true;
                self.input.just_pressed = true;
                self.input.press_pos = Some(p);
                (self.input.ctrl, self.input.shift) = press_mods(wp.0);
                let hit = self.hit_at(p);
                self.input.pressed_id = hit.map(|h| h.id);
                unsafe { SetCapture(self.hwnd) };
                if !self.expanded && self.peek.is_some() && self.input.pressed_id.is_some() {
                    // Un botón del aviso (Drink): lo atiende la interfaz al soltar.
                } else if !self.expanded && !self.dbl_press {
                    // Un clic sobre el notch cerrado lo abre sin esperar al
                    // retardo; sobre un aviso, en su página (Agua, To-do). La
                    // segunda pulsación de un doble clic no: si tocaba abrirlo,
                    // ya lo abrió la primera; si no, la primera fue un botón
                    // del aviso, como Drink (D78).
                    if let Some(page) = self.peek.as_ref().and_then(peek_page) {
                        self.set_page(page);
                    }
                    self.hover.pointer_inside(clock::mono());
                    self.expand();
                } else if press_releases_focus(self.text_focus, hit.map(|h| h.cursor)) {
                    // Fuera de un campo: el campo pierde el cursor ya, y el
                    // teclado vuelve a la otra ventana al terminar el clic; si
                    // el clic abre el planificador, se queda (D79). Sobre otro
                    // campo, el foco pasa a él sin devolver el teclado a nadie.
                    self.input.focused = None;
                    self.input.edit = None;
                    self.blur_on_release = true;
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let p = self.mouse_dip(lp);
                self.input.mouse = Some(p);
                let hit = self.hit_at(p).map(|h| h.id);
                if let (Some(pid), Some(h)) = (self.input.pressed_id, hit) {
                    if pid == h && press_clicks(self.dbl_press, h) {
                        self.input.clicked = Some((h, MouseButton::Left));
                    }
                }
                if self.input.down {
                    self.input.released = self.input.pressed_id.map(|id| (id, p));
                }
                self.dbl_press = false;
                self.release_mouse();
                if !self.hovering_inside(p) {
                    self.input.mouse = None;
                    if self.hovering {
                        self.pointer_left();
                    }
                }
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED_ => {
                if lp.0 != self.hwnd.0 as isize && (self.input.down || self.input.pressed_id.is_some()) {
                    self.input.down = false;
                    self.input.pressed_id = None;
                    self.request_frame();
                }
                Some(LRESULT(0))
            }
            WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_CLOSE as usize => {
                // Alt+F4 escribiendo en un campo solo cierra el notch, no la app.
                self.blur_text();
                self.collapse();
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                // El menú sale solo desde el icono de la bandeja (D115): el clic
                // derecho sobre el notch alterna el modo minimalista (D117) o
                // lo lleva a la pantalla siguiente (D135), según el ajuste,
                // salvo escribiendo o con el planificador abierto.
                if right_click_acts(self.text_focus, self.planner_open) {
                    self.on_right_click();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                self.input.wheel += delta;
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                let kind = self
                    .input
                    .mouse
                    .and_then(|p| self.hit_at(p))
                    .map(|h| h.cursor)
                    .unwrap_or(CursorKind::Arrow);
                unsafe {
                    let id = match kind {
                        CursorKind::Arrow => IDC_ARROW,
                        CursorKind::Hand => IDC_HAND,
                        CursorKind::Text => IDC_IBEAM,
                    };
                    if let Ok(c) = LoadCursorW(None, id) {
                        SetCursor(c);
                    }
                }
                Some(LRESULT(1))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(if self.text_focus {
                MA_ACTIVATE as isize
            } else {
                MA_NOACTIVATE as isize
            })),
            WM_CHAR => {
                if self.text_focus {
                    let u = wp.0 as u32;
                    let c = if (0xD800..0xDC00).contains(&u) {
                        self.high_surrogate = Some(u as u16);
                        None
                    } else if (0xDC00..0xE000).contains(&u) {
                        self.high_surrogate
                            .take()
                            .and_then(|h| char::decode_utf16([h, u as u16]).next().and_then(|r| r.ok()))
                    } else {
                        self.high_surrogate = None;
                        char::from_u32(u)
                    };
                    if let Some(c) = c.filter(|c| !c.is_control()) {
                        self.input.keys.push(KeyInput::Char(c));
                        self.request_frame();
                    }
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                // Escape sin campo enfocado cierra el menú o el editor de lista
                // que se vea y, si no hay, el planificador (D63, D72).
                if self.planner_open && vk == VK_ESCAPE && self.input.focused.is_none() {
                    let p = &mut self.st.ui.planner;
                    if p.menu.take().is_none() && p.list_edit.take().is_none() {
                        self.close_planner(true);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                if self.text_focus {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let k = if wants_paste(vk, ctrl, self.input.focused.is_some()) {
                        // Ctrl+V en un campo: el texto del portapapeles, en el hilo de UI (D55, D71).
                        services::clipboard::read_text(self.hwnd).map(KeyInput::Paste)
                    } else {
                        map_key(vk, ctrl, shift)
                    };
                    if let Some(k) = k {
                        self.input.keys.push(k);
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                // Sin foco de texto, las flechas que lleguen cambian de página.
                if self.expanded {
                    match vk {
                        VK_LEFT => self.set_page(self.st.page.prev_on(&self.st.settings.pages)),
                        VK_RIGHT => self.set_page(self.st.page.next_on(&self.st.settings.pages)),
                        _ => return None,
                    }
                    self.request_frame();
                    return Some(LRESULT(0));
                }
                None
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.text_focus {
                    self.text_focus = false;
                    self.input.focused = None;
                    self.input.edit = None;
                    self.set_noactivate(true);
                    self.request_frame();
                }
                // Un clic fuera del notch (otra ventana se activa) cierra el
                // planificador; el foco ya lo tiene quien lo cogió (D63).
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.planner_open {
                    self.close_planner(false);
                }
                None
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
                // La ventana de composición del IME, junto al cursor (D56);
                // el resto lo hace DefWindowProc, que manda el resultado como WM_CHAR.
                if let (true, Some(caret)) = (self.text_focus, self.ime_caret) {
                    let (x, y) = ime_point(caret, self.gfx.scale());
                    unsafe {
                        let himc = ImmGetContext(self.hwnd);
                        if !himc.is_invalid() {
                            let form = COMPOSITIONFORM {
                                dwStyle: CFS_POINT,
                                ptCurrentPos: POINT { x, y },
                                ..Default::default()
                            };
                            let _ = ImmSetCompositionWindow(himc, &form);
                            let _ = ImmReleaseContext(self.hwnd, himc);
                        }
                    }
                }
                None
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
                self.refresh_monitor();
                self.refresh_skin();
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                self.quit(0);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn handle_helper(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, deferred: &mut Vec<Deferred>) -> Option<LRESULT> {
        if msg == self.taskbar_created_msg && msg != 0 {
            // Explorer reiniciado: el icono hay que volver a ponerlo, y el
            // registro AppBar de la pantalla completa también.
            if let Some(w) = &self.fullscreen_watch {
                w.on_taskbar_created();
            }
            if let Some(t) = self.tray.take() {
                t.remove();
            }
            self.tray_retries = 0;
            self.try_add_tray();
            return Some(LRESULT(0));
        }
        match msg {
            WM_APP_TRAY => {
                let ev = (lp.0 & 0xffff) as u32;
                match ev {
                    WM_LBUTTONUP => {
                        if self.expanded {
                            self.collapse();
                        } else {
                            self.expand();
                        }
                        self.request_frame();
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let mut pt = POINT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut pt);
                        }
                        deferred.push(Deferred::Menu(pt));
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_WTSSESSION_CHANGE => {
                // Bloquear la sesión para la copia de la pantalla (Windows la
                // niega y se reintentaría toda la noche); desbloquear la vuelve
                // a encender con el siguiente frame (D116).
                match wp.0 {
                    WTS_SESSION_LOCK => {
                        self.locked = true;
                        self.glass.stop(self.hwnd, &mut self.gfx);
                    }
                    WTS_SESSION_UNLOCK => {
                        self.locked = false;
                        self.request_frame();
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_POWERBROADCAST => {
                if wp.0 == PBT_APMRESUMEAUTOMATIC as usize {
                    self.on_event(AppEvent::Resumed);
                }
                let p = services::power::query();
                self.on_event(AppEvent::Power(p));
                self.request_frame();
                Some(LRESULT(1))
            }
            WM_COPYDATA if self.simulate => {
                // SAFETY: WM_COPYDATA trae un COPYDATASTRUCT válido mientras
                // dura el mensaje; el texto se copia antes de volver.
                let cds = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
                if cds.dwData != sim::COPYDATA_TAG || cds.lpData.is_null() {
                    return None;
                }
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                match std::str::from_utf8(bytes).ok().and_then(sim::parse) {
                    Some(ev) => {
                        pinfo!("sim: {}", sim::kind(&ev));
                        if let (AppEvent::Media(_), Some(s)) = (&ev, self.services.as_mut()) {
                            s.simulate_media();
                        }
                        self.on_event(ev);
                        self.request_frame();
                    }
                    None => pwarn!("sim: unknown event"),
                }
                Some(LRESULT(1))
            }
            WM_CLIPBOARDUPDATE => {
                self.on_clipboard_update();
                Some(LRESULT(0))
            }
            WM_APP_REMOTE => {
                // Una segunda instancia (el botón Abrir de Rusty Files, el
                // exe lanzado otra vez o `--quit`; D141).
                let Some(remote) = notchi_core::addon::Remote::from_code(wp.0) else {
                    return Some(LRESULT(0));
                };
                let reply = notchi_core::addon::reply(remote, lp.0 as u32, crate::addon::my_version());
                pinfo!("remote: {remote:?} -> {reply:?}");
                match reply {
                    notchi_core::addon::Reply::OpenSettings => {
                        // Abrir desde Rusty Files: si allí cambió el idioma,
                        // se ve ya (D149).
                        self.reapply_language();
                        self.open_settings();
                        Some(LRESULT(0))
                    }
                    notchi_core::addon::Reply::Quit => {
                        self.quit(0);
                        Some(LRESULT(1))
                    }
                }
            }
            WM_APP_GPU_READY => {
                // El frame siguiente recoge el dispositivo (O30).
                self.request_frame();
                Some(LRESULT(0))
            }
            WM_APP_APPBAR => {
                // `on_appbar_message` también manda el evento por el canal.
                if let Some(w) = &self.fullscreen_watch {
                    w.on_appbar_message(wp, lp, self.monitor.handle);
                }
                Some(LRESULT(0))
            }
            WM_INPUT => {
                // Raw Input solo está apuntado en reposo: el primer ratón o
                // tecla despierta a la mascota. Los datos no se leen (D101).
                if self.st.mascot.is_some() {
                    self.leave_rest(RestExit::Input);
                }
                None
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION => {
                self.save_now();
                self.save_settings_now();
                self.save_clips();
                self.saver.flush(SAVE_FLUSH);
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                self.refresh_monitor();
                self.refresh_skin();
                None
            }
            WM_TIMECHANGE => {
                self.on_time_change();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// La hora o la zona horaria del sistema cambió: lo que depende de la hora
    /// se recalcula ya, no al minuto siguiente (D80).
    fn on_time_change(&mut self) {
        pinfo!("clock: system time changed");
        self.schedule_minute_timer();
        self.pomodoro_tick();
        self.schedule_pomodoro();
        self.check_tasks();
        self.check_water();
        self.request_frame();
    }

    fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_SHELF_RECHECK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SHELF_RECHECK);
                }
                self.refresh_shelf();
                if let Some(s) = next_recheck(clock::mono() - self.drag_out_at) {
                    unsafe {
                        SetTimer(self.hwnd, TIMER_SHELF_RECHECK, (s * 1000.0).ceil() as u32, None);
                    }
                }
            }
            TIMER_HOVER => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_HOVER);
                }
                match self.hover.tick(clock::mono()) {
                    Some(HoverEvent::Open) => self.expand(),
                    Some(HoverEvent::Close) if self.free_to_collapse() => {
                        self.collapse();
                        self.left_at = clock::mono();
                    }
                    Some(HoverEvent::Close) | None => {}
                }
                self.sync_hover_timer();
            }
            TIMER_WAKE => unsafe {
                let _ = KillTimer(self.hwnd, TIMER_WAKE);
            },
            TIMER_SAVE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SAVE);
                }
                self.save_now();
            }
            TIMER_SAVE_SETTINGS => self.save_settings_now(),
            TIMER_SERVICES => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_SERVICES);
                }
                if self.services.is_none() {
                    self.services = Some(services::Services::start(&self.sink, &needs(&self.st.settings)));
                    self.sync_calendar_service();
                }
            }
            TIMER_MINUTE => {
                self.schedule_minute_timer();
                // Red de seguridad del reposo: hubo entrada que Raw Input no
                // trajo (una ventana elevada delante, UIPI; D101).
                let now = clock::mono();
                if let Some(m) = self.st.mascot.as_ref() {
                    if m.pose(now).smile < 0.5 && missed_input(idle_seconds(), now - m.entered()) {
                        self.leave_rest(RestExit::Input);
                    }
                }
                // También la red del Pomodoro: tras dormir el PC, su
                // temporizador puede haberse perdido. Antes que el agua: si
                // vencen a la vez, el aviso espera a que se cierre el notch.
                self.pomodoro_tick();
                self.check_tasks();
                self.check_water();
            }
            TIMER_POMODORO => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_POMODORO);
                }
                self.pomodoro_due = None;
                self.pomodoro_tick();
                self.schedule_pomodoro();
            }
            TIMER_GLASS_FLIP => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GLASS_FLIP);
                }
                self.request_frame();
            }
            TIMER_PEEK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_PEEK);
                }
                let on_peek = self.peek.is_some() && self.cursor_on_target();
                match peek_expiry(self.peek.is_some(), self.expanded, on_peek, self.peek_held) {
                    // Uno reenviado cuando ya no hay aviso (el notch se abrió).
                    PeekExpiry::Ignore => {}
                    // Bajo el puntero quieto no caduca: se vuelve a mirar en
                    // PEEK_LEAVE_S; cuando el puntero se va, quedan otros
                    // PEEK_LEAVE_S (D78). Sin TrackMouseEvent: con un puntero
                    // que nunca entró, Windows da la salida al momento.
                    PeekExpiry::Hold | PeekExpiry::Grace => {
                        self.peek_held = on_peek;
                        unsafe {
                            SetTimer(self.hwnd, TIMER_PEEK, (PEEK_LEAVE_S * 1000.0) as u32, None);
                        }
                    }
                    // Al caducar uno, sale el siguiente que espere (D75).
                    PeekExpiry::End => self.end_peek(),
                }
            }
            TIMER_REST => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_REST);
                }
                if self.st.mascot.is_none() && can_rest(&self.rest_blockers()) && idle_seconds() + 0.05 >= self.rest_after {
                    self.enter_rest();
                } else {
                    self.schedule_rest();
                }
            }
            TIMER_MASCOT => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_MASCOT);
                }
                if self.st.mascot.as_ref().is_some_and(|m| m.greeting_done(clock::mono())) {
                    // Terminó el saludo: vuelve el cerrado (con fundido).
                    self.st.mascot = None;
                    self.schedule_rest();
                } else {
                    self.arm_mascot();
                }
            }
            TIMER_FULLSCREEN_RECHECK => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_FULLSCREEN_RECHECK);
                }
                if self.fullscreen {
                    if let Some(w) = &self.fullscreen_watch {
                        w.recheck();
                    }
                    self.fullscreen_rechecks += 1;
                    self.arm_fullscreen_recheck();
                }
            }
            TIMER_NET => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_NET);
                }
                let news = self.net.tick(clock::mono());
                self.net_news(news);
            }
            TIMER_HUD => {
                // Caduca el HUD y sale el recordatorio que esperaba (D92).
                self.dismiss_hud();
                self.show_next_alert();
                self.schedule_rest();
            }
            TIMER_AUTO_CLOSE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_AUTO_CLOSE);
                }
                if self.expanded && !self.hovering && self.free_to_collapse() {
                    self.collapse();
                }
            }
            TIMER_TRAY => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_TRAY);
                }
                self.try_add_tray();
            }
            TIMER_GPU_IDLE => {
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GPU_IDLE);
                }
                self.gpu_idle_armed = false;
                // El frame que sigue redibuja el notch en software; el GPU
                // vuelve con la próxima animación (`frame`) o apertura.
                if gpu_idle_due(&self.mode, !self.last_motion, self.glass_live()) {
                    self.gfx.release_gpu_for_idle();
                    // Las miniaturas del Shelf se vuelven a pedir al abrirlo; el
                    // trabajador suelta también las suyas (D84, D86).
                    self.st.shelf_thumbs.clear();
                    shelf_worker::forget();
                }
            }
            _ => {}
        }
        // Guardar no cambia nada que se vea: sin frame (O32).
        if !matches!(id, TIMER_SAVE | TIMER_SAVE_SETTINGS | TIMER_WAKE | TIMER_SERVICES) {
            self.request_frame();
        }
    }

    fn on_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Power(p) => {
                self.st.power = p;
                if let Some(charging) = self.charger.update(p.has_battery, p.ac_online) {
                    self.charger_changed_at = Some(clock::mono());
                    self.offer_system(PeekKind::Charger {
                        charging,
                        percent: p.percent,
                    });
                }
            }
            AppEvent::Autostart(on) => {
                // La primera lectura decide si se pregunta (D148).
                let first = self.st.autostart.is_none();
                self.st.autostart = Some(on);
                if first
                    && notchi_core::addon::should_ask_autostart(crate::addon::layout().is_addon(), self.st.settings.autostart_asked, on)
                {
                    pinfo!("autostart: asking (add-on of Rusty Files)");
                    self.offer_system(PeekKind::AskAutostart);
                }
                self.refresh_settings_window();
            }
            AppEvent::Media(session) => {
                let changed = state::apply_media(&mut self.st, session);
                self.check_rest();
                // El GPU no se despierta aquí: el ecualizador se dibuja igual en
                // software y abrir el notch ya lo despierta (D25).
                if changed {
                    self.request_lyrics();
                }
            }
            AppEvent::MediaTimeline { track_key, timeline } => {
                let mut duration_arrived = false;
                if let Some(m) = self.st.media.as_mut().filter(|m| m.track_key == track_key) {
                    duration_arrived = !m.timeline.has_duration() && timeline.has_duration();
                    m.timeline = timeline;
                }
                // Los navegadores a veces dan la duración un momento después:
                // con ella LRCLIB encuentra la letra exacta (y sincronizada).
                let synced = self.st.lyrics.lyrics.as_ref().is_some_and(|l| l.synced);
                if duration_arrived && !(self.st.lyrics.status == LyricsStatus::Found && synced) {
                    self.request_lyrics();
                }
                self.check_rest();
            }
            AppEvent::MediaArt { track_key, art } => state::apply_art(&mut self.st, &track_key, art),
            AppEvent::Lyrics { track_key, result } => state::apply_lyrics(&mut self.st, &track_key, result),
            AppEvent::ShelfStat(found) => self.apply_shelf_stat(found),
            AppEvent::ShelfThumb { path, image } => {
                // Solo si aún se espera (un reposo del GPU pudo vaciarlas).
                if let Some(slot) = self.st.shelf_thumbs.get_mut(&path) {
                    *slot = image;
                }
            }
            AppEvent::Volume { level, muted, user } => {
                // Al log solo los saltos de 5 % (o de silencio) desde lo último anotado.
                let v = &mut self.st.volume;
                let known = v.known;
                if !v.known || (self.volume_logged - level).abs() >= 0.05 || v.muted != muted {
                    pinfo!("volume: {:.2}{}", level, if muted { " (muted)" } else { "" });
                    self.volume_logged = level;
                }
                *v = state::VolumeState { level, muted, known: true };
                // El primer valor y el de un dispositivo nuevo no sacan el HUD.
                if user && known {
                    let level = (level * 100.0).round() as u8;
                    self.offer_hud(HudKind::Volume { level, muted });
                }
            }
            // Sus fuentes llegan en las tareas siguientes del plan A.
            AppEvent::CapsLock(on) => {
                if changed_after_first(&mut self.caps, on) {
                    self.offer_hud(HudKind::CapsLock(on));
                }
            }
            AppEvent::Language { short, layout } => {
                if changed_after_first(&mut self.lang, (short.clone(), layout.clone())) {
                    self.offer_hud(HudKind::Language { short, layout });
                }
            }
            AppEvent::Brightness(n) => {
                let before = self.brightness.replace(n);
                let calm = !brightness_news(clock::mono(), self.charger_changed_at, self.resumed_at);
                if before.is_some_and(|b| b != n) && !calm {
                    self.offer_hud(HudKind::Brightness(n));
                }
            }
            AppEvent::Fullscreen(on) => {
                if on != self.fullscreen {
                    self.set_fullscreen(on);
                }
            }
            AppEvent::Foreground => {
                if !self.fullscreen {
                    self.raise();
                }
            }
            AppEvent::Backdrop => {
                // Una copia nueva de la pantalla (o la copia se paró): el
                // frame que sigue al evento la pinta.
                self.glass.on_backdrop(self.hwnd, &mut self.gfx);
            }
            AppEvent::SimSettings(v) => {
                // Lo que trae se mezcla sobre los ajustes de ahora (D90).
                let mut base = serde_json::to_value(&self.st.settings).unwrap_or_default();
                merge_json(&mut base, v);
                match serde_json::from_value::<Settings>(base) {
                    Ok(s) => self.apply_settings(s),
                    Err(e) => pwarn!("sim: bad settings ({e})"),
                }
            }
            AppEvent::SimAskAutostart => self.offer_system(PeekKind::AskAutostart),
            AppEvent::Calendar(news) => self.calendar_news(news),
            AppEvent::Resumed => {
                self.resumed_at = Some(clock::mono());
                // Al despertar, una ronda de batería (spec de dispositivos, 5.3).
                if let Some(s) = &self.services {
                    s.refresh_devices();
                }
                if let Some(c) = &self.calendar {
                    c.sync();
                }
                self.net.forget();
                self.net_news(None);
            }
            AppEvent::Bluetooth {
                name,
                connected,
                battery,
                audio,
            } => {
                let calm = quiet(clock::mono(), self.resumed_at, RESUME_QUIET_S);
                if headphones_news(connected, audio, calm) {
                    self.offer_system(PeekKind::Headphones { name, battery });
                }
            }
            // Con la función apagada no se apunta nada (un hilo que tarda en
            // parar aún puede mandar).
            AppEvent::Device(_) | AppEvent::DeviceGone { .. } if !self.st.settings.devices.enabled => {}
            AppEvent::Device(r) => {
                let now = clock::mono();
                let id = r.id.clone();
                if self.st.devices.upsert(r, now) {
                    self.check_low_battery(&id, now);
                }
            }
            AppEvent::DeviceGone { id, source } => {
                self.st.devices.gone(&id, source);
            }
            AppEvent::Network { online, wifi } => {
                if online {
                    self.last_wifi = wifi;
                }
                let now = clock::mono();
                let news = self.net.update(online, now, quiet(now, self.resumed_at, RESUME_QUIET_S));
                self.net_news(news);
            }
        }
    }

    /// Pide la letra de la canción actual. Sin servicio de letras (no
    /// arrancó) contesta "no hay letra" en vez de quedarse cargando.
    fn request_lyrics(&mut self) {
        // Sin la página Música no hay letras que pedir (D105). Y solo con el
        // modo Letras, que es donde se ven: activarlo la pide (O3, D121).
        if !self.st.settings.pages.music || !self.st.settings.lyrics_mode {
            return;
        }
        let Some(m) = self.st.media.as_ref().filter(|m| !m.title.trim().is_empty()) else {
            return;
        };
        let duration = m.timeline.has_duration().then_some(m.timeline.duration_s);
        if m.untitled || !notchi_core::lyrics_lookup::worth_lookup(&m.title, &m.artist, duration) {
            self.st.lyrics.track_key = m.track_key.clone();
            self.st.lyrics.status = LyricsStatus::NotFound;
            return;
        }
        let taken = self.services.as_ref().is_some_and(|s| s.request_lyrics(m));
        self.st.lyrics.track_key = m.track_key.clone();
        if self.st.lyrics.status != LyricsStatus::Found || !taken {
            self.st.lyrics.status = if taken { LyricsStatus::Loading } else { LyricsStatus::NotFound };
        }
    }

    // ------------------------------------------------------------ hover

    /// Arma el temporizador para el siguiente plazo del autómata de hover.
    fn sync_hover_timer(&mut self) {
        match self.hover.next_deadline() {
            Some(t) => {
                let ms = (((t - clock::mono()) * 1000.0).ceil() as u32).clamp(1, 10_000);
                unsafe {
                    SetTimer(self.hwnd, TIMER_HOVER, ms, None);
                }
            }
            None => unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HOVER);
            },
        }
    }

    /// El puntero ha dejado la parte de la ventana que coge el ratón.
    fn pointer_left(&mut self) {
        self.hovering = false;
        self.input.mouse = None;
        if self.peek.is_some() {
            // El aviso vuelve a caducar, con unos segundos al menos.
            let left = (self.peek_until - clock::mono()).max(PEEK_LEAVE_S);
            unsafe {
                SetTimer(self.hwnd, TIMER_PEEK, (left * 1000.0) as u32, None);
            }
        }
        if self.free_to_collapse() {
            self.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    fn expand(&mut self) {
        // Escondido por una pantalla completa no se abre (D93): ni la bandeja
        // ni un hover que estaba en marcha.
        if self.fullscreen {
            return;
        }
        self.leave_rest(RestExit::Open);
        // Abrir el notch descarta el aviso o el HUD que se veía (cuenta como
        // mostrado).
        self.dismiss_peek();
        self.dismiss_hud();
        if !self.expanded {
            self.expanded = true;
        }
        // Rusty Files pudo cambiar de tema o de énfasis con el notch cerrado (D157).
        self.refresh_skin();
        // Abierto por el puntero que vuelve, por un clic o desde la bandeja: el
        // autómata tiene que saberlo, o la próxima salida no lo cerraría.
        self.hover.open_now();
        self.sync_hover_timer();
        self.gfx.wake();
        self.request_frame();
        // Lecturas de batería de hace más de un minuto: una ronda (spec de
        // dispositivos, 5.3).
        let now = clock::mono();
        if self.st.settings.devices.enabled && notchi_core::devices::schedule::stale(self.st.devices_round_s, now) {
            self.st.devices_round_s = Some(now);
            self.st.cmd(Command::RefreshDevices);
        }
    }

    fn collapse(&mut self) {
        if self.expanded {
            self.expanded = false;
            if self.planner_open {
                self.planner_open = false;
                pinfo!("planner: closed");
            }
            if self.text_focus {
                self.blur_text();
            }
        }
        self.hover.force_close();
        self.sync_hover_timer();
        // Lo que esperaba a que se cerrara el notch sale ahora (D53, D75).
        self.show_next_alert();
        self.schedule_rest();
        self.request_frame();
    }

    /// Nada retiene el notch abierto: ni un campo de texto, ni una pulsación,
    /// ni el planificador (que no se cierra al apartar el ratón), ni un
    /// arrastre de archivos encima (D83).
    fn free_to_collapse(&self) -> bool {
        !self.text_focus && self.input.pressed_id.is_none() && !self.planner_open && self.st.drop_zone.is_none()
    }

    // ------------------------------------------------------------ shelf

    /// Entra un arrastre de archivos (lo llama el destino de arrastre): abre
    /// el notch en la página Shelf con la zona de soltar y dice si lo acepta.
    /// Con el planificador abierto, o si es un arrastre del propio Shelf, ni
    /// abre ni acepta; si no cabe, abre para decirlo y no acepta (D83).
    pub(crate) fn drag_enter(&mut self, paths: &[String]) -> bool {
        let v = self.st.store.shelf.verdict(paths);
        let (open, accept) = accepts_drop(self.st.settings.pages.shelf, self.planner_open, dragdrop::is_dragging_out(), v);
        if !open {
            return false;
        }
        self.set_page(PageKind::Shelf);
        self.st.drop_zone = Some(v);
        // Abrirse así cuenta como abrirlo con el ratón (avisos, hover).
        self.expand();
        accept
    }

    /// El arrastre se fue sin soltar.
    pub(crate) fn drag_leave(&mut self) {
        if self.st.drop_zone.take().is_some() {
            self.let_go();
        }
    }

    /// Se soltaron archivos que caben: al Shelf, con el primero a la
    /// izquierda, y el contorno "traga" (D81, D83).
    pub(crate) fn drop_in(&mut self, paths: Vec<String>) -> usize {
        self.st.drop_zone = None;
        let n = self.st.store.shelf.add(&paths, clock::local_now());
        pinfo!("shelf: added {n}");
        self.refresh_shelf();
        self.store_changed();
        self.island.gulp();
        if !self.cursor_on_target() {
            self.let_go();
        }
        self.request_frame();
        n
    }

    /// Empieza a sacar tarjetas: suelta el ratón (OLE lo captura), deja
    /// fuera las que faltan y da el puntero por salido, para que el notch
    /// se cierre y no tape el destino. None si no queda nada que sacar.
    pub(crate) fn begin_drag_out(&mut self, ids: &[u64]) -> Option<Vec<String>> {
        // Con el botón ya suelto, `DoDragDrop` soltaría en el acto donde esté
        // el puntero.
        if !self.input.down {
            return None;
        }
        self.release_mouse();
        let shelf = &self.st.store.shelf;
        let items: Vec<&notchi_core::shelf::ShelfItem> = ids.iter().filter_map(|id| shelf.get(*id)).collect();
        let info = &self.st.shelf_info;
        // Ni lo que falta ni lo que está en un recurso de red caído: leer su
        // ruta congelaría el notch lo que tarde la red en rendirse (D85).
        let paths = notchi_core::shelf::drag_payload(&items, |p| drag_skips(info.get(p), shelf_worker::is_blocked(p)));
        if paths.is_empty() {
            return None;
        }
        self.hovering = false;
        self.input.mouse = None;
        self.let_go();
        Some(paths)
    }

    /// Terminó un arrastre hacia fuera. Si se soltó en un destino, se vigilan
    /// las tarjetas que salieron de verdad (no con Escape ni las que el Shell
    /// no pudo leer) y se comprueban sus rutas ahora y a 1, 5, 20 y 60 s
    /// (D85).
    pub(crate) fn end_drag_out(&mut self, ids: &[u64], outcome: &dragdrop::DragOutcome) {
        let items: Vec<(u64, &str)> = ids
            .iter()
            .filter_map(|id| self.st.store.shelf.get(*id))
            .map(|i| (i.id, i.path.as_str()))
            .collect();
        for id in watched_after_drag(outcome.dropped, &outcome.parsed, &items) {
            if !self.moved_watch.contains(&id) {
                self.moved_watch.push(id);
            }
        }
        if outcome.dropped {
            pinfo!("shelf: dragged out {}", outcome.parsed.len());
        } else {
            pinfo!("shelf: drag out cancelled");
        }
        self.drag_out_at = clock::mono();
        self.refresh_shelf();
        if let Some(s) = next_recheck(0.0) {
            unsafe {
                SetTimer(self.hwnd, TIMER_SHELF_RECHECK, (s * 1000.0) as u32, None);
            }
        }
        self.request_frame();
    }

    /// Pide al trabajador que compruebe todas las rutas del Shelf: al pasar
    /// a verse la página, tras meter y tras sacar (D84).
    fn refresh_shelf(&mut self) {
        let paths: Vec<String> = self.st.store.shelf.items.iter().map(|i| i.path.clone()).collect();
        shelf_worker::request_stat(paths, self.sink.clone());
    }

    /// Lo que contestó el trabajador: tamaños, si faltan y qué es carpeta
    /// (al meter, todo entra como archivo, D81).
    fn apply_shelf_stat(&mut self, found: Vec<(String, PathInfo)>) {
        let mut fixed = false;
        let mut missing = Vec::new();
        for (path, info) in found {
            if info == PathInfo::Missing {
                missing.extend(self.st.store.shelf.items.iter().filter(|i| i.path == path).map(|i| i.id));
            }
            if info != PathInfo::Missing {
                let ids: Vec<u64> = self.st.store.shelf.items.iter().filter(|i| i.path == path).map(|i| i.id).collect();
                for id in ids {
                    fixed |= self.st.store.shelf.set_folder(id, info == PathInfo::Folder);
                }
            }
            self.st.shelf_info.insert(path, info);
        }
        // Lo sacado que ya no está en su ruta lo movió el destino (D85).
        let moved = self.st.store.shelf.remove_moved(&mut self.moved_watch, &missing);
        if moved > 0 {
            pinfo!("shelf: moved away {moved}");
        }
        if fixed || moved > 0 {
            self.store_changed();
        }
        self.request_frame();
    }

    /// Sin puntero encima, el notch se cierra como cuando se aparta el
    /// ratón (durante un arrastre OLE no llega `WM_MOUSELEAVE`).
    fn let_go(&mut self) {
        if !self.hovering && self.free_to_collapse() {
            self.hover.pointer_outside(clock::mono());
            self.sync_hover_timer();
        }
        self.request_frame();
    }

    /// Abre el planificador (con `task` en el editor si se da): el notch crece
    /// y toma el teclado, como al pulsar un campo de texto (D62, D63).
    fn open_planner(&mut self, task: Option<u64>) {
        if !self.expanded {
            self.expand();
        }
        let today = Date::of(&clock::local_now());
        self.st.ui.planner = pages::planner::PlannerUi::open_at(today, task.and_then(|id| self.st.store.todo.task(id)));
        if !self.planner_open {
            self.planner_open = true;
            // La ventana crece en el próximo frame, antes de que el muelle empiece.
            self.big_surface = true;
            pinfo!("planner: open");
        }
        self.focus_text();
        self.request_frame();
    }

    /// Cierra el planificador y vuelve a la página To-do; con `restore_focus`
    /// devuelve el teclado a la ventana anterior (si otra lo cogió, no). La
    /// ventana encoge cuando el contorno se asienta.
    fn close_planner(&mut self, restore_focus: bool) {
        if !self.planner_open {
            return;
        }
        self.planner_open = false;
        pinfo!("planner: closed");
        if restore_focus {
            self.blur_text();
        } else {
            self.input.focused = None;
            self.input.edit = None;
        }
        // Con el puntero fuera, el hover decide como siempre.
        if !self.hovering {
            self.pointer_left();
        }
        self.request_frame();
    }

    // ------------------------------------------------------------ foco de texto

    fn set_noactivate(&self, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let new = if on { ex | flag } else { ex & !flag };
            if new != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new);
            }
        }
    }

    fn focus_text(&mut self) {
        if self.text_focus {
            return;
        }
        self.text_focus = true;
        unsafe {
            self.prev_foreground = GetForegroundWindow();
            self.set_noactivate(false);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    fn blur_text(&mut self) {
        self.input.focused = None;
        self.input.edit = None;
        // Con el planificador abierto, soltar un campo no devuelve el teclado (D63).
        if !self.text_focus || self.planner_open {
            return;
        }
        self.text_focus = false;
        self.set_noactivate(true);
        unsafe {
            if !self.prev_foreground.is_invalid() && IsWindow(self.prev_foreground).as_bool() && GetForegroundWindow() == self.hwnd {
                let _ = SetForegroundWindow(self.prev_foreground);
            }
        }
        if !self.hovering {
            self.pointer_left();
        }
    }

    // ------------------------------------------------------------ monitor y ratón

    fn refresh_monitor(&mut self) {
        let m = window::pick_monitor(&self.st.settings.monitor);
        if m != self.monitor {
            pinfo!("monitor: {:?} dpi {}", m.rect, m.dpi);
            self.monitor = m;
            self.set_dpi(m.dpi);
            self.layout_surface();
        }
        // La frecuencia también puede haber cambiado (60 <-> 144 Hz).
        self.clock.set_monitor(m.handle);
        self.request_frame();
    }

    fn mouse_dip(&self, lp: LPARAM) -> Point {
        let x = (lp.0 & 0xffff) as u16 as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as f32;
        let s = self.gfx.scale();
        Point::new(x / s, y / s)
    }

    fn hit_at(&self, p: Point) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p)).copied()
    }

    /// Si `p` está sobre una parte de la ventana que coge el ratón: todo el
    /// lienzo abierto (margen tolerante), solo el notch cerrado.
    fn hovering_inside(&self, p: Point) -> bool {
        if self.expanded {
            return self.island.canvas_rect_at(self.cx).contains(p);
        }
        self.island.body_rect_at(self.cx).contains(p)
    }

    /// Dónde coge el ratón la ventana ahora.
    fn hit_mask(&self) -> HitMask {
        hit_mask_for(&self.island, self.cx, self.expanded)
    }

    /// Si `p`, donde la ventana cogió el ratón, está fuera del notch. Renderer
    /// GPU: la máscara invisible va hasta [`MASK_INTERVAL`] por detrás de un
    /// contorno en movimiento, y un puntero sobre la parte que el notch ya
    /// dejó no cuenta como hover.
    fn over_stale_mask(&self, p: Point) -> bool {
        if self.input.down || !self.gfx.needs_hit_mask() || self.island.settled() {
            return false;
        }
        let r = if self.expanded {
            self.island.canvas_rect_at(self.cx)
        } else {
            self.island
                .hover_rect_at(self.cx)
                .inset(-shoulder_for(self.island.current().r) - 2.0, 0.0)
        };
        !Rect::new(r.x, r.y, r.w, r.h + 2.0).contains(p)
    }

    fn target_mode(&self) -> Mode {
        target_mode_for(
            self.expanded,
            self.planner_open,
            self.st.page,
            self.st.settings.lyrics_mode,
            self.st.media.is_some(),
            self.peek.as_ref(),
            self.hud.as_ref(),
            self.st.mascot.is_some(),
        )
    }

    /// Geometría del notch para `m`. Cerrado, se eleva un poco bajo el
    /// puntero: respuesta inmediata mientras corre el retardo de apertura.
    fn geom_for(&self, m: &Mode) -> Geom {
        geom_for_mode(m, &self.st, self.hovering && !self.expanded)
    }

    // ------------------------------------------------------------ frame

    fn refresh_time(&mut self) {
        self.st.now = clock::mono();
        self.st.local = clock::local_now();
        self.st.wall = clock::wall();
    }

    /// Dibuja y muestra un frame. `tick` es el vblank que lo disparó.
    fn frame(&mut self, tick: Option<FrameTick>) {
        let rendered_at = clock::mono();
        self.refresh_time();
        let shelf_visible = self.expanded && !self.planner_open && self.st.page == PageKind::Shelf;
        if shelf_visible && !self.shelf_visible {
            self.refresh_shelf();
        }
        self.shelf_visible = shelf_visible;
        // La ventana crece o encoge justo antes de un frame entero, nunca
        // entre dos (D62).
        self.layout_surface();
        // El frame se marca con el vblank tras el que se mostrará, así cada
        // paso de animación es un número entero de periodos de refresco.
        let period = tick.map_or_else(|| self.clock.period(), |t| t.period);
        let anim_t = tick.map_or(rendered_at, |t| t.vblank + t.period).max(self.last_frame_t);
        let resumed = tick.is_some_and(|t| t.resumed) || self.last_frame_t == 0.0;
        // Al salir del reposo, un movimiento avanza un refresco, no todo el
        // tiempo que el reloj estuvo parado.
        let mut dt = if resumed { period } else { anim_t - self.last_frame_t };
        self.last_frame_t = anim_t;
        self.st.now = self.st.now.max(anim_t);
        let now = self.st.now;

        let target = self.target_mode();
        let mut retarget = false;
        if target != self.mode {
            let new_content = activities::content_key(&target) != activities::content_key(&self.mode);
            // Un cambio que se da la vuelta a medio fundido (el puntero volvió
            // mientras el notch cerraba): el contenido que vuelve es el que aún
            // se está yendo, y reaparece desde donde está, no desde cero.
            let back = self
                .outgoing
                .as_ref()
                .filter(|o| new_content && activities::content_key(&o.0) == activities::content_key(&target))
                .map(|(_, t0, _, from)| from * outgoing_left(now - t0));
            if new_content {
                self.outgoing = Some((self.mode.clone(), now, self.island.target(), self.island.content_alpha()));
            }
            self.island.set_target(self.geom_for(&target), now, new_content);
            if let Some(a) = back {
                self.island.resume_content(a);
            }
            self.mode = target;
            retarget = true;
        } else {
            // El tamaño puede cambiar dentro de un modo (la elevación del hover).
            let g = self.geom_for(&self.mode);
            if g != self.island.target() {
                self.island.set_target(g, now, false);
                retarget = true;
            }
        }
        // Un movimiento que empieza en este frame avanza un refresco, aunque el
        // frame anterior fuera uno ambiental más lento.
        if retarget {
            dt = dt.min(period);
        }
        let dt = dt.clamp(0.0, 0.05) as f32;
        self.island.step(dt, now);

        let scale = self.gfx.scale();
        let (sw, sh) = (self.surface.w, self.surface.h);
        let body = self.island.body_rect_at(self.cx);
        let canvas_r = self.island.canvas_rect_at(self.cx);
        let geom = self.island.current();
        let shoulder = shoulder_for(geom.r);
        let content_alpha = self.island.content_alpha();
        // Limpiar lo que el notch cubría el frame anterior y este.
        let canvas_px = px_rect(canvas_r, scale, 1, sw, sh);
        let full = RECT {
            left: 0,
            top: 0,
            right: sw,
            bottom: sh,
        };
        let dirty = px_union(self.prev_canvas_px.unwrap_or(full), canvas_px);
        self.prev_canvas_px = Some(canvas_px);
        // Los botones de este frame; si no llega a empezar, siguen los del
        // último que se vio (D80).
        let mut hits = std::mem::take(&mut self.hits);

        // El contenido se enmascara a la silueta solo mientras el contorno o el
        // contenido se mueven. En reposo todo cabe dentro del cuerpo, y
        // ahorrarse la capa mantiene baratos los frames ambientales.
        let morphing = !self.island.settled() || self.outgoing.is_some();
        let mode = self.mode.clone();
        // Las páginas se disponen a su tamaño final, centradas en el contorno en
        // movimiento, así la cabecera y el cuerpo no se deslizan con los bordes:
        // el contorno los va descubriendo.
        let lay = match mode {
            Mode::Open(_) | Mode::Lyrics | Mode::Planner => {
                let tgt = self.island.target();
                Rect::new(body.center().x - tgt.w / 2.0, body.y, tgt.w, tgt.h)
            }
            _ => body,
        };
        let mut wheel_left = 0.0;
        // Cristal (D113): la copia de la pantalla en marcha solo con el
        // Esmerilado o el Líquido, el notch a la vista y la GPU de verdad
        // dibujando (ni software ni WARP); el cristal se dibuja antes de
        // empezar el frame. Sin él, el ahumado. Se dibuja con los ajustes del
        // cristal, o con los que se arrastran en Ajustes (D133). Con la skin
        // de Rusty Files, su estilo y su cristal (D157).
        let style = self.style();
        let tuning = notchi_core::glass::tuning_for(style);
        let prefs = self.glass_prefs();
        let glass_live = self.glass_live();
        if glass_live {
            // Si la GPU se soltó en reposo (otro estilo, o escondido), vuelve:
            // sin ella no hay cristal.
            self.gfx.wake();
        } else if self.glass_running() {
            // Reposo largo (O23): el último cristal se guarda en memoria antes
            // de parar la copia; se sigue viendo, también por software.
            self.gfx.freeze_glass(canvas_px);
        }
        let copy_on = glass_live && self.gfx.renderer() == Renderer::Gpu { warp: false } && !self.gfx.software_gpu();
        let window_px = RECT {
            left: self.surface.x,
            top: self.surface.y,
            right: self.surface.x + sw,
            bottom: self.surface.y + sh,
        };
        self.glass
            .sync(copy_on, self.hwnd, &self.sink, self.monitor.handle, window_px, &mut self.gfx);
        self.glass.set_pace(&prefs, self.expanded, !self.island.settled());
        let mut glass_fading = false;
        let mut glass_flip_due = None;
        let glass_ready = match tuning.filter(|_| copy_on) {
            Some(t) => match self
                .glass
                .frame(body, geom.r, shoulder, scale, &prefs, t, self.expanded, now, dt, &mut self.gfx)
            {
                Some(g) => {
                    glass_fading = g.fading;
                    glass_flip_due = g.flip_due;
                    self.glass_dark_ink = g.dark_ink;
                    self.gfx.prepare_glass(&g.params, canvas_px)
                }
                None => false,
            },
            None => false,
        };
        // El estilo elegido pinta el fondo, la tinta y el borde (D112). El
        // cristal claro (y el congelado mientras era claro) pinta con la tinta
        // oscura (D133); sin cristal, el ahumado con la blanca.
        let frozen_shown = !glass_ready && self.gfx.has_frozen_glass(canvas_px);
        let dark_ink = ink_is_dark(self.glass_dark_ink, glass_ready, frozen_shown);
        self.gfx.set_look(if dark_ink {
            &notchi_core::look::GLASS_LIGHT
        } else {
            notchi_core::look::look_for(style)
        });
        // Un cambio de lado que espera: un frame cuando venza, no un ritmo.
        if let Some(due) = glass_flip_due {
            let ms = ((due - now) * 1000.0).ceil().max(1.0) as u32;
            unsafe {
                SetTimer(self.hwnd, TIMER_GLASS_FLIP, ms, None);
            }
        }
        let mut drawn = false;
        let (repaint, anim, focus, ui_live, live_fps) = match self.gfx.begin(dirty) {
            Ok(mut canvas) => {
                hits.clear();
                if self.expanded && !canvas.on_gpu() {
                    // Margen de clics casi invisible: un borde tolerante para el
                    // panel abierto. (El renderer GPU lo lleva en su máscara.)
                    canvas.fill_rect(canvas_r, Color::black(1.0 / 255.0));
                }
                // Con el cristal listo, su textura; si no (otro estilo, o el
                // cristal sin copia ni sombreador), el cuerpo con el `Look` del
                // estilo: el Esmerilado y el Líquido se ven entonces como el
                // Ahumado, nunca en blanco (D113).
                let glassy = if glass_ready {
                    canvas.glass(canvas_r)
                } else {
                    canvas.frozen_glass(canvas_px)
                };
                if !glassy {
                    let border = Some(canvas.look().border);
                    canvas.notch(body, geom.r, shoulder, palette::ISLAND, border);
                }

                // El contenido escala sobre el centro superior, de donde cuelga el notch.
                let pivot = Point::new(body.center().x, body.y);
                if morphing {
                    canvas.clip(body);
                    canvas.push_shape_mask(body, geom.r, shoulder);
                }

                // Contenido saliente: dispuesto a su tamaño (viejo), centrado,
                // encogiendo con el contorno en vez de recortarse, y fundiéndose
                // con un smoothstep. Una sola capa, así encoge como una imagen.
                if let Some((m, t0, g, from)) = self.outgoing.clone() {
                    if now - t0 >= OUTGOING_FADE {
                        self.outgoing = None;
                    } else {
                        let old_body = Rect::new(body.center().x - g.w / 2.0, body.y, g.w, g.h);
                        let alpha = from * outgoing_left(now - t0);
                        let shrink = (geom.w / g.w.max(1.0)).clamp(GHOST_MIN_SCALE, 1.0);
                        let xf = scale_about(pivot, shrink);
                        let st = &mut self.st;
                        canvas.layered(old_body, alpha, xf, |c| {
                            let mut ghost_input = Input::default();
                            let mut ghost_hits = Vec::new();
                            let mut ghost = Ui::new(c, &mut ghost_input, &mut ghost_hits, now);
                            draw_mode(&mut ghost, st, &m, old_body);
                        });
                    }
                }

                // El contenido entrante se asienta desde el borde mientras aparece,
                // como una capa, para que su texto no se re-hinte cada frame.
                let out = if content_alpha < 1.0 {
                    let grow = scale_about(pivot, CONTENT_SCALE_FROM + (1.0 - CONTENT_SCALE_FROM) * content_alpha);
                    let xf = grow * windows::Foundation::Numerics::Matrix3x2::translation(0.0, -CONTENT_DROP * (1.0 - content_alpha));
                    let (input, st) = (&mut self.input, &mut self.st);
                    canvas.layered(union_rect(lay, body), content_alpha, xf, |c| {
                        draw_content(c, input, &mut hits, st, &mode, lay, now)
                    })
                } else {
                    draw_content(&mut canvas, &mut self.input, &mut hits, &mut self.st, &mode, lay, now)
                };
                wheel_left = self.input.wheel;
                if morphing {
                    canvas.pop_shape_mask();
                    canvas.unclip();
                }
                drawn = true;
                out
            }
            Err(e) => {
                pwarn!("begin frame failed: {e}");
                (false, false, None, false, None)
            }
        };
        if drawn {
            if let Err(e) = self.gfx.end() {
                pwarn!("EndDraw failed: {e}");
            }
        } else {
            // Lo que se vio no es este lienzo: el próximo frame limpia toda la
            // superficie (D80).
            self.prev_canvas_px = None;
        }
        self.hits = hits;
        // Lo que copió o cortó un campo, al portapapeles (D55); el cursor,
        // para la ventana de composición del IME (D56).
        if let Some(t) = self.input.copy_out.take() {
            services::clipboard::set_text(self.hwnd, &t);
        }
        self.ime_caret = self.input.caret_rect.take();

        // La rueda que nadie consumió cambia de página: una por muesca entera,
        // con un pequeño enfriamiento para que los touchpads no se disparen.
        // Con la letra desplegada también: es la página Música (D117).
        if let Some(p) = wheel_page(&self.mode) {
            if wheel_left != 0.0 {
                if now - self.wheel_t > 0.25 || wheel_left.signum() != self.wheel_acc.signum() {
                    self.wheel_acc = 0.0;
                }
                self.wheel_t = now;
                self.wheel_acc += wheel_left;
                if self.wheel_acc.abs() >= 1.0 && now - self.page_switch_t > 0.3 {
                    let toggles = self.st.settings.pages;
                    let next = if self.wheel_acc < 0.0 {
                        p.next_on(&toggles)
                    } else {
                        p.prev_on(&toggles)
                    };
                    self.st.cmds.push(Command::SetPage(next));
                    self.wheel_acc = 0.0;
                    self.page_switch_t = now;
                }
            }
        }
        self.input.end_frame();

        // Presentar, solo lo que se dibujó: un frame que no pudo empezar no se
        // presenta ni cambia la máscara (D80). Un cambio de renderer deja el
        // contenido del otro en el bitmap de la ventana: enviar la máscara
        // entera y redibujar todo.
        let mut renderer_changed = false;
        if drawn {
            renderer_changed = self.gfx.take_renderer_changed();
            let (x, y) = (self.surface.x, self.surface.y);
            if let Err(e) = self.gfx.present(x, y) {
                pwarn!("present failed: {e}");
            }
            renderer_changed |= self.gfx.take_renderer_changed();
            if renderer_changed {
                self.mask = None;
                self.prev_canvas_px = None;
            }
            if self.gfx.needs_hit_mask() {
                self.update_hit_mask(now);
            }
        }
        if drawn && !self.shown && !self.fullscreen {
            self.shown = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            self.gfx.set_shown(true);
        }

        match focus {
            Some(true) => self.focus_text(),
            Some(false) => self.blur_text(),
            None => {}
        }
        // Un comando puede cambiar lo que el siguiente frame muestra (otra
        // página): ese frame tiene que llegar aunque nada más se mueva.
        let had_cmds = !self.st.cmds.is_empty();
        self.run_commands();
        if self.blur_on_release && !self.input.down {
            self.blur_on_release = false;
            if !self.planner_open {
                self.blur_text();
            }
        }
        self.schedule_pomodoro();

        // Decidir si el reloj de frames sigue. El movimiento real va a la
        // frecuencia completa; el ambiental (ecualizador) cada n refrescos.
        // Movimiento de verdad: ni el redibujado por cambiar de renderer ni
        // los frames ambientales (`ui_live`, el ecualizador) cuentan.
        let motion = !self.island.settled() || anim || repaint || had_cmds || self.outgoing.is_some() || glass_fading;
        let moving = motion || renderer_changed;
        // Ambiental: la barra de progreso abierta a ~30 fps, el ecualizador
        // cerrado a ~8 fps (D39).
        let hz = self.clock.nominal_hz();
        let ambient_fps = live_fps.unwrap_or_else(|| ambient_fps(self.expanded, self.st.mascot.is_some(), hz));
        self.clock.set_divisor(if moving { 1 } else { ambient_divisor(hz, ambient_fps) });
        self.last_motion = motion;
        self.clock.set_active(clock_active(moving, ui_live, self.fullscreen));
        // Algo se mueve: el siguiente frame vuelve al GPU si estaba soltado.
        // Quieto y cerrado: el GPU se suelta pasado `GPU_IDLE_MS`; los frames
        // sueltos (cambio de minuto) o ambientales no tocan el plazo.
        if motion {
            // La GPU vuelve con lo que el usuario abre o señala; un HUD, un
            // aviso o la mascota del notch cerrado se animan con el renderer
            // que ya esté activo (O11): recrearla cuesta 60-120 ms y ~30 MB.
            if gpu_wanted_for_motion(self.expanded, self.hovering, self.planner_open) {
                self.gfx.wake();
            }
            if self.gpu_idle_armed {
                self.gpu_idle_armed = false;
                unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_GPU_IDLE);
                }
            }
        } else if !self.gpu_idle_armed && gpu_idle_due(&self.mode, true, self.glass_live()) && self.gfx.gpu_active() {
            self.gpu_idle_armed = true;
            unsafe {
                SetTimer(self.hwnd, TIMER_GPU_IDLE, GPU_IDLE_MS, None);
            }
        }
        // Cerrado el planificador y asentado el contorno, la ventana vuelve a
        // su tamaño de siempre en el frame siguiente (D62).
        if self.big_surface && !keep_big_surface(self.planner_open, self.island.settled()) {
            self.big_surface = false;
            self.request_frame();
        }
    }

    /// Renderer GPU: mantener la máscara de clics invisible sobre el notch.
    /// Mientras el contorno se mueve lo sigue a [`MASK_INTERVAL`]; en reposo
    /// coincide exactamente.
    fn update_hit_mask(&mut self, now: f64) {
        let mask = self.hit_mask();
        let due = match &self.mask {
            None => true,
            Some((m, at)) => *m != mask && (self.island.settled() || now - at >= MASK_INTERVAL),
        };
        if !due {
            return;
        }
        let prev = self.mask.map(|(m, _)| m);
        match self.gfx.push_hit_mask(self.surface.x, self.surface.y, &mask, prev.as_ref()) {
            Ok(()) => self.mask = Some((mask, now)),
            Err(e) => {
                pwarn!("hit mask update failed: {e}");
                self.mask = None;
            }
        }
    }

    /// Apunta un trago ahora, poda lo viejo y guarda (con debounce).
    fn drink(&mut self) {
        let now = clock::local_now();
        let ml = self.st.settings.water.sip_ml;
        let log = &mut self.st.store.water;
        log.push(WaterEntry { at: now, ml });
        water::prune(log, &now);
        pinfo!(
            "water: +{ml} ml ({} of {} today)",
            water::today_ml(&self.st.store.water, &now),
            self.st.settings.water.goal_ml
        );
        self.store_changed();
        self.water_queue.clear();
        if self.peek == Some(PeekKind::Water) {
            self.end_peek();
        }
    }

    /// Las tareas a las que toca avisar ("Time's up", D70, D75): se apunta
    /// el aviso en la tarea (un reinicio no lo repite) y sale, o espera su
    /// turno si el notch está abierto o ya se ve otro aviso.
    fn check_tasks(&mut self) {
        // Sin la página To-do o sin sus avisos no hay "Time's up" (D105).
        if !(self.st.settings.pages.todo && self.st.settings.todo.alerts) {
            return;
        }
        let now = clock::local_now();
        let due = self.st.store.todo.due_alerts(&now);
        if due.is_empty() {
            return;
        }
        for (id, at) in due {
            self.st.store.todo.mark_alerted(id, at);
            pinfo!("todo: alert #{id}");
            self.offer_task(id);
        }
        self.store_changed();
    }

    /// Muestra el aviso de `id` ya, o lo pone en la cola.
    fn offer_task(&mut self, id: u64) {
        if self.alert_must_wait() {
            self.task_alerts.push(id, true);
        } else {
            self.show_peek(PeekKind::Task(id), true);
        }
    }

    /// Con el notch cerrado y libre, el siguiente aviso que espera: primero
    /// las tareas cuyo aviso siga valiendo (abiertas y con el mismo momento;
    /// D76), después el agua si aún hace falta (D75).
    fn show_next_alert(&mut self) {
        if self.alert_must_wait() {
            return;
        }
        let now = clock::local_now();
        let wanted = water::reminder_still_wanted(&now, &self.st.store.water, self.last_water_reminder, &self.st.settings.water);
        let todo = &self.st.store.todo;
        let still_open = |id| todo.alert_pending(id);
        match next_alert(&mut self.task_alerts, &mut self.water_queue, still_open, wanted) {
            Some(Alert::Task { id, sound }) => self.show_peek(PeekKind::Task(id), sound),
            Some(Alert::Water { sound }) => {
                // Cuenta desde que se ve, no desde que venció.
                self.last_water_reminder = Some(now);
                self.show_peek(PeekKind::Water, sound);
            }
            None => {}
        }
    }

    /// Aplica una orden sobre las tareas y guarda con el debounce de 500 ms
    /// (spec 6.2). El log dice qué se hizo y con qué id, nunca el título ni
    /// la nota (D60); las ediciones, que llegan con cada tecla, no se anotan.
    fn todo_cmd(&mut self, c: TodoCmd) {
        let now = clock::local_now();
        // Done o Snooze sobre una tarea cuyo aviso se ve: se va y sale el siguiente.
        let mut peek_done = None;
        let todo = &mut self.st.store.todo;
        let (changed, note) = match c {
            TodoCmd::Add { title, date } => match todo.add(&title, date, now) {
                Some(id) => (true, Some(("added", id))),
                None => {
                    if todo.open_count() >= notchi_core::todo::MAX_OPEN {
                        pwarn!("todo: {} open tasks; not adding", notchi_core::todo::MAX_OPEN);
                    }
                    (false, None)
                }
            },
            TodoCmd::Check(id) => {
                peek_done = Some(id);
                (todo.check(id, now), Some(("done", id)))
            }
            TodoCmd::Snooze(id) => {
                peek_done = Some(id);
                let minutes = self.st.settings.todo.snooze_min as i64;
                (todo.snooze_for(id, &now, minutes), Some(("snoozed", id)))
            }
            TodoCmd::SetTitle(id, s) => (todo.set_title(id, &s), None),
            // Un día, una hora o una repetición que dejan el aviso en el
            // pasado no avisan (D70); tampoco reabrir una tarea cuya hora ya
            // pasó (D77).
            TodoCmd::Uncheck(id, day) => (todo.uncheck(id, day) && settle(todo, id, &now), Some(("reopened", id))),
            TodoCmd::SetDate(id, d) => (todo.set_date(id, d) && settle(todo, id, &now), None),
            TodoCmd::SetTime(id, t) => (todo.set_time(id, t) && settle(todo, id, &now), None),
            TodoCmd::SetRepeat(id, r) => (todo.set_repeat(id, r, Date::of(&now)) && settle(todo, id, &now), None),
            TodoCmd::SetNote(id, s) => (todo.set_note(id, &s), None),
            TodoCmd::SetList(id, list) => (todo.set_list(id, list), None),
            TodoCmd::Delete(id) => (todo.delete(id), Some(("deleted", id))),
            TodoCmd::AddList { for_task, name } => {
                let color = todo.next_free_color();
                match todo.add_list(&name, color) {
                    Some(list) => {
                        todo.set_list(for_task, list);
                        pinfo!("todo: list added #{list}");
                        // Abre su editor de lista con el nombre a la vista.
                        let p = &mut self.st.ui.planner;
                        p.list_edit = Some(list);
                        p.list_name_buf = name;
                        p.menu = None;
                        (true, None)
                    }
                    None => (false, None),
                }
            }
            TodoCmd::RenameList(list, name) => (todo.rename_list(list, &name), None),
            TodoCmd::RecolorList(list, color) => (todo.recolor_list(list, color), None),
            TodoCmd::DeleteList(list) => {
                let ok = todo.delete_list(list);
                if ok {
                    pinfo!("todo: list deleted #{list}");
                }
                (ok, None)
            }
        };
        if !changed {
            return;
        }
        if let Some((what, id)) = note {
            pinfo!("todo: {what} #{id}");
        }
        self.store_changed();
        if let Some(id) = peek_done.filter(|id| self.peek == Some(PeekKind::Task(*id))) {
            self.task_alerts.remove(id);
            self.end_peek();
        }
    }

    /// Si toca recordar beber (D46): con el notch cerrado sale el aviso; abierto,
    /// queda pendiente hasta que se cierre.
    /// Aplica una orden de la página Shelf sobre `store.shelf` y guarda con
    /// el debounce de siempre. El log lleva cuentas, nunca rutas ni textos.
    fn shelf_cmd(&mut self, c: ShelfCmd) {
        let shelf = &mut self.st.store.shelf;
        let changed = match c {
            ShelfCmd::Remove(ids) => {
                let n = shelf.remove(&ids);
                if n > 0 {
                    pinfo!("shelf: removed {n}");
                }
                n > 0
            }
            ShelfCmd::Open(id) => {
                if let Some(item) = shelf.get(id) {
                    shell::open(&item.path);
                }
                false
            }
            ShelfCmd::WantThumbs(paths) => {
                let px = (notchi_core::shelf_layout::THUMB * self.gfx.scale()).ceil() as u32;
                for p in paths {
                    if !self.st.shelf_thumbs.contains_key(&p) {
                        self.st.shelf_thumbs.insert(p.clone(), None);
                        shelf_worker::request_thumb(p, px, self.sink.clone());
                    }
                }
                false
            }
            ShelfCmd::DragOut(ids) => {
                // Uno solo: un segundo empezaría con el botón ya suelto y
                // soltaría otra vez en el destino.
                if !self.pending_deferred.iter().any(|d| matches!(d, Deferred::DragOut(_))) {
                    self.pending_deferred.push(Deferred::DragOut(ids));
                }
                false
            }
            ShelfCmd::Clear => {
                let n = shelf.clear();
                if n > 0 {
                    pinfo!("shelf: cleared");
                }
                n > 0
            }
        };
        if changed {
            self.store_changed();
        }
    }

    fn check_water(&mut self) {
        // Sin la página Agua no hay recordatorios (D105).
        if !self.st.settings.pages.water {
            return;
        }
        let now = clock::local_now();
        if !water::reminder_due(&now, &self.st.store.water, self.last_water_reminder, &self.st.settings.water) {
            return;
        }
        self.last_water_reminder = Some(now);
        pinfo!("water: reminder");
        // Con el notch abierto o con otro aviso a la vista, espera (D75).
        if let Some(sound) = self.water_queue.due(self.alert_must_wait()) {
            self.show_peek(PeekKind::Water, sound);
        }
    }

    /// Lo que se ve ahora con el notch cerrado (spec de avisos y HUDs, 6.1).
    fn showing(&self) -> Showing {
        match (&self.peek, &self.hud) {
            (Some(k), _) if is_reminder(k) => Showing::Reminder,
            (Some(_), _) => Showing::System,
            (None, Some(h)) => Showing::Hud(hud_tag(h)),
            (None, None) => Showing::Nothing,
        }
    }

    /// Un HUD: sale ya (sustituye a un aviso del sistema o a otro HUD), se
    /// reinicia si es del mismo tipo, o se pierde (D88, D92).
    fn offer_hud(&mut self, k: HudKind) {
        if !hud_allowed(&k, &self.st.settings) {
            return;
        }
        match arrive(self.blocked(), self.showing(), Incoming::Hud(hud_tag(&k))) {
            Verdict::Show | Verdict::Restart => {
                if self.hud.as_ref() != Some(&k) {
                    pinfo!("hud: {}", hud_log(&k));
                }
                self.dismiss_peek();
                self.hud = Some(k);
                unsafe {
                    SetTimer(self.hwnd, TIMER_HUD, (HUD_S * 1000.0) as u32, None);
                }
                self.request_frame();
            }
            Verdict::Wait | Verdict::Drop => {}
        }
    }

    /// Lo que dijo `NetWatch`: el aviso si hay noticia, y el temporizador
    /// hasta la próxima comprobación de una pérdida (D95).
    fn net_news(&mut self, news: Option<NetNews>) {
        unsafe {
            match self.net.due() {
                Some(t) => {
                    let ms = ((t - clock::mono()).max(0.0) * 1000.0).ceil() as u32;
                    SetTimer(self.hwnd, TIMER_NET, ms.max(1), None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_NET);
                }
            }
        }
        if let Some(n) = news {
            self.offer_system(net_peek(n, self.last_wifi.clone()));
        }
    }

    fn dismiss_hud(&mut self) {
        if self.hud.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_HUD);
            }
            self.request_frame();
        }
    }

    /// El cristal tiene que estar en marcha: estilo de cristal y el notch a
    /// la vista (D113).
    fn glass_wanted(&self) -> bool {
        let s = &self.st.settings;
        notchi_core::glass::glass_wanted(self.style(), !self.fullscreen && !self.locked, s.hide_in_capture)
    }

    /// El cristal puede dibujar de verdad: lo quiere el estilo, no se rindió
    /// (Escritorio remoto, pantalla girada…) y el sombreador corre aquí. Solo
    /// entonces se queda la GPU en reposo y se copia la pantalla (D116).
    fn glass_running(&self) -> bool {
        self.glass_wanted() && self.glass.can_run() && self.gfx.glass_available()
    }

    /// El cristal en marcha de verdad: corriendo y fuera del reposo largo.
    /// Con la mascota dormida se queda congelado, sin copia de la pantalla y
    /// sin retener la GPU (O23), salvo que el usuario apague Congelar (D134).
    fn glass_live(&self) -> bool {
        self.glass_running() && !glass_frozen(&self.glass_prefs(), self.st.mascot.as_ref(), clock::mono())
    }

    /// Los ajustes del cristal elegido, o los que se arrastran en Ajustes
    /// (vista en directo, D133). Sin cristal, los del Líquido (no se usan).
    fn glass_prefs(&self) -> GlassPrefs {
        // Con la skin de Rusty Files, el cristal de su fondo (D157).
        if let Some(skin) = self.skin {
            return skin.glass;
        }
        let style = self.st.settings.style;
        self.glass_preview
            .or_else(|| self.st.settings.glass_prefs(style).copied())
            .unwrap_or_else(|| GlassPrefs::defaults(style))
    }

    /// El estilo que se pinta: el de Rusty Files si se sigue su skin (D157);
    /// si no, el elegido.
    fn style(&self) -> notchi_core::settings::Style {
        self.skin.map_or(self.st.settings.style, |s| s.style)
    }

    /// Lee otra vez la skin de Rusty Files (D157): al arrancar, al abrir el
    /// notch, cuando Windows avisa de un cambio y al tocar el interruptor. Sin
    /// hilo ni temporizador: un cambio en Rusty Files con el notch cerrado se
    /// ve al abrirlo.
    fn refresh_skin(&mut self) {
        let on = self.st.settings.follow_rusty_skin && crate::addon::layout().is_addon() && !self.simulate;
        let skin = on.then(crate::addon::rusty_skin);
        if skin == self.skin {
            return;
        }
        match skin {
            Some(s) => pinfo!(
                "skin: Rusty Files, {} {:?} with accent #{:06X}",
                if s.dark { "dark" } else { "light" },
                s.style,
                s.notch_accent
            ),
            None => pinfo!("skin: Notchi's own"),
        }
        let old_style = self.style();
        self.skin = skin;
        self.gfx.set_accent(skin.map(|s| Color::hex(s.notch_accent)));
        // Pasar a un cristal saca el notch de las capturas, como al elegirlo
        // a mano (D118): si no, el cristal se vería a sí mismo.
        if self.style() != old_style && self.style().is_glass() && !self.st.settings.hide_in_capture {
            pinfo!("skin: glass backdrop, hiding the notch from captures");
            self.st.settings.hide_in_capture = true;
            window::hide_in_capture(self.hwnd, true);
            self.st.cmd(Command::SaveSettings);
        }
        if !self.glass_wanted() {
            self.glass.stop(self.hwnd, &mut self.gfx);
        }
        self.request_frame();
        if let Some(w) = &mut self.settings_win {
            w.set_skin(skin);
        }
    }

    /// Notch abierto o en pantalla completa: los recordatorios esperan y lo
    /// demás se pierde (D88).
    fn blocked(&self) -> bool {
        blocked_by(self.expanded, self.fullscreen)
    }

    /// Entra o sale de la pantalla completa (spec 6.2, D93). Al entrar se
    /// cierra todo lo abierto, el recordatorio a la vista vuelve a su cola y
    /// las ventanas se esconden; al salir se muestran sin activarse, se
    /// ponen encima, y salen el Pomodoro aplazado y lo que esperaba.
    fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        if on {
            if self.planner_open {
                self.close_planner(false);
            }
            if self.text_focus {
                self.blur_text();
            }
            self.let_go();
            if self.expanded {
                self.collapse();
            }
            match self.peek {
                Some(PeekKind::Water) => self.water_queue.hidden_by_auto_open(),
                Some(PeekKind::Task(id)) => self.task_alerts.requeue_front(id),
                _ => {}
            }
            self.dismiss_peek();
            self.dismiss_hud();
            // Un hover en marcha no abrirá nada escondido, y al volver el
            // puntero empieza de cero.
            self.hover.force_close();
            self.sync_hover_timer();
            self.hovering = false;
            self.input.mouse = None;
            // Sin animar escondido: al volver ya está cerrado.
            let g = self.geom_for(&Mode::Closed);
            self.island.snap(g);
            self.mode = Mode::Closed;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.gfx.set_shown(false);
            self.shown = false;
            // Escondido, el cristal no gasta: sin copia de la pantalla (D113).
            self.glass.stop(self.hwnd, &mut self.gfx);
            self.leave_rest(RestExit::Fullscreen);
            pinfo!("fullscreen: notch hidden");
            self.fullscreen_rechecks = 0;
            self.arm_fullscreen_recheck();
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.gfx.set_shown(true);
            self.shown = true;
            self.raise();
            pinfo!("fullscreen: notch shown");
            if std::mem::take(&mut self.pomodoro_pending) {
                self.pomodoro_alert();
            }
            self.show_next_alert();
            self.schedule_rest();
        }
        self.request_frame();
    }

    /// Escucha el portapapeles solo con la página Portapapeles encendida
    /// (D142): Windows avisa cuando alguien copia, sin hilo ni sondeo.
    fn sync_clip_listener(&mut self) {
        let want = needs(&self.st.settings).clipboard;
        if want != self.clip_listening && services::clipboard::listen(self.helper, want) {
            self.clip_listening = want;
            pinfo!("clipboard: listener {}", if want { "on" } else { "off" });
        }
    }

    /// Alguien copió algo: al historial, salvo lo privado (D142). El log no
    /// dice el texto.
    fn on_clipboard_update(&mut self) {
        if !self.clip_listening {
            return;
        }
        match services::clipboard::read_for_history(self.helper) {
            services::clipboard::HistoryRead::Text(t) => {
                if self.st.clips.add(&t, clock::wall() as i64).is_some() {
                    pdebug!("clipboard: added");
                    if self.expanded && self.st.page == PageKind::Clipboard {
                        self.request_frame();
                    }
                }
            }
            services::clipboard::HistoryRead::Private => pdebug!("clipboard: skipped (private)"),
            services::clipboard::HistoryRead::Nothing => {}
        }
    }

    fn clip_cmd(&mut self, c: ClipCmd) {
        let clips = &mut self.st.clips;
        match c {
            ClipCmd::Copy(id) => {
                if let Some(text) = clips.get(id).map(|c| c.text.clone()) {
                    // Vuelve por WM_CLIPBOARDUPDATE y sube arriba sin repetirse.
                    services::clipboard::set_text(self.hwnd, &text);
                    pinfo!("clipboard: copied again");
                }
            }
            ClipCmd::Pin(id, on) => {
                if !clips.set_pinned(id, on) {
                    pinfo!("clipboard: pin refused (full)");
                }
            }
            ClipCmd::Remove(id) => clips.remove(id),
            ClipCmd::Clear => {
                clips.clear_unpinned();
                pinfo!("clipboard: cleared");
            }
        }
        self.request_frame();
    }

    /// Con "Guardar el historial", lo escribe en `clipboard.json` (al salir,
    /// al encenderlo y al cerrar la sesión de Windows; nunca por copia).
    fn save_clips(&mut self) {
        if !self.st.settings.keep_clipboard {
            return;
        }
        match serde_json::to_vec(&self.st.clips) {
            Ok(bytes) => self.saver.save(paths::clipboard_path(), bytes),
            Err(e) => pwarn!("clipboard: saving the history failed ({e})"),
        }
    }

    // ------------------------------------------- Google Calendar y TickTick

    /// Las cuentas conectadas, todas a la espera de noticias.
    fn reset_calendar_view(&mut self) {
        self.st.calendars = CalendarView {
            google: self.accounts.google.iter().map(|_| Default::default()).collect(),
            ticktick: self.accounts.ticktick.as_ref().map(|_| Status::Syncing),
        };
    }

    /// El servicio, en marcha solo si hay alguna cuenta y con las de ahora.
    fn sync_calendar_service(&mut self) {
        if self.accounts.is_empty() {
            self.calendar = None;
            return;
        }
        let (accounts, gen) = (self.accounts.clone(), self.accounts_gen);
        match &self.calendar {
            Some(c) => c.set_accounts(accounts, gen),
            None => match CalendarService::start(self.sink.clone(), accounts, gen) {
                Ok(c) => self.calendar = Some(c),
                Err(e) => pwarn!("calendar: service not started ({e})"),
            },
        }
    }

    /// Lo que se pide en Ajustes > Calendarios.
    fn calendar_cmd(&mut self, c: CalendarCmd) {
        match c {
            CalendarCmd::Sync => {
                if let Some(c) = &self.calendar {
                    c.sync();
                    let v = &mut self.st.calendars;
                    v.google
                        .iter_mut()
                        .map(|(_, s)| s)
                        .chain(&mut v.ticktick)
                        .for_each(|s| *s = Status::Syncing);
                }
                self.refresh_settings_window();
                return;
            }
            CalendarCmd::AddGoogle(url) => {
                let g = &mut self.accounts.google;
                if g.contains(&url) || g.len() >= notchi_core::external::MAX_CALENDARS {
                    return;
                }
                g.push(url);
            }
            CalendarCmd::RemoveGoogle(i) => {
                if i >= self.accounts.google.len() {
                    return;
                }
                self.accounts.google.remove(i);
                // Lo de los otros calendarios vuelve con la próxima respuesta.
                self.st.external.clear(Source::Google);
            }
            CalendarCmd::TickTick(token) => {
                self.accounts.ticktick = token;
                self.st.external.clear(Source::TickTick);
            }
        }
        self.accounts_gen += 1;
        pinfo!("calendar: accounts changed ({:?})", self.accounts);
        if let Err(e) = crate::accounts::save(&self.accounts) {
            pwarn!("accounts: not saved ({e})");
        }
        self.reset_calendar_view();
        self.sync_calendar_service();
        self.external_changed();
    }

    /// Lo que llegó de Google Calendar o TickTick.
    fn calendar_news(&mut self, news: CalendarNews) {
        let now = clock::local_now();
        match news {
            CalendarNews::Google { gen, items, calendars } if gen == self.accounts_gen => {
                self.st.external.set(Source::Google, items);
                self.st.calendars.google = calendars
                    .into_iter()
                    .map(|(name, e)| (name, e.map_or(Status::Ok(now), Status::Failed)))
                    .collect();
            }
            CalendarNews::TickTick { gen, result } if gen == self.accounts_gen => {
                self.st.calendars.ticktick = Some(match result {
                    Ok(items) => {
                        self.st.external.set(Source::TickTick, items);
                        Status::Ok(now)
                    }
                    Err(e) => Status::Failed(e),
                });
            }
            CalendarNews::CompleteFailed { gen, id, error } if gen == self.accounts_gen => {
                self.st.external.uncheck(id);
                self.st.calendars.ticktick = Some(Status::Failed(error));
            }
            _ => return,
        }
        self.external_changed();
    }

    /// Marca una tarea de TickTick: se ve hecha ya; si TickTick no la
    /// completa, vuelve.
    fn check_external(&mut self, id: u64) {
        let Some(c) = &self.calendar else { return };
        if let Some(task) = self.st.external.check(id, Date::of(&clock::local_now())) {
            c.complete(id, task);
            self.external_changed();
        }
    }

    /// Las vistas de las tareas se rehacen (O25); no hay nada que guardar.
    fn external_changed(&mut self) {
        self.st.store_rev += 1;
        self.request_frame();
        self.refresh_settings_window();
    }

    /// Abre la ventana de ajustes, o la trae al frente si ya está (D106).
    fn open_settings(&mut self) {
        if let Some(w) = &self.settings_win {
            w.bring_to_front();
            return;
        }
        match crate::settings_window::SettingsWindow::open(&self.monitor, self.simulate) {
            Ok(mut w) => {
                pinfo!("settings: open");
                w.set_skin(self.skin);
                self.settings_win = Some(w);
            }
            Err(e) => pwarn!("settings: window not created ({e})"),
        }
    }

    /// Los mensajes de la ventana de ajustes. La pinta con los ajustes de
    /// ahora y aplica lo que cambie; al cerrarla la suelta entera.
    fn handle_settings(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let win = self.settings_win.as_mut()?;
        if msg == WM_PAINT {
            let settings = shown_settings(&self.st.settings, self.st.autostart);
            win.set_devices(self.st.devices.all());
            win.set_calendars(self.st.calendars.clone());
            let new = win.paint(&settings, clock::mono());
            // Un deslizador del cristal que se arrastra: el notch lo enseña
            // sin guardarlo; al soltarlo, `apply_settings` lo aplica (D133).
            let calendar = win.take_calendar_cmd();
            let preview = win.take_preview().and_then(|s| s.glass_prefs(s.style).copied());
            if let Some(new) = new {
                self.apply_settings(new);
            }
            if let Some(c) = calendar {
                self.calendar_cmd(c);
            }
            if preview != self.glass_preview {
                self.glass_preview = preview;
                self.request_frame();
            }
            return Some(LRESULT(0));
        }
        let (res, close) = win.handle(msg, wp, lp);
        if close {
            self.settings_win = None;
            pinfo!("settings: closed");
            if self.glass_preview.take().is_some() {
                self.request_frame();
            }
            return Some(LRESULT(0));
        }
        res
    }

    /// Aplica unos ajustes nuevos al momento (spec de ajustes, 5.4; D105):
    /// acota, compara con los de ahora, cambia lo que haga falta y guarda.
    /// Vuelve a decidir el idioma con los ajustes de ahora; si cambió (con
    /// "Sistema", porque cambió el de Rusty Files o el de Windows), rehace lo
    /// calculado y pide un frame (D147, D149).
    fn reapply_language(&mut self) {
        let before = notchi_core::i18n::lang();
        let now = crate::language::apply(self.st.settings.language_chosen, self.st.settings.language);
        if now != before {
            self.st.store_rev += 1;
            self.request_frame();
        }
    }

    fn apply_settings(&mut self, new: Settings) {
        let new = new.sanitized();
        // Lo que se arrastraba ya es de verdad (o se soltó): sin vista previa.
        self.glass_preview = None;
        let old = std::mem::replace(&mut self.st.settings, new.clone());
        if old == new {
            return;
        }
        for field in changed_fields(&old, &new) {
            pinfo!("settings: {field} changed");
        }
        // Otro idioma: los textos ya calculados (las vistas de las tareas) se
        // rehacen; el resto se pinta con el nuevo en el frame siguiente (D147).
        if (old.language_chosen, old.language) != (new.language_chosen, new.language) {
            self.reapply_language();
        }
        if old.follow_rusty_skin != new.follow_rusty_skin {
            self.refresh_skin();
        }
        let e = settings_effects(&old, &new, self.st.page);
        if old.devices.enabled && !new.devices.enabled {
            self.st.forget_devices();
        }
        // Lo que se ve y se acaba de apagar se quita.
        if self.hud.as_ref().is_some_and(|h| !hud_allowed(h, &new)) {
            self.dismiss_hud();
        }
        if self.peek.as_ref().is_some_and(|k| !system_peek_allowed(k, &new)) {
            self.dismiss_peek();
        }
        if let Some(p) = e.page_moves_to {
            self.set_page(p);
        }
        if e.pomodoro_stop {
            self.st.pomodoro = notchi_core::pomodoro::Pomodoro::new(new.pomodoro.clone());
        } else {
            self.st.pomodoro.cfg = new.pomodoro.clone();
        }
        if !new.pages.water || !new.water.reminders {
            self.water_queue.clear();
        }
        if e.task_alerts_off {
            self.task_alerts = TaskAlerts::default();
        }
        // Sin el servicio de medios nadie dirá que la música paró: se olvida
        // la sesión (si no, "sonando" impediría el reposo para siempre).
        if e.media_off {
            state::apply_media(&mut self.st, None);
        }
        self.hover.set_open_delay(new.hover.open_delay_s());
        if !self.rest_env {
            self.rest_after = new.mascot_after_s as f64;
        }
        if let Some(s) = self.services.as_mut() {
            s.reconcile(&needs(&new), &self.sink);
        }
        self.sync_clip_listener();
        if old.keep_clipboard != new.keep_clipboard {
            if new.keep_clipboard {
                self.save_clips();
            } else {
                match std::fs::remove_file(paths::clipboard_path()) {
                    Ok(()) => pinfo!("clipboard: saved history removed"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => pwarn!("clipboard: removing the saved history failed ({e})"),
                }
            }
        }
        if new.lyrics_mode && (!old.lyrics_mode || !old.lyrics_online) {
            self.request_lyrics();
        }
        if old.hide_fullscreen != new.hide_fullscreen {
            if new.hide_fullscreen {
                match services::fullscreen::FullscreenWatcher::start(self.helper, self.sink.clone()) {
                    Ok(w) => self.fullscreen_watch = Some(w),
                    Err(e) => pwarn!("fullscreen: service not started ({e})"),
                }
            } else {
                if let Some(w) = self.fullscreen_watch.take() {
                    w.stop();
                }
                if self.fullscreen {
                    self.set_fullscreen(false);
                }
            }
        }
        if old.hide_in_capture != new.hide_in_capture {
            window::hide_in_capture(self.hwnd, new.hide_in_capture);
        }
        if (old.style != new.style || old.hide_in_capture != new.hide_in_capture) && !self.glass_wanted() {
            // Fuera del cristal se para al momento: sin copia de la pantalla y
            // el notch otra vez en las capturas. Al entrar, arranca en el
            // frame siguiente (D113).
            self.glass.stop(self.hwnd, &mut self.gfx);
        }
        if e.monitor_changed {
            self.refresh_monitor();
        }
        if e.scale_changed {
            self.set_dpi(self.monitor.dpi);
        }
        if old.autostart != new.autostart {
            self.st.cmd(Command::SetAutostart(new.autostart));
        }
        self.check_rest();
        self.st.cmd(Command::SaveSettings);
        self.request_frame();
        self.refresh_settings_window();
    }

    /// La ventana de ajustes, si está abierta, vuelve a pintarse con lo de
    /// ahora (un cambio desde la bandeja, la clave Run leída).
    fn refresh_settings_window(&self) {
        if let Some(w) = &self.settings_win {
            w.invalidate();
        }
    }

    /// Lo que impide entrar en reposo ahora (D101).
    fn rest_blockers(&self) -> RestBlockers {
        RestBlockers {
            mascot_on: self.st.settings.mascot,
            minimal: self.st.settings.minimal,
            busy: self.expanded || self.peek.is_some() || self.hud.is_some() || self.st.drop_zone.is_some(),
            music_playing: self.st.media.as_ref().is_some_and(|m| m.is_playing()),
            fullscreen: self.fullscreen,
        }
    }

    /// Pone `TIMER_REST` a lo que falta para los 90 s sin entrada, o lo
    /// quita si no se puede entrar en reposo. Un solo temporizador: mientras
    /// el usuario usa el PC despierta como mucho una vez cada 90 s (D101).
    fn schedule_rest(&mut self) {
        if self.st.mascot.is_some() {
            return;
        }
        unsafe {
            if can_rest(&self.rest_blockers()) {
                let wait = rest_wait(idle_seconds(), self.rest_after);
                SetTimer(self.hwnd, TIMER_REST, ((wait * 1000.0).ceil() as u32).max(50), None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_REST);
            }
        }
    }

    /// Entra en reposo: la mascota y Raw Input para enterarse del primer
    /// movimiento o tecla (D101).
    fn enter_rest(&mut self) {
        // Sin Raw Input no se sabría cuándo vuelve el usuario: sin reposo.
        if !raw_input_sink(self.helper, true) {
            return;
        }
        let now = clock::mono();
        let seed = (clock::wall() * 1000.0) as u64 as u32;
        self.st.mascot = Some(Mascot::new(now, seed, self.sleep_after));
        self.asleep_logged = false;
        pinfo!("rest: on");
        self.arm_mascot();
        self.request_frame();
    }

    /// Sale del reposo. Con `Input` saluda (la mascota se quita al acabar);
    /// con lo demás se quita ya, sin saludo (D101).
    fn leave_rest(&mut self, why: RestExit) {
        let Some(m) = self.st.mascot.as_mut() else { return };
        let now = clock::mono();
        if why == RestExit::Input && !m.greeting_done(now) {
            if m.pose(now).smile < 0.5 {
                raw_input_sink(self.helper, false);
                m.greet(now);
                pinfo!("rest: off (input)");
            }
            self.arm_mascot();
        } else {
            if m.pose(now).smile < 0.5 {
                raw_input_sink(self.helper, false);
                pinfo!("rest: off ({})", why.label());
            }
            self.st.mascot = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_MASCOT);
            }
        }
        self.request_frame();
    }

    /// Sale del reposo si algo lo pide: música, el notch abierto, la
    /// pantalla completa o la bandeja (D101).
    fn check_rest(&mut self) {
        let setting_off = !self.st.settings.mascot || self.st.settings.minimal;
        let playing = self.st.media.as_ref().is_some_and(|m| m.is_playing());
        match rest_exit_for(playing, self.expanded, self.fullscreen, setting_off) {
            Some(why) => self.leave_rest(why),
            None => self.schedule_rest(),
        }
    }

    /// `TIMER_MASCOT` al siguiente cambio de la mascota; dormida y quieta, nada.
    fn arm_mascot(&mut self) {
        let now = clock::mono();
        let Some(m) = self.st.mascot.as_ref() else { return };
        match m.next_change(now) {
            Some(t) => unsafe {
                SetTimer(self.hwnd, TIMER_MASCOT, (((t - now) * 1000.0).ceil() as u32).max(1), None);
            },
            None => {
                if !self.asleep_logged {
                    self.asleep_logged = true;
                    pinfo!("rest: asleep");
                }
            }
        }
        self.request_frame();
    }

    /// El siguiente vistazo a la pantalla completa, si quedan (D93).
    fn arm_fullscreen_recheck(&self) {
        if let Some(ms) = fullscreen_recheck_ms(self.fullscreen_rechecks) {
            unsafe {
                SetTimer(self.hwnd, TIMER_FULLSCREEN_RECHECK, ms, None);
            }
        }
    }

    /// Vuelve a poner el notch (y su ventana visual) encima de las demás
    /// "siempre encima", sin activarlo (spec 6.3, D94).
    fn raise(&self) {
        // O20: solo si algo tapa el notch; SetWindowPos con nada encima hace
        // que DWM recomponga sin motivo en cada cambio de primer plano.
        let Some(class) = services::fullscreen::window_above(self.hwnd) else {
            return;
        };
        pinfo!("topmost: raised (above: {class})");
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            if let Some(v) = self.gfx.visual_hwnd() {
                let _ = SetWindowPos(v, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
    }

    /// Un recordatorio que vence ahora espera su turno (D75, D88).
    fn alert_must_wait(&self) -> bool {
        arrive(self.blocked(), self.showing(), Incoming::Reminder) == Verdict::Wait
    }

    /// Un aviso del sistema: sale ya, sustituyendo a otro del sistema, o se
    /// pierde (D88, D91). No suena.
    /// El aviso de batería baja de un dispositivo que acaba de cambiar
    /// (spec de dispositivos, 6.4): no si está oculto.
    fn check_low_battery(&mut self, id: &notchi_core::devices::DeviceId, now: f64) {
        let s = &self.st.settings.devices;
        if s.hidden.contains(&id.0) {
            return;
        }
        let Some(d) = self.st.devices.get(id) else {
            return;
        };
        let threshold = s.low_threshold;
        let calm = quiet(now, self.resumed_at, RESUME_QUIET_S);
        if self.st.low_battery.observe(&d, threshold, calm) {
            if let Some(b) = d.battery {
                self.offer_system(PeekKind::LowBattery {
                    name: d.name.clone(),
                    kind: d.kind,
                    percent: b.percent,
                });
            }
        }
    }

    fn offer_system(&mut self, kind: PeekKind) {
        if !system_peek_allowed(&kind, &self.st.settings) {
            return;
        }
        if arrive(self.blocked(), self.showing(), Incoming::System) == Verdict::Show {
            pinfo!("peek: {}", system_log_name(&kind));
            self.dismiss_peek();
            self.show_peek(kind, false);
        }
    }

    /// Muestra un aviso con el notch cerrado, con su caducidad y, si `sound`,
    /// el sonido de aviso.
    fn show_peek(&mut self, kind: PeekKind, sound: bool) {
        let secs = peek_secs(&kind);
        self.peek = Some(kind);
        self.peek_held = false;
        self.peek_until = clock::mono() + secs;
        if sound {
            services::sound::chime();
        }
        unsafe {
            SetTimer(self.hwnd, TIMER_PEEK, (secs * 1000.0) as u32, None);
        }
        self.request_frame();
    }

    /// Un aviso termina sin abrir el notch (caduca, Drink, Done, Snooze): el
    /// hover vuelve a empezar con el próximo movimiento del puntero, que puede
    /// haberse quedado fuera de lo que queda, y sale el siguiente aviso (D75,
    /// D78).
    fn end_peek(&mut self) {
        self.dismiss_peek();
        if self.hovering {
            self.pointer_left();
        }
        self.peek_end_at = self.cursor_dip();
        self.show_next_alert();
        self.schedule_rest();
    }

    /// Donde cogerá el ratón el notch cuando termine de moverse: el cuerpo de
    /// su modo objetivo con las orejas (D78).
    fn target_hover_rect(&self) -> Rect {
        let g = self.geom_for(&self.target_mode());
        Rect::new(self.cx - g.w / 2.0, 0.0, g.w, g.h + 2.0).inset(-shoulder_for(g.r) - 2.0, 0.0)
    }

    /// Pide `WM_MOUSELEAVE` cuando el puntero deje la ventana.
    fn track_leave(&self) {
        unsafe {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    /// Dónde está el puntero, en dp de la ventana.
    fn cursor_dip(&self) -> Option<Point> {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() || !ScreenToClient(self.hwnd, &mut pt).as_bool() {
                return None;
            }
        }
        let s = self.gfx.scale();
        Some(Point::new(pt.x as f32 / s, pt.y as f32 / s))
    }

    /// Si el puntero está sobre el cuerpo que el notch tiene en su modo
    /// objetivo, no sobre el contorno que aún se anima (D78).
    fn cursor_on_target(&self) -> bool {
        let g = self.geom_for(&self.target_mode());
        self.cursor_dip()
            .is_some_and(|p| Rect::new(self.cx - g.w / 2.0, 0.0, g.w, g.h).contains(p))
    }

    fn dismiss_peek(&mut self) {
        self.peek_held = false;
        if self.peek.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_PEEK);
            }
            self.request_frame();
        }
    }

    /// Pone `TIMER_POMODORO` donde haga falta, o lo quita si la cuenta no corre.
    fn schedule_pomodoro(&mut self) {
        let visible = self.expanded && self.st.page == PageKind::Pomodoro;
        let now = clock::wall();
        let wake = self.st.pomodoro.next_wake(now, visible);
        // Se llama en cada frame: el temporizador solo se toca si cambia el
        // momento en que tiene que sonar (O32).
        let due = wake.map(|w| now + w);
        if same_due(due, self.pomodoro_due) {
            return;
        }
        self.pomodoro_due = due;
        unsafe {
            match pomodoro_timer_ms(wake) {
                Some(ms) => {
                    SetTimer(self.hwnd, TIMER_POMODORO, ms, None);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_POMODORO);
                }
            }
        }
    }

    /// Cierra las fases vencidas; si alguna terminó, avisa (D47, D48), o lo
    /// deja para cuando acabe la pantalla completa (D93).
    fn pomodoro_tick(&mut self) {
        let Some(e) = self.st.pomodoro.tick(clock::wall()) else {
            return;
        };
        pinfo!(
            "pomodoro: {:?} ended, {:?} {}",
            e.ended,
            e.next,
            if e.auto_started { "started" } else { "waiting" }
        );
        match pomodoro_on_phase_end(self.fullscreen) {
            PomodoroAction::Alert => self.pomodoro_alert(),
            PomodoroAction::Defer => self.pomodoro_pending = true,
        }
    }

    /// El aviso de fin de fase: suena y, con el notch cerrado, se abre 3 s
    /// en la página Pomodoro (D47).
    fn pomodoro_alert(&mut self) {
        if self.st.settings.pomodoro.sound {
            services::sound::chime();
        }
        // Abierto, el usuario ya lo está mirando: solo suena.
        if !self.expanded && self.st.settings.pomodoro.open_on_end {
            // El aviso que se veía vuelve a salir al cerrar, sin sonar (D53, D75).
            match self.peek {
                Some(PeekKind::Water) => self.water_queue.hidden_by_auto_open(),
                Some(PeekKind::Task(id)) => self.task_alerts.requeue_front(id),
                _ => {}
            }
            self.set_page(PageKind::Pomodoro);
            self.expand();
            unsafe {
                SetTimer(self.hwnd, TIMER_AUTO_CLOSE, AUTO_OPEN_MS, None);
            }
        }
        self.request_frame();
    }

    fn schedule_minute_timer(&mut self) {
        let t = clock::local_now();
        let ms = (60 - t.second as u32).max(1) * 1000 + 20;
        unsafe {
            SetTimer(self.hwnd, TIMER_MINUTE, ms, None);
        }
    }

    // ------------------------------------------------------------ comandos

    fn set_page(&mut self, p: PageKind) {
        if p != self.st.page {
            self.st.page = p;
            // Viaja con el siguiente guardado o al salir: cambiar de página
            // no reescribe data.json (O16).
            self.st.store.last_page = p.key().to_string();
            // Para tools/verify.py, que ya no lo puede leer de data.json.
            pdebug!("page: {}", p.key());
            if self.text_focus {
                self.blur_text();
            }
        }
    }

    fn run_commands(&mut self) {
        let cmds = std::mem::take(&mut self.st.cmds);
        for c in cmds {
            match c {
                Command::SaveSettings => self.save_settings(),
                Command::Clip(c) => self.clip_cmd(c),
                Command::SaveStore => self.store_changed(),
                Command::SetAutostart(on) => {
                    // Cambiarlo a mano también es contestar (D148).
                    if !self.st.settings.autostart_asked {
                        self.st.settings.autostart_asked = true;
                        self.save_settings();
                    }
                    if self.peek == Some(PeekKind::AskAutostart) {
                        self.end_peek();
                    }
                    autostart::report(self.sink.clone(), Some(on));
                }
                Command::AnswerAutostart(on) => {
                    pinfo!("autostart: answered {}", if on { "yes" } else { "no" });
                    self.st.settings.autostart = on;
                    self.st.settings.autostart_asked = true;
                    self.save_settings();
                    if on {
                        autostart::report(self.sink.clone(), Some(true));
                    }
                    if self.peek == Some(PeekKind::AskAutostart) {
                        self.end_peek();
                    }
                    self.refresh_settings_window();
                }
                Command::SetPage(p) => self.set_page(p),
                Command::Drink => self.drink(),
                Command::RefreshDevices => {
                    if let Some(s) = &self.services {
                        s.refresh_devices();
                    }
                }
                Command::Todo(c) => self.todo_cmd(c),
                Command::CheckExternal(id) => self.check_external(id),
                Command::OpenExternal(id) => {
                    if let Some(i) = self.st.external.item(id) {
                        crate::shell::open_calendar_page(&services::calendar::web_page(i));
                    }
                }
                Command::Shelf(c) => self.shelf_cmd(c),
                Command::OpenPlanner(task) => self.open_planner(task),
                Command::OpenSettings => {
                    // Desde el engranaje: el notch se cierra y sale la ventana.
                    self.collapse();
                    self.open_settings();
                }
                Command::ClosePlanner => self.close_planner(true),
                Command::SetWaterReminders(on) => {
                    if !on {
                        self.water_queue.clear();
                        if self.peek == Some(PeekKind::Water) {
                            self.dismiss_peek();
                        }
                    }
                    self.st.settings.water.reminders = on;
                    self.save_settings();
                    pinfo!("water: reminders {}", if on { "on" } else { "off" });
                }
                Command::Pomodoro(c) => {
                    let wall = clock::wall();
                    let p = &mut self.st.pomodoro;
                    match c {
                        PomodoroCmd::Toggle => p.toggle(wall),
                        PomodoroCmd::Reset => p.reset(),
                        PomodoroCmd::SetPhase(phase) => p.set_phase(phase),
                    }
                }
                Command::Media(cmd) => {
                    // Respuesta optimista: el botón cambia ya; el informe del
                    // reproductor lo confirma o lo corrige.
                    let now = self.st.now;
                    match (cmd, self.st.media.as_mut()) {
                        (MediaCmd::PlayPause, Some(m)) => {
                            let pos = m.timeline.position_at(now);
                            m.timeline = Timeline {
                                position_s: pos,
                                sampled_at: now,
                                playing: !m.timeline.playing,
                                ..m.timeline
                            };
                        }
                        // La barra se queda donde se soltó hasta que el reproductor confirme.
                        (MediaCmd::Seek(s), Some(m)) => {
                            m.timeline = Timeline {
                                position_s: s.max(0.0),
                                sampled_at: now,
                                ..m.timeline
                            };
                        }
                        _ => {}
                    }
                    if let Some(s) = &self.services {
                        s.media_cmd(cmd);
                    }
                }
                Command::ShowMediaWindow => {
                    if let Some(m) = &self.st.media {
                        let title = if m.untitled { "" } else { &m.title };
                        crate::shell::show_media_window(&m.app_id, title);
                    }
                }
                Command::SetVolume(level) => {
                    let level = level.clamp(0.0, 1.0);
                    self.st.volume.level = level;
                    if let Some(s) = &self.services {
                        s.set_volume(level);
                    }
                }
                Command::SetMute(muted) => {
                    // Se ve al momento; el aviso de Windows lo confirma.
                    self.st.volume.muted = muted;
                    if let Some(s) = &self.services {
                        s.set_mute(muted);
                    }
                }
                Command::ToggleLyricsMode => {
                    self.st.settings.lyrics_mode = !self.st.settings.lyrics_mode;
                    self.save_settings();
                    // La letra se pide al poder verse (O3).
                    if self.st.settings.lyrics_mode {
                        self.request_lyrics();
                    }
                }
                Command::Quit => self.quit(0),
            }
        }
    }

    #[allow(dead_code)] // usado por planes posteriores
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

/// Geometría de cada modo (sección 5.5 del diseño).
fn geom_for_mode(m: &Mode, st: &AppState, lifted: bool) -> Geom {
    let g = match m {
        Mode::Rest | Mode::Closed => {
            if st.settings.minimal {
                Geom::new(150.0, 6.0, 3.0)
            } else if matches!(m, Mode::Closed) {
                // Un texto largo (la fecha completa, la hora en 12 h) ensancha
                // el cerrado (D126, D128); la mascota no.
                Geom::new(activities::closed_width(st.closed_text_w, activities::closed_side(st)), 30.0, 14.0)
            } else {
                Geom::new(150.0, 30.0, 14.0)
            }
        }
        Mode::Open(_) => Geom::new(pages::PAGE_W, pages::PAGE_H, 32.0),
        Mode::Lyrics => Geom::new(pages::LYRICS_W, pages::PAGE_H, 32.0),
        Mode::Peek(_) => Geom::new(310.0, 60.0, 19.0),
        Mode::Hud(_) => Geom::new(220.0, 36.0, 16.0),
        Mode::Planner => Geom::new(st.planner_size.0, st.planner_size.1, 32.0),
    };
    if lifted && matches!(m, Mode::Rest | Mode::Closed) && !st.settings.minimal && st.settings.lift_on_hover {
        Geom::new(g.w + HOVER_LIFT.0, g.h + HOVER_LIFT.1, g.r + HOVER_LIFT.2)
    } else {
        g
    }
}

/// El contenido de un modo, abierto (una página) o cerrado.
fn draw_mode(ui: &mut Ui, st: &mut AppState, m: &Mode, body: Rect) {
    match m {
        Mode::Open(page) => pages::draw_open(ui, st, body, *page),
        Mode::Lyrics => pages::draw_lyrics_mode(ui, st, body),
        Mode::Peek(PeekKind::Water) => activities::draw_water_peek(ui, st, body),
        Mode::Peek(PeekKind::Task(id)) => activities::draw_task_peek(ui, st, body, *id),
        Mode::Peek(PeekKind::AskAutostart) => activities::draw_autostart_peek(ui, st, body),
        Mode::Peek(k) => activities::draw_system_peek(ui, body, k),
        Mode::Hud(k) => activities::draw_hud(ui, body, k),
        Mode::Rest => {
            if let Some(m) = &st.mascot {
                let now = clock::mono();
                crate::mascot::draw_mascot(ui, body, m.pose(now));
                if m.animating(now) {
                    ui.request_live();
                }
            }
        }
        Mode::Planner => pages::planner::draw(ui, st, body),
        _ => {
            // El notch cerrado mide lo que su texto si no cabe en el de
            // siempre (D126, D128): si cambió (otro día, otro formato), el
            // frame siguiente lo sigue. El layout está en la caché.
            let w = ui.c.measure(&activities::closed_label(st), &activities::closed_style(), 10_000.0).0;
            if (w - st.closed_text_w).abs() > 0.5 {
                st.closed_text_w = w;
                ui.request_repaint();
            }
            activities::draw_closed(ui, st, body)
        }
    }
}

/// El contenido actual del notch. Devuelve (repaint, anim, focus, live, fps de lo ambiental)
/// tal como lo pidió el código de dibujo.
fn draw_content(
    c: &mut Canvas,
    input: &mut Input,
    hits: &mut Vec<Hit>,
    st: &mut AppState,
    mode: &Mode,
    lay: Rect,
    now: f64,
) -> (bool, bool, Option<bool>, bool, Option<f64>) {
    let mut ui = Ui::new(c, input, hits, now);
    draw_mode(&mut ui, st, mode, lay);
    (
        ui.repaint_requested(),
        ui.anim_requested(),
        ui.focus_request(),
        ui.live_requested(),
        ui.live_fps(),
    )
}

/// Tamaño de la ventana en píxeles para un cuerpo de hasta `body_w`×`body_h`
/// dp a `scale`, en un monitor de `mon_w` px de ancho: sitio para el rebote
/// del muelle y para las orejas y el margen de clics.
fn surface_size(island: &Island, body_w: f32, body_h: f32, scale: f32, mon_w: i32) -> (i32, i32) {
    let mut w = ((body_w * OVERSHOOT + 2.0 * island.side_room()) * scale).ceil() as i32;
    // Un margen par a ambos lados pone el centro en el centro del monitor.
    if (mon_w - w) % 2 != 0 {
        w += 1;
    }
    let h = ((body_h * OVERSHOOT + island.bottom_room()) * scale).ceil() as i32;
    (w, h)
}

/// El ancho mínimo del planificador: por debajo la columna derecha no cabe (D72).
const PLANNER_MIN_W: f32 = 600.0;

/// El tamaño del planificador (dp) en un área de trabajo de `avail_w`×`avail_h`
/// dp bajo el borde del notch: 760×460, o lo que quepa con las orejas, el
/// margen de clics y el rebote del muelle; como mínimo 600×360 (D64, D72).
fn planner_size(avail_w: f32, avail_h: f32) -> (f32, f32) {
    let w = pages::PLANNER_W.min(avail_w - 2.0 * (MAX_SHOULDER + HIT_MARGIN)).max(PLANNER_MIN_W);
    let h = pages::PLANNER_H.min((avail_h - HIT_MARGIN) / OVERSHOOT).max(360.0);
    (w, h)
}

/// La ventana sigue con el tamaño del planificador mientras está abierto o
/// el contorno aún se mueve al cerrarlo (D62).
fn keep_big_surface(planner_open: bool, settled: bool) -> bool {
    planner_open || !settled
}

/// Dónde coge el ratón la ventana del notch (dp, espacio de ventana).
/// Abierto: todo el lienzo, un margen tolerante alrededor del panel.
/// Cerrado: la propia silueta del notch, orejas incluidas.
fn hit_mask_for(island: &Island, cx: f32, expanded: bool) -> HitMask {
    if expanded {
        return HitMask {
            rect: Some(island.canvas_rect_at(cx)),
            notch: None,
        };
    }
    let body = island.body_rect_at(cx);
    let r = island.current().r;
    HitMask {
        rect: None,
        notch: Some((body, r, shoulder_for(r))),
    }
}

/// Milisegundos de `TIMER_POMODORO` para despertar dentro de `next_wake`
/// segundos: hacia arriba y 5 ms más, para llegar ya pasada la frontera.
/// Si dos vencimientos son el mismo (20 ms de margen) o los dos faltan.
fn same_due(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 0.02,
        _ => false,
    }
}

fn pomodoro_timer_ms(next_wake: Option<f64>) -> Option<u32> {
    next_wake.map(|s| ((s * 1000.0 - 1e-6).ceil().max(0.0) as u32).saturating_add(5))
}

/// Tras cambiar el día, la hora o la repetición de una tarea, un momento de
/// aviso que ya pasó se da por avisado (D70). Siempre verdadero: el cambio
/// ya se hizo.
fn settle(todo: &mut notchi_core::todo::Todo, id: u64, now: &LocalDateTime) -> bool {
    todo.settle_alert(id, now);
    true
}

/// La tecla `vk` para el campo enfocado, con Ctrl y Mayús. Ctrl+V no está:
/// la app lee el portapapeles aparte. Las letras llegan por `WM_CHAR`.
/// Ctrl+V solo lee el portapapeles con un campo de texto enfocado: con el
/// planificador abierto y sin campo, no (D55, D71).
fn wants_paste(vk: VIRTUAL_KEY, ctrl: bool, field_focused: bool) -> bool {
    ctrl && field_focused && vk == VIRTUAL_KEY(0x56)
}

/// Dónde va la ventana de composición del IME: el cursor `caret` (dp de la
/// ventana) en píxeles de su área cliente.
fn ime_point(caret: Rect, scale: f32) -> (i32, i32) {
    ((caret.x * scale).round() as i32, (caret.y * scale).round() as i32)
}

/// Las tarjetas que quedan vigiladas tras un arrastre hacia fuera: solo si
/// se soltó en un destino, y solo las que salieron de verdad. Con Escape o
/// un fallo, ninguna, para que un USB que luego se desconecta deje su
/// tarjeta como "Missing" (6.6) en vez de quitarla (D85).
fn watched_after_drag(dropped: bool, parsed: &[String], items: &[(u64, &str)]) -> Vec<u64> {
    if !dropped {
        return Vec::new();
    }
    items
        .iter()
        .filter(|(_, p)| parsed.iter().any(|q| q == p))
        .map(|(id, _)| *id)
        .collect()
}

/// Si una tarjeta no sale al arrastrar: la que falta, o la que está en un
/// recurso de red en respiro (D85).
fn drag_skips(info: Option<&PathInfo>, blocked: bool) -> bool {
    blocked || info == Some(&PathInfo::Missing)
}

/// Segundos hasta la siguiente comprobación de lo sacado (`RECHECK_S`,
/// contados desde el final del arrastre), o None tras la de 60 s. Un
/// temporizador que llega un poco antes no repite la misma (D85).
fn next_recheck(elapsed: f64) -> Option<f64> {
    notchi_core::shelf::RECHECK_S
        .iter()
        .find(|&&t| t > elapsed + 0.05)
        .map(|t| t - elapsed)
}

/// Si un arrastre que entra abre el notch y si se acepta: nada con el
/// planificador abierto ni con un arrastre del propio Shelf; si no cabe,
/// abre para decirlo sin aceptar (D83).
fn accepts_drop(shelf_on: bool, planner_open: bool, dragging_out: bool, v: notchi_core::shelf::DropVerdict) -> (bool, bool) {
    use notchi_core::shelf::DropVerdict::*;
    // Con el Shelf apagado no hay dónde soltar (spec de ajustes, 5.4).
    if !shelf_on || planner_open || dragging_out {
        return (false, false);
    }
    match v {
        Keep(_) => (true, true),
        Room(_) | Full => (true, false),
        Nothing => (false, false),
    }
}

/// Ctrl y Mayús de una pulsación del ratón (los `MK_*` de `WM_LBUTTONDOWN`):
/// el Shelf los lee sin tomar el teclado (D82).
fn press_mods(wp: usize) -> (bool, bool) {
    use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
    (wp & MK_CONTROL.0 as usize != 0, wp & MK_SHIFT.0 as usize != 0)
}

/// Si soltar sobre el botón `id` cuenta como clic. La segunda pulsación de un
/// doble clic no vuelve a hacer clic, salvo en −10 y +10, que se pulsan
/// seguidos para ir más lejos (D162).
fn press_clicks(double: bool, id: crate::ui::WidgetId) -> bool {
    use crate::ui::wid;
    !double || id == wid("music.back") || id == wid("music.forward")
}

/// Si una pulsación suelta el teclado: con él tomado, todo lo que no sea un
/// campo de texto (sobre otro campo, el foco pasa a ese sin soltarlo).
fn press_releases_focus(text_focus: bool, pressed: Option<CursorKind>) -> bool {
    text_focus && pressed != Some(CursorKind::Text)
}

/// Qué hace un aviso cuando vence `TIMER_PEEK` (D78).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeekExpiry {
    /// No hay aviso que caducar (un `WM_TIMER` reenviado tras abrirse el notch).
    Ignore,
    /// Sigue bajo el puntero: se sostiene y se vuelve a mirar.
    Hold,
    /// Se sostenía y el puntero se fue: quedan `PEEK_LEAVE_S`.
    Grace,
    /// Caduca y sale el siguiente.
    End,
}

fn peek_expiry(peek: bool, expanded: bool, cursor_on_peek: bool, held: bool) -> PeekExpiry {
    match (peek && !expanded, cursor_on_peek, held) {
        (false, _, _) => PeekExpiry::Ignore,
        (true, true, _) => PeekExpiry::Hold,
        (true, false, true) => PeekExpiry::Grace,
        (true, false, false) => PeekExpiry::End,
    }
}

/// Si `p` es un movimiento del puntero y no el `WM_MOUSEMOVE` que Windows
/// reenvía en el mismo punto (`still_at`) cuando la ventana cambia bajo él
/// (D78).
fn is_real_move(p: Point, still_at: Option<Point>) -> bool {
    still_at.is_none_or(|q| (q.x - p.x).abs() >= 0.5 || (q.y - p.y).abs() >= 0.5)
}

/// Si un puntero que llega a la ventana cuenta como entrar en el notch. Con
/// el notch cerrado y sin aviso, solo sobre su forma final: lo que queda de un
/// aviso que se encoge no cuenta (si no, el notch se abriría bajo un puntero
/// quieto tras Drink). Volver en menos de `REOPEN_S` a un notch que se cierra
/// sí cuenta (D78).
fn counts_as_entering(expanded: bool, peek: bool, since_left: f64, in_target: bool) -> bool {
    expanded || peek || since_left < REOPEN_S || in_target
}

/// Guarda `v` y dice si es noticia: el primer valor de una fuente no lo es
/// (es el de arrancar); los siguientes, sí (D98). El hilo de teclas solo
/// manda pulsaciones de Bloq Mayús y cambios de distribución dentro de una
/// misma ventana (`LayoutWatch`).
fn changed_after_first<T>(slot: &mut Option<T>, v: T) -> bool {
    slot.replace(v).is_some()
}

/// Si un cambio de brillo saca el HUD: no en los `BRIGHTNESS_QUIET_S`
/// siguientes a un cambio de cargador o a volver de suspensión, cuando lo
/// cambia Windows y no el usuario (D97).
fn brightness_news(now: f64, charger_changed_at: Option<f64>, resumed_at: Option<f64>) -> bool {
    !quiet(now, charger_changed_at, BRIGHTNESS_QUIET_S) && !quiet(now, resumed_at, BRIGHTNESS_QUIET_S)
}

/// Si un cambio de Bluetooth es noticia: solo unos auriculares (audio) que se
/// conectan, y no en la calma tras volver de suspensión (D96).
fn headphones_news(connected: bool, audio: bool, quiet: bool) -> bool {
    connected && audio && !quiet
}

/// El aviso de una noticia de la red: sin nombre al perderse; al volver, la
/// Wi-Fi (o "Ethernet", que pone el dibujo) (D95).
fn net_peek(news: NetNews, wifi: Option<String>) -> PeekKind {
    match news {
        NetNews::Lost => PeekKind::Network { online: false, name: None },
        NetNews::Back => PeekKind::Network { online: true, name: wifi },
    }
}

/// Cuánto esperar al vistazo `n` (desde 0) a la pantalla completa tras
/// esconderse: a 1, 3 y 6 s, y después nada (D93).
fn fullscreen_recheck_ms(n: u32) -> Option<u32> {
    [1000, 2000, 3000].get(n as usize).copied()
}

/// Si el reloj de frames sigue: con movimiento, o con frames ambientales
/// (el ecualizador) salvo escondido por una pantalla completa (D93).
fn clock_active(moving: bool, ambient: bool, fullscreen: bool) -> bool {
    moving || (ambient && !fullscreen)
}

/// Abierto o a pantalla completa: los recordatorios esperan y lo demás se
/// pierde (D88, D93).
fn blocked_by(expanded: bool, fullscreen: bool) -> bool {
    expanded || fullscreen
}

/// Qué hacer cuando termina una fase del Pomodoro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PomodoroAction {
    /// Sonar y abrirse 3 s (D47).
    Alert,
    /// A pantalla completa: ni suena ni se abre hasta salir (D93).
    Defer,
}

fn pomodoro_on_phase_end(fullscreen: bool) -> PomodoroAction {
    if fullscreen {
        PomodoroAction::Defer
    } else {
        PomodoroAction::Alert
    }
}

/// Cuánto dura un aviso: 20 s un recordatorio (D52), 2,5 s uno del sistema.
fn peek_secs(kind: &PeekKind) -> f64 {
    if is_reminder(kind) {
        PEEK_S
    } else {
        SYSTEM_PEEK_S
    }
}

/// Cómo se anota un aviso del sistema en el log: sin nombres de aparatos
/// ni de redes.
fn system_log_name(kind: &PeekKind) -> &'static str {
    match kind {
        PeekKind::Charger { charging: true, .. } => "charger on",
        PeekKind::Charger { charging: false, .. } => "charger off",
        PeekKind::Headphones { .. } => "headphones",
        PeekKind::LowBattery { .. } => "low battery",
        PeekKind::Network { online: false, .. } => "network lost",
        PeekKind::Network { online: true, .. } => "network back",
        PeekKind::Water => "water",
        PeekKind::Task(_) => "task",
        PeekKind::AskAutostart => "autostart question",
    }
}

/// Si el aviso es un recordatorio (agua o "Time's up"), con botones y cola.
fn is_reminder(kind: &PeekKind) -> bool {
    matches!(kind, PeekKind::Water | PeekKind::Task(_) | PeekKind::AskAutostart)
}

/// La página que abre un clic en un aviso fuera de sus botones.
fn peek_page(kind: &PeekKind) -> Option<PageKind> {
    match kind {
        PeekKind::Water => Some(PageKind::Water),
        PeekKind::Task(_) => Some(PageKind::Todo),
        _ => None,
    }
}

/// Lo que el notch debe mostrar: abierto gana a un aviso; cerrado, el aviso
/// si hay uno.
#[allow(clippy::too_many_arguments)]
fn target_mode_for(
    expanded: bool,
    planner: bool,
    page: PageKind,
    lyrics_mode: bool,
    has_media: bool,
    peek: Option<&PeekKind>,
    hud: Option<&HudKind>,
    rest: bool,
) -> Mode {
    match (expanded, peek, hud) {
        (true, _, _) if planner => Mode::Planner,
        (true, _, _) => open_mode(page, lyrics_mode, has_media),
        (false, Some(k), _) => Mode::Peek(k.clone()),
        (false, None, Some(h)) => Mode::Hud(h.clone()),
        (false, None, None) if rest => Mode::Rest,
        (false, None, None) => Mode::Closed,
    }
}

/// Por qué se sale del reposo (D101).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RestExit {
    /// El ratón o el teclado: la mascota saluda.
    Input,
    Open,
    Music,
    Setting,
    Fullscreen,
}

impl RestExit {
    fn label(self) -> &'static str {
        match self {
            RestExit::Input => "input",
            RestExit::Open => "open",
            RestExit::Music => "music",
            RestExit::Setting => "setting",
            RestExit::Fullscreen => "fullscreen",
        }
    }
}

/// Lo que obliga a salir del reposo, si algo lo hace (D101).
fn rest_exit_for(music_playing: bool, expanded: bool, fullscreen: bool, setting_off: bool) -> Option<RestExit> {
    if setting_off {
        Some(RestExit::Setting)
    } else if fullscreen {
        Some(RestExit::Fullscreen)
    } else if expanded {
        Some(RestExit::Open)
    } else if music_playing {
        Some(RestExit::Music)
    } else {
        None
    }
}

/// Segundos desde la última entrada de ratón o teclado (`GetLastInputInfo`).
fn idle_seconds() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0.0;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    now.wrapping_sub(info.dwTime) as f64 / 1000.0
}

/// Apunta (o quita) Raw Input de ratón y teclado en `hwnd` con
/// `RIDEV_INPUTSINK`, para saber del primer movimiento o tecla en reposo.
/// Devuelve si lo consiguió.
fn raw_input_sink(hwnd: HWND, on: bool) -> bool {
    let (flags, target) = if on {
        (RIDEV_INPUTSINK, hwnd)
    } else {
        (RIDEV_REMOVE, HWND::default())
    };
    let dev = |usage: u16| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: target,
    };
    let devices = [dev(2), dev(6)];
    match unsafe { RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => true,
        Err(e) => {
            pwarn!("rest: raw input {} failed ({e})", if on { "register" } else { "remove" });
            false
        }
    }
}

/// El ritmo de los frames en vivo sin movimiento: 30 fps abierto (la barra
/// de progreso), [`MASCOT_FPS`] con la mascota (un parpadeo de 150 ms; son
/// ráfagas cortas) y el del ecualizador cerrado (D39, D101).
fn ambient_fps(expanded: bool, resting: bool, hz: f64) -> f64 {
    if expanded {
        30.0
    } else if resting {
        hz.min(MASCOT_FPS)
    } else {
        equalizer::FPS
    }
}

/// Si hubo entrada durante el reposo que Raw Input no trajo: la última es
/// de después de entrar (con medio segundo de margen) (D101).
fn missed_input(idle_s: f64, rested_for: f64) -> bool {
    idle_s + 0.5 < rested_for
}

/// De qué tipo es un HUD (para fundir dos del mismo tipo en uno).
fn hud_tag(k: &HudKind) -> HudTag {
    match k {
        HudKind::Volume { .. } => HudTag::Volume,
        HudKind::Brightness(_) => HudTag::Brightness,
        HudKind::CapsLock(_) => HudTag::CapsLock,
        HudKind::Language { .. } => HudTag::Language,
    }
}

/// Si un HUD está encendido en los ajustes (D105).
fn hud_allowed(k: &HudKind, s: &Settings) -> bool {
    match k {
        HudKind::Volume { .. } => s.huds.volume,
        HudKind::Brightness(_) => s.huds.brightness,
        HudKind::CapsLock(_) => s.huds.caps_lock,
        HudKind::Language { .. } => s.huds.language,
    }
}

/// Si un aviso está encendido en los ajustes: los del sistema por su
/// interruptor; los recordatorios, por su página y su opción (D105).
fn system_peek_allowed(k: &PeekKind, s: &Settings) -> bool {
    match k {
        PeekKind::Charger { .. } => s.notices.charger,
        PeekKind::Headphones { .. } => s.notices.headphones,
        PeekKind::LowBattery { .. } => s.devices.enabled && s.devices.low_alert,
        PeekKind::Network { .. } => s.notices.network,
        PeekKind::Water => s.pages.water && s.water.reminders,
        PeekKind::Task(_) => s.pages.todo && s.todo.alerts,
        PeekKind::AskAutostart => true,
    }
}

/// Los ajustes que enseña la ventana: los de la app, con "Start with
/// Windows" como está de verdad en la clave Run (`autostart`, si ya se leyó).
fn shown_settings(s: &Settings, autostart: Option<bool>) -> Settings {
    let mut shown = s.clone();
    if let Some(on) = autostart {
        shown.autostart = on;
    }
    shown
}

/// Lo que cambia al pasar de unos ajustes a otros (D105).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Effects {
    /// La página actual se apagó: el notch pasa a esta.
    page_moves_to: Option<PageKind>,
    monitor_changed: bool,
    scale_changed: bool,
    /// Se apagó el Pomodoro: la cuenta se para.
    pomodoro_stop: bool,
    /// To-do o sus avisos se apagaron: los "Time's up" en cola se van.
    task_alerts_off: bool,
    /// Los medios dejan de hacer falta: la sesión de música se olvida.
    media_off: bool,
}

fn settings_effects(old: &Settings, new: &Settings, page: PageKind) -> Effects {
    let next = pages::next_enabled_page(page, &new.pages);
    Effects {
        page_moves_to: (next != page).then_some(next),
        monitor_changed: old.monitor != new.monitor,
        scale_changed: old.scale != new.scale,
        pomodoro_stop: old.pages.pomodoro && !new.pages.pomodoro,
        task_alerts_off: (old.pages.todo && old.todo.alerts) && !(new.pages.todo && new.todo.alerts),
        media_off: needs(old).media && !needs(new).media,
    }
}

/// Los campos de primer nivel que cambiaron, para el log (sin valores).
fn changed_fields(old: &Settings, new: &Settings) -> Vec<String> {
    let (a, b) = (
        serde_json::to_value(old).unwrap_or_default(),
        serde_json::to_value(new).unwrap_or_default(),
    );
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// Mezcla `patch` sobre `base`: los objetos se mezclan campo a campo, lo
/// demás se sustituye.
fn merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                merge_json(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, p) => *b = p,
    }
}

/// Cómo se anota un HUD en el log (`hud: …`).
fn hud_log(k: &HudKind) -> String {
    match k {
        HudKind::Volume { muted: true, .. } => "volume mute".to_string(),
        HudKind::Volume { level, .. } => format!("volume {level}"),
        HudKind::Brightness(n) => format!("brightness {n}"),
        HudKind::CapsLock(on) => format!("caps {}", if *on { "on" } else { "off" }),
        HudKind::Language { short, .. } => format!("language {short}"),
    }
}

/// El modo abierto para `page`: Letras (520 dp) solo en Música, con el
/// modo activado y una sesión de música; si no, la página a 420 dp.
/// Si un clic derecho sobre el notch hace lo suyo (minimalista u otra
/// pantalla): no mientras se escribe en un campo ni con el planificador
/// abierto, donde un clic de más cerraría lo que se está haciendo.
fn right_click_acts(text_focus: bool, planner_open: bool) -> bool {
    !text_focus && !planner_open
}

/// La página desde la que la rueda cambia de página: una página abierta o,
/// con la letra desplegada, Música. Ninguna con el notch cerrado, un aviso,
/// un HUD o el planificador.
fn wheel_page(m: &Mode) -> Option<PageKind> {
    match m {
        Mode::Open(p) => Some(*p),
        Mode::Lyrics => Some(PageKind::Music),
        _ => None,
    }
}

/// Si un frame con movimiento despierta la GPU soltada (O11): solo abierto,
/// con el puntero encima (que la precalienta antes de abrir, D25) o con el
/// planificador; lo que anuncia el sistema en el notch cerrado, no.
fn gpu_wanted_for_motion(expanded: bool, hovering: bool, planner: bool) -> bool {
    expanded || hovering || planner
}

/// Huella FNV-1a de 64 bits: para saber si unos bytes ya se guardaron (O16).
fn fnv64(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

fn open_mode(page: PageKind, lyrics_mode: bool, has_media: bool) -> Mode {
    if page == PageKind::Music && lyrics_mode && has_media {
        Mode::Lyrics
    } else {
        Mode::Open(page)
    }
}

/// El dispositivo GPU puede soltarse: el notch está cerrado (o en reposo) y
/// nada anima (`parked`). Abierto, o animando, el GPU se queda; con el
/// cristal en marcha también, porque sin GPU no hay cristal (D113).
/// Si el Pomodoro arranca solo con la app: con su página encendida (D126).
fn launch_starts_pomodoro(s: &Settings) -> bool {
    s.pages.pomodoro && s.pomodoro.start_on_launch
}

/// El reposo largo: la mascota dormida y quieta (sin más cambios que
/// esperar). El cristal se congela y la GPU puede soltarse (O23).
fn deep_rest(m: Option<&Mascot>, now: f64) -> bool {
    m.is_some_and(|m| m.next_change(now).is_none())
}

/// La tinta oscura (D133): el último cristal era claro y lo que se ve es
/// cristal, vivo o el congelado (también al despertar, hasta que llega el
/// primer cristal vivo). Si no, el ahumado con la tinta blanca.
fn ink_is_dark(last_dark: bool, glass_ready: bool, frozen_shown: bool) -> bool {
    last_dark && (glass_ready || frozen_shown)
}

/// El cristal se congela: en el reposo largo, si el usuario lo deja (D134).
fn glass_frozen(prefs: &GlassPrefs, m: Option<&Mascot>, now: f64) -> bool {
    prefs.freeze_in_rest && deep_rest(m, now)
}

fn gpu_idle_due(mode: &Mode, parked: bool, glass: bool) -> bool {
    parked && !glass && matches!(mode, Mode::Closed | Mode::Rest)
}

/// Las capturas de prueba del cristal (D113): solo con `STABAR_SIMULATE=1`
/// y `STABAR_GLASS_CAPTURE=1` el notch vuelve a las capturas tras la
/// primera copia de la pantalla.
fn glass_capture_test(simulate: Option<&str>, capture: Option<&str>) -> bool {
    simulate == Some("1") && capture == Some("1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::{HIT_MARGIN, MAX_SHOULDER};
    use crate::state::HudKind;
    use notchi_core::activity::HudTag;
    use notchi_core::sysnews::NetNews;

    const CX: f32 = 336.6;

    #[test]
    fn only_a_finished_drop_watches_what_went_out() {
        let items = [(1, r"C:\a.txt"), (2, r"E:\b.jpg"), (3, r"C:\c.txt")];
        let parsed = vec![r"C:\a.txt".to_string(), r"C:\c.txt".to_string()];
        // Soltado: solo lo que salió de verdad (E:\b.jpg no se pudo leer).
        assert_eq!(watched_after_drag(true, &parsed, &items), vec![1, 3]);
        // Cancelado con Escape o fallido: nada.
        assert!(watched_after_drag(false, &parsed, &items).is_empty());
        assert!(watched_after_drag(true, &[], &items).is_empty());
    }

    #[test]
    fn drag_skips_missing_and_dead_shares() {
        assert!(drag_skips(Some(&PathInfo::Missing), false));
        assert!(drag_skips(Some(&PathInfo::File(3)), true));
        assert!(drag_skips(None, true));
        assert!(!drag_skips(None, false));
        assert!(!drag_skips(Some(&PathInfo::Folder), false));
    }

    #[test]
    fn next_recheck_stops_after_a_minute() {
        assert_eq!(next_recheck(0.0), Some(1.0));
        assert_eq!(next_recheck(1.0), Some(4.0));
        assert_eq!(next_recheck(30.0), Some(30.0));
        assert_eq!(next_recheck(60.0), None);
        // Un temporizador que llega un poco antes no repite la misma comprobación.
        assert!(next_recheck(0.99).is_some_and(|s| s > 3.9));
    }

    #[test]
    fn accepts_drop_refuses_with_the_planner_open() {
        use notchi_core::shelf::DropVerdict::*;
        assert_eq!(accepts_drop(true, true, false, Keep(1)), (false, false));
        assert_eq!(accepts_drop(true, false, true, Keep(1)), (false, false));
        assert_eq!(accepts_drop(true, false, false, Full), (true, false));
        assert_eq!(accepts_drop(true, false, false, Room(2)), (true, false));
        assert_eq!(accepts_drop(true, false, false, Keep(3)), (true, true));
        assert_eq!(accepts_drop(true, false, false, Nothing), (false, false));
    }

    #[test]
    fn open_wins_over_peek() {
        let peek = PeekKind::Water;
        assert_eq!(
            target_mode_for(true, false, PageKind::Water, false, false, Some(&peek), None, false),
            Mode::Open(PageKind::Water)
        );
    }

    #[test]
    fn planner_wins_when_open() {
        let peek = PeekKind::Water;
        assert_eq!(
            target_mode_for(true, true, PageKind::Todo, false, false, None, None, false),
            Mode::Planner
        );
        assert_eq!(
            target_mode_for(true, true, PageKind::Todo, false, false, Some(&peek), None, false),
            Mode::Planner
        );
        assert_eq!(
            target_mode_for(true, false, PageKind::Todo, false, false, None, None, false),
            Mode::Open(PageKind::Todo)
        );
    }

    #[test]
    fn planner_size_fits_the_work_area() {
        let near = |(w, h): (f32, f32), (ew, eh): (f32, f32)| (w - ew).abs() < 0.1 && (h - eh).abs() < 0.1;
        assert_eq!(planner_size(1920.0, 1040.0), (760.0, 460.0));
        assert!(near(planner_size(910.0, 480.0), (760.0, 445.7)), "{:?}", planner_size(910.0, 480.0));
        assert!(near(planner_size(700.0, 400.0), (632.0, 369.5)), "{:?}", planner_size(700.0, 400.0));
        assert_eq!(planner_size(400.0, 200.0), (600.0, 360.0));
    }

    #[test]
    fn keep_big_surface_until_the_outline_settles() {
        assert!(keep_big_surface(true, true));
        assert!(keep_big_surface(true, false));
        assert!(keep_big_surface(false, false));
        assert!(!keep_big_surface(false, true));
    }

    #[test]
    fn peek_shows_while_closed() {
        let peek = PeekKind::Water;
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, Some(&peek), None, false),
            Mode::Peek(PeekKind::Water)
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, false),
            Mode::Closed
        );
        let task = PeekKind::Task(3);
        assert_eq!(
            target_mode_for(false, false, PageKind::Todo, false, false, Some(&task), None, false),
            Mode::Peek(PeekKind::Task(3))
        );
    }

    #[test]
    fn a_stale_peek_timer_does_nothing() {
        // Un TIMER_PEEK reenviado tras abrirse el notch (o ya sin aviso) no
        // toca el puntero ni el notch (D78).
        assert_eq!(peek_expiry(false, false, true, true), PeekExpiry::Ignore);
        assert_eq!(peek_expiry(false, true, true, false), PeekExpiry::Ignore);
        assert_eq!(peek_expiry(false, false, false, false), PeekExpiry::Ignore);
    }

    #[test]
    fn a_peek_under_the_pointer_holds_and_one_away_ends() {
        assert_eq!(peek_expiry(true, false, true, false), PeekExpiry::Hold);
        assert_eq!(peek_expiry(true, false, true, true), PeekExpiry::Hold);
        assert_eq!(peek_expiry(true, false, false, false), PeekExpiry::End);
    }

    #[test]
    fn a_held_peek_gets_its_grace_when_the_pointer_leaves() {
        // Se sostenía y el puntero se fue: quedan PEEK_LEAVE_S antes de
        // caducar (D78).
        assert_eq!(peek_expiry(true, false, false, true), PeekExpiry::Grace);
    }

    #[test]
    fn a_mouse_move_resent_at_the_same_spot_is_not_a_move() {
        // Al terminar un aviso, Windows reenvía un WM_MOUSEMOVE donde ya
        // estaba el puntero: no es un movimiento y no abre el notch (D78).
        let at = Point::new(404.0, 25.0);
        assert!(!is_real_move(at, Some(at)));
        assert!(is_real_move(Point::new(396.0, 15.0), Some(at)));
        assert!(is_real_move(at, None));
    }

    #[test]
    fn a_pointer_over_what_a_closing_peek_leaves_does_not_enter() {
        // Cerrado, sin aviso y fuera de la forma final del notch: es lo que
        // queda de un aviso que se encoge (D78).
        assert!(!counts_as_entering(false, false, 10.0, false));
        assert!(counts_as_entering(false, false, 10.0, true));
        // Volver en menos de REOPEN_S a un notch que se cierra sí cuenta.
        assert!(counts_as_entering(false, false, 0.1, false));
        assert!(counts_as_entering(false, true, 10.0, false));
        assert!(counts_as_entering(true, false, 10.0, false));
    }

    #[test]
    fn peek_page_opens_the_right_page() {
        assert_eq!(peek_page(&PeekKind::Water), Some(PageKind::Water));
        assert_eq!(peek_page(&PeekKind::Task(3)), Some(PageKind::Todo));
        let net = PeekKind::Network { online: true, name: None };
        assert_eq!(peek_page(&net), None);
        let charger = PeekKind::Charger {
            charging: true,
            percent: None,
        };
        assert_eq!(peek_page(&charger), None);
    }

    #[test]
    fn hud_shows_while_closed() {
        let hud = HudKind::Volume { level: 45, muted: false };
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, Some(&hud), false),
            Mode::Hud(hud.clone())
        );
        assert_eq!(
            target_mode_for(true, false, PageKind::Music, false, false, None, Some(&hud), false),
            Mode::Open(PageKind::Music)
        );
        assert_eq!(hud_tag(&hud), HudTag::Volume);
    }

    #[test]
    fn a_held_volume_key_is_one_hud() {
        // Cada evento de una tecla mantenida llega con el HUD a la vista.
        let showing = Showing::Hud(HudTag::Volume);
        for _ in 0..30 {
            assert_eq!(arrive(false, showing, Incoming::Hud(HudTag::Volume)), Verdict::Restart);
        }
    }

    #[test]
    fn a_hud_counts_as_closed_for_the_pointer() {
        // Con un HUD y sin aviso, el puntero entra en el notch como en el
        // cerrado: sobre la forma final sí, fuera de ella no (D92).
        assert!(counts_as_entering(false, false, 10.0, true));
        assert!(!counts_as_entering(false, false, 10.0, false));
    }

    #[test]
    fn fullscreen_blocks_like_an_open_notch() {
        assert!(blocked_by(true, false) && blocked_by(false, true) && !blocked_by(false, false));
        // A pantalla completa, un recordatorio espera y lo demás se pierde (D93).
        let blocked = blocked_by(false, true);
        assert_eq!(arrive(blocked, Showing::Nothing, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(blocked, Showing::Nothing, Incoming::System), Verdict::Drop);
        assert_eq!(arrive(blocked, Showing::Nothing, Incoming::Hud(HudTag::CapsLock)), Verdict::Drop);
    }

    #[test]
    fn pomodoro_waits_out_the_fullscreen() {
        assert_eq!(pomodoro_on_phase_end(false), PomodoroAction::Alert);
        assert_eq!(pomodoro_on_phase_end(true), PomodoroAction::Defer);
    }

    #[test]
    fn network_news_becomes_the_right_peek() {
        assert_eq!(
            net_peek(NetNews::Lost, Some("TestNet".into())),
            PeekKind::Network { online: false, name: None }
        );
        assert_eq!(
            net_peek(NetNews::Back, Some("TestNet".into())),
            PeekKind::Network {
                online: true,
                name: Some("TestNet".into())
            }
        );
        assert_eq!(net_peek(NetNews::Back, None), PeekKind::Network { online: true, name: None });
    }

    #[test]
    fn only_connected_audio_is_news() {
        assert!(headphones_news(true, true, false));
        assert!(!headphones_news(false, true, false), "desconectarse no avisa");
        assert!(!headphones_news(true, false, false), "un ratón o un teclado no avisan");
        assert!(!headphones_news(true, true, true), "en la calma tras suspensión no avisa");
    }

    #[test]
    fn brightness_is_quiet_after_charger_or_resume() {
        assert!(!brightness_news(104.9, Some(100.0), None), "a 4,9 s del cargador");
        assert!(brightness_news(105.0, Some(100.0), None));
        assert!(!brightness_news(102.0, None, Some(100.0)), "a 2 s de volver de suspensión");
        assert!(brightness_news(50.0, None, None));
    }

    #[test]
    fn caps_and_language_become_huds() {
        // El primer valor de una fuente se guarda sin avisar; los demás sí.
        let mut caps = None;
        assert!(!changed_after_first(&mut caps, false));
        assert!(changed_after_first(&mut caps, true));
        assert!(changed_after_first(&mut caps, true), "Bloq Mayús pulsado avisa aunque ya estuviera");
        let mut lang = None;
        assert!(!changed_after_first(&mut lang, ("SPA".to_string(), "Spanish".to_string())));
        assert!(changed_after_first(&mut lang, ("ENG".to_string(), "US".to_string())));
    }

    #[test]
    fn fullscreen_is_looked_at_again_three_times() {
        // El estado del shell (`SHQueryUserNotificationState`) cambia sin
        // avisar: se vuelve a mirar a 1, 3 y 6 s de esconderse, y nada más.
        assert_eq!(fullscreen_recheck_ms(0), Some(1000));
        assert_eq!(fullscreen_recheck_ms(1), Some(2000));
        assert_eq!(fullscreen_recheck_ms(2), Some(3000));
        assert_eq!(fullscreen_recheck_ms(3), None);
    }

    #[test]
    fn nothing_ambient_draws_while_hidden_by_a_fullscreen() {
        // El ecualizador pide frames ambientales; escondido no se dibujan.
        assert!(clock_active(false, true, false));
        assert!(!clock_active(false, true, true));
        assert!(clock_active(true, false, true), "una animación de verdad termina");
        assert!(!clock_active(false, false, false));
    }

    #[test]
    fn rest_shows_only_when_closed_and_free() {
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, true),
            Mode::Rest
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, false),
            Mode::Closed
        );
        assert_eq!(
            target_mode_for(true, false, PageKind::Music, false, false, None, None, true),
            Mode::Open(PageKind::Music)
        );
    }

    #[test]
    fn a_peek_in_rest_returns_to_rest() {
        let peek = PeekKind::Water;
        let hud = HudKind::CapsLock(true);
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, Some(&peek), None, true),
            Mode::Peek(peek.clone())
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, Some(&hud), true),
            Mode::Hud(hud.clone())
        );
        assert_eq!(
            target_mode_for(false, false, PageKind::Music, false, false, None, None, true),
            Mode::Rest
        );
    }

    #[test]
    fn the_pomodoro_starts_at_launch_only_if_asked_and_its_page_is_on() {
        let mut s = Settings::default();
        assert!(!launch_starts_pomodoro(&s), "de serie, no");
        s.pomodoro.start_on_launch = true;
        assert!(launch_starts_pomodoro(&s));
        s.pages.pomodoro = false;
        assert!(!launch_starts_pomodoro(&s), "sin la página no hay Pomodoro");
    }

    #[test]
    fn the_mascot_blinks_at_thirty_fps() {
        // Un parpadeo de 150 ms a 8 fps (el ritmo del ecualizador) no se ve;
        // a 30 son 4-5 frames, y por software cuesta la mitad que a 60 (O47).
        assert_eq!(ambient_fps(false, true, 60.0), MASCOT_FPS);
        assert_eq!(ambient_fps(false, true, 144.0), MASCOT_FPS);
        assert_eq!(ambient_fps(false, true, 24.0), 24.0);
        assert_eq!(ambient_fps(false, false, 60.0), equalizer::FPS);
        assert_eq!(ambient_fps(true, false, 60.0), 30.0);
    }

    #[test]
    fn input_during_rest_is_noticed_even_without_raw_input() {
        // 30 s de reposo y la última entrada hace 5 s: hubo entrada que Raw
        // Input no trajo (una ventana elevada delante).
        assert!(missed_input(5.0, 30.0));
        assert!(!missed_input(30.5, 30.0), "sin entrada desde que empezó");
        assert!(!missed_input(29.5, 30.0), "medio segundo de margen");
    }

    #[test]
    fn music_ends_rest() {
        assert_eq!(rest_exit_for(true, false, false, false), Some(RestExit::Music));
        assert_eq!(rest_exit_for(false, true, false, false), Some(RestExit::Open));
        assert_eq!(rest_exit_for(false, false, true, false), Some(RestExit::Fullscreen));
        assert_eq!(rest_exit_for(false, false, false, true), Some(RestExit::Setting));
        assert_eq!(rest_exit_for(false, false, false, false), None);
    }

    #[test]
    fn system_peeks_last_two_and_a_half_seconds() {
        let charger = PeekKind::Charger {
            charging: true,
            percent: Some(64),
        };
        assert_eq!(peek_secs(&charger), 2.5);
        assert_eq!(peek_secs(&PeekKind::Water), 20.0);
        assert_eq!(peek_secs(&PeekKind::Task(1)), 20.0);
        assert!(is_reminder(&PeekKind::Water) && is_reminder(&PeekKind::Task(1)));
        // La pregunta de arranque (D148) espera como un recordatorio y no
        // se apaga con ningún ajuste: solo se contesta.
        assert!(is_reminder(&PeekKind::AskAutostart));
        assert_eq!(peek_secs(&PeekKind::AskAutostart), 20.0);
        assert!(system_peek_allowed(&PeekKind::AskAutostart, &Settings::default()));
        assert_eq!(peek_page(&PeekKind::AskAutostart), None);
        assert!(!is_reminder(&charger));
    }

    #[test]
    fn the_pomodoro_timer_is_rearmed_only_when_its_due_time_moves() {
        assert!(same_due(None, None));
        assert!(same_due(Some(100.0), Some(100.01)));
        assert!(!same_due(Some(100.0), Some(101.0)));
        assert!(!same_due(Some(100.0), None));
    }

    #[test]
    fn pomodoro_timer_ms_rounds_up_past_the_boundary() {
        assert_eq!(pomodoro_timer_ms(None), None);
        assert_eq!(pomodoro_timer_ms(Some(0.2)), Some(205));
        assert_eq!(pomodoro_timer_ms(Some(1500.0)), Some(1_500_005));
    }

    #[test]
    fn right_click_acts_unless_busy() {
        assert!(right_click_acts(false, false));
        assert!(!right_click_acts(true, false));
        assert!(!right_click_acts(false, true));
    }

    #[test]
    fn the_wheel_changes_page_from_the_lyrics_too() {
        assert_eq!(wheel_page(&Mode::Open(PageKind::Water)), Some(PageKind::Water));
        assert_eq!(wheel_page(&Mode::Lyrics), Some(PageKind::Music));
        assert_eq!(wheel_page(&Mode::Closed), None);
        assert_eq!(wheel_page(&Mode::Planner), None);
    }

    #[test]
    fn system_news_on_the_closed_notch_do_not_wake_the_gpu() {
        assert!(
            !gpu_wanted_for_motion(false, false, false),
            "un HUD o un aviso con el notch cerrado"
        );
        assert!(gpu_wanted_for_motion(false, true, false), "el puntero encima la precalienta");
        assert!(gpu_wanted_for_motion(true, false, false));
        assert!(gpu_wanted_for_motion(false, false, true));
    }

    #[test]
    fn identical_saves_share_their_fingerprint() {
        assert_eq!(fnv64(b"{\"version\":5}"), fnv64(b"{\"version\":5}"));
        assert_ne!(fnv64(b"{\"version\":5}"), fnv64(b"{\"version\":6}"));
    }

    #[test]
    fn lyrics_mode_widens_only_with_music() {
        assert_eq!(open_mode(PageKind::Music, true, true), Mode::Lyrics);
        assert_eq!(open_mode(PageKind::Music, true, false), Mode::Open(PageKind::Music));
        assert_eq!(open_mode(PageKind::Music, false, true), Mode::Open(PageKind::Music));
        assert_eq!(open_mode(PageKind::Water, true, true), Mode::Open(PageKind::Water));
    }

    #[test]
    fn glass_capture_tests_need_both_switches() {
        assert!(glass_capture_test(Some("1"), Some("1")));
        assert!(!glass_capture_test(None, Some("1")), "sin STABAR_SIMULATE no se lee");
        assert!(!glass_capture_test(Some("1"), None));
        assert!(!glass_capture_test(Some("1"), Some("0")));
    }

    #[test]
    fn waking_over_frozen_light_glass_keeps_dark_ink() {
        // Al despertar, hasta que llega el primer cristal vivo se sigue viendo
        // el congelado (claro): la tinta sigue oscura.
        assert!(ink_is_dark(true, false, true));
        // Sin cristal ni congelado a la vista: el ahumado, con tinta blanca.
        assert!(!ink_is_dark(true, false, false));
        assert!(ink_is_dark(true, true, false));
        assert!(!ink_is_dark(false, true, true));
    }

    #[test]
    fn glass_live_respects_freeze_pref() {
        use notchi_core::glass_prefs::GlassPrefs;
        let m = Mascot::new(0.0, 7, 60.0);
        let mut p = GlassPrefs::defaults(notchi_core::settings::Style::Liquid);
        assert!(glass_frozen(&p, Some(&m), 120.0), "dormida: congelado, como siempre");
        assert!(!glass_frozen(&p, Some(&m), 5.0), "despierta: vivo");
        p.freeze_in_rest = false;
        assert!(!glass_frozen(&p, Some(&m), 120.0), "sin congelar: vivo aunque duerma");
    }

    #[test]
    fn gpu_idle_timer_arms_only_when_closed_and_parked() {
        assert!(gpu_idle_due(&Mode::Closed, true, false));
        // Con la mascota dormida el cristal no retiene la GPU (O23).
        let m = Mascot::new(0.0, 7, 60.0);
        assert!(!deep_rest(Some(&m), 5.0), "despierta, parpadea");
        assert!(deep_rest(Some(&m), 120.0), "dormida y quieta");
        let mut greeting = m.clone();
        greeting.greet(120.0);
        assert!(!deep_rest(Some(&greeting), 120.1), "saludando vuelve el cristal vivo");
        assert!(!deep_rest(None, 120.0));
        assert!(gpu_idle_due(&Mode::Rest, true, false));
        assert!(!gpu_idle_due(&Mode::Open(PageKind::Music), true, false));
        assert!(!gpu_idle_due(&Mode::Closed, false, false));
        // Con el cristal en marcha la GPU se queda (D113).
        assert!(!gpu_idle_due(&Mode::Closed, true, true));
    }

    #[test]
    fn geometry_follows_the_spec() {
        let st = AppState::new(Settings::default(), Store::default());
        assert_eq!(geom_for_mode(&Mode::Closed, &st, false), Geom::new(150.0, 30.0, 14.0));
        assert_eq!(geom_for_mode(&Mode::Planner, &st, false), Geom::new(760.0, 460.0, 32.0));
        assert_eq!(
            geom_for_mode(&Mode::Open(PageKind::Music), &st, false),
            Geom::new(420.0, 140.0, 32.0)
        );
        assert_eq!(geom_for_mode(&Mode::Lyrics, &st, false), Geom::new(520.0, 140.0, 32.0));
        assert_eq!(
            geom_for_mode(&Mode::Hud(HudKind::CapsLock(true)), &st, false),
            Geom::new(220.0, 36.0, 16.0)
        );
        let charger = PeekKind::Charger {
            charging: true,
            percent: None,
        };
        assert_eq!(geom_for_mode(&Mode::Peek(charger), &st, false), Geom::new(310.0, 60.0, 19.0));
        assert_eq!(geom_for_mode(&Mode::Closed, &st, true), Geom::new(162.0, 34.0, 16.0));
        let mut minimal = AppState::new(Settings::default(), Store::default());
        minimal.settings.minimal = true;
        assert_eq!(geom_for_mode(&Mode::Closed, &minimal, true), Geom::new(150.0, 6.0, 3.0));
    }

    #[test]
    fn closed_mask_is_the_notch_and_open_mask_the_canvas() {
        let mut i = Island::new(Geom::new(150.0, 30.0, 14.0));
        i.snap(Geom::new(150.0, 30.0, 14.0));
        let body = i.body_rect_at(CX);
        assert_eq!(
            hit_mask_for(&i, CX, false),
            HitMask {
                rect: None,
                notch: Some((body, 14.0, 10.0))
            }
        );
        assert_eq!(
            hit_mask_for(&i, CX, true),
            HitMask {
                rect: Some(i.canvas_rect_at(CX)),
                notch: None
            }
        );
        let m = hit_mask_for(&i, CX, false);
        assert!(m.contains(Point::new(CX, 15.0)) && !m.contains(Point::new(CX, 31.0)));
        assert!(!m.contains(Point::new(CX - 75.0 - 11.0, 0.5)), "past the shoulder");
    }

    #[test]
    fn surface_is_centred_on_whole_pixels() {
        let i = Island::new(Geom::new(150.0, 30.0, 14.0));
        for s in [1.0, 1.25, 1.5, 2.0] {
            for mon_w in [1920, 1366, 2560, 3841] {
                for (bw, bh) in [(520.0, 140.0), (760.0, 460.0)] {
                    let (w, h) = surface_size(&i, bw, bh, s, mon_w);
                    assert_eq!((mon_w - w) % 2, 0, "{bw}x{bh} at scale {s} on {mon_w}");
                    assert!(w as f32 >= (bw * OVERSHOOT + 2.0 * (MAX_SHOULDER + HIT_MARGIN)) * s);
                    assert_eq!(h, ((bh * OVERSHOOT + HIT_MARGIN) * s).ceil() as i32);
                }
            }
        }
    }

    #[test]
    fn keys_map_to_edits() {
        use notchi_core::textedit::Motion;
        assert_eq!(map_key(VK_LEFT, false, true), Some(KeyInput::Move(Motion::Left, true)));
        assert_eq!(map_key(VK_HOME, false, false), Some(KeyInput::Move(Motion::Home, false)));
        assert_eq!(map_key(VIRTUAL_KEY(0x41), true, false), Some(KeyInput::SelectAll));
        assert_eq!(map_key(VIRTUAL_KEY(0x43), true, false), Some(KeyInput::Copy));
        assert_eq!(map_key(VIRTUAL_KEY(0x58), true, true), Some(KeyInput::Cut));
        assert_eq!(map_key(VIRTUAL_KEY(0x41), false, false), None);
        assert_eq!(map_key(VK_RETURN, false, false), Some(KeyInput::Enter));
    }

    #[test]
    fn paste_needs_a_focused_field() {
        assert!(wants_paste(VIRTUAL_KEY(0x56), true, true));
        assert!(!wants_paste(VIRTUAL_KEY(0x56), true, false));
        assert!(!wants_paste(VIRTUAL_KEY(0x56), false, true));
        assert!(!wants_paste(VIRTUAL_KEY(0x43), true, true));
    }

    #[test]
    fn ime_point_is_in_window_pixels() {
        assert_eq!(ime_point(Rect::new(100.4, 20.0, 1.5, 16.0), 1.25), (126, 25));
    }

    #[test]
    fn press_mods_reads_ctrl_and_shift() {
        use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT};
        assert_eq!(press_mods((MK_LBUTTON.0 | MK_CONTROL.0) as usize), (true, false));
        assert_eq!(press_mods((MK_LBUTTON.0 | MK_SHIFT.0) as usize), (false, true));
        assert_eq!(press_mods(MK_LBUTTON.0 as usize), (false, false));
    }

    #[test]
    fn press_on_a_field_keeps_the_keyboard() {
        assert!(!press_releases_focus(true, Some(CursorKind::Text)));
        assert!(press_releases_focus(true, Some(CursorKind::Hand)));
        assert!(press_releases_focus(true, None));
        assert!(!press_releases_focus(false, Some(CursorKind::Hand)));
    }

    #[test]
    fn outgoing_content_holds_then_leaves() {
        assert_eq!(outgoing_left(0.0), 1.0);
        assert!(outgoing_left(OUTGOING_FADE / 2.0) > 0.4 && outgoing_left(OUTGOING_FADE / 2.0) < 0.6);
        assert_eq!(outgoing_left(OUTGOING_FADE), 0.0);
    }

    #[test]
    fn apply_settings_dismisses_what_was_turned_off() {
        let mut s = Settings::default();
        assert!(hud_allowed(&HudKind::Volume { level: 5, muted: false }, &s));
        s.huds.volume = false;
        assert!(!hud_allowed(&HudKind::Volume { level: 5, muted: false }, &s));
        assert!(hud_allowed(&HudKind::CapsLock(true), &s));
        s.notices.charger = false;
        assert!(!system_peek_allowed(
            &PeekKind::Charger {
                charging: true,
                percent: None
            },
            &s
        ));
        assert!(
            system_peek_allowed(&PeekKind::Water, &s),
            "los recordatorios no son avisos del sistema"
        );
        let old = Settings::default();
        let mut new = Settings::default();
        new.pages.water = false;
        assert_eq!(settings_effects(&old, &new, PageKind::Water).page_moves_to, Some(PageKind::Shelf));
        assert_eq!(settings_effects(&old, &new, PageKind::Music).page_moves_to, None);
        new.scale = 1.4;
        new.monitor = notchi_core::settings::MonitorChoice::Named("x".into());
        let e = settings_effects(&old, &new, PageKind::Music);
        assert!(e.scale_changed && e.monitor_changed && !e.pomodoro_stop);
    }

    #[test]
    fn turned_off_reminders_go_away() {
        let mut s = Settings::default();
        s.water.reminders = true;
        assert!(system_peek_allowed(&PeekKind::Water, &s));
        assert!(system_peek_allowed(&PeekKind::Task(1), &s));
        s.pages.water = false;
        s.todo.alerts = false;
        assert!(!system_peek_allowed(&PeekKind::Water, &s));
        assert!(!system_peek_allowed(&PeekKind::Task(1), &s));
        let mut t = Settings::default();
        t.pages.todo = false;
        assert!(!system_peek_allowed(&PeekKind::Task(1), &t));
        let e = settings_effects(&Settings::default(), &t, PageKind::Music);
        assert!(e.task_alerts_off);
        assert!(!settings_effects(&Settings::default(), &Settings::default(), PageKind::Music).task_alerts_off);
    }

    #[test]
    fn quick_presses_on_the_skip_buttons_all_count() {
        use crate::ui::wid;
        assert!(press_clicks(false, wid("music.next")));
        assert!(!press_clicks(true, wid("music.next")), "un doble clic es uno");
        assert!(press_clicks(true, wid("music.back")) && press_clicks(true, wid("music.forward")));
    }

    #[test]
    fn music_off_forgets_the_session() {
        let old = Settings::default();
        let mut new = Settings::default();
        new.pages.music = false;
        new.equalizer = false;
        assert!(settings_effects(&old, &new, PageKind::Pomodoro).media_off);
        new.equalizer = true;
        assert!(
            !settings_effects(&old, &new, PageKind::Pomodoro).media_off,
            "el ecualizador sigue necesitando los medios"
        );
    }

    #[test]
    fn shelf_off_takes_no_drops() {
        use notchi_core::shelf::DropVerdict::*;
        assert_eq!(accepts_drop(false, false, false, Keep(1)), (false, false));
        assert_eq!(accepts_drop(true, false, false, Keep(1)), (true, true));
    }

    #[test]
    fn the_window_shows_the_real_autostart() {
        let s = Settings::default();
        assert!(s.autostart);
        assert!(!shown_settings(&s, Some(false)).autostart, "Windows (o el antivirus) no lo dejó");
        assert!(shown_settings(&s, None).autostart, "hasta leer la clave, lo de los ajustes");
    }

    #[test]
    fn turning_pomodoro_off_stops_it() {
        let old = Settings::default();
        let mut new = Settings::default();
        new.pages.pomodoro = false;
        assert!(settings_effects(&old, &new, PageKind::Music).pomodoro_stop);
    }
}
