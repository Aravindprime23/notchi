//! La skin de Rusty Files (D157): como complemento y con el interruptor
//! encendido, Notchi sigue a Rusty Files del todo. Su tema decide el claro u
//! oscuro; su fondo (`backdrop`), el estilo: cristal es el Líquido, con los
//! deslizadores de su cristal (`hg_*`); acrílico, el Esmerilado; Mica y
//! sólido, el Claro o el Clásico. Su énfasis pinta el azul de los acentos.
//! Los ajustes propios del estilo y del cristal se guardan sin usarse.
//!
//! El énfasis se elige como lo elige Rusty Files (`theme.rs`): el `accent`
//! del tema de la tienda que tenga puesto, si lo trae; si no, el color que el
//! usuario eligió en su Configuración (`accent_color`), y si no, la paleta de
//! énfasis de Windows (`Explorer\Accent\AccentPalette`). En oscuro usa el tono
//! claro (`light2`) y en claro el oscuro (`dark1`), como su paleta.

use crate::geom::{palette, Color};
use crate::glass_prefs::{GlassMode, GlassPrefs, BLUR, LENS, SATURATION, SEE_THROUGH};
use crate::settings::Style;
use crate::settings_theme::SettingsColors;

/// El énfasis de Rusty Files sin color de Windows: el de Fluent.
pub const DEFAULT_DARK: u32 = 0x60CDFF;
pub const DEFAULT_LIGHT: u32 = 0x005FB8;

/// Un color como lo escribe Rusty Files: `#1A2B3C`, `1a2b3c`, el corto
/// `#abc` o, en un `theme.toml`, `#RRGGBBAA` (el alfa no cuenta aquí).
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        8 => u32::from_str_radix(&t[..6], 16).ok(),
        3 => {
            let d: Vec<u32> = t.chars().filter_map(|c| c.to_digit(16)).collect();
            Some(((d[0] * 17) << 16) | ((d[1] * 17) << 8) | (d[2] * 17))
        }
        _ => None,
    }
}

/// Los siete tonos de `AccentPalette` (ocho RGBA seguidos en el registro;
/// el octavo no se usa). `None` si el valor es más corto.
pub fn palette_shades(raw: &[u8]) -> Option<[u32; 7]> {
    if raw.len() < 28 {
        return None;
    }
    let mut shades = [0u32; 7];
    for (i, s) in shades.iter_mut().enumerate() {
        let c = &raw[i * 4..i * 4 + 4];
        *s = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32;
    }
    Some(shades)
}

/// Los tonos que Rusty Files saca de un color propio: tres hacia el blanco,
/// el color y tres hacia el negro.
pub fn shades_from(base: u32) -> [u32; 7] {
    let base = base & 0xFF_FFFF;
    [
        mix(base, 0xFF_FFFF, 0.54),
        mix(base, 0xFF_FFFF, 0.36),
        mix(base, 0xFF_FFFF, 0.18),
        base,
        mix(base, 0, 0.15),
        mix(base, 0, 0.30),
        mix(base, 0, 0.45),
    ]
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
    let one = |s: u32| ((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round() as u32).min(255) << s;
    one(16) | one(8) | one(0)
}

/// El `accent` del lado que toca (`[dark]` o `[light]`) de un `theme.toml`
/// de Rusty Files. Solo se mira esa tabla; un valor que no es un color no
/// cuenta.
pub fn theme_accent(theme_toml: &str, dark: bool) -> Option<u32> {
    let want = if dark { "dark" } else { "light" };
    let mut inside = false;
    for line in theme_toml.lines() {
        let l = line.trim();
        if let Some(table) = l.strip_prefix('[') {
            inside = table.split(']').next().map(str::trim) == Some(want);
            continue;
        }
        if !inside {
            continue;
        }
        let Some(rest) = l.strip_prefix("accent") else { continue };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        // El valor entre comillas; lo que va detrás (un comentario) no cuenta.
        let value = value.trim();
        let value = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or(""),
            _ => value.split_whitespace().next().unwrap_or(""),
        };
        return parse_hex(value);
    }
    None
}

