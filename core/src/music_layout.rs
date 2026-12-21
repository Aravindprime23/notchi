//! Disposición de la página Música (sección 5.6 del diseño): dónde van la
//! carátula, los textos, la barra y los botones, en dp y relativo al cuerpo
//! del notch; y el formato de los tiempos.

use crate::geom::{Point, Rect};
use crate::timeline::Timeline;

/// Lado de la carátula.
pub const ART: f32 = 62.0;
/// Alto de los botones (píldoras de 22 como las del Pomodoro) y lado de los
/// redondos (letras, altavoz).
pub const BTN: f32 = 22.0;
/// Ancho de la píldora de reproducir y de las de anterior y siguiente.
pub const PLAY_W: f32 = 44.0;
pub const SKIP_W: f32 = 28.0;
/// Hueco entre botones vecinos (el de las píldoras del Pomodoro).
pub const BTN_GAP: f32 = 8.0;
/// Centro vertical de la fila de controles: termina en y = 120, antes de la
/// zona de los puntos de página (y = 121, D132).
const BTN_Y: f32 = 109.0;
/// Centro vertical de la barra de progreso y de sus tiempos.
const BAR_Y: f32 = 87.0;
/// Ancho del deslizador de volumen que aparece junto al altavoz.
pub const VOLUME_W: f32 = 72.0;
/// Margen derecho del tiempo restante.
const RIGHT_MARGIN: f32 = 25.0;
/// En modo Letras, el separador vertical y donde empieza la columna de letra.
pub const LYRICS_SPLIT_X: f32 = 252.0;
pub const LYRICS_COLUMN: Rect = Rect::new(264.0, 16.0, 234.0, 108.0);

/// Rectángulos de la página, relativos al cuerpo (origen en su esquina).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub art: Rect,
    pub title: Rect,
    pub artist: Rect,
    pub elapsed: Rect,
    pub bar: Rect,
    pub remaining: Rect,
    pub prev: Rect,
    pub play: Rect,
    pub next: Rect,
    pub lyrics_btn: Rect,
    pub volume_btn: Rect,
    pub volume_slider: Rect,
}

/// La disposición para un cuerpo `body` (420×140, o 520×140 en modo Letras,
/// donde la columna izquierda se estrecha).
pub fn layout(body: Rect, lyrics_mode: bool) -> Layout {
    let (x0, y0) = (body.x, body.y);
    // Borde derecho de la columna de texto y de la fila de la barra.
    let right = if lyrics_mode {
        LYRICS_SPLIT_X - 12.0
    } else {
        body.w - RIGHT_MARGIN
    };
    let bar_x = if lyrics_mode { 76.0 } else { 77.0 };
    let bar_right = if lyrics_mode { 184.0 } else { 337.0 };
    let play_x = if lyrics_mode { 131.0 } else { 210.0 };
    let text_x = 100.0;
    let btn_y = y0 + BTN_Y;
    let play = Rect::from_center(Point::new(x0 + play_x, btn_y), PLAY_W, BTN);
    let prev = Rect::new(play.x - BTN_GAP - SKIP_W, play.y, SKIP_W, BTN);
    let next = Rect::new(play.right() + BTN_GAP, play.y, SKIP_W, BTN);
    let (volume_btn, volume_slider) = if lyrics_mode {
        (Rect::new(0.0, 0.0, 0.0, 0.0), Rect::new(0.0, 0.0, 0.0, 0.0))
    } else {
        let vb = square_at(x0 + 367.0, btn_y, BTN);
        (vb, Rect::new(vb.x - BTN_GAP - VOLUME_W, btn_y - 7.0, VOLUME_W, 14.0))
    };
    let times_y = y0 + BAR_Y - 10.0;
    Layout {
        art: Rect::new(x0 + 22.0, y0 + 12.0, ART, ART),
        title: Rect::new(x0 + text_x, y0 + 37.0, right - text_x, 20.0),
        artist: Rect::new(x0 + text_x, y0 + 53.0, right - text_x, 20.0),
        elapsed: Rect::new(x0 + 25.0, times_y, bar_x - 25.0 - 4.0, 20.0),
        bar: Rect::new(x0 + bar_x, y0 + BAR_Y - 7.0, bar_right - bar_x, 14.0),
        remaining: Rect::new(x0 + bar_right + 6.0, times_y, right - bar_right - 6.0, 20.0),
        prev,
        play,
        next,
        lyrics_btn: square_at(x0 + 53.0, btn_y, BTN),
        volume_btn,
        volume_slider,
    }
}

