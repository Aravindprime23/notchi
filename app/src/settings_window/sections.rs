//! Lo que hay en cada sección de la ventana de ajustes (spec de ajustes,
//! 5.3; D108). Cada sección dibuja sus tarjetas de arriba abajo sobre un
//! `Panel` y cambia una copia de los ajustes; `draw` devuelve la copia si
//! algo cambió.

use super::controls::{
    card, card_box, choice_tile, dropdown, link_button, row, segmented, slider, stepper, toggle_switch, value_text, Ctl, SWITCH_LABEL_W,
};
use super::Section;
use notchi_core::i18n::{choice_index, from_choice, Lang, Text};
use notchi_core::t;

mod calendar;
mod glass_controls;
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::ui::{wid, wid_n, CursorKind, FieldLook, Ui};
use crate::window::Display;
pub use calendar::CalendarPane;
use notchi_core::geom::{Color, Rect};
use notchi_core::pomodoro::{phase_name, Phase, Preset};
use notchi_core::settings::{
    choose_monitor, DateFormat, HoverOpen, MonitorChoice, RightClick, Settings, Style, TimeFormat, MASCOT_AFTER_OPTIONS, PHASE_NAME_MAX,
};
use notchi_core::settings_layout::{fit_monitors, lay_out, water_hour_ranges, CardSpec, RowKind, CARD_GAP, PAD};

/// Anchos del control a la derecha de cada fila.
const SWITCH_W: f32 = 40.0 + 12.0 + SWITCH_LABEL_W;
const STEPPER_W: f32 = 180.0;
const SEGMENTED_W: f32 = 240.0;
const SLIDER_W: f32 = 200.0;
const LINK_W: f32 = 200.0;
const FIELD_W: f32 = 200.0;
/// Las flechas de mover una página (D128).
const MOVE_W: f32 = 62.0;
/// Alto del dibujo de los monitores y de la miniatura del estilo.
const MONITORS_H: f32 = 170.0;
const STYLE_H: f32 = 112.0;
/// Donde empieza la primera tarjeta, bajo el título de la sección.
const TOP: f32 = 84.0;

/// El panel derecho mientras se dibuja: su borde izquierdo, su ancho y por
/// dónde va (ya con el desplazamiento restado).
struct Panel {
    x: f32,
    w: f32,
    y: f32,
    /// Si lo último fue una tarjeta: la nota se pega a ella; tras un
    /// rótulo va en su sitio.
    after_card: bool,
}

impl Panel {
    /// Una tarjeta con estas filas; devuelve la caja de cada una.
    fn card(&mut self, ui: &mut Ui, ctl: &Ctl, rows: &[RowKind]) -> Vec<Rect> {
        let spec = CardSpec {
            rows: rows.to_vec(),
            footer_lines: 0,
        };
        let (mut rows, boxes, _) = lay_out(&[spec], self.w, self.y);
        let rows: Vec<Rect> = rows.remove(0).into_iter().map(|r| r.offset(self.x, 0.0)).collect();
        let b = boxes[0].offset(self.x, 0.0);
        card(ui, b, &rows, ctl.c());
        self.y = b.bottom() + CARD_GAP;
        self.after_card = true;
        rows
    }

    /// Una tarjeta de alto libre (el dibujo de los monitores, los estilos).
    fn free_card(&mut self, ui: &mut Ui, ctl: &Ctl, h: f32) -> Rect {
        let r = Rect::new(self.x + PAD, self.y, self.w - 2.0 * PAD, h);
        card_box(ui, r, ctl.c());
        self.y = r.bottom() + CARD_GAP;
        self.after_card = true;
        r
    }

    /// El rótulo de un grupo de tarjetas, en seminegrita como los de Rusty
    /// Files.
    fn header(&mut self, ui: &mut Ui, ctl: &Ctl, text: &str) {
        let st = TextStyle::new(14.0).weight(Weight::Semibold).color(ctl.c().text);
        ui.c.text(text, Rect::new(self.x + PAD + 2.0, self.y, self.w - 2.0 * PAD - 4.0, 20.0), &st);
        self.y += 28.0;
        self.after_card = false;
    }

    /// La nota gris debajo de la tarjeta anterior.
    fn note(&mut self, ui: &mut Ui, ctl: &Ctl, text: &str) {
        let st = TextStyle::new(12.0).color(ctl.c().text2).wrap().top();
        let w = self.w - 2.0 * PAD - 4.0;
        let h = ui.c.measure(text, &st, w).1;
        if self.after_card {
            self.y -= CARD_GAP - 8.0;
        }
        ui.c.text(text, Rect::new(self.x + PAD + 2.0, self.y, w, h + 2.0), &st);
        self.y += h + CARD_GAP;
        self.after_card = false;
    }
}

