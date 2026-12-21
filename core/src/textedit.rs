//! El campo de texto de una línea (spec del planificador, 6.6): el texto, el
//! cursor y la selección, sin nada de pantalla. La app mide dónde cae cada
//! carácter y dibuja; aquí se decide qué hace cada tecla y cada pulsación.

/// Hacia dónde se mueve el cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Home,
    End,
}

/// El texto de un campo con su cursor y su selección (de `anchor` a `caret`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    chars: Vec<char>,
    caret: usize,
    anchor: usize,
    max_chars: usize,
    /// Dónde puede ir el cursor (una entrada por frontera): fuera de un emoji
    /// compuesto (D71). Sin ella, en cualquier frontera.
    stops: Option<Vec<bool>>,
}

impl TextEdit {
    /// Un campo con `text` (limpio y cortado a `max_chars`), el cursor al
    /// final y sin selección.
    pub fn new(text: &str, max_chars: usize) -> Self {
        let mut e = Self {
            chars: Vec::new(),
            caret: 0,
            anchor: 0,
            max_chars,
            stops: None,
        };
        e.set_text(text);
        e
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Posición del cursor, en caracteres.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// La selección (inicio, fin), o `None` si está vacía.
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.anchor != self.caret).then(|| (self.anchor.min(self.caret), self.anchor.max(self.caret)))
    }

    /// Dónde puede ir el cursor, una entrada por frontera (`cluster_starts`).
    /// Una lista de otro largo se ignora; cualquier cambio de texto la quita
    /// hasta el siguiente frame.
    pub fn set_stops(&mut self, starts: Vec<bool>) {
        self.stops = (starts.len() == self.chars.len() + 1).then_some(starts);
    }

    fn allowed(&self, i: usize) -> bool {
        self.stops.as_ref().is_none_or(|s| s.get(i).copied().unwrap_or(true))
    }

    /// La frontera permitida anterior a `i` (0 si no hay).
    fn prev_stop(&self, i: usize) -> usize {
        (0..i).rev().find(|j| self.allowed(*j)).unwrap_or(0)
    }

    /// La frontera permitida siguiente a `i` (el final si no hay).
    fn next_stop(&self, i: usize) -> usize {
        (i + 1..=self.chars.len()).find(|j| self.allowed(*j)).unwrap_or(self.chars.len())
    }

    /// `i`, o si cae dentro de un clúster, su principio (el más cercano en x:
    /// dentro de un clúster todas las fronteras tienen la x de su principio).
    fn snap(&self, i: usize) -> usize {
        let i = i.min(self.chars.len());
        if self.allowed(i) {
            i
        } else {
            self.prev_stop(i)
        }
    }

    /// La página cambió el texto: cursor al final, sin selección.
    pub fn set_text(&mut self, s: &str) {
        self.chars = clean(s).chars().take(self.max_chars).collect();
        self.caret = self.chars.len();
        self.anchor = self.caret;
        self.stops = None;
    }

    /// Escribe o pega `s` en lugar de la selección: lo limpia y mete lo que
    /// quepa. Devuelve si cambió el texto.
    pub fn insert(&mut self, s: &str) -> bool {
        let removed = self.remove_selection();
        let room = self.max_chars.saturating_sub(self.chars.len());
        let add: Vec<char> = clean(s).chars().take(room).collect();
        let n = add.len();
        self.chars.splice(self.caret..self.caret, add);
        self.caret += n;
        self.anchor = self.caret;
        if n > 0 {
            self.stops = None;
        }
        removed || n > 0
    }

    /// Retroceso: la selección, o lo de antes del cursor (un emoji compuesto
    /// entero).
    pub fn backspace(&mut self) -> bool {
        if self.remove_selection() {
            return true;
        }
        if self.caret == 0 {
            return false;
        }
        let from = self.prev_stop(self.caret);
        self.chars.drain(from..self.caret);
        self.caret = from;
        self.anchor = from;
        self.stops = None;
        true
    }

    /// Supr: la selección, o lo de después del cursor (un emoji compuesto
    /// entero).
    pub fn delete(&mut self) -> bool {
        if self.remove_selection() {
            return true;
        }
        if self.caret >= self.chars.len() {
            return false;
        }
        let to = self.next_stop(self.caret);
        self.chars.drain(self.caret..to);
        self.stops = None;
        true
    }

    /// Mueve el cursor; con `extend` (Mayús) la selección crece desde el
    /// ancla. Sin `extend` y con selección, Izquierda y Derecha la cierran
    /// en su inicio o en su fin.
    pub fn move_caret(&mut self, m: Motion, extend: bool) {
        let to = match (m, self.selection(), extend) {
            (Motion::Left, Some((a, _)), false) => a,
            (Motion::Right, Some((_, b)), false) => b,
            (Motion::Left, ..) => self.prev_stop(self.caret),
            (Motion::Right, ..) => self.next_stop(self.caret),
            (Motion::Home, ..) => 0,
            (Motion::End, ..) => self.chars.len(),
        };
        self.place(to, extend);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.chars.len();
    }

    pub fn selected_text(&self) -> String {
        match self.selection() {
            Some((a, b)) => self.chars[a..b].iter().collect(),
            None => String::new(),
        }
    }

    /// Ctrl+X: quita la selección y la devuelve.
    pub fn cut(&mut self) -> Option<String> {
        let s = self.selected_text();
        self.remove_selection().then_some(s)
    }

    /// Una pulsación del ratón en el carácter `idx`; con `extend` (Mayús)
    /// la selección va desde el ancla.
    pub fn place(&mut self, idx: usize, extend: bool) {
        self.caret = self.snap(idx);
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Arrastrar con el botón pulsado: el cursor sigue al ratón, el ancla se queda.
    pub fn drag_to(&mut self, idx: usize) {
        self.caret = self.snap(idx);
    }

    fn remove_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            return false;
        };
        self.chars.drain(a..b);
        self.caret = a;
        self.anchor = a;
        self.stops = None;
        true
    }
}

