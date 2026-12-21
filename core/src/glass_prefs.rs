//! Los ajustes del cristal (D133): lo que el usuario puede cambiar del
//! Esmerilado y del Líquido en Ajustes > Apariencia, sus rangos, el paso a
//! la `Tuning` que dibuja el sombreador y el ritmo de la copia de la
//! pantalla (D134). Cada cristal guarda los suyos; los de serie dibujan
//! exactamente lo de antes de que hubiera ajustes.

use crate::glass::{Tuning, FROST, LIGHT_TINT, LIQUID};
use crate::settings::Style;
use serde::{Deserialize, Serialize};

/// Claro u oscuro: según lo de detrás, o siempre uno.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlassMode {
    Auto,
    Dark,
    Light,
}

/// Cada cuánto sigue el cristal a lo de detrás (D134).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fluency {
    Saver,
    Normal,
    High,
    Max,
}

/// La optimización del desenfoque gaussiano de Direct2D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlurQuality {
    Fast,
    Balanced,
    Best,
}

/// Los ajustes de un cristal. Los números son factores o valores de la
/// `Tuning` (ver [`GlassPrefs::tuning`]), acotados a sus [`Range`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlassPrefs {
    pub mode: GlassMode,
    /// Factor sobre los dos desenfoques.
    pub blur: f32,
    /// Cuánto se ve lo de detrás: 1 menos el tinte mínimo del cristal oscuro.
    pub see_through: f32,
    /// Fuerza de la lupa del borde; la nitidez junto al borde la sigue.
    pub lens: f32,
    /// Factor sobre el brillo del filo y el resplandor.
    pub rim: f32,
    /// Separación de los canales en el borde.
    pub dispersion: f32,
    pub saturation: f32,
    /// Factor sobre la sombra.
    pub shadow: f32,
    pub fluency: Fluency,
    pub blur_quality: BlurQuality,
    /// Con la mascota dormida, el cristal se congela (O23).
    pub freeze_in_rest: bool,
}

/// Lo que puede valer un ajuste y su paso en el deslizador.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

impl Range {
    pub fn clamp(self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }
}

pub const BLUR: Range = Range {
    min: 0.25,
    max: 3.0,
    step: 0.05,
};
pub const SEE_THROUGH: Range = Range {
    min: 0.40,
    max: 1.0,
    step: 0.02,
};
/// Hasta 1,15: con `RIM_FOLD_GUARD` 0,85 la lupa sigue sin doblar el borde.
pub const LENS: Range = Range {
    min: 0.0,
    max: 1.15,
    step: 0.05,
};
pub const RIM: Range = Range {
    min: 0.0,
    max: 2.0,
    step: 0.05,
};
pub const DISPERSION: Range = Range {
    min: 0.0,
    max: 0.08,
    step: 0.005,
};
pub const SATURATION: Range = Range {
    min: 0.5,
    max: 2.2,
    step: 0.05,
};
pub const SHADOW: Range = Range {
    min: 0.0,
    max: 2.0,
    step: 0.05,
};

/// Cuánto más tiñe el cristal claro que el oscuro como mínimo: con el
/// Líquido de serie da 0,42.
const LIGHT_TINT_EXTRA: f32 = 0.22;

impl GlassPrefs {
    /// Los de serie de un cristal: dibujan lo de antes de los ajustes. El
    /// Líquido cambia solo de lado (lo pidió el propietario); el Esmerilado
    /// sigue siempre oscuro. Un estilo sin cristal da los del Líquido.
    pub fn defaults(style: Style) -> GlassPrefs {
        let (t, mode) = match style {
            Style::Frost => (&FROST, GlassMode::Dark),
            _ => (&LIQUID, GlassMode::Auto),
        };
        GlassPrefs {
            mode,
            blur: 1.0,
            see_through: 1.0 - t.tint.0,
            lens: t.lens,
            rim: 1.0,
            dispersion: t.dispersion,
            saturation: t.saturation,
            shadow: 1.0,
            fluency: Fluency::Normal,
            blur_quality: BlurQuality::Balanced,
            freeze_in_rest: true,
        }
    }

