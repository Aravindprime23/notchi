//! El ecualizador del notch cerrado: alturas de las barras en función del
//! tiempo, deterministas y sin estado (como la animación CSS de la landing
//! de referencia: tres senos desfasados por barra).

/// Periodo base de la animación, en segundos.
pub const PERIOD_S: f64 = 0.9;
/// Frames por segundo del ecualizador con el notch cerrado (el reloj de
/// frames redondea al divisor del refresco que quede por encima).
pub const FPS: f64 = 8.0;
/// Altura (0..=1) de las barras en pausa.
pub const REST_LEVEL: f32 = 0.3;

/// Alturas (0..=1) de `n` barras en el instante `t` (segundos). Quietas y
/// bajas (`REST_LEVEL`) si no suena nada.
pub fn heights(t: f64, playing: bool, n: usize) -> Vec<f32> {
    if !playing {
        return vec![REST_LEVEL; n];
    }
    let w = std::f64::consts::TAU / PERIOD_S;
    (0..n)
        .map(|i| {
            let phase = i as f64 * 1.7;
            // Tres senos de periodos distintos, desfasados por barra, sumados
            // y llevados a 0,15..1.
            let s = (w * t + phase).sin() * 0.5 + (1.9 * w * t + 2.0 * phase).sin() * 0.3 + (0.7 * w * t + 0.5 * phase).sin() * 0.2;
            (0.575 + 0.425 * s as f32).clamp(0.15, 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_stay_in_range_and_move_while_playing() {
        let a = heights(0.0, true, 5);
        let b = heights(0.3, true, 5);
        assert_eq!(a.len(), 5);
        assert!(a.iter().chain(&b).all(|h| (0.0..=1.0).contains(h)));
        assert!(a != b);
        // Las barras no van todas a la vez.
        assert!(a.iter().any(|h| (h - a[0]).abs() > 0.05));
        // Nunca desaparecen del todo.
        assert!(a.iter().chain(&b).all(|h| *h >= 0.1));
    }

    #[test]
    fn bars_rest_low_and_still_when_paused() {
        assert_eq!(heights(0.0, false, 5), heights(5.0, false, 5));
        assert!(heights(0.0, false, 5).iter().all(|h| *h <= REST_LEVEL));
    }

    #[test]
    fn closed_fps_stays_near_8_on_common_displays() {
        for hz in [59.0, 60.0, 75.0, 120.0, 144.0, 165.0, 240.0] {
            let fps = hz / crate::frametime::ambient_divisor(hz, FPS) as f64;
            assert!((8.0..9.0).contains(&fps), "{hz} Hz -> {fps:.2} fps");
        }
    }
}
