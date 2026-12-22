//! La cabecera común de las páginas (sección 5.6 del diseño): barra de
//! estado arriba (batería, fecha y hora; sitio para el ecualizador a la
//! derecha), puntos de página abajo que al pasar el ratón se convierten en
//! una barra de iconos, y flechas laterales para cambiar de página.

use crate::activities::draw_battery_ring;
use crate::commands::Command;
use crate::gfx::TextStyle;
use crate::icons::Icon;
use crate::pages::PageKind;
use crate::state::AppState;
use crate::ui::{wid, wid_n, Ui};
use crate::winfmt;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::spring::Spring;

/// Fila superior: centro vertical.
const TOP_Y: f32 = 18.0;
/// Fila de puntos: centro vertical y centro horizontal (en dp desde el cuerpo).
const DOTS_Y: f32 = 133.0;
const DOTS_X: f32 = 210.0;
/// Punto inactivo, activo y hueco entre puntos.
const DOT: f32 = 3.6;
const DOT_ACTIVE: f32 = 15.0;
pub const DOT_GAP: f32 = 4.5;
const DOT_H: f32 = 3.6;
/// Barra de iconos (al pasar sobre los puntos): botón y hueco.
pub const ICON_BTN: f32 = 22.0;
pub const ICON_GAP: f32 = 8.0;
const ICON_SIZE: f32 = 14.0;
/// Flechas laterales: diámetro y centros (en la fila superior, para que la
/// carátula de Música no las pise).
const ARROW: f32 = 22.0;
const ARROW_Y: f32 = 18.0;
const ARROW_LEFT_X: f32 = 22.0;
const ARROW_RIGHT_X: f32 = 395.0;
/// Zona en la que pasar el ratón despliega la barra de iconos.
/// Media anchura y media altura de la zona que despliega la barra de iconos.
const DOTS_HOVER_HALF: (f32, f32) = (90.0, 12.0);
/// Ancho de página para el que están pensadas las posiciones fijas.
const BASE_W: f32 = 420.0;
/// Centro de la batería en la página de 420, y lo que hay hasta la fecha.
const BATTERY_X: f32 = 146.0;
const DATE_GAP: f32 = 17.0;
/// En modo Letras, el centro de la batería: su borde izquierdo en la columna
/// de texto de Música (x=100), a la derecha de la carátula (D118).
const LYRICS_BATTERY_X: f32 = 100.0 + crate::activities::RING_D / 2.0;

/// Hueco entre los anillos de dispositivo, y hasta el del PC.
pub const DEVICE_RING_GAP: f32 = 4.0;
/// En la barra caben dos dispositivos; el resto va como "+N" (spec de
/// dispositivos, 6.1).
pub const BAR_DEVICES: usize = 2;
/// Ancho del "+N".
const MORE_W: f32 = 18.0;

/// Dónde acaban (a la derecha) los anillos de dispositivo: junto al del PC, o
/// en su sitio si el PC no tiene batería.
pub fn device_rings_right(pc_ring: bool) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    if pc_ring {
        BATTERY_X - r - DEVICE_RING_GAP
    } else {
        BATTERY_X + r
    }
}

/// Dónde va cada anillo de dispositivo (de izquierda a derecha) y el "+N"
/// con su número.
pub struct DeviceBar {
    pub rings: Vec<Rect>,
    pub more: Option<(Rect, usize)>,
}

