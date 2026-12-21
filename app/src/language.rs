//! Qué idioma habla la interfaz (D147): el elegido en Configuración o, con
//! "Sistema", el de Rusty Files si fija uno y si no el de Windows. Se decide
//! al arrancar y cada vez que cambia la elección; nada lo vigila mientras.

use notchi_core::i18n::{self, Lang};
use std::sync::atomic::{AtomicU8, Ordering};
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

/// El idioma que daría "Sistema", para enseñarlo en la lista ("Sistema
/// (Español)"). 0: español, 1: inglés.
static SYSTEM: AtomicU8 = AtomicU8::new(0);

/// El idioma de la interfaz de Windows.
fn windows_lang() -> Lang {
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    if n <= 1 {
        return Lang::En;
    }
    Lang::from_tag(&String::from_utf16_lossy(&buf[..n as usize - 1]))
}

/// El idioma fijo de Rusty Files, si está instalado y tiene uno: el de su
/// `settings.toml` o el `--lang` con que abrió Notchi (D149).
fn rusty_files_lang() -> Option<Lang> {
    crate::addon::rusty_files_setting("language").map(|code| Lang::from_tag(&code))
}

/// El idioma que daría "Sistema" ahora.
pub fn system() -> Lang {
    if SYSTEM.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Es
    }
}

/// Decide el idioma con estos ajustes y lo pone en toda la app.
pub fn apply(chosen: bool, lang: Lang) -> Lang {
    let rf = rusty_files_lang();
    let win = windows_lang();
    let sys = i18n::resolve(None, rf, win);
    SYSTEM.store(u8::from(sys == Lang::En), Ordering::Relaxed);
    let l = i18n::resolve(chosen.then_some(lang), rf, win);
    i18n::set_lang(l);
    pinfo!(
        "language: {l:?} ({})",
        if chosen {
            "chosen in settings"
        } else if rf.is_some() {
            "from Rusty Files"
        } else {
            "from Windows"
        }
    );
    l
}
