//! La página Pomodoro (sección 5.6 del diseño): anillo de progreso con el
//! icono de la fase, cuenta atrás, la fase y la sesión del ciclo, reiniciar,
//! y las píldoras Short break / reproducir-pausar / Focus. Dibuja sobre el
//! cuerpo entero (la cabecera va encima). Con la cuenta en marcha, los
//! frames los da `TIMER_POMODORO`, uno por segundo.

use crate::commands::{Command, PomodoroCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui};
use notchi_core::datetime::fmt_countdown;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::pomodoro::Phase;

// Textos de la interfaz (en español, D111); los nombres de las fases salen
// de los ajustes (`Pomodoro::name`, D126).
const OF: Text = Text::new("de", "of");

/// Anillo: centro, radio y grosor.
const RING_C: (f32, f32) = (90.0, 68.0);
const RING_R: f32 = 26.0;
const RING_W: f32 = 5.0;
const PHASE_ICON: f32 = 18.0;
/// Cuenta atrás y fase debajo.
const COUNT: (f32, f32, f32, f32) = (136.0, 46.0, 190.0, 28.0);
const COUNT_SIZE: f32 = 26.0;
const LABEL: (f32, f32, f32, f32) = (136.0, 79.0, 190.0, 14.0);
const LABEL_SIZE: f32 = 11.5;
/// Botón reiniciar y su icono.
const RESET: (f32, f32, f32, f32) = (334.0, 54.0, 28.0, 28.0);
const RESET_ICON: f32 = 15.0;
/// Píldoras.
/// Anchas para un nombre propio ("Descansa la vista"); uno más largo se
/// recorta con "…".
const SHORT_PILL: (f32, f32, f32, f32) = (70.0, 102.0, 110.0, 22.0);
const PLAY_PILL: (f32, f32, f32, f32) = (188.0, 102.0, 44.0, 22.0);
const FOCUS_PILL: (f32, f32, f32, f32) = (240.0, 102.0, 110.0, 22.0);

/// El color de la fase: concentración o descanso.
pub fn accent(phase: Phase) -> Color {
    if phase.is_break() {
        palette::BREAK
    } else {
        palette::FOCUS
    }
}

/// Dibuja la página sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |(x, y, w, h): (f32, f32, f32, f32)| Rect::new(body.x + x, body.y + y, w, h);
    let p = &st.pomodoro;
    let wall = st.wall;
    let color = accent(p.phase);

    let c = Point::new(body.x + RING_C.0, body.y + RING_C.1);
    ui.c.ring(c, RING_R, RING_W, p.progress(wall), palette::TRACK, color);
    let icon = if p.phase.is_break() { Icon::Coffee } else { Icon::Timer };
    let half = PHASE_ICON / 2.0;
    ui.c.icon(icon, Rect::new(c.x - half, c.y - half, PHASE_ICON, PHASE_ICON), color);

    let count = TextStyle::new(COUNT_SIZE).weight(Weight::Bold).tabular();
    ui.c.text(&fmt_countdown(p.remaining(wall)), at(COUNT), &count);
    // El nombre de la fase (el de los ajustes, D126) y, con descanso largo,
    // en qué concentración del ciclo va.
    let name = p.name(p.phase);
    let label = match (p.phase, p.cycle_position()) {
        (Phase::Focus, Some((i, n))) => format!("{name} · {i} {OF} {n}"),
        _ => name.to_string(),
    };
    ui.c.text(&label, at(LABEL), &TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM));

    let mut cmds = Vec::new();
    if ui
        .icon_button(wid("pomodoro.reset"), at(RESET), Icon::Reset, palette::TEXT_DIM, RESET_ICON)
        .clicked
    {
        cmds.push(PomodoroCmd::Reset);
    }
    let short_style = if p.phase.is_break() {
        PillStyle::Primary(palette::BREAK)
    } else {
        PillStyle::Neutral
    };
    // La píldora de la fase en curso no hace nada: reiniciar es el otro botón.
    if ui
        .pill(wid("pomodoro.short"), at(SHORT_PILL), p.name(Phase::ShortBreak), None, short_style)
        .clicked
        && p.phase != Phase::ShortBreak
    {
        cmds.push(PomodoroCmd::SetPhase(Phase::ShortBreak));
    }
    let play = if p.is_running() { Icon::Pause } else { Icon::Play };
    if ui
        .pill(wid("pomodoro.play"), at(PLAY_PILL), "", Some(play), PillStyle::Primary(color))
        .clicked
    {
        cmds.push(PomodoroCmd::Toggle);
    }
    let focus_style = if p.phase.is_break() {
        PillStyle::Neutral
    } else {
        PillStyle::Primary(palette::FOCUS)
    };
    let focus_name = p.name(Phase::Focus).to_string();
    if ui
        .pill(wid("pomodoro.focus"), at(FOCUS_PILL), &focus_name, None, focus_style)
        .clicked
        && p.phase != Phase::Focus
    {
        cmds.push(PomodoroCmd::SetPhase(Phase::Focus));
    }
    st.cmds.extend(cmds.into_iter().map(Command::Pomodoro));
}
