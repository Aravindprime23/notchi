//! Quién ocupa el notch cerrado cuando coinciden un recordatorio (agua,
//! "Time's up"), un aviso del sistema (cargador, auriculares, red) y un HUD
//! (volumen, brillo, Bloq Mayús, idioma). Es la tabla de la sección 6.1 del
//! diseño de avisos y HUDs (D88).

/// De qué es un HUD: dos del mismo tipo se funden en uno que se reinicia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudTag {
    Volume,
    Brightness,
    CapsLock,
    Language,
}

/// Lo que se ve ahora con el notch cerrado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    Nothing,
    Reminder,
    System,
    Hud(HudTag),
}

/// Lo que llega.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Incoming {
    Reminder,
    System,
    Hud(HudTag),
}

/// Qué hacer con lo que llega.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Sale ya; si había un aviso del sistema o un HUD, lo sustituye.
    Show,
    /// Espera en su cola (solo los recordatorios).
    Wait,
    /// Se pierde: es una noticia del instante.
    Drop,
    /// Es el mismo HUD que se ve: nuevo valor y sus 1,5 s otra vez.
    Restart,
}

/// La regla de 6.1. `blocked` es "notch abierto (página, Letras o
/// planificador) o en pantalla completa": en los dos casos los
/// recordatorios esperan y lo demás se pierde.
pub fn arrive(blocked: bool, showing: Showing, incoming: Incoming) -> Verdict {
    match (incoming, showing) {
        (Incoming::Reminder, Showing::Nothing) if !blocked => Verdict::Show,
        (Incoming::Reminder, _) => Verdict::Wait,
        _ if blocked => Verdict::Drop,
        (_, Showing::Reminder) => Verdict::Drop,
        (Incoming::System, Showing::Hud(_)) => Verdict::Drop,
        (Incoming::Hud(a), Showing::Hud(b)) if a == b => Verdict::Restart,
        _ => Verdict::Show,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HudTag::*;

    #[test]
    fn a_reminder_waits_while_blocked_or_anything_shows() {
        assert_eq!(arrive(true, Showing::Nothing, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::Reminder, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::System, Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::Hud(Volume), Incoming::Reminder), Verdict::Wait);
        assert_eq!(arrive(false, Showing::Nothing, Incoming::Reminder), Verdict::Show);
    }

    #[test]
    fn system_news_never_waits() {
        assert_eq!(arrive(true, Showing::Nothing, Incoming::System), Verdict::Drop);
        assert_eq!(arrive(false, Showing::Reminder, Incoming::System), Verdict::Drop);
        assert_eq!(arrive(false, Showing::Hud(CapsLock), Incoming::System), Verdict::Drop);
        assert_eq!(arrive(false, Showing::System, Incoming::System), Verdict::Show);
        assert_eq!(arrive(false, Showing::Nothing, Incoming::System), Verdict::Show);
    }

    #[test]
    fn a_hud_replaces_news_and_other_huds() {
        assert_eq!(arrive(true, Showing::Nothing, Incoming::Hud(Volume)), Verdict::Drop);
        assert_eq!(arrive(false, Showing::Reminder, Incoming::Hud(Volume)), Verdict::Drop);
        assert_eq!(arrive(false, Showing::System, Incoming::Hud(Volume)), Verdict::Show);
        assert_eq!(arrive(false, Showing::Nothing, Incoming::Hud(Volume)), Verdict::Show);
        assert_eq!(arrive(false, Showing::Hud(Brightness), Incoming::Hud(Volume)), Verdict::Show);
        assert_eq!(arrive(false, Showing::Hud(Volume), Incoming::Hud(Volume)), Verdict::Restart);
    }
}
