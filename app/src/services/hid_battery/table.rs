//! Una ronda de lecturas: para cada colección HID, qué se le pregunta (una
//! fila de la tabla, el uso estándar de batería o nada) y qué contesta.
//! Lo que se decide por colección se guarda por ruta, así que en las rondas
//! siguientes solo se abren las que tienen algo que leer.

use super::hid::{self, BatteryCap, HidInfo};
use notchi_core::devices::schedule::QUERY_TIMEOUT_MS;
use notchi_core::devices::table::{find, parse_charge, parse_level, scale_battery, Charge, Row};
use notchi_core::devices::{Battery, DeviceId, DeviceKind, DeviceReading, Source};
use std::collections::HashMap;

enum Plan {
    Row(&'static Row),
    Standard(Vec<BatteryCap>),
    Nothing,
}

#[derive(Default)]
pub struct Reader {
    plans: HashMap<Vec<u16>, Plan>,
}

/// El id de un dispositivo: su contenedor PnP si lo tiene.
fn id_of(info: &HidInfo) -> DeviceId {
    match &info.container {
        Some(g) => DeviceId::container(g, None),
        None => DeviceId::hid(info.collection.vid, info.collection.pid, None),
    }
}

fn plan_for(info: &HidInfo) -> Plan {
    if let Some(row) = find(&info.collection) {
        return Plan::Row(row);
    }
    // Solo se pide lo que el descriptor declara; una colección de ratón o
    // teclado se abre sin derechos.
    let zero = info.collection.is_mouse_or_keyboard();
    match hid::open(info, zero).map(|h| h.battery_caps()) {
        Some(caps) if !caps.is_empty() => Plan::Standard(caps),
        _ => Plan::Nothing,
    }
}

fn read_row(info: &HidInfo, row: &Row) -> Option<Battery> {
    let h = hid::open(info, false)?;
    let reply = h.query(&row.battery, QUERY_TIMEOUT_MS)?;
    let percent = parse_level(row, &reply)?;
    let charging = match row.charge {
        Charge::None => None,
        Charge::ByteEq { at, values } => parse_charge(values, at, &reply),
        Charge::Query { query, at, values } => h.query(&query, QUERY_TIMEOUT_MS).and_then(|r| parse_charge(values, at, &r)),
    };
    Some(Battery { percent, charging })
}

fn read_standard(info: &HidInfo, caps: &[BatteryCap]) -> Option<Battery> {
    let h = hid::open(info, info.collection.is_mouse_or_keyboard())?;
    caps.iter().find_map(|cap| {
        let report = h.get_report(cap.report_id, cap.transport)?;
        let v = h.usage_value(cap, &report)?;
        let percent = scale_battery(v, cap.logical_min, cap.logical_max)?;
        Some(Battery { percent, charging: None })
    })
}

/// El tipo de un dispositivo sin fila: por sus colecciones de ratón o teclado.
fn kind_of(id: &DeviceId, infos: &[HidInfo]) -> DeviceKind {
    let mut kind = DeviceKind::Other;
    for i in infos.iter().filter(|i| &id_of(i) == id) {
        match (i.collection.usage_page, i.collection.usage) {
            (0x01, 0x02) => return DeviceKind::Mouse,
            (0x01, 0x06) => kind = DeviceKind::Keyboard,
            _ => {}
        }
    }
    kind
}

impl Reader {
    /// Lee todo lo que tiene algo que leer. Devuelve una lectura por
    /// dispositivo (sin batería y `asleep` si no contestó) y si alguno
    /// necesita pregunta.
    pub fn round(&mut self, infos: &[HidInfo]) -> (Vec<DeviceReading>, bool) {
        self.plans.retain(|path, _| infos.iter().any(|i| &i.path == path));
        let mut out: Vec<DeviceReading> = Vec::new();
        let mut polled = false;
        for info in infos {
            let plan = self.plans.entry(info.path.clone()).or_insert_with(|| plan_for(info));
            let (battery, source, name, kind) = match plan {
                Plan::Nothing => continue,
                Plan::Row(row) => {
                    // Una fila de familia no sabe el modelo: el del producto.
                    let name = if row.matcher.pids.is_empty() {
                        info.product.clone().unwrap_or_else(|| row.name.to_string())
                    } else {
                        row.name.to_string()
                    };
                    (read_row(info, row), Source::Vendor, name, row.kind)
                }
                Plan::Standard(caps) => {
                    let id = id_of(info);
                    let name = info.product.clone().unwrap_or_default();
                    (read_standard(info, caps), Source::HidStandard, name, kind_of(&id, infos))
                }
            };
            polled = true;
            let id = id_of(info);
            match out.iter_mut().find(|r| r.id == id && r.source == source) {
                // Varias colecciones del mismo dispositivo: vale la que contesta.
                Some(r) if r.battery.is_none() && battery.is_some() => {
                    r.battery = battery;
                    r.asleep = false;
                }
                Some(_) => {}
                None => out.push(DeviceReading {
                    id,
                    source,
                    name,
                    kind,
                    battery,
                    asleep: battery.is_none(),
                }),
            }
        }
        (out, polled)
    }
}
