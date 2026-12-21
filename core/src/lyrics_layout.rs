//! Disposición de la columna de letra del modo Letras: qué filas se ven, a
//! qué altura, con qué escala y qué alfa, con la línea actual centrada y un
//! desplazamiento continuo hacia la siguiente. Una línea larga se parte en
//! varias filas en vez de cortarse con puntos suspensivos: cada línea trae su
//! alto medido y las vecinas se apartan lo que ocupa.

/// Una fila de letra a dibujar.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Índice de la línea en la letra.
    pub index: usize,
    /// Centro vertical, relativo al borde superior del área.
    pub y: f32,
    /// Alto de la línea (una o varias filas de texto).
    pub h: f32,
    /// 1 la línea actual, menor las demás.
    pub scale: f32,
    /// 1 la línea actual, atenuadas las demás.
    pub alpha: f32,
}

/// Escala y alfa de las líneas que no son la actual.
pub const OTHER_SCALE: f32 = 0.93;
pub const OTHER_ALPHA: f32 = 0.30;

/// Las filas visibles de una letra cuyas líneas miden `heights` (una por
/// línea), separadas por `gap`, con `current` como línea actual (None:
/// ninguna aún, todas atenuadas) y `progress` (0..1) dentro de la línea
/// actual hacia la siguiente. La actual queda centrada en el área de alto
/// `viewport_h`; el avance desplaza la lista hacia arriba de forma continua
/// (smoothstep) hasta centrar la siguiente. Solo se devuelven las filas que
/// tocan el área, más un margen de una línea por cada lado.
pub fn rows(heights: &[f32], current: Option<usize>, progress: f32, viewport_h: f32, gap: f32) -> Vec<Row> {
    let n = heights.len();
    if n == 0 {
        return Vec::new();
    }
    let centers = centers(heights, gap);
    let p = smoothstep(progress.clamp(0.0, 1.0));
    // Qué punto de la lista ocupa el centro: la actual, desplazada `p` hacia
    // la siguiente.
    let anchor = match current {
        Some(c) if c < n => {
            let next = centers.get(c + 1).copied().unwrap_or(centers[c]);
            centers[c] + (next - centers[c]) * p
        }
        _ => centers[0],
    };
    let mid = viewport_h / 2.0;
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    (0..n)
        .filter_map(|i| {
            let h = heights[i].max(0.0);
            let y = mid + centers[i] - anchor;
            let margin = h.max(1.0);
            if y + h / 2.0 < -margin || y - h / 2.0 > viewport_h + margin {
                return None;
            }
            let (scale, alpha) = match current {
                Some(c) if i == c => (mix(1.0, OTHER_SCALE, p), mix(1.0, OTHER_ALPHA, p)),
                Some(c) if i == c + 1 => (mix(OTHER_SCALE, 1.0, p), mix(OTHER_ALPHA, 1.0, p)),
                _ => (OTHER_SCALE, OTHER_ALPHA),
            };
            Some(Row {
                index: i,
                y,
                h,
                scale,
                alpha,
            })
        })
        .collect()
}

/// El centro de cada línea desde el borde superior de la primera.
fn centers(heights: &[f32], gap: f32) -> Vec<f32> {
    offsets(heights, gap)
        .into_iter()
        .zip(heights)
        .map(|(top, h)| top + h.max(0.0) / 2.0)
        .collect()
}

/// El borde superior de cada línea apilada (letra plana): la primera en 0 y
/// cada una tras la anterior más `gap`.
pub fn offsets(heights: &[f32], gap: f32) -> Vec<f32> {
    let mut y = 0.0;
    heights
        .iter()
        .map(|h| {
            let top = y;
            y += h.max(0.0) + gap;
            top
        })
        .collect()
}

/// Lo que mide la letra apilada entera (sin el hueco tras la última).
pub fn content_height(heights: &[f32], gap: f32) -> f32 {
    let sum: f32 = heights.iter().map(|h| h.max(0.0)).sum();
    sum + gap * heights.len().saturating_sub(1) as f32
}

