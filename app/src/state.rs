//! Estado compartido entre la app, las páginas y las actividades (sección 5.4 del diseño).

use crate::commands::Command;
use crate::events::LyricsResult;
use crate::gfx::Image;
use crate::pages::PageKind;
use notchi_core::datetime::LocalDateTime;
use notchi_core::geom::Color;
use notchi_core::lrc::Lyrics;
use notchi_core::nowplaying::{media_kind, MediaKind};
use notchi_core::pomodoro::Pomodoro;
use notchi_core::settings::Settings;
use notchi_core::store::Store;
use notchi_core::timeline::Timeline;

/// Lo que el notch muestra ahora mismo.
#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)] // Rest y Hud llegan en planes posteriores
pub enum Mode {
    /// Reposo: la mascota "Bolitas" en vez del cerrado (D101).
    Rest,
    /// Cerrado: reloj, batería, ecualizador.
    Closed,
    /// Abierto en una página.
    Open(PageKind),
    /// Letras: submodo de Música a 520 dp (plan posterior).
    Lyrics,
    /// Un aviso breve: de momento, el recordatorio de agua.
    Peek(PeekKind),
    /// Un HUD de teclado (plan posterior).
    Hud(HudKind),
    /// El planificador: el notch crece hasta `AppState::planner_size` y la
    /// ventana se agranda mientras está abierto (D62).
    Planner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PeekKind {
    /// Toca beber (D52): con botón Drink, dura `PEEK_S`.
    Water,
    /// "Time's up" de una tarea (spec 6.4, D75): Snooze y Done.
    Task(u64),
    /// "¿Iniciar Notchi con Windows?", una vez, como complemento de Rusty
    /// Files (D148): No y Sí.
    AskAutostart,
    /// El cargador entró (`charging`) o salió, con el porcentaje si se sabe.
    Charger { charging: bool, percent: Option<u8> },
    /// Unos auriculares Bluetooth se conectaron.
    Headphones { name: String, battery: Option<u8> },
    /// Internet se perdió o volvió (`name`: la Wi-Fi; None con cable).
    Network { online: bool, name: Option<String> },
    /// Un dispositivo bajó del umbral de batería (spec de dispositivos, 6.4).
    LowBattery {
        name: String,
        kind: notchi_core::devices::DeviceKind,
        percent: u8,
    },
}

/// Un HUD compacto de 220×36 (spec de avisos y HUDs, 5.2; D92).
#[derive(Clone, Debug, PartialEq)]
pub enum HudKind {
    Volume {
        level: u8,
        muted: bool,
    },
    Brightness(u8),
    CapsLock(bool),
    /// El nombre corto ("SPA") y el de la distribución ("Spanish").
    Language {
        short: String,
        layout: String,
    },
}

/// Estado de energía del PC (batería y cargador).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub percent: Option<u8>,
    /// La batería se está cargando (el rayo del anillo).
    pub charging: bool,
    pub has_battery: bool,
    /// El cargador está enchufado (`ACLineStatus`), cargue o no: con la
    /// batería llena o un límite de carga, `charging` se apaga (D89).
    pub ac_online: bool,
}

/// La sesión multimedia que el notch muestra (sección 5.7 del diseño).
#[derive(Clone, Debug)]
pub struct MediaSession {
    /// AUMID o nombre del exe que informa a los controles multimedia.
    pub app_id: String,
    /// Nombre legible del reproductor ("Spotify", "YouTube").
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art: Option<Image>,
    /// Color de acento sacado de la carátula.
    pub art_color: Option<Color>,
    pub timeline: Timeline,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
    /// La app informa que es un vídeo (los navegadores Chromium no lo hacen).
    pub reported_video: bool,
    /// Suena sin título: `title` es el nombre de la app (D160).
    pub untitled: bool,
    /// Viene detrás de un vídeo de la misma app y aún no se sabe su miniatura:
    /// mientras, se enseña como vídeo, para no cambiar dos veces de disposición.
    pub video_pending: bool,
    /// Identifica la canción: carátulas y letras que lleguen tarde para otra
    /// clave se descartan.
    pub track_key: String,
}

