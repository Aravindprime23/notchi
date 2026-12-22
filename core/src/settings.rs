//! Ajustes del usuario (sección 5.9 del diseño general y 5.5 del de ajustes):
//! un archivo JSON con valores por defecto para todo lo que falte, una
//! lectura tolerante (un valor imposible vuelve al de serie sin apartar el
//! archivo, D103) y un saneado que acota lo que esté fuera de rango, para que
//! un archivo editado a mano nunca rompa la app.

use crate::glass_prefs::GlassPrefs;
use crate::todo::lenient;
use serde::{Deserialize, Serialize};

pub const SETTINGS_VERSION: u32 = 6;

/// Los ajustes de un cristal, campo a campo: lo que no se lee toma el de
/// serie del Esmerilado (`LIQUID = false`) o del Líquido (D133).
fn or_glass<'de, D: serde::Deserializer<'de>, const LIQUID: bool>(d: D) -> Result<GlassPrefs, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let style = if LIQUID { Style::Liquid } else { Style::Frost };
    Ok(GlassPrefs::from_value(&v, style))
}

/// Como `lenient`, pero un valor que no se puede leer toma el de serie de ese
/// campo (no el del tipo: un Pomodoro de 0 minutos no es "lo de serie").
fn or_bool<'de, D: serde::Deserializer<'de>, const V: bool>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_bool().unwrap_or(V))
}

fn or_u32<'de, D: serde::Deserializer<'de>, const V: u32>(d: D) -> Result<u32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|n| n.min(u32::MAX as u64) as u32).unwrap_or(V))
}

fn or_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().unwrap_or_default().to_string())
}

/// Un nombre de fase sin saltos de línea ni caracteres de control, como
/// mucho [`PHASE_NAME_MAX`] caracteres. Los espacios se quedan: se limpia en
/// cada tecla y si no, no se podría escribir "Descansa la vista"; los de los
/// lados se quitan al enseñarlo (`pomodoro::phase_name`).
fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(PHASE_NAME_MAX).collect()
}

fn or_u8<'de, D: serde::Deserializer<'de>, const V: u8>(d: D) -> Result<u8, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|n| n.min(u8::MAX as u64) as u8).unwrap_or(V))
}

fn or_scale<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64().map(|n| n as f32).unwrap_or(1.0))
}

/// En qué monitor vive el notch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorChoice {
    /// El monitor principal de Windows.
    #[default]
    Primary,
    /// Un monitor por su nombre de dispositivo (`\\.\DISPLAY2`), de la
    /// versión 1; se sigue leyendo.
    Named(String),
    /// Un monitor por su identificador de dispositivo, que no cambia al
    /// reconectarlo, y su nombre de entonces como respaldo (D103).
    Device { id: String, name: String },
}

/// El idioma de la interfaz (D147); vive en `i18n`.
pub use crate::i18n::Lang as Language;

/// Cuándo se abre el notch al pasar el puntero (spec de ajustes, 5.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HoverOpen {
    Fast,
    #[default]
    Normal,
    Slow,
    /// Solo con un clic.
    ClickOnly,
}

impl HoverOpen {
    /// El retardo de apertura, o `None` si el puntero no lo abre.
    pub fn open_delay_s(self) -> Option<f64> {
        match self {
            HoverOpen::Fast => Some(0.06),
            HoverOpen::Normal => Some(0.12),
            HoverOpen::Slow => Some(0.30),
            HoverOpen::ClickOnly => None,
        }
    }
}

/// Qué hace el clic derecho sobre el notch (D135).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RightClick {
    /// Alterna el modo minimalista (D117).
    #[default]
    Minimal,
    /// Lleva el notch a la pantalla siguiente.
    NextMonitor,
}

/// El estilo del notch (spec de ajustes, 7; los pinta el plan C).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Classic,
    Smoke,
    Frost,
    Liquid,
    Light,
}

impl Style {
    /// El Esmerilado y el Líquido: los que copian lo de detrás (D113).
    pub fn is_glass(self) -> bool {
        matches!(self, Style::Frost | Style::Liquid)
    }
}

/// Las claves de las páginas, en su orden de serie (el de `PageKind::ALL` en
/// la app; un test lo vigila).
pub const PAGE_KEYS: [&str; 7] = ["music", "pomodoro", "water", "shelf", "todo", "devices", "clipboard"];

/// El orden en que el usuario quiere las páginas (D128): una permutación de
/// los índices de [`PAGE_KEYS`]. Se guarda como la lista de claves; una clave
/// que no se conoce se ignora y una página que falta va al final, en su
/// orden de serie (una página nueva aparece sola).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageOrder(pub [u8; PAGE_KEYS.len()]);

impl Default for PageOrder {
    fn default() -> Self {
        let mut a = [0u8; PAGE_KEYS.len()];
        for (i, v) in a.iter_mut().enumerate() {
            *v = i as u8;
        }
        PageOrder(a)
    }
}

impl PageOrder {
    pub fn from_keys<S: AsRef<str>>(keys: &[S]) -> PageOrder {
        let mut seen = Vec::with_capacity(PAGE_KEYS.len());
        for k in keys {
            if let Some(i) = PAGE_KEYS.iter().position(|p| *p == k.as_ref()) {
                if !seen.contains(&(i as u8)) {
                    seen.push(i as u8);
                }
            }
        }
        for i in 0..PAGE_KEYS.len() as u8 {
            if !seen.contains(&i) {
                seen.push(i);
            }
        }
        let mut a = [0u8; PAGE_KEYS.len()];
        a.copy_from_slice(&seen);
        PageOrder(a)
    }

