//! El brillo de la pantalla (spec de avisos y HUDs, 6.4; D97): el evento WMI
//! `WmiMonitorBrightnessEvent` de `root\WMI`, en el hilo `notchi-brightness`.
//! Solo existe en pantallas cuyo brillo maneja Windows (portátiles, algunas
//! integradas); en un sobremesa con monitor externo la clase no tiene
//! instancias y el hilo lo dice en el log y termina.

use crate::events::{AppEvent, EventSink};
use windows::core::{w, BSTR, VARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    WBEM_INFINITE,
};

/// `RPC_C_AUTHN_WINNT` y `RPC_C_AUTHZ_NONE` (de `Win32_System_Rpc`, que no
/// hace falta traer entero por dos números).
const AUTHN_WINNT: u32 = 10;
const AUTHZ_NONE: u32 = 0;

/// El HUD de brillo está encendido en los ajustes. El hilo no se puede parar
/// (espera a WMI sin plazo), así que con el HUD apagado deja de mandar
/// eventos (D105).
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Si alguna pantalla activa es interna (la de un portátil o una tableta),
/// la única clase de pantalla cuyo brillo ve WMI. `None` si Windows no lo
/// dice. En un sobremesa con monitores externos no hay que conectarse a WMI
/// en cada arranque para enterarse de que no hay brillo (O26, D122).
pub fn has_internal_display() -> Option<bool> {
    use windows::Win32::Devices::Display::{
        GetDisplayConfigBufferSizes, QueryDisplayConfig, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, QDC_ONLY_ACTIVE_PATHS,
    };
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).0 != 0 {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        )
        .0 != 0
        {
            return None;
        }
        Some(paths.iter().take(np as usize).any(|p| is_internal(p.targetInfo.outputTechnology)))
    }
}

/// Las conexiones de una pantalla integrada en el equipo.
fn is_internal(t: windows::Win32::Devices::Display::DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> bool {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    };
    [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    ]
    .contains(&t)
}

/// Arranca el hilo. No espera a WMI: conectarse puede tardar y el hilo de
/// UI no tiene que notarlo. El primer valor llega como un `Brightness`
/// más (la app lo guarda sin avisar); después, uno por cada cambio. La
/// espera de WMI no se puede despertar, así que el hilo se suelta al salir.
pub fn start(sink: EventSink) -> windows::core::Result<()> {
    std::thread::Builder::new()
        .name("notchi-brightness".into())
        .spawn(move || {
            if let Err(e) = run(&sink) {
                crate::pwarn!("brightness: service not started ({e}); no brightness HUD");
            }
        })
        .map(|_| ())
        .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, format!("brightness thread: {e}")))
}

fn run(sink: &EventSink) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services: IWbemServices = locator.ConnectServer(
            &BSTR::from("ROOT\\WMI"),
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )?;
        CoSetProxyBlanket(
            &services,
            AUTHN_WINNT,
            AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
        let wql = BSTR::from("WQL");
        let now = services.ExecQuery(&wql, &BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness"), flags, None)?;
        let Some(first) = next(&now, 2_000).and_then(|o| byte(&o, w!("CurrentBrightness"))) else {
            // Lo normal en un sobremesa: no es un fallo, no va como aviso.
            crate::pinfo!("brightness: this screen reports no brightness; no brightness HUD");
            return Ok(());
        };
        sink.send(AppEvent::Brightness(first));
        let events = services.ExecNotificationQuery(&wql, &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"), flags, None)?;
        crate::pinfo!("brightness: watching");
        loop {
            let Some(ev) = next(&events, WBEM_INFINITE) else {
                crate::pwarn!("brightness: event query ended");
                return Ok(());
            };
            if let Some(n) = byte(&ev, w!("Brightness")).filter(|_| ENABLED.load(std::sync::atomic::Ordering::Relaxed)) {
                sink.send(AppEvent::Brightness(n));
            }
        }
    }
}

/// El siguiente objeto, esperando como mucho `timeout_ms` (o sin plazo).
fn next(e: &IEnumWbemClassObject, timeout_ms: i32) -> Option<IWbemClassObject> {
    let mut objs = [None];
    let mut n = 0u32;
    let hr = unsafe { e.Next(timeout_ms, &mut objs, &mut n) };
    if hr.is_err() || n == 0 {
        return None;
    }
    objs[0].take()
}

/// Una propiedad entera (0..=100) del objeto.
fn byte(o: &IWbemClassObject, name: windows::core::PCWSTR) -> Option<u8> {
    let mut v = VARIANT::default();
    unsafe { o.Get(name, 0, &mut v, None, None) }.ok()?;
    u32::try_from(&v).ok().map(|n| n.min(100) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    };

    #[test]
    fn only_built_in_screens_count_for_brightness() {
        assert!(is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL));
        assert!(!is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI));
        assert!(!is_internal(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL));
    }

    #[test]
    fn this_desktop_answers_whether_it_has_a_built_in_screen() {
        // Depende de la sesión de Windows (como `displays_lists_the_primary_monitor`).
        assert!(has_internal_display().is_some());
    }
}
