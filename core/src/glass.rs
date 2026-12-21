//! Las cuentas del cristal (estilos Esmerilado y Líquido, D113), apartadas
//! de Windows para probarlas aquí.
//!
//! El cristal líquido no solo desenfoca la luz, la dobla: el borde convexo
//! aumenta lo que tiene debajo como una lupa, el material es más grueso
//! cuanto más grande es la forma, y el tinte oscurece solo lo que haga falta
//! para que el texto se lea. El esmerilado es el mismo cristal con más
//! desenfoque, sin lupa ni dispersión y algo más oscuro. El renderer
//! (`app/src/glass.rs`) y su sombreador (`app/res/glass.hlsl`) usan los
//! números y fórmulas de aquí; la app les da lo que vio la copia de pantalla.
//!
//! Notchi no pasa el cristal a claro según lo de
//! detrás: siempre es oscuro y con la tinta blanca.

use crate::geom::lerp;
use crate::settings::Style;

/// Exponente del perfil del borde: la lupa mueve un punto a `d` del borde
/// `mag * (1 - d / bevel)^RIM_POWER` hacia el centro.
pub const RIM_POWER: f32 = 1.5;
/// `mag * RIM_POWER / bevel` queda por debajo de 1, así la posición que se
/// muestrea, `d + offset(d)`, sigue entrando a medida que `d` crece: el borde
/// aumenta lo que tiene debajo y nunca lo dobla sobre sí mismo.
pub const RIM_FOLD_GUARD: f32 = 0.85;

/// Altos (DIPs) donde el cristal es más fino (el notch cerrado) y más
/// grueso (una página abierta).
const THIN_H: f32 = 30.0;
const THICK_H: f32 = 140.0;

/// Lo sustancioso que es el cristal a un tamaño. Las longitudes, en DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thickness {
    /// 0 para el notch cerrado, 1 para una página abierta.
    pub t: f32,
    /// Ancho de la banda curva del borde.
    pub bevel: f32,
    /// Cuánto hacia dentro mira el píxel más exterior del borde.
    pub mag: f32,
    /// Alcance de la sombra bajo el notch, y cuánto cae. Juntos caben en el
    /// margen de clics del notch (12 DIPs), la parte de la ventana que cada
    /// frame redibuja alrededor.
    pub shadow_reach: f32,
    pub shadow_drop: f32,
}

/// El cristal más grande es más grueso: borde más ancho, más curvatura,
/// sombra más honda.
pub fn thickness(height: f32) -> Thickness {
    let t = ((height - THIN_H) / (THICK_H - THIN_H)).clamp(0.0, 1.0);
    let bevel = lerp(8.0, 20.0, t);
    Thickness {
        t,
        bevel,
        mag: RIM_FOLD_GUARD * bevel / RIM_POWER,
        shadow_reach: lerp(4.0, 6.5, t),
        shadow_drop: lerp(1.5, 2.5, t),
    }
}

