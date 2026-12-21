//! Los ajustes del cristal en Apariencia (D133): con el Esmerilado o el
//! Líquido elegido, debajo de los estilos. Cada cristal tiene los suyos; los
//! deslizadores mueven el notch en directo mientras se arrastran.

use super::{switch_row, Panel, SEGMENTED_W, SLIDER_W};
use crate::settings_window::controls::{link_button, row, segmented, slider_live, Ctl};
use crate::ui::{wid, Ui};
use notchi_core::glass_prefs::{
    shown_percent, BlurQuality, Fluency, GlassMode, GlassPrefs, Range, BLUR, DISPERSION, LENS, RIM, SATURATION, SEE_THROUGH, SHADOW,
};
use notchi_core::i18n::Text;
use notchi_core::settings::{Settings, Style};
use notchi_core::settings_layout::RowKind;
use notchi_core::t;

/// Un deslizador del cristal: su título, su rango y qué campo mueve.
struct Knob {
    key: &'static str,
    title: Text,
    range: Range,
    field: fn(&mut GlassPrefs) -> &mut f32,
}

const KNOBS: [Knob; 7] = [
    Knob {
        key: "set.glass.blur",
        title: Text::new("Desenfoque", "Blur"),
        range: BLUR,
        field: |p| &mut p.blur,
    },
    Knob {
        key: "set.glass.see_through",
        title: Text::new("Transparencia", "Transparency"),
        range: SEE_THROUGH,
        field: |p| &mut p.see_through,
    },
    Knob {
        key: "set.glass.lens",
        title: Text::new("Lupa del borde", "Edge lens"),
        range: LENS,
        field: |p| &mut p.lens,
    },
    Knob {
        key: "set.glass.rim",
        title: Text::new("Brillo del borde", "Edge highlight"),
        range: RIM,
        field: |p| &mut p.rim,
    },
    Knob {
        key: "set.glass.dispersion",
        title: Text::new("Arcoíris del borde", "Edge rainbow"),
        range: DISPERSION,
        field: |p| &mut p.dispersion,
    },
    Knob {
        key: "set.glass.saturation",
        title: Text::new("Color", "Color"),
        range: SATURATION,
        field: |p| &mut p.saturation,
    },
    Knob {
        key: "set.glass.shadow",
        title: Text::new("Sombra", "Shadow"),
        range: SHADOW,
        field: |p| &mut p.shadow,
    },
];

const MODES: [GlassMode; 3] = [GlassMode::Auto, GlassMode::Dark, GlassMode::Light];
const FLUENCIES: [Fluency; 4] = [Fluency::Saver, Fluency::Normal, Fluency::High, Fluency::Max];
const QUALITIES: [BlurQuality; 3] = [BlurQuality::Fast, BlurQuality::Balanced, BlurQuality::Best];

/// Las tarjetas del cristal elegido; nada con otro estilo.
pub(super) fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let style = s.style;
    if !style.is_glass() {
        return;
    }
    let serie = GlassPrefs::defaults(style);
    let Some(mut prefs) = s.glass_prefs(style).copied() else { return };
    let mut preview = None;

    p.header(
        ui,
        ctl,
        if style == Style::Frost {
            t!("Cristal esmerilado", "Frosted glass")
        } else {
            t!("Cristal líquido", "Liquid glass")
        },
    );
    let mut kinds = vec![RowKind::Plain];
    kinds.extend([RowKind::TwoLine; KNOBS.len()]);
    let rows = p.card(ui, ctl, &kinds);
    let slot = row(ui, rows[0], None, t!("Modo", "Mode"), None, SEGMENTED_W, ctl.c());
    let at = MODES.iter().position(|m| *m == prefs.mode).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.mode"),
        slot,
        &[t!("Automático", "Automatic"), t!("Oscuro", "Dark"), t!("Claro", "Light")],
        at,
    ) {
        prefs.mode = MODES[i];
    }
    for (k, r) in KNOBS.iter().zip(&rows[1..]) {
        let value = *(k.field)(&mut prefs);
        let base = *(k.field)(&mut serie.clone());
        let pct = notchi_core::i18n::percent(shown_percent(value, base, k.range));
        let slot = row(ui, *r, None, &k.title, Some(&pct), SLIDER_W, ctl.c());
        let out = slider_live(ui, ctl, wid(k.key), slot, value, (k.range.min, k.range.max, k.range.step));
        if let Some(v) = out.done {
            *(k.field)(&mut prefs) = v;
        }
        if let Some(v) = out.held {
            let mut live = prefs;
            *(k.field)(&mut live) = v;
            preview = Some(live);
        }
    }

    p.header(ui, ctl, t!("Rendimiento del cristal", "Glass performance"));
    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain, RowKind::TwoLine]);
    let slot = row(ui, rows[0], None, t!("Fluidez", "Smoothness"), None, SEGMENTED_W, ctl.c());
    let at = FLUENCIES.iter().position(|f| *f == prefs.fluency).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.fluency"),
        slot,
        &[t!("Ahorro", "Saver"), "Normal", t!("Alta", "High"), t!("Máxima", "Maximum")],
        at,
    ) {
        prefs.fluency = FLUENCIES[i];
    }
    let slot = row(
        ui,
        rows[1],
        None,
        t!("Calidad del desenfoque", "Blur quality"),
        None,
        SEGMENTED_W,
        ctl.c(),
    );
    let at = QUALITIES.iter().position(|q| *q == prefs.blur_quality).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.glass.quality"),
        slot,
        &[t!("Rápida", "Fast"), t!("Equilibrada", "Balanced"), t!("Máxima", "Best")],
        at,
    ) {
        prefs.blur_quality = QUALITIES[i];
    }
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.glass.freeze",
        None,
        t!("Congelar en reposo", "Freeze when idle"),
        Some(t!(
            "Con la mascota dormida, el cristal se queda quieto y gasta casi nada",
            "While the mascot sleeps, the glass stays still and uses almost nothing"
        )),
        &mut prefs.freeze_in_rest,
    );
    let rows = p.card(ui, ctl, &[RowKind::Plain]);
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Valores predeterminados", "Default values"),
        None,
        SLIDER_W,
        ctl.c(),
    );
    if link_button(ui, ctl, wid("set.glass.reset"), slot, t!("Restablecer", "Reset")) {
        prefs = serie;
    }

    if let Some(target) = s.glass_prefs_mut(style) {
        *target = prefs;
    }
    if let Some(live) = preview {
        let mut shown = s.clone();
        if let Some(target) = shown.glass_prefs_mut(style) {
            *target = live;
        }
        ctl.preview = Some(shown);
    }
}
