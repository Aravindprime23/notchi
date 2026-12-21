//! Cuándo una fuente del sistema da noticia (spec de avisos y HUDs, 6.4;
//! D89): el primer valor nunca avisa, el cargador solo al cambiar, la red
//! confirma la pérdida a los 3 s y calla tras volver de suspensión, una
//! tecla mantenida es una sola pulsación, y el nombre corto del idioma.

/// Una pérdida de Internet es noticia si dura esto.
pub const NET_CONFIRM_S: f64 = 3.0;
/// Tras volver de suspensión, la red y los auriculares callan este tiempo.
pub const RESUME_QUIET_S: f64 = 10.0;
/// Tras un cambio de cargador o una suspensión, el brillo calla este tiempo.
pub const BRIGHTNESS_QUIET_S: f64 = 5.0;

/// Si se está dentro de los `secs` siguientes a `since`.
pub fn quiet(now: f64, since: Option<f64>, secs: f64) -> bool {
    since.is_some_and(|t| now - t < secs)
}

/// El cargador: noticia solo cuando `charging` cambia en un PC con batería.
#[derive(Clone, Debug, Default)]
pub struct ChargerWatch {
    last: Option<bool>,
}

impl ChargerWatch {
    /// `Some(charging)` si cambió respecto al último valor; el primero, uno
    /// sin batería o uno igual dan `None`.
    pub fn update(&mut self, has_battery: bool, charging: bool) -> Option<bool> {
        if !has_battery {
            self.last = None;
            return None;
        }
        let prev = self.last.replace(charging);
        prev.filter(|p| *p != charging).map(|_| charging)
    }
}

/// Lo que la red cuenta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetNews {
    Lost,
    Back,
}

/// La conexión a Internet, con su espera de `NET_CONFIRM_S`.
#[derive(Clone, Debug, Default)]
pub struct NetWatch {
    online: Option<bool>,
    lost_since: Option<f64>,
    reported_lost: bool,
}

impl NetWatch {
    /// Un valor nuevo. Una pérdida empieza a contar (salvo en calma, que
    /// se olvida); volver tras una pérdida avisada es `Back` al momento.
    pub fn update(&mut self, online: bool, now: f64, quiet: bool) -> Option<NetNews> {
        let prev = self.online.replace(online);
        if online {
            self.lost_since = None;
            return std::mem::take(&mut self.reported_lost).then_some(NetNews::Back);
        }
        if prev == Some(true) && !quiet {
            self.lost_since = Some(now);
        }
        None
    }

    /// Volvió el PC de suspensión: una pérdida que contaba de antes de
    /// dormir se olvida (la Wi-Fi cae al suspender; D95).
    pub fn forget(&mut self) {
        self.lost_since = None;
    }

    /// Cuándo llamar a [`NetWatch::tick`], si hay una pérdida contando.
    pub fn due(&self) -> Option<f64> {
        self.lost_since.map(|t| t + NET_CONFIRM_S)
    }

    /// `Lost` si la pérdida ya duró `NET_CONFIRM_S`.
    pub fn tick(&mut self, now: f64) -> Option<NetNews> {
        let due = self.due()?;
        if now < due {
            return None;
        }
        self.lost_since = None;
        self.reported_lost = true;
        Some(NetNews::Lost)
    }
}

/// Una tecla: la repetición automática no cuenta como otra pulsación.
#[derive(Clone, Debug, Default)]
pub struct KeyEdge {
    down: bool,
}

impl KeyEdge {
    /// true solo en la primera bajada.
    pub fn press(&mut self, down: bool) -> bool {
        let first = down && !self.down;
        self.down = down;
        first
    }
}

/// La distribución de teclado de la ventana en primer plano: cambia por
/// ventana, así que solo es noticia un cambio dentro de la misma ventana
/// (Win+Espacio, Alt+Mayús); pasar a otra ventana con otro teclado no (D98).
#[derive(Clone, Debug, Default)]
pub struct LayoutWatch {
    last: Option<(isize, u64)>,
}

impl LayoutWatch {
    /// true si `hkl` es otro en la misma ventana `hwnd`.
    pub fn update(&mut self, hwnd: isize, hkl: u64) -> bool {
        let prev = self.last.replace((hwnd, hkl));
        prev.is_some_and(|(w, k)| w == hwnd && k != hkl)
    }
}