    /// La `Tuning` que dibujan estos ajustes sobre la de serie `base`.
    pub fn tuning(&self, base: &Tuning) -> Tuning {
        Tuning {
            frost: (base.frost.0 * self.blur, base.frost.1 * self.blur),
            lens: self.lens,
            rim_sharp: self.lens.min(1.0),
            dispersion: self.dispersion,
            saturation: self.saturation,
            tint: (1.0 - self.see_through, base.tint.1),
            rim: base.rim * self.rim,
            glow: base.glow * self.rim,
            contrast: base.contrast,
        }
    }

    /// El tinte mínimo hacia blanco del cristal claro.
    pub fn light_tint_min(&self) -> f32 {
        (1.0 - self.see_through + LIGHT_TINT_EXTRA).clamp(0.0, LIGHT_TINT.1)
    }

    /// Cada número dentro de su rango; uno que no es finito vuelve al de
    /// serie de `style`.
    pub fn clamped(self, style: Style) -> Self {
        let d = Self::defaults(style);
        let fit = |v: f32, r: Range, serie: f32| if v.is_finite() { r.clamp(v) } else { serie };
        Self {
            blur: fit(self.blur, BLUR, d.blur),
            see_through: fit(self.see_through, SEE_THROUGH, d.see_through),
            lens: fit(self.lens, LENS, d.lens),
            rim: fit(self.rim, RIM, d.rim),
            dispersion: fit(self.dispersion, DISPERSION, d.dispersion),
            saturation: fit(self.saturation, SATURATION, d.saturation),
            shadow: fit(self.shadow, SHADOW, d.shadow),
            ..self
        }
    }

    /// Lee unos ajustes campo a campo sobre los de serie de `style`: lo que
    /// no se entiende se queda con el de serie y lo demás se conserva.
    pub fn from_value(v: &serde_json::Value, style: Style) -> Self {
        let mut p = Self::defaults(style);
        let Some(o) = v.as_object() else { return p };
        fn take<T: serde::de::DeserializeOwned>(o: &serde_json::Map<String, serde_json::Value>, key: &str, into: &mut T) {
            if let Some(v) = o.get(key).and_then(|v| serde_json::from_value(v.clone()).ok()) {
                *into = v;
            }
        }
        take(o, "mode", &mut p.mode);
        take(o, "blur", &mut p.blur);
        take(o, "see_through", &mut p.see_through);
        take(o, "lens", &mut p.lens);
        take(o, "rim", &mut p.rim);
        take(o, "dispersion", &mut p.dispersion);
        take(o, "saturation", &mut p.saturation);
        take(o, "shadow", &mut p.shadow);
        take(o, "fluency", &mut p.fluency);
        take(o, "blur_quality", &mut p.blur_quality);
        take(o, "freeze_in_rest", &mut p.freeze_in_rest);
        p
    }
}

/// Lo que enseña un deslizador: el porcentaje sobre el de serie, o sobre
/// el máximo si el de serie es 0.
pub fn shown_percent(value: f32, serie: f32, range: Range) -> u32 {
    let of = if serie > 0.0 { serie } else { range.max };
    if of <= 0.0 {
        return 0;
    }
    (value / of * 100.0).round().max(0.0) as u32
}

/// Lo mínimo entre dos copias de la pantalla, en ms (D134), según la
/// fluidez, si el notch está abierto o moviéndose y la frecuencia del
/// monitor (0 si no se sabe).
pub fn pace_ms(f: Fluency, open_or_moving: bool, refresh_hz: u32) -> u32 {
    match (f, open_or_moving) {
        (Fluency::Saver, false) => 100,
        (Fluency::Saver, true) => 33,
        (Fluency::Normal, false) => 50,
        (Fluency::High, false) => 33,
        (Fluency::Normal | Fluency::High, true) => 16,
        (Fluency::Max, _) => {
            let hz = if refresh_hz == 0 { 60 } else { refresh_hz.clamp(30, 240) };
            1000 / hz
        }
    }
}

