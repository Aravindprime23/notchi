//! Lo que el notch muestra cerrado: el reloj, la batería y el ecualizador
//! mientras suena música (y, en planes posteriores, la mascota, los peeks y
//! los HUD).

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::{AppState, HudKind, Mode, PeekKind, PowerState};
use crate::ui::{wid, PillStyle, Ui};
use crate::winfmt;
use notchi_core::equalizer;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::todo::{fmt_time, Task};
use notchi_core::water::{fmt_liters, today_ml};

// Textos del aviso "Es la hora" (en español, D111).
const TIMES_UP: Text = Text::new("Es la hora", "It's time");
const SNOOZE: Text = Text::new("Posponer", "Snooze");
const DONE: Text = Text::new("Hecho", "Done");

/// Qué contenido lleva cada modo: dos modos con la misma clave comparten
/// contenido (no hay fundido cruzado entre ellos).
pub fn content_key(m: &Mode) -> u32 {
    match m {
        Mode::Rest => 1,
        Mode::Closed => 2,
        Mode::Open(p) => 10 + p.index() as u32,
        Mode::Lyrics => 20,
        Mode::Peek(_) => 30,
        Mode::Hud(_) => 40,
        Mode::Planner => 50,
    }
}

/// Diámetro del anillo de batería (dp) y su grosor.
pub const RING_D: f32 = 15.0;
const RING_W: f32 = 2.5;
/// Por debajo de este porcentaje el anillo se pone rojo.
const LOW_BATTERY: u8 = 20;

/// El anillo de batería centrado en `c`: verde (rojo si queda poca), con
/// el rayo dentro mientras carga. Nada en un PC sin batería.
pub fn draw_battery_ring(ui: &mut Ui, p: &PowerState, c: Point) {
    let Some(pct) = p.percent.filter(|_| p.has_battery) else { return };
    let fill = if pct <= LOW_BATTERY && !p.charging {
        palette::RED
    } else {
        palette::GREEN
    };
    ui.c.ring(c, RING_D / 2.0, RING_W, pct as f32 / 100.0, fill.with_alpha(0.28), fill);
    if p.charging {
        ui.c.icon(Icon::Bolt, Rect::from_center(c, 8.0, 8.0), Color::white(0.95));
    }
}

/// Barras del ecualizador, su anchura, su hueco y su altura máxima (dp).
const EQ_BARS: usize = 5;
const EQ_BAR_W: f32 = 2.2;
const EQ_GAP: f32 = 2.0;
const EQ_H: f32 = 14.0;

/// El ecualizador centrado en `c`: cinco barras blancas que bailan mientras
/// suena música y descansan bajas en pausa. Mientras suena pide frames
/// ambientales (a `equalizer::FPS`, ~8 fps, con el notch cerrado).
pub fn draw_equalizer(ui: &mut Ui, c: Point, playing: bool, now: f64) {
    let heights = equalizer::heights(now, playing, EQ_BARS);
    let total_w = EQ_BARS as f32 * EQ_BAR_W + (EQ_BARS - 1) as f32 * EQ_GAP;
    let x0 = c.x - total_w / 2.0;
    for (i, h) in heights.iter().enumerate() {
        let bar_h = (EQ_H * h).max(EQ_BAR_W);
        let x = x0 + i as f32 * (EQ_BAR_W + EQ_GAP);
        ui.c.fill_rrect(Rect::new(x, c.y - bar_h / 2.0, EQ_BAR_W, bar_h), EQ_BAR_W / 2.0, Color::white(0.95));
    }
    if playing {
        ui.request_live();
    }
}

// Textos del recordatorio de agua (en español, D111).
const WATER_TITLE: Text = Text::new("Hora de beber agua", "Time to drink some water");
const DRINK: Text = Text::new("Beber", "Drink");
const OF: Text = Text::new("de", "of");
const TODAY: Text = Text::new("hoy", "today");

