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

/// Si `app_id` es un navegador web (sus pestañas informan títulos de vídeo con
/// el canal como artista). Las web apps instaladas desde un navegador
/// (`…_crx_…`, p. ej. YouTube Music) informan metadatos correctos y no cuentan.
pub fn is_browser(app_id: &str) -> bool {
    let id = app_id.trim().to_ascii_lowercase();
    if id.contains("_crx_") {
        return false;
    }
    // Firefox registra un hash hexadecimal de 16 cifras de su ruta de instalación.
    let firefox_hash = id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit());
    firefox_hash
        || ["chrome", "msedge", "microsoftedge", "brave", "opera", "firefox", "vivaldi"]
            .iter()
            .any(|b| id.contains(b))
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

#[cfg(test)]
mod tests {
    use super::*;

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