/// Los anillos de `count` dispositivos y el "+N" de `overflow` más, acabando
/// en `right` (dp desde el cuerpo). Nada pasa a la izquierda de la flecha:
/// los que no caben se suman al "+N".
pub fn device_ring_rects(right: f32, cy: f32, count: usize, overflow: usize) -> DeviceBar {
    let d = crate::activities::RING_D;
    let min_x = ARROW_LEFT_X + ARROW / 2.0 + 8.0;
    let width = |n: usize, more: usize| {
        let rings = n as f32 * d + n.saturating_sub(1) as f32 * DEVICE_RING_GAP;
        rings + if more > 0 { MORE_W + DEVICE_RING_GAP } else { 0.0 }
    };
    let (mut n, mut more) = (count, overflow);
    while n > 0 && right - width(n, more) < min_x {
        n -= 1;
        more += 1;
    }
    let mut x = right - width(n, 0);
    let rings = (0..n)
        .map(|_| {
            let r = Rect::new(x, cy - d / 2.0, d, d);
            x += d + DEVICE_RING_GAP;
            r
        })
        .collect::<Vec<_>>();
    let left = rings.first().map_or(right, |r| r.x);
    let more = (more > 0).then(|| (Rect::new(left - DEVICE_RING_GAP - MORE_W, cy - 10.0, MORE_W, 20.0), more));
    DeviceBar { rings, more }
}

/// El anillo de un dispositivo: como el del PC (rojo con poca batería, rayo
/// cargando), con el icono de su tipo dentro; atenuado si duerme.
pub fn draw_device_ring(ui: &mut Ui, d: &notchi_core::devices::Device, c: Point, threshold: u8) {
    let alpha = if d.asleep { 0.45 } else { 1.0 };
    let r = crate::activities::RING_D / 2.0;
    let charging = d.battery.and_then(|b| b.charging) == Some(true);
    let (pct, fill) = match d.battery {
        Some(b) if b.percent <= threshold && !charging => (b.percent, palette::RED),
        Some(b) => (b.percent, palette::GREEN),
        None => (0, Color::white(0.6)),
    };
    let fill = fill.with_alpha(alpha);
    ui.c.ring(c, r, 2.0, pct as f32 / 100.0, fill.with_alpha(0.28 * alpha), fill);
    let icon = if charging {
        Icon::Bolt
    } else {
        crate::activities::device_icon(d.kind)
    };
    ui.c.icon(icon, Rect::from_center(c, 8.0, 8.0), Color::white(0.95 * alpha));
}

/// Estado animado de la cabecera, dentro de `PageUiState`.
#[derive(Clone, Debug)]
pub struct HeaderUi {
    /// Ancho de cada punto: uno por página de `PageKind::ALL` (con 5 fijos,
    /// la sexta, Apps, se salía y la app caía al abrirse, D127).
    dots: [Spring; PageKind::ALL.len()],
    /// 0 = puntos, 1 = barra de iconos.
    reveal: Spring,
    last_t: f64,
}

impl Default for HeaderUi {
    fn default() -> Self {
        Self {
            dots: [Spring::smooth(DOT); PageKind::ALL.len()],
            reveal: Spring::smooth(0.0),
            last_t: 0.0,
        }
    }
}

/// Centro x de la flecha derecha para un cuerpo de ancho `body_w` (dp, relativo al cuerpo).
pub fn arrow_right_x(body_w: f32) -> f32 {
    ARROW_RIGHT_X + (body_w - BASE_W)
}

/// Centro x de la fila de puntos para un cuerpo de ancho `body_w`.
pub fn dots_x(body_w: f32) -> f32 {
    DOTS_X + center_shift(body_w)
}

/// Cuánto se desplaza la barra de estado: nada en la página de 420; en el
/// modo Letras, a la columna de texto de la izquierda, alineada con el título
/// (centrada sobre la columna caía encima de la carátula; D118).
pub fn status_shift(body_w: f32) -> f32 {
    if body_w > BASE_W {
        LYRICS_BATTERY_X - BATTERY_X
    } else {
        0.0
    }
}

/// Dónde empieza lo que haya más a la izquierda en la barra de estado de la
/// página de 420: el "+N" o el primer anillo de dispositivo, el anillo del PC
/// o la fecha.
fn status_left(pc_ring: bool, devices: Option<&DeviceBar>) -> f32 {
    let r = crate::activities::RING_D / 2.0;
    let pc = if pc_ring { BATTERY_X - r } else { BATTERY_X + DATE_GAP };
    devices.map_or(pc, |b| b.more.map(|m| m.0.x).or(b.rings.first().map(|r| r.x)).unwrap_or(pc))
}

