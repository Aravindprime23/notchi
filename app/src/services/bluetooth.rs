//! Aparatos Bluetooth que se conectan o desconectan, con su batería; la app
//! solo avisa de los de audio que se conectan (D96).
//!
//! Bluetooth connect/disconnect pop-ups with battery level.
//!
//! Two WinRT `DeviceWatcher`s (classic and LE association endpoints, filtered
//! to connected devices) feed one worker thread. The watcher handlers run on
//! the thread pool and only copy a few properties into a message. The worker:
//!
//! * records the devices found during the initial enumeration silently
//!   (already-connected devices are not news),
//! * groups endpoints by device container, so a dual-mode headset (classic +
//!   LE endpoint) is one device and pops up once,
//! * throttles flapping: the first change of a device is reported at once,
//!   further changes within 3 s are folded into one trailing report (and
//!   dropped if the device ends up where it started),
//! * looks up the battery level (PnP property, then GATT Battery Service for
//!   LE) with bounded waits, so a slow device delays its pop-up by at most
//!   ~2.5 s and a failed lookup just means no battery badge.
//!
//! Idle cost: the worker sleeps in a blocking `recv` (with a timeout only
//! while a throttled report or a watcher restart is due); nothing polls.

use crate::events::{AppEvent, EventSink};
use notchi_core::i18n::Text;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{IInspectable, Interface, Result, GUID, HSTRING};
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicUuids, GattCommunicationStatus, GattDeviceService, GattServiceUuids,
};
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Foundation::Collections::{IIterable, IMapView};
use windows::Foundation::{
    AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation, IPropertyValue, PropertyType, TypedEventHandler,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// Changes of one device closer together than this are folded into one report.
const DEBOUNCE: Duration = Duration::from_secs(3);
/// Upper bound for all lookups behind one report.
const LOOKUP_BUDGET: Duration = Duration::from_millis(2500);
/// Opening a device object (local, normally a few ms).
const OPEN_TIMEOUT: Duration = Duration::from_millis(1000);
/// PnP battery property query over the device's container.
const PNP_TIMEOUT: Duration = Duration::from_millis(1500);
/// GATT Battery Service read (radio round trips).
const GATT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long `Drop` waits for the worker before detaching it.
const STOP_TIMEOUT: Duration = Duration::from_millis(1000);
/// Restarts of an aborted watcher (delay grows linearly).
const MAX_RESTARTS: u32 = 5;
const RESTART_DELAY: Duration = Duration::from_secs(5);

/// DEVPKEY_Bluetooth_Battery (byte, 0..=100), set on the device's PnP nodes.
const PKEY_BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
const PKEY_CONTAINER: &str = "System.Devices.Aep.ContainerId";
const PKEY_CONNECTED: &str = "System.Devices.Aep.IsConnected";
const PKEY_COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const PKEY_LE_CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";

/// Bluetooth LE appearance categories (appearance >> 6) that are audio gear:
/// media player, audio sink, audio source, AV equipment, wearable audio
/// device (earbuds / headsets / headphones), hearing aid.
const LE_AUDIO_CATEGORIES: [u32; 6] = [0x0A, 0x21, 0x22, 0x25, 0x27, 0x29];

const FALLBACK_NAME: Text = Text::new("Dispositivo Bluetooth", "Bluetooth device");

/// Bluetooth connect/disconnect watcher. Dropping it stops the watchers.
pub struct BluetoothService {
    tx: Sender<Msg>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl BluetoothService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let worker_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("notchi-bluetooth".into())
            .spawn(move || {
                run(sink, worker_tx, rx);
                let _ = done_tx.send(());
            })
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("bluetooth thread: {e}")))?;
        Ok(Self {
            tx,
            done,
            thread: Some(thread),
        })
    }
}

impl BluetoothService {
    /// Enciende o apaga la batería de los dispositivos (Notchi).
    pub fn set_devices(&self, on: bool) {
        let _ = self.tx.send(Msg::SetDevices(on));
    }

    /// Una ronda de batería ya (Notchi).
    pub fn refresh_devices(&self) {
        let _ = self.tx.send(Msg::RefreshDevices);
    }
}

impl Drop for BluetoothService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        let Some(thread) = self.thread.take() else { return };
        match self.done.recv_timeout(STOP_TIMEOUT) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            // Most likely inside a bounded battery lookup; the process is
            // exiting anyway, so don't hold the UI thread hostage.
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("bluetooth: worker did not stop in time; detaching it"),
        }
    }
}

// ---------------------------------------------------------------------------
// Messages from the watcher handlers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Classic,
    Le,
}

impl Kind {
    const ALL: [Kind; 2] = [Kind::Classic, Kind::Le];

