//! Mensajes de los hilos de servicio al hilo de UI.
//!
//! Los servicios tienen un [`EventSink`]. `send` encola en un canal mpsc y
//! envía `WM_APP_EVENT` a la ventana del notch; el hilo de UI drena el canal.

use crate::gfx::Image;
use crate::state::{MediaSession, PowerState};
use notchi_core::lrc::Lyrics;
use notchi_core::timeline::Timeline;
use std::sync::mpsc::Sender;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_EVENT: u32 = WM_APP + 1;
pub const WM_APP_FRAME: u32 = WM_APP + 2;
pub const WM_APP_TRAY: u32 = WM_APP + 3;
pub const WM_APP_APPBAR: u32 = WM_APP + 4;
/// El dispositivo D3D11 que se creaba en otro hilo está listo (O30).
pub const WM_APP_GPU_READY: u32 = WM_APP + 5;
/// Una segunda instancia manda una orden a la ventana auxiliar (`wParam`:
/// `notchi_core::addon::Remote`, `lParam`: su versión; D141). Devuelve 1 si
/// esta instancia va a salir.
pub const WM_APP_REMOTE: u32 = WM_APP + 6;

/// Un HWND que puede cruzar hilos (solo para PostMessage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendHwnd(pub isize);
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

impl SendHwnd {
    pub fn new(h: HWND) -> Self {
        Self(h.0 as isize)
    }
    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut core::ffi::c_void)
    }
}

#[derive(Clone)]
pub struct EventSink {
    tx: Sender<AppEvent>,
    hwnd: SendHwnd,
}

impl EventSink {
    pub fn new(tx: Sender<AppEvent>, hwnd: SendHwnd) -> Self {
        Self { tx, hwnd }
    }

    pub fn send(&self, ev: AppEvent) {
        if self.tx.send(ev).is_ok() {
            unsafe {
                let _ = PostMessageW(self.hwnd.hwnd(), WM_APP_EVENT, WPARAM(0), LPARAM(0));
            }
        }
    }

    #[allow(dead_code)] // usado por planes posteriores
    pub fn hwnd(&self) -> SendHwnd {
        self.hwnd
    }
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    Power(PowerState),
    /// Start with Windows está activado (true) o no, leído de la clave Run.
    Autostart(bool),
    /// La sesión multimedia cambió (None: nada suena). Cada informe trae los
    /// metadatos completos; la carátula llega aparte.
    Media(Option<MediaSession>),
    /// Solo cambió la posición o el estado de reproducción.
    MediaTimeline {
        track_key: String,
        timeline: Timeline,
    },
    /// La carátula de `track_key` (None si no la hay o no se pudo decodificar).
    MediaArt {
        track_key: String,
        art: Option<Image>,
    },
    /// Resultado de la búsqueda de letra de `track_key`.
    Lyrics {
        track_key: String,
        result: LyricsResult,
    },
    /// Volumen maestro (0..=1) y silencio. `user` es false en el primer
    /// informe de un dispositivo (al arrancar o al cambiar el de por defecto):
    /// ese no saca el HUD (D92).
    Volume {
        level: f32,
        muted: bool,
        user: bool,
    },
    /// Lo que el trabajador del Shelf sabe de estas rutas (D84).
    ShelfStat(Vec<(String, notchi_core::shelf::PathInfo)>),
    /// La miniatura de una ruta del Shelf (None si no hay).
    ShelfThumb {
        path: String,
        image: Option<Image>,
    },
    /// Una lectura de batería de un dispositivo, nueva o cambiada (spec de
    /// dispositivos, 5.1).
    Device(notchi_core::devices::DeviceReading),
    /// Esa fuente ya no ve el dispositivo.
    DeviceGone {
        id: notchi_core::devices::DeviceId,
        source: notchi_core::devices::Source,
    },
    /// Un aparato Bluetooth se conectó o se desconectó;
    /// `audio` si es de sonido. La app solo avisa de los de audio conectados.
    Bluetooth {
        name: String,
        connected: bool,
        battery: Option<u8>,
        audio: bool,
    },
    /// Hay Internet (`online`) y, si es por Wi-Fi, el nombre de la red.
    Network {
        online: bool,
        wifi: Option<String>,
    },
    /// El brillo de la pantalla (0..=100).
    Brightness(u8),
    /// Bloq Mayús tras una pulsación.
    CapsLock(bool),
    /// La distribución de teclado: nombre corto ("SPA") y el suyo ("Spanish").
    Language {
        short: String,
        layout: String,
    },
    /// Una ventana a pantalla completa cubre el monitor del notch (o dejó de).
    Fullscreen(bool),
    /// Otra ventana pasó a primer plano en un monitor sin pantalla completa.
    Foreground,
    /// El PC volvió de suspensión.
    Resumed,
    /// Google Calendar o TickTick contestaron.
    Calendar(crate::services::calendar::CalendarNews),
    /// Solo en pruebas (`STABAR_SIMULATE`): la pregunta de arranque con
    /// Windows de un complemento (D148), sin mirar la clave Run.
    SimAskAutostart,
    /// La copia de la pantalla del cristal tiene píxeles nuevos (o se paró)
    /// (D113).
    Backdrop,
    /// Solo pruebas (D90): un trozo de ajustes que se mezcla sobre los de
    /// ahora y pasa por `App::apply_settings`, como lo que cambia la ventana.
    SimSettings(serde_json::Value),
}

/// Lo que el servicio de letras encontró.
#[derive(Clone, Debug)]
pub enum LyricsResult {
    Found { lyrics: Lyrics, source: String },
    Instrumental,
    NotFound,
    Error(String),
}