/// Dibuja `section` en el panel `area` (desplazado `scroll`); devuelve los
/// ajustes cambiados, si los hay, y el alto de todo su contenido.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui,
    ctl: &mut Ctl,
    area: Rect,
    scroll: f32,
    section: Section,
    settings: &Settings,
    displays: &[Display],
    devices: &[notchi_core::devices::Device],
    calendars: &mut CalendarPane,
) -> (Option<Settings>, f32) {
    let c = ctl.c();
    let mut s = settings.clone();
    let title = TextStyle::new(28.0).weight(Weight::Semibold).color(c.text);
    ui.c.text(
        section.title(),
        Rect::new(area.x + PAD, 26.0 - scroll, area.w - 2.0 * PAD, 40.0),
        &title,
    );
    let mut p = Panel {
        x: area.x,
        w: area.w,
        y: TOP - scroll,
        after_card: false,
    };
    match section {
        Section::General => general(ui, ctl, &mut p, &mut s),
        Section::Display => display(ui, ctl, &mut p, &mut s, displays),
        Section::Appearance => appearance(ui, ctl, &mut p, &mut s),
        Section::Pages => pages(ui, ctl, &mut p, &mut s),
        Section::Notices => notices(ui, ctl, &mut p, &mut s),
        Section::Devices => devices_section(ui, ctl, &mut p, &mut s, devices),
        Section::Mascot => mascot(ui, ctl, &mut p, &mut s),
        Section::Music => music(ui, ctl, &mut p, &mut s),
        Section::Pomodoro => pomodoro(ui, ctl, &mut p, &mut s),
        Section::Water => water(ui, ctl, &mut p, &mut s),
        Section::Todo => todo(ui, ctl, &mut p, &mut s),
        Section::Calendars => calendar::draw(ui, ctl, &mut p, calendars),
        Section::About => about(ui, ctl, &mut p),
    }
    let content_h = p.y + scroll - CARD_GAP + PAD;
    ((s != *settings).then_some(s), content_h)
}

/// Una fila con un interruptor que cambia `value`.
#[allow(clippy::too_many_arguments)]
fn switch_row(
    ui: &mut Ui,
    ctl: &mut Ctl,
    r: Rect,
    key: &str,
    icon: Option<(Icon, Color)>,
    title: &str,
    subtitle: Option<&str>,
    value: &mut bool,
) {
    let slot = row(ui, r, icon, title, subtitle, SWITCH_W, ctl.c());
    if let Some(v) = toggle_switch(ui, ctl, wid(key), slot, *value) {
        *value = v;
    }
}

/// Una fila con un contador − +.
#[allow(clippy::too_many_arguments)]
fn stepper_row(ui: &mut Ui, ctl: &mut Ctl, r: Rect, key: &str, title: &str, value: &mut u32, range: (u32, u32, u32), label: &str) {
    let slot = row(ui, r, None, title, None, STEPPER_W, ctl.c());
    if let Some(v) = stepper(ui, ctl, wid(key), slot, *value, range, label) {
        *value = v;
    }
}

fn general(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::Plain]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.autostart",
        None,
        t!("Iniciar con Windows", "Start with Windows"),
        None,
        &mut s.autostart,
    );

    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Abrir el notch", "Open the notch"),
        Some(t!("Al llegar el puntero", "When the pointer reaches it")),
        SEGMENTED_W,
        ctl.c(),
    );
    const HOVER: [HoverOpen; 4] = [HoverOpen::Fast, HoverOpen::Normal, HoverOpen::Slow, HoverOpen::ClickOnly];
    let at = HOVER.iter().position(|h| *h == s.hover).unwrap_or(1);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.hover"),
        slot,
        &[t!("Rápido", "Fast"), "Normal", t!("Lento", "Slow"), t!("Solo clic", "Click only")],
        at,
    ) {
        s.hover = HOVER[i];
    }
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.lift",
        None,
        t!("Elevar al pasar", "Lift on hover"),
        Some(t!(
            "El notch cerrado crece un poco bajo el puntero",
            "The closed notch grows a little under the pointer"
        )),
        &mut s.lift_on_hover,
    );

    // Qué hace el clic derecho sobre el notch (D135).
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Clic derecho en el notch", "Right-click on the notch"),
        Some(t!(
            "Minimalista o llevarlo a la pantalla siguiente",
            "Minimal, or move it to the next display"
        )),
        SEGMENTED_W,
        ctl.c(),
    );
    const CLICKS: [RightClick; 2] = [RightClick::Minimal, RightClick::NextMonitor];
    let at = CLICKS.iter().position(|c| *c == s.right_click).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.right_click"),
        slot,
        &[t!("Minimalista", "Minimal"), t!("Otra pantalla", "Next display")],
        at,
    ) {
        s.right_click = CLICKS[i];
    }

    // El idioma de la interfaz (D147): "Sistema" sigue a Rusty Files o a
    // Windows; los nombres de los idiomas van en su propio idioma.
    let rows = p.card(ui, ctl, &[RowKind::Plain]);
    let slot = row(ui, rows[0], None, t!("Idioma", "Language"), None, SEGMENTED_W, ctl.c());
    let system = notchi_core::tf!("Sistema ({})", "System ({})", crate::language::system().native_name());
    let names = [system.as_str(), Lang::En.native_name(), Lang::Es.native_name()];
    let at = choice_index(s.language_chosen, s.language);
    if let Some(i) = dropdown(ui, ctl, wid("set.language"), slot, &names, at) {
        (s.language_chosen, s.language) = from_choice(i, s.language);
    }
}

