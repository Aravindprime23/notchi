//! La tabla de modelos y familias (spec 5.4): qué colección HID se pregunta,
//! con qué bytes y dónde viene la batería en la respuesta.
//!
//! Los bytes de HyperX son hechos de protocolo sacados de Wireless Device
//! Battery Monitor y HeadsetControl (GPL): aquí no hay código de ellos, solo
//! qué se envía y qué byte se lee (ver `docs/devices/hyperx.md`).

use super::DeviceKind;

/// Una colección HID tal como la ve la enumeración. Las longitudes son las
/// de `HidP_GetCaps`, con el byte del identificador de informe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
}

impl Collection {
    /// Las colecciones que Windows abre en exclusiva: nunca se les escribe.
    pub fn is_mouse_or_keyboard(&self) -> bool {
        self.usage_page == 0x01 && matches!(self.usage, 0x02 | 0x06)
    }
}

/// A qué colecciones se aplica una fila. `pids` vacío = familia (cualquier
/// modelo del fabricante con esa forma, decidido por el propietario).
/// `usage_page: None` = cualquier página de fabricante (≥ 0xFF00).
#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub vid: u16,
    pub pids: &'static [u16],
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
    /// La longitud del informe que usa la consulta (salida o característica).
    pub len: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// Informe de salida y respuesta por informe de entrada.
    Output,
    /// `HidD_SetFeature` y `HidD_GetFeature`.
    Feature,
}

/// Una consulta de solo lectura. `request` empieza por el identificador de
/// informe; la app lo rellena con ceros hasta la longitud del informe.
#[derive(Clone, Copy, Debug)]
pub struct Query {
    pub transport: Transport,
    pub request: &'static [u8],
    /// La respuesta que vale empieza por esto (las demás se ignoran).
    pub reply_prefix: &'static [u8],
}

#[derive(Clone, Copy, Debug)]
pub enum Level {
    /// El porcentaje está en ese byte.
    Percent(usize),
    /// Milivoltios en dos bytes desde `at`; se pasan a % con la curva.
    Millivolts { at: usize, big_endian: bool },
}

#[derive(Clone, Copy, Debug)]
pub enum Charge {
    None,
    /// En la misma respuesta: cargando si el byte `at` es uno de `values`.
    ByteEq {
        at: usize,
        values: &'static [u8],
    },
    /// Con otra consulta.
    Query {
        query: Query,
        at: usize,
        values: &'static [u8],
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub name: &'static str,
    pub kind: DeviceKind,
    pub matcher: Match,
    pub battery: Query,
    pub level: Level,
    pub charge: Charge,
    /// Probada en real con un dispositivo (si no, solo con sus fuentes).
    pub verified: bool,
}

const HYPERX: u16 = 0x03F0;

const ALPHA2: Query = Query {
    transport: Transport::Output,
    request: &[0x50, 0x02],
    reply_prefix: &[0x51, 0x02],
};

pub static ROWS: &[Row] = &[
    Row {
        name: "HyperX Cloud Alpha 2 / Haste 2",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x08BE, 0x0AB5, 0x0D97, 0x0F98],
            usage_page: Some(0xFF13),
            usage: Some(0xFF00),
            len: Some(64),
        },
        battery: ALPHA2,
        level: Level::Percent(2),
        charge: Charge::ByteEq { at: 3, values: &[1] },
        verified: false,
    },
    Row {
        name: "HyperX Cloud III Wireless",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x05B7, 0x0C9D],
            usage_page: None,
            usage: None,
            len: Some(62),
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x66, 0x89],
            reply_prefix: &[0x66, 0x89],
        },
        level: Level::Percent(4),
        charge: Charge::Query {
            query: Query {
                transport: Transport::Output,
                request: &[0x66, 0x8A],
                reply_prefix: &[0x66, 0x8A],
            },
            at: 2,
            values: &[1],
        },
        verified: false,
    },
    Row {
        name: "HyperX Cloud III S",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x06BE, 0x02CC],
            usage_page: None,
            usage: None,
            len: None,
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x06],
            reply_prefix: &[0x0C, 0x02],
        },
        level: Level::Percent(6),
        charge: Charge::None,
        verified: false,
    },
    Row {
        name: "HyperX Cloud II Wireless",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x0696, 0x018B],
            usage_page: Some(0xFF90),
            usage: Some(0x0303),
            len: None,
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x06, 0xFF, 0xBB, 0x02],
            reply_prefix: &[0x06, 0xFF, 0xBB, 0x02],
        },
        level: Level::Percent(7),
        charge: Charge::Query {
            query: Query {
                transport: Transport::Output,
                request: &[0x06, 0xFF, 0xBB, 0x03],
                reply_prefix: &[0x06, 0xFF, 0xBB, 0x03],
            },
            at: 4,
            values: &[1],
        },
        verified: false,
    },
    Row {
        name: "HyperX Cloud Alpha Wireless",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x098D],
            usage_page: None,
            usage: None,
            len: None,
        },
        battery: Query {
            transport: Transport::Output,
            request: &[0x21, 0xBB, 0x0B],
            reply_prefix: &[0x21, 0xBB, 0x0B],
        },
        level: Level::Percent(3),
        charge: Charge::None,
        verified: false,
    },
    Row {
        name: "HyperX Stinger Core",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[0x0A93],
            usage_page: Some(0xFF00),
            usage: Some(0x0001),
            len: None,
        },
        battery: Query {
            transport: Transport::Feature,
            request: &[0xFF, 0x07, 0x00, 0xFD, 0x04, 0x0C, 0xF1, 0x02, 0x01, 0x04, 0xF0, 0x0C],
            reply_prefix: &[0xFF],
        },
        level: Level::Millivolts { at: 11, big_endian: false },
        charge: Charge::ByteEq { at: 9, values: &[5, 6] },
        verified: false,
    },
    // Familia (decidida por el propietario): cualquier HyperX con la colección
    // de 64 bytes de la Cloud Alpha 2 habla su protocolo.
    Row {
        name: "HyperX",
        kind: DeviceKind::Headset,
        matcher: Match {
            vid: HYPERX,
            pids: &[],
            usage_page: Some(0xFF13),
            usage: Some(0xFF00),
            len: Some(64),
        },
        battery: ALPHA2,
        level: Level::Percent(2),
        charge: Charge::ByteEq { at: 3, values: &[1] },
        verified: false,
    },
];