impl MediaSession {
    /// La identidad de una canción: título y artista. El álbum no cuenta
    /// (O28, D122): YouTube Music lo publica un momento después, y con él en
    /// la clave la canción "cambiaba" (carátula decodificada dos veces, la
    /// letra pedida de nuevo).
    pub fn make_track_key(title: &str, artist: &str, _album: &str) -> String {
        format!("{}\u{1}{}", title.trim(), artist.trim())
    }

    pub fn is_playing(&self) -> bool {
        self.timeline.playing
    }

    /// Si se enseña como un vídeo (D156). La miniatura llega después que el
    /// título, y con ella puede pasar de canción a vídeo.
    pub fn is_video(&self) -> bool {
        let art = self.art.as_ref().map(|a| (a.width, a.height));
        self.video_pending || media_kind(self.reported_video, art) == MediaKind::Video
    }
}

/// En qué punto está la búsqueda de la letra de la canción actual.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LyricsStatus {
    #[default]
    Idle,
    Loading,
    Found,
    Instrumental,
    NotFound,
    Error(String),
}

/// La letra de la canción actual (sección 5.8 del diseño).
#[derive(Clone, Debug, Default)]
pub struct LyricsState {
    pub track_key: String,
    pub status: LyricsStatus,
    pub lyrics: Option<Lyrics>,
    /// De dónde salió ("LRCLIB").
    #[allow(dead_code)] // va en el `Debug` del log; la interfaz aún no lo muestra (D23)
    pub source: String,
}

/// Volumen maestro de Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeState {
    /// 0..=1.
    pub level: f32,
    pub muted: bool,
    /// Ya se recibió un primer informe.
    pub known: bool,
}

/// Aplica un informe de la sesión multimedia. Devuelve `true` si cambió la
/// canción (o apareció o desapareció la sesión): entonces la letra se
/// reinicia; la carátula se conserva solo si es la misma canción.
pub fn apply_media(st: &mut AppState, session: Option<MediaSession>) -> bool {
    let changed = match (&st.media, &session) {
        (None, None) => false,
        (Some(a), Some(b)) => a.track_key != b.track_key,
        _ => true,
    };
    match (st.media.take(), session) {
        (Some(old), Some(mut new)) if !changed => {
            if new.art.is_none() {
                new.art = old.art;
                new.art_color = old.art_color;
                new.video_pending = old.video_pending;
            }
            st.media = Some(new);
        }
        (Some(old), Some(mut new)) => {
            // Solo si había una miniatura a la vista (o ya se le guardaba el sitio).
            let held = old.is_video() && (old.art.is_some() || old.video_pending);
            new.video_pending = new.art.is_none() && old.app_id == new.app_id && held;
            st.media = Some(new);
        }
        (_, new) => st.media = new,
    }
    if changed {
        st.lyrics = LyricsState::default();
    }
    changed
}

/// Carátula para `track_key`: solo entra si sigue siendo la canción actual.
pub fn apply_art(st: &mut AppState, track_key: &str, art: Option<Image>) {
    if let Some(m) = st.media.as_mut().filter(|m| m.track_key == track_key) {
        m.art_color = art.as_ref().map(|a| a.accent_color().for_island_accent());
        m.art = art;
        m.video_pending = false;
    }
}

/// Resultado de la búsqueda de letra para `track_key`: solo entra si sigue
/// siendo la canción actual.
pub fn apply_lyrics(st: &mut AppState, track_key: &str, result: LyricsResult) {
    if st.media.as_ref().is_none_or(|m| m.track_key != track_key) {
        return;
    }
    let (status, lyrics, source) = match result {
        LyricsResult::Found { lyrics, source } => (LyricsStatus::Found, Some(lyrics), source),
        LyricsResult::Instrumental => (LyricsStatus::Instrumental, None, String::new()),
        LyricsResult::NotFound => (LyricsStatus::NotFound, None, String::new()),
        LyricsResult::Error(e) => (LyricsStatus::Error(e), None, String::new()),
    };
    st.lyrics = LyricsState {
        track_key: track_key.to_string(),
        status,
        lyrics,
        source,
    };
}