/// Cuánto mueve la lupa hacia el centro un punto a `d` del borde.
pub fn rim_offset(d: f32, bevel: f32, mag: f32) -> f32 {
    if d >= bevel || bevel <= 0.0 {
        return 0.0;
    }
    mag * (1.0 - d.max(0.0) / bevel).powf(RIM_POWER)
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Luminancia relativa de WCAG de un color sRGB (componentes de 0 a 1).
pub fn rel_luminance(c: [f32; 3]) -> f32 {
    0.2126 * to_linear(c[0]) + 0.7152 * to_linear(c[1]) + 0.0722 * to_linear(c[2])
}

/// Contraste de WCAG, de 1 a 21.
pub fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (rel_luminance(a), rel_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}

/// El menor tinte, entre `min` y `max`, de `toward` mezclado en el color del
/// `material` del cristal que da a `ink` al menos `target` de contraste: deja
/// ver tanto de lo de detrás como permite la lectura. `max` si ni así basta.
pub fn tint_for_contrast(material: [f32; 3], ink: [f32; 3], toward: [f32; 3], min: f32, max: f32, target: f32) -> f32 {
    let ok = |t: f32| contrast(mix3(material, toward, t), ink) >= target;
    if ok(min) {
        return min;
    }
    if !ok(max) {
        return max;
    }
    let (mut lo, mut hi) = (min, max);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if ok(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// Lo que el cristal ve debajo: el color medio (sRGB, de 0 a 1), su
/// luminancia, lo movido que está (el salto medio de brillo entre vecinos) y
/// el color mediano (por canal), que unos pocos puntos claros u oscuros no
/// mueven como mueven la media.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Backdrop {
    pub mean: [f32; 3],
    pub lum: f32,
    pub busy: f32,
    pub median: [f32; 3],
    /// El color claro (percentil 85 por canal): con lo de detrás mitad claro
    /// y mitad oscuro, el texto tiene que leerse también sobre lo claro.
    pub bright: [f32; 3],
    /// El color oscuro (percentil 15 por canal): con el cristal claro y la
    /// tinta oscura, el texto tiene que leerse también sobre lo oscuro (D133).
    pub dark: [f32; 3],
}

/// Si hay que subir la copia a la GPU: la primera, cada copia nueva
/// (`generation` distinta de la subida) y tras perder la GPU.
pub fn needs_upload(generation: u64, uploaded: Option<u64>, has_copy: bool) -> bool {
    !has_copy || uploaded != Some(generation)
}

/// El contraste al que apunta el tinte: el 4,5:1 que pide el texto más un
/// margen para lo que el esmerilado y el borde hacen al color después.
pub const TEXT_CONTRAST: f32 = 4.8;

/// Muestrea una imagen BGRA (`stride` bytes por fila) dentro de `rect`
/// (píxeles; izquierda y arriba incluidas, derecha y abajo no), cada `step`
/// píxeles.
pub fn sample_backdrop(px: &[u8], stride: usize, rect: (i32, i32, i32, i32), step: usize) -> Option<Backdrop> {
    if stride < 4 {
        return None;
    }
    // Solo lo que hay en la imagen (un rectángulo puede salirse de ella si la
    // ventana creció y aún no llegó la copia siguiente).
    let (w, h) = ((stride / 4) as i32, (px.len() / stride) as i32);
    let (x0, y0, x1, y1) = (rect.0.max(0), rect.1.max(0), rect.2.min(w), rect.3.min(h));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let step = step.max(1);
    let at = |x: i32, y: i32| -> Option<[f32; 3]> {
        let o = y as usize * stride + x as usize * 4;
        px.get(o..o + 3)
            .map(|p| [p[2] as f32 / 255.0, p[1] as f32 / 255.0, p[0] as f32 / 255.0])
    };
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let (mut sum, mut n, mut steps, mut ns) = ([0.0f32; 3], 0u32, 0.0f32, 0u32);
    // Cuántas veces sale cada valor de 8 bits en cada canal, para la mediana.
    let mut tally = [[0u32; 256]; 3];
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            if let Some(c) = at(x, y) {
                for i in 0..3 {
                    sum[i] += c[i];
                    tally[i][(c[i] * 255.0).round() as usize] += 1;
                }
                n += 1;
                if let Some(r) = at(x + step as i32, y).filter(|_| x + (step as i32) < x1) {
                    steps += (luma(r) - luma(c)).abs();
                    ns += 1;
                }
                if let Some(d) = at(x, y + step as i32).filter(|_| y + (step as i32) < y1) {
                    steps += (luma(d) - luma(c)).abs();
                    ns += 1;
                }
            }
            x += step as i32;
        }
        y += step as i32;
    }
    if n == 0 {
        return None;
    }
    let mean = sum.map(|v| v / n as f32);
    // El valor de cada canal por debajo del cual queda la fracción `q`.
    let percentile = |q: f32| {
        tally.map(|t| {
            let (want, mut seen) = (((n as f32 * q).ceil() as u32).max(1), 0u32);
            t.iter()
                .position(|&k| {
                    seen += k;
                    seen >= want
                })
                .unwrap_or(0) as f32
                / 255.0
        })
    };
    let median = percentile(0.5);
    let bright = percentile(0.85);
    let dark = percentile(0.15);
    Some(Backdrop {
        mean,
        lum: luma(mean),
        busy: if ns > 0 { steps / ns as f32 } else { 0.0 },
        median,
        bright,
        dark,
    })
}

/// La sombra es más ligera sobre un fondo liso y más honda sobre uno movido
/// (texto, fotos), para que el cristal siempre se despegue de lo de detrás.
pub fn shadow_alpha(busy: f32, thick: f32) -> f32 {
    (0.10 + 0.06 * thick + 1.0 * busy).clamp(0.10, 0.30)
}

// ---------------------------------------------------------------- los dos cristales de Notchi

