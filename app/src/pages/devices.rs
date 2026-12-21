//! La página Dispositivos (spec de dispositivos, 6.2): una fila por
//! dispositivo con su icono, su nombre, su batería y si carga o desde cuándo
//! no contesta. De menos a más batería.

use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::Ui;
use notchi_core::devices::Device;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;

const EMPTY: Text = Text::new("No hay dispositivos con batería conectados", "No devices with a battery connected");
const OFF: Text = Text::new(
    "Active la lectura de la batería en Configuración > Dispositivos",
    "Turn on battery reading in Settings > Devices",
);
const CHARGING: Text = Text::new("cargando", "charging");

/// Primera fila (y del centro), alto de fila y filas por columna.
const ROW_Y: f32 = 52.0;
const ROW_H: f32 = 24.0;
const ROWS: usize = 3;
/// Márgenes de la página.
const LEFT: f32 = 30.0;
const RIGHT: f32 = 22.0;

/// "visto hace un momento", "visto hace 12 min" o "visto hace 2 h"
/// ("seen just now", "seen 12 min ago", "seen 2 h ago").
pub fn ago_text(seen_s: f64, now_s: f64) -> String {
    let s = (now_s - seen_s).max(0.0);
    if s < 60.0 {
        notchi_core::t!("visto hace un momento", "seen just now").into()
    } else if s < 3600.0 {
        let m = (s / 60.0) as u64;
        notchi_core::tf!("visto hace {m} min", "seen {m} min ago")
    } else {
        let h = (s / 3600.0) as u64;
        notchi_core::tf!("visto hace {h} h", "seen {h} h ago")
    }
}

pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let s = &st.settings.devices;
    let note = |ui: &mut Ui, text: &str| {
        let r = Rect::new(area.x + LEFT, area.y + ROW_Y - 10.0, area.w - LEFT - RIGHT, 20.0);
        ui.c.text(text, r, &TextStyle::new(12.0).color(palette::TEXT_DIM).center());
    };
    if !s.enabled {
        note(ui, &OFF);
        return;
    }
    let list = st.devices.visible(&s.hidden);
    if list.is_empty() {
        note(ui, &EMPTY);
        return;
    }
    let threshold = s.low_threshold;
    let two_cols = list.len() > ROWS;
    let col_w = if two_cols {
        (area.w - LEFT - RIGHT) / 2.0
    } else {
        area.w - LEFT - RIGHT
    };
    for (i, d) in list.iter().take(ROWS * 2).enumerate() {
        let (col, row) = (i / ROWS, i % ROWS);
        let x = area.x + LEFT + col as f32 * col_w;
        let cy = area.y + ROW_Y + row as f32 * ROW_H;
        draw_row(
            ui,
            d,
            Rect::new(x, cy - ROW_H / 2.0, col_w - 8.0, ROW_H),
            threshold,
            st.now,
            !two_cols,
        );
    }
}

fn draw_row(ui: &mut Ui, d: &Device, r: Rect, threshold: u8, now: f64, wide: bool) {
    let dim = if d.asleep { 0.45 } else { 1.0 };
    let cy = r.y + r.h / 2.0;
    let icon = crate::activities::device_icon(d.kind);
    ui.c.icon(
        icon,
        Rect::from_center(Point::new(r.x + 8.0, cy), 16.0, 16.0),
        Color::white(0.9 * dim),
    );
    let pct_w = 38.0;
    let ring_c = Point::new(r.right() - pct_w - 10.0, cy);
    let status_w = if wide { 110.0 } else { 0.0 };
    let name_w = (ring_c.x - 12.0 - status_w - (r.x + 24.0)).max(20.0);
    let name_st = TextStyle::new(13.0).weight(Weight::Semibold).color(Color::white(0.96 * dim));
    ui.c.text(&d.name, Rect::new(r.x + 24.0, cy - 9.0, name_w, 18.0), &name_st);
    let charging = d.battery.and_then(|b| b.charging) == Some(true);
    if wide {
        let sr = Rect::new(ring_c.x - 12.0 - status_w, cy - 8.0, status_w, 16.0);
        let st = TextStyle::new(11.5).color(palette::TEXT_DIM).right();
        if charging {
            ui.c.text(&CHARGING, sr, &st);
        } else if d.asleep {
            ui.c.text(&ago_text(d.seen_s, now), sr, &st);
        }
    }
    let (pct, fill) = match d.battery {
        Some(b) if b.percent <= threshold && !charging => (Some(b.percent), palette::RED),
        Some(b) => (Some(b.percent), palette::GREEN),
        None => (None, Color::white(0.6)),
    };
    let fill = fill.with_alpha(dim);
    let p = pct.unwrap_or(0) as f32 / 100.0;
    ui.c.ring(ring_c, 8.0, 2.5, p, fill.with_alpha(0.28 * dim), fill);
    if charging {
        ui.c.icon(Icon::Bolt, Rect::from_center(ring_c, 9.0, 9.0), Color::white(0.95));
    }
    let text = pct.map(notchi_core::i18n::percent).unwrap_or_else(|| "—".into());
    let st = TextStyle::new(13.0)
        .weight(Weight::Semibold)
        .right()
        .tabular()
        .color(Color::white(0.96 * dim));
    ui.c.text(&text, Rect::new(r.right() - pct_w, cy - 9.0, pct_w, 18.0), &st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_text_buckets() {
        assert_eq!(ago_text(100.0, 130.0), "visto hace un momento");
        assert_eq!(ago_text(0.0, 720.0), "visto hace 12 min");
        assert_eq!(ago_text(0.0, 7200.0), "visto hace 2 h");
    }
}
