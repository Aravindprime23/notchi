//! HID++ de Logitech (spec 5.4): construir las peticiones y leer las
//! respuestas de batería. Informe corto `0x10` (7 bytes) y largo `0x11`
//! (20). En HID++ 2.0 el byte 3 lleva la función (nibble alto) y el id de
//! software (nibble bajo): con id 0 es un aviso que el dispositivo empuja.
//!
//! Los números de función y la forma de las respuestas siguen la
//! documentación pública de HID++ y libratbag (`hidpp20.c`, MIT); no hay
//! código copiado (ver `docs/devices/logitech.md`).

use super::table::mv_to_percent;
use super::{Battery, DeviceKind};

pub const SHORT: u8 = 0x10;
pub const LONG: u8 = 0x11;
/// Nuestro id de software (cualquiera de 1 a 15; 0 = aviso del dispositivo).
pub const SW_ID: u8 = 0x0A;

pub const F_DEVICE_NAME: u16 = 0x0005;
pub const F_BATTERY_STATUS: u16 = 0x1000;
pub const F_VOLTAGE: u16 = 0x1001;
pub const F_UNIFIED: u16 = 0x1004;

/// Funciones que se usan.
pub const FN_NAME_COUNT: u8 = 0;
pub const FN_NAME_CHUNK: u8 = 1;
pub const FN_NAME_TYPE: u8 = 2;
pub const FN_UNIFIED_STATUS: u8 = 1;
pub const FN_STATUS: u8 = 0;
pub const FN_VOLTAGE: u8 = 0;

/// Registros de batería de HID++ 1.0.
pub const REG_BATTERY_STATUS: u8 = 0x07;
pub const REG_BATTERY_MILEAGE: u8 = 0x0D;

pub fn request(dev: u8, feat_index: u8, func: u8, params: &[u8]) -> [u8; 7] {
    let mut r = [SHORT, dev, feat_index, (func << 4) | SW_ID, 0, 0, 0];
    for (slot, p) in r[4..].iter_mut().zip(params) {
        *slot = *p;
    }
    r
}

/// La característica raíz (índice 0, función 0): ¿en qué índice está `feature`?
pub fn get_feature(dev: u8, feature: u16) -> [u8; 7] {
    request(dev, 0, 0, &feature.to_be_bytes())
}

pub fn hidpp10_get_register(dev: u8, reg: u8) -> [u8; 7] {
    [SHORT, dev, 0x81, reg, 0, 0, 0]
}

#[derive(Debug, PartialEq)]
pub enum Reply<'a> {
    /// Respuesta a una petición nuestra.
    Answer {
        dev: u8,
        feat_index: u8,
        func: u8,
        params: &'a [u8],
    },
    /// Algo que el dispositivo empuja (id de software 0).
    Event { dev: u8, feat_index: u8, params: &'a [u8] },
    /// Lectura de un registro de HID++ 1.0 (`0x81`).
    Register { dev: u8, reg: u8, params: &'a [u8] },
    /// Error de HID++ 1.0 (`0x8F`) o 2.0 (`0xFF`).
    Error { dev: u8, hidpp10: bool },
    /// No es HID++ o es la respuesta a otro programa.
    Other,
}

pub fn parse(report: &[u8]) -> Reply<'_> {
    if report.len() < 4 || !matches!(report[0], SHORT | LONG) {
        return Reply::Other;
    }
    let dev = report[1];
    match report[2] {
        0x8F => Reply::Error { dev, hidpp10: true },
        0xFF => Reply::Error { dev, hidpp10: false },
        0x81 => Reply::Register {
            dev,
            reg: report[3],
            params: &report[4..],
        },
        feat_index => {
            let params = &report[4..];
            match report[3] & 0x0F {
                0 => Reply::Event { dev, feat_index, params },
                SW_ID => Reply::Answer {
                    dev,
                    feat_index,
                    func: report[3] >> 4,
                    params,
                },
                _ => Reply::Other,
            }
        }
    }
}

/// Si `report` es la respuesta a `req` (misma ranura y, en HID++ 2.0, mismo
/// índice y función con nuestro id de software; un error, si repite nuestra
/// petición; un registro 1.0, si es el mismo). Con otro programa hablando al
/// receptor (G Hub), sus respuestas no se confunden con las nuestras.
pub fn is_reply_to(req: &[u8; 7], report: &[u8]) -> bool {
    if report.len() < 5 || !matches!(report[0], SHORT | LONG) || report[1] != req[1] {
        return false;
    }
    match report[2] {
        0x8F | 0xFF => report[3] == req[2] && report[4] == req[3],
        0x81 => req[2] == 0x81 && report[3] == req[3],
        idx => idx == req[2] && report[3] == req[3],
    }
}