/// Cómo es cada cristal (valores propios de Notchi, D113).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// Desenfoque ligero y fuerte (DIPs de desviación típica), mezclados según
    /// el grosor del cristal.
    pub frost: (f32, f32),
    /// Fuerza de la lupa del borde (0: sin lupa).
    pub lens: f32,
    /// Cuánto se ve nítido lo de detrás junto al borde (0: igual de
    /// desenfocado en todo el cristal).
    pub rim_sharp: f32,
    /// Separación de los canales en el borde (el arcoíris de una lente).
    pub dispersion: f32,
    /// Cuánto aviva el color (1: igual).
    pub saturation: f32,
    /// Tinte hacia negro: el mínimo y el máximo que elige el contraste.
    pub tint: (f32, f32),
    /// Brillo del filo y resplandor justo dentro del borde.
    pub rim: f32,
    pub glow: f32,
    /// El contraste al que apunta el tinte con la tinta blanca; nunca por
    /// debajo del 4,5:1 del texto.
    pub contrast: f32,
}

/// Esmerilado: lo de detrás muy desenfocado y oscurecido, como el menú Inicio
/// de Windows 11; sin lupa, sin dispersión y con un filo discreto.
pub const FROST: Tuning = Tuning {
    frost: (10.0, 16.0),
    lens: 0.0,
    rim_sharp: 0.0,
    dispersion: 0.0,
    saturation: 1.12,
    tint: (0.46, 0.88),
    rim: 0.32,
    glow: 0.03,
    contrast: TEXT_CONTRAST,
};

/// Líquido: poco desenfoque, lupa en el borde, filo brillante y algo más de
/// color.
pub const LIQUID: Tuning = Tuning {
    frost: (2.0, 6.5),
    lens: 1.0,
    rim_sharp: 1.0,
    dispersion: 0.025,
    saturation: 1.6,
    tint: (0.20, 0.85),
    rim: 0.9,
    glow: 0.14,
    // Con el margen justo sobre el 4,5:1: más luz y color, como el boceto.
    contrast: 4.55,
};

// ---------------------------------------------------------------- el cristal claro (D133)

/// El blanco hacia el que se tiñe el cristal claro.
pub const LIGHT_WHITE: f32 = 0.985;
/// El tinte hacia blanco del cristal claro: el mínimo y el máximo de serie.
pub const LIGHT_TINT: (f32, f32) = (0.42, 0.88);
/// Pasa a claro por encima de esta luminancia de lo de detrás y vuelve a
/// oscuro por debajo de la otra; entre las dos no cambia.
pub const FLIP_TO_LIGHT: f32 = 0.62;
pub const FLIP_TO_DARK: f32 = 0.45;
/// Lo que tiene que durar el cruce (segundos).
pub const FLIP_HOLD: f64 = 0.25;

/// El cristal cambia entre claro y oscuro con lo de detrás, con una banda
/// muerta y una espera corta para que un fotograma claro que pasa no lo haga
/// parpadear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
    pub light: bool,
    /// Cuándo cruzó por primera vez hacia el otro lado (segundos), si cruzó.
    pending_since: Option<f64>,
}

impl Flip {
    pub fn new(light: bool) -> Self {
        Self {
            light,
            pending_since: None,
        }
    }

    /// Da la luminancia media de lo de detrás en `now`; true si cambió.
    pub fn update(&mut self, lum: f32, now: f64) -> bool {
        let wants = if self.light { lum >= FLIP_TO_DARK } else { lum > FLIP_TO_LIGHT };
        if wants == self.light {
            self.pending_since = None;
            return false;
        }
        match self.pending_since {
            None => {
                self.pending_since = Some(now);
                false
            }
            Some(t0) if now - t0 >= FLIP_HOLD => {
                self.light = wants;
                self.pending_since = None;
                true
            }
            Some(_) => false,
        }
    }

    /// Cuándo vence la espera de un cruce, si hay uno esperando: hace falta
    /// un frame entonces para que termine.
    pub fn pending_until(&self) -> Option<f64> {
        self.pending_since.map(|t| t + FLIP_HOLD)
    }

    /// Salta directamente al lado de lo de detrás (el primer frame, un cambio
    /// de modo, la vuelta del reposo).
    pub fn settle(&mut self, lum: f32) {
        self.light = lum > (FLIP_TO_LIGHT + FLIP_TO_DARK) / 2.0;
        self.pending_since = None;
    }
}

/// De dónde viene la luz que brilla en el filo (arriba a la izquierda).
pub const LIGHT_DIR: (f32, f32) = (-0.5, -0.866);