    fn index(self) -> usize {
        match self {
            Kind::Classic => 0,
            Kind::Le => 1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Classic => "classic",
            Kind::Le => "LE",
        }
    }

    fn selector(self) -> Result<HSTRING> {
        match self {
            Kind::Classic => BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected),
            Kind::Le => BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected),
        }
    }

    /// The property that hints whether the device is audio gear.
    fn class_key(self) -> &'static str {
        match self {
            Kind::Classic => PKEY_COD_MAJOR,
            Kind::Le => PKEY_LE_CATEGORY,
        }
    }

    /// Extra watcher properties, from most to least ambitious (older builds
    /// may reject a property name; then we retry with fewer).
    fn property_sets(self) -> [&'static [&'static str]; 3] {
        match self {
            Kind::Classic => [
                &[PKEY_CONTAINER, PKEY_CONNECTED, PKEY_COD_MAJOR],
                &[PKEY_CONTAINER, PKEY_CONNECTED],
                &[],
            ],
            Kind::Le => [
                &[PKEY_CONTAINER, PKEY_CONNECTED, PKEY_LE_CATEGORY],
                &[PKEY_CONTAINER, PKEY_CONNECTED],
                &[],
            ],
        }
    }
}

/// An endpoint reported by a watcher.
struct Seen {
    kind: Kind,
    id: String,
    name: String,
    container: Option<GUID>,
    /// CoD major class (classic) or appearance category (LE).
    class_hint: Option<u32>,
    at: Instant,
}

impl Seen {
    fn read(kind: Kind, info: &DeviceInformation) -> Option<Seen> {
        let id = info.Id().ok()?.to_string_lossy();
        let name = info.Name().map(|n| n.to_string_lossy().trim().to_string()).unwrap_or_default();
        let props = info.Properties().ok();
        let prop_u = |key: &str| props.as_ref().and_then(|p| prop_u32(p, key));
        if props.as_ref().and_then(|p| prop_bool(p, PKEY_CONNECTED)) == Some(false) {
            return None;
        }
        Some(Seen {
            kind,
            id,
            name,
            container: props.as_ref().and_then(|p| prop_guid(p, PKEY_CONTAINER)).filter(usable_container),
            class_hint: prop_u(kind.class_key()).filter(|v| *v != 0),
            at: Instant::now(),
        })
    }
}

enum Msg {
    Added {
        gen: u32,
        seen: Seen,
    },
    /// A known endpoint (dis)connected (watcher removal or IsConnected update).
    Changed {
        gen: u32,
        kind: Kind,
        id: String,
        connected: bool,
        at: Instant,
    },
    Enumerated {
        gen: u32,
        kind: Kind,
    },
    Stopped {
        gen: u32,
        kind: Kind,
        aborted: bool,
    },
    /// La batería de los dispositivos se enciende o se apaga (Notchi).
    SetDevices(bool),
    /// Una ronda de batería ya (Notchi).
    RefreshDevices,
    Shutdown,
}

// ---------------------------------------------------------------------------
// Watchers.

#[derive(Default)]
struct Tokens {
    added: Option<EventRegistrationToken>,
    updated: Option<EventRegistrationToken>,
    removed: Option<EventRegistrationToken>,
    completed: Option<EventRegistrationToken>,
    stopped: Option<EventRegistrationToken>,
}

struct Watch {
    watcher: DeviceWatcher,
    tokens: Tokens,
}

impl Watch {
    fn start(kind: Kind, level: usize, gen: u32, tx: &Sender<Msg>) -> Result<Watch> {
        let aqs = kind.selector()?;
        let props = kind.property_sets()[level.min(2)];
        let watcher = if props.is_empty() {
            DeviceInformation::CreateWatcherAqsFilter(&aqs)?
        } else {
            let list = IIterable::<HSTRING>::try_from(props.iter().map(|p| HSTRING::from(*p)).collect::<Vec<_>>())?;
            DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(&aqs, &list)?
        };
        let mut w = Watch {
            watcher,
            tokens: Tokens::default(),
        };
        if let Err(e) = w.subscribe(kind, gen, tx).and_then(|()| w.watcher.Start()) {
            w.stop();
            return Err(e);
        }
        Ok(w)
    }