/// La fila que casa con la colección: las de modelo antes que las de
/// familia. Nunca una colección de ratón o teclado.
pub fn find(c: &Collection) -> Option<&'static Row> {
    if c.is_mouse_or_keyboard() {
        return None;
    }
    let fits = |r: &&Row| fits(&r.matcher, r.battery.transport, c);
    ROWS.iter()
        .filter(|r| !r.matcher.pids.is_empty())
        .find(fits)
        .or_else(|| ROWS.iter().filter(|r| r.matcher.pids.is_empty()).find(fits))
}

fn fits(m: &Match, t: Transport, c: &Collection) -> bool {
    let pid = m.pids.is_empty() || m.pids.contains(&c.pid);
    let page = match m.usage_page {
        Some(p) => p == c.usage_page,
        None => c.usage_page >= 0xFF00,
    };
    let usage = m.usage.is_none_or(|u| u == c.usage);
    let have = match t {
        Transport::Output => c.output_len,
        Transport::Feature => c.feature_len,
    };
    // Con o sin el byte del identificador de informe.
    let len = m.len.is_none_or(|l| have == l || have == l + 1);
    m.vid == c.vid && pid && page && usage && len
}

/// El porcentaje de la respuesta; `None` si no empieza por el prefijo, es
/// corta o da más de 100.
pub fn parse_level(row: &Row, reply: &[u8]) -> Option<u8> {
    if !reply.starts_with(row.battery.reply_prefix) {
        return None;
    }
    let pct = match row.level {
        Level::Percent(at) => *reply.get(at)?,
        Level::Millivolts { at, big_endian } => {
            let b = [*reply.get(at)?, *reply.get(at + 1)?];
            let mv = if big_endian { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) };
            mv_to_percent(mv)?
        }
    };
    (pct <= 100).then_some(pct)
}

/// Cargando si el byte `at` es uno de `values`; `None` si no llega.
pub fn parse_charge(values: &[u8], at: usize, reply: &[u8]) -> Option<bool> {
    reply.get(at).map(|b| values.contains(b))
}

/// Por debajo de esto, unos milivoltios no son una batería de verdad (una
/// respuesta a ceros con el dispositivo apagado).
pub const MIN_REAL_MV: u16 = 3000;

/// `percent_from_mv`, o `None` si los milivoltios no pueden ser reales.
pub fn mv_to_percent(mv: u16) -> Option<u8> {
    (mv >= MIN_REAL_MV).then(|| percent_from_mv(mv))
}

/// Milivoltios de una batería de litio a porcentaje (curva de descarga
/// típica; interpolación lineal entre puntos).
pub fn percent_from_mv(mv: u16) -> u8 {
    const CURVE: [(u16, u8); 11] = [
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3500, 0),
    ];
    if mv >= CURVE[0].0 {
        return 100;
    }
    for w in CURVE.windows(2) {
        let ((hi_mv, hi_p), (lo_mv, lo_p)) = (w[0], w[1]);
        if mv >= lo_mv {
            let span = (hi_mv - lo_mv) as u32;
            let up = (mv - lo_mv) as u32 * (hi_p - lo_p) as u32;
            return lo_p + ((up + span / 2) / span) as u8;
        }
    }
    0
}