/// El índice que da la raíz; `None` si el dispositivo no la tiene (0).
pub fn feature_index(params: &[u8]) -> Option<u8> {
    params.first().copied().filter(|i| *i != 0)
}

/// 0x1004, estado: p[0] %, p[2]: 0 descarga, 1 y 2 carga, 3 llena.
pub fn unified(params: &[u8]) -> Option<Battery> {
    let (&pct, &state) = (params.first()?, params.get(2)?);
    let charging = match state {
        0 | 3 => Some(false),
        1 | 2 => Some(true),
        _ => None,
    };
    battery(pct, charging)
}

/// 0x1000, estado: p[0] %, p[2]: 0 descarga, 1, 2 y 4 carga, 3 llena.
pub fn status(params: &[u8]) -> Option<Battery> {
    let (&pct, &state) = (params.first()?, params.get(2)?);
    let charging = match state {
        0 | 3 => Some(false),
        1 | 2 | 4 => Some(true),
        _ => None,
    };
    battery(pct, charging)
}

/// 0x1001, voltaje: mV big-endian en p[0..2]; p[2] bit 7 = cargando.
pub fn voltage(params: &[u8]) -> Option<Battery> {
    let mv = u16::from_be_bytes([*params.first()?, *params.get(1)?]);
    let flags = *params.get(2)?;
    battery(mv_to_percent(mv)?, Some(flags & 0x80 != 0))
}

/// Registros de HID++ 1.0: 0x0D da el % en p[0]; 0x07 un nivel de 1 a 7.
pub fn hidpp10_battery(reg: u8, params: &[u8]) -> Option<Battery> {
    let &v = params.first()?;
    match reg {
        REG_BATTERY_MILEAGE => battery(v, None),
        REG_BATTERY_STATUS if (1..=7).contains(&v) => battery((v as u16 * 100 / 7) as u8, None),
        _ => None,
    }
}

/// 0x0005, tipo de dispositivo.
pub fn device_kind(t: u8) -> DeviceKind {
    match t {
        0 => DeviceKind::Keyboard,
        3..=5 => DeviceKind::Mouse,
        8 => DeviceKind::Headset,
        _ => DeviceKind::Other,
    }
}