fn display(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, displays: &[Display]) {
    let c = ctl.c();
    let list: Vec<(String, String, bool)> = displays.iter().map(|d| (d.id.clone(), d.name.clone(), d.primary)).collect();
    let chosen = choose_monitor(&s.monitor, &list).map(|d| d.0.clone());
    let area = p.free_card(ui, ctl, MONITORS_H);
    let rects: Vec<(i32, i32, i32, i32)> = displays
        .iter()
        .map(|d| (d.rect.left, d.rect.top, d.rect.right, d.rect.bottom))
        .collect();
    for (i, (m, d)) in fit_monitors(&rects, area.inset(24.0, 18.0)).iter().zip(displays).enumerate() {
        let r = m.inset(3.0, 3.0);
        let resp = ui.interact(wid_n("set.monitor", i as u64), r, CursorKind::Hand);
        let on = chosen.as_deref() == Some(d.id.as_str());
        if on {
            ui.c.fill_rrect(r, 6.0, c.selected);
        } else {
            ui.c.fill_rrect(r, 6.0, c.hover);
            if resp.hovered {
                ui.c.fill_rrect(r, 6.0, c.hover);
            }
            ui.c.stroke_rrect(r.inset(0.5, 0.5), 5.5, c.border, 1.0);
        }
        let text = if on { c.accent_text } else { c.text };
        let num = TextStyle::new(20.0).weight(Weight::Semibold).color(text).center();
        ui.c.text(&(i + 1).to_string(), Rect::new(r.x, r.center().y - 16.0, r.w, 24.0), &num);
        if d.primary {
            let st = TextStyle::new(11.0).color(text).center();
            ui.c.text(t!("Principal", "Main"), Rect::new(r.x, r.center().y + 8.0, r.w, 16.0), &st);
        }
        if resp.clicked {
            s.monitor = MonitorChoice::Device {
                id: d.id.clone(),
                name: d.name.clone(),
            };
        }
    }
    p.note(
        ui,
        ctl,
        t!(
            "Pulse una pantalla para poner el notch en ella.",
            "Click a display to put the notch on it."
        ),
    );
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let mut main = s.monitor == MonitorChoice::Primary;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.monitor.main",
        None,
        t!("Seguir a la pantalla principal", "Follow the main display"),
        Some(t!(
            "Si cambia la principal, el notch se va con ella",
            "If the main display changes, the notch moves with it"
        )),
        &mut main,
    );
    if main != (s.monitor == MonitorChoice::Primary) {
        s.monitor = if main {
            MonitorChoice::Primary
        } else {
            displays
                .iter()
                .find(|d| Some(d.id.as_str()) == chosen.as_deref())
                .map_or(MonitorChoice::Primary, |d| MonitorChoice::Device {
                    id: d.id.clone(),
                    name: d.name.clone(),
                })
        };
    }

    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let pct = notchi_core::i18n::percent((s.scale * 100.0).round() as u32);
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Tamaño del notch", "Notch size"),
        Some(&pct),
        SLIDER_W,
        ctl.c(),
    );
    if let Some(v) = slider(ui, ctl, wid("set.scale"), slot, s.scale, (0.8, 1.6, 0.05)) {
        s.scale = (v * 100.0).round() / 100.0;
    }
}

/// Las miniaturas de los estilos (D112). Como complemento, la primera es
/// "Rusty Files" (D157): elegirla sigue su skin; elegir otra la deja.
fn styles(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let c = ctl.c();
    p.header(ui, ctl, t!("Estilo", "Style"));
    let area = p.free_card(ui, ctl, STYLE_H);
    const STYLES: [(Style, Text); 5] = [
        (Style::Classic, Text::new("Clásico", "Classic")),
        (Style::Smoke, Text::new("Ahumado", "Smoked")),
        (Style::Frost, Text::new("Esmerilado", "Frosted")),
        (Style::Liquid, Text::new("Líquido", "Liquid")),
        (Style::Light, Text::new("Claro", "Light")),
    ];
    let addon = crate::addon::layout().is_addon();
    let following = follows_rusty_skin(s);
    let n = STYLES.len() + usize::from(addon);
    let gap = 12.0;
    let w = ((area.w - 36.0 - gap * (n - 1) as f32) / n as f32).min(110.0);
    let h = (w * 0.62).round();
    let x0 = area.x + (area.w - (w * n as f32 + gap * (n - 1) as f32)) / 2.0;
    let tile = |i: usize| Rect::new(x0 + i as f32 * (w + gap), area.y + 18.0, w, h);
    let name_at = |ui: &mut Ui, r: Rect, name: &str, chosen: bool| {
        let weight = if chosen { Weight::Semibold } else { Weight::Regular };
        let st = TextStyle::new(12.0).weight(weight).color(c.text).center();
        ui.c.text(name, Rect::new(r.x - 6.0, r.bottom() + 8.0, r.w + 12.0, 18.0), &st);
    };
    if addon {
        let r = tile(0);
        if choice_tile(ui, ctl, wid("set.style.rusty"), r, following) {
            s.follow_rusty_skin = true;
        }
        rusty_preview(ui, r, c.on);
        name_at(ui, r, "Rusty Files", following);
    }
    for (i, (style, name)) in STYLES.iter().enumerate() {
        let r = tile(i + usize::from(addon));
        let chosen = !following && s.style == *style;
        if choice_tile(ui, ctl, wid_n("set.style", i as u64), r, chosen) {
            s.follow_rusty_skin = false;
            s.choose_style(*style);
        }
        style_preview(ui, r, *style);
        name_at(ui, r, name, chosen);
    }
    if following {
        p.note(
            ui,
            ctl,
            t!(
                "El notch sigue el tema, el color de énfasis y el fondo de Rusty Files (cristal, acrílico o sólido). Su estilo y su cristal de aquí se guardan para cuando elija otro.",
                "The notch follows Rusty Files' theme, accent colour and backdrop (glass, acrylic or solid). Your own style and glass here are kept for when you pick another one."
            ),
        );
    }
}

