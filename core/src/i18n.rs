//! El idioma de la interfaz: español o inglés (D147, spec
//! `superpowers/specs/2026-12-21-ingles-y-espanol-design.md`).
//!
//! Cada texto lleva sus dos versiones donde se usa, con [`t!`] o [`tf!`]:
//! el compilador no deja escribir una sin la otra. El idioma activo es uno
//! para todo el proceso; los tests lo cambian solo en su hilo con
//! [`scoped`], porque corren en paralelo.

use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// Los idiomas de la interfaz. En `settings.json` se llama `language`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    En,
    Es,
}

impl Lang {
    /// El nombre del idioma en su propio idioma, para la lista de Configuración.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Español",
        }
    }

    /// El idioma de una etiqueta BCP 47 o de un código de Rusty Files
    /// (`"es-ES"`, `"es-419"`, `"es"`, `"en-US"`, `"de-DE"`): español si es
    /// cualquier variante de español; inglés si no.
    pub fn from_tag(tag: &str) -> Lang {
        let primary = tag.trim().split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("es") {
            Lang::Es
        } else {
            Lang::En
        }
    }

    /// El formato de texto de DirectWrite.
    pub fn locale(self) -> &'static str {
        match self {
            Lang::En => "en-us",
            Lang::Es => "es-es",
        }
    }
}

const ES: u8 = 0;
const EN: u8 = 1;

/// El idioma de todo el proceso. De serie, español: es el que tenían los
/// textos antes de D147 y el que esperan los tests que ya había.
static ACTIVE: AtomicU8 = AtomicU8::new(ES);

thread_local! {
    /// El de un hilo en concreto, solo para los tests ([`scoped`]).
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// El idioma activo.
pub fn lang() -> Lang {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| if ACTIVE.load(Ordering::Relaxed) == EN { Lang::En } else { Lang::Es })
}

/// Si el idioma activo es el inglés (lo usan las macros).
pub fn is_en() -> bool {
    lang() == Lang::En
}

/// Cambia el idioma de todo el proceso.
pub fn set_lang(l: Lang) {
    ACTIVE.store(if l == Lang::En { EN } else { ES }, Ordering::Relaxed);
}

/// El texto en el idioma activo.
pub fn tr(es: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        es
    }
}

/// Cambia el idioma solo en este hilo mientras viva lo que devuelve.
pub fn scoped(l: Lang) -> Scoped {
    let before = OVERRIDE.with(|o| o.replace(Some(l)));
    Scoped { before }
}

/// Devuelve el hilo a su idioma de antes al soltarse.
pub struct Scoped {
    before: Option<Lang>,
}

impl Drop for Scoped {
    fn drop(&mut self) {
        OVERRIDE.with(|o| o.set(self.before));
    }
}

/// Qué idioma toca (spec, 3): el elegido; si no, el de Rusty Files si fija
/// uno; si no, el de Windows.
pub fn resolve(chosen: Option<Lang>, rusty_files: Option<Lang>, windows: Lang) -> Lang {
    chosen.or(rusty_files).unwrap_or(windows)
}

/// El idioma fijo que tiene Rusty Files en su `settings.toml`, si tiene uno:
/// la línea `language = "es-ES"` de arriba del todo (antes de cualquier
/// `[tabla]`). `"system"`, una línea que falta o un archivo raro dan `None`.
pub fn rusty_files_lang(settings_toml: &str) -> Option<Lang> {
    crate::addon::fixed(crate::addon::rusty_files_value(settings_toml, "language")).map(Lang::from_tag)
}

/// Las opciones de la lista "Idioma" de Configuración, en orden: Sistema,
/// English, Español. Qué posición tiene lo guardado (`language_chosen`,
/// `language`).
pub fn choice_index(chosen: bool, lang: Lang) -> usize {
    match (chosen, lang) {
        (false, _) => 0,
        (true, Lang::En) => 1,
        (true, Lang::Es) => 2,
    }
}

/// Lo que se guarda al elegir la opción `i` de la lista "Idioma":
/// (`language_chosen`, `language`). "Sistema" deja el idioma que hubiera.
pub fn from_choice(i: usize, current: Lang) -> (bool, Lang) {
    match i {
        1 => (true, Lang::En),
        2 => (true, Lang::Es),
        _ => (false, current),
    }
}

/// Un número con decimales como se escribe en el idioma activo: coma en
/// español (`1,5`), punto en inglés (`1.5`).
pub fn decimal(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if is_en() {
        s
    } else {
        s.replace('.', ",")
    }
}

/// Un texto con sus dos versiones que se puede guardar en una constante:
/// `const EMPTY: Text = Text::new("Nada", "Nothing");`. Se escribe con `{}`
/// y se presta como `&str` (`&EMPTY`) en el idioma activo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub es: &'static str,
    pub en: &'static str,
}

impl Text {
    pub const fn new(es: &'static str, en: &'static str) -> Text {
        Text { es, en }
    }

    /// El del idioma activo.
    pub fn get(self) -> &'static str {
        tr(self.es, self.en)
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        self.get()
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.get())
    }
}