/// La sombra con su factor, con un tope para que no ensucie lo de detrás.
pub fn shadow_scaled(alpha: f32, factor: f32) -> f32 {
    (alpha * factor).clamp(0.0, 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::{contrast, rim_offset, thickness, tint_for_contrast, LIGHT_WHITE};

    const GLASSES: [Style; 2] = [Style::Frost, Style::Liquid];

    fn base(style: Style) -> &'static Tuning {
        if style == Style::Frost {
            &FROST
        } else {
            &LIQUID
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn defaults_draw_what_ships_today() {
        for style in GLASSES {
            let b = base(style);
            let t = GlassPrefs::defaults(style).tuning(b);
            let ok = close(t.frost.0, b.frost.0)
                && close(t.frost.1, b.frost.1)
                && close(t.lens, b.lens)
                && close(t.rim_sharp, b.rim_sharp)
                && close(t.dispersion, b.dispersion)
                && close(t.saturation, b.saturation)
                && close(t.tint.0, b.tint.0)
                && close(t.tint.1, b.tint.1)
                && close(t.rim, b.rim)
                && close(t.glow, b.glow)
                && close(t.contrast, b.contrast);
            assert!(ok, "{style:?}: {t:?} frente a {b:?}");
        }
    }

    #[test]
    fn default_modes() {
        assert_eq!(GlassPrefs::defaults(Style::Liquid).mode, GlassMode::Auto);
        assert_eq!(GlassPrefs::defaults(Style::Frost).mode, GlassMode::Dark);
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(d.fluency, Fluency::Normal);
        assert_eq!(d.blur_quality, BlurQuality::Balanced);
        assert!(d.freeze_in_rest);
    }

    #[test]
    fn every_default_sits_inside_its_range() {
        let inside = |v: f32, r: Range| v > r.min && v < r.max;
        for style in GLASSES {
            let d = GlassPrefs::defaults(style);
            assert!(inside(d.blur, BLUR), "{style:?}");
            assert!(inside(d.see_through, SEE_THROUGH), "{style:?}");
            assert!(inside(d.rim, RIM), "{style:?}");
            assert!(inside(d.saturation, SATURATION), "{style:?}");
            assert!(inside(d.shadow, SHADOW), "{style:?}");
        }
        let l = GlassPrefs::defaults(Style::Liquid);
        assert!(inside(l.lens, LENS) && inside(l.dispersion, DISPERSION));
        // El Esmerilado no tiene lupa ni arcoíris: empiezan a la izquierda.
        let f = GlassPrefs::defaults(Style::Frost);
        assert_eq!((f.lens, f.dispersion), (LENS.min, DISPERSION.min));
    }

    #[test]
    fn the_rim_never_folds_at_max_lens() {
        for h in [6.0, 30.0, 140.0, 400.0] {
            let th = thickness(h);
            let mag = th.mag * LENS.max;
            let (mut last, mut d) = (-1.0f32, 0.0f32);
            while d <= th.bevel + 2.0 {
                let sample = d + rim_offset(d, th.bevel, mag);
                assert!(sample > last, "alto {h}: la muestra a {d} volvió atrás");
                last = sample;
                d += 0.05;
            }
        }
    }

    /// Cada ajuste numérico puesto en su mínimo y en su máximo, de uno en uno.
    fn extremes(style: Style) -> Vec<GlassPrefs> {
        let d = GlassPrefs::defaults(style);
        let mut out = Vec::new();
        for r in [BLUR, SEE_THROUGH, LENS, RIM, DISPERSION, SATURATION, SHADOW] {
            for v in [r.min, r.max] {
                let mut p = d;
                match r {
                    _ if r == BLUR => p.blur = v,
                    _ if r == SEE_THROUGH => p.see_through = v,
                    _ if r == LENS => p.lens = v,
                    _ if r == RIM => p.rim = v,
                    _ if r == DISPERSION => p.dispersion = v,
                    _ if r == SATURATION => p.saturation = v,
                    _ => p.shadow = v,
                }
                out.push(p);
            }
        }
        out
    }

    /// El material como lo hace el sombreador: avivado con la saturación.
    fn material(c: [f32; 3], saturation: f32) -> [f32; 3] {
        let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        c.map(|v| (l + (v - l) * saturation).clamp(0.0, 1.0))
    }

    fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }

    const BACKDROPS: [[f32; 3]; 3] = [[1.0; 3], [0.0; 3], [0.5; 3]];

    #[test]
    fn white_ink_reads_at_every_extreme() {
        let (white, black) = ([1.0; 3], [0.0; 3]);
        for style in GLASSES {
            for p in extremes(style) {
                let t = p.tuning(base(style));
                for c in BACKDROPS {
                    let m = material(c, t.saturation);
                    let k = tint_for_contrast(m, white, black, t.tint.0, t.tint.1, t.contrast);
                    assert!(contrast(mix(m, black, k), white) >= 4.5, "{style:?} {p:?} sobre {c:?}");
                }
            }
        }
    }

    #[test]
    fn dark_ink_reads_at_every_extreme() {
        let ink = crate::look::LIGHT.ink;
        let ink = [ink.r, ink.g, ink.b];
        let pale = [LIGHT_WHITE; 3];
        for style in GLASSES {
            for p in extremes(style) {
                let t = p.tuning(base(style));
                for c in BACKDROPS {
                    let m = material(c, t.saturation);
                    let k = tint_for_contrast(m, ink, pale, p.light_tint_min(), LIGHT_TINT.1, t.contrast);
                    assert!(contrast(mix(m, pale, k), ink) >= 4.5, "{style:?} {p:?} sobre {c:?}");
                }
            }
        }
    }

    #[test]
    fn pace_table() {
        assert_eq!(pace_ms(Fluency::Saver, false, 60), 100);
        assert_eq!(pace_ms(Fluency::Saver, true, 60), 33);
        assert_eq!(pace_ms(Fluency::Normal, false, 60), 50);
        assert_eq!(pace_ms(Fluency::Normal, true, 60), 16);
        assert_eq!(pace_ms(Fluency::High, false, 60), 33);
        assert_eq!(pace_ms(Fluency::High, true, 60), 16);
        assert_eq!(pace_ms(Fluency::Max, false, 144), 6);
        assert_eq!(pace_ms(Fluency::Max, true, 144), 6);
        assert_eq!(pace_ms(Fluency::Max, false, 0), 16, "sin saber la frecuencia, 60 Hz");
        assert_eq!(pace_ms(Fluency::Max, false, 500), 4, "tope de 240 Hz");
    }

    #[test]
    fn percent_shown() {
        assert_eq!(shown_percent(1.0, 1.0, BLUR), 100);
        assert_eq!(shown_percent(0.5, 1.0, BLUR), 50);
        assert_eq!(shown_percent(0.0, 0.0, LENS), 0);
        assert_eq!(shown_percent(LENS.max, 0.0, LENS), 100);
    }

    #[test]
    fn the_light_tint_starts_at_042() {
        let l = GlassPrefs::defaults(Style::Liquid);
        assert!((l.light_tint_min() - LIGHT_TINT.0).abs() < 1e-6);
        let mut opaque = l;
        opaque.see_through = SEE_THROUGH.min;
        assert!(opaque.light_tint_min() <= LIGHT_TINT.1);
    }

    #[test]
    fn shadows_scale_with_a_cap() {
        assert_eq!(shadow_scaled(0.2, 1.0), 0.2);
        assert_eq!(shadow_scaled(0.2, 0.0), 0.0);
        assert_eq!(shadow_scaled(0.3, 2.0), 0.6);
        assert_eq!(shadow_scaled(0.5, 2.0), 0.6);
    }

    #[test]
    fn clamping_cuts_and_heals() {
        let mut p = GlassPrefs::defaults(Style::Liquid);
        p.blur = 99.0;
        p.rim = f32::NAN;
        p.lens = -3.0;
        let c = p.clamped(Style::Liquid);
        assert_eq!(c.blur, BLUR.max);
        assert_eq!(c.rim, 1.0, "lo que no es un número vuelve al de serie");
        assert_eq!(c.lens, LENS.min);
    }

    #[test]
    fn reading_keeps_what_it_understands() {
        let v = serde_json::json!({"blur": "mucho", "rim": 1.5, "mode": "Nope", "fluency": "High"});
        let p = GlassPrefs::from_value(&v, Style::Liquid);
        let d = GlassPrefs::defaults(Style::Liquid);
        assert_eq!(p.rim, 1.5);
        assert_eq!(p.blur, d.blur);
        assert_eq!(p.mode, d.mode);
        assert_eq!(p.fluency, Fluency::High);
        // Algo que ni es un objeto: los de serie.
        assert_eq!(
            GlassPrefs::from_value(&serde_json::json!(7), Style::Frost),
            GlassPrefs::defaults(Style::Frost)
        );
    }
}
