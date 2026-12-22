//! Metadatos tal como los reproductores los informan a los controles
//! multimedia de Windows: qué controles ofrece el notch y qué sesiones son un
//! navegador.

/// Controles de transporte: lo que un reproductor informa a los controles
/// multimedia de Windows, y lo que el notch ofrece para él.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub prev: bool,
    pub next: bool,
    pub play_pause: bool,
    pub seek: bool,
}

/// Lo que el notch ofrece para un reproductor que informa `reported`. Saltar
/// dentro de la canción necesita una duración conocida.
pub fn notch_controls(reported: Controls, has_duration: bool) -> Controls {
    Controls {
        seek: reported.seek && has_duration,
        ..reported
    }
}

/// Lo que suena: una canción o un vídeo. Decide la disposición de la pestaña.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaKind {
    #[default]
    Music,
    Video,
}

/// Desde qué proporción (ancho / alto) una miniatura es de vídeo.
pub const VIDEO_ART_RATIO: f32 = 1.5;

/// Si una imagen de `w`×`h` es apaisada como la de un vídeo.
pub fn is_wide_art(w: u32, h: u32) -> bool {
    h > 0 && w as f32 / h as f32 >= VIDEO_ART_RATIO
}

/// Si suena una canción o un vídeo (D156). `reported_video`: la app dice que
/// es un vídeo; los navegadores Chromium dicen siempre "música", así que
/// también cuenta la miniatura (`art`: ancho y alto en píxeles).
pub fn media_kind(reported_video: bool, art: Option<(u32, u32)>) -> MediaKind {
    if reported_video || art.is_some_and(|(w, h)| is_wide_art(w, h)) {
        MediaKind::Video
    } else {
        MediaKind::Music
    }
}

/// La segunda línea de un vídeo: el canal y la app, o lo que haya.
pub fn video_line(artist: &str, app: &str) -> String {
    match (artist.trim(), app.trim()) {
        ("", app) => app.to_string(),
        (artist, "") => artist.to_string(),
        (artist, app) => format!("{artist} · {app}"),
    }
}

/// Si `app_id` es un navegador web (sus pestañas informan títulos de vídeo con
/// el canal como artista). Las web apps instaladas desde un navegador
/// (`…_crx_…`, p. ej. YouTube Music) informan metadatos correctos y no cuentan.
pub fn is_browser(app_id: &str) -> bool {
    let id = app_id.trim().to_ascii_lowercase();
    if id.contains("_crx_") {
        return false;
    }
    is_firefox_hash(&id) || BROWSERS.iter().any(|b| id.contains(b))
}

/// La velocidad a la que avanza lo que suena. Un navegador que carga sigue
/// diciendo "reproduciendo", pero a 0: la barra se queda quieta (D162). De los
/// demás no se cree el 0, que puede ser un dato sin rellenar.
pub fn playback_rate(reported: Option<f64>, app_id: &str) -> f64 {
    match reported {
        Some(r) if r.is_finite() && r > 0.0 => r,
        Some(0.0) if is_browser(app_id) || app_id.to_ascii_lowercase().contains("_crx_") => 0.0,
        _ => 1.0,
    }
}

const BROWSERS: [&str; 7] = ["chrome", "msedge", "microsoftedge", "brave", "opera", "firefox", "vivaldi"];

/// Firefox registra un hash hexadecimal de 16 cifras de su ruta de instalación.
fn is_firefox_hash(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Una ventana del escritorio: su título, su programa (sin carpeta ni `.exe`)
/// y el identificador de app que lleva puesto, si lleva.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInfo {
    pub title: String,
    pub exe_stem: String,
    pub app_id: String,
}