fn battery(percent: u8, charging: Option<bool>) -> Option<Battery> {
    (percent <= 100).then_some(Battery { percent, charging })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(head: [u8; 4], params: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; 20];
        v[..4].copy_from_slice(&head);
        v[4..4 + params.len()].copy_from_slice(params);
        v
    }

    #[test]
    fn get_feature_bytes() {
        assert_eq!(get_feature(1, 0x1004), [0x10, 1, 0, 0x0A, 0x10, 0x04, 0]);
        assert_eq!(request(2, 5, 1, &[9]), [0x10, 2, 5, 0x1A, 9, 0, 0]);
        assert_eq!(hidpp10_get_register(1, 0x0D), [0x10, 1, 0x81, 0x0D, 0, 0, 0]);
    }

    #[test]
    fn parse_answer_and_event() {
        let r = long([0x11, 1, 4, 0x1A], &[55, 0, 1]);
        match parse(&r) {
            Reply::Answer {
                dev,
                feat_index,
                func,
                params,
            } => {
                assert_eq!((dev, feat_index, func), (1, 4, 1));
                assert_eq!(&params[..3], &[55, 0, 1]);
            }
            other => panic!("{other:?}"),
        }
        let e = long([0x11, 1, 4, 0x00], &[55, 0, 1]);
        assert!(matches!(parse(&e), Reply::Event { dev: 1, feat_index: 4, .. }));
    }

    #[test]
    fn someone_elses_answer_is_other() {
        let r = long([0x11, 1, 4, 0x13], &[55]);
        assert_eq!(parse(&r), Reply::Other);
    }

    #[test]
    fn error_replies() {
        assert_eq!(parse(&[0x10, 1, 0x8F, 0, 0, 9, 0]), Reply::Error { dev: 1, hidpp10: true });
        let e = long([0x11, 1, 0xFF, 0x0A], &[]);
        assert_eq!(parse(&e), Reply::Error { dev: 1, hidpp10: false });
    }

    #[test]
    fn register_reply() {
        let r = [0x10, 1, 0x81, 0x0D, 64, 0, 0];
        assert_eq!(
            parse(&r),
            Reply::Register {
                dev: 1,
                reg: 0x0D,
                params: &[64, 0, 0]
            }
        );
    }

    #[test]
    fn not_hidpp_is_other() {
        assert_eq!(parse(&[0x01, 2, 3, 4, 5]), Reply::Other);
        assert_eq!(parse(&[0x10, 1]), Reply::Other);
    }

    #[test]
    fn unified_charging() {
        assert_eq!(
            unified(&[55, 0x08, 1, 0]),
            Some(Battery {
                percent: 55,
                charging: Some(true)
            })
        );
    }

    #[test]
    fn unified_full() {
        assert_eq!(
            unified(&[100, 0x08, 3, 0]),
            Some(Battery {
                percent: 100,
                charging: Some(false)
            })
        );
    }

    #[test]
    fn status_parses() {
        assert_eq!(status(&[30, 20, 0]).unwrap().charging, Some(false));
        assert_eq!(status(&[30, 20, 4]).unwrap().charging, Some(true));
        assert_eq!(status(&[30, 20, 0]).unwrap().percent, 30);
    }

    #[test]
    fn zero_voltage_is_none() {
        assert_eq!(voltage(&[0, 0, 0x80]), None);
    }

    #[test]
    fn replies_are_matched_to_their_request() {
        let req = get_feature(1, 0x1004);
        let ours = long([0x11, 1, 0, 0x0A], &[6]);
        assert!(is_reply_to(&req, &ours));
        // La de otro programa (otro id de software) o de otra ranura, no.
        assert!(!is_reply_to(&req, &long([0x11, 1, 0, 0x03], &[6])));
        assert!(!is_reply_to(&req, &long([0x11, 2, 0, 0x0A], &[6])));
        // Un error vale solo si repite nuestra petición.
        assert!(is_reply_to(&req, &[0x10, 1, 0x8F, 0, 0x0A, 1, 0]));
        assert!(!is_reply_to(&req, &[0x10, 1, 0x8F, 5, 0x1C, 1, 0]));
        assert!(is_reply_to(&req, &long([0x11, 1, 0xFF, 0], &[0x0A, 2])));
        assert!(!is_reply_to(&req, &long([0x11, 1, 0xFF, 3], &[0x13, 2])));
        let reg = hidpp10_get_register(1, 0x0D);
        assert!(is_reply_to(&reg, &[0x10, 1, 0x81, 0x0D, 50, 0, 0]));
        assert!(!is_reply_to(&reg, &[0x10, 1, 0x81, 0x07, 50, 0, 0]));
    }

    #[test]
    fn voltage_parses() {
        assert_eq!(
            voltage(&[0x0E, 0xE3, 0x80]),
            Some(Battery {
                percent: 50,
                charging: Some(true)
            })
        );
    }

    #[test]
    fn hidpp10_registers() {
        assert_eq!(hidpp10_battery(0x0D, &[64, 0, 0]).unwrap().percent, 64);
        assert_eq!(hidpp10_battery(0x07, &[7, 0, 0]).unwrap().percent, 100);
        assert_eq!(hidpp10_battery(0x07, &[0, 0, 0]), None);
        assert_eq!(hidpp10_battery(0x33, &[50]), None);
    }

    #[test]
    fn unknown_feature_index_zero_is_none() {
        assert_eq!(feature_index(&[0, 0]), None);
        assert_eq!(feature_index(&[6, 0]), Some(6));
        assert_eq!(feature_index(&[]), None);
    }

    #[test]
    fn short_params_are_none() {
        assert_eq!(unified(&[55]), None);
        assert_eq!(status(&[30]), None);
        assert_eq!(voltage(&[0x0E]), None);
        assert_eq!(unified(&[150, 0, 0]), None);
    }

    #[test]
    fn kinds() {
        assert_eq!(device_kind(0), DeviceKind::Keyboard);
        assert_eq!(device_kind(3), DeviceKind::Mouse);
        assert_eq!(device_kind(5), DeviceKind::Mouse);
        assert_eq!(device_kind(8), DeviceKind::Headset);
        assert_eq!(device_kind(6), DeviceKind::Other);
    }
}