    pub fn keys(&self) -> Vec<&'static str> {
        self.0.iter().map(|i| PAGE_KEYS[*i as usize]).collect()
    }

    /// Sube (`-1`) o baja (`+1`) la página que está en el puesto `slot`.
    pub fn shift(&mut self, slot: usize, by: isize) {
        let to = slot as isize + by;
        if slot < self.0.len() && (0..self.0.len() as isize).contains(&to) {
            self.0.swap(slot, to as usize);
        }
    }
}

impl Serialize for PageOrder {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.keys().serialize(s)
    }
}

impl<'de> Deserialize<'de> for PageOrder {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let keys: Vec<&str> = v
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        Ok(PageOrder::from_keys(&keys))
    }
}

/// Cómo se escribe la fecha del notch cerrado (D128).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    /// martes, 3 de noviembre.
    #[default]
    Full,
    /// mar 3 nov.
    Short,
    /// 3 de noviembre.
    DayMonth,
    /// 03/11/2026, la fecha corta de Windows.
    Numeric,
}

/// Cómo se escribe la hora (D128).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    /// La de Windows (12 o 24 h, según la región).
    #[default]
    System,
    /// 22:45.
    H24,
    /// 10:45 p. m.
    H12,
}

/// Las páginas encendidas y su orden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub music: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub pomodoro: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub water: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub shelf: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub todo: bool,
    /// La página Dispositivos (v6): apagada de serie.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub devices: bool,
    /// El historial del portapapeles (D142): encendida de serie.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub clipboard: bool,
    /// El orden de las páginas (D128).
    pub order: PageOrder,
}

impl Default for PageToggles {
    fn default() -> Self {
        Self {
            music: true,
            pomodoro: true,
            water: true,
            shelf: true,
            todo: true,
            devices: false,
            clipboard: true,
            order: PageOrder::default(),
        }
    }
}

/// El umbral del aviso de batería baja, en %.
pub const LOW_THRESHOLD_RANGE: (u8, u8) = (5, 50);

/// La batería de los dispositivos (spec de dispositivos, 6.3 y 7.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSettings {
    /// Arranca los servicios que preguntan a los dispositivos.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub enabled: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub in_bar: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub low_alert: bool,
    #[serde(deserialize_with = "or_u8::<_, 15>")]
    pub low_threshold: u8,
    /// Los `DeviceId` que el usuario ocultó.
    #[serde(deserialize_with = "lenient")]
    pub hidden: Vec<String>,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            in_bar: true,
            low_alert: true,
            low_threshold: 15,
            hidden: Vec::new(),
        }
    }
}

/// Los avisos del sistema encendidos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub charger: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub headphones: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub network: bool,
}

impl Default for NoticeToggles {
    fn default() -> Self {
        Self {
            charger: true,
            headphones: true,
            network: true,
        }
    }
}

/// Los HUDs encendidos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudToggles {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub volume: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub brightness: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub caps_lock: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub language: bool,
}