/// El índice de la ventana que reproduce `media_title` en la app `app_id`
/// (D159). `windows` va de arriba abajo: gana la que lleva el título del vídeo
/// y, si ninguna lo lleva (está en una pestaña de fondo), la primera de la app.
pub fn pick_window(windows: &[WindowInfo], app_id: &str, media_title: &str) -> Option<usize> {
    let id = app_id.trim().to_lowercase();
    if id.is_empty() {
        return None;
    }
    let file = id.rsplit(['\\', '/']).next().unwrap_or(&id);
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    let of_app = |w: &WindowInfo| {
        let exe = w.exe_stem.to_lowercase();
        let own = w.app_id.to_lowercase();
        // Una web app instalada corre en el navegador, pero no es él.
        if own == id || own.contains("_crx_") {
            return own == id;
        }
        exe == stem
            || (exe == "firefox" && is_firefox_hash(&id))
            || (is_browser(app_id) && BROWSERS.contains(&exe.as_str()) && id.contains(&exe))
    };
    let title = media_title.trim();
    let with_title = windows
        .iter()
        .position(|w| !title.is_empty() && of_app(w) && w.title.contains(title));
    with_title.or_else(|| windows.iter().position(of_app))
}

/// El sitio que reproduce una pestaña, juzgado por el título de la ventana del
/// navegador ("Paper Boats - YouTube - Google Chrome"); los controles
/// multimedia solo nombran el navegador. Solo cuenta una ventana que también
/// muestre `media_title`, para que otra ventana con YouTube abierto no
/// etiquete audio ajeno.
pub fn site_from_window_title(window_title: &str, media_title: &str) -> Option<&'static str> {
    let media_title = media_title.trim();
    if media_title.is_empty() || !window_title.contains(media_title) {
        return None;
    }
    if window_title.contains(" - YouTube Music") {
        Some("YouTube Music")
    } else if window_title.contains(" - YouTube") {
        Some("YouTube")
    } else {
        None
    }
}

/// Segundos que el notch sigue enseñando la canción anterior cuando el
/// reproductor deja de informar una: al pasar de canción muchos dejan el
/// título vacío (o la sesión desaparece) un momento antes de dar la nueva.
pub const NOTHING_GRACE_S: f64 = 1.5;

/// La espera antes de decir "No suena nada" (D117).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NothingGrace {
    since: Option<f64>,
}

impl NothingGrace {
    /// El reproductor no informa ninguna canción en `now`; `showing` dice si
    /// el notch enseña una. True cuando toca dejar de enseñarla: enseguida si
    /// no había ninguna, o tras [`NOTHING_GRACE_S`] seguidos sin canción.
    pub fn nothing(&mut self, now: f64, showing: bool) -> bool {
        if !showing {
            self.since = None;
            return true;
        }
        let since = *self.since.get_or_insert(now);
        if now - since >= NOTHING_GRACE_S {
            self.since = None;
            return true;
        }
        false
    }

    /// Volvió a haber canción: se olvida la espera.
    pub fn something(&mut self) {
        self.since = None;
    }

    /// Cuándo vence la espera en marcha, si la hay.
    pub fn deadline(&self) -> Option<f64> {
        self.since.map(|s| s + NOTHING_GRACE_S)
    }
}

/// La espera antes de enseñar con el nombre de su app algo que suena sin
/// título (D160). Al pasar de canción muchos reproductores dejan el título
/// vacío un momento: eso no cuenta (D117).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UntitledGrace {
    since: Option<f64>,
}

impl UntitledGrace {
    /// La sesión no tiene título en `now`. True cuando toca enseñarla con el
    /// nombre de la app: tras [`NOTHING_GRACE_S`] sonando así o si ya se
    /// enseñaba (`shown`), aunque esté en pausa.
    pub fn untitled(&mut self, now: f64, playing: bool, shown: bool) -> bool {
        if shown {
            return true;
        }
        if !playing {
            self.since = None;
            return false;
        }
        now - *self.since.get_or_insert(now) >= NOTHING_GRACE_S
    }

    /// Hay título, o la sesión es otra: se olvida la espera.
    pub fn titled(&mut self) {
        self.since = None;
    }

