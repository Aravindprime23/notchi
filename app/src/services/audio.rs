//! Volumen maestro (Core Audio): avisos de cambio y ajuste desde el notch.
//!
//! Un hilo MTA propio posee el `IMMDeviceEnumerator` y el
//! `IAudioEndpointVolume` del dispositivo de salida por defecto (rol consola).
//! Los cambios de volumen llegan en un hilo del motor de audio por
//! [`VolumeCallback::OnNotify`], que solo toma un cerrojo breve, descarta
//! duplicados y dispositivos viejos, y envía `AppEvent::Volume`.
//! Los cambios de dispositivo por defecto llegan por [`DeviceClient`], que
//! solo despierta al hilo; el hilo se vuelve a enlazar al dispositivo nuevo
//! (Core Audio prohíbe (des)registrar desde sus propias devoluciones) e
//! informa de su estado. `set_volume` viaja por el mismo canal.
//!
//! Coste en reposo: el hilo duerme en un `recv` bloqueante; nada sondea.

use crate::events::{AppEvent, EventSink};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{implement, Result, PCWSTR};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, AUDCLNT_E_DEVICE_INVALIDATED, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// Cuánto espera `Drop` a que el hilo se desregistre antes de soltarlo.
const STOP_TIMEOUT: Duration = Duration::from_millis(800);

/// Vigilante del volumen maestro. Al soltarlo se desregistra todo.
pub struct AudioService {
    tx: Sender<Msg>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl AudioService {
    pub fn start(sink: EventSink) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let client_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("notchi-audio".into())
            .spawn(move || {
                worker(sink, rx, client_tx);
                let _ = done_tx.send(());
            })
            .map_err(|e| windows::core::Error::new(E_FAIL, format!("audio thread: {e}")))?;
        Ok(Self {
            tx,
            done,
            thread: Some(thread),
        })
    }

    /// Pone el volumen maestro (0..=1); nunca bloquea.
    pub fn set_volume(&self, level: f32) {
        let _ = self.tx.send(Msg::Set(level));
    }

    /// Silencia o quita el silencio del volumen maestro; nunca bloquea.
    pub fn set_mute(&self, muted: bool) {
        let _ = self.tx.send(Msg::Mute(muted));
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        let Some(thread) = self.thread.take() else { return };
        match self.done.recv_timeout(STOP_TIMEOUT) {
            // Terminó (o murió): el join es inmediato.
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
            }
            Err(RecvTimeoutError::Timeout) => crate::pwarn!("audio: worker did not stop in time; detaching it"),
        }
    }
}

enum Msg {
    /// El dispositivo de salida por defecto (rol consola o multimedia) cambió.
    DefaultChanged,
    /// Poner el volumen maestro a este nivel (0..=1).
    Set(f32),
    /// Silenciar (true) o quitar el silencio.
    Mute(bool),
    Shutdown,
}

// ---------------------------------------------------------------------------
// Publicación: deduplicación y filtro de dispositivos viejos, compartida con
// las devoluciones COM.

struct GateState {
    /// Sube en cada re-enlace; las devoluciones de dispositivos viejos se ignoran.
    generation: u32,
    /// Último informe (nivel en pasos de 1/10000, silenciado).
    last: Option<(u32, bool)>,
    /// Aún no llegó ningún informe de esta generación: el siguiente es el
    /// del dispositivo recién enlazado, no un cambio del usuario (D92).
    fresh: bool,
}

impl GateState {
    /// Qué informar por `level`/`muted` de la generación `generation`: nada
    /// si viene de un dispositivo viejo o repite el último informe.
    #[cfg(test)]
    fn accept(&mut self, generation: u32, level: f32, muted: bool) -> Option<(f32, bool)> {
        self.accept_user(generation, level, muted).map(|(l, m, _)| (l, m))
    }

    /// Como [`GateState::accept`], y si el informe es un cambio del usuario
    /// (todos menos el primero de cada generación).
    fn accept_user(&mut self, generation: u32, level: f32, muted: bool) -> Option<(f32, bool, bool)> {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
        let key = ((level * 10_000.0).round() as u32, muted);
        if self.generation != generation {
            return None;
        }
        let user = !std::mem::take(&mut self.fresh);
        if self.last == Some(key) {
            return None;
        }
        self.last = Some(key);
        Some((level, muted, user))
    }
}

struct Gate {
    sink: EventSink,
    state: Mutex<GateState>,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        // Un cerrojo envenenado solo significa que otro hilo falló a medias;
        // los dos campos planos siguen teniendo sentido.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Empieza una generación nueva (antes de enlazar otro dispositivo).
    fn next_generation(&self) -> u32 {
        let mut s = self.lock();
        s.generation = s.generation.wrapping_add(1);
        s.fresh = true;
        s.generation
    }