    fn subscribe(&mut self, kind: Kind, gen: u32, tx: &Sender<Msg>) -> Result<()> {
        let t = tx.clone();
        self.tokens.added = Some(
            self.watcher
                .Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
                    if let Some(seen) = info.as_ref().and_then(|i| Seen::read(kind, i)) {
                        let _ = t.send(Msg::Added { gen, seen });
                    }
                    Ok(())
                }))?,
        );

        let t = tx.clone();
        self.tokens.removed = Some(
            self.watcher
                .Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
                    if let Some(id) = upd.as_ref().and_then(|u| u.Id().ok()) {
                        let _ = t.send(Msg::Changed {
                            gen,
                            kind,
                            id: id.to_string_lossy(),
                            connected: false,
                            at: Instant::now(),
                        });
                    }
                    Ok(())
                }))?,
        );

        // Belt and braces: some stacks report (dis)connects as an update of
        // IsConnected instead of removing / re-adding the endpoint.
        let t = tx.clone();
        self.tokens.updated = Some(
            self.watcher
                .Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
                    if let Some(u) = upd {
                        if let Some(connected) = u.Properties().ok().and_then(|p| prop_bool(&p, PKEY_CONNECTED)) {
                            if let Ok(id) = u.Id() {
                                let _ = t.send(Msg::Changed {
                                    gen,
                                    kind,
                                    id: id.to_string_lossy(),
                                    connected,
                                    at: Instant::now(),
                                });
                            }
                        }
                    }
                    Ok(())
                }))?,
        );

        let t = tx.clone();
        self.tokens.completed = Some(
            self.watcher
                .EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
                    let _ = t.send(Msg::Enumerated { gen, kind });
                    Ok(())
                }))?,
        );

        let t = tx.clone();
        self.tokens.stopped = Some(
            self.watcher
                .Stopped(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |w, _| {
                    let aborted = w.as_ref().and_then(|w| w.Status().ok()) == Some(DeviceWatcherStatus::Aborted);
                    let _ = t.send(Msg::Stopped { gen, kind, aborted });
                    Ok(())
                }))?,
        );
        Ok(())
    }

    /// Stop (if running) and release the handlers (and the senders they hold).
    fn stop(self) {
        let status = self.watcher.Status().ok();
        if status == Some(DeviceWatcherStatus::Started) || status == Some(DeviceWatcherStatus::EnumerationCompleted) {
            if let Err(e) = self.watcher.Stop() {
                crate::pwarn!("bluetooth: stopping a watcher failed ({e})");
            }
        }
        let w = &self.watcher;
        if let Some(t) = self.tokens.added {
            let _ = w.RemoveAdded(t);
        }
        if let Some(t) = self.tokens.updated {
            let _ = w.RemoveUpdated(t);
        }
        if let Some(t) = self.tokens.removed {
            let _ = w.RemoveRemoved(t);
        }
        if let Some(t) = self.tokens.completed {
            let _ = w.RemoveEnumerationCompleted(t);
        }
        if let Some(t) = self.tokens.stopped {
            let _ = w.RemoveStopped(t);
        }
    }
}

// ---------------------------------------------------------------------------
// Worker state.

#[derive(Clone)]
struct Endpoint {
    id: String,
    kind: Kind,
    connected: bool,
    class_hint: Option<u32>,
}

struct Device {
    name: String,
    container: Option<GUID>,
    endpoints: Vec<Endpoint>,
    /// Resolved once per device and remembered (also for the disconnect).
    audio: Option<bool>,
    /// Connection state last reported to the UI (or learned silently).
    shown: Option<bool>,
    /// When it was reported; `None` = learned silently, no throttle window.
    shown_at: Option<Instant>,
    /// A throttled report is due at this time.
    due: Option<Instant>,
}

impl Device {
    fn connected(&self) -> bool {
        self.endpoints.iter().any(|e| e.connected)
    }
}

/// What the lookups need, detached from the worker's maps.
struct Snapshot {
    container: Option<GUID>,
    endpoints: Vec<Endpoint>,
    audio: Option<bool>,
}

impl Snapshot {
    /// An endpoint of `kind`, preferring a connected one.
    fn endpoint(&self, kind: Kind) -> Option<&Endpoint> {
        let mut of_kind = self.endpoints.iter().filter(|e| e.kind == kind);
        let first = of_kind.clone().next();
        of_kind.find(|e| e.connected).or(first)
    }
}

#[derive(Default)]
struct Slot {
    watch: Option<Watch>,
    generation: u32,
    enumerated: bool,
    /// Index into `Kind::property_sets`.
    level: usize,
    restarts: u32,
    restart_at: Option<Instant>,
}

struct Worker {
    sink: EventSink,
    tx: Sender<Msg>,
    devices: HashMap<String, Device>,
    /// Endpoint id -> device key.
    keys: HashMap<String, String>,
    slots: [Slot; 2],
    /// La batería de los dispositivos (Notchi, spec de dispositivos 5.3):
    /// encendida, cuándo toca la próxima ronda y lo último que se mandó.
    devices_on: bool,
    battery_due: Option<Instant>,
    battery_sent: HashMap<String, notchi_core::devices::DeviceReading>,
}

/// COM apartment membership for the current thread.
struct ComApartment {
    initialized: bool,
}

impl ComApartment {
    fn enter_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() {
            crate::pwarn!("bluetooth: CoInitializeEx failed ({hr:?})");
        }
        Self { initialized: hr.is_ok() }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { CoUninitialize() };
        }
    }
}

