//! Immediate-mode widgets on top of [`Canvas`].
//!
//! Pages call `ui.button(id, rect)` etc. while drawing; every interactive
//! region is recorded as a [`Hit`]. Mouse presses/releases from the window are
//! resolved against the previous frame's hits, so a click shows up as
//! `clicked == true` on the next frame (the app always repaints after input).
// Lo que aún no se usa lo usarán los planes siguientes (Música, Shelf, ajustes).
#![allow(dead_code)]

use crate::gfx::{Align, Canvas, TextStyle, Weight};
use crate::icons::Icon;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::memo::Memo;
use notchi_core::textedit::{cluster_starts, index_at_x, scroll_to_show, Motion, TextEdit};

pub type WidgetId = u64;

/// Stable widget id from a string (FNV-1a).
pub fn wid(s: &str) -> WidgetId {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Widget id for the `n`-th item of a list.
pub fn wid_n(s: &str, n: u64) -> WidgetId {
    wid(s) ^ n.wrapping_mul(0x9E3779B97F4A7C15)
}

/// Widget id for the part `s` of the `n`-th item under `parent`: the same as
/// `wid_n` of "{parent}{s}" without building that string each frame (O43).
pub fn wid_in(parent: WidgetId, s: &str, n: u64) -> WidgetId {
    let mut h = parent;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ n.wrapping_mul(0x9E3779B97F4A7C15)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
}

/// Una tecla para el campo de texto enfocado (o para `key_focus`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyInput {
    Char(char),
    /// Ctrl+V: el texto del portapapeles (la app lo lee).
    Paste(String),
    Backspace,
    Delete,
    Enter,
    Escape,
    Up,
    Down,
    /// Flechas, Inicio y Fin; el `bool` es "con Mayús" (extiende la selección).
    Move(Motion, bool),
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+C.
    Copy,
    /// Ctrl+X.
    Cut,
}

/// El campo que tiene el teclado: su texto con cursor y selección, y cuánto
/// se ha desplazado el texto para que el cursor se vea.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldEdit {
    pub id: WidgetId,
    pub edit: TextEdit,
    pub scroll: f32,
    /// Las paradas del cursor y los grupos de DirectWrite del texto: se
    /// miden cuando el texto cambia, no dos veces por frame (O39).
    pub measures: Memo<String, Measures>,
}

/// Los colores de un campo de texto.
pub struct FieldLook {
    pub bg: Color,
    pub hover: Color,
    pub focus: Color,
    pub border: Color,
    pub text: Color,
    pub faint: Color,
    pub selection: Color,
    pub caret: Color,
}

impl FieldLook {
    /// El del notch: claro sobre negro.
    pub const NOTCH: FieldLook = FieldLook {
        bg: palette::SURFACE,
        hover: Color::white(0.1),
        focus: Color::white(0.13),
        border: Color::white(0.28),
        text: palette::TEXT,
        faint: palette::TEXT_FAINT,
        selection: Color::white(0.22),
        caret: Color::white(0.9),
    };
}

/// Dónde puede ir el cursor (x de cada parada) y el largo de cada grupo.
pub type Measures = (Vec<f32>, Vec<u16>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    Text,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub id: WidgetId,
    pub rect: Rect,
    pub cursor: CursorKind,
}