/// Estado transitorio de las páginas (desplazamientos, campos de texto…).
#[derive(Debug, Default)]
pub struct PageUiState {
    pub header: crate::pages::header::HeaderUi,
    pub music: crate::pages::music::MusicUi,
    pub lyrics: crate::pages::lyrics::LyricsUi,
    pub todo: crate::pages::todo::TodoUi,
    pub planner: crate::pages::planner::PlannerUi,
    pub shelf: crate::pages::shelf::ShelfUi,
    pub clipboard: crate::pages::clipboard::ClipUi,
}

pub struct AppState {
    pub settings: Settings,
    pub store: Store,
    pub power: PowerState,
    pub page: PageKind,
    pub ui: PageUiState,
    pub cmds: Vec<Command>,
    /// Sube con cada cambio de `store` que se guarda o de `external`: las vistas calculadas
    /// de las tareas se rehacen solo entonces (O25).
    pub store_rev: u64,
    /// Lo que mide el texto del notch cerrado con la fecha (D126): lo apunta
    /// el dibujo y lo usa la geometría del frame siguiente.
    pub closed_text_w: f32,
    /// Segundos monotónicos del frame actual.
    pub now: f64,
    /// Hora local del frame actual.
    pub local: LocalDateTime,
    /// Reloj de pared del frame actual (segundos Unix), el del Pomodoro.
    pub wall: f64,
    /// El Pomodoro (no se guarda entre arranques, D43).
    pub pomodoro: Pomodoro,
    /// Lo que dice la clave Run (None hasta que se lee).
    pub autostart: Option<bool>,
    /// La sesión multimedia activa, si hay.
    pub media: Option<MediaSession>,
    pub lyrics: LyricsState,
    pub volume: VolumeState,
    /// Tamaño del planificador en dp: 760×460, o menos si no cabe en el área
    /// de trabajo del monitor (lo calcula `layout_surface`).
    pub planner_size: (f32, f32),
    /// Lo que se sabe de cada ruta del Shelf (tamaño, carpeta, si falta),
    /// por ruta tal como está guardada; vacío hasta que el trabajador
    /// contesta.
    pub shelf_info: std::collections::HashMap<String, notchi_core::shelf::PathInfo>,
    /// Un arrastre de archivos está sobre el notch: lo que pasaría al
    /// soltarlo (la página Shelf enseña la zona de soltar, D83).
    pub drop_zone: Option<notchi_core::shelf::DropVerdict>,
    /// La mascota, mientras el notch está en reposo (D101).
    pub mascot: Option<notchi_core::mascot::Mascot>,
    /// La batería de los dispositivos, unidas sus fuentes.
    pub devices: notchi_core::devices::DeviceBook,
    /// Qué dispositivos ya avisaron de batería baja.
    pub low_battery: notchi_core::devices::alert::LowBatteryWatch,
    /// Cuándo se pidió la última ronda de lecturas (segundos monótonos).
    pub devices_round_s: Option<f64>,
    /// Miniaturas del Shelf por ruta: la ruta está desde que se pide, con
    /// None mientras se espera o si no hay miniatura (D84).
    pub shelf_thumbs: std::collections::HashMap<String, Option<Image>>,
    /// El historial del portapapeles (D142): en memoria; en `clipboard.json`
    /// solo con `keep_clipboard`.
    pub clips: notchi_core::cliphist::ClipHistory,
    /// Lo de Google Calendar y TickTick; solo en memoria.
    pub external: notchi_core::external::External,
    /// Cómo van esas cuentas, para la ventana de ajustes.
    pub calendars: crate::services::calendar::CalendarView,
}

impl AppState {
    /// Olvida los dispositivos (al apagar su batería): sin anillos fantasma
    /// al volver a encenderla.
    pub fn forget_devices(&mut self) {
        self.devices.clear();
        self.low_battery = Default::default();
        self.devices_round_s = None;
    }