/// Dónde puede ir el cursor: en las fronteras de carácter que empiezan un
/// grupo de DirectWrite (`clusters`, el largo de cada uno en UTF-16,
/// `Canvas::text_clusters`), no dentro de un emoji compuesto (❤️, tonos de
/// piel, ZWJ). Los grupos no dependen de la dirección del texto, así que en
/// hebreo o árabe cada letra sigue siendo una parada (D71, D76). Si no cuadran
/// con el texto, todas lo son.
pub fn cluster_starts(text: &str, clusters: &[u16]) -> Vec<bool> {
    let bounds = utf16_boundaries(text);
    let all = vec![true; bounds.len()];
    let mut starts = Vec::with_capacity(clusters.len() + 1);
    let mut at = 0u32;
    starts.push(at);
    for len in clusters {
        at += u32::from(*len);
        starts.push(at);
    }
    if bounds.last() != starts.last() {
        return all;
    }
    bounds.iter().map(|b| starts.binary_search(b).is_ok()).collect()
}

/// Lo que entra en un campo de una línea: los saltos de línea, los
/// separadores de línea y de párrafo (U+2028, U+2029) y los tabuladores
/// pasan a un espacio (`"\r\n"` a uno solo) y los demás caracteres de
/// control se quitan.
pub fn clean(s: &str) -> String {
    s.replace("\r\n", " ")
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// El índice UTF-16 de cada frontera de carácter de `s` (uno más que
/// caracteres): DirectWrite cuenta en UTF-16.
pub fn utf16_boundaries(s: &str) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len() + 1);
    let mut at = 0u32;
    out.push(0);
    for c in s.chars() {
        at += c.len_utf16() as u32;
        out.push(at);
    }
    out
}

/// La frontera de carácter más cercana a `x` (`stops`: la x de cada una).
pub fn index_at_x(stops: &[f32], x: f32) -> usize {
    let mut best = 0;
    for (i, s) in stops.iter().enumerate() {
        if (s - x).abs() < (stops[best] - x).abs() {
            best = i;
        }
    }
    best
}

/// Margen que se deja entre el cursor y el borde al desplazar el texto.
pub const SCROLL_MARGIN: f32 = 8.0;