/// Un porcentaje como se escribe en el idioma activo: `"50 %"` en español,
/// con espacio (D111), y `"50%"` en inglés.
pub fn percent(n: impl std::fmt::Display) -> String {
    if is_en() {
        format!("{n}%")
    } else {
        format!("{n} %")
    }
}

/// `t!("Español", "English")`: el texto (`&'static str`) en el idioma activo.
#[macro_export]
macro_rules! t {
    ($es:literal, $en:literal $(,)?) => {
        $crate::i18n::tr($es, $en)
    };
}

/// `tf!("{n} elementos", "{n} items")`: `format!` con el texto del idioma
/// activo. Admite los mismos argumentos que `format!` detrás de los dos textos.
#[macro_export]
macro_rules! tf {
    ($es:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_en() {
            format!($en $(, $arg)*)
        } else {
            format!($es $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_spanish_variant_is_spanish_and_the_rest_english() {
        for tag in ["es", "es-ES", "es-419", "ES_mx", " es-AR "] {
            assert_eq!(Lang::from_tag(tag), Lang::Es, "{tag}");
        }
        for tag in ["en-US", "en", "de-DE", "tr", "pt-BR", "", "eses"] {
            assert_eq!(Lang::from_tag(tag), Lang::En, "{tag}");
        }
    }

    #[test]
    fn the_chosen_one_wins_then_rusty_files_then_windows() {
        assert_eq!(resolve(Some(Lang::En), Some(Lang::Es), Lang::Es), Lang::En);
        assert_eq!(resolve(None, Some(Lang::Es), Lang::En), Lang::Es);
        assert_eq!(resolve(None, None, Lang::Es), Lang::Es);
        assert_eq!(resolve(None, None, Lang::En), Lang::En);
    }

    #[test]
    fn rusty_files_settings_give_a_language_only_when_it_is_fixed() {
        assert_eq!(rusty_files_lang("theme = \"dark\"\nlanguage = \"es-ES\"\n"), Some(Lang::Es));
        assert_eq!(rusty_files_lang("language=\"de-DE\""), Some(Lang::En));
        assert_eq!(rusty_files_lang("language = \"tr\"\r\n"), Some(Lang::En));
        assert_eq!(rusty_files_lang("language = \"system\""), None);
        assert_eq!(rusty_files_lang("language = \"\""), None);
        assert_eq!(rusty_files_lang("languages = 3\n"), None);
        assert_eq!(rusty_files_lang(""), None);
        // Uno dentro de una tabla no es el idioma de la app.
        assert_eq!(rusty_files_lang("[viewer]\nlanguage = \"es\"\n"), None);
    }

    #[test]
    fn scoped_changes_only_this_thread_and_comes_back() {
        assert_eq!(lang(), Lang::Es, "de serie, español");
        {
            let _en = scoped(Lang::En);
            assert_eq!(t!("Hola", "Hello"), "Hello");
            let n = 3;
            assert_eq!(tf!("{n} elementos", "{n} items"), "3 items");
            assert_eq!(tf!("{} de {}", "{} of {}", 1, 2), "1 of 2");
            std::thread::spawn(|| assert_eq!(lang(), Lang::Es, "otro hilo no lo ve"))
                .join()
                .unwrap();
        }
        assert_eq!(t!("Hola", "Hello"), "Hola");
    }

    #[test]
    fn a_text_constant_follows_the_language() {
        const HI: Text = Text::new("Hola", "Hello");
        fn takes(s: &str) -> String {
            s.to_string()
        }
        assert_eq!(takes(&HI), "Hola");
        assert_eq!(format!("{HI}!"), "Hola!");
        let _en = scoped(Lang::En);
        assert_eq!(takes(&HI), "Hello");
        assert_eq!(HI.get(), "Hello");
    }

    #[test]
    fn decimals_use_a_comma_in_spanish_and_a_point_in_english() {
        assert_eq!(decimal(1.5, 1), "1,5");
        let _en = scoped(Lang::En);
        assert_eq!(decimal(1.5, 1), "1.5");
        assert_eq!(decimal(2.0, 0), "2");
        assert_eq!(percent(50), "50%");
        drop(_en);
        assert_eq!(percent(50), "50 %");
    }

    #[test]
    fn the_language_list_round_trips() {
        assert_eq!(choice_index(false, Lang::En), 0);
        assert_eq!(choice_index(true, Lang::En), 1);
        assert_eq!(choice_index(true, Lang::Es), 2);
        for (i, l) in [(1, Lang::En), (2, Lang::Es)] {
            let (chosen, lang) = from_choice(i, Lang::Es);
            assert_eq!((chosen, lang), (true, l));
            assert_eq!(choice_index(chosen, lang), i);
        }
        assert_eq!(from_choice(0, Lang::Es), (false, Lang::Es));
    }

    #[test]
    fn each_language_names_itself() {
        assert_eq!(Lang::En.native_name(), "English");
        assert_eq!(Lang::Es.native_name(), "Español");
        assert_eq!(Lang::Es.locale(), "es-es");
    }
}