impl Default for HudToggles {
    fn default() -> Self {
        Self {
            volume: true,
            brightness: true,
            caps_lock: true,
            language: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PomodoroSettings {
    #[serde(deserialize_with = "or_u32::<_, 25>")]
    pub focus_min: u32,
    #[serde(deserialize_with = "or_u32::<_, 5>")]
    pub short_min: u32,
    #[serde(deserialize_with = "or_u32::<_, 15>")]
    pub long_min: u32,
    /// Los descansos empiezan solos.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub auto_breaks: bool,
    /// El notch se abre 3 s al terminar una fase (D47).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub open_on_end: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub sound: bool,
    /// Un descanso largo tras tantas concentraciones; 0 = nunca.
    #[serde(deserialize_with = "or_u32::<_, 4>")]
    pub long_every: u32,
    /// La concentración empieza sola al acabar el descanso.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub auto_focus: bool,
    /// La concentración empieza al arrancar Notchi (que arranca con Windows).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub start_on_launch: bool,
    /// Los nombres de las fases; vacío = el de siempre
    /// (`notchi_core::pomodoro::phase_name`).
    #[serde(deserialize_with = "or_string")]
    pub focus_name: String,
    #[serde(deserialize_with = "or_string")]
    pub short_name: String,
    #[serde(deserialize_with = "or_string")]
    pub long_name: String,
}

/// Lo más largo que puede ser el nombre de una fase del Pomodoro.
pub const PHASE_NAME_MAX: usize = 24;

impl Default for PomodoroSettings {
    fn default() -> Self {
        Self {
            focus_min: 25,
            short_min: 5,
            long_min: 15,
            auto_breaks: true,
            open_on_end: true,
            sound: true,
            long_every: 4,
            auto_focus: false,
            start_on_launch: false,
            focus_name: String::new(),
            short_name: String::new(),
            long_name: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterSettings {
    #[serde(deserialize_with = "or_u32::<_, 1500>")]
    pub goal_ml: u32,
    #[serde(deserialize_with = "or_u32::<_, 250>")]
    pub sip_ml: u32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub reminders: bool,
    #[serde(deserialize_with = "or_u32::<_, 60>")]
    pub every_min: u32,
    #[serde(deserialize_with = "or_u8::<_, 9>")]
    pub from_hour: u8,
    #[serde(deserialize_with = "or_u8::<_, 18>")]
    pub to_hour: u8,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            goal_ml: 1500,
            sip_ml: 250,
            reminders: true,
            every_min: 60,
            from_hour: 9,
            to_hour: 18,
        }
    }
}

/// Los avisos "Time's up".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoSettings {
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub alerts: bool,
    #[serde(deserialize_with = "or_u32::<_, 10>")]
    pub snooze_min: u32,
}

impl Default for TodoSettings {
    fn default() -> Self {
        Self {
            alerts: true,
            snooze_min: 10,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub settings_version: u32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub autostart: bool,
    /// El usuario ya contestó si Notchi arranca con Windows (D148): como
    /// complemento de Rusty Files se le pregunta una vez en el notch.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub autostart_asked: bool,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub mascot: bool,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub minimal: bool,
    /// Escala del notch sobre la de Windows: 0.8 ..= 1.6.
    #[serde(deserialize_with = "or_scale")]
    pub scale: f32,
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub hide_fullscreen: bool,
    /// El notch fuera de capturas, grabaciones y pantallas compartidas, con
    /// cualquier estilo (v3, D117). El cristal solo corre con él (D118).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub hide_in_capture: bool,
    /// Como complemento, el notch sigue la skin de Rusty Files (D157): su
    /// tema, su énfasis y su fondo deciden el estilo y el cristal. Apagado de
    /// serie; los ajustes propios del estilo y del cristal se guardan.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub follow_rusty_skin: bool,
    #[serde(deserialize_with = "lenient")]
    pub monitor: MonitorChoice,
    #[serde(deserialize_with = "lenient")]
    pub pomodoro: PomodoroSettings,
    #[serde(deserialize_with = "lenient")]
    pub water: WaterSettings,
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub lyrics_mode: bool,
    #[serde(deserialize_with = "lenient")]
    pub language: Language,
    /// El usuario eligió el idioma; si no, se toma el de Windows (plan B).
    /// Un `language` de la versión 1 lo escribió el valor de serie (D103).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub language_chosen: bool,
    #[serde(deserialize_with = "lenient")]
    pub pages: PageToggles,
    #[serde(deserialize_with = "lenient")]
    pub notices: NoticeToggles,
    #[serde(deserialize_with = "lenient")]
    pub huds: HudToggles,
    #[serde(deserialize_with = "lenient")]
    pub hover: HoverOpen,
    /// El notch cerrado se eleva un poco bajo el puntero (A4).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lift_on_hover: bool,
    /// Qué hace el clic derecho sobre el notch (D135).
    #[serde(deserialize_with = "lenient")]
    pub right_click: RightClick,
    /// Segundos sin entrada hasta la mascota (`MASCOT_AFTER_OPTIONS`).
    #[serde(deserialize_with = "or_u32::<_, 90>")]
    pub mascot_after_s: u32,
    /// Pedir letras a LRCLIB (la única conexión de la app).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub lyrics_online: bool,
    /// El ecualizador del notch cerrado.
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub equalizer: bool,
    /// La miniatura del vídeo que suena en el notch cerrado (D161).
    #[serde(deserialize_with = "or_bool::<_, true>")]
    pub video_thumb: bool,
    /// La fecha completa junto a la hora en el notch cerrado (D126).
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub clock_date: bool,
    /// Cómo se escribe la hora (D128).
    #[serde(deserialize_with = "lenient")]
    pub time_format: TimeFormat,
    /// Cómo se escribe la fecha del notch cerrado (D128).
    #[serde(deserialize_with = "lenient")]
    pub date_format: DateFormat,
    #[serde(deserialize_with = "lenient")]
    pub todo: TodoSettings,
    #[serde(deserialize_with = "lenient")]
    pub style: Style,
    /// Los ajustes de cada cristal (v5, D133): cada uno los suyos.
    #[serde(deserialize_with = "or_glass::<_, false>")]
    pub frost_glass: GlassPrefs,
    #[serde(deserialize_with = "or_glass::<_, true>")]
    pub liquid_glass: GlassPrefs,
    /// La batería de los dispositivos inalámbricos (v6).
    #[serde(deserialize_with = "lenient")]
    pub devices: DeviceSettings,
    /// Guardar el historial del portapapeles en `clipboard.json` (D142);
    /// de serie solo vive en memoria.
    #[serde(deserialize_with = "or_bool::<_, false>")]
    pub keep_clipboard: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            settings_version: SETTINGS_VERSION,
            autostart: true,
            mascot: true,
            minimal: false,
            scale: 1.0,
            hide_fullscreen: true,
            hide_in_capture: false,
            follow_rusty_skin: false,
            monitor: MonitorChoice::Primary,
            pomodoro: PomodoroSettings::default(),
            water: WaterSettings::default(),
            lyrics_mode: false,
            language: Language::En,
            language_chosen: false,
            autostart_asked: false,
            pages: PageToggles::default(),
            notices: NoticeToggles::default(),
            huds: HudToggles::default(),
            hover: HoverOpen::Normal,
            lift_on_hover: true,
            right_click: RightClick::Minimal,
            mascot_after_s: 90,
            lyrics_online: true,
            equalizer: true,
            video_thumb: true,
            clock_date: false,
            time_format: TimeFormat::System,
            date_format: DateFormat::Full,
            todo: TodoSettings::default(),
            style: Style::Classic,
            frost_glass: GlassPrefs::defaults(Style::Frost),
            liquid_glass: GlassPrefs::defaults(Style::Liquid),
            devices: DeviceSettings::default(),
            keep_clipboard: false,
        }
    }
}

pub const SCALE_MIN: f32 = 0.8;
pub const SCALE_MAX: f32 = 1.6;
/// Los tiempos hasta la mascota que se pueden elegir (spec de ajustes, 5.3).
pub const MASCOT_AFTER_OPTIONS: [u32; 4] = [30, 60, 90, 180];

/// Qué servicios tienen que estar en marcha con estos ajustes (spec de
/// ajustes, 5.4; D104): lo apagado no gasta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceNeeds {
    /// Las sesiones multimedia: la página Música o el ecualizador.
    pub media: bool,
    /// El volumen maestro (Core Audio): el HUD de volumen o la página Música
    /// (su control de volumen) (O29).
    pub audio: bool,
    /// Pedir letras a LRCLIB.
    pub lyrics: bool,
    /// Los vigilantes Bluetooth del aviso de auriculares.
    pub bluetooth: bool,
    /// El aviso de Internet.
    pub network: bool,
    /// El hilo WMI del HUD de brillo.
    pub brightness: bool,
    /// El gancho de teclado de Bloq Mayús e idioma.
    pub keys: bool,
    /// Los servicios de batería de dispositivos (HID, mandos).
    pub devices: bool,
    /// El oyente del portapapeles (`AddClipboardFormatListener`, D142).
    pub clipboard: bool,
}

pub fn needs(s: &Settings) -> ServiceNeeds {
    ServiceNeeds {
        media: s.pages.music || s.equalizer,
        audio: s.huds.volume || s.pages.music,
        lyrics: s.pages.music && s.lyrics_online,
        bluetooth: s.notices.headphones || s.devices.enabled,
        network: s.notices.network,
        brightness: s.huds.brightness,
        keys: s.huds.caps_lock || s.huds.language,
        devices: s.devices.enabled,
        clipboard: s.pages.clipboard,
    }
}

/// El monitor elegido entre los conectados, dados como (id, nombre,
/// principal): por id, luego por nombre, luego el principal (D103).
pub fn choose_monitor<'a>(choice: &MonitorChoice, connected: &'a [(String, String, bool)]) -> Option<&'a (String, String, bool)> {
    let primary = || connected.iter().find(|d| d.2).or_else(|| connected.first());
    match choice {
        MonitorChoice::Primary => primary(),
        MonitorChoice::Named(name) => connected.iter().find(|d| &d.1 == name).or_else(primary),
        MonitorChoice::Device { id, name } => connected
            .iter()
            .find(|d| &d.0 == id)
            .or_else(|| connected.iter().find(|d| &d.1 == name))
            .or_else(primary),
    }
}