fn run(sink: EventSink, tx: Sender<Msg>, rx: Receiver<Msg>) {
    // Declared first so it is dropped last, after every WinRT object.
    let com = ComApartment::enter_mta();
    if !com.initialized {
        return;
    }
    let mut w = Worker {
        sink,
        tx,
        devices: HashMap::new(),
        keys: HashMap::new(),
        slots: Default::default(),
        devices_on: false,
        battery_due: None,
        battery_sent: HashMap::new(),
    };
    let started = Kind::ALL.iter().filter(|k| w.start_watch(**k)).count();
    if started == 0 {
        crate::pwarn!("bluetooth: no device watcher could start; pop-ups disabled");
        return;
    }

    loop {
        let msg = match w.next_deadline() {
            Some(due) => match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            },
        };
        match msg {
            Some(Msg::Shutdown) => break,
            Some(m) => w.handle(m),
            None => {}
        }
        w.tick(Instant::now());
    }
    w.stop_all();
}

impl Worker {
    fn start_watch(&mut self, kind: Kind) -> bool {
        let slot = &mut self.slots[kind.index()];
        slot.generation = slot.generation.wrapping_add(1);
        slot.enumerated = false;
        for level in slot.level..3 {
            match Watch::start(kind, level, slot.generation, &self.tx) {
                Ok(watch) => {
                    slot.watch = Some(watch);
                    slot.level = level;
                    return true;
                }
                Err(e) => crate::pwarn!("bluetooth: {} watcher (property set {level}) failed to start ({e})", kind.label()),
            }
        }
        false
    }

    fn stop_all(&mut self) {
        for slot in &mut self.slots {
            if let Some(watch) = slot.watch.take() {
                watch.stop();
            }
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let devices = self.devices.values().filter_map(|d| d.due);
        let restarts = self.slots.iter().filter_map(|s| s.restart_at);
        let battery = self.battery_due.filter(|_| self.devices_on);
        devices.chain(restarts).chain(battery).min()
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Added { gen, seen } => {
                let Some(silent) = self.live(seen.kind, gen) else { return };
                self.on_added(seen, silent);
            }
            Msg::Changed {
                gen,
                kind,
                id,
                connected,
                at,
            } => {
                let Some(silent) = self.live(kind, gen) else { return };
                self.on_changed(&id, connected, at, silent);
            }
            Msg::Enumerated { gen, kind } => {
                if self.live(kind, gen).is_some() {
                    self.slots[kind.index()].enumerated = true;
                    crate::pinfo!("bluetooth: {} watcher ready", kind.label());
                    // Los ya conectados al arrancar: su batería también.
                    if self.devices_on {
                        self.battery_due = Some(Instant::now());
                    }
                }
            }
            Msg::SetDevices(on) => {
                self.devices_on = on;
                if on {
                    self.battery_due = Some(Instant::now());
                } else {
                    self.battery_due = None;
                    for (_, r) in self.battery_sent.drain() {
                        self.sink.send(AppEvent::DeviceGone {
                            id: r.id,
                            source: r.source,
                        });
                    }
                }
            }
            Msg::RefreshDevices => {
                if self.devices_on {
                    self.battery_due = Some(Instant::now());
                }
            }
            Msg::Stopped { gen, kind, aborted } => {
                if self.live(kind, gen).is_some() {
                    self.on_stopped(kind, aborted);
                }
            }
            Msg::Shutdown => {}
        }
    }

    /// `Some(silent)` when the message comes from the current watcher of
    /// `kind`; `silent` while its initial enumeration is still running.
    fn live(&self, kind: Kind, gen: u32) -> Option<bool> {
        let slot = &self.slots[kind.index()];
        (slot.watch.is_some() && slot.generation == gen).then_some(!slot.enumerated)
    }

    fn on_added(&mut self, seen: Seen, silent: bool) {
        let key = match self.keys.get(&seen.id) {
            Some(k) => k.clone(),
            None => match &seen.container {
                Some(c) => format!("{c:?}"),
                None => format!("aep:{}", seen.id),
            },
        };
        let dev = self.devices.entry(key.clone()).or_insert_with(|| Device {
            name: String::new(),
            container: None,
            endpoints: Vec::new(),
            audio: None,
            shown: None,
            shown_at: None,
            due: None,
        });
        let was = dev.connected();
        // Classic endpoints carry the user-facing name; LE names are a fallback.
        if !seen.name.is_empty() && (dev.name.is_empty() || seen.kind == Kind::Classic) {
            dev.name = seen.name;
        }
        dev.container = dev.container.or(seen.container);
        match dev.endpoints.iter_mut().find(|e| e.id == seen.id) {
            Some(e) => {
                e.connected = true;
                e.class_hint = seen.class_hint.or(e.class_hint);
            }
            None => dev.endpoints.push(Endpoint {
                id: seen.id.clone(),
                kind: seen.kind,
                connected: true,
                class_hint: seen.class_hint,
            }),
        }
        self.keys.insert(seen.id, key.clone());
        self.transition(&key, was, seen.at, silent);
    }

