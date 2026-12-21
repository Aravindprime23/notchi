//! Logitech HID++ en el servicio (spec de dispositivos, 5.4; D138): las
//! colecciones de fabricante 0xFF00 de Logitech (corta, uso 1; larga, uso 2),
//! qué protocolo de batería tiene cada ranura y su lectura. Los mensajes son
//! los de `core::devices::hidpp`.

use super::hid::{self, HidHandle, HidInfo};
use notchi_core::devices::hidpp::{
    self, Reply, FN_NAME_CHUNK, FN_NAME_COUNT, FN_NAME_TYPE, FN_STATUS, FN_UNIFIED_STATUS, FN_VOLTAGE, F_BATTERY_STATUS, F_DEVICE_NAME,
    F_UNIFIED, F_VOLTAGE, REG_BATTERY_MILEAGE, REG_BATTERY_STATUS,
};
use notchi_core::devices::schedule::QUERY_TIMEOUT_MS;
use notchi_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const LOGITECH: u16 = 0x046D;
/// El índice de un dispositivo conectado directo (o del propio receptor).
const DIRECT: u8 = 0xFF;
/// Error de HID++ 1.0 "subid no válido": el dispositivo existe y es 1.0.
const ERR_INVALID_SUBID: u8 = 0x01;

/// Lo que contestó la raíz a "¿dónde está la característica?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    Found(u8),
    Absent,
    Hidpp10,
    NoDevice,
}

/// El protocolo de batería de una ranura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotProto {
    Unified(u8),
    Status(u8),
    Voltage(u8),
    Hidpp10,
    None,
}

/// Prueba 0x1004, luego 0x1000 y luego 0x1001; un error de HID++ 1.0 dice
/// que es un dispositivo antiguo, y nada o "no conectado", que no hay nadie.
pub fn choose(mut probe: impl FnMut(u16) -> Probe) -> SlotProto {
    match probe(F_UNIFIED) {
        Probe::Found(i) => return SlotProto::Unified(i),
        Probe::Hidpp10 => return SlotProto::Hidpp10,
        Probe::NoDevice => return SlotProto::None,
        Probe::Absent => {}
    }
    if let Probe::Found(i) = probe(F_BATTERY_STATUS) {
        return SlotProto::Status(i);
    }
    if let Probe::Found(i) = probe(F_VOLTAGE) {
        return SlotProto::Voltage(i);
    }
    SlotProto::None
}

#[derive(Clone)]
struct Slot {
    proto: SlotProto,
    name: String,
    kind: DeviceKind,
}

/// Lo aprendido de cada colección corta (por ruta) y de cada ranura.
#[derive(Default)]
pub struct Logitech {
    known: HashMap<Vec<u16>, HashMap<u8, Slot>>,
}

fn same_interface(a: &HidInfo, b: &HidInfo) -> bool {
    let base = |s: &str| s.split("&COL").next().unwrap_or(s).to_uppercase();
    base(&a.instance_id) == base(&b.instance_id)
}

struct Link {
    short: HidHandle,
    long: Option<HidHandle>,
}

impl Link {
    /// Envía `req` y espera su respuesta (`hidpp::is_reply_to`) por la corta
    /// o por la larga.
    fn exchange(&self, req: &[u8; 7]) -> Option<Vec<u8>> {
        self.short.write_raw(req, QUERY_TIMEOUT_MS)?;
        let deadline = Instant::now() + Duration::from_millis(QUERY_TIMEOUT_MS as u64);
        while Instant::now() < deadline {
            for h in std::iter::once(&self.short).chain(self.long.as_ref()) {
                if let Some(r) = h.read(25) {
                    if hidpp::is_reply_to(req, &r) {
                        return Some(r);
                    }
                }
            }
        }
        None
    }

    fn probe(&self, dev: u8, feature: u16) -> Probe {
        let r = self.exchange(&hidpp::get_feature(dev, feature));
        let Some(r) = r else { return Probe::NoDevice };
        match hidpp::parse(&r) {
            Reply::Answer { params, .. } => hidpp::feature_index(params).map_or(Probe::Absent, Probe::Found),
            Reply::Error { hidpp10: true, .. } if r.get(5) == Some(&ERR_INVALID_SUBID) => Probe::Hidpp10,
            Reply::Error { hidpp10: false, .. } => Probe::Absent,
            _ => Probe::NoDevice,
        }
    }

    fn call(&self, dev: u8, index: u8, func: u8, params: &[u8]) -> Option<Vec<u8>> {
        let r = self.exchange(&hidpp::request(dev, index, func, params))?;
        Some(r[4..].to_vec())
    }

    fn register(&self, dev: u8, reg: u8) -> Option<Vec<u8>> {
        let r = self.exchange(&hidpp::hidpp10_get_register(dev, reg))?;
        Some(r[4..].to_vec())
    }