/// Tiempo transcurrido y restante ("1:23", "-2:10"); "--:--" y vacío sin duración.
pub fn fmt_times(t: &Timeline, now: f64) -> (String, String) {
    if !t.has_duration() {
        return ("--:--".to_string(), String::new());
    }
    let pos = t.position_at(now).clamp(0.0, t.duration_s);
    (mmss(pos), format!("-{}", mmss(t.duration_s - pos)))
}

/// Segundos como "m:ss" o "h:mm:ss".
pub fn mmss(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// El volumen a pedir mientras se arrastra o al soltar el deslizador
/// (`target`), o None si no cambia respecto a `current`: mantener pulsado sin
/// mover no debe mandar una orden por frame.
pub fn volume_command(target: Option<f32>, current: f32) -> Option<f32> {
    target.filter(|t| (t - current).abs() > 0.001)
}

/// El silencio a pedir al pulsar el altavoz: el contrario del actual, o None
/// si aún no llegó el primer informe del volumen (no se sabe qué invertir).
pub fn mute_command(known: bool, muted: bool) -> Option<bool> {
    known.then_some(!muted)
}

/// Un rectángulo centrado en `(cx, cy)` de lado `d`.
pub fn square_at(cx: f32, cy: f32, d: f32) -> Rect {
    Rect::from_center(Point::new(cx, cy), d, d)
}

/// Frames por segundo que necesita la barra de progreso de una canción de
/// `duration_s` en una barra de `bar_dp` (O7): dos por cada dp que avanza el
/// relleno, entre 4 (los tiempos cambian de segundo con ≤ 0,25 s de retraso)
/// y 30. Una canción normal pide 4; antes eran 30 frames, casi todos iguales.
pub fn progress_fps(bar_dp: f32, duration_s: f64) -> f64 {
    if duration_s <= 0.0 {
        return 30.0;
    }
    (2.0 * bar_dp as f64 / duration_s).clamp(4.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_progress_bar_asks_only_the_frames_it_needs() {
        assert_eq!(progress_fps(200.0, 180.0), 4.0, "una canción de 3 min");
        assert_eq!(progress_fps(200.0, 10.0), 30.0, "un clip corto avanza deprisa");
        assert!((progress_fps(200.0, 40.0) - 10.0).abs() < 1e-9);
        assert_eq!(progress_fps(200.0, 0.0), 30.0);
    }

    #[test]
    fn layout_matches_the_spec() {
        let l = layout(Rect::new(0.0, 0.0, 420.0, 140.0), false);
        assert_eq!(l.art, Rect::new(22.0, 12.0, 62.0, 62.0));
        assert_eq!((l.bar.x, l.bar.right(), l.bar.center().y), (77.0, 337.0, 87.0));
        // La fila de controles: píldoras de 22 como las del Pomodoro, la de
        // reproducir más ancha y centrada en la página.
        assert_eq!((l.play.center().x, l.play.center().y), (210.0, 109.0));
        assert_eq!((l.play.w, l.play.h), (PLAY_W, BTN));
        assert_eq!((l.prev.w, l.next.w), (SKIP_W, SKIP_W));
        assert_eq!(l.prev.right() + BTN_GAP, l.play.x);
        assert_eq!(l.play.right() + BTN_GAP, l.next.x);
        assert_eq!(l.remaining.right(), 420.0 - 25.0);
        assert_eq!((l.lyrics_btn.center().x, l.lyrics_btn.center().y), (53.0, 109.0));
        assert_eq!(l.volume_btn.center().y, 109.0);
        assert_eq!(l.title.x, 100.0);
        assert_eq!(l.title.center().y, 47.0);
        assert_eq!(l.artist.center().y, 63.0);
        assert_eq!(l.elapsed.x, 25.0);
        // El deslizador de volumen queda a la izquierda del altavoz, en su
        // fila, sin tocar el botón siguiente.
        assert!(l.volume_slider.right() <= l.volume_btn.x);
        assert!(
            l.volume_slider.x >= l.next.right() + BTN_GAP,
            "{:?} pisa {:?}",
            l.volume_slider,
            l.next
        );
        assert_eq!(l.volume_slider.w, VOLUME_W);
    }

    #[test]
    fn controls_sit_above_the_page_dots() {
        // Los puntos de página van en y = 133 del cuerpo y su zona de pasar
        // el ratón empieza en 121 (`pages::header`); la fila de controles
        // termina antes, en las dos disposiciones.
        for (w, lyrics) in [(420.0, false), (520.0, true)] {
            let l = layout(Rect::new(0.0, 0.0, w, 140.0), lyrics);
            for r in [l.prev, l.play, l.next, l.lyrics_btn] {
                assert!(r.bottom() <= 120.0, "{r:?} (letras: {lyrics})");
            }
            // Y la barra de progreso no toca la fila de controles.
            assert!(l.bar.bottom() <= l.play.y, "{:?} toca {:?}", l.bar, l.play);
            // Los tiempos quedan bajo el texto del artista.
            assert!(l.elapsed.y >= l.artist.center().y + 8.0, "{:?}", l.elapsed);
        }
    }

    #[test]
    fn the_speaker_click_toggles_mute_once_the_volume_is_known() {
        assert_eq!(mute_command(true, false), Some(true));
        assert_eq!(mute_command(true, true), Some(false));
        // Antes del primer informe de Windows no se sabe qué invertir.
        assert_eq!(mute_command(false, false), None);
    }

    #[test]
    fn layout_follows_the_body_origin() {
        let l = layout(Rect::new(100.0, 50.0, 420.0, 140.0), false);
        assert_eq!(l.art, Rect::new(122.0, 62.0, 62.0, 62.0));
        assert_eq!(l.play.center().y, 50.0 + 109.0);
        assert_eq!(l.volume_slider.center().y, 50.0 + 109.0);
    }

    #[test]
    fn lyrics_layout_squeezes_the_left_column() {
        let l = layout(Rect::new(0.0, 0.0, 520.0, 140.0), true);
        assert_eq!((l.bar.x, l.bar.right()), (76.0, 184.0));
        assert_eq!(l.play.center().x, 131.0);
        assert_eq!(l.prev.right() + BTN_GAP, l.play.x);
        assert_eq!(l.play.right() + BTN_GAP, l.next.x);
        assert!(l.prev.x >= l.lyrics_btn.right() + BTN_GAP, "{:?} pisa {:?}", l.prev, l.lyrics_btn);
        assert!(l.next.right() < LYRICS_SPLIT_X);
        assert!(l.remaining.right() < LYRICS_SPLIT_X);
        assert!(l.title.right() <= LYRICS_SPLIT_X);
        assert_eq!(l.art, Rect::new(22.0, 12.0, 62.0, 62.0));
    }

    #[test]
    fn volume_is_only_sent_when_it_changes() {
        assert_eq!(volume_command(None, 0.5), None);
        // Pulsado sin mover: el mismo valor no se vuelve a mandar.
        assert_eq!(volume_command(Some(0.5), 0.5), None);
        assert_eq!(volume_command(Some(0.5004), 0.5), None);
        assert_eq!(volume_command(Some(0.7), 0.5), Some(0.7));
        assert_eq!(volume_command(Some(0.0), 0.02), Some(0.0));
    }

    #[test]
    fn times_without_duration_are_dashes() {
        let t = Timeline::new(83.0, 213.0, 0.0, false);
        assert_eq!(fmt_times(&t, 0.0), ("1:23".to_string(), "-2:10".to_string()));
        assert_eq!(
            fmt_times(&Timeline::new(10.0, 0.0, 0.0, true), 0.0),
            ("--:--".to_string(), String::new())
        );
        // Extrapolado: 5 s después, en marcha.
        let p = Timeline::new(83.0, 213.0, 0.0, true);
        assert_eq!(fmt_times(&p, 5.0), ("1:28".to_string(), "-2:05".to_string()));
        // Una hora o más lleva horas.
        assert_eq!(fmt_times(&Timeline::new(3725.0, 7200.0, 0.0, false), 0.0).0, "1:02:05");
    }
}