    /// Only for endpoints we already know (an unknown one that connects
    /// arrives as `Added`, with its name).
    fn on_changed(&mut self, id: &str, connected: bool, at: Instant, silent: bool) {
        let Some(key) = self.keys.get(id).cloned() else { return };
        let Some(dev) = self.devices.get_mut(&key) else { return };
        let was = dev.connected();
        let Some(e) = dev.endpoints.iter_mut().find(|e| e.id == id) else {
            return;
        };
        e.connected = connected;
        self.transition(&key, was, at, silent);
    }

    fn on_stopped(&mut self, kind: Kind, aborted: bool) {
        let slot = &mut self.slots[kind.index()];
        if let Some(watch) = slot.watch.take() {
            watch.stop();
        }
        if !slot.enumerated && slot.level < 2 {
            // It died before finishing; maybe a requested property is the
            // problem on this build. Ask for less next time.
            slot.level += 1;
        }
        slot.enumerated = false;
        crate::pwarn!(
            "bluetooth: {} watcher {}",
            kind.label(),
            if aborted { "aborted" } else { "stopped" }
        );

        // Its endpoints are unknown now; the restart re-learns the connected
        // ones silently.
        for dev in self.devices.values_mut() {
            let mut changed = false;
            for e in dev.endpoints.iter_mut().filter(|e| e.kind == kind && e.connected) {
                e.connected = false;
                changed = true;
            }
            if changed {
                dev.shown = Some(dev.connected());
                dev.shown_at = None;
                dev.due = None;
            }
        }

        self.schedule_restart(kind);
    }

    fn schedule_restart(&mut self, kind: Kind) {
        let slot = &mut self.slots[kind.index()];
        if slot.restarts < MAX_RESTARTS {
            slot.restarts += 1;
            slot.restart_at = Some(Instant::now() + RESTART_DELAY * slot.restarts);
        } else {
            crate::pwarn!("bluetooth: {} watcher keeps failing; giving up", kind.label());
        }
    }

    /// Apply a possible connection change of device `key` (`was` = state
    /// before the endpoint update) with throttling.
    fn transition(&mut self, key: &str, was: bool, at: Instant, silent: bool) {
        let Some(dev) = self.devices.get_mut(key) else { return };
        let now = dev.connected();
        if now == was {
            return;
        }
        if silent {
            dev.shown = Some(now);
            dev.shown_at = None;
            dev.due = None;
            return;
        }
        match dev.shown_at {
            Some(t) if at.saturating_duration_since(t) < DEBOUNCE => {
                // Inside the window: one trailing report, decided when it ends.
                dev.due = Some(t + DEBOUNCE);
            }
            _ => {
                dev.due = None;
                if dev.shown != Some(now) {
                    self.report(key, now, at);
                }
            }
        }
    }

