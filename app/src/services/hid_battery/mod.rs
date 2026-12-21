//! La batería de los dispositivos HID (spec de dispositivos, 5.1 y 5.3): el
//! hilo `notchi-hidbat` duerme en su canal y hace una ronda al arrancar, al
//! llegar o irse un dispositivo, al pedirla la app (abrir el notch, volver
//! de suspensión) y cada `POLL_EVERY_S` si algún dispositivo necesita
//! pregunta. Solo manda a la UI lo que cambia.

pub mod hid;
pub mod hidpp;
pub mod table;

use crate::events::{AppEvent, EventSink};
use notchi_core::devices::schedule::next_round;
use notchi_core::devices::{DeviceId, DeviceReading, Source};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_2,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
};
use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;

/// Un receptor saca varias colecciones de golpe: se espera a que se calme.
const ARRIVAL_SETTLE: Duration = Duration::from_secs(1);
/// Al parar, lo que se espera al hilo (puede estar dentro de una consulta).
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

enum Msg {
    Refresh,
    Arrival,
    Stop,
}

pub struct HidBatteryService {
    tx: Sender<Msg>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    notify: Option<HCMNOTIFICATION>,
    /// El `Sender` que usa la función de aviso de Windows (se suelta al
    /// quitar el registro).
    notify_ctx: *mut Sender<Msg>,
}

// SAFETY: `notify_ctx` solo lo lee la función de aviso, y se suelta después
// de quitar el registro, que espera a las llamadas en curso.
unsafe impl Send for HidBatteryService {}

/// Cuánto esperar hasta la próxima ronda de fondo; `None` = sin plazo.
fn plan_wait(now_s: f64, last_round_s: Option<f64>, any_polled: bool) -> Option<Duration> {
    next_round(last_round_s, now_s, any_polled).map(|t| Duration::from_secs_f64((t - now_s).max(0.0)))
}

unsafe extern "system" fn on_notify(
    _h: HCMNOTIFICATION,
    ctx: *const core::ffi::c_void,
    action: CM_NOTIFY_ACTION,
    _data: *const CM_NOTIFY_EVENT_DATA,
    _size: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL {
        // SAFETY: `ctx` es el `Sender` que vive hasta quitar el registro.
        if let Some(tx) = unsafe { (ctx as *const Sender<Msg>).as_ref() } {
            let _ = tx.send(Msg::Arrival);
        }
    }
    0
}

impl HidBatteryService {
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchi-hidbat".into())
            .spawn(move || {
                super::background_thread();
                run(sink, rx);
                let _ = done_tx.send(());
            })
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("hid-battery thread: {e}")))?;
        let notify_ctx = Box::into_raw(Box::new(tx.clone()));
        let filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            Flags: 0,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            Reserved: 0,
            u: CM_NOTIFY_FILTER_0 {
                DeviceInterface: CM_NOTIFY_FILTER_0_2 {
                    ClassGuid: GUID_DEVINTERFACE_HID,
                },
            },
        };
        let mut h = HCMNOTIFICATION::default();
        // SAFETY: el filtro vive durante la llamada; el contexto, hasta `Drop`.
        let r = unsafe { CM_Register_Notification(&filter, Some(notify_ctx as *const _), Some(on_notify), &mut h) };
        let notify = if r == CR_SUCCESS {
            Some(h)
        } else {
            crate::pwarn!("hid-battery: no arrival notifications ({})", r.0);
            None
        };
        Ok(Self {
            tx,
            done,
            thread: Some(thread),
            notify,
            notify_ctx,
        })
    }

    /// Pedir una ronda ya.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }
}

impl Drop for HidBatteryService {
    fn drop(&mut self) {
        if let Some(h) = self.notify.take() {
            // SAFETY: el registro es nuestro; espera a los avisos en curso.
            let _ = unsafe { CM_Unregister_Notification(h) };
        }
        // SAFETY: ya no hay avisos que lo usen.
        drop(unsafe { Box::from_raw(self.notify_ctx) });
        let _ = self.tx.send(Msg::Stop);
        let Some(thread) = self.thread.take() else { return };
        match self.done.recv_timeout(STOP_TIMEOUT) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("hid-battery: worker did not stop in time; detaching it"),
        }
    }
}