/// Input state owned by the app and shared with widgets.
#[derive(Debug, Default)]
pub struct Input {
    /// Cursor position in canvas DIPs (None when outside the island).
    pub mouse: Option<Point>,
    /// Left button is held.
    pub down: bool,
    /// Widget under the cursor when the button went down.
    pub pressed_id: Option<WidgetId>,
    /// The left button went down since the last frame (valid for one frame).
    pub just_pressed: bool,
    pub press_pos: Option<Point>,
    /// Click resolved on mouse-up (valid for exactly one frame).
    pub clicked: Option<(WidgetId, MouseButton)>,
    /// Widget that was held when the left button came up, and where it came
    /// up, even off the widget (a slider drag; valid for exactly one frame).
    pub released: Option<(WidgetId, Point)>,
    /// Mouse-wheel notches this frame (+ = away from user).
    pub wheel: f32,
    /// Keys typed while a text field has focus.
    pub keys: Vec<KeyInput>,
    /// Widget that owns keyboard focus.
    pub focused: Option<WidgetId>,
    /// El campo de texto enfocado, con su cursor y su selección.
    pub edit: Option<FieldEdit>,
    /// Mayús estaba pulsada en la última pulsación del ratón.
    pub shift: bool,
    /// Ctrl estaba pulsado en la última pulsación del ratón.
    pub ctrl: bool,
    /// Texto que un campo copió o cortó; la app lo lleva al portapapeles
    /// tras el frame.
    pub copy_out: Option<String>,
    /// El cursor del campo enfocado (dp de la ventana), para colocar la
    /// ventana de composición del IME; la app lo recoge tras el frame.
    pub caret_rect: Option<Rect>,
}