/// El cristal de un estilo, si lo es.
pub fn tuning_for(style: Style) -> Option<&'static Tuning> {
    match style {
        Style::Frost => Some(&FROST),
        Style::Liquid => Some(&LIQUID),
        Style::Classic | Style::Smoke | Style::Light => None,
    }
}

/// Si el cristal (y con él la copia de la pantalla) tiene que estar en
/// marcha: con el Esmerilado o el Líquido, el notch a la vista (spec 7.4) y
/// fuera de las capturas (`hidden_in_capture`, el ajuste del usuario; si no,
/// la copia lo vería a él mismo, D118). Si falta algo, nada: el estilo se
/// pinta como el Ahumado.
pub fn glass_wanted(style: Style, notch_visible: bool, hidden_in_capture: bool) -> bool {
    notch_visible && hidden_in_capture && tuning_for(style).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rim_magnifies_and_never_folds() {
        for h in [6.0, 30.0, 60.0, 100.0, 140.0, 400.0] {
            let th = thickness(h);
            let mut last = -1.0f32;
            let mut d = 0.0f32;
            while d <= th.bevel + 2.0 {
                let sample = d + rim_offset(d, th.bevel, th.mag);
                assert!(sample > last, "alto {h}: la muestra a {d} volvió atrás ({sample} <= {last})");
                last = sample;
                d += 0.05;
            }
            // El píxel más exterior mira más adentro; pasado el bisel nada se mueve.
            assert!((rim_offset(0.0, th.bevel, th.mag) - th.mag).abs() < 1e-5);
            assert_eq!(rim_offset(th.bevel, th.bevel, th.mag), 0.0);
        }
    }

    #[test]
    fn bigger_glass_is_thicker() {
        let closed = thickness(30.0);
        let page = thickness(160.0);
        assert_eq!(closed.t, 0.0);
        assert_eq!(page.t, 1.0);
        assert!(page.bevel > closed.bevel && page.mag > closed.mag);
        assert!(page.shadow_reach > closed.shadow_reach && page.shadow_drop > closed.shadow_drop);
        let mid = thickness(85.0);
        assert!(mid.bevel > closed.bevel && mid.bevel < page.bevel);
        // La sombra cabe en el margen de clics (12 DIPs), que se redibuja.
        assert!(page.shadow_reach + page.shadow_drop < 12.0);
    }

    #[test]
    fn contrast_matches_wcag() {
        assert!((contrast([1.0; 3], [0.0; 3]) - 21.0).abs() < 0.01);
        assert!((contrast([0.5; 3], [0.5; 3]) - 1.0).abs() < 1e-5);
        // #767676 sobre blanco es el clásico 4,54:1.
        let g = 0x76 as f32 / 255.0;
        assert!((contrast([g; 3], [1.0; 3]) - 4.54).abs() < 0.02);
    }

    #[test]
    fn tint_stops_where_text_becomes_readable() {
        let white = [1.0; 3];
        let black = [0.0; 3];
        // El texto blanco sobre una página naranja clara pide un tinte de verdad.
        let orange = [0.98, 0.70, 0.45];
        let t = tint_for_contrast(orange, white, black, 0.30, 0.9, 4.5);
        assert!(t > 0.30 && t < 0.9, "{t}");
        assert!(contrast(mix3(orange, black, t), white) >= 4.5);
        // ...y solo ese: un poco menos no llega.
        assert!(contrast(mix3(orange, black, t - 0.02), white) < 4.5);
        // Sobre una página oscura ya se lee con el mínimo.
        assert_eq!(tint_for_contrast([0.10, 0.10, 0.12], white, black, 0.30, 0.9, 4.5), 0.30);
        // Un objetivo imposible da el máximo.
        assert_eq!(tint_for_contrast([0.5; 3], [0.5; 3], black, 0.3, 0.6, 4.5), 0.6);
    }

    #[test]
    fn white_ink_reads_on_both_glasses_over_white() {
        // Lo peor que puede haber detrás de un cristal oscuro: blanco puro.
        for tuning in [&FROST, &LIQUID] {
            let t = tint_for_contrast([1.0; 3], [1.0; 3], [0.0; 3], tuning.tint.0, tuning.tint.1, tuning.contrast);
            assert!(contrast(mix3([1.0; 3], [0.0; 3], t), [1.0; 3]) >= 4.5, "{tuning:?}");
        }
    }

    #[test]
    fn backdrop_sampling_sees_colour_and_busyness() {
        // 8x4 BGRA: la mitad izquierda roja, la derecha blanca.
        let (w, h) = (8usize, 4usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                let c: [u8; 4] = if x < 4 { [0, 0, 255, 255] } else { [255, 255, 255, 255] };
                px[o..o + 4].copy_from_slice(&c);
            }
        }
        let left = sample_backdrop(&px, w * 4, (0, 0, 4, 4), 1).unwrap();
        assert_eq!(left.mean, [1.0, 0.0, 0.0]);
        assert_eq!(left.median, [1.0, 0.0, 0.0]);
        assert_eq!(left.busy, 0.0);
        let all = sample_backdrop(&px, w * 4, (0, 0, 8, 4), 1).unwrap();
        assert!((all.mean[0] - 1.0).abs() < 1e-6 && (all.mean[1] - 0.5).abs() < 1e-6);
        assert!(all.busy > 0.0);
        assert!(sample_backdrop(&px, w * 4, (2, 2, 2, 3), 1).is_none());
        // Un rectángulo que se sale solo lee lo que hay, nunca la fila siguiente.
        assert!(sample_backdrop(&px, w * 4, (-4, -4, 2, 2), 1).is_some());
        let right = sample_backdrop(&px, w * 4, (6, 0, 40, 1), 1).unwrap();
        assert_eq!(right.mean, [1.0, 1.0, 1.0]);
        assert!(sample_backdrop(&px, w * 4, (9, 0, 12, 4), 1).is_none());
    }

    #[test]
    fn every_new_copy_reaches_the_gpu() {
        assert!(needs_upload(1, None, false), "la primera");
        assert!(!needs_upload(1, Some(1), true), "la misma ya está");
        assert!(needs_upload(2, Some(1), true), "llegó una nueva");
        assert!(needs_upload(1, Some(1), false), "se perdió la GPU");
    }

    #[test]
    fn the_tint_looks_at_the_bright_part() {
        // Mitad blanca (una barra de pestañas) y mitad oscura (el fondo).
        let (w, h) = (20usize, 20usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h / 2 {
            for x in 0..w {
                px[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let b = sample_backdrop(&px, w * 4, (0, 0, w as i32, h as i32), 1).unwrap();
        assert!(b.bright[0] > 0.9, "{b:?}");
        let white = [1.0; 3];
        let t = tint_for_contrast(b.bright, white, [0.0; 3], LIQUID.tint.0, LIQUID.tint.1, LIQUID.contrast);
        assert!(
            contrast(mix3([1.0; 3], [0.0; 3], t), white) >= 4.5,
            "el texto se lee sobre la parte blanca"
        );
    }

    #[test]
    fn a_few_dark_specks_dont_lighten_the_tint_choice() {
        // Una página blanca con iconos y texto oscuros: 85 píxeles claros, 15 negros.
        let light = [0xF4u8, 0xF5, 0xF7];
        let mut px = Vec::new();
        for i in 0..100 {
            let c = if i % 7 == 0 || i % 13 == 0 { [0u8; 3] } else { light };
            px.extend_from_slice(&[c[2], c[1], c[0], 255]);
        }
        let b = sample_backdrop(&px, 40, (0, 0, 10, 10), 1).unwrap();
        let near = |a: f32, b: u8| (a - b as f32 / 255.0).abs() < 1e-6;
        assert!(
            near(b.median[0], light[0]) && near(b.median[1], light[1]) && near(b.median[2], light[2]),
            "{:?}",
            b.median
        );
        assert!(b.mean[0] < b.median[0] - 0.1);
        // Cristal oscuro con tinta blanca, tintado para la media, no llega a
        // 4,5:1 donde está casi todo el cristal; tintado para la mediana, sí.
        let (white, black) = ([1.0; 3], [0.0; 3]);
        let t_mean = tint_for_contrast(b.mean, white, black, 0.30, 0.88, 4.5);
        let t_median = tint_for_contrast(b.median, white, black, 0.30, 0.88, TEXT_CONTRAST);
        assert!(contrast(mix3(b.median, black, t_mean), white) < 4.5);
        assert!(contrast(mix3(b.median, black, t_median), white) >= 4.5);
    }

    #[test]
    fn the_dark_percentile_sees_the_dark_half() {
        // Mitad blanca y mitad negra, como en `the_tint_looks_at_the_bright_part`.
        let (w, h) = (20usize, 20usize);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h / 2 {
            for x in 0..w {
                px[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let b = sample_backdrop(&px, w * 4, (0, 0, w as i32, h as i32), 1).unwrap();
        assert!(b.dark[0] < 0.1, "{b:?}");
        assert!(b.bright[0] > 0.9, "{b:?}");
    }

    #[test]
    fn flip_waits_out_the_hold() {
        let mut f = Flip::new(false);
        assert!(!f.update(0.9, 0.0));
        assert!(!f.update(0.9, 0.2));
        assert_eq!(f.pending_until(), Some(0.25));
        assert!(f.update(0.9, 0.26));
        assert!(f.light);
        assert_eq!(f.pending_until(), None);
    }

    #[test]
    fn flip_ignores_a_short_crossing() {
        let mut f = Flip::new(false);
        f.update(0.9, 0.0);
        f.update(0.3, 0.1);
        assert_eq!(f.pending_until(), None);
        assert!(!f.update(0.3, 1.1));
        assert!(!f.light);
    }

    #[test]
    fn flip_has_a_dead_band() {
        let mut light = Flip::new(true);
        let mut dark = Flip::new(false);
        for t in [0.0, 0.5, 1.0, 2.0] {
            light.update(0.5, t);
            dark.update(0.5, t);
        }
        assert!(light.light);
        assert!(!dark.light);
    }

    #[test]
    fn settle_takes_the_side_at_once() {
        let mut f = Flip::new(false);
        f.settle(0.8);
        assert!(f.light);
        assert_eq!(f.pending_until(), None);
        f.settle(0.2);
        assert!(!f.light);
    }

    #[test]
    fn dark_ink_reads_on_light_glass_over_black() {
        let ink = crate::look::LIGHT.ink;
        let ink = [ink.r, ink.g, ink.b];
        let white = [LIGHT_WHITE; 3];
        let t = tint_for_contrast([0.0; 3], ink, white, LIGHT_TINT.0, LIGHT_TINT.1, TEXT_CONTRAST);
        assert!(contrast(mix3([0.0; 3], white, t), ink) >= 4.5, "{t}");
    }

    #[test]
    fn busy_backdrops_get_deeper_shadows() {
        assert!(shadow_alpha(0.0, 0.0) < shadow_alpha(0.1, 0.0));
        assert!(shadow_alpha(0.0, 0.0) < shadow_alpha(0.0, 1.0));
        assert_eq!(shadow_alpha(5.0, 1.0), 0.30);
    }

    #[test]
    fn frost_has_no_lens_and_more_blur_than_liquid() {
        assert_eq!(FROST.lens, 0.0);
        assert_eq!(FROST.dispersion, 0.0);
        assert_eq!(FROST.rim_sharp, 0.0);
        assert!(FROST.frost.0 > LIQUID.frost.0 && FROST.frost.1 > LIQUID.frost.1);
        // Algo más oscuro y menos vivo que el líquido.
        assert!(FROST.tint.0 > LIQUID.tint.0);
        assert!(FROST.saturation < LIQUID.saturation);
        assert!(LIQUID.lens > 0.0 && LIQUID.dispersion > 0.0);
        // El líquido, más luminoso y con más color que el esmerilado (el
        // boceto), pero sin bajar del 4,5:1 del texto.
        assert!(LIQUID.contrast >= 4.5 && LIQUID.contrast < FROST.contrast);
        assert!(LIQUID.saturation >= 1.5);
    }

    #[test]
    fn glass_runs_only_for_frost_or_liquid_while_the_notch_shows() {
        assert!(glass_wanted(Style::Frost, true, true));
        assert!(glass_wanted(Style::Liquid, true, true));
        for s in [Style::Classic, Style::Smoke, Style::Light] {
            assert!(!glass_wanted(s, true, true), "{s:?}");
            assert!(tuning_for(s).is_none());
        }
        // Escondido (pantalla completa): nada, ni con el líquido.
        assert!(!glass_wanted(Style::Frost, false, true));
        assert!(!glass_wanted(Style::Liquid, false, true));
        // Con el notch en las capturas el cristal se vería a sí mismo: nada
        // (se pinta como el Ahumado; D118).
        assert!(!glass_wanted(Style::Liquid, true, false));
        assert!(!glass_wanted(Style::Frost, true, false));
        assert_eq!(tuning_for(Style::Frost), Some(&FROST));
        assert_eq!(tuning_for(Style::Liquid), Some(&LIQUID));
    }
}
