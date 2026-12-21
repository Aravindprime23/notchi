//! Cómo pinta el notch: su fondo, su tinta y su borde.
//!
//! Las páginas dibujan en un solo vocabulario, el del notch clásico: fondo
//! negro, contenido blanco a cierta opacidad y unos pocos acentos
//! (`geom::palette`). Un [`Look`] traduce ese vocabulario a sus propios
//! colores al pintar. [`CLASSIC`] pinta exactamente lo que se le pide;
//! [`SMOKE`] y [`LIGHT`] son los estilos ahumado y claro (D112).

use crate::geom::{palette, Color};

#[derive(Debug, PartialEq)]
pub struct Look {
    /// El relleno del notch: lo que el clásico pinta de negro.
    pub ground: Color,
    /// El contenido: lo que el clásico pinta de blanco.
    pub ink: Color,
    /// Línea fina alrededor del notch.
    pub border: Color,
    /// Fondo claro con contenido oscuro.
    pub light: bool,
}

pub const CLASSIC: Look = Look {
    ground: Color::black(1.0),
    ink: Color::white(1.0),
    border: palette::BORDER,
    light: false,
};

/// Cristal ahumado (D112): negro translúcido con un filo de luz; se intuye
/// lo de detrás sin desenfocarlo. El borde va en el vocabulario del clásico
/// (blanco a cierta opacidad).
pub const SMOKE: Look = Look {
    ground: Color::black(0.70),
    ink: Color::white(1.0),
    border: Color::white(0.22),
    light: false,
};

/// Claro (D112): blanco casi opaco con la tinta oscura.
pub const LIGHT: Look = Look {
    ground: Color::rgba(0.965, 0.965, 0.972, 0.96),
    ink: Color::rgba(0.11, 0.11, 0.118, 1.0),
    border: Color::white(0.12),
    light: true,
};

/// El cristal claro (D133): sobre lo claro, el Esmerilado y el Líquido se
/// vuelven blanquecinos y pintan con la tinta oscura del Claro. El fondo no
/// se usa con el cristal en marcha (lo pinta el sombreador).
pub const GLASS_LIGHT: Look = Look {
    ground: LIGHT.ground,
    ink: LIGHT.ink,
    border: LIGHT.border,
    light: true,
};

/// El `Look` de cada estilo. El cristal (esmerilado y líquido) pinta su
/// propio fondo y usa la tinta del ahumado.
pub fn look_for(style: crate::settings::Style) -> &'static Look {
    use crate::settings::Style;
    match style {
        Style::Classic => &CLASSIC,
        Style::Light => &LIGHT,
        Style::Smoke | Style::Frost | Style::Liquid => &SMOKE,
    }
}

impl Look {
    /// El color con el que pintar una forma que la página pidió en `c`.
    pub fn paint(&self, c: Color) -> Color {
        self.map(c)
    }

    /// El color con el que pintar texto (e iconos) que la página pidió en `c`.
    pub fn paint_text(&self, c: Color) -> Color {
        self.map(c)
    }

    fn map(&self, c: Color) -> Color {
        if self.ground == CLASSIC.ground && self.ink == CLASSIC.ink {
            return c;
        }
        if c.r == c.g && c.g == c.b {
            let base = match c.r {
                v if v <= 0.0 => self.ground,
                v if v >= 1.0 => self.ink,
                v => Color::lerp(self.ground, self.ink, v),
            };
            // El alfa se multiplica: un fondo translúcido (ahumado) sigue
            // siéndolo (D112).
            return base.with_alpha(base.a * c.a);
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_paints_what_it_is_given() {
        for c in [
            Color::white(0.62),
            Color::black(1.0),
            palette::GREEN,
            Color::rgba(0.16, 0.16, 0.16, 1.0),
            Color::hex(0x123456),
        ] {
            assert_eq!(CLASSIC.paint(c), c);
            assert_eq!(CLASSIC.paint_text(c), c);
        }
    }

    #[test]
    fn a_light_look_turns_greys_into_ink_on_its_ground() {
        let light = Look {
            ground: Color::hex(0xFFF1DE),
            ink: Color::hex(0x2B1B10),
            border: Color::black(0.1),
            light: true,
        };
        assert_eq!(light.paint(Color::black(1.0)), light.ground);
        assert_eq!(light.paint(Color::white(1.0)), light.ink);
        assert_eq!(light.paint(palette::TEXT_DIM), light.ink.with_alpha(0.62));
        assert_eq!(light.paint(palette::GREEN), palette::GREEN);
    }

    #[test]
    fn smoke_keeps_the_ground_translucent() {
        let g = SMOKE.paint(palette::ISLAND);
        assert!(g.a > 0.6 && g.a < 0.9, "{g:?}");
        assert_eq!(SMOKE.paint(Color::black(0.5)).a, g.a * 0.5, "el alfa se multiplica");
        assert_eq!(SMOKE.paint_text(palette::TEXT), palette::TEXT);
    }

    #[test]
    fn light_turns_ink_dark() {
        let ink = LIGHT.paint_text(Color::white(1.0));
        assert!(ink.luminance() < 0.15, "{ink:?}");
        assert!(LIGHT.paint(palette::ISLAND).luminance() > 0.85);
        assert!(LIGHT.light && !SMOKE.light);
    }

    #[test]
    fn inks_read_on_any_background() {
        use crate::settings_theme::contrast;
        // El fondo del notch sobre negro y sobre blanco detrás.
        for look in [&SMOKE, &LIGHT] {
            for behind in [Color::black(1.0), Color::white(1.0)] {
                let ground = look.paint(palette::ISLAND);
                let bg = Color::lerp(behind, ground.with_alpha(1.0), ground.a).with_alpha(1.0);
                let ink = look.paint_text(Color::white(1.0));
                assert!(contrast(ink, bg) >= 4.5, "{look:?} sobre {behind:?}: {}", contrast(ink, bg));
            }
        }
    }

    #[test]
    fn each_style_has_its_look() {
        use crate::settings::Style;
        assert_eq!(look_for(Style::Classic), &CLASSIC);
        assert_eq!(look_for(Style::Smoke), &SMOKE);
        assert_eq!(look_for(Style::Light), &LIGHT);
        // El cristal pinta su propio fondo; su tinta es la del ahumado.
        assert_eq!(look_for(Style::Liquid), &SMOKE);
        assert_eq!(look_for(Style::Frost), &SMOKE);
    }

    #[test]
    fn glass_light_has_dark_ink() {
        assert!(GLASS_LIGHT.light);
        assert_eq!(GLASS_LIGHT.ink, LIGHT.ink);
    }
}