impl Input {
    /// Called after each frame: one-shot inputs are consumed.
    pub fn end_frame(&mut self) {
        self.clicked = None;
        self.released = None;
        self.just_pressed = false;
        self.wheel = 0.0;
        self.keys.clear();
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Resp {
    pub hovered: bool,
    /// Held down on this widget.
    pub pressed: bool,
    pub clicked: bool,
    pub rclicked: bool,
    /// While pressed: distance moved since the press (DIPs).
    pub drag: Option<(f32, f32)>,
}

/// What a seekable [`Ui::progress_bar`] did this frame (fractions 0..=1).
#[derive(Clone, Copy, Debug, Default)]
pub struct Scrub {
    /// Held down: where the pointer is along the bar.
    pub held: Option<f32>,
    /// Let go: where to seek.
    pub released: Option<f32>,
    /// The press on the bar began this frame.
    pub began: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TextInputResp {
    pub focused: bool,
    pub submitted: bool,
    pub cancelled: bool,
    pub changed: bool,
}

/// The button system: two heights and three looks.
pub const PILL_SMALL: f32 = 28.0;
pub const PILL_REGULAR: f32 = 34.0;
/// Gap between neighbouring capsules.
pub const PILL_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PillStyle {
    /// Secondary utility (Clear, Undo, …): neutral fill, dim label that brightens on hover.
    Utility,
    /// A page action: neutral fill, full-white label.
    Neutral,
    /// The page's one primary action: accent at 0.20 fill, accent label.
    Primary(Color),
    /// A utility capsule whose label is in an accent colour (e.g. "Undo").
    UtilityAccent(Color),
    /// Una acción que ahora no se puede hacer: fondo neutro quieto y la
    /// etiqueta atenuada (anterior o siguiente sin otra canción).
    Disabled,
}

pub struct Ui<'a, 'g> {
    pub c: &'a mut Canvas<'g>,
    pub input: &'a mut Input,
    pub hits: &'a mut Vec<Hit>,
    /// Monotonic seconds.
    pub now: f64,
    repaint: bool,
    animating: bool,
    live: bool,
    live_fps: Option<f64>,
    wants_focus: Option<bool>,
}

impl<'a, 'g> Ui<'a, 'g> {
    pub fn new(c: &'a mut Canvas<'g>, input: &'a mut Input, hits: &'a mut Vec<Hit>, now: f64) -> Self {
        Self {
            c,
            input,
            hits,
            now,
            repaint: false,
            animating: false,
            live: false,
            live_fps: None,
            wants_focus: None,
        }
    }

    /// Ask for one more frame (e.g. after a state change).
    pub fn request_repaint(&mut self) {
        self.repaint = true;
    }

    /// Ask for continuous frames while something moves (e.g. a lyric scroll).
    pub fn request_anim(&mut self) {
        self.animating = true;
    }

    /// Ask for slow ambient frames (~30 fps) while something drifts steadily,
    /// e.g. a progress bar while music plays. Paused when the screen is off.
    pub fn request_live(&mut self) {
        self.live = true;
    }

    /// Frames ambientales a `fps` como mucho (O7, O8): lo que se mueve
    /// despacio pide solo lo que necesita. Manda el mayor de lo pedido en el
    /// frame; sin ninguno, el ritmo de siempre (`ambient_fps`).
    pub fn request_live_fps(&mut self, fps: f64) {
        self.live = true;
        self.live_fps = Some(self.live_fps.map_or(fps, |f| f.max(fps)));
    }

    pub fn live_requested(&self) -> bool {
        self.live
    }

    /// El ritmo que pidió `request_live_fps`, si alguien lo pidió.
    pub fn live_fps(&self) -> Option<f64> {
        self.live_fps
    }

    pub fn repaint_requested(&self) -> bool {
        self.repaint
    }

    pub fn anim_requested(&self) -> bool {
        self.animating
    }

    /// `Some(true)` = a text field wants keyboard focus, `Some(false)` = release it.
    pub fn focus_request(&self) -> Option<bool> {
        self.wants_focus
    }

    pub fn hovered(&self, r: Rect) -> bool {
        self.input.mouse.is_some_and(|m| r.contains(m))
    }

    /// Register an interactive region and get its state.
    pub fn interact(&mut self, id: WidgetId, r: Rect, cursor: CursorKind) -> Resp {
        self.hits.push(Hit { id, rect: r, cursor });
        let hovered = self.hovered(r);
        let pressed = self.input.down && self.input.pressed_id == Some(id);
        let clicked = self.input.clicked == Some((id, MouseButton::Left));
        let rclicked = self.input.clicked == Some((id, MouseButton::Right));
        if clicked || rclicked {
            self.repaint = true;
        }
        let drag = if pressed {
            match (self.input.press_pos, self.input.mouse) {
                (Some(a), Some(b)) => Some((b.x - a.x, b.y - a.y)),
                _ => None,
            }
        } else {
            None
        };
        Resp {
            hovered,
            pressed,
            clicked,
            rclicked,
            drag,
        }
    }

    /// Un interruptor: pista redondeada en `accent` si está activado, círculo
    /// blanco al lado que toca. Devuelve `true` al hacer clic (quien llama
    /// cambia el valor).
    pub fn switch(&mut self, id: WidgetId, r: Rect, on: bool, accent: Color) -> bool {
        let resp = self.button(id, r);
        let track = if on {
            accent
        } else if resp.hovered {
            palette::SURFACE_HOVER
        } else {
            palette::TRACK
        };
        self.c.fill_rrect(r, r.h / 2.0, track);
        let d = r.h - 4.0;
        let x = if on { r.right() - 2.0 - d } else { r.x + 2.0 };
        self.c.fill_rrect(Rect::new(x, r.y + 2.0, d, d), d / 2.0, palette::ON_ACCENT);
        resp.clicked
    }

    /// Invisible clickable area.
    pub fn button(&mut self, id: WidgetId, r: Rect) -> Resp {
        self.interact(id, r, CursorKind::Hand)
    }

    /// Round icon button with hover/pressed background.
    pub fn icon_button(&mut self, id: WidgetId, r: Rect, icon: Icon, color: Color, icon_size: f32) -> Resp {
        let resp = self.button(id, r);
        let bg = if resp.pressed {
            palette::SURFACE_PRESSED
        } else if resp.hovered {
            palette::SURFACE_HOVER
        } else {
            Color::white(0.0)
        };
        if bg.a > 0.0 {
            self.c.fill_rrect(r, r.h.min(r.w) / 2.0, bg);
        }
        let ir = Rect::from_center(r.center(), icon_size, icon_size);
        let col = if resp.pressed { color.mul_alpha(0.8) } else { color };
        self.c.icon(icon, ir, col);
        resp
    }

    /// Filled capsule button with an optional leading icon.
    pub fn pill_button(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, fill: Color, text: Color) -> Resp {
        let resp = self.button(id, r);
        let f = if resp.pressed {
            Color::lerp(fill, Color::white(1.0), 0.18)
        } else if resp.hovered {
            Color::lerp(fill, Color::white(1.0), 0.1)
        } else {
            fill
        };
        self.c.fill_rrect(r, r.h / 2.0, f);
        let st = TextStyle::new(12.5).weight(Weight::Semibold).color(text).center();
        match icon {
            Some(i) => {
                let (tw, _) = self.c.measure(label, &st, r.w);
                let total = 14.0 + if label.is_empty() { 0.0 } else { 5.0 + tw };
                let x = r.x + (r.w - total) / 2.0;
                self.c.icon(i, Rect::new(x, r.center().y - 7.0, 14.0, 14.0), text);
                if !label.is_empty() {
                    self.c.text(label, Rect::new(x + 19.0, r.y, tw + 2.0, r.h), &st.align(Align::Left));
                }
            }
            None => self.c.text(label, r, &st),
        }
        resp
    }

    /// Width a [`Ui::pill`] needs for `label` (and an optional icon).
    pub fn pill_width(&mut self, label: &str, icon: bool, small: bool) -> f32 {
        let (size, isz, pad) = if small {
            (crate::gfx::ts::FOOTNOTE, 13.0, 12.0)
        } else {
            (crate::gfx::ts::BODY, 14.0, 16.0)
        };
        let tw = if label.is_empty() {
            0.0
        } else {
            self.c.measure(label, &TextStyle::new(size).weight(Weight::Semibold), 400.0).0
        };
        let iw = if icon {
            isz + if label.is_empty() { 0.0 } else { 6.0 }
        } else {
            0.0
        };
        (2.0 * pad + iw + tw).ceil()
    }

    /// A capsule button from the button system. Height decides the size:
    /// `PILL_SMALL` (28) = 12 pt label / 13 icon, `PILL_REGULAR` (34) = 13 / 14.
    pub fn pill(&mut self, id: WidgetId, r: Rect, label: &str, icon: Option<Icon>, style: PillStyle) -> Resp {
        let resp = self.button(id, r);
        let small = r.h <= 30.0;
        let (fill, text) = match style {
            PillStyle::Utility => {
                let f = if resp.pressed {
                    Color::white(0.22)
                } else if resp.hovered {
                    Color::white(0.15)
                } else {
                    palette::SURFACE
                };
                (
                    f,
                    if resp.hovered || resp.pressed {
                        palette::TEXT
                    } else {
                        palette::TEXT_DIM
                    },
                )
            }
            PillStyle::Neutral => {
                let f = if resp.pressed {
                    Color::white(0.22)
                } else if resp.hovered {
                    Color::white(0.15)
                } else {
                    palette::SURFACE
                };
                (f, palette::TEXT)
            }
            PillStyle::Primary(c) => {
                let a = if resp.pressed {
                    0.36
                } else if resp.hovered {
                    0.28
                } else {
                    0.20
                };
                (c.with_alpha(a), c)
            }
            PillStyle::UtilityAccent(c) => {
                let f = if resp.pressed {
                    Color::white(0.22)
                } else if resp.hovered {
                    Color::white(0.15)
                } else {
                    palette::SURFACE
                };
                (f, c)
            }
            PillStyle::Disabled => (palette::SURFACE, palette::DISABLED),
        };
        self.c.fill_rrect(r, r.h / 2.0, fill);
        let (size, isz) = if small {
            (crate::gfx::ts::FOOTNOTE, 13.0)
        } else {
            (crate::gfx::ts::BODY, 14.0)
        };
        let st = TextStyle::new(size).weight(Weight::Semibold).color(text);
        let tw = if label.is_empty() { 0.0 } else { self.c.measure(label, &st, r.w).0 };
        let iw = if icon.is_some() {
            isz + if label.is_empty() { 0.0 } else { 6.0 }
        } else {
            0.0
        };
        let x = r.x + (r.w - iw - tw) / 2.0;
        if let Some(i) = icon {
            self.c.icon(i, Rect::new(x, r.center().y - isz / 2.0, isz, isz), text);
        }
        if !label.is_empty() {
            self.c.text(label, Rect::new(x + iw, r.y, tw + 2.0, r.h), &st);
        }
        resp
    }

    /// A widget that takes the keyboard without being a text field (the
    /// Script page's reading view): `clicked` focuses it, Esc lets go.
    /// Returns the keys pressed while it has focus.
    pub fn key_focus(&mut self, id: WidgetId, clicked: bool) -> Vec<KeyInput> {
        if clicked && self.input.focused != Some(id) {
            self.input.focused = Some(id);
            self.wants_focus = Some(true);
        }
        if self.input.focused != Some(id) {
            return Vec::new();
        }
        let keys = std::mem::take(&mut self.input.keys);
        if keys.contains(&KeyInput::Escape) {
            self.input.focused = None;
            self.wants_focus = Some(false);
        }
        if !keys.is_empty() {
            self.repaint = true;
        }
        keys
    }

    /// Mouse-wheel notches over `r` (consumed so only one widget scrolls).
    pub fn wheel_in(&mut self, r: Rect) -> f32 {
        if self.hovered(r) && self.input.wheel != 0.0 {
            let w = self.input.wheel;
            self.input.wheel = 0.0;
            w
        } else {
            0.0
        }
    }

    /// Campo de texto de una línea (D54). Una pulsación lo enfoca y pone el
    /// cursor donde cae el ratón (con Mayús, extiende la selección);
    /// arrastrar selecciona. Con el foco atiende las teclas de `input.keys`:
    /// Enter avisa (`submitted`) y conserva el foco, Escape lo suelta
    /// (`cancelled`). Copiar y cortar dejan el texto en `input.copy_out`.
    pub fn text_field(&mut self, id: WidgetId, r: Rect, buf: &mut String, placeholder: &str, max_chars: usize) -> TextInputResp {
        self.text_field_with(id, r, buf, placeholder, max_chars, &FieldLook::NOTCH)
    }

    /// [`Ui::text_field`] con otros colores (la ventana de Ajustes, D126).
    pub fn text_field_with(
        &mut self,
        id: WidgetId,
        r: Rect,
        buf: &mut String,
        placeholder: &str,
        max_chars: usize,
        look: &FieldLook,
    ) -> TextInputResp {
        let resp = self.interact(id, r, CursorKind::Text);
        let mut out = TextInputResp::default();
        let st = TextStyle::new(crate::gfx::ts::BODY).color(look.text);
        let inner = r.inset(10.0, 0.0);
        let had_focus = self.input.focused == Some(id) && self.input.edit.as_ref().is_some_and(|e| e.id == id);
        let press = field_press(resp.pressed, resp.clicked, self.input.just_pressed);
        if press && !had_focus {
            self.input.focused = Some(id);
            self.input.edit = Some(FieldEdit {
                id,
                edit: TextEdit::new(buf, max_chars),
                scroll: 0.0,
                measures: Memo::default(),
            });
            self.wants_focus = Some(true);
        }
        let mut cancelled = false;
        if let Some(fe) = self.input.edit.as_mut().filter(|e| e.id == id && self.input.focused == Some(id)) {
            if fe.edit.text() != *buf {
                fe.edit.set_text(buf);
            }
            // Dónde puede ir el cursor: fuera de los emoji compuestos y en cada
            // letra de un texto de derecha a izquierda (D71, D76).
            let text = fe.edit.text();
            let c = &mut *self.c;
            let (stops, clusters) = fe
                .measures
                .get(text.clone(), || (c.char_stops(&text, &st), c.text_clusters(&text, &st)))
                .clone();
            fe.edit.set_stops(cluster_starts(&text, &clusters));
            // El ratón: la pulsación pone el cursor donde se pulsó, el
            // arrastre selecciona hasta donde está.
            let at = if press {
                self.input.press_pos
            } else if resp.pressed {
                self.input.mouse
            } else {
                None
            };
            if let Some(m) = at {
                let idx = index_at_x(&stops, m.x - inner.x + fe.scroll);
                if press {
                    fe.edit.place(idx, self.input.shift && had_focus);
                } else {
                    fe.edit.drag_to(idx);
                }
            }
            let keys = std::mem::take(&mut self.input.keys);
            let mut changed = false;
            for k in &keys {
                match k {
                    KeyInput::Char(c) => changed |= fe.edit.insert(c.encode_utf8(&mut [0; 4])),
                    KeyInput::Paste(s) => changed |= fe.edit.insert(s),
                    KeyInput::Backspace => changed |= fe.edit.backspace(),
                    KeyInput::Delete => changed |= fe.edit.delete(),
                    KeyInput::Move(m, extend) => fe.edit.move_caret(*m, *extend),
                    KeyInput::SelectAll => fe.edit.select_all(),
                    KeyInput::Copy => {
                        let s = fe.edit.selected_text();
                        if !s.is_empty() {
                            self.input.copy_out = Some(s);
                        }
                    }
                    KeyInput::Cut => {
                        if let Some(s) = fe.edit.cut() {
                            self.input.copy_out = Some(s);
                            changed = true;
                        }
                    }
                    KeyInput::Enter => out.submitted = true,
                    KeyInput::Escape => cancelled = true,
                    KeyInput::Up | KeyInput::Down => {}
                }
            }
            if changed {
                *buf = fe.edit.text();
                out.changed = true;
            }
            if !keys.is_empty() {
                self.repaint = true;
            }
        }
        if cancelled {
            out.cancelled = true;
            self.input.focused = None;
            self.input.edit = None;
            self.wants_focus = Some(false);
        }
        let focused = self.input.focused == Some(id) && self.input.edit.as_ref().is_some_and(|e| e.id == id);
        out.focused = focused;

        // Dibujo.
        let bg = if focused {
            look.focus
        } else if resp.hovered {
            look.hover
        } else {
            look.bg
        };
        self.c.fill_rrect(r, 9.0, bg);
        if focused {
            self.c.stroke_rrect(r, 9.0, look.border, 1.0);
        }
        let Some(fe) = self.input.edit.as_mut().filter(|_| focused) else {
            if buf.is_empty() {
                self.c.text(placeholder, inner, &st.color(look.faint));
            } else {
                self.c.text(buf, inner, &st);
            }
            return out;
        };
        let text = fe.edit.text();
        let c = &mut *self.c;
        let stops = fe
            .measures
            .get(text.clone(), || (c.char_stops(&text, &st), c.text_clusters(&text, &st)))
            .0
            .clone();
        let content_w = stops.last().copied().unwrap_or(0.0);
        let caret_x = stops[fe.edit.caret().min(stops.len() - 1)];
        fe.scroll = scroll_to_show(caret_x, fe.scroll, inner.w, content_w);
        let scroll = fe.scroll;
        let selection = fe.edit.selection();
        self.c.clip(inner);
        if let Some((a, b)) = selection {
            let (x0, x1) = (inner.x + stops[a] - scroll, inner.x + stops[b] - scroll);
            self.c.fill_rect(Rect::new(x0, r.center().y - 9.0, x1 - x0, 18.0), look.selection);
        }
        if text.is_empty() {
            self.c.text(placeholder, inner, &st.color(look.faint));
        } else {
            self.c.text(&text, Rect::new(inner.x - scroll, r.y, content_w + 4.0, r.h), &st);
        }
        let x = inner.x + caret_x - scroll + 0.5;
        let cy = r.center().y;
        self.c.line(Point::new(x, cy - 8.0), Point::new(x, cy + 8.0), look.caret, 1.5);
        self.c.unclip();
        self.input.caret_rect = Some(Rect::new(x, cy - 8.0, 1.5, 16.0));
        out
    }

    /// Horizontal progress bar. When `seekable` it can be clicked or dragged:
    /// while held it shows (and reports) the fraction under the pointer, and
    /// the release reports where to seek, even if the pointer slid off the bar.
    pub fn progress_bar(&mut self, id: WidgetId, r: Rect, progress: f32, fill: Color, seekable: bool) -> Scrub {
        let hit = Rect::new(r.x, r.y - 6.0, r.w, r.h + 12.0);
        let resp = if seekable { self.button(id, hit) } else { Resp::default() };
        let frac = |x: f32| if r.w > 0.0 { ((x - r.x) / r.w).clamp(0.0, 1.0) } else { 0.0 };
        let held = if resp.pressed { self.input.mouse.map(|m| frac(m.x)) } else { None };
        let began = resp.pressed && self.input.just_pressed;
        let released = self
            .input
            .released
            .filter(|(rid, _)| seekable && *rid == id)
            .map(|(_, p)| frac(p.x));
        let thick = if (resp.hovered || held.is_some()) && seekable {
            r.h + 2.0
        } else {
            r.h
        };
        let bar = Rect::new(r.x, r.center().y - thick / 2.0, r.w, thick);
        self.c.fill_rrect(bar, thick / 2.0, palette::TRACK);
        let p = held.or(released).unwrap_or(progress).clamp(0.0, 1.0);
        if p > 0.0 {
            self.c
                .fill_rrect(Rect::new(bar.x, bar.y, (bar.w * p).max(thick), bar.h), thick / 2.0, fill);
        }
        if released.is_some() {
            self.repaint = true;
        }
        Scrub { held, released, began }
    }

    /// Release keyboard focus (e.g. after submitting).
    pub fn blur(&mut self) {
        if self.input.focused.is_some() {
            self.input.focused = None;
            self.input.edit = None;
            self.wants_focus = Some(false);
        }
    }
}

/// Si un campo de texto se pulsó este frame: con el botón aún abajo, o con
/// un toque tan rápido (touchpad, lápiz) que el botón subió antes del frame
/// y solo queda el clic.
fn field_press(pressed: bool, clicked: bool, just_pressed: bool) -> bool {
    just_pressed && (pressed || clicked)
}

/// La tecla de un campo de texto enfocado (en el notch y en Ajustes).
pub fn map_key(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<KeyInput> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let k = match vk {
        VK_BACK => KeyInput::Backspace,
        VK_DELETE => KeyInput::Delete,
        VK_RETURN => KeyInput::Enter,
        VK_ESCAPE => KeyInput::Escape,
        VK_UP => KeyInput::Up,
        VK_DOWN => KeyInput::Down,
        VK_LEFT => KeyInput::Move(Motion::Left, shift),
        VK_RIGHT => KeyInput::Move(Motion::Right, shift),
        VK_HOME => KeyInput::Move(Motion::Home, shift),
        VK_END => KeyInput::Move(Motion::End, shift),
        VIRTUAL_KEY(0x41) if ctrl => KeyInput::SelectAll,
        VIRTUAL_KEY(0x43) if ctrl => KeyInput::Copy,
        VIRTUAL_KEY(0x58) if ctrl => KeyInput::Cut,
        _ => return None,
    };
    Some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_id_is_the_id_of_the_joined_name() {
        assert_eq!(wid_in(wid("todo"), ".title", 7), wid_n("todo.title", 7));
        assert_ne!(wid_in(wid("todo"), ".title", 7), wid_in(wid("todo"), ".check", 7));
    }

    #[test]
    fn a_quick_tap_still_presses_a_field() {
        // Botón aún abajo en el frame de la pulsación.
        assert!(field_press(true, false, true));
        // Un toque de touchpad: el botón ya subió antes del frame; queda el clic.
        assert!(field_press(false, true, true));
        // Arrastrar (botón abajo, pulsación de un frame anterior) no es pulsar.
        assert!(!field_press(true, false, false));
        // Un clic que no empezó aquí.
        assert!(!field_press(false, false, true));
    }
}