    /// Informa de `level`/`muted` salvo que venga de un dispositivo viejo o
    /// repita el último informe. Barato: un cerrojo, sin reservar memoria en
    /// el camino del duplicado. Enviar con el cerrojo tomado mantiene los
    /// informes ordenados respecto a los re-enlaces.
    fn publish(&self, generation: u32, level: f32, muted: bool) {
        let mut s = self.lock();
        if let Some((level, muted, user)) = s.accept_user(generation, level, muted) {
            self.sink.send(AppEvent::Volume { level, muted, user });
        }
    }
}

// ---------------------------------------------------------------------------
// Devoluciones COM.

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    gate: Arc<Gate>,
    generation: u32,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Core Audio pasa null o una estructura válida mientras dura
        // esta llamada; solo se leen dos campos.
        if let Some(data) = unsafe { pnotify.as_ref() } {
            self.gate.publish(self.generation, data.fMasterVolume, data.bMuted.as_bool());
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceClient {
    tx: Sender<Msg>,
}

impl IMMNotificationClient_Impl for DeviceClient_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        // Nunca tocar Core Audio desde aquí: solo despertar al hilo.
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            let _ = self.tx.send(Msg::DefaultChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Hilo de servicio.

/// Pertenencia del hilo actual a un apartamento COM.
struct ComApartment {
    initialized: bool,
}

impl ComApartment {
    fn enter_mta() -> Self {
        // S_OK y S_FALSE necesitan su CoUninitialize; un fallo
        // (p. ej. RPC_E_CHANGED_MODE) no debe equilibrarse.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() {
            crate::pwarn!("audio: CoInitializeEx failed ({hr:?})");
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

/// El dispositivo que se escucha. El objeto de devolución vive (y queda
/// registrado) exactamente lo que dura este enlace.
struct Binding {
    id: String,
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Binding {
    fn unbind(self) {
        match unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) } {
            // Un dispositivo desconectado ya no está, ni su registro.
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => {}
            Err(e) => crate::pwarn!("audio: UnregisterControlChangeNotify failed ({e})"),
            Ok(()) => {}
        }
    }
}

fn worker(sink: EventSink, rx: Receiver<Msg>, client_tx: Sender<Msg>) {
    // Declarado primero para que se suelte el último, tras todo objeto COM.
    let com = ComApartment::enter_mta();
    if !com.initialized {
        return;
    }

    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            crate::pwarn!("audio: MMDeviceEnumerator unavailable ({e}); volume disabled");
            return;
        }
    };

    let client: IMMNotificationClient = DeviceClient { tx: client_tx }.into();
    let client_registered = match unsafe { enumerator.RegisterEndpointNotificationCallback(&client) } {
        Ok(()) => true,
        Err(e) => {
            crate::pwarn!("audio: default-device notifications unavailable ({e})");
            false
        }
    };

    let gate = Arc::new(Gate {
        sink,
        state: Mutex::new(GateState {
            generation: 0,
            last: None,
            fresh: true,
        }),
    });
    // El primer informe hace de estado inicial, que la app muestra sin aviso.
    let mut binding = rebind(&enumerator, &gate, None);

    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Shutdown => break,
            Msg::Set(level) => {
                let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
                if let Some(b) = &binding {
                    // El OnNotify que esto provoca pasa por el mismo Gate.
                    if let Err(e) = unsafe { b.volume.SetMasterVolumeLevelScalar(level, std::ptr::null()) } {
                        crate::pwarn!("audio: setting the volume failed ({e})");
                    }
                    // Como el deslizador de Windows: mover el volumen por encima
                    // de cero quita el silencio.
                    if level > 0.001 {
                        let _ = unsafe { b.volume.SetMute(false, std::ptr::null()) };
                    }
                }
            }
            Msg::Mute(muted) => {
                if let Some(b) = &binding {
                    // Como con el nivel, el OnNotify que provoca pasa por el Gate.
                    if let Err(e) = unsafe { b.volume.SetMute(muted, std::ptr::null()) } {
                        crate::pwarn!("audio: setting mute failed ({e})");
                    }
                }
            }
            Msg::DefaultChanged => {
                // Un cambio dispara una vez por rol; atender la ráfaga una vez.
                let mut shutdown = false;
                while let Ok(m) = rx.try_recv() {
                    match m {
                        Msg::Shutdown => {
                            shutdown = true;
                            break;
                        }
                        Msg::Set(_) | Msg::Mute(_) | Msg::DefaultChanged => {}
                    }
                }
                if shutdown {
                    break;
                }
                binding = rebind(&enumerator, &gate, binding);
            }
        }
    }

    if let Some(b) = binding {
        b.unbind();
    }
    if client_registered {
        if let Err(e) = unsafe { enumerator.UnregisterEndpointNotificationCallback(&client) } {
            crate::pwarn!("audio: UnregisterEndpointNotificationCallback failed ({e})");
        }
    }
    // `client`, `enumerator` y luego `com` se sueltan aquí, en ese orden.
}

