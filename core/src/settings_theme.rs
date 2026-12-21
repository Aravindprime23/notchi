//! Los colores de la ventana de Configuración en modo claro y oscuro: los
//! de la Configuración de Rusty Files (`theme.rs`, clásico, D145), que son
//! los de Fluent en Windows 11. El énfasis es el suyo sin el color de
//! Windows (`#60CDFF` en oscuro, `#005FB8` en claro).

use crate::geom::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsColors {
    /// Fondo de la ventana (la columna de navegación y el panel).
    pub window: Color,
    /// Fondo de la columna izquierda (el mismo que la ventana).
    pub sidebar: Color,
    /// Fondo de las tarjetas.
    pub card: Color,
    /// Borde de las tarjetas, los botones y las listas.
    pub border: Color,
    pub text: Color,
    /// Texto secundario: explicaciones, notas, "Activado".
    pub text2: Color,
    pub separator: Color,
    /// Resaltado bajo el puntero (filas, botones) y fondo de los botones.
    pub hover: Color,
    /// El color de énfasis: la sección elegida, el interruptor encendido.
    pub selected: Color,
    /// Lo que va encima del énfasis (la bola del interruptor encendido).
    pub accent_text: Color,
    /// Interruptor encendido.
    pub on: Color,
    /// El borde y la bola del interruptor apagado; la pista del deslizador.
    pub off: Color,
    /// El fondo de las listas que se despliegan.
    pub segment: Color,
}

pub const LIGHT: SettingsColors = SettingsColors {
    window: Color::hex(0xF3F3F3),
    sidebar: Color::hex(0xF3F3F3),
    card: Color::hex(0xFBFBFB),
    border: Color::rgba(0.0, 0.0, 0.0, 0.07),
    text: Color::rgba(0.0, 0.0, 0.0, 0.90),
    text2: Color::rgba(0.0, 0.0, 0.0, 0.62),
    separator: Color::rgba(0.0, 0.0, 0.0, 0.07),
    hover: Color::rgba(0.0, 0.0, 0.0, 0.04),
    selected: Color::hex(0x005FB8),
    accent_text: Color::hex(0xFFFFFF),
    on: Color::hex(0x005FB8),
    off: Color::rgba(0.0, 0.0, 0.0, 0.62),
    segment: Color::hex(0xF9F9F9),
};

pub const DARK: SettingsColors = SettingsColors {
    window: Color::hex(0x202020),
    sidebar: Color::hex(0x202020),
    card: Color::hex(0x2B2B2B),
    border: Color::rgba(1.0, 1.0, 1.0, 0.08),
    text: Color::rgba(1.0, 1.0, 1.0, 0.94),
    text2: Color::rgba(1.0, 1.0, 1.0, 0.70),
    separator: Color::rgba(1.0, 1.0, 1.0, 0.07),
    hover: Color::rgba(1.0, 1.0, 1.0, 0.06),
    selected: Color::hex(0x60CDFF),
    accent_text: Color::rgba(0.0, 0.0, 0.0, 0.90),
    on: Color::hex(0x60CDFF),
    off: Color::rgba(1.0, 1.0, 1.0, 0.70),
    segment: Color::hex(0x2C2C2C),
};

pub fn colors(dark: bool) -> &'static SettingsColors {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// La razón de contraste WCAG entre `fg` (con su alfa, sobre `bg`) y `bg`.
pub fn contrast(fg: Color, bg: Color) -> f32 {
    let mix = |f: f32, b: f32| f * fg.a + b * (1.0 - fg.a);
    let lin = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = |r: f32, g: f32, b: f32| 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    let lf = lum(mix(fg.r, bg.r), mix(fg.g, bg.g), mix(fg.b, bg.b));
    let lb = lum(bg.r, bg.g, bg.b);
    (lf.max(lb) + 0.05) / (lf.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_text_reads_in_both_modes() {
        for c in [LIGHT, DARK] {
            assert!(contrast(c.text2, c.card) >= 4.5, "{:?} sobre la tarjeta", c.text2);
            assert!(contrast(c.text2, c.window) >= 4.5, "{:?} sobre la ventana", c.text2);
            assert!(contrast(c.text, c.card) >= 7.0);
            assert!(contrast(c.accent_text, c.on) >= 4.5, "la bola sobre el énfasis");
        }
    }

    #[test]
    fn contrast_of_black_on_white_is_21() {
        assert!((contrast(Color::hex(0x000000), Color::hex(0xFFFFFF)) - 21.0).abs() < 0.01);
        assert!((contrast(Color::hex(0x777777), Color::hex(0x777777)) - 1.0).abs() < 0.01);
    }
}