/// La miniatura de "Rusty Files": el notch mitad oscuro y mitad claro, como
/// el tema que tenga, con la carátula del color de énfasis (D157).
fn rusty_preview(ui: &mut Ui, r: Rect, accent: Color) {
    ui.c.clip(r);
    ui.c.fill_rrect(r, 10.0, Color::hex(0x3A3D45));
    ui.c.fill_rrect(Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h), 0.0, Color::hex(0xE6E8EC));
    let notch = Rect::new(r.x + r.w * 0.16, r.y, r.w * 0.68, r.h * 0.42);
    let rad = notch.h * 0.45;
    ui.c.fill_rrect(notch, rad, Color::black(1.0));
    let half = Rect::new(notch.x + notch.w * 0.5, notch.y, notch.w * 0.5, notch.h);
    ui.c.clip(half);
    ui.c.fill_rrect(notch, rad, Color::rgba(0.965, 0.965, 0.972, 1.0));
    ui.c.unclip();
    let art = Rect::new(notch.x + notch.h * 0.25, notch.y + notch.h * 0.22, notch.h * 0.56, notch.h * 0.56);
    ui.c.fill_rrect(art, 3.0, accent);
    let tx = art.right() + 5.0;
    ui.c.fill_rrect(Rect::new(tx, art.y + 1.0, notch.w * 0.42, 3.0), 1.5, accent.with_alpha(0.95));
    ui.c.fill_rrect(Rect::new(tx, art.y + 7.0, notch.w * 0.26, 3.0), 1.5, accent.with_alpha(0.6));
    ui.c.unclip();
}

/// Si el notch sigue la skin de Rusty Files (D157): como complemento y con
/// su miniatura elegida.
fn follows_rusty_skin(s: &Settings) -> bool {
    s.follow_rusty_skin && crate::addon::layout().is_addon()
}

fn appearance(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    styles(ui, ctl, p, s);
    // Los ajustes del cristal elegido (D133); con la skin de Rusty Files, el
    // cristal es el suyo y no salen.
    if !follows_rusty_skin(s) {
        glass_controls::draw(ui, ctl, p, s);
    }
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.minimal",
        None,
        t!("Minimalista", "Minimal"),
        Some(t!(
            "El notch cerrado se queda en una raya",
            "The closed notch shrinks to a thin line"
        )),
        &mut s.minimal,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.clock_date",
        None,
        t!("Fecha completa en el notch cerrado", "Full date on the closed notch"),
        Some(t!(
            "Junto a la hora; el notch se ensancha",
            "Next to the time; the notch gets wider"
        )),
        &mut s.clock_date,
    );
    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    let slot = row(ui, rows[1], None, t!("Formato de fecha", "Date format"), None, SEGMENTED_W, ctl.c());
    const DATES: [DateFormat; 4] = [DateFormat::Full, DateFormat::Short, DateFormat::DayMonth, DateFormat::Numeric];
    let at = DATES.iter().position(|f| *f == s.date_format).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.date_format"),
        slot,
        &[
            t!("Completa", "Full"),
            t!("Corta", "Short"),
            t!("Día y mes", "Day and month"),
            t!("Números", "Numbers"),
        ],
        at,
    ) {
        s.date_format = DATES[i];
    }
    let slot = row(ui, rows[0], None, t!("Formato de hora", "Time format"), None, SEGMENTED_W, ctl.c());
    const FORMATS: [TimeFormat; 3] = [TimeFormat::System, TimeFormat::H24, TimeFormat::H12];
    let at = FORMATS.iter().position(|f| *f == s.time_format).unwrap_or(0);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.time_format"),
        slot,
        &[t!("Como Windows", "Like Windows"), "24 h", "12 h"],
        at,
    ) {
        s.time_format = FORMATS[i];
    }

    // Cuándo desaparece el notch: lo decide el usuario, con cualquier
    // estilo (D118).
    p.header(ui, ctl, t!("Ocultar el notch", "Hide the notch"));
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.capture",
        None,
        t!("En capturas y al compartir pantalla", "In screenshots and screen sharing"),
        Some(t!(
            "Capturas, grabaciones y videollamadas no lo ven",
            "Screenshots, recordings and video calls don't show it"
        )),
        &mut s.hide_in_capture,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.fullscreen",
        None,
        t!("En pantalla completa", "In full screen"),
        Some(t!("Juegos, vídeos y presentaciones", "Games, videos and presentations")),
        &mut s.hide_fullscreen,
    );
    if s.style.is_glass() && !s.hide_in_capture {
        p.note(ui, ctl, t!("Sin ocultarse en capturas, el Esmerilado y el Líquido se ven como el Ahumado: el cristal necesita copiar lo que hay detrás sin copiarse a sí mismo.", "If the notch isn't hidden from captures, Frosted and Liquid look like Smoked: the glass has to copy what's behind it without copying itself."));
    }
}