/// Cuánto se desplaza la barra de estado con un vídeo en la página Música:
/// lo justo para que nada pise la miniatura, alineada con el título (D158).
fn video_shift(left: f32) -> f32 {
    (notchi_core::music_layout::VIDEO_TEXT_X - left).max(0.0)
}

/// Cuánto se desplaza lo que va centrado (barra de estado, puntos) en un
/// cuerpo más ancho que la página de 420 (el modo Letras).
fn center_shift(body_w: f32) -> f32 {
    (body_w - BASE_W) / 2.0
}

/// Dónde empieza cada punto (x) para que la fila, con esos anchos, quede centrada en `cx`.
pub fn dot_lefts(cx: f32, widths: &[f32]) -> Vec<f32> {
    let total: f32 = widths.iter().sum::<f32>() + DOT_GAP * widths.len().saturating_sub(1) as f32;
    let mut x = cx - total / 2.0;
    widths
        .iter()
        .map(|w| {
            let left = x;
            x += w + DOT_GAP;
            left
        })
        .collect()
}

/// La zona que despliega la barra de iconos y la mantiene abierta: la de
/// siempre (±90 dp alrededor de los puntos) o, si la barra de `pages`
/// páginas y el engranaje es más ancha, toda la barra con su fondo. Si no,
/// ir al engranaje o al primer icono la cerraba.
fn dots_hover_zone(body: Rect, pages: usize) -> Rect {
    let (hw, hh) = DOTS_HOVER_HALF;
    let r = icon_bar_rects(0.0, 0.0, pages);
    let bar_half = r[r.len() - 1].right() + 6.0;
    let hw = hw.max(bar_half);
    Rect::new(body.x + dots_x(body.w) - hw, body.y + DOTS_Y - hh, hw * 2.0, hh * 2.0)
}

/// Los botones de la barra de iconos (uno por página encendida y el
/// engranaje), centrados en `cx`.
pub fn icon_bar_rects(cx: f32, cy: f32, pages: usize) -> Vec<Rect> {
    let n = pages + 1;
    let total = n as f32 * ICON_BTN + (n as f32 - 1.0) * ICON_GAP;
    (0..n)
        .map(|i| {
            Rect::new(
                cx - total / 2.0 + i as f32 * (ICON_BTN + ICON_GAP),
                cy - ICON_BTN / 2.0,
                ICON_BTN,
                ICON_BTN,
            )
        })
        .collect()
}

fn page_icon(p: PageKind) -> Icon {
    match p {
        PageKind::Music => Icon::Music,
        PageKind::Pomodoro => Icon::Timer,
        PageKind::Water => Icon::Drop,
        PageKind::Shelf => Icon::Tray,
        PageKind::Todo => Icon::ListChecks,
        PageKind::Devices => Icon::Battery,
        PageKind::Clipboard => Icon::Clipboard,
    }
}