/// Enlaza con el dispositivo por defecto actual (salvo que sea el ya
/// enlazado) e informa de su estado.
fn rebind(enumerator: &IMMDeviceEnumerator, gate: &Arc<Gate>, current: Option<Binding>) -> Option<Binding> {
    let device = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(e) => {
            // Sin ningún dispositivo de salida (todos desconectados o desactivados).
            crate::pinfo!("audio: no default output device ({e})");
            gate.next_generation();
            if let Some(b) = current {
                b.unbind();
            }
            return None;
        }
    };
    let id = device_id(&device);
    if let Some(b) = &current {
        // El mismo dispositivo (repetición por rol de un cambio) y aún vivo.
        // Desconectar y reconectar rápido conserva el id pero invalida el
        // objeto viejo, que entonces falla esta lectura y se re-enlaza abajo.
        if !id.is_empty() && b.id == id && unsafe { b.volume.GetMasterVolumeLevelScalar() }.is_ok() {
            return current;
        }
    }

    // Una generación nueva acalla las devoluciones tardías del dispositivo viejo.
    let generation = gate.next_generation();
    if let Some(b) = current {
        b.unbind();
    }
    match bind(&device, id, gate, generation) {
        Ok(b) => {
            match unsafe { (b.volume.GetMasterVolumeLevelScalar(), b.volume.GetMute()) } {
                (Ok(level), Ok(muted)) => gate.publish(generation, level, muted.as_bool()),
                (Err(e), _) | (_, Err(e)) => crate::pwarn!("audio: reading the volume failed ({e})"),
            }
            Some(b)
        }
        Err(e) => {
            crate::pwarn!("audio: binding the default output device failed ({e})");
            None
        }
    }
}

fn bind(device: &IMMDevice, id: String, gate: &Arc<Gate>, generation: u32) -> Result<Binding> {
    let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let callback: IAudioEndpointVolumeCallback = VolumeCallback {
        gate: Arc::clone(gate),
        generation,
    }
    .into();
    unsafe { volume.RegisterControlChangeNotify(&callback)? };
    Ok(Binding { id, volume, callback })
}

/// El id del dispositivo ("" si no se puede leer).
fn device_id(device: &IMMDevice) -> String {
    match unsafe { device.GetId() } {
        Ok(p) if !p.is_null() => {
            // SAFETY: GetId devuelve una cadena terminada en NUL reservada con
            // CoTaskMemAlloc que es nuestra y se libera exactamente una vez.
            let id = unsafe { p.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
            id
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_drops_repeats_and_stale_generations() {
        let mut g = GateState {
            generation: 1,
            last: None,
            fresh: false,
        };
        assert_eq!(g.accept(1, 0.5, false), Some((0.5, false)));
        // El mismo informe seguido no se repite.
        assert_eq!(g.accept(1, 0.5, false), None);
        // Un cambio de silencio sí.
        assert_eq!(g.accept(1, 0.5, true), Some((0.5, true)));
        // Una generación vieja se ignora aunque traiga otro valor.
        assert_eq!(g.accept(0, 0.9, false), None);
        // Valores raros se acotan.
        assert_eq!(g.accept(1, 1.7, false), Some((1.0, false)));
        assert_eq!(g.accept(1, f32::NAN, false), Some((0.0, false)));
    }

    #[test]
    fn the_first_report_of_a_device_is_not_the_users() {
        let mut g = GateState {
            generation: 1,
            last: None,
            fresh: true,
        };
        // Lo primero tras enlazar un dispositivo (arranque o cambio del de
        // por defecto) no lo hizo el usuario: no saca el HUD (D92).
        assert!(!g.accept_user(1, 0.5, false).unwrap().2);
        assert!(g.accept_user(1, 0.6, false).unwrap().2);
        // Un primer informe repetido se descarta y aun así gasta la marca.
        g.fresh = true;
        assert_eq!(g.accept_user(1, 0.6, false), None);
        assert!(g.accept_user(1, 0.7, false).unwrap().2);
    }
}
