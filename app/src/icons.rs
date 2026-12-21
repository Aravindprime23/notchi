//! Vector icons drawn on a 24×24 grid as SVG path data (original artwork).
//!
//! Stroked parts use a 2-unit round-capped stroke; filled parts are solid.
//! Geometry is parsed once and cached by [`crate::gfx::Gfx`].
// Lo que aún no se usa lo usarán los planes siguientes (Música, Shelf, ajustes).
#![allow(dead_code)]

pub const STROKE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Music,
    Lyrics,
    Timer,
    Coffee,
    Tray,
    ListChecks,
    Check,
    CheckCircle,
    Circle,
    Plus,
    Minus,
    Close,
    Clipboard,
    Copy,
    Calendar,
    Clock,
    Battery,
    Bolt,
    Bluetooth,
    Headphones,
    Volume,
    VolumeLow,
    VolumeMute,
    Pin,
    PinFill,
    Folder,
    File,
    Trash,
    Undo,
    Reset,
    Sliders,
    Open,
    /// The header's Settings button.
    Gear,
    /// Una gota de agua: la página Water.
    Drop,
    /// Chevrones: las flechas de página.
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    /// ⤢: abrir el planificador.
    Expand,
    /// ⤡: cerrarlo.
    Collapse,
    /// Wi-Fi: Internet de vuelta.
    Wifi,
    /// Wi-Fi tachada: sin Internet.
    WifiOff,
    /// Sol: el HUD de brillo.
    Sun,
    /// Teclado: el HUD de idioma.
    Keyboard,
    /// Ratón y mando: la batería de los dispositivos (dibujo propio).
    Mouse,
    Gamepad,
    /// ⇪: el HUD de Bloq Mayús.
    CapsLock,
    /// Las secciones de la ventana de ajustes (D108): pantalla, paleta,
    /// cuatro cuadros (páginas), campana (avisos), la cara de la mascota e "i".
    Monitor,
    Palette,
    Grid,
    Bell,
    Face,
    Info,
}

pub struct Part {
    pub d: &'static str,
    pub fill: bool,
}

const fn s(d: &'static str) -> Part {
    Part { d, fill: false }
}

const fn f(d: &'static str) -> Part {
    Part { d, fill: true }
}

const CIRCLE_9: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0";
const SPEAKER: &str = "M4 9.5h3l4.5-4v13L7 14.5H4z";
const WIFI_ARCS: [&str; 3] = [
    "M2.5 9.2a14 14 0 0 1 19 0",
    "M5.8 12.6a9.3 9.3 0 0 1 12.4 0",
    "M9.1 16a4.6 4.6 0 0 1 5.8 0",
];
const WIFI_DOT: &str = "M10.7 19.3a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0";

/// Builds a `&'static [Part]` (const-promoted so it can be returned).
macro_rules! p {
    ($($part:expr),* $(,)?) => {{
        const PARTS: &[Part] = &[$($part),*];
        PARTS
    }};
}