/// El desplazamiento horizontal que deja el cursor (en `caret_x`) a la vista
/// de un campo de `view_w` con un texto de `content_w`, cambiando lo menos
/// posible desde `scroll`.
pub fn scroll_to_show(caret_x: f32, scroll: f32, view_w: f32, content_w: f32) -> f32 {
    let max = (content_w + SCROLL_MARGIN - view_w).max(0.0);
    let s = if caret_x - scroll > view_w - SCROLL_MARGIN {
        caret_x - view_w + SCROLL_MARGIN
    } else if caret_x - scroll < SCROLL_MARGIN {
        caret_x - SCROLL_MARGIN
    } else {
        scroll
    };
    s.clamp(0.0, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_cleans_newlines_and_respects_max() {
        let mut e = TextEdit::new("", 10);
        assert!(e.insert("uno\r\ndos\tx"));
        assert_eq!(e.text(), "uno dos x");
        assert_eq!(e.caret(), 9);
        assert!(e.insert("abcdef"));
        assert_eq!(e.text(), "uno dos xa");
        assert!(!e.insert("z"));
        assert_eq!(e.text(), "uno dos xa");
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut e = TextEdit::new("hola mundo", 200);
        e.select_all();
        assert!(e.insert("x"));
        assert_eq!(e.text(), "x");
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn shift_arrows_extend_and_plain_arrows_collapse() {
        let mut e = TextEdit::new("abcd", 200);
        e.move_caret(Motion::Left, true);
        e.move_caret(Motion::Left, true);
        assert_eq!(e.selection(), Some((2, 4)));
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 2);
        assert_eq!(e.selection(), None);
        e.move_caret(Motion::Right, true);
        assert_eq!(e.selection(), Some((2, 3)));
        e.move_caret(Motion::Right, false);
        assert_eq!(e.caret(), 3);
        assert_eq!(e.selection(), None);
        e.move_caret(Motion::Home, true);
        assert_eq!(e.selection(), Some((0, 3)));
        e.move_caret(Motion::End, false);
        assert_eq!(e.caret(), 4);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn backspace_and_delete_remove_the_selection_first() {
        let mut e = TextEdit::new("abcd", 200);
        e.place(1, false);
        e.drag_to(3);
        assert!(e.backspace());
        assert_eq!(e.text(), "ad");
        assert_eq!(e.caret(), 1);
        e.move_caret(Motion::End, false);
        assert!(!e.delete());
        assert!(e.backspace());
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn cut_returns_the_selected_text() {
        let mut e = TextEdit::new("hola mundo", 200);
        e.place(0, false);
        e.drag_to(4);
        assert_eq!(e.selected_text(), "hola");
        assert_eq!(e.cut(), Some("hola".to_string()));
        assert_eq!(e.text(), " mundo");
        assert_eq!(e.cut(), None);
    }

    #[test]
    fn shift_click_extends_from_the_anchor() {
        let mut e = TextEdit::new("abcdef", 200);
        e.place(1, false);
        e.place(4, true);
        assert_eq!(e.selection(), Some((1, 4)));
        e.place(2, false);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn set_text_moves_the_caret_to_the_end() {
        let mut e = TextEdit::new("hola", 200);
        e.select_all();
        e.set_text("xy");
        assert_eq!(e.text(), "xy");
        assert_eq!(e.caret(), 2);
        assert_eq!(e.selection(), None);
    }

    #[test]
    fn new_cuts_to_max_and_cleans() {
        let e = TextEdit::new("a\nbcdef", 4);
        assert_eq!(e.text(), "a bc");
        assert_eq!(e.len(), 4);
        assert!(!e.is_empty());
        assert_eq!(clean("x\u{7}y\r\nz"), "xy z");
    }

    #[test]
    fn utf16_boundaries_count_surrogate_pairs() {
        assert_eq!(utf16_boundaries("a😀b"), vec![0, 1, 3, 4]);
        assert_eq!(utf16_boundaries(""), vec![0]);
        assert_eq!(utf16_boundaries("ñ"), vec![0, 1]);
    }

    #[test]
    fn index_at_x_picks_the_nearest_boundary() {
        let stops = [0.0, 10.0, 20.0, 30.0];
        assert_eq!(index_at_x(&stops, -5.0), 0);
        assert_eq!(index_at_x(&stops, 4.0), 0);
        assert_eq!(index_at_x(&stops, 6.0), 1);
        assert_eq!(index_at_x(&stops, 26.0), 3);
        assert_eq!(index_at_x(&stops, 99.0), 3);
    }

    #[test]
    fn scroll_keeps_the_caret_in_view() {
        assert_eq!(scroll_to_show(50.0, 0.0, 100.0, 300.0), 0.0);
        assert_eq!(scroll_to_show(150.0, 0.0, 100.0, 300.0), 58.0);
        // Dentro de la vista y lejos de los bordes: no se mueve.
        assert_eq!(scroll_to_show(100.0, 58.0, 100.0, 300.0), 58.0);
        // A 2 px del borde izquierdo: vuelve lo justo para dejar el margen.
        assert_eq!(scroll_to_show(60.0, 58.0, 100.0, 300.0), 52.0);
        assert_eq!(scroll_to_show(20.0, 58.0, 100.0, 300.0), 12.0);
        for caret in [0.0, 40.0, 80.0] {
            assert_eq!(scroll_to_show(caret, 30.0, 100.0, 80.0), 0.0);
        }
    }

    #[test]
    fn cursor_skips_the_inside_of_a_cluster() {
        // "a" y "❤️" (corazón + selector de variante): la frontera 2 cae dentro
        // del emoji: DirectWrite da dos grupos, de 1 y 2 unidades UTF-16.
        let stops = cluster_starts("a\u{2764}\u{FE0F}", &[1, 2]);
        assert_eq!(stops, vec![true, true, false, true]);
        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 1);
        e.move_caret(Motion::Right, true);
        assert_eq!(e.selection(), Some((1, 3)));

        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        assert!(e.backspace());
        assert_eq!(e.text(), "a");

        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(stops.clone());
        e.place(2, false);
        assert_eq!(e.caret(), 1);
        e.drag_to(2);
        assert_eq!(e.caret(), 1);
        assert!(e.delete());
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn right_to_left_letters_are_one_stop_each() {
        // En hebreo la x de las fronteras baja; cada letra es su propio grupo.
        let text = "Call \u{05D0}\u{05DE}\u{05D0} now";
        assert_eq!(cluster_starts(text, &[1; 12]), vec![true; 13]);
        let mut e = TextEdit::new("\u{05E9}\u{05DC}\u{05D5}\u{05DD}", 200);
        e.set_stops(cluster_starts(&e.text(), &[1, 1, 1, 1]));
        assert!(e.backspace());
        assert_eq!(e.text(), "\u{05E9}\u{05DC}\u{05D5}");
    }

    #[test]
    fn clusters_count_utf16_units() {
        // 😀 son dos unidades UTF-16 y un solo carácter: un grupo de 2.
        assert_eq!(cluster_starts("a\u{1F600}b", &[1, 2, 1]), vec![true; 4]);
        // Una familia ZWJ (mujer, ZWJ, niña): 5 unidades, 3 caracteres, un grupo.
        assert_eq!(cluster_starts("\u{1F469}\u{200D}\u{1F467}", &[5]), vec![true, false, false, true]);
        // Grupos que no cuadran con el texto (DirectWrite falló): todo vale.
        assert_eq!(cluster_starts("ab", &[]), vec![true; 3]);
        assert_eq!(cluster_starts("ab", &[1, 5]), vec![true; 3]);
        assert_eq!(cluster_starts("", &[]), vec![true]);
    }

    #[test]
    fn stops_are_dropped_after_an_edit() {
        let mut e = TextEdit::new("a\u{2764}\u{FE0F}", 200);
        e.set_stops(cluster_starts("a\u{2764}\u{FE0F}", &[1, 2]));
        assert!(e.insert("b"));
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 3);
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 2);
        // Una lista de fronteras de otro largo no vale.
        e.set_stops(vec![true; 2]);
        e.move_caret(Motion::Left, false);
        assert_eq!(e.caret(), 1);
    }

    #[test]
    fn line_and_paragraph_separators_become_spaces() {
        assert_eq!(clean("a\u{2028}b\u{2029}c"), "a b c");
    }
}