    pub fn new(settings: Settings, store: Store) -> Self {
        let page = PageKind::from_key(&store.last_page).unwrap_or(PageKind::Music);
        // La página guardada puede estar apagada (D104).
        let page = crate::pages::next_enabled_page(page, &settings.pages);
        let pomodoro = Pomodoro::new(settings.pomodoro.clone());
        Self {
            settings,
            store,
            power: PowerState::default(),
            page,
            ui: PageUiState::default(),
            cmds: Vec::new(),
            store_rev: 0,
            closed_text_w: 0.0,
            now: 0.0,
            local: LocalDateTime::default(),
            wall: 0.0,
            pomodoro,
            autostart: None,
            media: None,
            lyrics: LyricsState::default(),
            volume: VolumeState::default(),
            planner_size: (crate::pages::PLANNER_W, crate::pages::PLANNER_H),
            shelf_info: std::collections::HashMap::new(),
            drop_zone: None,
            mascot: None,
            devices: Default::default(),
            low_battery: Default::default(),
            devices_round_s: None,
            shelf_thumbs: std::collections::HashMap::new(),
            clips: Default::default(),
            external: Default::default(),
            calendars: Default::default(),
        }
    }

    pub fn cmd(&mut self, c: Command) {
        self.cmds.push(c);
    }