fn run(sink: EventSink, rx: Receiver<Msg>) {
    let start = Instant::now();
    let secs = || start.elapsed().as_secs_f64();
    // `Windows.Gaming.Input` necesita el hilo en el apartamento MTA.
    // SAFETY: se sale de él al acabar el hilo.
    let com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let mut reader = table::Reader::default();
    let mut logitech = hidpp::Logitech::default();
    let mut sent: HashMap<(DeviceId, Source), DeviceReading> = HashMap::new();
    let mut last_round: Option<f64> = None;
    let mut any_polled = false;
    let mut arrival: Option<f64> = None;
    let mut due = true; // la primera ronda, al arrancar
    loop {
        if due {
            due = false;
            arrival = None;
            let infos = hid::enumerate();
            let (mut readings, polled) = reader.round(&infos);
            let (logi, logi_polled) = logitech.round(&infos);
            readings.extend(logi);
            let pads = super::gamepad::read_all();
            any_polled = polled || logi_polled || !pads.is_empty();
            readings.extend(pads);
            last_round = Some(secs());
            for ev in changes(&mut sent, readings) {
                sink.send(ev);
            }
            crate::pinfo!("hid-battery: round, {} devices", sent.len());
        }
        let now = secs();
        let wait = match arrival {
            Some(t) => Some(Duration::from_secs_f64((t + ARRIVAL_SETTLE.as_secs_f64() - now).max(0.0))),
            None => plan_wait(now, last_round, any_polled),
        };
        let msg = match wait {
            Some(d) => rx.recv_timeout(d),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match msg {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Refresh) => due = true,
            Ok(Msg::Arrival) => arrival = Some(secs()),
            Err(RecvTimeoutError::Timeout) => due = true,
        }
    }
    if com.is_ok() {
        // SAFETY: se entró arriba, en este mismo hilo.
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

/// Lo que hay que mandar: lo que cambió y `DeviceGone` de lo que ya no
/// está, por dispositivo y fuente. Un dispositivo que no contesta solo sale
/// (dormido) si antes contestó.
fn changes(sent: &mut HashMap<(DeviceId, Source), DeviceReading>, readings: Vec<DeviceReading>) -> Vec<AppEvent> {
    let mut out = Vec::new();
    let mut seen = Vec::with_capacity(readings.len());
    for r in readings {
        let key = (r.id.clone(), r.source);
        seen.push(key.clone());
        if r.battery.is_none() && !sent.contains_key(&key) {
            continue;
        }
        if sent.get(&key) != Some(&r) {
            sent.insert(key, r.clone());
            out.push(AppEvent::Device(r));
        }
    }
    sent.retain(|key, _| {
        let keep = seen.contains(key);
        if !keep {
            out.push(AppEvent::DeviceGone {
                id: key.0.clone(),
                source: key.1,
            });
        }
        keep
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use notchi_core::devices::{Battery, DeviceKind, Source};

    fn r(source: Source, pct: Option<u8>) -> DeviceReading {
        DeviceReading {
            id: DeviceId("ctr:x".into()),
            source,
            name: "X".into(),
            kind: DeviceKind::Headset,
            battery: pct.map(|percent| Battery { percent, charging: None }),
            asleep: pct.is_none(),
        }
    }

    fn kinds(evs: &[AppEvent]) -> Vec<String> {
        evs.iter()
            .map(|e| match e {
                AppEvent::Device(r) => format!("device {:?}", r.source),
                AppEvent::DeviceGone { source, .. } => format!("gone {source:?}"),
                _ => "other".into(),
            })
            .collect()
    }

    #[test]
    fn two_sources_of_one_device_are_kept_apart() {
        let mut sent = HashMap::new();
        let first = changes(&mut sent, vec![r(Source::Vendor, Some(70)), r(Source::HidStandard, Some(71))]);
        assert_eq!(kinds(&first), ["device Vendor", "device HidStandard"]);
        let again = changes(&mut sent, vec![r(Source::Vendor, Some(70)), r(Source::HidStandard, Some(71))]);
        assert!(again.is_empty(), "{:?}", kinds(&again));
        let mut gone = kinds(&changes(&mut sent, vec![]));
        gone.sort();
        assert_eq!(gone, ["gone HidStandard", "gone Vendor"]);
    }

    #[test]
    fn never_answered_is_not_sent() {
        let mut sent = HashMap::new();
        assert!(changes(&mut sent, vec![r(Source::Vendor, None)]).is_empty());
    }

    #[test]
    fn waits_until_next_round() {
        assert_eq!(plan_wait(20.0, Some(10.0), true), Some(Duration::from_secs(290)));
        assert_eq!(plan_wait(20.0, None, true), Some(Duration::ZERO));
        assert_eq!(plan_wait(20.0, Some(10.0), false), None);
    }
}
