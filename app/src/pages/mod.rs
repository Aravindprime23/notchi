//! Las páginas del notch abierto. Cada una dibuja con el `Ui` inmediato y
//! pide efectos con `Command`; nunca llama a servicios.

pub mod clipboard;
pub mod devices;
pub mod header;
pub mod lyrics;
pub mod music;
pub mod planner;
pub mod pomodoro;
pub mod shelf;
pub mod todo;
pub mod water;

use crate::state::AppState;
use crate::ui::Ui;
use notchi_core::geom::{Color, Point, Rect};
use notchi_core::music_layout;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PageKind {
    Music,
    Pomodoro,
    Water,
    Shelf,
    Todo,
    /// La batería de los dispositivos inalámbricos (spec de dispositivos, 6.2).
    Devices,
    /// El historial del portapapeles (D142).
    Clipboard,
}

impl PageKind {
    pub const ALL: [PageKind; 7] = [
        PageKind::Music,
        PageKind::Pomodoro,
        PageKind::Water,
        PageKind::Shelf,
        PageKind::Todo,
        PageKind::Devices,
        PageKind::Clipboard,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    #[cfg(test)]
    pub fn next(self) -> PageKind {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    #[cfg(test)]
    pub fn prev(self) -> PageKind {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// La siguiente página encendida en el orden del usuario, dando la
    /// vuelta (D105, D128).
    pub fn next_on(self, p: &notchi_core::settings::PageToggles) -> PageKind {
        let pages = enabled_pages(p);
        match pages.iter().position(|k| *k == self) {
            Some(i) => pages[(i + 1) % pages.len()],
            None => next_enabled_page(self, p),
        }
    }

    /// La anterior página encendida en el orden del usuario, dando la vuelta
    /// (D105, D128).
    pub fn prev_on(self, p: &notchi_core::settings::PageToggles) -> PageKind {
        let pages = enabled_pages(p);
        let i = pages.iter().position(|k| *k == self);
        match i {
            Some(i) => pages[(i + pages.len() - 1) % pages.len()],
            None => next_enabled_page(self, p),
        }
    }

    #[allow(dead_code)] // sin uso desde que el Shelf sustituyó al último marcador; lo usará la ventana de ajustes
    pub fn title(self) -> &'static str {
        match self {
            PageKind::Music => notchi_core::t!("Música y vídeo", "Music & video"),
            PageKind::Pomodoro => notchi_core::t!("Pomodoro", "Pomodoro"),
            PageKind::Water => notchi_core::t!("Agua", "Water"),
            PageKind::Shelf => notchi_core::t!("Estante", "Shelf"),
            PageKind::Todo => notchi_core::t!("Tareas", "Tasks"),
            PageKind::Devices => notchi_core::t!("Dispositivos", "Devices"),
            PageKind::Clipboard => notchi_core::t!("Portapapeles", "Clipboard"),
        }
    }

    /// Clave estable para guardar la última página.
    pub fn key(self) -> &'static str {
        match self {
            PageKind::Music => "music",
            PageKind::Pomodoro => "pomodoro",
            PageKind::Water => "water",
            PageKind::Shelf => "shelf",
            PageKind::Todo => "todo",
            PageKind::Devices => "devices",
            PageKind::Clipboard => "clipboard",
        }
    }

    pub fn from_key(k: &str) -> Option<PageKind> {
        Self::ALL.iter().copied().find(|p| p.key() == k)
    }
}

/// Alto de la cabecera común (barra de estado) en dp.
pub const HEADER_H: f32 = 36.0;
/// Alto de la fila de puntos de página en dp.
pub const DOTS_H: f32 = 14.0;
/// Alto total de una página abierta en dp (sección 5.5).
pub const PAGE_H: f32 = 140.0;
/// Ancho de una página abierta en dp.
pub const PAGE_W: f32 = 420.0;
/// Ancho del modo Letras en dp.
pub const LYRICS_W: f32 = 520.0;
/// El planificador en dp (spec del planificador, 6.2); se recorta al área
/// de trabajo si no cabe.
pub const PLANNER_W: f32 = 760.0;
pub const PLANNER_H: f32 = 460.0;

/// Alto del contenido bajo la cabecera.
#[allow(dead_code)] // usado por planes posteriores
pub fn height(_kind: PageKind, _st: &AppState) -> f32 {
    PAGE_H - HEADER_H - DOTS_H
}

/// Dibuja la página y atiende su entrada. Cada una dibuja sobre el cuerpo
/// entero con su disposición en constantes.
pub fn draw(kind: PageKind, ui: &mut Ui, st: &mut AppState, body: Rect) {
    match kind {
        PageKind::Music => music::draw(ui, st, body, false),
        PageKind::Pomodoro => pomodoro::draw(ui, st, body),
        PageKind::Water => water::draw(ui, st, body),
        PageKind::Todo => todo::draw(ui, st, body),
        PageKind::Shelf => shelf::draw(ui, st, body),
        PageKind::Devices => devices::draw(ui, st, body),
        PageKind::Clipboard => clipboard::draw(ui, st, body),
    }
}

/// El notch abierto: la página entre la cabecera y los puntos; la cabecera
/// se dibuja después para que sus botones queden encima.
pub fn draw_open(ui: &mut Ui, st: &mut AppState, body: Rect, page: PageKind) {
    draw(page, ui, st, body);
    header::draw(ui, st, body);
}

/// El modo Letras (520 dp): la página Música estrechada a la izquierda, un
/// separador y la columna de letra a la derecha; la cabecera encima.
pub fn draw_lyrics_mode(ui: &mut Ui, st: &mut AppState, body: Rect) {
    music::draw(ui, st, body, true);
    let x = body.x + music_layout::LYRICS_SPLIT_X;
    ui.c.line(
        Point::new(x, body.y + 20.0),
        Point::new(x, body.bottom() - 20.0),
        Color::white(0.12),
        1.0,
    );
    let c = music_layout::LYRICS_COLUMN;
    lyrics::draw(ui, st, Rect::new(body.x + c.x, body.y + c.y, c.w, c.h));
    header::draw(ui, st, body);
}

/// Todas las páginas en el orden que eligió el usuario (D128).
pub fn ordered_pages(p: &notchi_core::settings::PageToggles) -> Vec<PageKind> {
    p.order.0.iter().filter_map(|i| PageKind::ALL.get(*i as usize).copied()).collect()
}

/// Las páginas encendidas, en el orden del usuario (D104, D128).
pub fn enabled_pages(p: &notchi_core::settings::PageToggles) -> Vec<PageKind> {
    ordered_pages(p).into_iter().filter(|k| page_on(*k, p)).collect()
}

fn page_on(k: PageKind, p: &notchi_core::settings::PageToggles) -> bool {
    match k {
        PageKind::Music => p.music,
        PageKind::Pomodoro => p.pomodoro,
        PageKind::Water => p.water,
        PageKind::Shelf => p.shelf,
        PageKind::Todo => p.todo,
        PageKind::Devices => p.devices,
        PageKind::Clipboard => p.clipboard,
    }
}

/// `current` si está encendida; si no, la siguiente encendida en orden
/// circular (al apagar la página en la que está el notch; D104).
pub fn next_enabled_page(current: PageKind, p: &notchi_core::settings::PageToggles) -> PageKind {
    let order = ordered_pages(p);
    let n = order.len();
    let start = order.iter().position(|k| *k == current).unwrap_or(0);
    (0..n)
        .map(|i| order[(start + i) % n])
        .find(|k| page_on(*k, p))
        .unwrap_or(PageKind::Music)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_titles_in_spanish() {
        let t: Vec<&str> = PageKind::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(
            t,
            vec![
                "Música y vídeo",
                "Pomodoro",
                "Agua",
                "Estante",
                "Tareas",
                "Dispositivos",
                "Portapapeles"
            ]
        );
    }

    #[test]
    fn page_titles_in_english() {
        let _en = notchi_core::i18n::scoped(notchi_core::i18n::Lang::En);
        let t: Vec<&str> = PageKind::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(t, ["Music & video", "Pomodoro", "Water", "Shelf", "Tasks", "Devices", "Clipboard"]);
    }

    #[test]
    fn next_enabled_page_skips_the_off_ones() {
        use notchi_core::settings::PageToggles;
        let no_water = PageToggles {
            water: false,
            ..Default::default()
        };
        assert_eq!(next_enabled_page(PageKind::Water, &no_water), PageKind::Shelf);
        assert_eq!(next_enabled_page(PageKind::Music, &no_water), PageKind::Music);
        let only_music = PageToggles {
            music: true,
            pomodoro: false,
            water: false,
            shelf: false,
            todo: false,
            devices: false,
            clipboard: false,
            order: Default::default(),
        };
        assert_eq!(next_enabled_page(PageKind::Todo, &only_music), PageKind::Music);
        assert_eq!(
            enabled_pages(&no_water),
            vec![
                PageKind::Music,
                PageKind::Pomodoro,
                PageKind::Shelf,
                PageKind::Todo,
                PageKind::Clipboard
            ]
        );
        assert_eq!(PageKind::Pomodoro.next_on(&no_water), PageKind::Shelf);
        assert_eq!(PageKind::Shelf.prev_on(&no_water), PageKind::Pomodoro);
        assert_eq!(PageKind::Music.prev_on(&no_water), PageKind::Clipboard);
    }

    #[test]
    fn the_core_page_keys_follow_the_pages() {
        let keys: Vec<&str> = PageKind::ALL.iter().map(|p| p.key()).collect();
        assert_eq!(keys, notchi_core::settings::PAGE_KEYS);
    }

    #[test]
    fn the_users_order_drives_the_dots_and_the_arrows() {
        use notchi_core::settings::{PageOrder, PageToggles};
        let p = PageToggles {
            water: false,
            order: PageOrder::from_keys(&["todo", "shelf", "water", "music"]),
            ..Default::default()
        };
        assert_eq!(
            enabled_pages(&p),
            vec![
                PageKind::Todo,
                PageKind::Shelf,
                PageKind::Music,
                PageKind::Pomodoro,
                PageKind::Clipboard
            ]
        );
        assert_eq!(PageKind::Todo.next_on(&p), PageKind::Shelf);
        assert_eq!(PageKind::Shelf.next_on(&p), PageKind::Music, "salta el agua, apagada");
        assert_eq!(PageKind::Todo.prev_on(&p), PageKind::Clipboard, "da la vuelta");
        assert_eq!(
            next_enabled_page(PageKind::Water, &p),
            PageKind::Music,
            "la siguiente tras el agua en su orden"
        );
    }

    #[test]
    fn page_order_wraps() {
        assert_eq!(PageKind::Todo.next(), PageKind::Devices);
        assert_eq!(PageKind::Devices.next(), PageKind::Clipboard);
        assert_eq!(PageKind::Clipboard.next(), PageKind::Music);
        assert_eq!(PageKind::Music.prev(), PageKind::Clipboard);
        assert_eq!(PageKind::ALL.len(), 7);
        assert_eq!(PageKind::Music.next(), PageKind::Pomodoro);
    }

    #[test]
    fn keys_round_trip() {
        for p in PageKind::ALL {
            assert_eq!(PageKind::from_key(p.key()), Some(p));
        }
        assert_eq!(PageKind::from_key("nope"), None);
    }
}