/// La pantalla que sigue a la del notch entre las conectadas (en el orden de
/// Windows, el de los números de Ajustes > Pantalla; del último se vuelve al
/// primero), o `None` si no hay otra (D135).
pub fn next_monitor(choice: &MonitorChoice, connected: &[(String, String, bool)]) -> Option<MonitorChoice> {
    if connected.len() < 2 {
        return None;
    }
    let now = choose_monitor(choice, connected)?;
    let at = connected.iter().position(|d| d == now)?;
    let (id, name, _) = &connected[(at + 1) % connected.len()];
    Some(MonitorChoice::Device {
        id: id.clone(),
        name: name.clone(),
    })
}

impl Settings {
    /// Elige el estilo del notch. Pasar al Esmerilado o al Líquido enciende
    /// "Ocultar en capturas", que el cristal necesita para ver lo de detrás;
    /// el usuario puede apagarlo después (D118).
    pub fn choose_style(&mut self, style: Style) {
        if style != self.style && style.is_glass() {
            self.hide_in_capture = true;
        }
        self.style = style;
    }

    /// Los ajustes del cristal de `style`, si es de cristal.
    pub fn glass_prefs(&self, style: Style) -> Option<&GlassPrefs> {
        match style {
            Style::Frost => Some(&self.frost_glass),
            Style::Liquid => Some(&self.liquid_glass),
            Style::Classic | Style::Smoke | Style::Light => None,
        }
    }

    pub fn glass_prefs_mut(&mut self, style: Style) -> Option<&mut GlassPrefs> {
        match style {
            Style::Frost => Some(&mut self.frost_glass),
            Style::Liquid => Some(&mut self.liquid_glass),
            Style::Classic | Style::Smoke | Style::Light => None,
        }
    }

    /// El archivo lo escribió una versión más nueva de la app: se puede leer
    /// (serde ignora lo que no conoce) pero no debe sobrescribirse.
    pub fn from_a_newer_version(&self) -> bool {
        self.settings_version > SETTINGS_VERSION
    }