pub fn parts(icon: Icon) -> &'static [Part] {
    use Icon::*;
    match icon {
        Play => p![f("M8 5.6v12.8a1.1 1.1 0 0 0 1.7.93l10-6.4a1.1 1.1 0 0 0 0-1.86l-10-6.4A1.1 1.1 0 0 0 8 5.6z")],
        Pause => p![
            f("M7.2 5h1.6a1.2 1.2 0 0 1 1.2 1.2v11.6a1.2 1.2 0 0 1-1.2 1.2H7.2A1.2 1.2 0 0 1 6 17.8V6.2A1.2 1.2 0 0 1 7.2 5z"),
            f("M15.2 5h1.6a1.2 1.2 0 0 1 1.2 1.2v11.6a1.2 1.2 0 0 1-1.2 1.2h-1.6a1.2 1.2 0 0 1-1.2-1.2V6.2A1.2 1.2 0 0 1 15.2 5z"),
        ],
        Next => p![
            f("M4.5 6.3v11.4a.9.9 0 0 0 1.4.74l8.3-5.7a.9.9 0 0 0 0-1.48L5.9 5.56a.9.9 0 0 0-1.4.74z"),
            f("M17 5.5h1.6a.9.9 0 0 1 .9.9v11.2a.9.9 0 0 1-.9.9H17a.9.9 0 0 1-.9-.9V6.4a.9.9 0 0 1 .9-.9z"),
        ],
        Prev => p![
            f("M19.5 6.3v11.4a.9.9 0 0 1-1.4.74l-8.3-5.7a.9.9 0 0 1 0-1.48l8.3-5.7a.9.9 0 0 1 1.4.74z"),
            f("M5.4 5.5H7a.9.9 0 0 1 .9.9v11.2a.9.9 0 0 1-.9.9H5.4a.9.9 0 0 1-.9-.9V6.4a.9.9 0 0 1 .9-.9z"),
        ],
        Music => p![s("M9 18V5.5l11-2V16"), s("M3 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0"), s("M14 16a3 3 0 1 0 6 0a3 3 0 1 0-6 0")],
        Lyrics => p![
            s("M5.5 4h13A1.5 1.5 0 0 1 20 5.5v10a1.5 1.5 0 0 1-1.5 1.5H10l-4 3.5V17h-.5A1.5 1.5 0 0 1 4 15.5v-10A1.5 1.5 0 0 1 5.5 4z"),
            s("M8 8.5h8"),
            s("M8 12h5"),
        ],
        Timer => p![s("M4 13a8 8 0 1 0 16 0a8 8 0 1 0-16 0"), s("M12 9v4l2.5 2.5"), s("M10 2.5h4"), s("M19 5.5l1.5 1.5")],
        Coffee => p![
            s("M5 9h11v5a5 5 0 0 1-5 5h-1a5 5 0 0 1-5-5z"),
            s("M16 10.5h1.5a2.5 2.5 0 0 1 0 5H16"),
            s("M8.5 3.5V6"),
            s("M12 3.5V6"),
        ],
        Tray => p![
            s("M4 13l2.4-7.2a1.6 1.6 0 0 1 1.5-1.1h8.2a1.6 1.6 0 0 1 1.5 1.1L20 13"),
            s("M4 13v5a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5"),
            s("M4 13h4.5l1.5 2.5h4l1.5-2.5H20"),
        ],
        ListChecks => p![
            s("M11 6h9"),
            s("M11 12h9"),
            s("M11 18h9"),
            s("M3.5 6l1.6 1.6L8 4.7"),
            s("M3.5 12l1.6 1.6L8 10.7"),
            s("M4 18h3"),
        ],
        Check => p![s("M5 12.5l4.5 4.5L19 7.5")],
        CheckCircle => p![s(CIRCLE_9), s("M8 12.3l2.8 2.8L16.3 9.5")],
        Circle => p![s(CIRCLE_9)],
        Plus => p![s("M12 5v14"), s("M5 12h14")],
        Minus => p![s("M5 12h14")],
        Close => p![s("M6.5 6.5l11 11"), s("M17.5 6.5l-11 11")],
        Clipboard => p![
            s("M9 3.5h6a1 1 0 0 1 1 1V6a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1z"),
            s("M16 5h1.5A1.5 1.5 0 0 1 19 6.5v13a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-13A1.5 1.5 0 0 1 6.5 5H8"),
        ],
        Copy => p![
            s("M9.5 8.5h9A1.5 1.5 0 0 1 20 10v9.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 8 19.5V10a1.5 1.5 0 0 1 1.5-1.5z"),
            s("M16 8.5v-3A1.5 1.5 0 0 0 14.5 4h-9A1.5 1.5 0 0 0 4 5.5V15a1.5 1.5 0 0 0 1.5 1.5H8"),
        ],
        Calendar => p![
            s("M5.5 5h13A1.5 1.5 0 0 1 20 6.5v12a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-12A1.5 1.5 0 0 1 5.5 5z"),
            s("M4 10h16"),
            s("M8.5 3v4"),
            s("M15.5 3v4"),
        ],
        Clock => p![s(CIRCLE_9), s("M12 7.5V12l3 2")],
        Battery => p![s("M4.5 7h12A1.5 1.5 0 0 1 18 8.5v7a1.5 1.5 0 0 1-1.5 1.5h-12A1.5 1.5 0 0 1 3 15.5v-7A1.5 1.5 0 0 1 4.5 7z"), s("M21 10.5v3")],
        Bolt => p![f("M13.4 2.5L5 13.6h6.2l-1.3 7.9L19 10.4h-6.3z")],
        Bluetooth => p![s("M7 7.5l10 9L12 21V3l5 4.5-10 9")],
        Headphones => p![
            s("M4 18v-5a8 8 0 0 1 16 0v5"),
            s("M4 15.5A1.5 1.5 0 0 1 5.5 14H7a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1H5.5A1.5 1.5 0 0 1 4 19z"),
            s("M20 15.5a1.5 1.5 0 0 0-1.5-1.5H17a1 1 0 0 0-1 1v4.5a1 1 0 0 0 1 1h1.5A1.5 1.5 0 0 0 20 19z"),
        ],
        Volume => p![s(SPEAKER), s("M15 9a4 4 0 0 1 0 6"), s("M17.8 6.5a7.5 7.5 0 0 1 0 11")],
        VolumeLow => p![s(SPEAKER), s("M15 9a4 4 0 0 1 0 6")],
        VolumeMute => p![s(SPEAKER), s("M16 9.5l5 5"), s("M21 9.5l-5 5")],
        Pin => p![s("M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z"), s("M12 14v6")],
        PinFill => p![f("M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z"), s("M12 14v6")],
        Folder => p![s("M3.5 7.5A1.5 1.5 0 0 1 5 6h4l2 2h8a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z")],
        File => p![s("M7.5 3H14l5 5v11.5a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 6 19.5v-15A1.5 1.5 0 0 1 7.5 3z"), s("M14 3v5h5")],
        Trash => p![
            s("M4 7h16"),
            s("M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2"),
            s("M6.5 7l.9 12a1.5 1.5 0 0 0 1.5 1.4h6.2a1.5 1.5 0 0 0 1.5-1.4L17.5 7"),
        ],
        Undo => p![s("M9 14L4.5 9.5 9 5"), s("M4.5 9.5H14a5.5 5.5 0 0 1 0 11h-3")],
        Reset => p![s("M4 12a8 8 0 1 0 2.4-5.7"), s("M4 4v4.5h4.5")],
        Sliders => p![
            s("M4 6h10M18 6h2M16 4v4"),
            s("M4 12h4M12 12h8M10 10v4"),
            s("M4 18h12M20 18h.01M18 16v4"),
        ],
        Open => p![s("M14 4h6v6"), s("M20 4l-9 9"), s("M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10")],
        // Eight teeth (tops on r 9.5, valleys on r 7) around a hole. The outline
        // starts at a tooth's corner, not mid-curve, so its closing join can't spike.
        Drop => p![f("M12 2.8s6.6 7 6.6 11.8a6.6 6.6 0 0 1-13.2 0C5.4 9.8 12 2.8 12 2.8z")],
        ChevronLeft => p![s("M14.5 6l-6 6 6 6")],
        Expand => p![s("M14 4h6v6"), s("M20 4l-6 6"), s("M10 20H4v-6"), s("M4 20l6-6")],
        Collapse => p![s("M14 4v6h6"), s("M20 4l-6 6"), s("M4 14h6v6"), s("M4 20l6-6")],
        ChevronRight => p![s("M9.5 6l6 6-6 6")],
        ChevronUp => p![s("M6 14.5l6-6 6 6")],
        ChevronDown => p![s("M6 9.5l6 6 6-6")],
        Wifi => p![s(WIFI_ARCS[0]), s(WIFI_ARCS[1]), s(WIFI_ARCS[2]), f(WIFI_DOT)],
        WifiOff => p![s(WIFI_ARCS[0]), s(WIFI_ARCS[1]), s(WIFI_ARCS[2]), f(WIFI_DOT), s("M4 3.5l16 17")],
        Sun => p![
            s("M8 12a4 4 0 1 0 8 0a4 4 0 1 0-8 0"),
            s("M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2"),
            s("M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"),
        ],
        Keyboard => p![
            s("M4.5 6h15A1.5 1.5 0 0 1 21 7.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 16.5v-9A1.5 1.5 0 0 1 4.5 6z"),
            s("M7 10h.01M10.5 10h.01M14 10h.01M17 10h.01"),
            s("M8 14h8"),
        ],
        CapsLock => p![s("M12 4l7 7.5h-4V15H9v-3.5H5z"), s("M9 19h6")],
        Mouse => p![s("M12 3a5.5 5.5 0 0 1 5.5 5.5v7a5.5 5.5 0 0 1-11 0v-7A5.5 5.5 0 0 1 12 3z"), s("M6.5 10h11M12 3v7")],
        Gamepad => p![
            s("M7.5 7.5h9a4.5 4.5 0 0 1 4.5 4.5v2a3 3 0 0 1-5.3 1.9L14.4 14H9.6l-1.3 1.9A3 3 0 0 1 3 14v-2a4.5 4.5 0 0 1 4.5-4.5z"),
            s("M8 10.5v3M6.5 12h3"),
            s("M15.5 11h.01M17.5 13h.01"),
        ],
        Monitor => p![
            s("M4.5 4.5h15A1.5 1.5 0 0 1 21 6v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 15V6a1.5 1.5 0 0 1 1.5-1.5z"),
            s("M12 16.5v4"),
            s("M8.5 20.5h7"),
        ],
        Palette => p![
            s("M12 3a9 9 0 0 0 0 18c1.1 0 1.8-.7 1.8-1.6c0-.5-.2-.9-.5-1.2c-.3-.3-.5-.7-.5-1.2c0-.9.8-1.7 1.7-1.7h2A4.5 4.5 0 0 0 21 10.8C21 6.5 17 3 12 3z"),
            f("M6.2 12a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
            f("M8.7 7.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
            f("M13.7 7.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0"),
        ],
        Grid => p![
            s("M5 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z"),
            s("M15 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z"),
            s("M5 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z"),
            s("M15 14h4a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1z"),
        ],
        Bell => p![s("M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15z"), s("M10 20.5a2 2 0 0 0 4 0")],
        Face => p![
            f("M6.6 9.5a1.9 2.4 0 1 0 3.8 0a1.9 2.4 0 1 0-3.8 0"),
            f("M13.6 9.5a1.9 2.4 0 1 0 3.8 0a1.9 2.4 0 1 0-3.8 0"),
            s("M8.5 16a5 5 0 0 0 7 0"),
        ],
        Info => p![
            s("M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0"),
            s("M12 11v5.5"),
            f("M10.9 7.8a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0-2.2 0"),
        ],
        Gear => p![
            s("M10.25 5.22L10.43 2.63A9.5 9.5 0 0 1 13.57 2.63L13.75 5.22A7 7 0 0 1 15.55 5.97L17.52 4.27A9.5 9.5 0 0 1 19.73 6.48L18.03 8.45A7 7 0 0 1 18.78 10.25L21.37 10.43A9.5 9.5 0 0 1 21.37 13.57L18.78 13.75A7 7 0 0 1 18.03 15.55L19.73 17.52A9.5 9.5 0 0 1 17.52 19.73L15.55 18.03A7 7 0 0 1 13.75 18.78L13.57 21.37A9.5 9.5 0 0 1 10.43 21.37L10.25 18.78A7 7 0 0 1 8.45 18.03L6.48 19.73A9.5 9.5 0 0 1 4.27 17.52L5.97 15.55A7 7 0 0 1 5.22 13.75L2.63 13.57A9.5 9.5 0 0 1 2.63 10.43L5.22 10.25A7 7 0 0 1 5.97 8.45L4.27 6.48A9.5 9.5 0 0 1 6.48 4.27L8.45 5.97A7 7 0 0 1 10.25 5.22Z"),
            s("M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0"),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[Icon] = &[
        Icon::Play,
        Icon::Pause,
        Icon::Next,
        Icon::Prev,
        Icon::Music,
        Icon::Lyrics,
        Icon::Timer,
        Icon::Coffee,
        Icon::Tray,
        Icon::ListChecks,
        Icon::Check,
        Icon::CheckCircle,
        Icon::Circle,
        Icon::Plus,
        Icon::Minus,
        Icon::Close,
        Icon::Clipboard,
        Icon::Copy,
        Icon::Calendar,
        Icon::Clock,
        Icon::Battery,
        Icon::Bolt,
        Icon::Bluetooth,
        Icon::Headphones,
        Icon::Volume,
        Icon::VolumeLow,
        Icon::VolumeMute,
        Icon::Pin,
        Icon::PinFill,
        Icon::Folder,
        Icon::File,
        Icon::Trash,
        Icon::Undo,
        Icon::Reset,
        Icon::Sliders,
        Icon::Open,
        Icon::Gear,
        Icon::Drop,
        Icon::ChevronLeft,
        Icon::Expand,
        Icon::Collapse,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::ChevronDown,
        Icon::Wifi,
        Icon::WifiOff,
        Icon::Sun,
        Icon::Keyboard,
        Icon::Mouse,
        Icon::Gamepad,
        Icon::CapsLock,
        Icon::Monitor,
        Icon::Palette,
        Icon::Grid,
        Icon::Bell,
        Icon::Face,
        Icon::Info,
    ];

    #[test]
    fn every_icon_parses() {
        for &i in ALL {
            for p in parts(i) {
                notchi_core::svgpath::parse(p.d).unwrap_or_else(|e| panic!("{i:?}: {}", e.0));
            }
        }
    }
}
