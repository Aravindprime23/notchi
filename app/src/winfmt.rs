//! Hora y fecha con el formato del usuario de Windows (12/24 h, idioma,
//! orden de día y mes), vía `GetTimeFormatEx` y `GetDateFormatEx`.

use notchi_core::datetime::LocalDateTime;
use notchi_core::i18n::{self, Lang};
use notchi_core::settings::{DateFormat, TimeFormat};
use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, GetUserDefaultLocaleName, DATE_AUTOLAYOUT, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS,
    LOCALE_SMONTHDAY, TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};

/// `LOCALE_NAME_USER_DEFAULT` es un puntero nulo: el locale del usuario.
const USER_LOCALE: PCWSTR = PCWSTR::null();

thread_local! {
    /// El idioma del locale del usuario de Windows (se lee una vez).
    static USER_LANG: std::cell::OnceCell<Lang> = const { std::cell::OnceCell::new() };
}

/// El locale con el que se formatean la hora y la fecha (D147): el del
/// usuario si habla el idioma de la interfaz (conserva sus preferencias, como
/// el orden de día y mes de su región); si no, uno de ese idioma, para que
/// una interfaz en inglés no enseñe "martes, 3 de noviembre".
fn locale() -> PCWSTR {
    let ui = i18n::lang();
    let user = USER_LANG.with(|c| {
        *c.get_or_init(|| {
            let mut buf = [0u16; 85];
            let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
            utf16_to_string(&buf, n).map_or(Lang::En, |s| Lang::from_tag(&s))
        })
    });
    match ui {
        _ if ui == user => USER_LOCALE,
        Lang::En => windows::core::w!("en-US"),
        Lang::Es => windows::core::w!("es-ES"),
    }
}

fn systemtime(t: &LocalDateTime) -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: t.year as u16,
        wMonth: t.month as u16,
        wDayOfWeek: t.weekday() as u16,
        wDay: t.day as u16,
        wHour: t.hour as u16,
        wMinute: t.minute as u16,
        wSecond: t.second as u16,
        wMilliseconds: 0,
    }
}

fn utf16_to_string(buf: &[u16], len: i32) -> Option<String> {
    // `len` cuenta el terminador nulo.
    let n = len.max(0) as usize;
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n - 1]))
}

/// El minuto de `t`: la hora y la fecha formateadas solo cambian con él.
type MinuteKey = (i32, u8, u8, u8, u8, Lang);

fn minute_key(t: &LocalDateTime) -> MinuteKey {
    (t.year, t.month, t.day, t.hour, t.minute, i18n::lang())
}

thread_local! {
    /// Lo último que se formateó, por minuto (O14): la cabecera y el reloj del
    /// notch cerrado lo piden en cada frame (8 por segundo con el ecualizador,
    /// todo el día) y antes cada uno era una llamada a NLS. Un cambio de
    /// formato en Windows se ve al minuto siguiente.
    static TIME: std::cell::RefCell<Option<(MinuteKey, String)>> = const { std::cell::RefCell::new(None) };
    static DATE: std::cell::RefCell<Option<(MinuteKey, String)>> = const { std::cell::RefCell::new(None) };
    static DATE_LONG: std::cell::RefCell<Option<(MinuteKey, String)>> = const { std::cell::RefCell::new(None) };
    /// El formato con el que se hizo lo que hay en `DATE_LONG`.
    static DATE_LONG_FMT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// El formato con el que se hizo lo que hay en `TIME`.
    static TIME_FMT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

fn cached(
    slot: &'static std::thread::LocalKey<std::cell::RefCell<Option<(MinuteKey, String)>>>,
    t: &LocalDateTime,
    make: impl FnOnce(&LocalDateTime) -> String,
) -> String {
    let key = minute_key(t);
    slot.with(|c| {
        let mut c = c.borrow_mut();
        match c.as_ref() {
            Some((k, s)) if *k == key => s.clone(),
            _ => {
                let s = make(t);
                *c = Some((key, s.clone()));
                s
            }
        }
    })
}

/// La hora sin segundos: como diga Windows ("18:55" o "6:55 PM") o en 24 o
/// 12 horas, con las palabras de AM y PM del idioma de Windows (D128).
pub fn time_short(t: &LocalDateTime, f: TimeFormat) -> String {
    // La caché es por minuto; con otro formato, otro texto.
    let key_fmt = f as u8;
    TIME_FMT.with(|last| {
        if last.get() != key_fmt {
            last.set(key_fmt);
            TIME.with(|c| *c.borrow_mut() = None);
        }
    });
    cached(&TIME, t, |t| format_time(t, f))
}

/// "27/10/2026" o "10/27/2026", según Windows.
pub fn date_short(t: &LocalDateTime) -> String {
    cached(&DATE, t, format_date)
}

/// La fecha del notch cerrado (D126, D128), con las palabras del idioma de
/// Windows: "martes, 3 de noviembre", "mar 3 nov.", "3 de noviembre" o la
/// fecha corta de Windows.
pub fn date_long(t: &LocalDateTime, f: DateFormat) -> String {
    let key_fmt = f as u8;
    DATE_LONG_FMT.with(|last| {
        if last.get() != key_fmt {
            last.set(key_fmt);
            DATE_LONG.with(|c| *c.borrow_mut() = None);
        }
    });
    cached(&DATE_LONG, t, |t| format_date_long(t, f))
}

fn format_date_long(t: &LocalDateTime, f: DateFormat) -> String {
    let st = systemtime(t);
    let get = |picture: PCWSTR| {
        let mut buf = [0u16; 96];
        let n = unsafe {
            GetDateFormatEx(
                locale(),
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&st),
                picture,
                Some(&mut buf),
                PCWSTR::null(),
            )
        };
        utf16_to_string(&buf, n)
    };
    // El patrón de mes y día del idioma ("d' de 'MMMM", "MMMM d").
    let month_day = || {
        let mut pattern = [0u16; 80];
        let n = unsafe { GetLocaleInfoEx(locale(), LOCALE_SMONTHDAY, Some(&mut pattern)) };
        (n > 1).then(|| get(PCWSTR(pattern.as_ptr()))).flatten()
    };
    let made = match f {
        DateFormat::Full => match (get(windows::core::w!("dddd")), month_day()) {
            (Some(w), Some(m)) => Some(format!("{w}, {m}")),
            (_, m) => m,
        },
        DateFormat::Short => get(windows::core::w!("ddd d MMM")),
        DateFormat::DayMonth => month_day(),
        DateFormat::Numeric => None,
    };
    made.unwrap_or_else(|| format_date(t))
}

