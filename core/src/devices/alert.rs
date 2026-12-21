//! El aviso de batería baja (spec 6.4): una vez por bajada, rearmado al
//! cargar por encima del umbral más `REARM_MARGIN`.

use super::{Device, DeviceId};
use std::collections::BTreeSet;

/// Puntos por encima del umbral que hay que subir para volver a avisar.
pub const REARM_MARGIN: u8 = 5;

#[derive(Default)]
pub struct LowBatteryWatch {
    warned: BTreeSet<DeviceId>,
}

impl LowBatteryWatch {
    /// true = sacar el aviso ahora. `quiet`: la calma tras suspensión.
    pub fn observe(&mut self, d: &Device, threshold: u8, quiet: bool) -> bool {
        let Some(b) = d.battery else {
            return false;
        };
        if b.percent >= threshold.saturating_add(REARM_MARGIN) {
            self.warned.remove(&d.id);
            return false;
        }
        let low = b.percent <= threshold && b.charging != Some(true) && !d.asleep;
        if !low || quiet || self.warned.contains(&d.id) {
            return false;
        }
        self.warned.insert(d.id.clone());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Battery, DeviceKind, Source};

    fn dev(pct: u8, charging: Option<bool>, asleep: bool) -> Device {
        Device {
            id: DeviceId("ctr:g".into()),
            name: "Ratón".into(),
            kind: DeviceKind::Mouse,
            battery: Some(Battery { percent: pct, charging }),
            asleep,
            seen_s: 0.0,
            source: Source::Vendor,
        }
    }

    #[test]
    fn first_low_reading_alerts() {
        let mut w = LowBatteryWatch::default();
        assert!(w.observe(&dev(10, None, false), 15, false));
    }

    #[test]
    fn oscillation_alerts_once() {
        let mut w = LowBatteryWatch::default();
        let seq = [(15, true), (16, false), (15, false), (20, false), (15, true)];
        for (pct, want) in seq {
            assert_eq!(w.observe(&dev(pct, None, false), 15, false), want, "{pct}");
        }
    }

    #[test]
    fn charging_never_alerts() {
        let mut w = LowBatteryWatch::default();
        assert!(!w.observe(&dev(10, Some(true), false), 15, false));
        assert!(w.observe(&dev(10, Some(false), false), 15, false));
    }

    #[test]
    fn asleep_reading_never_alerts() {
        let mut w = LowBatteryWatch::default();
        assert!(!w.observe(&dev(10, None, true), 15, false));
        assert!(w.observe(&dev(10, None, false), 15, false));
    }

    #[test]
    fn quiet_defers() {
        let mut w = LowBatteryWatch::default();
        assert!(!w.observe(&dev(10, None, false), 15, true));
        assert!(w.observe(&dev(10, None, false), 15, false));
    }

    #[test]
    fn unknown_battery_never_alerts() {
        let mut w = LowBatteryWatch::default();
        let mut d = dev(10, None, false);
        d.battery = None;
        assert!(!w.observe(&d, 15, false));
    }
}
