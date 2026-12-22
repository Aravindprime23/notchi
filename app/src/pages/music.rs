//! La página Música (sección 5.6 del diseño): carátula, título y artista,
//! barra de progreso con salto, anterior / pausa / siguiente, botón de
//! letras y volumen maestro al pasar por el altavoz. Dibuja sobre el cuerpo
//! entero (la cabecera va encima) con la disposición de
//! `core::music_layout`; en modo Letras ocupa la columna izquierda.

use crate::commands::{Command, MediaCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::state::AppState;
use crate::ui::{wid, PillStyle, Ui};
use notchi_core::geom::{palette, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::music_layout::{fmt_times, layout, mute_command, skip_target, video_layout, volume_command, Layout, SKIP_S};
use notchi_core::nowplaying::video_line;
use notchi_core::spring::Spring;
use notchi_core::timeline::Timeline;

// Textos de la interfaz (en español, D111).
const NOTHING_PLAYING: Text = Text::new("No suena nada", "Nothing playing");

/// Los botones de saltar dentro de un vídeo, iguales en los dos idiomas.
const BACK: &str = "−10";
const FORWARD: &str = "+10";

/// Tamaño del texto de artista y álbum.
const ARTIST_SIZE: f32 = 11.5;
/// Radio de la carátula y escala en pausa.
const ART_RADIUS: f32 = 10.0;
const ART_PAUSED_SCALE: f32 = 0.94;
/// Grosor de la barra de progreso y del deslizador de volumen.
const BAR_THICK: f32 = 4.0;

/// Estado animado de la página, dentro de `PageUiState`.
#[derive(Clone, Debug)]
pub struct MusicUi {
    /// 0 = altavoz solo, 1 = deslizador de volumen desplegado.
    volume_reveal: Spring,
    /// Escala de la carátula (1 sonando, menor en pausa).
    art_scale: Spring,
    last_t: f64,
}

impl Default for MusicUi {
    fn default() -> Self {
        Self {
            volume_reveal: Spring::smooth(0.0),
            art_scale: Spring::smooth(1.0),
            last_t: 0.0,
        }
    }
}

/// Dibuja la página sobre `body` y atiende su entrada. `lyrics_mode`: la
/// columna izquierda del modo Letras.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect, lyrics_mode: bool) {
    let now = ui.now;
    // En modo Letras no hay sitio para la miniatura entera ni para ±10 s.
    let video = !lyrics_mode && st.media.as_ref().is_some_and(|m| m.is_video());
    let l = if video { video_layout(body) } else { layout(body, lyrics_mode) };
    let mu = &mut st.ui.music;
    let dt = if mu.last_t == 0.0 {
        0.0
    } else {
        (now - mu.last_t).clamp(0.0, 0.1) as f32
    };
    mu.last_t = now;

    let Some(m) = st.media.as_ref() else {
        mu.art_scale.snap(1.0);
        mu.volume_reveal.snap(0.0);
        draw_nothing(ui, body, lyrics_mode);
        return;
    };
    let mut cmds = Vec::new();

    // --- carátula
    mu.art_scale.set_target(if m.is_playing() { 1.0 } else { ART_PAUSED_SCALE });
    mu.art_scale.step(dt);
    if !mu.art_scale.is_settled() {
        ui.request_anim();
    }
    let art_r = Rect::from_center(l.art.center(), l.art.w * mu.art_scale.value, l.art.h * mu.art_scale.value);
    match &m.art {
        Some(img) => ui.c.image(img, art_r, ART_RADIUS),
        None => {
            ui.c.fill_rrect(art_r, ART_RADIUS, palette::SURFACE);
            ui.c.icon(Icon::Music, Rect::from_center(art_r.center(), 26.0, 26.0), palette::TEXT_DIM);
        }
    }

    // --- textos
    ui.c.text(&m.title, l.title, &TextStyle::headline().color(palette::TEXT));
    let artist_line = if video {
        // Sin título, el nombre de la app ya está en la primera línea.
        video_line(&m.artist, if m.untitled { "" } else { &m.app_name })
    } else if m.album.trim().is_empty() {
        m.artist.clone()
    } else {
        format!("{} - {}", m.artist, m.album)
    };
    ui.c.text(&artist_line, l.artist, &TextStyle::new(ARTIST_SIZE).color(palette::TEXT_DIM));

    // --- barra y tiempos (solo con duración conocida)
    if m.timeline.has_duration() {
        let bar = Rect::new(l.bar.x, l.bar.center().y - BAR_THICK / 2.0, l.bar.w, BAR_THICK);
        let fill = m.art_color.unwrap_or(palette::BLUE);
        let scrub = ui.progress_bar(wid("music.bar"), bar, m.timeline.progress_at(now), fill, m.can_seek);
        // Mientras se arrastra, los tiempos siguen al pulgar.
        let shown = match scrub.held {
            Some(f) => Timeline::new(f as f64 * m.timeline.duration_s, m.timeline.duration_s, now, false),
            None => m.timeline,
        };
        let (elapsed, remaining) = fmt_times(&shown, now);
        let times = TextStyle::caption().tabular().color(palette::TEXT_DIM);
        ui.c.text(&elapsed, l.elapsed, &times);
        ui.c.text(&remaining, l.remaining, &times.right());
        if let Some(f) = scrub.released {
            cmds.push(Command::Media(MediaCmd::Seek(f as f64 * m.timeline.duration_s)));
        }
        if m.is_playing() && scrub.held.is_none() {
            // Solo los frames que mueven la barra o cambian el segundo (O7).
            ui.request_live_fps(notchi_core::music_layout::progress_fps(bar.w, m.timeline.duration_s));
        }
    }

    // --- transporte: píldoras como las del Pomodoro (D132); reproducir es la
    // acción principal, en el color de la carátula.
    let skip = |on: bool| if on { PillStyle::Neutral } else { PillStyle::Disabled };
    if ui.pill(wid("music.prev"), l.prev, "", Some(Icon::Prev), skip(m.can_prev)).clicked && m.can_prev {
        cmds.push(Command::Media(MediaCmd::Prev));
    }
    let play_icon = if m.is_playing() { Icon::Pause } else { Icon::Play };
    let play_style = if m.can_play_pause {
        PillStyle::Primary(m.art_color.unwrap_or(palette::BLUE))
    } else {
        PillStyle::Disabled
    };
    if ui.pill(wid("music.play"), l.play, "", Some(play_icon), play_style).clicked && m.can_play_pause {
        cmds.push(Command::Media(MediaCmd::PlayPause));
    }
    // Con un vídeo, "siguiente" cede su sitio al deslizador del volumen
    // mientras está desplegado: se desvanece y no se puede pulsar.
    let covered = if video && st.volume.known {
        mu.volume_reveal.value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if covered > 0.02 {
        let icon = Rect::from_center(l.next.center(), 13.0, 13.0);
        let color = if m.can_next { palette::TEXT } else { palette::DISABLED };
        ui.c.with_alpha(1.0 - covered, |c| {
            c.fill_rrect(l.next, l.next.h / 2.0, palette::SURFACE);
            c.icon(Icon::Next, icon, color);
        });
    } else if ui.pill(wid("music.next"), l.next, "", Some(Icon::Next), skip(m.can_next)).clicked && m.can_next {
        cmds.push(Command::Media(MediaCmd::Next));
    }
    if video {
        for (id, r, label, delta) in [("music.back", l.back, BACK, -SKIP_S), ("music.forward", l.forward, FORWARD, SKIP_S)] {
            let to = skip_target(&m.timeline, now, delta).filter(|_| m.can_seek);
            if ui.pill(wid(id), r, label, None, skip(to.is_some())).clicked {
                cmds.extend(to.map(|s| Command::Media(MediaCmd::Seek(s))));
            }
        }
    }

    // --- ir a la ventana del vídeo
    if video
        && ui
            .pill(wid("music.open"), l.open_btn, "", Some(Icon::Open), PillStyle::Utility)
            .clicked
    {
        cmds.push(Command::ShowMediaWindow);
    }

    // --- letras
    let lyrics_style = if st.settings.lyrics_mode {
        PillStyle::UtilityAccent(palette::BLUE)
    } else {
        PillStyle::Utility
    };
    if ui
        .pill(wid("music.lyrics"), l.lyrics_btn, "", Some(Icon::Lyrics), lyrics_style)
        .clicked
    {
        cmds.push(Command::ToggleLyricsMode);
    }

    // --- volumen
    if l.volume_btn.w > 0.0 {
        draw_volume(ui, st, &l, &mut cmds, dt);
    }

    st.cmds.extend(cmds);
}

/// El altavoz y, al pasar por él, el deslizador de volumen a su izquierda.
fn draw_volume(ui: &mut Ui, st: &mut AppState, l: &Layout, cmds: &mut Vec<Command>, dt: f32) {
    let v = st.volume;
    let mu = &mut st.ui.music;
    let dragging = ui.input.down && ui.input.pressed_id == Some(wid("music.volume.slider"));
    let hovered = dragging || ui.hovered(l.volume_btn) || (mu.volume_reveal.value > 0.5 && ui.hovered(l.volume_slider.inset(-8.0, -10.0)));
    mu.volume_reveal.set_target(if hovered { 1.0 } else { 0.0 });
    mu.volume_reveal.step(dt);
    if !mu.volume_reveal.is_settled() {
        ui.request_anim();
    }
    let reveal = mu.volume_reveal.value.clamp(0.0, 1.0);
    let icon = if v.muted || v.level <= 0.001 {
        Icon::VolumeMute
    } else if v.level < 0.5 {
        Icon::VolumeLow
    } else {
        Icon::Volume
    };
    let style = if v.known { PillStyle::Utility } else { PillStyle::Disabled };
    // Pulsar el altavoz silencia o quita el silencio, como el de Windows.
    if ui.pill(wid("music.volume"), l.volume_btn, "", Some(icon), style).clicked {
        if let Some(muted) = mute_command(v.known, v.muted) {
            cmds.push(Command::SetMute(muted));
        }
    }
    if reveal > 0.02 && v.known {
        let slider = Rect::new(
            l.volume_slider.x,
            l.volume_slider.center().y - BAR_THICK / 2.0,
            l.volume_slider.w,
            BAR_THICK,
        );
        let prev_alpha = ui.c.alpha();
        ui.c.set_alpha(prev_alpha * reveal);
        // En silencio el nivel se conserva, atenuado, como en Windows.
        let fill = if v.muted { palette::TEXT_FAINT } else { palette::TEXT };
        let scrub = ui.progress_bar(wid("music.volume.slider"), slider, v.level, fill, true);
        ui.c.set_alpha(prev_alpha);
        if let Some(f) = volume_command(scrub.held.or(scrub.released), v.level) {
            cmds.push(Command::SetVolume(f));
        }
    }
}

/// Sin reproductor: el icono y "Nothing playing", centrados en el espacio
/// entre la cabecera y los puntos.
fn draw_nothing(ui: &mut Ui, body: Rect, lyrics_mode: bool) {
    let w = if lyrics_mode {
        notchi_core::music_layout::LYRICS_SPLIT_X
    } else {
        body.w
    };
    let area = Rect::new(body.x, body.y + 36.0, w, 90.0);
    let c = area.center();
    ui.c.icon(
        Icon::Music,
        Rect::from_center(Point::new(c.x, c.y - 14.0), 22.0, 22.0),
        palette::TEXT_FAINT,
    );
    ui.c.text(
        &NOTHING_PLAYING,
        Rect::new(area.x, c.y + 2.0, area.w, 24.0),
        &TextStyle::headline().weight(Weight::Regular).color(palette::TEXT_DIM).center(),
    );
}