/// La miniatura de un estilo: un fondo de colores como el del boceto y el
/// notch abierto encima, pintado como lo pinta ese estilo (D112).
fn style_preview(ui: &mut Ui, r: Rect, style: Style) {
    ui.c.clip(r);
    ui.c.fill_rrect(r, 10.0, Color::hex(0x4A3F7A));
    ui.c.fill_circle(
        notchi_core::geom::Point::new(r.x + r.w * 0.22, r.y + r.h * 0.55),
        r.h * 0.55,
        Color::hex(0xFF8A3D).with_alpha(0.9),
    );
    ui.c.fill_circle(
        notchi_core::geom::Point::new(r.x + r.w * 0.55, r.y + r.h * 0.95),
        r.h * 0.5,
        Color::hex(0x2FD3C0).with_alpha(0.8),
    );
    ui.c.fill_circle(
        notchi_core::geom::Point::new(r.x + r.w * 0.85, r.y + r.h * 0.4),
        r.h * 0.5,
        Color::hex(0x7B5CFF).with_alpha(0.85),
    );
    let notch = Rect::new(r.x + r.w * 0.16, r.y, r.w * 0.68, r.h * 0.42);
    let rad = notch.h * 0.45;
    let (fill, border, ink) = match style {
        Style::Classic => (Color::black(1.0), None, Color::white(1.0)),
        Style::Smoke => (Color::black(0.70), Some(Color::white(0.3)), Color::white(1.0)),
        Style::Frost => (Color::rgba(0.16, 0.14, 0.26, 0.82), Some(Color::white(0.18)), Color::white(1.0)),
        Style::Liquid => (Color::white(0.16), Some(Color::white(0.7)), Color::white(1.0)),
        Style::Light => (Color::rgba(0.965, 0.965, 0.972, 0.96), None, Color::rgba(0.11, 0.11, 0.118, 1.0)),
    };
    ui.c.fill_rrect(notch, rad, fill);
    if let Some(b) = border {
        ui.c.stroke_rrect(notch.inset(0.5, 0.5), rad, b, 1.0);
    }
    // La carátula y dos rayas de texto.
    let art = Rect::new(notch.x + notch.h * 0.25, notch.y + notch.h * 0.22, notch.h * 0.56, notch.h * 0.56);
    ui.c.fill_rrect(art, 3.0, Color::hex(0xFF8A3D));
    let tx = art.right() + 5.0;
    ui.c.fill_rrect(Rect::new(tx, art.y + 1.0, notch.w * 0.42, 3.0), 1.5, ink.with_alpha(0.95));
    ui.c.fill_rrect(Rect::new(tx, art.y + 7.0, notch.w * 0.26, 3.0), 1.5, ink.with_alpha(0.6));
    ui.c.unclip();
}

fn pages(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::Plain; 7]);
    let on = [
        s.pages.music,
        s.pages.pomodoro,
        s.pages.water,
        s.pages.shelf,
        s.pages.todo,
        s.pages.devices,
        s.pages.clipboard,
    ]
    .iter()
    .filter(|v| **v)
    .count();
    // En el orden del usuario, con ↑ y ↓ para moverlas (D128); en
    // `PAGE_KEYS`, la posición de cada una.
    let order = s.pages.order;
    let mut shift = None;
    let c = ctl.c();
    for (slot, (&page, r)) in order.0.iter().zip(rows).enumerate() {
        let (key, title, icon, color) = match page {
            0 => ("set.page.music", t!("Música y vídeo", "Music & video"), Icon::Music, 0xFF375F),
            1 => ("set.page.pomodoro", "Pomodoro", Icon::Timer, 0xFF7A59),
            2 => ("set.page.water", t!("Agua", "Water"), Icon::Drop, 0x4AB3FF),
            3 => ("set.page.shelf", t!("Estante", "Shelf"), Icon::Tray, 0xFF9F0A),
            4 => ("set.page.todo", t!("Tareas", "Tasks"), Icon::ListChecks, 0xA78BFA),
            5 => ("set.page.devices", t!("Dispositivos", "Devices"), Icon::Battery, 0x30D158),
            _ => ("set.page.clipboard", t!("Portapapeles", "Clipboard"), Icon::Clipboard, 0x0A84FF),
        };
        let value = match page {
            0 => &mut s.pages.music,
            1 => &mut s.pages.pomodoro,
            2 => &mut s.pages.water,
            3 => &mut s.pages.shelf,
            4 => &mut s.pages.todo,
            5 => &mut s.pages.devices,
            _ => &mut s.pages.clipboard,
        };
        let slot_r = row(ui, r, Some((icon, Color::hex(color))), title, None, SWITCH_W + MOVE_W, c);
        let mut v = *value;
        if let Some(n) = toggle_switch(ui, ctl, wid(key), slot_r, v) {
            v = n;
        }
        // La última encendida no se apaga.
        if v || on > 1 {
            *value = v;
        }
        for (dx, by, arrow, enabled) in [
            (0.0, -1, Icon::ChevronUp, slot > 0),
            (26.0, 1, Icon::ChevronDown, slot + 1 < order.0.len()),
        ] {
            let b = Rect::new(slot_r.x + dx, slot_r.center().y - 12.0, 24.0, 24.0);
            let color = if enabled { c.text2 } else { c.text2.with_alpha(0.25) };
            let id = wid_n(if by < 0 { "set.page.up" } else { "set.page.down" }, slot as u64);
            if ui.icon_button(id, b, arrow, color, 14.0).clicked && enabled {
                shift = Some((slot, by));
            }
        }
    }
    if let Some((slot, by)) = shift {
        s.pages.order.shift(slot, by);
    }
    p.note(
        ui,
        ctl,
        t!(
            "Las flechas cambian el orden de las páginas. Siempre queda al menos una encendida.",
            "The arrows change the order of the pages. At least one page always stays on."
        ),
    );
    // El historial del portapapeles (D142): de serie, solo en memoria.
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.clip.keep",
        Some((Icon::Clipboard, Color::hex(0x0A84FF))),
        t!("Guardar el historial del portapapeles", "Save clipboard history"),
        Some(t!("Si no, se borra al cerrar Notchi", "Otherwise it's cleared when Notchi closes")),
        &mut s.keep_clipboard,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Lo que los gestores de contraseñas marcan como privado nunca entra en el historial, y nada sale del PC.",
            "Anything password managers mark as private never enters the history, and nothing leaves your PC."
        ),
    );
}

