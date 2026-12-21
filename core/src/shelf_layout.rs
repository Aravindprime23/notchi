//! Disposición de la página Shelf (420×140, spec del Shelf 6.1, D82): la
//! fila de arriba y la tira de tarjetas que se desplaza de lado. Medidas en
//! dp relativas a la esquina superior izquierda del cuerpo.

use crate::geom::{Point, Rect};
use std::ops::Range;

/// Contador (o nombre de la tarjeta bajo el puntero) y botones.
pub const TOP_ROW: Rect = Rect::new(40.0, 36.0, 340.0, 18.0);
/// Donde van las tarjetas.
pub const STRIP: Rect = Rect::new(40.0, 58.0, 340.0, 68.0);
/// Ancho de cada tarjeta (sin hueco: la miniatura ya deja aire).
pub const CARD_PITCH: f32 = 56.0;
/// Lado de la miniatura o el icono.
pub const THUMB: f32 = 40.0;
/// Tarjetas que caben sin desplazar.
pub const VISIBLE: usize = 6;
/// Lado del ✕ de quitar.
const CLOSE: f32 = 14.0;

/// La tarjeta `index` con la tira desplazada `scroll` dp.
pub fn card_rect(body: Rect, index: usize, scroll: f32) -> Rect {
    Rect::new(
        body.x + STRIP.x + index as f32 * CARD_PITCH - scroll,
        body.y + STRIP.y,
        CARD_PITCH,
        STRIP.h,
    )
}

/// La miniatura: 40×40, centrada arriba en la tarjeta.
pub fn thumb_rect(card: Rect) -> Rect {
    Rect::new(card.center().x - THUMB / 2.0, card.y, THUMB, THUMB)
}

/// El ✕, centrado en la esquina superior derecha de la miniatura.
pub fn close_rect(card: Rect) -> Rect {
    let t = thumb_rect(card);
    Rect::from_center(Point::new(t.right(), t.y), CLOSE, CLOSE)
}

/// Cuánto se puede desplazar la tira con `n` tarjetas.
pub fn max_scroll(n: usize) -> f32 {
    (n as f32 * CARD_PITCH - STRIP.w).max(0.0)
}

/// El desplazamiento tras `wheel` muescas de rueda (negativo, hacia el
/// usuario, avanza), de tarjeta en tarjeta y sin salirse.
pub fn scroll_by(scroll: f32, wheel: f32, n: usize) -> f32 {
    let target = ((scroll - wheel * CARD_PITCH) / CARD_PITCH).round() * CARD_PITCH;
    target.clamp(0.0, max_scroll(n))
}

/// Las tarjetas que se ven, aunque sea en parte.
pub fn visible_range(n: usize, scroll: f32) -> Range<usize> {
    let first = ((scroll / CARD_PITCH).floor().max(0.0) as usize).min(n);
    let last = (((scroll + STRIP.w) / CARD_PITCH).ceil().max(0.0) as usize).min(n);
    first..last
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Rect = Rect::new(100.0, 0.0, 420.0, 140.0);

    #[test]
    fn six_cards_fit_and_the_rest_scroll() {
        assert_eq!(max_scroll(6), 0.0);
        assert_eq!(max_scroll(8), 108.0);
        assert_eq!(scroll_by(0.0, -1.0, 8), 56.0);
        assert_eq!(scroll_by(100.0, -1.0, 8), 108.0);
        assert_eq!(scroll_by(0.0, 1.0, 8), 0.0);
        assert_eq!(scroll_by(56.0, 1.0, 8), 0.0);
        assert_eq!(scroll_by(0.0, -1.0, 6), 0.0);
    }

    #[test]
    fn visible_range_includes_cut_cards() {
        assert_eq!(visible_range(8, 0.0), 0..7);
        assert_eq!(visible_range(8, 108.0), 1..8);
        assert_eq!(visible_range(3, 0.0), 0..3);
        assert_eq!(visible_range(0, 0.0), 0..0);
    }

    #[test]
    fn cards_follow_the_scroll() {
        let c0 = card_rect(BODY, 0, 0.0);
        assert_eq!((c0.x, c0.y, c0.w, c0.h), (140.0, 58.0, 56.0, 68.0));
        assert_eq!(card_rect(BODY, 2, 56.0).x, 140.0 + 56.0);
        let t = thumb_rect(c0);
        assert_eq!((t.w, t.h, t.y), (THUMB, THUMB, c0.y));
        assert_eq!(t.center().x, c0.center().x);
    }

    #[test]
    fn close_sits_on_the_thumb_corner() {
        let card = card_rect(BODY, 0, 0.0);
        let t = thumb_rect(card);
        let c = close_rect(card).center();
        assert_eq!((c.x, c.y), (t.right(), t.y));
        assert_eq!(close_rect(card).w, 14.0);
    }
}
