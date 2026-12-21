//! La disposición de la ventana de ajustes (spec de ajustes, 5.2; D107):
//! la lista de secciones, las tarjetas con sus filas, el desplazamiento del
//! panel, el orden del foco del teclado y el dibujo de los monitores.

use crate::geom::Rect;

/// Columna izquierda, alto de fila (con línea secundaria), radio de las
/// tarjetas y margen del panel (dp), como la Configuración de Rusty Files
/// (D145): una tarjeta por ajuste, de 52 dp o de 66 dp con explicación.
pub const SIDEBAR_W: f32 = 240.0;
pub const ROW_H: f32 = 52.0;
pub const ROW_H2: f32 = 66.0;
pub const CARD_R: f32 = 8.0;
pub const PAD: f32 = 28.0;
/// Primera fila de la lista de secciones, alto y hueco de cada una.
pub const SIDEBAR_TOP: f32 = 60.0;
pub const SIDEBAR_ITEM_H: f32 = 36.0;
pub const SIDEBAR_GAP: f32 = 2.0;
/// Hueco entre las tarjetas de un mismo grupo y entre grupos, alto de una
/// línea de nota bajo un grupo.
pub const ROW_GAP: f32 = 4.0;
pub const CARD_GAP: f32 = 20.0;
pub const NOTE_LINE_H: f32 = 16.0;