/// Ajustes > Dispositivos (spec de dispositivos, 6.3).
fn devices_section(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings, list: &[notchi_core::devices::Device]) {
    use notchi_core::devices::Source;
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::Plain, RowKind::Plain]);
    let green = Color::hex(0x30D158);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.dev.enabled",
        Some((Icon::Battery, green)),
        t!(
            "Leer la batería de los dispositivos inalámbricos",
            "Read the battery of wireless devices"
        ),
        Some(t!(
            "Pregunta a los dispositivos cada pocos minutos",
            "Asks the devices every few minutes"
        )),
        &mut s.devices.enabled,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.dev.bar",
        None,
        t!("Mostrar en la barra", "Show in the bar"),
        None,
        &mut s.devices.in_bar,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.dev.page",
        None,
        t!("Página Dispositivos", "Devices page"),
        None,
        &mut s.pages.devices,
    );

    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.dev.alert",
        Some((Icon::Bell, Color::hex(0xFF453A))),
        t!("Avisar con batería baja", "Low battery alert"),
        None,
        &mut s.devices.low_alert,
    );
    let (lo, hi) = notchi_core::settings::LOW_THRESHOLD_RANGE;
    let mut t = s.devices.low_threshold as u32;
    let label = notchi_core::i18n::percent(t);
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.dev.threshold",
        t!("Umbral", "Threshold"),
        &mut t,
        (lo as u32, hi as u32, 5),
        &label,
    );
    s.devices.low_threshold = t as u8;

    p.header(ui, ctl, t!("Detectados", "Detected"));
    if list.is_empty() {
        p.note(ui, ctl, t!("Ninguno detectado todavía.", "None detected yet."));
        return;
    }
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; list.len()]);
    for (i, (d, r)) in list.iter().zip(rows).enumerate() {
        let family = match d.source {
            Source::Vendor => t!("Marca", "Brand"),
            Source::HidStandard => "HID",
            Source::Bluetooth => "Bluetooth",
            Source::Gamepad => "Xbox",
        };
        let sub = match d.battery {
            Some(b) => format!("{family} · {}", notchi_core::i18n::percent(b.percent)),
            None => family.to_string(),
        };
        let mut shown = !s.devices.hidden.contains(&d.id.0);
        let icon = crate::activities::device_icon(d.kind);
        let slot = row(ui, r, Some((icon, green)), &d.name, Some(&sub), SWITCH_W, ctl.c());
        if let Some(v) = toggle_switch(ui, ctl, wid_n("set.dev.show", i as u64), slot, shown) {
            shown = v;
            s.devices.hidden.retain(|h| *h != d.id.0);
            if !shown {
                s.devices.hidden.push(d.id.0.clone());
            }
        }
    }
}

fn notices(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    p.header(ui, ctl, t!("Avisos", "Notifications"));
    let rows = p.card(ui, ctl, &[RowKind::Plain; 3]);
    let n = &mut s.notices;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.n.charger",
        Some((Icon::Bolt, Color::hex(0x30D158))),
        t!("Cargador", "Charger"),
        None,
        &mut n.charger,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.n.headphones",
        Some((Icon::Headphones, Color::hex(0x0A84FF))),
        t!("Auriculares", "Headphones"),
        None,
        &mut n.headphones,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.n.network",
        Some((Icon::Wifi, Color::hex(0x64D2FF))),
        "Internet",
        None,
        &mut n.network,
    );
    p.header(ui, ctl, "HUD");
    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    let h = &mut s.huds;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.h.volume",
        Some((Icon::Volume, Color::hex(0xFF375F))),
        t!("Volumen", "Volume"),
        None,
        &mut h.volume,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.h.brightness",
        Some((Icon::Sun, Color::hex(0xFF9F0A))),
        t!("Brillo", "Brightness"),
        None,
        &mut h.brightness,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.h.caps",
        Some((Icon::CapsLock, Color::hex(0x8E8E93))),
        t!("Bloq Mayús", "Caps Lock"),
        None,
        &mut h.caps_lock,
    );
    switch_row(
        ui,
        ctl,
        rows[3],
        "set.h.language",
        Some((Icon::Keyboard, Color::hex(0x8E8E93))),
        t!("Idioma del teclado", "Keyboard language"),
        None,
        &mut h.language,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Con Bloq Mayús e Idioma del teclado apagados, Notchi deja de mirar el teclado.",
            "With Caps Lock and Keyboard language off, Notchi stops watching the keyboard."
        ),
    );
}

