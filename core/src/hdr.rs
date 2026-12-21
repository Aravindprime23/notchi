//! Escritorios en HDR para la copia de pantalla del cristal (D113).
//!
//! Con el HDR encendido, Windows compone el escritorio en scRGB: luz lineal,
//! primarios de sRGB, medios flotantes, 1,0 = 80 nits. Las ventanas normales
//! (SDR) quedan al "brillo del contenido SDR" que tenga Windows, así que su
//! blanco está bastante por encima de 1,0. El cristal muestrea sRGB de 8
//! bits, así que cada copia se baja: se divide por ese blanco, se recorta
//! (lo más brillante que el blanco queda blanco) y se codifica en gamma. Las
//! ventanas SDR salen como se ven.

/// El blanco SDR cuando Windows no lo dice (200 nits, en unidades scRGB).
pub const DEFAULT_WHITE: f32 = 2.5;

/// El blanco SDR en unidades scRGB para el `SDRWhiteLevel` de Windows
/// (1000 = 80 nits), entre 80 y 600 nits.
pub fn white_from_level(level: u32) -> f32 {
    (level as f32 / 1000.0).clamp(1.0, 7.5)
}

/// Un medio flotante IEEE 754 como f32.
pub fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((h >> 10) & 0x1f) as i32;
    let man = (h & 0x3ff) as f32;
    let mag = match exp {
        0 => man * 2f32.powi(-24),
        31 if man == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + man / 1024.0) * 2f32.powi(e - 15),
    };
    sign * mag
}

/// Codificación sRGB de un valor lineal entre 0 y 1.
pub fn srgb_encode(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Cada patrón de bits de un medio flotante con su valor sRGB de 8 bits,
/// para un blanco SDR: tres consultas a la tabla por píxel.
pub struct HalfToSrgb {
    white: f32,
    table: Vec<u8>,
}

impl HalfToSrgb {
    pub fn new(white: f32) -> Self {
        let white = if white.is_finite() && white > 0.0 { white } else { DEFAULT_WHITE };
        let table = (0..=u16::MAX)
            .map(|h| {
                let v = half_to_f32(h) / white;
                // Lo negativo (fuera de gama) y NaN son negro; más allá del blanco, blanco.
                let v = if v > 0.0 { v.min(1.0) } else { 0.0 };
                (srgb_encode(v) * 255.0).round() as u8
            })
            .collect();
        Self { white, table }
    }

    pub fn white(&self) -> f32 {
        self.white
    }

    /// Una fila de medios flotantes RGBA (8 bytes por píxel, little-endian)
    /// a BGRA de 8 bits (4 bytes por píxel), alfa opaco.
    pub fn convert_row(&self, src: &[u8], dst: &mut [u8]) {
        let half = |p: &[u8; 8], i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]) as usize;
        for (s, d) in src.as_chunks::<8>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
            d[0] = self.table[half(s, 2)];
            d[1] = self.table[half(s, 1)];
            d[2] = self.table[half(s, 0)];
            d[3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_read_right() {
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0x4000), 2.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0xBC00), -1.0);
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        assert!(half_to_f32(0x7C00).is_infinite());
        assert!(half_to_f32(0x7E00).is_nan());
        // 2,5 = 1,25 * 2^1
        assert_eq!(half_to_f32(0x4100), 2.5);
    }

    #[test]
    fn sdr_white_lands_on_white_and_mid_grey_on_mid_grey() {
        let t = HalfToSrgb::new(2.5);
        let px = |h: u16| {
            let mut d = [0u8; 4];
            let s = [h.to_le_bytes(), h.to_le_bytes(), h.to_le_bytes(), 0x3C00u16.to_le_bytes()].concat();
            t.convert_row(&s, &mut d);
            d
        };
        assert_eq!(px(0x4100), [255, 255, 255, 255], "el blanco SDR (2,5) es blanco");
        assert_eq!(px(0x4500), [255, 255, 255, 255], "un brillo por encima del blanco se recorta");
        assert_eq!(px(0x0000), [0, 0, 0, 255]);
        assert_eq!(px(0xBC00), [0, 0, 0, 255], "fuera de gama es negro");
        assert_eq!(px(0x7E00), [0, 0, 0, 255], "NaN es negro");
        // El gris al 50 % de sRGB es 0,214 lineal: 0,214 * 2,5 = 0,535 scRGB (medio 0x3848).
        let g = px(0x3848)[0];
        assert!((126..=130).contains(&g), "el gris medio salió {g}");
    }

    #[test]
    fn rows_turn_rgba_into_bgra() {
        let t = HalfToSrgb::new(1.0);
        let s = [0x3C00u16, 0x0000, 0x0000, 0x3C00]
            .iter()
            .flat_map(|h| h.to_le_bytes())
            .collect::<Vec<u8>>();
        let mut d = [0u8; 4];
        t.convert_row(&s, &mut d);
        assert_eq!(d, [0, 0, 255, 255], "el rojo llega al byte R de BGRA");
    }

    #[test]
    fn windows_levels_map_to_scrgb() {
        assert_eq!(white_from_level(1000), 1.0);
        assert_eq!(white_from_level(2500), 2.5);
        assert_eq!(white_from_level(0), 1.0);
        assert_eq!(white_from_level(100_000), 7.5);
        assert_eq!(HalfToSrgb::new(f32::NAN).white(), DEFAULT_WHITE);
    }
}