/// El énfasis de Rusty Files en ese lado: el del tema de la tienda, el
/// propio del usuario o el de Windows, en ese orden; el de Fluent si no hay
/// ninguno.
pub fn accent(dark: bool, from_theme: Option<u32>, own: Option<u32>, windows: Option<[u32; 7]>) -> u32 {
    if let Some(c) = from_theme {
        return c;
    }
    match own.map(shades_from).or(windows) {
        Some(s) if dark => s[1],
        Some(s) => s[4],
        None if dark => DEFAULT_DARK,
        None => DEFAULT_LIGHT,
    }
}

/// El énfasis para el notch. Sus acentos llevan contenido blanco encima
/// (`palette::ON_ACCENT`: el botón de la música, las píldoras), así que en
/// oscuro usa el tono base, no el claro de la Configuración, que con blanco
/// encima no se lee; en claro, el oscuro, como Rusty Files. Sin ningún color,
/// el azul de siempre de Notchi.
pub fn notch_accent(dark: bool, from_theme: Option<u32>, own: Option<u32>, windows: Option<[u32; 7]>) -> u32 {
    if let Some(c) = from_theme {
        return c;
    }
    match own.map(shades_from).or(windows) {
        Some(s) if dark => s[3],
        Some(s) => s[4],
        None if dark => NOTCHI_BLUE,
        None => DEFAULT_LIGHT,
    }
}

/// `palette::BLUE` como número.
pub const NOTCHI_BLUE: u32 = 0x0A84FF;

/// Los deslizadores del cristal de Rusty Files (`hg_frost`, `hg_tint`,
/// `hg_refraction`, `hg_saturation`), de 0 a 100; `None` si no están.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HyperGlass {
    pub frost: Option<u8>,
    pub tint: Option<u8>,
    pub refraction: Option<u8>,
    pub saturation: Option<u8>,
}

/// Sus valores de serie (`HG_DEFAULT` de Rusty Files): con ellos, el cristal
/// de Notchi queda como el suyo de serie.
pub const HG_DEFAULT: [u8; 4] = [52, 50, 67, 62];

/// El estilo del notch para el fondo de Rusty Files (`backdrop`): `glass`,
/// el Líquido; `acrylic`, el Esmerilado; el resto (`mica`, `micaalt`,
/// `solid`, uno desconocido), sólido: el Claro en claro y el Clásico en oscuro.
pub fn style_for(backdrop: &str, dark: bool) -> Style {
    match backdrop {
        "glass" => Style::Liquid,
        "acrylic" => Style::Frost,
        _ if dark => Style::Classic,
        _ => Style::Light,
    }
}

/// Los ajustes del cristal de `style` con los de Rusty Files: su lado, y sus
/// deslizadores relativos a los de serie (el de serie de Rusty Files da el de
/// serie de Notchi). El tinte es lo contrario de lo que se ve detrás. Lo que
/// Rusty Files no tiene (filo, dispersión, sombra, fluidez) queda de serie.
pub fn glass_for(style: Style, dark: bool, hg: HyperGlass) -> GlassPrefs {
    let k = |v: Option<u8>, d: u8| v.map_or(1.0, |v| f32::from(v.min(100)) / f32::from(d));
    let mut p = GlassPrefs::defaults(style);
    p.mode = glass_mode(dark);
    p.blur = BLUR.clamp(k(hg.frost, HG_DEFAULT[0]));
    p.see_through = SEE_THROUGH.clamp(1.0 - (1.0 - p.see_through) * k(hg.tint, HG_DEFAULT[1]));
    p.lens = LENS.clamp(p.lens * k(hg.refraction, HG_DEFAULT[2]));
    p.saturation = SATURATION.clamp(p.saturation * k(hg.saturation, HG_DEFAULT[3]));
    p
}

/// Lo que se lee de Rusty Files para pintar: su lado, el estilo y el cristal
/// de su fondo, y su énfasis, el de la Configuración ([`accent`]) y el del
/// notch ([`notch_accent`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    pub dark: bool,
    pub style: Style,
    pub glass: GlassPrefs,
    pub accent: u32,
    pub notch_accent: u32,
}