    /// Fire due throttled reports and watcher restarts.
    fn tick(&mut self, now: Instant) {
        let due: Vec<String> = self
            .devices
            .iter()
            .filter(|(_, d)| d.due.is_some_and(|t| t <= now))
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            let Some(dev) = self.devices.get_mut(&key) else { continue };
            dev.due = None;
            let connected = dev.connected();
            if dev.shown != Some(connected) {
                self.report(&key, connected, now);
            }
        }
        if self.devices_on && self.battery_due.is_some_and(|t| t <= now) {
            self.battery_round(now);
        }
        for kind in Kind::ALL {
            let slot = &mut self.slots[kind.index()];
            if slot.restart_at.is_some_and(|t| t <= now) {
                slot.restart_at = None;
                if self.start_watch(kind) {
                    crate::pinfo!("bluetooth: {} watcher restarted", kind.label());
                } else {
                    self.schedule_restart(kind);
                }
            }
        }
    }

    /// Look up details (bounded) and send the pop-up event.
    fn report(&mut self, key: &str, connected: bool, at: Instant) {
        let Some(dev) = self.devices.get(key) else { return };
        let snap = Snapshot {
            container: dev.container,
            endpoints: dev.endpoints.clone(),
            audio: dev.audio,
        };
        let (audio, battery) = describe(&snap, connected);

        let Some(dev) = self.devices.get_mut(key) else { return };
        if audio.is_some() {
            dev.audio = audio;
        }
        dev.shown = Some(connected);
        dev.shown_at = Some(at);
        let name = if dev.name.is_empty() {
            FALLBACK_NAME.to_string()
        } else {
            dev.name.clone()
        };
        let audio = audio.unwrap_or(false);
        crate::pinfo!(
            "bluetooth: device {} (audio {audio}, battery {})",
            if connected { "connected" } else { "disconnected" },
            battery.map_or_else(|| "unknown".to_string(), |b| format!("{b}%"))
        );
        if self.devices_on && (connected || self.battery_sent.contains_key(key)) {
            self.battery_due = Some(Instant::now());
        }
        self.sink.send(AppEvent::Bluetooth {
            name,
            connected,
            battery,
            audio,
        });
    }

    /// Lee la batería de los conectados (con los plazos de siempre) y manda
    /// lo que cambió; los que se fueron, `DeviceGone`. La próxima ronda, en
    /// `POLL_EVERY_S` si queda alguno conectado (spec de dispositivos, 5.3).
    fn battery_round(&mut self, now: Instant) {
        use notchi_core::devices::{Battery, DeviceReading, Source};
        let connected: Vec<String> = self.devices.iter().filter(|(_, d)| d.connected()).map(|(k, _)| k.clone()).collect();
        let mut seen = Vec::new();
        for key in &connected {
            let Some(dev) = self.devices.get(key) else { continue };
            let snap = Snapshot {
                container: dev.container,
                endpoints: dev.endpoints.clone(),
                audio: dev.audio,
            };
            let (audio, battery) = describe(&snap, true);
            let Some(dev) = self.devices.get_mut(key) else { continue };
            if audio.is_some() {
                dev.audio = audio;
            }
            let Some(pct) = battery else { continue };
            let r = DeviceReading {
                id: device_id(key, dev.container),
                source: Source::Bluetooth,
                name: dev.name.clone(),
                kind: kind_from(audio.unwrap_or(false), &dev.name),
                battery: Some(Battery {
                    percent: pct,
                    charging: None,
                }),
                asleep: false,
            };
            seen.push(key.clone());
            if self.battery_sent.get(key) != Some(&r) {
                self.battery_sent.insert(key.clone(), r.clone());
                self.sink.send(AppEvent::Device(r));
            }
        }
        let gone: Vec<String> = self.battery_sent.keys().filter(|k| !seen.contains(k)).cloned().collect();
        for key in gone {
            if let Some(r) = self.battery_sent.remove(&key) {
                self.sink.send(AppEvent::DeviceGone {
                    id: r.id,
                    source: r.source,
                });
            }
        }
        let poll = Duration::from_secs_f64(notchi_core::devices::schedule::POLL_EVERY_S);
        // Solo si alguno da batería: si no, hasta que se conecte otro.
        self.battery_due = (!seen.is_empty()).then(|| now + poll);
    }
}

/// El id de un dispositivo Bluetooth: su contenedor, con el mismo formato
/// que el de HID (`{GUID}` en mayúsculas), para que se unan (D139).
fn device_id(key: &str, container: Option<GUID>) -> notchi_core::devices::DeviceId {
    match container {
        Some(g) => notchi_core::devices::DeviceId::container(&format!("{{{g:?}}}").to_uppercase(), None),
        None => notchi_core::devices::DeviceId(format!("bt:{key}")),
    }
}

/// El tipo de un dispositivo Bluetooth: de audio, cascos; si no, por su
/// nombre (la clase de Windows solo dice "periférico").
fn kind_from(audio: bool, name: &str) -> notchi_core::devices::DeviceKind {
    use notchi_core::devices::DeviceKind;
    if audio {
        return DeviceKind::Headset;
    }
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["mouse", "ratón", "raton", "mx master", "trackball"]) {
        DeviceKind::Mouse
    } else if has(&["keyboard", "teclado", "keys"]) {
        DeviceKind::Keyboard
    } else if has(&["controller", "gamepad", "mando", "dualsense", "dualshock", "joy-con"]) {
        DeviceKind::Gamepad
    } else if has(&["buds", "headphone", "headset", "auricular", "cascos", "airpods"]) {
        DeviceKind::Headset
    } else {
        DeviceKind::Other
    }
}

// ---------------------------------------------------------------------------
// Lookups (worker thread only; every wait is bounded).

/// `(audio, battery)` for a report. Battery only for connects.
fn describe(dev: &Snapshot, connected: bool) -> (Option<bool>, Option<u8>) {
    let deadline = Instant::now() + LOOKUP_BUDGET;
    let mut audio = dev.audio.or_else(|| audio_from_hints(&dev.endpoints));
    let mut battery = None;

    if audio.is_none() {
        if let Some(ep) = dev.endpoint(Kind::Classic) {
            audio = classic_is_audio(&ep.id, soon(OPEN_TIMEOUT, deadline));
        }
    }
    if connected {
        if let Some(c) = &dev.container {
            battery = pnp_battery(c, soon(PNP_TIMEOUT, deadline));
        }
    }
    let want_battery = connected && battery.is_none();
    if want_battery || audio.is_none() {
        if let Some(ep) = dev.endpoint(Kind::Le) {
            let probe = le_probe(&ep.id, want_battery && ep.connected, audio.is_none(), soon(GATT_TIMEOUT, deadline));
            audio = audio.or(probe.audio);
            battery = battery.or(probe.battery);
        }
    }
    (audio, battery)
}