/// Dibuja la cabecera, los puntos (o la barra de iconos) y las flechas, y
/// pide el cambio de página que el usuario haya pulsado.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let page = st.page;
    // Solo las páginas encendidas en los ajustes (D105).
    let pages = crate::pages::enabled_pages(&st.settings.pages);
    let toggles = st.settings.pages;
    // --- barra de estado
    let cy = body.y + TOP_Y;
    let lyrics = body.w > BASE_W;
    // En el modo Letras no hay sitio a la izquierda (la carátula).
    let bar = if lyrics { None } else { device_bar(st) };
    let video = page == PageKind::Music && st.media.as_ref().is_some_and(|m| m.is_video());
    let shift = if video && !lyrics {
        video_shift(status_left(has_pc_ring(st), bar.as_ref()))
    } else {
        status_shift(body.w)
    };
    draw_battery_ring(ui, &st.power, Point::new(body.x + shift + BATTERY_X, cy));
    if let Some(bar) = bar {
        draw_device_rings(ui, st, &bar, Point::new(body.x + shift, body.y));
    }
    let date = winfmt::date_short(&st.local);
    let time = winfmt::time_short(&st.local, st.settings.time_format);
    let date_st = TextStyle::footnote().color(palette::TEXT_DIM);
    let time_st = TextStyle::footnote().weight(crate::gfx::Weight::Semibold).tabular();
    let dw = ui.c.measure(&date, &date_st, 200.0).0;
    let x0 = body.x + shift + BATTERY_X + DATE_GAP;
    ui.c.text(&date, Rect::new(x0, cy - 10.0, dw + 2.0, 20.0), &date_st);
    ui.c.text(&time, Rect::new(x0 + dw + 6.0, cy - 10.0, 80.0, 20.0), &time_st);

    // --- flechas laterales
    let arrow = |ui: &mut Ui, id: &str, x: f32, icon: Icon| -> bool {
        let r = Rect::from_center(Point::new(body.x + x, body.y + ARROW_Y), ARROW, ARROW);
        ui.c.fill_circle(r.center(), ARROW / 2.0, Color::white(0.28));
        ui.icon_button(wid(id), r, icon, palette::TEXT, 12.0).clicked
    };
    if pages.first() != Some(&page) && arrow(ui, "hdr.prev", ARROW_LEFT_X, Icon::ChevronLeft) {
        st.cmd(Command::SetPage(page.prev_on(&toggles)));
    }
    if pages.last() != Some(&page) && arrow(ui, "hdr.next", arrow_right_x(body.w), Icon::ChevronRight) {
        st.cmd(Command::SetPage(page.next_on(&toggles)));
    }

    // --- puntos y barra de iconos
    let now = ui.now;
    let h = &mut st.ui.header;
    let dt = if h.last_t == 0.0 {
        1.0 / 60.0
    } else {
        (now - h.last_t).clamp(0.0, 0.05) as f32
    };
    h.last_t = now;
    let hover_zone = dots_hover_zone(body, pages.len());
    let hovered = ui.hovered(hover_zone);
    h.reveal.set_target(if hovered { 1.0 } else { 0.0 });
    h.reveal.step(dt);
    for (i, s) in h.dots.iter_mut().enumerate() {
        s.set_target(if i == page.index() { DOT_ACTIVE } else { DOT });
        s.step(dt);
    }
    let k = h.reveal.value.clamp(0.0, 1.0);
    let widths: Vec<f32> = pages.iter().map(|p| h.dots[p.index()].value.max(DOT)).collect();
    let moving = !h.reveal.is_settled_eps(0.002) || h.dots.iter().any(|s| !s.is_settled());
    if moving {
        ui.request_anim();
    }
    let dots_y = body.y + DOTS_Y;
    let cx = body.x + dots_x(body.w);
    // Puntos (se desvanecen cuando aparece la barra de iconos).
    if k < 0.999 {
        let lefts = dot_lefts(cx, &widths);
        for (i, w) in widths.iter().enumerate() {
            let active = pages[i] == page;
            let c = if active { Color::white(1.0) } else { Color::white(0.45) };
            ui.c.fill_rrect(
                Rect::new(lefts[i], dots_y - DOT_H / 2.0, *w, DOT_H),
                DOT_H / 2.0,
                c.mul_alpha(1.0 - k),
            );
        }
        // Un botón invisible sobre los puntos para que el cursor cambie y se pueda saltar de página al clicar uno.
        let _ = ui.button(wid("hdr.dots"), hover_zone);
    }
    // Barra de iconos.
    if k > 0.001 {
        let rects = icon_bar_rects(cx, dots_y, pages.len());
        ui.c.with_alpha(k, |c| {
            c.fill_rrect(
                Rect::new(
                    rects[0].x - 6.0,
                    dots_y - ICON_BTN / 2.0 - 2.0,
                    rects[rects.len() - 1].right() - rects[0].x + 12.0,
                    ICON_BTN + 4.0,
                ),
                (ICON_BTN + 4.0) / 2.0,
                Color::white(0.08),
            )
        });
        let mut go: Option<PageKind> = None;
        for (i, p) in pages.iter().enumerate() {
            let color = if *p == page { palette::TEXT } else { palette::TEXT_FAINT };
            let mut clicked = false;
            let resp = ui.icon_button(
                wid_n("hdr.icon", p.index() as u64),
                rects[i],
                page_icon(*p),
                color.mul_alpha(k),
                ICON_SIZE,
            );
            if resp.clicked && *p != page {
                clicked = true;
            }
            if clicked {
                go = Some(*p);
            }
        }
        // El engranaje: abre la ventana de ajustes (D106).
        let gear = rects[rects.len() - 1];
        if ui
            .icon_button(wid("hdr.gear"), gear, Icon::Gear, palette::TEXT_FAINT.mul_alpha(k), ICON_SIZE)
            .clicked
        {
            st.cmd(Command::OpenSettings);
        }
        if let Some(p) = go {
            st.cmd(Command::SetPage(p));
        }
    }
}