fn mascot(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::Plain]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.mascot",
        None,
        t!("Mascota", "Mascot"),
        Some(t!(
            "Sale en el notch cuando no usa el PC",
            "Appears on the notch when you're away from the PC"
        )),
        &mut s.mascot,
    );
    let slot = row(ui, rows[1], None, t!("Sale tras", "Appears after"), None, SEGMENTED_W, ctl.c());
    let at = MASCOT_AFTER_OPTIONS.iter().position(|v| *v == s.mascot_after_s).unwrap_or(2);
    if let Some(i) = segmented(
        ui,
        ctl,
        wid("set.mascot.after"),
        slot,
        &["30 s", "1 min", t!("1,5 min", "1.5 min"), "3 min"],
        at,
    ) {
        s.mascot_after_s = MASCOT_AFTER_OPTIONS[i];
    }
    p.note(
        ui,
        ctl,
        t!(
            "No sale con música sonando, en pantalla completa ni en minimalista.",
            "It doesn't appear while music is playing, in full screen or in minimal mode."
        ),
    );
}

fn music(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.lyrics",
        None,
        t!("Letras", "Lyrics"),
        Some(t!("Letras sincronizadas en la página Música", "Synced lyrics on the Music page")),
        &mut s.lyrics_online,
    );
    p.note(
        ui,
        ctl,
        t!(
            "Lo único que Notchi envía por Internet: el título, el artista, el álbum y la duración de la canción, a LRCLIB.",
            "The only thing Notchi sends over the internet: the song's title, artist, album and length, to LRCLIB."
        ),
    );
    // Sin la página ni el ecualizador nadie mira lo que suena: la miniatura no
    // podría salir, y su fila tampoco (D161).
    let thumb = s.pages.music || s.equalizer;
    let rows = p.card(ui, ctl, &[RowKind::Plain; 2][..if thumb { 2 } else { 1 }]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.equalizer",
        None,
        t!("Ecualizador en el notch cerrado", "Equalizer on the closed notch"),
        None,
        &mut s.equalizer,
    );
    if thumb {
        switch_row(
            ui,
            ctl,
            rows[1],
            "set.video_thumb",
            None,
            t!("Miniatura del vídeo en el notch cerrado", "Video thumbnail on the closed notch"),
            None,
            &mut s.video_thumb,
        );
    }
}

fn pomodoro(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    // El preajuste rellena todo; tocar cualquier valor lo deja en
    // "Personalizado" (D126).
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    let pm = &mut s.pomodoro;
    let slot = row(
        ui,
        rows[0],
        None,
        t!("Preajuste", "Preset"),
        Some(t!("Rellena todo de golpe", "Sets everything at once")),
        SEGMENTED_W,
        ctl.c(),
    );
    let mut labels: Vec<&str> = Preset::ALL.iter().map(|p| p.label()).collect();
    labels.push(t!("Personalizado", "Custom"));
    let at = Preset::of(pm).map_or(Preset::ALL.len(), |p| Preset::ALL.iter().position(|x| *x == p).unwrap_or(0));
    if let Some(i) = dropdown(ui, ctl, wid("set.pomo.preset"), slot, &labels, at) {
        if let Some(preset) = Preset::ALL.get(i) {
            preset.apply(pm);
        }
    }

    // Los nombres de las fases; vacíos, los de siempre.
    let rows = p.card(ui, ctl, &[RowKind::Plain; 3]);
    let look = field_look(ctl);
    for (r, key, title, buf, phase) in [
        (
            rows[0],
            "set.pomo.name.focus",
            t!("Nombre de la concentración", "Focus name"),
            &mut pm.focus_name,
            Phase::Focus,
        ),
        (
            rows[1],
            "set.pomo.name.short",
            t!("Nombre del descanso", "Break name"),
            &mut pm.short_name,
            Phase::ShortBreak,
        ),
        (
            rows[2],
            "set.pomo.name.long",
            t!("Nombre del descanso largo", "Long break name"),
            &mut pm.long_name,
            Phase::LongBreak,
        ),
    ] {
        let slot = row(ui, r, None, title, None, FIELD_W, ctl.c());
        let field = Rect::new(slot.right() - FIELD_W, slot.center().y - 15.0, FIELD_W, 30.0);
        ui.text_field_with(wid(key), field, buf, phase.label(), PHASE_NAME_MAX, &look);
    }

    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    let l = format!("{} min", pm.focus_min);
    let title = phase_name(pm, Phase::Focus).to_string();
    stepper_row(ui, ctl, rows[0], "set.pomo.focus", &title, &mut pm.focus_min, (1, 120, 5), &l);
    let l = format!("{} min", pm.short_min);
    let title = phase_name(pm, Phase::ShortBreak).to_string();
    stepper_row(ui, ctl, rows[1], "set.pomo.short", &title, &mut pm.short_min, (1, 60, 1), &l);
    let l = format!("{} min", pm.long_min);
    let title = phase_name(pm, Phase::LongBreak).to_string();
    stepper_row(ui, ctl, rows[2], "set.pomo.long", &title, &mut pm.long_min, (1, 60, 5), &l);
    let l = match pm.long_every {
        0 => t!("Nunca", "Never").to_string(),
        1 => t!("Cada vez", "Every time").to_string(),
        n => notchi_core::tf!("Cada {n}", "Every {n}"),
    };
    stepper_row(
        ui,
        ctl,
        rows[3],
        "set.pomo.every",
        t!("Descanso largo", "Long break"),
        &mut pm.long_every,
        (0, 8, 1),
        &l,
    );

    let rows = p.card(ui, ctl, &[RowKind::Plain, RowKind::Plain, RowKind::TwoLine]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.pomo.auto",
        None,
        t!("Los descansos empiezan solos", "Breaks start on their own"),
        None,
        &mut pm.auto_breaks,
    );
    switch_row(
        ui,
        ctl,
        rows[1],
        "set.pomo.autofocus",
        None,
        t!("La concentración empieza sola", "Focus starts on its own"),
        None,
        &mut pm.auto_focus,
    );
    switch_row(
        ui,
        ctl,
        rows[2],
        "set.pomo.launch",
        None,
        t!("Empezar al iniciar Notchi", "Start when Notchi opens"),
        Some(t!(
            "Notchi arranca con Windows: empieza en cuanto se siente",
            "Notchi starts with Windows, so focus begins as soon as you sit down"
        )),
        &mut pm.start_on_launch,
    );

    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.pomo.open",
        None,
        t!("Abrir el notch al acabar cada fase", "Open the notch when each phase ends"),
        None,
        &mut pm.open_on_end,
    );
    switch_row(ui, ctl, rows[1], "set.pomo.sound", None, t!("Sonido", "Sound"), None, &mut pm.sound);
}