/// El recordatorio de agua (D52) sobre el cuerpo de 310×60 dp: gota, "Time
/// for some water", lo bebido hoy frente al objetivo y Drink.
pub fn draw_water_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    ui.c.icon(Icon::Drop, at(21.0, 19.0, 22.0, 22.0), palette::WATER);
    ui.c.text(
        &WATER_TITLE,
        at(56.0, 14.0, 160.0, 18.0),
        &TextStyle::new(13.0).weight(Weight::Semibold),
    );
    let goal = st.settings.water.goal_ml;
    let today = format!(
        "{} {OF} {} {TODAY}",
        fmt_liters(today_ml(&st.store.water, &st.local)),
        fmt_liters(goal)
    );
    ui.c.text(&today, at(56.0, 32.0, 160.0, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
    let drink = ui.pill(
        wid("peek.drink"),
        at(222.0, 19.0, 72.0, 22.0),
        &DRINK,
        None,
        PillStyle::Primary(palette::WATER),
    );
    if drink.clicked {
        st.cmds.push(Command::Drink);
    }
}

// Textos de los avisos del sistema (en español, D111).
const CHARGING: Text = Text::new("Cargando", "Charging");
const ON_BATTERY: Text = Text::new("Con batería", "On battery");
const CONNECTED: Text = Text::new("Conectado", "Connected");
const NO_INTERNET: Text = Text::new("Sin Internet", "No internet");
const CONNECTION_LOST: Text = Text::new("Conexión perdida", "Connection lost");
const BACK_ONLINE: Text = Text::new("Conectado de nuevo", "Back online");
const ETHERNET: Text = Text::new("Ethernet", "Ethernet");
const LOW_BATTERY_TEXT: Text = Text::new("Batería baja", "Low battery");

/// El icono de un tipo de dispositivo.
pub fn device_icon(kind: notchi_core::devices::DeviceKind) -> Icon {
    use notchi_core::devices::DeviceKind;
    match kind {
        DeviceKind::Mouse => Icon::Mouse,
        DeviceKind::Keyboard => Icon::Keyboard,
        DeviceKind::Headset => Icon::Headphones,
        DeviceKind::Gamepad => Icon::Gamepad,
        DeviceKind::Other => Icon::Battery,
    }
}

/// Título y subtítulo de un aviso del sistema (spec de avisos y HUDs, 5.1).
pub fn system_peek_text(kind: &PeekKind) -> (String, String) {
    let pct = |p: &Option<u8>| p.map(notchi_core::i18n::percent).unwrap_or_default();
    let (title, sub) = match kind {
        PeekKind::Charger { charging: true, percent } => (CHARGING.to_string(), pct(percent)),
        PeekKind::Charger { charging: false, percent } => (ON_BATTERY.to_string(), pct(percent)),
        PeekKind::Headphones { name, .. } => (name.clone(), CONNECTED.to_string()),
        PeekKind::Network { online: false, .. } => (NO_INTERNET.to_string(), CONNECTION_LOST.to_string()),
        PeekKind::Network { online: true, name } => (BACK_ONLINE.to_string(), name.clone().unwrap_or_else(|| ETHERNET.to_string())),
        PeekKind::LowBattery { name, percent, .. } => (
            name.clone(),
            format!("{LOW_BATTERY_TEXT} · {}", notchi_core::i18n::percent(percent)),
        ),
        PeekKind::Water | PeekKind::Task(_) | PeekKind::AskAutostart => (String::new(), String::new()),
    };
    (title, sub)
}

/// Un aviso del sistema (spec de avisos y HUDs, 5.1) sobre el cuerpo de
/// 310×60: su icono, título y subtítulo, y la batería de los auriculares.
pub fn draw_system_peek(ui: &mut Ui, body: Rect, kind: &PeekKind) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let icon_c = Point::new(body.x + 32.0, body.y + 30.0);
    let mut title_w = 190.0;
    match kind {
        PeekKind::Charger { charging, percent } => {
            let pct = percent.unwrap_or(0) as f32 / 100.0;
            let fill = if *charging {
                palette::GREEN
            } else if percent.is_some_and(|p| p < LOW_BATTERY) {
                palette::RED
            } else {
                Color::white(0.96)
            };
            ui.c.ring(icon_c, 11.0, 2.8, pct, fill.with_alpha(0.28), fill);
            if *charging {
                ui.c.icon(Icon::Bolt, Rect::from_center(icon_c, 12.0, 12.0), Color::white(0.95));
            }
        }
        PeekKind::Headphones { battery, .. } => {
            ui.c.icon(Icon::Headphones, Rect::from_center(icon_c, 22.0, 22.0), palette::TEXT);
            if let Some(b) = battery {
                title_w = 150.0;
                let c = Point::new(body.x + 236.0, body.y + 30.0);
                ui.c.ring(c, 8.0, 2.5, *b as f32 / 100.0, palette::GREEN.with_alpha(0.28), palette::GREEN);
                let st = TextStyle::new(13.0).weight(Weight::Semibold).right().tabular();
                ui.c.text(&notchi_core::i18n::percent(b), at(248.0, 21.0, 44.0, 18.0), &st);
            }
        }
        PeekKind::Network { online, .. } => {
            let (icon, color) = if *online {
                (Icon::Wifi, palette::GREEN)
            } else {
                (Icon::WifiOff, palette::ORANGE)
            };
            ui.c.icon(icon, Rect::from_center(icon_c, 22.0, 22.0), color);
        }
        PeekKind::LowBattery { kind, percent, .. } => {
            ui.c.ring(
                icon_c,
                11.0,
                2.8,
                *percent as f32 / 100.0,
                palette::RED.with_alpha(0.28),
                palette::RED,
            );
            ui.c.icon(device_icon(*kind), Rect::from_center(icon_c, 13.0, 13.0), Color::white(0.95));
        }
        PeekKind::Water | PeekKind::Task(_) | PeekKind::AskAutostart => return,
    }
    let (title, sub) = system_peek_text(kind);
    ui.c.text(
        &title,
        at(56.0, 14.0, title_w, 18.0),
        &TextStyle::new(13.0).weight(Weight::Semibold),
    );
    ui.c.text(&sub, at(56.0, 32.0, title_w, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
}

// Textos de los HUDs (en español, D111).
const MUTE: Text = Text::new("Silencio", "Mute");
const CAPS_ON: Text = Text::new("Bloq Mayús activado", "Caps Lock on");
const CAPS_OFF: Text = Text::new("Bloq Mayús desactivado", "Caps Lock off");

/// El texto principal de un HUD: el nivel, "Mute", Bloq Mayús o el nombre
/// corto del idioma.
pub fn hud_value(k: &HudKind) -> String {
    match k {
        HudKind::Volume { muted: true, .. } => MUTE.to_string(),
        HudKind::Volume { level, .. } | HudKind::Brightness(level) => level.to_string(),
        HudKind::CapsLock(true) => CAPS_ON.to_string(),
        HudKind::CapsLock(false) => CAPS_OFF.to_string(),
        HudKind::Language { short, .. } => short.clone(),
    }
}

/// Un HUD compacto (spec de avisos y HUDs, 5.2) sobre el cuerpo de 220×36:
/// icono, barra y número; Bloq Mayús e idioma, centrados.
pub fn draw_hud(ui: &mut Ui, body: Rect, k: &HudKind) {
    let cy = body.y + body.h / 2.0;
    let value = hud_value(k);
    match k {
        HudKind::Volume { level, .. } | HudKind::Brightness(level) => {
            let muted = matches!(k, HudKind::Volume { muted: true, .. });
            let (icon, fill) = match k {
                HudKind::Brightness(_) => (Icon::Sun, palette::YELLOW),
                _ if muted => (Icon::VolumeMute, Color::white(0.35)),
                _ => (Icon::Volume, Color::white(0.96)),
            };
            ui.c.icon(icon, Rect::from_center(Point::new(body.x + 22.0, cy), 16.0, 16.0), palette::TEXT);
            let st = TextStyle::new(13.0).weight(Weight::Semibold).right().tabular();
            let (track_w, value_w) = hud_value_layout(ui.c.measure(&value, &st, body.w).0);
            let track = Rect::new(body.x + 40.0, cy - 2.0, track_w - 6.0, 4.0);
            ui.c.fill_rrect(track, 2.0, palette::TRACK);
            let w = track.w * (*level).min(100) as f32 / 100.0;
            if w > 0.0 {
                ui.c.fill_rrect(Rect::new(track.x, track.y, w.max(4.0), track.h), 2.0, fill);
            }
            let color = if muted { palette::RED } else { palette::TEXT };
            ui.c.text(
                &value,
                Rect::new(body.x + 40.0 + track_w, body.y, value_w, body.h),
                &st.color(color),
            );
        }
        HudKind::CapsLock(on) => {
            let st = TextStyle::new(13.0).weight(Weight::Semibold);
            let (tw, _) = ui.c.measure(&value, &st, body.w);
            let pill_w = 24.0;
            let x0 = body.x + (body.w - (pill_w + 8.0 + tw)) / 2.0;
            let pill = Rect::new(x0, cy - 9.0, pill_w, 18.0);
            let (bg, ink) = if *on {
                (palette::GREEN, palette::ON_ACCENT_DARK)
            } else {
                (palette::SURFACE, palette::TEXT_DIM)
            };
            ui.c.fill_rrect(pill, 9.0, bg);
            ui.c.icon(Icon::CapsLock, Rect::from_center(pill.center(), 13.0, 13.0), ink);
            ui.c.text(&value, Rect::new(pill.x + pill_w + 8.0, body.y, tw + 2.0, body.h), &st);
        }
        HudKind::Language { layout, .. } => {
            let st = TextStyle::new(13.0).weight(Weight::Semibold);
            let dim = TextStyle::new(11.5).color(palette::TEXT_DIM);
            let (sw, _) = ui.c.measure(&value, &st, body.w);
            let (lw, _) = ui.c.measure(layout, &dim, 110.0);
            let lw = lw.min(110.0);
            let x0 = body.x + (body.w - (16.0 + 8.0 + sw + 8.0 + lw)) / 2.0;
            ui.c.icon(Icon::Keyboard, Rect::new(x0, cy - 8.0, 16.0, 16.0), palette::TEXT);
            ui.c.text(&value, Rect::new(x0 + 24.0, body.y, sw + 2.0, body.h), &st);
            ui.c.text(layout, Rect::new(x0 + 32.0 + sw, body.y, lw + 2.0, body.h), &dim);
        }
    }
}

/// "Time's up · 09:30": la hora de la tarea, también tras un Snooze (D77).
pub fn times_up_label(task: &Task) -> String {
    match task.time {
        Some(m) => format!("{TIMES_UP} · {}", fmt_time(m)),
        None => TIMES_UP.to_string(),
    }
}

/// El aviso "Time's up" de una tarea (spec 6.4, D75), 310×60: el reloj del
/// color de su lista, su título, "Time's up · 09:30", y Snooze y Done.
pub fn draw_task_peek(ui: &mut Ui, st: &mut AppState, body: Rect, id: u64) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    let todo = &st.store.todo;
    let Some(task) = todo.task(id) else {
        return;
    };
    let color = todo.list(task.list).color.color();
    ui.c.icon(Icon::Clock, at(21.0, 20.0, 20.0, 20.0), color);
    let title = TextStyle::new(13.0).weight(Weight::Semibold);
    ui.c.text(&task.title, at(52.0, 12.0, 128.0, 18.0), &title);
    let sub = times_up_label(task);
    ui.c.text(&sub, at(52.0, 31.0, 128.0, 14.0), &TextStyle::new(11.5).color(palette::TEXT_DIM));
    let snooze = ui.pill(wid("peek.snooze"), at(184.0, 19.0, 66.0, 22.0), &SNOOZE, None, PillStyle::Neutral);
    if snooze.clicked {
        st.cmds.push(Command::Todo(TodoCmd::Snooze(id)));
    }
    let done = ui.pill(
        wid("peek.done"),
        at(254.0, 19.0, 46.0, 22.0),
        &DONE,
        None,
        PillStyle::Primary(color),
    );
    if done.clicked {
        st.cmds.push(Command::Todo(TodoCmd::Check(id)));
    }
}

const ASK_TITLE: Text = Text::new("¿Iniciar con Windows?", "Start with Windows?");
const ASK_SUB: Text = Text::new("Se cambia en Configuración", "Change it in Settings");
const ASK_NO: Text = Text::new("No", "No");
const ASK_YES: Text = Text::new("Sí", "Yes");

/// La pregunta de arranque con Windows (D148), 310×60 como los demás avisos:
/// el rayo, la pregunta y No y Sí. Nada se escribe en la clave Run hasta que
/// el usuario pulsa Sí.
pub fn draw_autostart_peek(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(body.x + x, body.y + y, w, h);
    ui.c.icon(Icon::Bolt, at(21.0, 20.0, 20.0, 20.0), palette::TEXT);
    let title = TextStyle::new(12.5).weight(Weight::Semibold);
    ui.c.text(&ASK_TITLE, at(50.0, 12.0, 160.0, 18.0), &title);
    ui.c.text(
        &ASK_SUB,
        at(50.0, 31.0, 160.0, 14.0),
        &TextStyle::new(11.0).color(palette::TEXT_DIM),
    );
    if ui
        .pill(wid("peek.ask_no"), at(214.0, 19.0, 40.0, 22.0), &ASK_NO, None, PillStyle::Neutral)
        .clicked
    {
        st.cmds.push(Command::AnswerAutostart(false));
    }
    if ui
        .pill(
            wid("peek.ask_yes"),
            at(258.0, 19.0, 42.0, 22.0),
            &ASK_YES,
            None,
            PillStyle::Primary(palette::BLUE),
        )
        .clicked
    {
        st.cmds.push(Command::AnswerAutostart(true));
    }
}

/// El notch cerrado (sección 5.6): anillo de batería a x=20, hora en
/// negrita centrada en x=75 y, a la derecha (x=131), el ecualizador mientras
/// hay una sesión de música. Con un vídeo, su miniatura va en el sitio de la
/// batería (D158). En modo minimal (6 dp) no cabe nada.
pub fn draw_closed(ui: &mut Ui, st: &AppState, body: Rect) {
    if body.h < 16.0 {
        return;
    }
    let cy = body.center().y;
    match closed_video(st) {
        Some(m) => {
            let r = Rect::new(body.x + 10.0, cy - CLOSED_THUMB.1 / 2.0, CLOSED_THUMB.0, CLOSED_THUMB.1);
            match &m.art {
                Some(img) => ui.c.image(img, r, 5.0),
                None => ui.c.fill_rrect(r, 5.0, palette::SURFACE),
            }
        }
        None => draw_battery_ring(ui, &st.power, Point::new(body.x + 20.0, cy)),
    }
    // La hora (o la fecha y la hora, D126) entre la pila y el ecualizador.
    let text = closed_label(st);
    let side = closed_side(st);
    let box_w = (body.w - 2.0 * side).max(0.0);
    ui.c.text(&text, Rect::new(body.x + side, body.y, box_w, body.h), &closed_style());
    if let Some(m) = st.media.as_ref().filter(|_| st.settings.equalizer) {
        draw_equalizer(ui, Point::new(body.right() - 19.0, cy), m.is_playing(), st.now);
    }
}

/// Lo que ocupan a cada lado del notch cerrado la pila y el ecualizador.
pub const CLOSED_SIDE: f32 = 30.0;
/// Lo mismo con la miniatura de un vídeo, y lo que mide ella.
pub const CLOSED_VIDEO_SIDE: f32 = 52.0;
const CLOSED_THUMB: (f32, f32) = (35.5, 20.0);
/// El ancho de siempre del notch cerrado.
pub const CLOSED_W: f32 = 150.0;

/// El vídeo cuya miniatura enseña el notch cerrado, si su ajuste la deja
/// (D161). Entre un vídeo y el siguiente se
/// guarda el sitio, para que el notch no encoja y crezca.
fn closed_video(st: &AppState) -> Option<&crate::state::MediaSession> {
    st.media
        .as_ref()
        .filter(|m| st.settings.video_thumb && m.is_video() && (m.art.is_some() || m.video_pending))
}

/// Lo que se reserva a cada lado del texto del notch cerrado.
pub fn closed_side(st: &AppState) -> f32 {
    if closed_video(st).is_some() {
        CLOSED_VIDEO_SIDE
    } else {
        CLOSED_SIDE
    }
}

/// El texto del notch cerrado: la hora o, con `clock_date`, la fecha y la hora.
pub fn closed_label(st: &AppState) -> String {
    let time = winfmt::time_short(&st.local, st.settings.time_format);
    if st.settings.clock_date {
        format!("{} · {time}", winfmt::date_long(&st.local, st.settings.date_format))
    } else {
        time
    }
}

pub fn closed_style() -> TextStyle {
    TextStyle::headline().color(palette::TEXT).center().tabular()
}

/// El ancho del notch cerrado para un texto de `text_w` dp con `side` a cada
/// lado: el de siempre o lo que haga falta para que quepa con su aire (D126).
pub fn closed_width(text_w: f32, side: f32) -> f32 {
    let w = text_w.ceil() + 2.0 * side + 16.0;
    if w.is_finite() {
        w.max(CLOSED_W)
    } else {
        CLOSED_W
    }
}

/// La barra y la caja del valor del HUD de volumen o brillo, según lo
/// que mide el valor: la caja crece con él ("Silencio") y la barra se
/// acorta lo mismo, para que el HUD siga midiendo 220.
fn hud_value_layout(value_w: f32) -> (f32, f32) {
    let value = value_w.ceil().max(40.0);
    (166.0 - value, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closed_notch_makes_room_for_the_thumbnail() {
        assert_eq!(closed_width(38.0, CLOSED_VIDEO_SIDE), 158.0);
        let mut st = AppState::new(Default::default(), Default::default());
        assert_eq!(closed_side(&st), CLOSED_SIDE);
        let play = |json: &str, st: &mut AppState| match crate::sim::parse(json) {
            Some(crate::events::AppEvent::Media(m)) => st.media = m,
            other => panic!("{other:?}"),
        };
        play(r#"{"media":{"title":"Un vídeo","duration":100,"art":"wide"}}"#, &mut st);
        assert_eq!(closed_side(&st), CLOSED_VIDEO_SIDE);
        st.settings.equalizer = false;
        assert_eq!(closed_side(&st), CLOSED_VIDEO_SIDE, "no depende del ecualizador");
        st.settings.video_thumb = false;
        assert_eq!(closed_side(&st), CLOSED_SIDE, "apagada, la pila");
        st.settings.video_thumb = true;
        play(r#"{"media":{"title":"Un vídeo","video":true}}"#, &mut st);
        assert_eq!(closed_side(&st), CLOSED_SIDE, "sin miniatura, la pila");
        play(r#"{"media":{"title":"Canción","art":"square"}}"#, &mut st);
        assert_eq!(closed_side(&st), CLOSED_SIDE, "una canción, como siempre");
    }

    #[test]
    fn the_closed_notch_widens_only_for_a_long_text() {
        assert_eq!(closed_width(38.0, CLOSED_SIDE), CLOSED_W, "la hora cabe en lo de siempre");
        assert_eq!(closed_width(180.0, CLOSED_SIDE), 180.0 + 2.0 * CLOSED_SIDE + 16.0);
        assert_eq!(closed_width(f32::NAN, CLOSED_SIDE), CLOSED_W);
    }

    #[test]
    fn a_long_value_shortens_the_bar() {
        assert_eq!(hud_value_layout(20.0), (126.0, 40.0), "un número cabe como siempre");
        let (track, value) = hud_value_layout(46.0);
        assert!(value >= 46.0 && (track + value - 166.0).abs() < 1e-3, "{track} {value}");
    }
    use notchi_core::datetime::LocalDateTime;

    #[test]
    fn times_up_shows_the_task_time_even_after_a_snooze() {
        let snoozed = LocalDateTime {
            year: 2026,
            month: 10,
            day: 28,
            hour: 9,
            minute: 41,
            second: 0,
        };
        let mut task = Task {
            time: Some(9 * 60 + 30),
            snoozed_until: Some(snoozed),
            alerted: Some(snoozed),
            ..Default::default()
        };
        assert_eq!(times_up_label(&task), "Es la hora · 09:30");
        task.time = None;
        assert_eq!(times_up_label(&task), "Es la hora");
    }

    #[test]
    fn volume_text() {
        use crate::state::HudKind;
        assert_eq!(hud_value(&HudKind::Volume { level: 45, muted: false }), "45");
        assert_eq!(hud_value(&HudKind::Volume { level: 45, muted: true }), "Silencio");
        assert_eq!(hud_value(&HudKind::Brightness(70)), "70");
        assert_eq!(hud_value(&HudKind::CapsLock(true)), "Bloq Mayús activado");
        assert_eq!(hud_value(&HudKind::CapsLock(false)), "Bloq Mayús desactivado");
        let lang = HudKind::Language {
            short: "SPA".into(),
            layout: "Spanish".into(),
        };
        assert_eq!(hud_value(&lang), "SPA");
    }

    #[test]
    fn system_texts_follow_the_spec() {
        let t = |k: PeekKind| system_peek_text(&k);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            t(PeekKind::Charger {
                charging: true,
                percent: Some(64)
            }),
            pair("Cargando", "64 %")
        );
        assert_eq!(
            t(PeekKind::Charger {
                charging: false,
                percent: Some(64)
            }),
            pair("Con batería", "64 %")
        );
        assert_eq!(
            t(PeekKind::Charger {
                charging: true,
                percent: None
            }),
            pair("Cargando", "")
        );
        let buds = PeekKind::Headphones {
            name: "Test Buds".into(),
            battery: Some(80),
        };
        assert_eq!(t(buds), pair("Test Buds", "Conectado"));
        let low = PeekKind::LowBattery {
            name: "Ratón".into(),
            kind: notchi_core::devices::DeviceKind::Mouse,
            percent: 12,
        };
        assert_eq!(t(low), pair("Ratón", "Batería baja · 12 %"));
        assert_eq!(
            t(PeekKind::Network { online: false, name: None }),
            pair("Sin Internet", "Conexión perdida")
        );
        let wifi = PeekKind::Network {
            online: true,
            name: Some("TestNet".into()),
        };
        assert_eq!(t(wifi), pair("Conectado de nuevo", "TestNet"));
        assert_eq!(
            t(PeekKind::Network { online: true, name: None }),
            pair("Conectado de nuevo", "Ethernet")
        );
    }
}