/// El rectángulo que cubre `a` y `b`.
fn hull(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// Si la barra de estado lleva el anillo de la batería del PC.
fn has_pc_ring(st: &AppState) -> bool {
    st.power.has_battery && st.power.percent.is_some()
}

/// Los anillos de dispositivo que tocan en la barra de estado, si hay.
fn device_bar(st: &AppState) -> Option<DeviceBar> {
    let s = &st.settings.devices;
    if !(s.enabled && s.in_bar) {
        return None;
    }
    let (shown, rest) = st.devices.bar(&s.hidden, BAR_DEVICES);
    (!shown.is_empty()).then(|| device_ring_rects(device_rings_right(has_pc_ring(st)), TOP_Y, shown.len(), rest))
}

/// Los anillos de los dispositivos (spec de dispositivos, 6.1) de `bar`, con
/// su origen en `at`; un clic abre la página Dispositivos si está encendida.
fn draw_device_rings(ui: &mut Ui, st: &mut AppState, bar: &DeviceBar, at: Point) {
    let s = &st.settings.devices;
    let (shown, _) = st.devices.bar(&s.hidden, BAR_DEVICES);
    let threshold = s.low_threshold;
    let mut area: Option<Rect> = None;
    for (d, r) in shown.iter().zip(&bar.rings) {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        draw_device_ring(ui, d, r.center(), threshold);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some((r, n)) = bar.more {
        let r = Rect::new(at.x + r.x, at.y + r.y, r.w, r.h);
        let st_more = TextStyle::footnote().color(palette::TEXT_DIM).right().tabular();
        ui.c.text(&format!("+{n}"), r, &st_more);
        area = Some(area.map_or(r, |a| hull(a, r)));
    }
    if let Some(a) = area {
        if st.settings.pages.devices && ui.button(wid("hdr.devices"), a).clicked {
            st.cmd(Command::SetPage(PageKind::Devices));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_rings_stay_clear_of_the_arrow() {
        let min = ARROW_LEFT_X + ARROW / 2.0 + 8.0;
        for right in [device_rings_right(true), device_rings_right(false)] {
            let bar = device_ring_rects(right, TOP_Y, 2, 3);
            assert_eq!(bar.rings.len(), 2);
            assert_eq!(bar.more.map(|m| m.1), Some(3));
            let left = bar.more.map(|m| m.0.x).unwrap_or(bar.rings[0].x);
            assert!(left >= min, "{left} pisa la flecha ({min})");
            // Con muchos, el "+N" se queda los que no caben.
            let many = device_ring_rects(right, TOP_Y, 9, 0);
            let left = many.more.map(|m| m.0.x).unwrap_or(many.rings[0].x);
            assert!(left >= min, "{left}");
            assert_eq!(many.rings.len() + many.more.map(|m| m.1).unwrap_or(0), 9);
        }
    }

    #[test]
    fn device_rings_sit_left_of_pc_ring() {
        let bar = device_ring_rects(device_rings_right(true), TOP_Y, 2, 0);
        let last = bar.rings.last().unwrap();
        assert_eq!(last.right(), BATTERY_X - crate::activities::RING_D / 2.0 - DEVICE_RING_GAP);
        assert!(bar.more.is_none());
        // Sin batería en el PC, el último ocupa su sitio.
        let bar = device_ring_rects(device_rings_right(false), TOP_Y, 1, 0);
        assert_eq!(bar.rings[0].center().x, BATTERY_X);
    }

    #[test]
    fn the_status_bar_clears_the_video_thumbnail() {
        use notchi_core::music_layout::{video_layout, VIDEO_TEXT_X};
        let art = video_layout(Rect::new(0.0, 0.0, 420.0, 140.0)).art;
        let more = device_ring_rects(device_rings_right(true), TOP_Y, 2, 3);
        let rings = device_ring_rects(device_rings_right(false), TOP_Y, 1, 0);
        for left in [
            status_left(true, None),
            status_left(true, Some(&more)),
            status_left(false, Some(&rings)),
        ] {
            // Lo de más a la izquierda queda alineado con el título.
            let shift = video_shift(left);
            assert_eq!(left + shift, VIDEO_TEXT_X, "{left}");
            assert!(left + shift >= art.right() + 8.0);
            // Con todo puesto, la fecha y la hora (unos 120 dp en 12 h) no
            // llegan a la flecha.
            assert!(BATTERY_X + 17.0 + shift + 120.0 <= ARROW_RIGHT_X - ARROW / 2.0 - 8.0, "{shift}");
        }
        // Sin anillos la fecha ya queda a la derecha: no se mueve.
        assert_eq!(video_shift(status_left(false, None)), 0.0);
    }

    #[test]
    fn arrows_and_dots_follow_the_body_width() {
        // Página de 420: como siempre.
        assert_eq!(arrow_right_x(420.0), 395.0);
        assert_eq!(dots_x(420.0), 210.0);
        // Modo Letras de 520: la flecha al borde derecho, los puntos centrados.
        assert_eq!(arrow_right_x(520.0), 495.0);
        assert_eq!(dots_x(520.0), 260.0);
    }

    #[test]
    fn status_bar_moves_over_the_left_column_in_lyrics_mode() {
        use notchi_core::geom::Rect;
        use notchi_core::music_layout::{layout, LYRICS_SPLIT_X};
        assert_eq!(status_shift(420.0), 0.0);
        // A 520 la barra de estado (batería, fecha, hora) va a la columna de
        // texto: ni encima de la carátula ni pasado el separador.
        let s = status_shift(520.0);
        let l = layout(Rect::new(0.0, 0.0, 520.0, 140.0), true);
        let battery_left = BATTERY_X + s - crate::activities::RING_D / 2.0;
        assert!(
            battery_left >= l.art.right() + 8.0,
            "{battery_left} pisa la carátula ({})",
            l.art.right()
        );
        assert_eq!(battery_left, l.title.x, "alineada con el título");
        // La fecha y la hora ocupan unos 100 dp ("30/10/2026 16:05" a 12 dp).
        let text_end = BATTERY_X + 17.0 + s + 100.0;
        assert!(text_end < LYRICS_SPLIT_X - 8.0, "{text_end}");
    }

    #[test]
    fn music_controls_stay_clear_of_the_page_dots() {
        use notchi_core::geom::Rect;
        use notchi_core::music_layout::{layout, video_layout};
        // La barra de iconos se pinta y se registra después de la página:
        // un botón de Música dentro de su zona quedaba tapado al pasar el
        // ratón y su franja de abajo se la llevaban los puntos.
        for (w, lyrics) in [(420.0, false), (520.0, true)] {
            let body = Rect::new(0.0, 0.0, w, 140.0);
            let l = layout(body, lyrics);
            let zone = dots_hover_zone(body, PageKind::ALL.len());
            for r in [l.prev, l.play, l.next, l.lyrics_btn, l.volume_btn] {
                let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
                assert!(apart, "{r:?} pisa la zona de los puntos {zone:?} (letras: {lyrics})");
            }
        }
        let body = Rect::new(0.0, 0.0, 420.0, 140.0);
        let (v, zone) = (video_layout(body), dots_hover_zone(body, PageKind::ALL.len()));
        for r in [v.open_btn, v.lyrics_btn, v.prev, v.back, v.play, v.forward, v.next, v.volume_btn] {
            let apart = r.right() <= zone.x || r.x >= zone.right() || r.bottom() <= zone.y;
            assert!(apart, "{r:?} pisa la zona de los puntos {zone:?} (vídeo)");
        }
    }

    #[test]
    fn dots_are_centred_on_the_page_centre() {
        // Cuatro puntos inactivos (3,6) y uno activo (15) con hueco de 4,5: 47,4 de ancho, centrado en x=210.
        let widths = [15.0, 3.6, 3.6, 3.6, 3.6];
        let xs = dot_lefts(210.0, &widths);
        assert!((xs[0] - (210.0 - 47.4 / 2.0)).abs() < 1e-3, "{xs:?}");
        assert!((xs[4] + 3.6 - (210.0 + 47.4 / 2.0)).abs() < 1e-3, "{xs:?}");
        assert!((xs[1] - (xs[0] + 15.0 + DOT_GAP)).abs() < 1e-3);
    }

    #[test]
    fn every_page_has_its_dot() {
        let h = HeaderUi::default();
        assert_eq!(h.dots.len(), PageKind::ALL.len());
        for p in PageKind::ALL {
            assert!(p.index() < h.dots.len(), "{p:?}");
        }
    }

    #[test]
    fn icon_bar_has_a_button_per_page_and_a_gear() {
        let r = icon_bar_rects(210.0, 133.0, PageKind::ALL.len());
        assert_eq!(r.len(), PageKind::ALL.len() + 1);
        assert_eq!(icon_bar_rects(210.0, 133.0, 3).len(), 4, "tres páginas encendidas y el engranaje");
        let first = r[0];
        let last = r[r.len() - 1];
        assert!((first.x + (last.right() - first.x) / 2.0 - 210.0).abs() < 1e-3, "centred on 210");
        assert!(r.iter().all(|b| b.w == ICON_BTN && b.h == ICON_BTN));
        assert!((r[1].x - (r[0].right() + ICON_GAP)).abs() < 1e-3);
    }

    #[test]
    fn the_whole_icon_bar_keeps_it_open() {
        // Con seis páginas y el engranaje la barra medía más que la zona
        // fija de ±90 dp: al ir al engranaje o al primer icono se cerraba.
        let body = Rect::new(0.0, 0.0, 420.0, 140.0);
        for pages in 1..=PageKind::ALL.len() {
            let zone = dots_hover_zone(body, pages);
            let r = icon_bar_rects(dots_x(body.w), DOTS_Y, pages);
            for b in [r[0], r[r.len() - 1]] {
                assert!(
                    b.x >= zone.x && b.right() <= zone.right(),
                    "{pages} páginas: {b:?} fuera de {zone:?}"
                );
                assert!(
                    b.y >= zone.y && b.bottom() <= zone.bottom(),
                    "{pages} páginas: {b:?} fuera de {zone:?}"
                );
            }
        }
        let few = dots_hover_zone(body, 1);
        assert!(
            (few.w - DOTS_HOVER_HALF.0 * 2.0).abs() < 1e-3,
            "con pocas páginas sigue la zona de siempre"
        );
    }

    #[test]
    fn every_page_has_an_icon() {
        let icons: Vec<Icon> = PageKind::ALL.iter().map(|p| page_icon(*p)).collect();
        for (i, a) in icons.iter().enumerate() {
            assert!(!icons[..i].contains(a), "icon {a:?} used twice");
        }
    }
}