fn format_time(t: &LocalDateTime, f: TimeFormat) -> String {
    let st = systemtime(t);
    let get = |flags: TIME_FORMAT_FLAGS, picture: PCWSTR| {
        let mut buf = [0u16; 64];
        let n = unsafe { GetTimeFormatEx(locale(), flags, Some(&st), picture, Some(&mut buf)) };
        utf16_to_string(&buf, n)
    };
    let plain = |p: PCWSTR| get(TIME_FORMAT_FLAGS(0), p);
    let fallback = || format!("{:02}:{:02}", t.hour, t.minute);
    match f {
        TimeFormat::System => get(TIME_NOSECONDS, PCWSTR::null()).unwrap_or_else(fallback),
        TimeFormat::H24 => plain(windows::core::w!("HH':'mm")).unwrap_or_else(fallback),
        TimeFormat::H12 => {
            let hm = plain(windows::core::w!("h':'mm")).unwrap_or_else(fallback);
            // Hay regiones sin palabras de AM y PM: entonces, las nuestras.
            let tt = plain(windows::core::w!("tt")).filter(|s| !s.trim().is_empty());
            let tt = tt.unwrap_or_else(|| {
                if t.hour < 12 {
                    notchi_core::t!("a. m.", "AM")
                } else {
                    notchi_core::t!("p. m.", "PM")
                }
                .to_string()
            });
            format!("{hm} {tt}")
        }
    }
}

fn format_date(t: &LocalDateTime) -> String {
    let st = systemtime(t);
    let mut buf = [0u16; 96];
    let n = unsafe {
        GetDateFormatEx(
            locale(),
            ENUM_DATE_FORMATS_FLAGS(DATE_AUTOLAYOUT.0 | DATE_SHORTDATE.0),
            Some(&st),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    utf16_to_string(&buf, n).unwrap_or_else(|| t.day_key())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_date_has_weekday_day_and_month_but_no_year() {
        let t = LocalDateTime {
            year: 2026,
            month: 11,
            day: 3,
            hour: 9,
            minute: 5,
            second: 0,
        };
        let s = date_long(&t, DateFormat::Full);
        assert!(s.contains('3') && s.contains(", "), "{s}");
        assert!(!s.contains("2026"), "sin año: {s}");
        let short = date_long(&t, DateFormat::Short);
        assert!(short.contains('3') && short.len() < s.len(), "{short}");
        let day_month = date_long(&t, DateFormat::DayMonth);
        assert!(s.ends_with(&day_month), "{s} / {day_month}");
        assert!(date_long(&t, DateFormat::Numeric).contains("2026"));
        assert_eq!(
            date_long(&t, DateFormat::Full),
            s,
            "cambiar de formato no deja el anterior en la caché"
        );
    }

    #[test]
    fn time_short_has_no_seconds() {
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let s = time_short(&t, TimeFormat::System);
        assert!(!s.contains(":09"), "{s}");
        assert!(s.contains("55"), "{s}");
        assert_eq!(time_short(&t, TimeFormat::H24), "18:55");
        let twelve = time_short(&t, TimeFormat::H12);
        assert!(twelve.starts_with("6:55 "), "{twelve}");
        assert_eq!(
            time_short(&t, TimeFormat::H24),
            "18:55",
            "cambiar de formato no deja el anterior en la caché"
        );
    }

    #[test]
    fn date_short_names_the_day_and_year() {
        let t = LocalDateTime {
            year: 2026,
            month: 10,
            day: 27,
            hour: 18,
            minute: 55,
            second: 9,
        };
        let s = date_short(&t);
        assert!(s.contains("27"), "{s}");
        assert!(s.contains("26"), "{s}");
    }
}