/// Un valor del uso HID estándar de batería a porcentaje, según su rango
/// lógico; `None` con un rango vacío o un valor fuera de él (desconocido).
pub fn scale_battery(value: i32, logical_min: i32, logical_max: i32) -> Option<u8> {
    if logical_max <= logical_min {
        return None;
    }
    if !(logical_min..=logical_max).contains(&value) {
        return None;
    }
    let v = value - logical_min;
    let span = logical_max - logical_min;
    Some(((v as i64 * 100 + span as i64 / 2) / span as i64) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coll(vid: u16, pid: u16, page: u16, usage: u16, out: u16) -> Collection {
        Collection {
            vid,
            pid,
            usage_page: page,
            usage,
            input_len: out,
            output_len: out,
            feature_len: 0,
        }
    }

    fn alpha2() -> &'static Row {
        find(&coll(0x03F0, 0x08BE, 0xFF13, 0xFF00, 64)).unwrap()
    }

    #[test]
    fn alpha2_reply_parses() {
        let reply = [0x51, 0x02, 0x48, 0x01];
        assert_eq!(parse_level(alpha2(), &reply), Some(72));
        let Charge::ByteEq { at, values } = alpha2().charge else {
            panic!("carga en la misma respuesta");
        };
        assert_eq!(parse_charge(values, at, &reply), Some(true));
    }

    #[test]
    fn wrong_prefix_is_none() {
        assert_eq!(parse_level(alpha2(), &[0x51, 0x03, 0x48]), None);
    }

    #[test]
    fn short_reply_is_none() {
        assert_eq!(parse_level(alpha2(), &[0x51, 0x02]), None);
        assert_eq!(parse_charge(&[1], 3, &[0x51, 0x02]), None);
    }

    #[test]
    fn over_100_is_none() {
        assert_eq!(parse_level(alpha2(), &[0x51, 0x02, 0xC8]), None);
    }

    #[test]
    fn millivolts_reply_parses() {
        let stinger = find(&coll(0x03F0, 0x0A93, 0xFF00, 0x0001, 0)).unwrap();
        let mut reply = [0u8; 13];
        reply[0] = 0xFF;
        reply[11..13].copy_from_slice(&3811u16.to_le_bytes());
        assert_eq!(parse_level(stinger, &reply), Some(50));
    }

    #[test]
    fn model_row_wins_over_family() {
        assert_eq!(alpha2().name, "HyperX Cloud Alpha 2 / Haste 2");
        let other = find(&coll(0x03F0, 0x9999, 0xFF13, 0xFF00, 64)).unwrap();
        assert_eq!(other.name, "HyperX");
    }

    #[test]
    fn length_counts_the_report_id_byte_or_not() {
        assert!(find(&coll(0x03F0, 0x9999, 0xFF13, 0xFF00, 65)).is_some());
        assert!(find(&coll(0x03F0, 0x9999, 0xFF13, 0xFF00, 32)).is_none());
    }

    #[test]
    fn any_page_means_vendor_page_only() {
        // Cloud III S: sin página en la fila, solo vale una de fabricante.
        assert!(find(&coll(0x03F0, 0x06BE, 0xFF00, 0x0001, 64)).is_some());
        assert!(find(&coll(0x03F0, 0x06BE, 0x000C, 0x0001, 64)).is_none());
    }

    #[test]
    fn unknown_collection_has_no_row() {
        assert!(find(&coll(0x1EA7, 0x0064, 0xFF00, 0x0001, 64)).is_none());
    }

    #[test]
    fn no_row_targets_mouse_or_keyboard() {
        for row in ROWS {
            assert_ne!(row.matcher.usage_page, Some(0x01), "{}", row.name);
        }
        let mouse = coll(0x03F0, 0x08BE, 0x01, 0x02, 64);
        assert!(mouse.is_mouse_or_keyboard());
        assert!(find(&mouse).is_none());
    }

    #[test]
    fn a_zeroed_millivolt_reply_is_no_reading() {
        let stinger = find(&coll(0x03F0, 0x0A93, 0xFF00, 0x0001, 0)).unwrap();
        let mut reply = [0u8; 13];
        reply[0] = 0xFF;
        assert_eq!(parse_level(stinger, &reply), None);
        assert_eq!(mv_to_percent(2900), None);
        assert_eq!(mv_to_percent(3811), Some(50));
    }

    #[test]
    fn mv_curve() {
        assert_eq!(percent_from_mv(4200), 100);
        assert_eq!(percent_from_mv(3811), 50);
        assert_eq!(percent_from_mv(3400), 0);
        assert_eq!(percent_from_mv(3835), 55);
    }

    #[test]
    fn scale_battery_maps_range() {
        assert_eq!(scale_battery(50, 0, 100), Some(50));
        assert_eq!(scale_battery(255, 0, 255), Some(100));
        assert_eq!(scale_battery(300, 0, 255), None, "fuera de rango: desconocido");
        assert_eq!(scale_battery(-1, 0, 100), None);
        assert_eq!(scale_battery(5, 0, 0), None);
    }
}