/// El nombre corto del idioma: el ISO 639-2 en mayúsculas ("SPA", "ENG").
pub fn short_lang(iso3: &str) -> String {
    iso3.chars()
        .filter(char::is_ascii_alphabetic)
        .take(3)
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Dónde buscar el nombre de una distribución de teclado en el registro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Klid {
    /// La subclave de `Keyboard Layouts` tal cual ("0000040A").
    Direct(String),
    /// La subclave cuyo `Layout Id` vale este número.
    LayoutId(u16),
}

/// El KLID de un HKL: la palabra alta es la distribución; si empieza por
/// F es un `Layout Id`.
pub fn klid_from_hkl(hkl: u64) -> Klid {
    let device = ((hkl >> 16) & 0xFFFF) as u16;
    if device & 0xF000 == 0xF000 {
        Klid::LayoutId(device & 0x0FFF)
    } else {
        Klid::Direct(format!("0000{device:04X}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charger_news_only_on_a_change() {
        let mut w = ChargerWatch::default();
        assert_eq!(w.update(true, false), None);
        assert_eq!(w.update(true, true), Some(true));
        assert_eq!(w.update(true, true), None);
        assert_eq!(w.update(true, false), Some(false));
        assert_eq!(w.update(false, true), None);
    }

    #[test]
    fn net_loss_is_news_after_three_seconds() {
        let mut w = NetWatch::default();
        assert_eq!(w.update(true, 0.0, false), None);
        assert_eq!(w.update(false, 10.0, false), None);
        assert_eq!(w.due(), Some(13.0));
        assert_eq!(w.tick(12.9), None);
        assert_eq!(w.tick(13.0), Some(NetNews::Lost));
        assert_eq!(w.due(), None);
        assert_eq!(w.tick(14.0), None);
        assert_eq!(w.update(true, 20.0, false), Some(NetNews::Back));
    }

    #[test]
    fn resume_forgets_a_pending_loss() {
        // La Wi-Fi cae al suspender y el PC duerme antes de los 3 s: al
        // despertar no se avisa de esa pérdida.
        let mut w = NetWatch::default();
        w.update(true, 0.0, false);
        w.update(false, 10.0, false);
        assert!(w.due().is_some());
        w.forget();
        assert_eq!(w.due(), None);
        assert_eq!(w.tick(14.0), None);
        assert_eq!(w.update(true, 20.0, false), None, "sin pérdida avisada no hay Back");
    }

    #[test]
    fn a_short_drop_is_not_news() {
        let mut w = NetWatch::default();
        w.update(true, 0.0, false);
        w.update(false, 10.0, false);
        assert_eq!(w.update(true, 11.0, false), None);
        assert_eq!(w.due(), None);
        assert_eq!(w.tick(14.0), None);
    }

    #[test]
    fn back_online_needs_a_reported_loss() {
        let mut w = NetWatch::default();
        assert_eq!(w.update(false, 0.0, false), None);
        assert_eq!(w.due(), None, "el primer valor no cuenta como pérdida");
        assert_eq!(w.update(true, 5.0, false), None);
    }

    #[test]
    fn a_loss_during_the_quiet_is_forgotten() {
        let mut w = NetWatch::default();
        w.update(true, 0.0, false);
        assert_eq!(w.update(false, 5.0, true), None);
        assert_eq!(w.due(), None);
        assert_eq!(w.update(true, 30.0, false), None);
    }

    #[test]
    fn quiet_counts_from_since() {
        assert!(quiet(9.9, Some(0.0), 10.0));
        assert!(!quiet(10.0, Some(0.0), 10.0));
        assert!(!quiet(5.0, None, 10.0));
    }

    #[test]
    fn key_edge_ignores_auto_repeat() {
        let mut k = KeyEdge::default();
        assert!(k.press(true));
        assert!(!k.press(true));
        assert!(!k.press(false));
        assert!(k.press(true));
    }

    #[test]
    fn layout_news_only_within_the_same_window() {
        let mut w = LayoutWatch::default();
        assert!(!w.update(1, 0x040A_040A), "el primer valor no avisa");
        assert!(!w.update(1, 0x040A_040A));
        assert!(w.update(1, 0x0409_0409), "Win+Espacio en la misma ventana");
        assert!(!w.update(2, 0x040A_040A), "otra ventana con su propio teclado");
        assert!(w.update(2, 0x0409_0409));
    }

    #[test]
    fn short_lang_is_the_upper_iso3() {
        assert_eq!(short_lang("spa"), "SPA");
        assert_eq!(short_lang("eng"), "ENG");
        assert_eq!(short_lang("chr_x"), "CHR");
    }

    #[test]
    fn klid_from_hkl_covers_the_three_shapes() {
        assert_eq!(klid_from_hkl(0x040A_040A), Klid::Direct("0000040A".into()));
        assert_eq!(klid_from_hkl(0x0809_0409), Klid::Direct("00000809".into()));
        assert_eq!(klid_from_hkl(0xF002_0409), Klid::LayoutId(2));
    }
}