    fn battery(&self, dev: u8, proto: SlotProto) -> Option<Battery> {
        match proto {
            SlotProto::Unified(i) => hidpp::unified(&self.call(dev, i, FN_UNIFIED_STATUS, &[])?),
            SlotProto::Status(i) => hidpp::status(&self.call(dev, i, FN_STATUS, &[])?),
            SlotProto::Voltage(i) => hidpp::voltage(&self.call(dev, i, FN_VOLTAGE, &[])?),
            SlotProto::Hidpp10 => self
                .register(dev, REG_BATTERY_MILEAGE)
                .and_then(|p| hidpp::hidpp10_battery(REG_BATTERY_MILEAGE, &p))
                .or_else(|| {
                    let p = self.register(dev, REG_BATTERY_STATUS)?;
                    hidpp::hidpp10_battery(REG_BATTERY_STATUS, &p)
                }),
            SlotProto::None => None,
        }
    }

    /// El nombre y el tipo (0x0005), si el dispositivo los da.
    fn name_and_kind(&self, dev: u8) -> (String, DeviceKind) {
        let Probe::Found(i) = self.probe(dev, F_DEVICE_NAME) else {
            return (String::new(), DeviceKind::Other);
        };
        let kind = self
            .call(dev, i, FN_NAME_TYPE, &[])
            .and_then(|p| p.first().copied())
            .map_or(DeviceKind::Other, hidpp::device_kind);
        let len = self.call(dev, i, FN_NAME_COUNT, &[]).and_then(|p| p.first().copied()).unwrap_or(0) as usize;
        let mut name = Vec::with_capacity(len);
        while name.len() < len.min(64) {
            let Some(chunk) = self.call(dev, i, FN_NAME_CHUNK, &[name.len() as u8]) else {
                break;
            };
            let take = (len - name.len()).min(chunk.len());
            if take == 0 {
                break;
            }
            name.extend_from_slice(&chunk[..take]);
        }
        (String::from_utf8_lossy(&name).trim().to_string(), kind)
    }
}

impl Logitech {
    /// Una lectura por ranura con protocolo de batería, y si hubo alguna.
    pub fn round(&mut self, infos: &[HidInfo]) -> (Vec<DeviceReading>, bool) {
        let is = |i: &HidInfo, usage: u16| {
            let c = &i.collection;
            c.vid == LOGITECH && c.usage_page == 0xFF00 && c.usage == usage
        };
        self.known.retain(|path, _| infos.iter().any(|i| &i.path == path));
        let mut out = Vec::new();
        for short in infos.iter().filter(|i| is(i, 0x0001)) {
            let long = infos.iter().find(|i| is(i, 0x0002) && same_interface(i, short));
            let Some(sh) = hid::open(short, false) else { continue };
            let link = Link {
                short: sh,
                long: long.and_then(|l| hid::open(l, false)),
            };
            let slots = self.known.entry(short.path.clone()).or_default();
            // 0xFF: si contesta como HID++ 1.0 es el receptor y los
            // dispositivos van en las ranuras 1 a 6.
            let direct = slots
                .entry(DIRECT)
                .or_insert_with(|| Slot {
                    proto: choose(|f| link.probe(DIRECT, f)),
                    name: String::new(),
                    kind: DeviceKind::Other,
                })
                .proto;
            let devs: Vec<u8> = if direct == SlotProto::Hidpp10 {
                (1..=6).collect()
            } else {
                vec![DIRECT]
            };
            for dev in devs {
                let slot = match slots.get(&dev) {
                    Some(s) if s.proto != SlotProto::None => s.clone(),
                    _ => {
                        // Una ranura vacía se vuelve a mirar en cada ronda.
                        let proto = choose(|f| link.probe(dev, f));
                        if proto == SlotProto::None {
                            slots.insert(
                                dev,
                                Slot {
                                    proto,
                                    name: String::new(),
                                    kind: DeviceKind::Other,
                                },
                            );
                            continue;
                        }
                        let (name, kind) = link.name_and_kind(dev);
                        let s = Slot { proto, name, kind };
                        slots.insert(dev, s.clone());
                        s
                    }
                };
                let battery = link.battery(dev, slot.proto);
                let id = match &short.container {
                    Some(g) => DeviceId::container(g, Some(dev)),
                    None => DeviceId::hid(short.collection.vid, short.collection.pid, Some(dev)),
                };
                let name = if slot.name.is_empty() {
                    short.product.clone().unwrap_or_else(|| "Logitech".into())
                } else {
                    slot.name.clone()
                };
                out.push(DeviceReading {
                    id,
                    source: Source::Vendor,
                    name,
                    kind: slot.kind,
                    battery,
                    asleep: battery.is_none(),
                });
            }
        }
        let polled = !out.is_empty();
        (out, polled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_in_order() {
        let answers = |m: &'static [(u16, Probe)]| move |f: u16| m.iter().find(|(k, _)| *k == f).map_or(Probe::Absent, |(_, p)| *p);
        assert_eq!(choose(answers(&[(F_UNIFIED, Probe::Found(6))])), SlotProto::Unified(6));
        assert_eq!(choose(answers(&[(F_BATTERY_STATUS, Probe::Found(4))])), SlotProto::Status(4));
        assert_eq!(choose(answers(&[(F_VOLTAGE, Probe::Found(5))])), SlotProto::Voltage(5));
        assert_eq!(choose(answers(&[(F_UNIFIED, Probe::Hidpp10)])), SlotProto::Hidpp10);
        assert_eq!(choose(answers(&[(F_UNIFIED, Probe::NoDevice)])), SlotProto::None);
        assert_eq!(choose(answers(&[])), SlotProto::None);
    }
}
