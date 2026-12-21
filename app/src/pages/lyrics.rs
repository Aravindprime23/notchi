//! La columna de letra del modo Letras (sección 5.6 del diseño): la línea
//! actual grande y blanca en el centro, las demás pequeñas y atenuadas,
//! desplazamiento continuo al ritmo de la canción (`LyricClock`), clic en
//! una línea para saltar a ella; las letras sin sincronizar se leen con la
//! rueda. Una línea que no cabe se parte en varias filas (D117).

use crate::commands::{Command, MediaCmd};
use crate::gfx::{TextStyle, Weight};
use crate::state::{AppState, LyricsStatus};
use crate::ui::{wid_n, Ui};
use notchi_core::geom::{palette, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::lrc::Lyrics;
use notchi_core::lyrics_layout::{content_height, offsets, rows, synced_view};
use notchi_core::timeline::LyricClock;

// Textos de la interfaz (en español, D111).
const LOOKING: Text = Text::new("Buscando la letra\u{2026}", "Looking for lyrics\u{2026}");
const NO_LYRICS: Text = Text::new("No hay letra para esta canción", "No lyrics for this song");
const INSTRUMENTAL: Text = Text::new("Instrumental", "Instrumental");

/// Tamaño de la letra sincronizada y de la plana, y hueco entre líneas.
const SYNCED_SIZE: f32 = 16.0;
const PLAIN_SIZE: f32 = 13.0;
const SYNCED_GAP: f32 = 5.0;
const PLAIN_GAP: f32 = 2.0;
/// Interlineado de las filas de una línea partida.
const LINE_SPACING: f32 = 1.2;
/// Píxeles de desplazamiento por tic de rueda en la letra plana.
const WHEEL_STEP: f32 = 36.0;

/// Estado de la columna, dentro de `PageUiState`.
#[derive(Clone, Debug, Default)]
pub struct LyricsUi {
    clock: LyricClock,
    /// Desplazamiento de la letra plana (dp).
    scroll: f32,
    /// Para reiniciar el reloj y el desplazamiento al cambiar de canción.
    track_key: String,
    /// El alto medido de cada línea, y de qué letra, estilo y ancho es.
    heights: Vec<f32>,
    heights_key: u64,
}

/// Una huella de la letra, el estilo y el ancho: si cambia, se vuelve a medir.
fn heights_key(lyrics: &Lyrics, synced: bool, w: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    synced.hash(&mut h);
    w.to_bits().hash(&mut h);
    for l in &lyrics.lines {
        l.text.hash(&mut h);
    }
    h.finish()
}

/// El alto de cada línea partida a `w` con `style` (las vacías, una fila).
fn measure_lines(ui: &mut Ui, lyrics: &Lyrics, style: &TextStyle, w: f32) -> Vec<f32> {
    let one = ui.c.measure("Ag", style, w).1;
    lyrics
        .lines
        .iter()
        .map(|l| {
            if l.text.trim().is_empty() {
                one
            } else {
                ui.c.measure(&l.text, style, w).1.max(one)
            }
        })
        .collect()
}

/// Dibuja la columna de letra en `area` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, area: Rect) {
    let now = ui.now;
    let Some(m) = st.media.as_ref() else { return };
    let lu = &mut st.ui.lyrics;
    if lu.track_key != m.track_key {
        lu.track_key = m.track_key.clone();
        lu.clock.reset();
        lu.scroll = 0.0;
    }
    let msg_style = TextStyle::footnote().color(palette::TEXT_DIM).center();
    let message = match &st.lyrics.status {
        LyricsStatus::Found => None,
        LyricsStatus::Loading => Some(LOOKING),
        LyricsStatus::Instrumental => Some(INSTRUMENTAL),
        LyricsStatus::Idle | LyricsStatus::NotFound | LyricsStatus::Error(_) => Some(NO_LYRICS),
    };
    let Some(lyrics) = st.lyrics.lyrics.as_ref().filter(|_| message.is_none()) else {
        ui.c.text(&message.unwrap_or(NO_LYRICS), area, &msg_style);
        return;
    };
    if lyrics.is_empty() {
        ui.c.text(&NO_LYRICS, area, &msg_style);
        return;
    }
    let mut cmds = Vec::new();
    let synced = synced_view(lyrics.synced, m.timeline.has_duration());
    let style = if synced {
        TextStyle::new(SYNCED_SIZE).weight(Weight::Bold)
    } else {
        TextStyle::new(PLAIN_SIZE).color(palette::TEXT)
    }
    .wrap()
    .line_spacing(LINE_SPACING);
    let key = heights_key(lyrics, synced, area.w);
    if lu.heights_key != key || lu.heights.len() != lyrics.lines.len() {
        lu.heights = measure_lines(ui, lyrics, &style, area.w);
        lu.heights_key = key;
    }
    ui.c.clip(area);
    if synced {
        let pos = m.timeline.position_at(now);
        let t = lu.clock.tick(now, pos, m.is_playing(), m.timeline.rate);
        let current = lyrics.line_index_at(t);
        let progress = current.map_or(0.0, |i| lyrics.line_progress(i, t));
        for row in rows(&lu.heights, current, progress, area.h, SYNCED_GAP) {
            let line = &lyrics.lines[row.index];
            let cy = area.y + row.y;
            let r = Rect::new(area.x, cy - row.h / 2.0, area.w, row.h);
            if !line.text.trim().is_empty() {
                let saved = ui.c.save_transform();
                ui.c.scale_about(Point::new(area.x, cy), row.scale);
                ui.c.text(&line.text, r, &style.color(palette::TEXT.with_alpha(row.alpha)));
                ui.c.restore_transform(saved);
            }
            let (y0, y1) = (r.y.max(area.y), r.bottom().min(area.bottom()));
            let hit = Rect::new(r.x, y0, r.w, y1 - y0);
            if hit.h > 4.0 && ui.button(wid_n("lyrics.row", row.index as u64), hit).clicked {
                cmds.push(Command::Media(MediaCmd::Seek(line.time_s)));
            }
        }
        if m.is_playing() {
            // Avance continuo a 30 fps, no a la frecuencia del monitor (O8):
            // `LyricClock` ya admite huecos de medio segundo.
            ui.request_live_fps(30.0);
        }
    } else {
        let max_scroll = (content_height(&lu.heights, PLAIN_GAP) - area.h).max(0.0);
        // La rueda solo desplaza si la letra no cabe; si cabe, cambia de
        // página como en el resto del notch.
        if max_scroll > 0.0 {
            let wheel = ui.wheel_in(area);
            if wheel != 0.0 {
                lu.scroll = (lu.scroll - wheel * WHEEL_STEP).clamp(0.0, max_scroll);
            }
        }
        lu.scroll = lu.scroll.min(max_scroll);
        for ((line, top), h) in lyrics.lines.iter().zip(offsets(&lu.heights, PLAIN_GAP)).zip(&lu.heights) {
            let y = area.y + top - lu.scroll;
            if y + h < area.y || y > area.bottom() || line.text.trim().is_empty() {
                continue;
            }
            ui.c.text(&line.text, Rect::new(area.x, y, area.w, *h), &style);
        }
    }
    ui.c.unclip();
    st.cmds.extend(cmds);
}