/// El énfasis tal como lo deja Rusty Files: el de su tema de la tienda, el
/// elegido y la paleta de Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accents {
    pub from_theme: Option<u32>,
    pub own: Option<u32>,
    pub windows: Option<[u32; 7]>,
}

impl Skin {
    pub fn new(dark: bool, backdrop: &str, hg: HyperGlass, a: Accents) -> Self {
        let style = style_for(backdrop, dark);
        Self {
            dark,
            style,
            glass: glass_for(style, dark, hg),
            accent: accent(dark, a.from_theme, a.own, a.windows),
            notch_accent: notch_accent(dark, a.from_theme, a.own, a.windows),
        }
    }
}

/// Si el `theme_folder` de Rusty Files es un nombre de carpeta y nada más:
/// Rusty Files solo lee temas de su carpeta `themes`, nunca una ruta.
pub fn theme_folder_ok(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

/// El texto de un `theme.toml`: UTF-8 (con o sin BOM) o UTF-16 con BOM, como
/// lo acepta Rusty Files.
pub fn toml_text(bytes: &[u8]) -> Option<String> {
    let units = |be: bool| -> Vec<u16> {
        bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| if be { u16::from_be_bytes(*p) } else { u16::from_le_bytes(*p) })
            .collect()
    };
    match bytes {
        [0xFF, 0xFE, ..] => String::from_utf16(&units(false)).ok(),
        [0xFE, 0xFF, ..] => String::from_utf16(&units(true)).ok(),
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(str::to_string),
        _ => std::str::from_utf8(bytes).ok().map(str::to_string),
    }
}

/// El modo del cristal con el lado de Rusty Files: siempre el suyo, nunca
/// Automático.
pub fn glass_mode(dark: bool) -> GlassMode {
    if dark {
        GlassMode::Dark
    } else {
        GlassMode::Light
    }
}

/// `c` con el énfasis en lugar del azul de Notchi (`palette::BLUE`), con su
/// mismo alfa. Los demás colores no cambian: el verde, el rojo, los de las
/// páginas tienen significado propio.
pub fn with_accent(c: Color, accent: Color) -> Color {
    let b = palette::BLUE;
    if c.r == b.r && c.g == b.g && c.b == b.b {
        accent.with_alpha(c.a)
    } else {
        c
    }
}

