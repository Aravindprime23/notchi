//! Estado de batería y carga (`GetSystemPowerStatus`) y avisos de cambio.

use crate::state::PowerState;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Power::{GetSystemPowerStatus, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;

pub fn query() -> PowerState {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return PowerState::default();
    }
    from_status(s.BatteryFlag, s.BatteryLifePercent, s.ACLineStatus)
}

/// `BatteryFlag`: 128 = sin batería, 255 = desconocido, bit 8 = cargando.
/// `ACLineStatus`: 1 = cargador enchufado (0 sin él, 255 desconocido).
pub fn from_status(flag: u8, percent: u8, ac_line: u8) -> PowerState {
    let has_battery = flag != 128 && flag != 255 && percent <= 100;
    PowerState {
        has_battery,
        percent: has_battery.then_some(percent),
        charging: has_battery && (flag & 8) != 0,
        ac_online: ac_line == 1,
    }
}

/// Pide a Windows que envíe `WM_POWERBROADCAST` a `hwnd` cuando cambie la
/// fuente de energía o el porcentaje de batería.
pub fn register(hwnd: HWND) {
    unsafe {
        for guid in [&GUID_ACDC_POWER_SOURCE, &GUID_BATTERY_PERCENTAGE_REMAINING] {
            if let Err(e) = RegisterPowerSettingNotification(HANDLE(hwnd.0), guid, DEVICE_NOTIFY_WINDOW_HANDLE) {
                crate::pwarn!("RegisterPowerSettingNotification failed: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_line_is_the_charger_not_the_charge_bit() {
        // Cargador puesto y batería llena: Windows apaga el bit de "cargando"
        // (o lo enciende y apaga con un límite de carga al 80 %), pero el
        // cargador sigue enchufado.
        let full = from_status(1, 100, 1);
        assert!(full.ac_online && !full.charging);
        let charging = from_status(1 | 8, 64, 1);
        assert!(charging.ac_online && charging.charging);
        let battery = from_status(1, 64, 0);
        assert!(!battery.ac_online && !battery.charging);
        // ACLineStatus 255: desconocido, como sin cargador.
        assert!(!from_status(1, 64, 255).ac_online);
    }

    #[test]
    fn battery_flags_decode() {
        assert_eq!(
            from_status(128, 255, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(255, 255, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(1, 70, 0),
            PowerState {
                has_battery: true,
                percent: Some(70),
                charging: false,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(8 | 1, 70, 0),
            PowerState {
                has_battery: true,
                percent: Some(70),
                charging: true,
                ac_online: false
            }
        );
        assert_eq!(
            from_status(0, 101, 0),
            PowerState {
                has_battery: false,
                percent: None,
                charging: false,
                ac_online: false
            }
        );
    }
}