/// Los colores de un campo de texto en Ajustes, con su tema (D126).
fn field_look(ctl: &Ctl) -> FieldLook {
    let c = ctl.c();
    FieldLook {
        bg: c.hover,
        hover: c.hover,
        focus: c.card,
        border: c.selected,
        text: c.text,
        faint: c.text2,
        selection: c.selected.with_alpha(0.3),
        caret: c.text,
    }
}

fn water(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::Plain; 2]);
    let w = &mut s.water;
    let l = format!("{} ml", w.goal_ml);
    stepper_row(
        ui,
        ctl,
        rows[0],
        "set.water.goal",
        t!("Objetivo diario", "Daily goal"),
        &mut w.goal_ml,
        (250, 5000, 250),
        &l,
    );
    let l = format!("{} ml", w.sip_ml);
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.water.sip",
        t!("Tamaño del trago", "Sip size"),
        &mut w.sip_ml,
        (50, 1000, 50),
        &l,
    );
    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.water.reminders",
        None,
        t!("Recordatorios", "Reminders"),
        None,
        &mut w.reminders,
    );
    // Cada hora se para antes de la otra: nunca se cruzan (D108).
    let (from_range, to_range) = water_hour_ranges(w.from_hour, w.to_hour);
    let mut from = w.from_hour as u32;
    let l = format!("{from}:00");
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.water.from",
        t!("Desde", "From"),
        &mut from,
        (from_range.0, from_range.1, 1),
        &l,
    );
    w.from_hour = from as u8;
    let mut to = w.to_hour as u32;
    let l = format!("{to}:00");
    stepper_row(
        ui,
        ctl,
        rows[2],
        "set.water.to",
        t!("Hasta", "Until"),
        &mut to,
        (to_range.0, to_range.1, 1),
        &l,
    );
    w.to_hour = to as u8;
    let l = format!("{} min", w.every_min);
    stepper_row(
        ui,
        ctl,
        rows[3],
        "set.water.every",
        t!("Cada", "Every"),
        &mut w.every_min,
        (15, 240, 15),
        &l,
    );
}

fn todo(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, s: &mut Settings) {
    let rows = p.card(ui, ctl, &[RowKind::TwoLine, RowKind::Plain]);
    let t = &mut s.todo;
    switch_row(
        ui,
        ctl,
        rows[0],
        "set.todo.alerts",
        None,
        t!("Avisos de «Es la hora»", "\"It's time\" alerts"),
        Some(t!(
            "Un aviso cuando llega la hora de una tarea",
            "An alert when a task's time comes"
        )),
        &mut t.alerts,
    );
    let l = format!("{} min", t.snooze_min);
    stepper_row(
        ui,
        ctl,
        rows[1],
        "set.todo.snooze",
        t!("Posponer", "Snooze"),
        &mut t.snooze_min,
        (1, 60, 5),
        &l,
    );
}

fn about(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel) {
    let c = ctl.c();
    let rows = p.card(ui, ctl, &[RowKind::Plain; 4]);
    let slot = row(ui, rows[0], None, t!("Versión", "Version"), None, LINK_W, c);
    value_text(ui, slot, env!("CARGO_PKG_VERSION"), c);
    let slot = row(ui, rows[1], None, t!("Carpeta de datos", "Data folder"), None, LINK_W, c);
    if link_button(ui, ctl, wid("set.about.data"), slot, t!("Abrir", "Open")) {
        crate::shell::open(&crate::paths::data_dir().to_string_lossy());
    }
    let slot = row(ui, rows[2], None, t!("Carpeta de registros", "Logs folder"), None, LINK_W, c);
    if link_button(ui, ctl, wid("set.about.log"), slot, t!("Abrir", "Open")) {
        crate::shell::open(&crate::paths::cache_dir().to_string_lossy());
    }
    let slot = row(ui, rows[3], None, t!("Licencias", "Licenses"), None, LINK_W, c);
    if link_button(ui, ctl, wid("set.about.licenses"), slot, t!("Abrir", "Open")) {
        if let Some(path) = license_file() {
            crate::shell::open(&path.to_string_lossy());
        }
    }
}

/// La licencia: `LICENSE.txt` junto al exe (instalador y complemento) o
/// `LICENSE` en el repositorio.
fn license_file() -> Option<std::path::PathBuf> {
    let by_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("LICENSE.txt")));
    let in_repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(|d| d.join("LICENSE"));
    [by_exe, in_repo].into_iter().flatten().find(|p| p.is_file())
}