/// Las filas de la lista de secciones.
pub fn sidebar_items(n: usize) -> Vec<Rect> {
    (0..n)
        .map(|i| {
            Rect::new(
                12.0,
                SIDEBAR_TOP + i as f32 * (SIDEBAR_ITEM_H + SIDEBAR_GAP),
                SIDEBAR_W - 24.0,
                SIDEBAR_ITEM_H,
            )
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Plain,
    TwoLine,
}

/// Un grupo de tarjetas (una por fila) y las líneas de la nota de debajo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardSpec {
    pub rows: Vec<RowKind>,
    pub footer_lines: u32,
}

/// Coloca las tarjetas una bajo otra en el panel de ancho `width` (el
/// panel empieza en x = 0), a partir de `top`: devuelve la caja de cada
/// fila, la caja de cada tarjeta y el alto total del contenido.
pub fn lay_out(cards: &[CardSpec], width: f32, top: f32) -> (Vec<Vec<Rect>>, Vec<Rect>, f32) {
    let w = (width - 2.0 * PAD).max(0.0);
    let mut y = top;
    let mut rows = Vec::with_capacity(cards.len());
    let mut boxes = Vec::with_capacity(cards.len());
    for (i, card) in cards.iter().enumerate() {
        if i > 0 {
            y += CARD_GAP;
        }
        let start = y;
        let mut r = Vec::with_capacity(card.rows.len());
        for (j, kind) in card.rows.iter().enumerate() {
            if j > 0 {
                y += ROW_GAP;
            }
            let h = match kind {
                RowKind::Plain => ROW_H,
                RowKind::TwoLine => ROW_H2,
            };
            r.push(Rect::new(PAD, y, w, h));
            y += h;
        }
        boxes.push(Rect::new(PAD, start, w, y - start));
        rows.push(r);
        y += card.footer_lines as f32 * NOTE_LINE_H;
    }
    (rows, boxes, y + PAD)
}

/// El desplazamiento del panel, sin pasarse por arriba ni por abajo.
pub fn clamp_scroll(scroll: f32, content_h: f32, view_h: f32) -> f32 {
    scroll.clamp(0.0, (content_h - view_h).max(0.0))
}

/// El siguiente control con el foco del teclado (Tab, o Mayús+Tab si
/// `back`). `None` es la lista de secciones: la vuelta pasa por ella, para
/// que las flechas vuelvan a cambiar de sección.
pub fn next_focus(current: Option<usize>, count: usize, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match (current, back) {
        (None, false) => Some(0),
        (None, true) => Some(count - 1),
        (Some(i), false) => (i + 1 < count).then_some(i + 1),
        (Some(i), true) => i.checked_sub(1),
    }
}

/// El valor siguiente de un contador (D107): sube o baja al múltiplo de
/// `step` más cercano en esa dirección (1 → 5 → 10, no 1 → 6 → 11),
/// dentro de `min` y `max`.
pub fn step_value(value: u32, up: bool, range: (u32, u32, u32)) -> u32 {
    let (min, max, step) = range;
    let step = step.max(1);
    let next = if up {
        (value / step + 1) * step
    } else {
        value.saturating_sub(1) / step * step
    };
    next.clamp(min, max.max(min))
}

/// Los rangos de "From" y "Until" del agua (D108): cada uno se para antes
/// del otro, así que nunca se cruzan ni se igualan.
pub fn water_hour_ranges(from: u8, to: u8) -> ((u32, u32), (u32, u32)) {
    let (from, to) = (from as u32, to as u32);
    ((0, to.saturating_sub(1)), ((from + 1).min(24), 24))
}

/// Los monitores (rectángulos en píxeles de pantalla: izquierda, arriba,
/// derecha, abajo) dibujados dentro de `area`, con su forma y su posición
/// relativa.
pub fn fit_monitors(rects: &[(i32, i32, i32, i32)], area: Rect) -> Vec<Rect> {
    if rects.is_empty() {
        return Vec::new();
    }
    let left = rects.iter().map(|r| r.0).min().unwrap_or(0) as f32;
    let top = rects.iter().map(|r| r.1).min().unwrap_or(0) as f32;
    let right = rects.iter().map(|r| r.2).max().unwrap_or(0) as f32;
    let bottom = rects.iter().map(|r| r.3).max().unwrap_or(0) as f32;
    let (bw, bh) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let k = (area.w / bw).min(area.h / bh);
    // Centrado dentro del área.
    let ox = area.x + (area.w - bw * k) / 2.0;
    let oy = area.y + (area.h - bh * k) / 2.0;
    rects
        .iter()
        .map(|r| {
            Rect::new(
                ox + (r.0 as f32 - left) * k,
                oy + (r.1 as f32 - top) * k,
                (r.2 - r.0) as f32 * k,
                (r.3 - r.1) as f32 * k,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_items_are_evenly_spaced() {
        let r = sidebar_items(11);
        assert_eq!(r.len(), 11);
        assert_eq!(r[0].y, SIDEBAR_TOP);
        for w in r.windows(2) {
            assert!((w[1].y - (w[0].y + SIDEBAR_ITEM_H + SIDEBAR_GAP)).abs() < 1e-4);
        }
        assert!(r.iter().all(|x| x.right() <= SIDEBAR_W));
    }

    #[test]
    fn rows_never_overlap() {
        let cards = vec![
            CardSpec {
                rows: vec![RowKind::TwoLine, RowKind::Plain, RowKind::Plain, RowKind::Plain, RowKind::TwoLine],
                footer_lines: 1,
            },
            CardSpec {
                rows: vec![RowKind::Plain, RowKind::Plain],
                footer_lines: 0,
            },
            CardSpec {
                rows: vec![RowKind::Plain; 3],
                footer_lines: 2,
            },
        ];
        let width = 880.0 - SIDEBAR_W;
        let (rows, boxes, h) = lay_out(&cards, width, 70.0);
        assert_eq!(rows.len(), 3);
        assert_eq!(boxes.len(), 3);
        let all: Vec<Rect> = rows.iter().flatten().copied().collect();
        for w in all.windows(2) {
            assert!(w[1].y >= w[0].bottom() - 1e-4, "{w:?}");
        }
        assert!(all.iter().all(|r| r.x >= PAD && r.right() <= width - PAD + 1e-4));
        assert_eq!(rows[0][0].h, ROW_H2);
        assert_eq!(rows[0][1].h, ROW_H);
        for (b, r) in boxes.iter().zip(&rows) {
            assert!((b.y - r[0].y).abs() < 1e-4 && (b.bottom() - r.last().unwrap().bottom()).abs() < 1e-4);
        }
        assert!(h >= boxes[2].bottom() + 2.0 * NOTE_LINE_H);
    }

    #[test]
    fn each_row_is_its_own_card_with_a_gap() {
        let cards = vec![
            CardSpec {
                rows: vec![RowKind::Plain, RowKind::TwoLine],
                footer_lines: 0,
            },
            CardSpec {
                rows: vec![RowKind::Plain],
                footer_lines: 0,
            },
        ];
        let (rows, _, _) = lay_out(&cards, 640.0, 80.0);
        assert!((rows[0][1].y - (rows[0][0].bottom() + ROW_GAP)).abs() < 1e-4, "dentro del grupo");
        assert!((rows[1][0].y - (rows[0][1].bottom() + CARD_GAP)).abs() < 1e-4, "entre grupos");
    }

    #[test]
    fn scroll_stays_in_range() {
        assert_eq!(clamp_scroll(-5.0, 900.0, 520.0), 0.0);
        assert_eq!(clamp_scroll(1000.0, 900.0, 520.0), 380.0);
        assert_eq!(clamp_scroll(50.0, 300.0, 520.0), 0.0, "si cabe, no se desplaza");
    }

    #[test]
    fn focus_cycles_both_ways() {
        assert_eq!(next_focus(None, 4, false), Some(0));
        assert_eq!(next_focus(Some(3), 4, false), None, "tras el último, la lista de secciones");
        assert_eq!(next_focus(Some(0), 4, true), None);
        assert_eq!(next_focus(None, 4, true), Some(3));
        assert_eq!(next_focus(Some(1), 4, false), Some(2));
        assert_eq!(next_focus(Some(1), 0, false), None);
    }

    #[test]
    fn steps_land_on_the_grid() {
        assert_eq!(step_value(25, true, (1, 120, 5)), 30);
        assert_eq!(step_value(1, true, (1, 120, 5)), 5);
        assert_eq!(step_value(5, false, (1, 120, 5)), 1);
        assert_eq!(step_value(23, false, (1, 120, 5)), 20);
        assert_eq!(step_value(23, true, (1, 120, 5)), 25);
        assert_eq!(step_value(120, true, (1, 120, 5)), 120);
        assert_eq!(step_value(1, false, (1, 120, 5)), 1);
        assert_eq!(step_value(9, true, (0, 23, 1)), 10);
    }

    #[test]
    fn water_hours_never_cross() {
        let ((fmin, fmax), (tmin, tmax)) = water_hour_ranges(21, 22);
        assert_eq!((fmin, fmax), (0, 21), "From no llega a Until");
        assert_eq!((tmin, tmax), (22, 24), "Until llega a las 24");
    }

    #[test]
    fn fit_monitors_keeps_shape_and_order() {
        let mons = [(0, 0, 1920, 1080), (1920, 0, 3840, 1080)];
        let area = Rect::new(10.0, 10.0, 400.0, 150.0);
        let r = fit_monitors(&mons, area);
        assert_eq!(r.len(), 2);
        assert!(r[0].x < r[1].x, "el de la izquierda a la izquierda");
        assert!((r[0].w / r[0].h - 16.0 / 9.0).abs() < 0.01, "sin deformar");
        assert!(r.iter().all(|m| m.x >= area.x - 1e-3
            && m.right() <= area.right() + 1e-3
            && m.y >= area.y - 1e-3
            && m.bottom() <= area.bottom() + 1e-3));
        assert!(fit_monitors(&[], area).is_empty());
    }
}