/// `Some(true)` if any endpoint's class says audio, `Some(false)` if every
/// endpoint's class is known and none does, else `None`.
fn audio_from_hints(endpoints: &[Endpoint]) -> Option<bool> {
    let mut all_known = !endpoints.is_empty();
    for e in endpoints {
        match e.class_hint {
            Some(h) if is_audio_class(e.kind, h) => return Some(true),
            Some(_) => {}
            None => all_known = false,
        }
    }
    all_known.then_some(false)
}

fn is_audio_class(kind: Kind, hint: u32) -> bool {
    match kind {
        // Major class number, or a raw Class of Device (major in bits 8..=12).
        Kind::Classic => {
            let major = if hint > 0x1F { (hint >> 8) & 0x1F } else { hint };
            major == BluetoothMajorClass::AudioVideo.0 as u32
        }
        Kind::Le => LE_AUDIO_CATEGORIES.contains(&hint),
    }
}

/// Classic device: Class of Device major class.
fn classic_is_audio(id: &str, deadline: Instant) -> Option<bool> {
    let dev = wait(deadline, || BluetoothDevice::FromIdAsync(&HSTRING::from(id)))?;
    let major = dev.ClassOfDevice().and_then(|c| c.MajorClass());
    let _ = dev.Close();
    major
        .ok()
        .filter(|m| *m != BluetoothMajorClass::Miscellaneous)
        .map(|m| m == BluetoothMajorClass::AudioVideo)
}

/// The Windows-maintained battery level on any PnP node of the device.
fn pnp_battery(container: &GUID, deadline: Instant) -> Option<u8> {
    let aqs = HSTRING::from(format!("System.Devices.ContainerId:=\"{}\"", braced(container)));
    let props = IIterable::<HSTRING>::try_from(vec![HSTRING::from(PKEY_BATTERY)]).ok()?;
    let nodes = wait(deadline, || {
        DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&aqs, &props, DeviceInformationKind::Device)
    })?;
    let n = nodes.Size().ok()?;
    (0..n).find_map(|i| {
        let p = nodes.GetAt(i).ok()?.Properties().ok()?;
        prop_u32(&p, PKEY_BATTERY).filter(|v| *v <= 100).map(|v| v as u8)
    })
}

#[derive(Default)]
struct LeProbe {
    audio: Option<bool>,
    battery: Option<u8>,
}

/// LE device: appearance category and/or the GATT battery level.
fn le_probe(id: &str, want_battery: bool, want_audio: bool, deadline: Instant) -> LeProbe {
    let mut out = LeProbe::default();
    let Some(dev) = wait(deadline, || BluetoothLEDevice::FromIdAsync(&HSTRING::from(id))) else {
        return out;
    };
    if want_audio {
        out.audio = dev
            .Appearance()
            .and_then(|a| a.Category())
            .ok()
            .filter(|c| *c != 0)
            .map(|c| is_audio_class(Kind::Le, u32::from(c)));
    }
    if want_battery {
        out.battery = gatt_battery(&dev, deadline);
    }
    let _ = dev.Close();
    out
}

/// Battery Service 0x180F / Battery Level 0x2A19.
fn gatt_battery(dev: &BluetoothLEDevice, deadline: Instant) -> Option<u8> {
    let service_uuid = GattServiceUuids::Battery().ok()?;
    let level_uuid = GattCharacteristicUuids::BatteryLevel().ok()?;
    let mut found = None;
    for mode in [BluetoothCacheMode::Cached, BluetoothCacheMode::Uncached] {
        // After a timeout the next `wait` returns at once (deadline passed).
        let Some(result) = wait(deadline, || dev.GetGattServicesForUuidWithCacheModeAsync(service_uuid, mode)) else {
            continue;
        };
        if result.Status().ok() != Some(GattCommunicationStatus::Success) {
            continue;
        }
        let Ok(services) = result.Services() else { continue };
        let n = services.Size().unwrap_or(0);
        for i in 0..n {
            let Ok(service) = services.GetAt(i) else { continue };
            if found.is_none() {
                found = read_battery_level(&service, level_uuid, deadline);
            }
            // Each service object holds a GATT session reference.
            let _ = service.Close();
        }
        if n > 0 {
            break;
        }
    }
    found
}