    /// Cuándo vence la espera en marcha, si la hay.
    pub fn deadline(&self) -> Option<f64> {
        self.since.map(|s| s + NOTHING_GRACE_S)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_line_names_the_channel_and_the_app() {
        assert_eq!(video_line("Rutas Lentas", "Edge"), "Rutas Lentas · Edge");
        assert_eq!(video_line("  ", "Edge"), "Edge");
        assert_eq!(video_line("Rutas Lentas", ""), "Rutas Lentas");
    }

    #[test]
    fn finds_the_window_that_plays() {
        let w = |title: &str, exe: &str, id: &str| WindowInfo {
            title: title.into(),
            exe_stem: exe.into(),
            app_id: id.into(),
        };
        const PLAYER: &str = "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic";
        let ws = [
            w("Correo - Edge", "msedge", ""),
            w("Mi vídeo - YouTube - Edge", "msedge", ""),
            w("Mi vídeo - notas", "notepad", ""),
            w("Reproductor", "ApplicationFrameHost", PLAYER),
            w("Otra cosa", "firefox", ""),
        ];
        assert_eq!(pick_window(&ws, "MSEdge", "Mi vídeo"), Some(1), "la del título, no la primera");
        assert_eq!(pick_window(&ws, "MSEdge", "Otro"), Some(0), "sin título, la primera de la app");
        assert_eq!(pick_window(&ws, "MSEdge", ""), Some(0));
        assert_eq!(pick_window(&ws, "msedge.exe", "Mi vídeo"), Some(1));
        assert_eq!(pick_window(&ws, r"C:\Program Files\Edge\msedge.exe", "Mi vídeo"), Some(1));
        assert_eq!(pick_window(&ws, PLAYER, "x"), Some(3));
        assert_eq!(pick_window(&ws, "308046B0AF4A39CB", "x"), Some(4), "Firefox informa un hash");
        assert_eq!(pick_window(&ws, "Spotify.exe", "Mi vídeo"), None, "nunca la de otra app");
        assert_eq!(pick_window(&ws, "", "Mi vídeo"), None);
        // Opera informa un identificador largo que lleva su nombre dentro.
        let opera = [w("Mi vídeo - Opera", "opera", "")];
        assert_eq!(pick_window(&opera, "OperaSoftware.OperaWebBrowser.1700", "Mi vídeo"), Some(0));
    }

    #[test]
    fn only_a_browser_can_say_it_is_stalled() {
        assert_eq!(playback_rate(Some(0.0), "MSEdge"), 0.0);
        assert_eq!(playback_rate(Some(0.0), "MSEdge._crx_abc"), 0.0);
        assert_eq!(playback_rate(Some(0.0), "Spotify.exe"), 1.0);
        assert_eq!(playback_rate(Some(1.5), "Spotify.exe"), 1.5);
        assert_eq!(playback_rate(None, "MSEdge"), 1.0);
        assert_eq!(playback_rate(Some(f64::NAN), "MSEdge"), 1.0);
        assert_eq!(playback_rate(Some(-1.0), "MSEdge"), 1.0);
    }

    #[test]
    fn what_plays_untitled_is_shown_after_the_grace() {
        let mut g = UntitledGrace::default();
        assert!(!g.untitled(10.0, true, false), "el hueco entre dos canciones");
        assert_eq!(g.deadline(), Some(10.0 + NOTHING_GRACE_S));
        assert!(!g.untitled(11.0, true, false));
        assert!(g.untitled(11.5, true, false), "sigue sonando sin título");
        // Ya enseñado, se queda en pausa: si no, no se podría reanudar.
        assert!(g.untitled(20.0, false, true));
    }

    #[test]
    fn a_pause_or_a_title_restarts_the_untitled_grace() {
        let mut g = UntitledGrace::default();
        g.untitled(10.0, true, false);
        assert!(!g.untitled(11.0, false, false), "parado no cuenta");
        assert_eq!(g.deadline(), None);
        assert!(!g.untitled(12.0, true, false), "empieza de nuevo");
        g.titled();
        assert_eq!(g.deadline(), None);
        assert!(!g.untitled(14.0, true, false));
    }

    #[test]
    fn a_web_app_is_not_the_browser() {
        let ws = [
            WindowInfo {
                title: "Mi vídeo".into(),
                exe_stem: "msedge".into(),
                app_id: "msedge._crx_abc".into(),
            },
            WindowInfo {
                title: "Correo - Edge".into(),
                exe_stem: "msedge".into(),
                app_id: String::new(),
            },
        ];
        assert_eq!(pick_window(&ws, "MSEdge", "Mi vídeo"), Some(1));
        assert_eq!(pick_window(&ws, "MSEdge._crx_abc", "Mi vídeo"), Some(0));
    }

    #[test]
    fn a_video_is_told_by_the_app_or_by_a_wide_thumbnail() {
        assert_eq!(media_kind(true, None), MediaKind::Video, "sin miniatura, manda la app");
        assert_eq!(media_kind(true, Some((300, 300))), MediaKind::Video);
        assert_eq!(media_kind(false, Some((1280, 720))), MediaKind::Video);
        assert_eq!(media_kind(false, Some((150, 83))), MediaKind::Video, "la de YouTube en Edge");
        assert_eq!(media_kind(false, Some((110, 62))), MediaKind::Video, "también ya reducida");
        assert_eq!(media_kind(false, Some((640, 480))), MediaKind::Music, "4:3 no llega a 1,5");
        assert_eq!(media_kind(false, Some((300, 300))), MediaKind::Music);
        assert_eq!(media_kind(false, Some((720, 1280))), MediaKind::Music, "vertical");
        assert_eq!(media_kind(false, Some((100, 0))), MediaKind::Music);
        assert_eq!(media_kind(false, None), MediaKind::Music);
    }

    #[test]
    fn seeking_needs_a_known_length() {
        let all = Controls {
            prev: true,
            next: true,
            play_pause: true,
            seek: true,
        };
        assert_eq!(notch_controls(all, true), all);
        assert_eq!(notch_controls(all, false), Controls { seek: false, ..all });
        let reported = Controls {
            prev: false,
            next: true,
            play_pause: true,
            seek: false,
        };
        assert_eq!(notch_controls(reported, true), reported);
    }

    #[test]
    fn recognises_browsers() {
        for id in [
            "Chrome",
            "MSEdge",
            "308046B0AF4A39CB",
            "Brave",
            "Opera",
            "C:\\Apps\\Vivaldi\\vivaldi.exe",
        ] {
            assert!(is_browser(id), "{id}");
        }
        for id in [
            "Spotify.exe",
            "Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod",
            "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
        ] {
            assert!(!is_browser(id), "{id}");
        }
    }

    #[test]
    fn names_the_site_from_the_window_title() {
        let t = "The Lanterns - Paper Boats (Official Video)";
        assert_eq!(
            site_from_window_title(&format!("(2) {t} - YouTube - Google Chrome"), t),
            Some("YouTube")
        );
        assert_eq!(
            site_from_window_title(&format!("{t} - YouTube and 3 more pages - Personal - Microsoft\u{200b} Edge"), t),
            Some("YouTube")
        );
        assert_eq!(
            site_from_window_title("Paper Boats - YouTube Music - Google Chrome", "Paper Boats"),
            Some("YouTube Music")
        );
        // Otra pestaña o sitio delante, o sin título que comparar.
        assert_eq!(site_from_window_title("Other Video - YouTube - Google Chrome", t), None);
        assert_eq!(site_from_window_title(&format!("{t} - Vimeo - Google Chrome"), t), None);
        assert_eq!(site_from_window_title("Something - YouTube - Google Chrome", " "), None);
    }

    #[test]
    fn a_short_gap_between_tracks_is_not_nothing() {
        let mut g = NothingGrace::default();
        // Se pasa de canción: el reproductor no informa nada un momento.
        assert!(!g.nothing(10.0, true));
        assert_eq!(g.deadline(), Some(10.0 + NOTHING_GRACE_S));
        assert!(!g.nothing(10.5, true), "el reloj no vuelve a empezar");
        // Llega la canción nueva: se olvida la espera.
        g.something();
        assert_eq!(g.deadline(), None);
        assert!(!g.nothing(20.0, true));
    }

    #[test]
    fn nothing_for_long_enough_is_nothing() {
        let mut g = NothingGrace::default();
        assert!(!g.nothing(10.0, true));
        assert!(g.nothing(10.0 + NOTHING_GRACE_S, true));
        assert_eq!(g.deadline(), None);
    }

    #[test]
    fn nothing_is_immediate_when_nothing_was_shown() {
        let mut g = NothingGrace::default();
        assert!(g.nothing(10.0, false));
        assert_eq!(g.deadline(), None);
    }
}