/// Si una letra se muestra sincronizada: solo si lo es y la canción tiene
/// duración conocida. Sin duración (radio, directos) la posición no casa con
/// la letra y se muestra como texto plano.
pub fn synced_view(synced: bool, has_duration: bool) -> bool {
    synced && has_duration
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(r: &[Row], i: usize) -> &Row {
        r.iter().find(|x| x.index == i).unwrap()
    }

    /// Las alturas de `n` líneas de una fila cada una.
    fn even(n: usize) -> Vec<f32> {
        vec![24.0; n]
    }

    #[test]
    fn current_line_is_centred_and_full_size() {
        let r = rows(&even(10), Some(4), 0.0, 108.0, 0.0);
        let cur = row(&r, 4);
        assert!((cur.y - 54.0).abs() < 1e-3 && cur.scale == 1.0 && cur.alpha == 1.0);
        assert_eq!(cur.h, 24.0);
        let next = row(&r, 5);
        assert!((next.y - 78.0).abs() < 1e-3 && next.scale < 1.0 && next.alpha < 1.0);
        let prev = row(&r, 3);
        assert!((prev.y - 30.0).abs() < 1e-3);
    }

    #[test]
    fn progress_slides_the_list_up_smoothly() {
        let a = rows(&even(10), Some(4), 0.0, 108.0, 0.0);
        let b = rows(&even(10), Some(4), 0.5, 108.0, 0.0);
        let c = rows(&even(10), Some(4), 1.0, 108.0, 0.0);
        let (ya, yb, yc) = (row(&a, 5).y, row(&b, 5).y, row(&c, 5).y);
        assert!(yb < ya && yb > 54.0);
        // Al completar el avance la siguiente ocupa el centro.
        assert!((yc - 54.0).abs() < 1e-3);
        // Y la actual pierde tamaño y alfa a la vez que la siguiente los gana.
        assert!(row(&b, 4).scale < 1.0 && row(&b, 5).scale > OTHER_SCALE);
        assert!(row(&b, 4).alpha < 1.0 && row(&b, 5).alpha > OTHER_ALPHA);
    }

    #[test]
    fn wrapped_lines_take_their_height_and_never_overlap() {
        // La línea 2 ocupa tres filas: las vecinas se apartan lo que mide.
        let h = [20.0, 20.0, 60.0, 20.0, 20.0];
        let r = rows(&h, Some(2), 0.0, 108.0, 6.0);
        let cur = row(&r, 2);
        assert!((cur.y - 54.0).abs() < 1e-3 && cur.h == 60.0);
        assert!((row(&r, 1).y - (54.0 - 30.0 - 6.0 - 10.0)).abs() < 1e-3);
        assert!((row(&r, 3).y - (54.0 + 30.0 + 6.0 + 10.0)).abs() < 1e-3);
        for w in r.windows(2) {
            assert!(w[0].y + w[0].h / 2.0 + 6.0 <= w[1].y - w[1].h / 2.0 + 1e-3);
        }
        // A mitad de avance hacia la siguiente, el centro está entre las dos.
        let half = rows(&h, Some(2), 0.5, 108.0, 6.0);
        assert!(row(&half, 3).y > 54.0 && row(&half, 3).y < 100.0);
        let done = rows(&h, Some(2), 1.0, 108.0, 6.0);
        assert!((row(&done, 3).y - 54.0).abs() < 1e-3);
    }

    #[test]
    fn plain_offsets_stack_the_lines() {
        assert_eq!(offsets(&[18.0, 36.0, 18.0], 4.0), vec![0.0, 22.0, 62.0]);
        assert_eq!(content_height(&[18.0, 36.0, 18.0], 4.0), 80.0);
        assert!(offsets(&[], 4.0).is_empty());
        assert_eq!(content_height(&[], 4.0), 0.0);
    }

    #[test]
    fn synced_lyrics_need_a_known_duration() {
        assert!(synced_view(true, true));
        assert!(!synced_view(true, false));
        assert!(!synced_view(false, true));
        assert!(!synced_view(false, false));
    }

    #[test]
    fn only_visible_rows_are_returned() {
        let r = rows(&even(100), Some(50), 0.0, 108.0, 0.0);
        assert!(r.len() <= 8, "{}", r.len());
        assert!(r.iter().all(|x| x.y > -24.0 && x.y < 132.0));
        // Sin línea actual (antes de la primera), la primera se centra y todas van atenuadas.
        let none = rows(&even(5), None, 0.0, 108.0, 0.0);
        assert!(none.iter().all(|x| x.alpha < 1.0));
        assert!((row(&none, 0).y - 54.0).abs() < 1e-3);
        assert!(rows(&[], None, 0.0, 108.0, 0.0).is_empty());
    }
}