fn read_battery_level(service: &GattDeviceService, level_uuid: GUID, deadline: Instant) -> Option<u8> {
    let chars = wait(deadline, || {
        service.GetCharacteristicsForUuidWithCacheModeAsync(level_uuid, BluetoothCacheMode::Cached)
    })?;
    if chars.Status().ok()? != GattCommunicationStatus::Success {
        return None;
    }
    let list = chars.Characteristics().ok()?;
    if list.Size().ok()? == 0 {
        return None;
    }
    let characteristic = list.GetAt(0).ok()?;
    let read = wait(deadline, || {
        characteristic.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
    })?;
    if read.Status().ok()? != GattCommunicationStatus::Success {
        return None;
    }
    let value = read.Value().ok()?;
    if value.Length().ok()? == 0 {
        return None;
    }
    let level = DataReader::FromBuffer(&value).ok()?.ReadByte().ok()?;
    (level <= 100).then_some(level)
}

/// Run a WinRT async operation and wait for it until `deadline` (cancelling
/// it on timeout). Blocks the calling worker thread only.
fn wait<T, F>(deadline: Instant, start: F) -> Option<T>
where
    T: windows::core::RuntimeType + 'static,
    F: FnOnce() -> Result<IAsyncOperation<T>>,
{
    let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
    let op = start().ok()?;
    let (tx, rx) = mpsc::channel();
    let handler = AsyncOperationCompletedHandler::<T>::new(move |_, status| {
        let _ = tx.send(status);
        Ok(())
    });
    if op.SetCompleted(&handler).is_err() {
        let _ = op.Cancel();
        return None;
    }
    match rx.recv_timeout(left) {
        Ok(AsyncStatus::Completed) => op.GetResults().ok(),
        Ok(_) => None,
        Err(_) => {
            let _ = op.Cancel();
            None
        }
    }
}

/// `now + limit`, but never past `deadline`.
fn soon(limit: Duration, deadline: Instant) -> Instant {
    (Instant::now() + limit).min(deadline)
}

// ---------------------------------------------------------------------------
// Property helpers.

fn prop_value(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<IPropertyValue> {
    let key = HSTRING::from(key);
    if !map.HasKey(&key).unwrap_or(false) {
        return None;
    }
    // A present-but-empty property comes back as null, which is an Err here.
    map.Lookup(&key).ok()?.cast::<IPropertyValue>().ok()
}

fn prop_u32(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<u32> {
    let v = prop_value(map, key)?;
    match v.Type().ok()? {
        PropertyType::UInt8 => v.GetUInt8().ok().map(u32::from),
        PropertyType::UInt16 => v.GetUInt16().ok().map(u32::from),
        PropertyType::UInt32 => v.GetUInt32().ok(),
        PropertyType::Int16 => v.GetInt16().ok().and_then(|x| u32::try_from(x).ok()),
        PropertyType::Int32 => v.GetInt32().ok().and_then(|x| u32::try_from(x).ok()),
        _ => None,
    }
}

fn prop_bool(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<bool> {
    let v = prop_value(map, key)?;
    (v.Type().ok()? == PropertyType::Boolean).then(|| v.GetBoolean().ok()).flatten()
}

fn prop_guid(map: &IMapView<HSTRING, IInspectable>, key: &str) -> Option<GUID> {
    let v = prop_value(map, key)?;
    (v.Type().ok()? == PropertyType::Guid).then(|| v.GetGuid().ok()).flatten()
}

/// Real device containers only (not "none" or the local machine's).
fn usable_container(g: &GUID) -> bool {
    const LOCAL_MACHINE: GUID = GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff);
    *g != GUID::zeroed() && *g != LOCAL_MACHINE
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, the form AQS expects.
fn braced(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchi_core::devices::DeviceKind;

    #[test]
    fn audio_is_headset() {
        assert_eq!(kind_from(true, "Lo que sea"), DeviceKind::Headset);
        assert_eq!(kind_from(false, "MX Master 3S"), DeviceKind::Mouse);
        assert_eq!(kind_from(false, "Teclado K380"), DeviceKind::Keyboard);
        assert_eq!(kind_from(false, "Xbox Wireless Controller"), DeviceKind::Gamepad);
        assert_eq!(kind_from(false, "Galaxy Buds2"), DeviceKind::Headset);
        assert_eq!(kind_from(false, "Altavoz"), DeviceKind::Other);
    }

    #[test]
    fn container_id_matches_the_hid_format() {
        let g = GUID::from_u128(0x87db2639_a446_5f4e_84d0_aa1453664f6f);
        assert_eq!(device_id("k", Some(g)).0, "ctr:{87DB2639-A446-5F4E-84D0-AA1453664F6F}");
        assert_eq!(device_id("k", None).0, "bt:k");
    }
}
