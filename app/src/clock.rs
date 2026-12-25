//! Relojes: segundos monotónicos para animación y temporizadores, hora local para mostrar.

use notchi_core::datetime::{civil_from_days, LocalDateTime};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx;

static START: OnceLock<Instant> = OnceLock::new();

/// Segundos monotónicos desde el arranque del proceso.
pub fn mono() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[allow(dead_code)] // usado por planes posteriores
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Tics de 100 ns desde 1601-01-01 UTC (FILETIME de Windows / DateTime de WinRT).
pub fn filetime_now() -> i64 {
    let unix_100ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64 / 100)
        .unwrap_or(0);
    unix_100ns + 116_444_736_000_000_000
}

/// Segundos (con fracción) desde 1970-01-01 UTC: el reloj de pared, que sigue
/// contando mientras el PC duerme (el Pomodoro lo usa, D44).
pub fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn local_now() -> LocalDateTime {
    from_system(&unsafe { GetLocalTime() })
}

/// Segundos Unix → hora del PC, con el horario de verano de esa fecha (no el
/// de ahora). Si Windows no sabe, en UTC.
pub fn local_from_unix(secs: i64) -> LocalDateTime {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    let utc = SYSTEMTIME {
        wYear: y.clamp(1601, 30_827) as u16,
        wMonth: m as u16,
        wDay: d as u16,
        wHour: (s / 3600) as u16,
        wMinute: (s / 60 % 60) as u16,
        wSecond: (s % 60) as u16,
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    match unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local) } {
        Ok(()) => from_system(&local),
        Err(_) => from_system(&utc),
    }
}

fn from_system(st: &SYSTEMTIME) -> LocalDateTime {
    LocalDateTime {
        year: st.wYear as i32,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
    }
}