    /// Guardar los datos pronto (con debounce).
    #[allow(dead_code)] // usado por To-do, Agua y Shelf
    pub fn save(&mut self) {
        self.cmds.push(Command::SaveStore);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::LyricsResult;
    use crate::gfx::ImageData;
    use notchi_core::lrc::Lyrics;

    #[test]
    fn startup_page_skips_a_turned_off_page() {
        let mut settings = Settings::default();
        settings.pages.water = false;
        let store = Store {
            last_page: "water".into(),
            ..Store::default()
        };
        assert_eq!(AppState::new(settings, store).page, PageKind::Shelf);
    }

    fn session(title: &str, artist: &str) -> MediaSession {
        MediaSession {
            app_id: "Spotify.exe".into(),
            app_name: "Spotify".into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            art: None,
            art_color: None,
            timeline: Timeline::default(),
            can_prev: true,
            can_next: true,
            can_play_pause: true,
            can_seek: true,
            reported_video: false,
            untitled: false,
            video_pending: false,
            track_key: MediaSession::make_track_key(title, artist, ""),
        }
    }

    /// Una imagen negra de `w`×`h`.
    fn art(w: u32, h: u32) -> Option<Image> {
        Some(ImageData::new(w, h, vec![0; (w * h * 4) as usize]))
    }

    #[test]
    fn a_wide_thumbnail_turns_the_session_into_a_video() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        assert!(!st.media.as_ref().unwrap().is_video());
        apply_art(&mut st, &a.track_key, art(110, 62));
        assert!(st.media.as_ref().unwrap().is_video());
        // Un informe nuevo de la misma pista no lo devuelve a música.
        apply_media(&mut st, Some(a));
        assert!(st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn the_next_video_does_not_flash_as_a_song() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        apply_art(&mut st, &session("A", "X").track_key, art(110, 62));
        // La siguiente de la misma app sigue como vídeo hasta saberse...
        let b = session("B", "X");
        apply_media(&mut st, Some(b.clone()));
        assert!(st.media.as_ref().unwrap().is_video());
        apply_media(&mut st, Some(b.clone()));
        assert!(st.media.as_ref().unwrap().is_video(), "otro informe de la misma");
        // ...y con su carátula cuadrada es una canción.
        apply_art(&mut st, &b.track_key, art(62, 62));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_video_without_thumbnail_leaves_nothing_to_hold() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let mut a = session("A", "X");
        a.reported_video = true;
        apply_media(&mut st, Some(a));
        // La anterior no enseñaba miniatura: no hay sitio que guardar.
        apply_media(&mut st, Some(session("B", "X")));
        assert!(!st.media.as_ref().unwrap().video_pending);
    }

    #[test]
    fn a_track_without_art_after_a_video_is_a_song() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        apply_art(&mut st, &session("A", "X").track_key, art(110, 62));
        let b = session("B", "X");
        apply_media(&mut st, Some(b.clone()));
        apply_art(&mut st, &b.track_key, None);
        assert!(!st.media.as_ref().unwrap().is_video());
        // Y la de otra app nunca hereda.
        apply_art(&mut st, &b.track_key, art(110, 62));
        let mut c = session("C", "X");
        c.app_id = "otra.exe".into();
        apply_media(&mut st, Some(c));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_song_with_the_last_videos_thumbnail_is_corrected() {
        // Algunos reproductores publican primero la miniatura anterior.
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        apply_media(&mut st, Some(a.clone()));
        apply_art(&mut st, &a.track_key, art(110, 62));
        apply_art(&mut st, &a.track_key, art(62, 62));
        assert!(!st.media.as_ref().unwrap().is_video());
    }

    #[test]
    fn a_reported_video_needs_no_thumbnail() {
        let mut v = session("A", "X");
        v.reported_video = true;
        assert!(v.is_video());
        v.art = art(62, 62);
        assert!(v.is_video());
    }

    #[test]
    fn a_new_track_resets_lyrics_and_keeps_art_only_for_the_same_track() {
        let mut st = AppState::new(Settings::default(), Store::default());
        let a = session("A", "X");
        assert!(apply_media(&mut st, Some(a.clone())));
        apply_art(&mut st, &a.track_key, Some(ImageData::new(1, 1, vec![0, 0, 0, 255])));
        assert!(st.media.as_ref().unwrap().art.is_some());
        // Misma canción, informe nuevo sin carátula: la conserva.
        assert!(!apply_media(&mut st, Some(session("A", "X"))));
        assert!(st.media.as_ref().unwrap().art.is_some());
        // Otra canción: carátula y letra fuera.
        st.lyrics.status = LyricsStatus::Found;
        assert!(apply_media(&mut st, Some(session("B", "X"))));
        assert!(st.media.as_ref().unwrap().art.is_none());
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
    }

    #[test]
    fn an_album_that_arrives_late_is_the_same_song() {
        assert_eq!(
            MediaSession::make_track_key("A", "X", "Álbum"),
            MediaSession::make_track_key("A", "X", "")
        );
        assert_ne!(
            MediaSession::make_track_key("A", "X", ""),
            MediaSession::make_track_key("A", "Y", "")
        );
    }

    #[test]
    fn late_art_and_lyrics_for_an_old_track_are_dropped() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("B", "X")));
        let old = MediaSession::make_track_key("A", "X", "");
        apply_art(&mut st, &old, Some(ImageData::new(1, 1, vec![0; 4])));
        assert!(st.media.as_ref().unwrap().art.is_none());
        apply_lyrics(
            &mut st,
            &old,
            LyricsResult::Found {
                lyrics: Lyrics::plain("la\nla\nla\nla"),
                source: "LRCLIB".into(),
            },
        );
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
        // Para la canción actual sí entra.
        let cur = st.media.as_ref().unwrap().track_key.clone();
        apply_lyrics(&mut st, &cur, LyricsResult::Instrumental);
        assert_eq!(st.lyrics.status, LyricsStatus::Instrumental);
    }

    #[test]
    fn nothing_playing_clears_everything() {
        let mut st = AppState::new(Settings::default(), Store::default());
        apply_media(&mut st, Some(session("A", "X")));
        st.lyrics.status = LyricsStatus::Loading;
        assert!(apply_media(&mut st, None));
        assert!(st.media.is_none() && st.lyrics.lyrics.is_none());
        assert_eq!(st.lyrics.status, LyricsStatus::Idle);
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;
    use notchi_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};

    #[test]
    fn forget_devices_clears_all() {
        let mut st = AppState::new(Settings::default(), Store::default());
        st.devices.upsert(
            DeviceReading {
                id: DeviceId("ctr:x".into()),
                source: Source::Vendor,
                name: "X".into(),
                kind: DeviceKind::Mouse,
                battery: Some(Battery {
                    percent: 5,
                    charging: None,
                }),
                asleep: false,
            },
            1.0,
        );
        st.devices_round_s = Some(1.0);
        st.forget_devices();
        assert!(st.devices.all().is_empty());
        assert_eq!(st.devices_round_s, None);
    }
}