    /// Acota lo que esté fuera de rango y fija la versión del esquema
    /// (spec de ajustes, 5.4; D103).
    pub fn sanitized(mut self) -> Self {
        // Hasta la v3 el cristal sacaba el notch de las capturas por su
        // cuenta; desde la v4 lo decide el interruptor (D118).
        if self.settings_version < 4 && self.style.is_glass() {
            self.hide_in_capture = true;
        }
        self.settings_version = SETTINGS_VERSION;
        self.frost_glass = self.frost_glass.clamped(Style::Frost);
        self.liquid_glass = self.liquid_glass.clamped(Style::Liquid);
        self.scale = if self.scale.is_finite() {
            self.scale.clamp(SCALE_MIN, SCALE_MAX)
        } else {
            1.0
        };
        let p = &mut self.pomodoro;
        p.focus_min = p.focus_min.clamp(1, 120);
        p.short_min = p.short_min.clamp(1, 60);
        p.long_min = p.long_min.clamp(1, 60);
        p.long_every = p.long_every.min(8);
        let d = &mut self.devices;
        d.low_threshold = d.low_threshold.clamp(LOW_THRESHOLD_RANGE.0, LOW_THRESHOLD_RANGE.1);
        let mut seen = Vec::with_capacity(d.hidden.len());
        for id in std::mem::take(&mut d.hidden) {
            if !id.is_empty() && !seen.contains(&id) {
                seen.push(id);
            }
        }
        d.hidden = seen;
        for n in [&mut p.focus_name, &mut p.short_name, &mut p.long_name] {
            *n = clean_name(n);
        }
        let w = &mut self.water;
        w.every_min = w.every_min.clamp(15, 240);
        w.goal_ml = w.goal_ml.clamp(250, 5_000);
        w.sip_ml = w.sip_ml.clamp(50, 1_000);
        w.from_hour = w.from_hour.min(24);
        w.to_hour = w.to_hour.min(24);
        if w.from_hour > w.to_hour {
            std::mem::swap(&mut w.from_hour, &mut w.to_hour);
        }
        if w.from_hour == w.to_hour {
            let d = WaterSettings::default();
            w.from_hour = d.from_hour;
            w.to_hour = d.to_hour;
        }
        self.todo.snooze_min = self.todo.snooze_min.clamp(1, 60);
        self.mascot_after_s = *MASCOT_AFTER_OPTIONS
            .iter()
            .min_by_key(|o| o.abs_diff(self.mascot_after_s))
            .unwrap_or(&90);
        let pg = &self.pages;
        if !(pg.music || pg.pomodoro || pg.water || pg.shelf || pg.todo || pg.devices || pg.clipboard) {
            self.pages.music = true;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert!(s.video_thumb);
        assert_eq!(
            (
                s.water.goal_ml,
                s.water.sip_ml,
                s.water.every_min,
                s.water.from_hour,
                s.water.to_hour
            ),
            (1500, 250, 60, 9, 18)
        );
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min, s.pomodoro.long_min), (25, 5, 15));
        assert!(s.autostart && s.mascot && s.hide_fullscreen && !s.minimal);
        assert!(!s.hide_in_capture, "el notch sale en las capturas salvo que se pida");
        assert_eq!(s.scale, 1.0);
        assert_eq!(s.monitor, MonitorChoice::Primary);
        assert_eq!(s.language, Language::En);
        assert!(!s.lyrics_mode);
    }

    #[test]
    fn the_page_order_survives_unknown_repeated_and_missing_keys() {
        let o = PageOrder::from_keys(&["todo", "nope", "music", "todo"]);
        assert_eq!(o.keys(), ["todo", "music", "pomodoro", "water", "shelf", "devices", "clipboard"]);
        let mut s = Settings::default();
        s.pages.order = o;
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            json.contains(r#""order":["todo","music","pomodoro","water","shelf","devices","clipboard"]"#),
            "{json}"
        );
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pages.order, o);
        // Un archivo de antes, sin orden, tiene el de serie.
        let old: Settings = serde_json::from_str(r#"{"pages": {"music": true}}"#).unwrap();
        assert_eq!(old.pages.order, PageOrder::default());
        let junk: Settings = serde_json::from_str(r#"{"pages": {"order": 7}, "time_format": "Nope"}"#).unwrap();
        assert_eq!(junk.pages.order, PageOrder::default());
        assert_eq!(junk.time_format, TimeFormat::System);
    }

    #[test]
    fn a_page_moves_up_or_down_one_place_and_never_out() {
        let mut o = PageOrder::default();
        o.shift(1, -1);
        assert_eq!(o.keys()[..2], ["pomodoro", "music"]);
        o.shift(0, -1);
        o.shift(6, 1);
        o.shift(9, 1);
        assert_eq!(o.keys(), ["pomodoro", "music", "water", "shelf", "todo", "devices", "clipboard"]);
    }

    #[test]
    fn phase_names_keep_their_spaces_but_not_control_chars_nor_length() {
        let mut s = Settings::default();
        s.pomodoro.focus_name = "Descansa la ".into();
        s.pomodoro.short_name = "a
b	c"
        .into();
        s.pomodoro.long_name = "x".repeat(40);
        s.pomodoro.long_every = 99;
        let s = s.sanitized();
        assert_eq!(s.pomodoro.focus_name, "Descansa la ", "se está escribiendo");
        assert_eq!(s.pomodoro.short_name, "abc");
        assert_eq!(s.pomodoro.long_name.chars().count(), PHASE_NAME_MAX);
        assert_eq!(s.pomodoro.long_every, 8);
    }

    #[test]
    fn sanitize_clamps_every_number() {
        let mut s = Settings::default();
        s.scale = 3.0;
        s.water.from_hour = 20;
        s.water.to_hour = 8;
        s.water.every_min = 5;
        s.water.goal_ml = 10;
        s.water.sip_ml = 5000;
        s.pomodoro.focus_min = 500;
        s.pomodoro.short_min = 99;
        s.todo.snooze_min = 0;
        s.mascot_after_s = 100;
        s.settings_version = 99;
        let s = s.sanitized();
        assert_eq!(s.scale, 1.6);
        assert_eq!((s.water.from_hour, s.water.to_hour), (8, 20), "se intercambian");
        assert_eq!(s.water.every_min, 15);
        assert_eq!((s.water.goal_ml, s.water.sip_ml), (250, 1000));
        assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min), (120, 60));
        assert_eq!(s.todo.snooze_min, 1);
        assert_eq!(s.mascot_after_s, 90);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let mut z = Settings::default();
        z.pomodoro.focus_min = 0;
        assert_eq!(z.sanitized().pomodoro.focus_min, 1);
    }

    #[test]
    fn v1_reads_into_v2_without_losing_anything() {
        let json = r#"{"settings_version":1,"minimal":true,"language":"En",
            "pomodoro":{"focus_min":30,"short_min":5,"long_min":15},
            "water":{"goal_ml":2000,"sip_ml":250,"reminders":true,"every_min":60,"from_hour":9,"to_hour":18}}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        let s = s.sanitized();
        assert_eq!((s.pomodoro.focus_min, s.water.goal_ml), (30, 2000));
        assert!(s.minimal);
        assert_eq!(s.pages, PageToggles::default());
        assert!(s.pages.music && s.pages.pomodoro && s.pages.water && s.pages.shelf && s.pages.todo);
        assert!(s.pomodoro.auto_breaks && s.pomodoro.open_on_end && s.pomodoro.sound);
        // Los ajustes del Pomodoro de antes de D126 leen lo de siempre.
        assert_eq!(s.pomodoro.long_every, 4);
        assert!(!s.pomodoro.auto_focus && !s.pomodoro.start_on_launch);
        assert!(s.pomodoro.focus_name.is_empty());
        assert!(!s.language_chosen);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
    }

    #[test]
    fn v2_reads_with_the_notch_in_captures_unless_glass() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":2,"minimal":true,"style":"Smoke"}"#).unwrap();
        let s = s.sanitized();
        assert!(s.minimal && !s.hide_in_capture);
        assert_eq!(s.style, Style::Smoke);
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        let glass: Settings = serde_json::from_str(r#"{"settings_version":2,"style":"Liquid"}"#).unwrap();
        assert!(glass.sanitized().hide_in_capture, "el cristal ya lo dejaba fuera (D118)");
        let on: Settings = serde_json::from_str(r#"{"settings_version":3,"hide_in_capture":true}"#).unwrap();
        assert!(on.hide_in_capture);
        let bad: Settings = serde_json::from_str(r#"{"settings_version":3,"hide_in_capture":"x"}"#).unwrap();
        assert!(!bad.hide_in_capture);
    }

    #[test]
    fn v3_with_glass_keeps_the_notch_out_of_captures() {
        // En la beta.3 el cristal sacaba el notch de las capturas por su
        // cuenta: al pasar a la v4 el interruptor lo dice (D118).
        let glass: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Liquid","hide_in_capture":false}"#).unwrap();
        let glass = glass.sanitized();
        assert!(glass.hide_in_capture);
        assert_eq!(glass.settings_version, SETTINGS_VERSION);
        let plain: Settings = serde_json::from_str(r#"{"settings_version":3,"style":"Smoke"}"#).unwrap();
        assert!(!plain.sanitized().hide_in_capture);
        // Ya en la v4 manda lo guardado, aunque sea con el cristal.
        let v4: Settings = serde_json::from_str(r#"{"settings_version":4,"style":"Frost","hide_in_capture":false}"#).unwrap();
        assert!(!v4.sanitized().hide_in_capture);
    }

    #[test]
    fn v4_settings_get_glass_defaults() {
        use crate::glass_prefs::GlassPrefs;
        let s: Settings = serde_json::from_str(r#"{"settings_version":4,"style":"Liquid"}"#).unwrap();
        let s = s.sanitized();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert_eq!(s.liquid_glass, GlassPrefs::defaults(Style::Liquid));
        assert_eq!(s.frost_glass, GlassPrefs::defaults(Style::Frost));
        assert_eq!(Settings::default().liquid_glass, GlassPrefs::defaults(Style::Liquid));
        assert_eq!(Settings::default().frost_glass, GlassPrefs::defaults(Style::Frost));
    }

    #[test]
    fn glass_prefs_survive_garbage() {
        use crate::glass_prefs::{GlassPrefs, BLUR};
        let s: Settings =
            serde_json::from_str(r#"{"scale":1.2,"liquid_glass":{"blur":"mucho","rim":1.5,"mode":"Nope"},"frost_glass":{"blur":99}}"#)
                .unwrap();
        let s = s.sanitized();
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(s.liquid_glass.rim, 1.5);
        assert_eq!(s.liquid_glass.blur, d.blur);
        assert_eq!(s.liquid_glass.mode, d.mode);
        assert_eq!(s.frost_glass.blur, BLUR.max);
        assert_eq!(s.scale, 1.2, "el resto del archivo no se pierde");
        // Ni un objeto: los de serie, sin romper la carga.
        let s: Settings = serde_json::from_str(r#"{"liquid_glass":"x","scale":1.1}"#).unwrap();
        assert_eq!(s.liquid_glass, d);
        assert_eq!(s.scale, 1.1);
    }

    #[test]
    fn each_glass_keeps_its_prefs() {
        let mut s = Settings::default();
        s.choose_style(Style::Liquid);
        s.glass_prefs_mut(Style::Liquid).unwrap().blur = 2.0;
        let frost = s.frost_glass;
        s.choose_style(Style::Frost);
        assert_eq!(s.frost_glass, frost);
        assert_eq!(s.glass_prefs(Style::Liquid).unwrap().blur, 2.0);
        assert!(s.glass_prefs(Style::Classic).is_none());
        assert!(s.glass_prefs_mut(Style::Smoke).is_none());
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.liquid_glass.blur, 2.0, "se guarda y se vuelve a leer");
    }

    #[test]
    fn choosing_a_glass_style_hides_the_notch_in_captures() {
        let mut s = Settings::default();
        s.choose_style(Style::Liquid);
        assert!(s.style == Style::Liquid && s.hide_in_capture);
        // Apagarlo después es cosa del usuario, y volver a otro estilo no lo toca.
        s.hide_in_capture = false;
        s.choose_style(Style::Liquid);
        assert!(!s.hide_in_capture, "elegir el que ya está no lo vuelve a encender");
        s.choose_style(Style::Classic);
        assert!(!s.hide_in_capture);
        s.hide_in_capture = true;
        s.choose_style(Style::Light);
        assert!(s.hide_in_capture);
    }

    #[test]
    fn at_least_one_page_stays_on() {
        let mut s = Settings::default();
        s.pages = PageToggles {
            music: false,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            order: PageOrder::default(),
        };
        assert!(s.sanitized().pages.music);
    }

    #[test]
    fn needs_follow_the_toggles() {
        let all = ServiceNeeds {
            media: true,
            audio: true,
            lyrics: true,
            bluetooth: true,
            network: true,
            brightness: true,
            keys: true,
            devices: false,
            clipboard: true,
        };
        assert_eq!(needs(&Settings::default()), all);
        let mut s = Settings::default();
        s.pages.music = false;
        assert!(needs(&s).media && !needs(&s).lyrics, "sin Música con el ecualizador");
        s.equalizer = false;
        assert!(!needs(&s).media, "la miniatura sola no arranca los medios");
        assert!(s.video_thumb);
        let mut k = Settings::default();
        k.huds.caps_lock = false;
        k.huds.language = false;
        assert!(!needs(&k).keys);
        k.huds.language = true;
        assert!(needs(&k).keys);
        let mut o = Settings::default();
        o.lyrics_online = false;
        o.notices.headphones = false;
        o.notices.network = false;
        o.huds.brightness = false;
        let n = needs(&o);
        assert!(!n.lyrics && !n.bluetooth && !n.network && !n.brightness && n.media);
        let mut v = Settings::default();
        v.huds.volume = false;
        assert!(needs(&v).audio, "la página Música tiene su volumen");
        v.pages.music = false;
        assert!(!needs(&v).audio, "sin HUD ni Música, sin servicio de volumen");
    }

    #[test]
    fn hover_delays() {
        assert_eq!(HoverOpen::Fast.open_delay_s(), Some(0.06));
        assert_eq!(HoverOpen::Normal.open_delay_s(), Some(0.12));
        assert_eq!(HoverOpen::Slow.open_delay_s(), Some(0.30));
        assert_eq!(HoverOpen::ClickOnly.open_delay_s(), None);
        assert_eq!(Settings::default().hover, HoverOpen::Normal);
    }

    #[test]
    fn a_missing_monitor_falls_back_and_is_kept() {
        let dev = |id: &str, name: &str, primary: bool| (id.to_string(), name.to_string(), primary);
        let want = MonitorChoice::Device {
            id: "A".into(),
            name: r"\.\DISPLAY2".into(),
        };
        let only_b = [dev("B", r"\.\DISPLAY1", true)];
        assert_eq!(choose_monitor(&want, &only_b).unwrap().0, "B");
        let both = [dev("B", r"\.\DISPLAY1", true), dev("A", r"\.\DISPLAY3", false)];
        assert_eq!(choose_monitor(&want, &both).unwrap().0, "A", "por id aunque cambie el nombre");
        let named = MonitorChoice::Named(r"\.\DISPLAY3".into());
        assert_eq!(choose_monitor(&named, &both).unwrap().0, "A");
        assert_eq!(choose_monitor(&MonitorChoice::Primary, &both).unwrap().0, "B");
        assert!(choose_monitor(&MonitorChoice::Primary, &[]).is_none());
    }

    #[test]
    fn right_click_minimizes_by_default_and_reads_leniently() {
        assert_eq!(Settings::default().right_click, RightClick::Minimal);
        let s: Settings = serde_json::from_str(r#"{"right_click":"NextMonitor"}"#).unwrap();
        assert_eq!(s.right_click, RightClick::NextMonitor);
        let s: Settings = serde_json::from_str(r#"{"right_click":"Sideways"}"#).unwrap();
        assert_eq!(s.right_click, RightClick::Minimal);
    }

    #[test]
    fn next_monitor_cycles_through_the_connected_ones() {
        let dev = |id: &str, name: &str, primary: bool| (id.to_string(), name.to_string(), primary);
        let three = [
            dev("A", r"\.\DISPLAY1", true),
            dev("B", r"\.\DISPLAY2", false),
            dev("C", r"\.\DISPLAY3", false),
        ];
        let on = |id: &str, name: &str| MonitorChoice::Device {
            id: id.into(),
            name: name.into(),
        };
        // Desde el principal (o siguiéndolo) pasa al siguiente de la lista.
        assert_eq!(next_monitor(&MonitorChoice::Primary, &three), Some(on("B", r"\.\DISPLAY2")));
        assert_eq!(next_monitor(&on("B", r"\.\DISPLAY2"), &three), Some(on("C", r"\.\DISPLAY3")));
        // Del último vuelve al primero.
        assert_eq!(next_monitor(&on("C", r"\.\DISPLAY3"), &three), Some(on("A", r"\.\DISPLAY1")));
        // Un monitor que ya no está cuenta como el principal.
        assert_eq!(next_monitor(&on("Z", r"\.\DISPLAY9"), &three), Some(on("B", r"\.\DISPLAY2")));
        // Con uno solo (o ninguno) no hay adónde ir.
        assert_eq!(next_monitor(&MonitorChoice::Primary, &three[..1]), None);
        assert_eq!(next_monitor(&MonitorChoice::Primary, &[]), None);
    }

    #[test]
    fn an_impossible_value_falls_back_to_default() {
        let s: Settings = serde_json::from_str(
            r#"{"settings_version":2,"hover":"Sideways","style":7,"pomodoro":{"focus_min":"x"},"huds":{"volume":false}}"#,
        )
        .unwrap();
        assert_eq!(s.hover, HoverOpen::Normal);
        assert_eq!(s.style, Style::Classic);
        assert_eq!(s.pomodoro.focus_min, 25);
        assert!(!s.huds.volume && s.huds.brightness);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":1,"minimal":true}"#).unwrap();
        assert!(s.minimal);
        assert_eq!(s.water.goal_ml, 1500);
        assert_eq!(s.monitor, MonitorChoice::Primary);
        assert!(!s.follow_rusty_skin, "un archivo de antes no sigue la skin de Rusty Files");
        let s: Settings = serde_json::from_str(r#"{"follow_rusty_skin":true}"#).unwrap();
        assert!(s.follow_rusty_skin);
        let s: Settings = serde_json::from_str(r#"{"follow_rusty_skin":"sí"}"#).unwrap();
        assert!(!s.follow_rusty_skin, "un valor ilegible toma el de serie");
    }

    #[test]
    fn v5_file_keeps_devices_off() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":5,"notices":{"headphones":false}}"#).unwrap();
        let s = s.sanitized();
        assert!(!s.devices.enabled);
        assert!(s.devices.in_bar && s.devices.low_alert);
        assert_eq!(s.devices.low_threshold, 15);
        assert!(!s.pages.devices);
        let n = needs(&s);
        assert!(!n.devices);
        assert_eq!(n.bluetooth, s.notices.headphones);
        assert_eq!(s.settings_version, 6);
    }

    #[test]
    fn v5_order_gets_devices_last() {
        let s: Settings =
            serde_json::from_str(r#"{"settings_version":5,"pages":{"order":["todo","music","pomodoro","water","shelf","apps"]}}"#).unwrap();
        assert_eq!(s.pages.order.keys().first(), Some(&"todo"));
        assert_eq!(s.pages.order.keys().last(), Some(&"clipboard"));
        assert_eq!(s.pages.order.keys()[5], "devices");
    }

    #[test]
    fn a_file_from_the_apps_drawer_era_loads_without_it() {
        // D146: el cajón de aplicaciones se quitó. Su página, su interruptor
        // y su lista se ignoran al leer y no vuelven a escribirse.
        let s: Settings = serde_json::from_str(
            r#"{"settings_version":6,"pages":{"apps":true,"shelf":false,"order":["apps","todo","music"]},
                "apps":{"items":[{"path":"C:\\x\\A.lnk","name":"A"}]}}"#,
        )
        .unwrap();
        let s = s.sanitized();
        assert!(!s.pages.shelf, "lo demás de la página se conserva");
        assert_eq!(s.pages.order.keys()[..2], ["todo", "music"]);
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("apps"), "{json}");
    }

    #[test]
    fn a_file_without_the_clipboard_gets_it_on_and_unsaved() {
        // D142: la página nueva aparece encendida y al final; el historial
        // no se guarda en disco hasta que se pida.
        let s: Settings = serde_json::from_str(r#"{"settings_version":6,"pages":{"music":true}}"#).unwrap();
        let s = s.sanitized();
        assert!(s.pages.clipboard);
        assert!(!s.keep_clipboard);
        assert!(needs(&s).clipboard);
        let mut off = s.clone();
        off.pages.clipboard = false;
        assert!(!needs(&off).clipboard, "apagada, nadie escucha el portapapeles");
        let s: Settings = serde_json::from_str(r#"{"pages":{"clipboard":"x"},"keep_clipboard":3}"#).unwrap();
        assert!(s.pages.clipboard && !s.keep_clipboard, "lo imposible toma el de serie");
    }

    #[test]
    fn threshold_is_clamped() {
        let mut s = Settings::default();
        s.devices.low_threshold = 2;
        assert_eq!(s.clone().sanitized().devices.low_threshold, 5);
        s.devices.low_threshold = 90;
        assert_eq!(s.sanitized().devices.low_threshold, 50);
    }

    #[test]
    fn hidden_ids_are_cleaned() {
        let mut s = Settings::default();
        s.devices.hidden = vec!["ctr:a".into(), "".into(), "ctr:a".into(), "ctr:b".into()];
        assert_eq!(s.sanitized().devices.hidden, vec!["ctr:a".to_string(), "ctr:b".to_string()]);
    }

    #[test]
    fn devices_need_bluetooth() {
        let mut s = Settings::default();
        s.notices.headphones = false;
        s.devices.enabled = true;
        let n = needs(&s);
        assert!(n.devices && n.bluetooth);
    }

    #[test]
    fn round_trip_v6() {
        let mut s = Settings::default();
        s.devices.enabled = true;
        s.devices.hidden = vec!["hid:046D:C52B".into()];
        s.pages.devices = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn round_trips_through_json() {
        let mut s = Settings::default();
        s.monitor = MonitorChoice::Named(r"\\.\DISPLAY2".into());
        s.language = Language::Es;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn a_file_from_a_newer_version_is_recognised() {
        let s: Settings = serde_json::from_str(r#"{"settings_version":7,"future_field":true}"#).unwrap();
        assert!(s.from_a_newer_version());
        assert!(!Settings::default().from_a_newer_version());
        // Sanear no borra la evidencia antes de que la app decida no escribir.
        assert!(!s.clone().sanitized().from_a_newer_version());
    }
}