/// Los colores de la Configuración con el énfasis de Rusty Files: la
/// sección elegida y el interruptor encendido.
pub fn settings_colors(base: &SettingsColors, accent: u32) -> SettingsColors {
    SettingsColors {
        selected: Color::hex(accent),
        on: Color::hex(accent),
        ..*base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_reads_as_rusty_files_writes_it() {
        assert_eq!(parse_hex("#F7630C"), Some(0xF7630C));
        assert_eq!(parse_hex("f7630c"), Some(0xF7630C));
        assert_eq!(parse_hex("#abc"), Some(0xAABBCC));
        assert_eq!(parse_hex("#F7630C80"), Some(0xF7630C));
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("naranja"), None);
        assert_eq!(parse_hex("#12345"), None);
    }

    #[test]
    fn the_registry_palette_gives_seven_shades() {
        let mut raw = Vec::new();
        for i in 0..8u8 {
            raw.extend_from_slice(&[i, i + 1, i + 2, 0]);
        }
        let s = palette_shades(&raw).unwrap();
        assert_eq!(s[0], 0x000102);
        assert_eq!(s[6], 0x060708);
        assert_eq!(palette_shades(&raw[..20]), None);
    }

    #[test]
    fn own_colour_shades_go_towards_white_and_black() {
        let s = shades_from(0x0078D4);
        assert_eq!(s[3], 0x0078D4);
        assert_eq!(s[0] >> 16, (0xFF as f32 * 0.54).round() as u32);
        assert!(s[4] < 0x0078D4 && s[6] < s[4]);
        assert_eq!(shades_from(0xFF00_0000 | 0x123456)[3], 0x123456);
    }

    #[test]
    fn a_store_theme_accent_is_read_from_its_side() {
        let toml = "font = \"Segoe UI\"\n[dark]\ntext = \"#FFFFFF\"\naccent = \"#FF8800\" # naranja\n[light]\naccent = '#0055AA'\n";
        assert_eq!(theme_accent(toml, true), Some(0xFF8800));
        assert_eq!(theme_accent(toml, false), Some(0x0055AA));
        assert_eq!(theme_accent("[dark]\naccent = \"#FF8800\"\n", false), None);
        assert_eq!(theme_accent("[dark]\naccent_text = \"#000000\"\n", true), None);
        assert_eq!(theme_accent("accent = \"#FF8800\"\n", true), None);
        assert_eq!(theme_accent("[dark]\naccent = \"rojo\"\n", true), None);
    }

    #[test]
    fn the_accent_is_picked_like_rusty_files_does() {
        let win = [0xA, 0xB, 0xC, 0xD, 0xE, 0xF, 0x10];
        // el tema de la tienda manda
        assert_eq!(accent(true, Some(0x112233), Some(0x445566), Some(win)), 0x112233);
        // luego el color propio, en su tono claro u oscuro
        assert_eq!(accent(true, None, Some(0x0078D4), Some(win)), shades_from(0x0078D4)[1]);
        assert_eq!(accent(false, None, Some(0x0078D4), Some(win)), shades_from(0x0078D4)[4]);
        // luego Windows
        assert_eq!(accent(true, None, None, Some(win)), 0xB);
        assert_eq!(accent(false, None, None, Some(win)), 0xE);
        // y si no hay nada, el de Fluent
        assert_eq!(accent(true, None, None, None), DEFAULT_DARK);
        assert_eq!(accent(false, None, None, None), DEFAULT_LIGHT);
    }

    #[test]
    fn the_notch_accent_keeps_white_readable() {
        let win = [0xA, 0xB, 0xC, 0xD, 0xE, 0xF, 0x10];
        assert_eq!(notch_accent(true, None, None, Some(win)), 0xD, "en oscuro, el tono base");
        assert_eq!(notch_accent(false, None, None, Some(win)), 0xE, "en claro, el oscuro");
        assert_eq!(notch_accent(true, Some(0x112233), None, Some(win)), 0x112233);
        assert_eq!(notch_accent(true, None, None, None), NOTCHI_BLUE);
        assert_eq!(Color::hex(NOTCHI_BLUE), palette::BLUE);
        let own = Accents {
            own: Some(0x0078D4),
            ..Default::default()
        };
        let s = Skin::new(true, "mica", HyperGlass::default(), own);
        assert_eq!(s.accent, shades_from(0x0078D4)[1]);
        assert_eq!(s.notch_accent, 0x0078D4);
        assert!(s.dark);
    }

    #[test]
    fn a_theme_is_a_folder_name_and_nothing_else() {
        assert!(theme_folder_ok("Nord"));
        for bad in ["", ".", "..", "..\\x", "C:x", "\\\\host\\share", "a/b"] {
            assert!(!theme_folder_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn theme_text_in_utf8_or_utf16() {
        assert_eq!(toml_text(b"accent = 1").as_deref(), Some("accent = 1"));
        assert_eq!(toml_text(b"\xEF\xBB\xBFa").as_deref(), Some("a"));
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("añ".encode_utf16().flat_map(|u| u.to_le_bytes()))
            .collect();
        assert_eq!(toml_text(&le).as_deref(), Some("añ"));
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain("a".encode_utf16().flat_map(|u| u.to_be_bytes()))
            .collect();
        assert_eq!(toml_text(&be).as_deref(), Some("a"));
        assert_eq!(toml_text(&[0xC3, 0x28]), None);
    }

    #[test]
    fn the_backdrop_of_rusty_files_picks_the_style() {
        assert_eq!(style_for("glass", true), Style::Liquid);
        assert_eq!(style_for("glass", false), Style::Liquid);
        assert_eq!(style_for("acrylic", false), Style::Frost);
        for b in ["mica", "micaalt", "solid", "", "otro"] {
            assert_eq!(style_for(b, true), Style::Classic, "{b} en oscuro");
            assert_eq!(style_for(b, false), Style::Light, "{b} en claro");
        }
        assert_eq!(glass_mode(true), GlassMode::Dark);
        assert_eq!(glass_mode(false), GlassMode::Light);
    }

    #[test]
    fn rusty_files_glass_sliders_drive_notchis_glass() {
        let serie = GlassPrefs::defaults(Style::Liquid);
        // Sin deslizadores, o con los de serie de Rusty Files: el de serie de Notchi, con su lado.
        let hg_serie = HyperGlass {
            frost: Some(52),
            tint: Some(50),
            refraction: Some(67),
            saturation: Some(62),
        };
        for hg in [HyperGlass::default(), hg_serie] {
            let g = glass_for(Style::Liquid, false, hg);
            assert_eq!(g.mode, GlassMode::Light);
            assert!((g.blur - serie.blur).abs() < 1e-6);
            assert!((g.see_through - serie.see_through).abs() < 1e-6);
            assert!((g.lens - serie.lens).abs() < 1e-6);
            assert!((g.saturation - serie.saturation).abs() < 1e-6);
            assert_eq!(g.rim, serie.rim);
            assert_eq!(g.freeze_in_rest, serie.freeze_in_rest);
        }
        // Más escarcha, más desenfoque; más tinte, menos se ve detrás; sin refracción, sin lupa.
        let g = glass_for(
            Style::Liquid,
            true,
            HyperGlass {
                frost: Some(100),
                tint: Some(100),
                refraction: Some(0),
                saturation: Some(0),
            },
        );
        assert_eq!(g.mode, GlassMode::Dark);
        assert!(g.blur > serie.blur && g.blur <= BLUR.max);
        assert!(g.see_through < serie.see_through && g.see_through >= SEE_THROUGH.min);
        assert_eq!(g.lens, LENS.min);
        assert_eq!(g.saturation, SATURATION.min);
        // Un valor por encima de 100 cuenta como 100.
        let over = glass_for(
            Style::Liquid,
            true,
            HyperGlass {
                frost: Some(250),
                ..Default::default()
            },
        );
        let top = glass_for(
            Style::Liquid,
            true,
            HyperGlass {
                frost: Some(100),
                ..Default::default()
            },
        );
        assert_eq!(over.blur, top.blur);
    }

    #[test]
    fn a_skin_puts_it_all_together() {
        let a = Accents {
            own: Some(0xF7630C),
            ..Default::default()
        };
        let s = Skin::new(false, "acrylic", HyperGlass::default(), a);
        assert_eq!(s.style, Style::Frost);
        assert_eq!(s.glass.mode, GlassMode::Light);
        assert_eq!(s.accent, accent(false, None, Some(0xF7630C), None));
        let s = Skin::new(true, "mica", HyperGlass::default(), Accents::default());
        assert_eq!((s.style, s.accent, s.notch_accent), (Style::Classic, DEFAULT_DARK, NOTCHI_BLUE));
    }

    #[test]
    fn only_notchis_blue_takes_the_accent() {
        let accent = Color::hex(0xFF8800);
        assert_eq!(with_accent(palette::BLUE, accent), accent);
        assert_eq!(with_accent(palette::BLUE.with_alpha(0.3), accent), accent.with_alpha(0.3));
        for c in [palette::GREEN, palette::RED, palette::WATER, Color::white(1.0), palette::ON_ACCENT] {
            assert_eq!(with_accent(c, accent), c);
        }
    }

    #[test]
    fn settings_take_the_accent_and_keep_the_rest() {
        let c = settings_colors(&crate::settings_theme::DARK, 0xFF8800);
        assert_eq!(c.selected, Color::hex(0xFF8800));
        assert_eq!(c.on, Color::hex(0xFF8800));
        assert_eq!(c.window, crate::settings_theme::DARK.window);
        assert_eq!(c.accent_text, crate::settings_theme::DARK.accent_text);
    }
}
