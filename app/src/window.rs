//! Creación de ventanas, elección de monitor y reloj de frames enganchado al vblank.
// Lo que aún no se usa lo usarán los planes siguientes (Música, Shelf, ajustes).
#![allow(dead_code)]

use crate::clock;
use crate::events::{SendHwnd, WM_APP_FRAME};
use notchi_core::frametime::{period_for_hz, VsyncTimeline, OFF_RHYTHM_LIMIT};
use notchi_core::settings::{choose_monitor, MonitorChoice};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, DEVMODEW, DISPLAY_DEVICEW,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ISLAND_CLASS: PCWSTR = w!("Notchi.Island");
pub const HELPER_CLASS: PCWSTR = w!("Notchi.Helper");
pub const VISUAL_CLASS: PCWSTR = w!("Notchi.Visual");
/// La ventana de ajustes (D106).
pub const SETTINGS_CLASS: PCWSTR = w!("Notchi.Settings");

pub type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT;

/// La ventana visual no recibe entrada y casi no tiene nada que atender.
unsafe extern "system" fn visual_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    match msg {
        // WS_EX_TRANSPARENT ya aparta los hit tests; si uno llega, sigue a la ventana del notch (mismo hilo).
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        // El renderer la coloca y dimensiona; cambiar de monitor no debe redimensionarla.
        WM_DPICHANGED => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn register_classes(island_proc: WndProc, helper_proc: WndProc, settings_proc: WndProc) -> Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let icon = LoadIconW(hinst, PCWSTR(1 as _)).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(island_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: ISLAND_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc2 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(helper_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            lpszClassName: HELPER_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc2) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc4 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(settings_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: SETTINGS_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc4) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        let wc3 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(visual_wndproc),
            hInstance: hinst.into(),
            lpszClassName: VISUAL_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc3) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        Ok(())
    }
}

/// El notch: ventana de herramienta sin borde, siempre encima, que no se
/// activa, por capas con alfa por píxel (sin botón en la barra de tareas,
/// nunca roba el foco al hacer clic).
pub fn create_island_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            ISLAND_CLASS,
            w!("Notchi"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )
    }
}

/// La ventana del renderer GPU, creada con su primer frame: muestra lo que
/// dibuja DirectComposition y nunca recibe entrada. La ventana del notch solo
/// lleva entonces la máscara de clics (un bitmap por capas), y ratón, lápiz y
/// toque siguen su alfa. Es propiedad de la del notch, así que queda justo
/// encima de ella cada vez que se eleva.
pub fn create_visual_window(island: HWND) -> Result<HWND> {
    let visual = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            VISUAL_CLASS,
            w!("Notchi"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            island,
            None,
            GetModuleHandleW(None)?,
            None,
        )?
    };
    VISUAL.with(|v| v.set(visual.0 as isize));
    // Lleva los píxeles: fuera de las capturas también si el cristal lo pide (D113).
    if CAPTURE.with(|c| c.get()) {
        unsafe {
            let _ = SetWindowDisplayAffinity(visual, WDA_EXCLUDEFROMCAPTURE);
        }
    }
    Ok(visual)
}

// Ventanas fuera de las capturas (`exclude_from_capture`, `windows_build`):
// lo piden el cristal y el ajuste "Ocultar en capturas" (D117).
thread_local! {
    // Lo que Windows tiene dicho ahora: el notch fuera de las capturas. Solo
    // el hilo de la UI.
    static CAPTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Quién lo pide: el cristal y el usuario. Fuera si cualquiera lo pide.
    static GLASS_WANTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static USER_WANTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // La ventana visual, cuando el renderer GPU la creó (0 antes).
    static VISUAL: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// La ventana visual, si el renderer GPU creó una.
fn visual() -> Option<HWND> {
    let v = VISUAL.with(|v| v.get());
    (v != 0).then_some(HWND(v as *mut core::ffi::c_void))
}

/// El cristal pide dejar el notch fuera de capturas, grabaciones y
/// pantallas compartidas (`on`), o ya no lo pide (D113). Sigue fuera si el
/// usuario lo pidió. True si Windows tiene el notch como se pidió.
pub fn exclude_from_capture(hwnd: HWND, on: bool) -> bool {
    GLASS_WANTS.with(|g| g.set(on));
    let want = on || USER_WANTS.with(|u| u.get());
    apply_capture(hwnd, want)
}

/// El ajuste "Ocultar en capturas" (D117): el notch fuera de las capturas
/// con cualquier estilo. Sin él, fuera solo si el cristal lo pide.
pub fn hide_in_capture(hwnd: HWND, on: bool) {
    USER_WANTS.with(|u| u.set(on));
    let want = on || GLASS_WANTS.with(|g| g.get());
    apply_capture(hwnd, want);
}

/// Deja el notch fuera de las capturas (`on`) o dentro: la ventana del notch
/// y la visual, donde dibuja el renderer GPU. True si Windows tiene lo pedido.
fn apply_capture(hwnd: HWND, on: bool) -> bool {
    if CAPTURE.with(|c| c.get()) == on {
        return true;
    }
    let want = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let set = |h: HWND| unsafe {
        if SetWindowDisplayAffinity(h, want).is_err() {
            return false;
        }
        let mut got = 0u32;
        GetWindowDisplayAffinity(h, &mut got).is_ok() && got == want.0
    };
    // Las dos, aunque la primera se niegue.
    let island = set(hwnd);
    let ok = visual().is_none_or(set) && island;
    if ok {
        CAPTURE.with(|c| c.set(on));
        crate::pinfo!("capture: notch {}", if on { "left out" } else { "back in" });
    } else if on {
        // A medias no sirve: las dos vuelven a las capturas.
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
            if let Some(v) = visual() {
                let _ = SetWindowDisplayAffinity(v, WDA_NONE);
            }
        }
        crate::pwarn!("capture: Windows refused to leave the notch out");
    } else {
        crate::pwarn!("capture: putting the notch back in failed");
    }
    ok
}

/// El número de compilación de Windows (19041 = Windows 10 versión 2004, la
/// primera que sabe dejar una ventana fuera de las capturas en vez de
/// pintarla de negro).
pub fn windows_build() -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().parse().ok()
}

/// Ventana auxiliar oculta: icono de bandeja, registro AppBar (avisos de
/// pantalla completa) y mensajes de energía.
pub fn create_helper_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            HELPER_CLASS,
            w!("Notchi Helper"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub handle: isize,
    /// Rectángulo completo del monitor en píxeles físicos.
    pub rect: RECT,
    /// Área de trabajo (sin la barra de tareas).
    pub work: RECT,
    pub dpi: u32,
}

impl MonitorInfo {
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
    /// Y de la que cuelga el notch: bajo una barra de tareas arriba, si no el borde del monitor.
    pub fn top(&self) -> i32 {
        if self.work.top > self.rect.top && self.work.left <= self.rect.left && self.work.right >= self.rect.right {
            self.work.top
        } else {
            self.rect.top
        }
    }
    pub fn center_x(&self) -> i32 {
        (self.rect.left + self.rect.right) / 2
    }
}

pub fn monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Some(MonitorInfo {
            handle: hmon.0 as isize,
            rect: mi.rcMonitor,
            work: mi.rcWork,
            dpi: dx.max(96),
        })
    }
}

/// Un monitor conectado: su asa, su identificador de dispositivo (no cambia
/// al reconectarlo; D103), su nombre (`\\.\DISPLAY1`), su rectángulo en
/// píxeles de pantalla y si es el principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    pub handle: isize,
    pub id: String,
    pub name: String,
    pub rect: RECT,
    pub primary: bool,
}

/// El `DeviceID` del monitor conectado a la salida `name` (`\\.\DISPLAY1`),
/// o el nombre si Windows no lo da.
fn monitor_id(name: &[u16]) -> Option<String> {
    let mut dd = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplayDevicesW(PCWSTR(name.as_ptr()), 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME) }.as_bool();
    let len = dd.DeviceID.iter().position(|&c| c == 0).unwrap_or(dd.DeviceID.len());
    (ok && len > 0).then(|| String::from_utf16_lossy(&dd.DeviceID[..len]))
}

/// Los monitores conectados ahora mismo.
pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn each(hmon: HMONITOR, _hdc: HDC, _rect: *mut RECT, lp: LPARAM) -> BOOL {
        let out = &mut *(lp.0 as *mut Vec<Display>);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            let len = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            let name = String::from_utf16_lossy(&mi.szDevice[..len]);
            out.push(Display {
                handle: hmon.0 as isize,
                id: monitor_id(&mi.szDevice).unwrap_or_else(|| name.clone()),
                name,
                rect: mi.monitorInfo.rcMonitor,
                primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        BOOL(1)
    }
    let mut out: Vec<Display> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut Vec<Display> as isize));
    }
    out
}

pub fn pick_monitor(choice: &MonitorChoice) -> MonitorInfo {
    let all = displays();
    let keys: Vec<(String, String, bool)> = all.iter().map(|d| (d.id.clone(), d.name.clone(), d.primary)).collect();
    let picked = choose_monitor(choice, &keys).and_then(|(id, _, _)| all.iter().find(|d| &d.id == id));
    // El elegido no está conectado: se usa el principal y la elección se
    // conserva (vuelve sola al reconectarlo; D103).
    let found = picked.is_some_and(|d| match choice {
        MonitorChoice::Primary => true,
        MonitorChoice::Named(n) => &d.name == n,
        MonitorChoice::Device { id, name } => &d.id == id || &d.name == name,
    });
    if !found {
        crate::pinfo!("monitor: the chosen one is not connected; using the primary one");
    }
    let hmon = match picked {
        Some(d) => HMONITOR(d.handle as *mut core::ffi::c_void),
        None => unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) },
    };
    monitor_info(hmon).unwrap_or(MonitorInfo {
        handle: 0,
        rect: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        work: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        },
        dpi: 96,
    })
}

// ---------------------------------------------------------------- reloj de frames

/// Frecuencia de refresco de `hmon` en Hz según su modo actual (0 si no se sabe).
pub fn refresh_hz(hmon: HMONITOR) -> u32 {
    unsafe {
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            return 0;
        }
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if EnumDisplaySettingsW(PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            dm.dmDisplayFrequency
        } else {
            0
        }
    }
}

/// La salida DXGI (pantalla) que muestra `hmon`, si algún adaptador la gobierna.
fn output_for(hmon: HMONITOR) -> Option<IDXGIOutput> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            let mut j = 0;
            while let Ok(output) = adapter.EnumOutputs(j) {
                if output.GetDesc().is_ok_and(|d| d.Monitor == hmon) {
                    return Some(output);
                }
                j += 1;
            }
            i += 1;
        }
        None
    }
}

/// A qué espera el reloj en cada barrido vertical.
enum Vblank {
    /// `WaitForVBlank` en la pantalla del notch: su refresco real (60, 144, 240 Hz).
    Output(IDXGIOutput),
    /// Sin salida DXGI (algunas sesiones remotas): esperar a que DWM componga.
    Dwm,
    /// Ninguna de las dos bloquea bien: dormir un periodo (temporizador).
    Timer,
}

impl Vblank {
    fn for_monitor(hmon: HMONITOR) -> Self {
        match output_for(hmon) {
            Some(o) => Vblank::Output(o),
            None => Vblank::Dwm,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Vblank::Output(_) => "display vblank",
            Vblank::Dwm => "DWM flush",
            Vblank::Timer => "timer",
        }
    }

    /// Bloquea hasta el siguiente vblank. False si la fuente falló. El
    /// temporizador lleva su propio horario en `next_due` (segundos mono).
    fn wait(&self, period: f64, next_due: &mut f64) -> bool {
        match self {
            Vblank::Output(o) => unsafe { o.WaitForVBlank().is_ok() },
            Vblank::Dwm => unsafe { DwmFlush().is_ok() },
            Vblank::Timer => {
                let now = clock::mono();
                if *next_due < now || *next_due > now + 2.0 * period {
                    *next_due = now + period;
                }
                std::thread::sleep(Duration::from_secs_f64(*next_due - now));
                *next_due += period;
                true
            }
        }
    }
}

fn f64_load(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(Ordering::Acquire))
}

fn f64_store(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), Ordering::Release);
}

struct ClockShared {
    active: Mutex<bool>,
    cv: Condvar,
    /// Hay un WM_APP_FRAME en cola sin atender.
    pending: AtomicBool,
    stop: AtomicBool,
    /// Enviar un frame cada n vblanks (1 = a la frecuencia completa).
    divisor: AtomicU32,
    /// Tiempo enganchado (segundos mono) del último vblank.
    latest: AtomicU64,
    /// Estimación del periodo de refresco (segundos).
    period: AtomicU64,
    /// El monitor del notch (HMONITOR); el reloj sigue su pantalla.
    monitor: AtomicIsize,
    /// El reloj se reanudó tras estar parado (lo limpia la UI).
    resumed: AtomicBool,
    /// Vblanks entre el frame anterior enviado y el más reciente.
    periods: AtomicU32,
    /// Frecuencia del modo de pantalla (Hz, 0 = desconocida).
    nominal_hz: AtomicU32,
    /// Cambió la configuración de pantalla: releer la frecuencia y la salida.
    display_changed: AtomicBool,
}

impl ClockShared {
    fn new(hz: u32, monitor: isize) -> Self {
        Self {
            active: Mutex::new(false),
            cv: Condvar::new(),
            pending: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            divisor: AtomicU32::new(1),
            latest: AtomicU64::new(clock::mono().to_bits()),
            period: AtomicU64::new(period_for_hz(hz).to_bits()),
            monitor: AtomicIsize::new(monitor),
            resumed: AtomicBool::new(true),
            periods: AtomicU32::new(1),
            nominal_hz: AtomicU32::new(hz),
            display_changed: AtomicBool::new(false),
        }
    }

    /// Cambia el divisor; si baja, despierta una siesta en curso para que el
    /// siguiente frame llegue en el próximo vblank y no al final de la siesta.
    fn set_divisor(&self, n: u32) {
        let n = n.max(1);
        let old = self.divisor.swap(n, Ordering::Relaxed);
        if n < old {
            let _active = self.active.lock().unwrap();
            self.cv.notify_all();
        }
    }

    /// Duerme `dur` entre frames ambientales tomados con divisor `div`. Vuelve
    /// antes si el divisor baja, el reloj se para o se apaga. Devuelve true si
    /// la siesta se cortó.
    fn nap(&self, div: u32, dur: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + dur;
        let mut active = self.active.lock().unwrap();
        loop {
            if self.stop.load(Ordering::Relaxed) || !*active || self.divisor.load(Ordering::Relaxed) < div {
                return true;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            active = self.cv.wait_timeout(active, deadline - now).unwrap().0;
        }
    }
}

/// Un frame dirigido por vblank, tal como lo ve el hilo de UI.
#[derive(Clone, Copy, Debug)]
pub struct FrameTick {
    /// Tiempo enganchado (segundos mono) del vblank de este frame.
    pub vblank: f64,
    /// Periodo de refresco (segundos).
    pub period: f64,
    /// Primer frame tras estar parado el reloj.
    pub resumed: bool,
    /// Vblanks desde el frame anterior enviado (1 = ninguno saltado).
    pub periods: u32,
}

/// Envía `WM_APP_FRAME` en cada barrido vertical de la pantalla del notch
/// mientras está activo, y duerme (cero CPU) mientras está parado. Los
/// tiempos de frame van enganchados a la pantalla, así que cada paso de
/// animación es un múltiplo exacto de su periodo.
pub struct FrameClock {
    shared: Arc<ClockShared>,
}

impl FrameClock {
    pub fn start(hwnd: SendHwnd, monitor: isize) -> Self {
        let hz = refresh_hz(HMONITOR(monitor as *mut core::ffi::c_void));
        let shared = Arc::new(ClockShared::new(hz, monitor));
        let s = shared.clone();
        std::thread::Builder::new()
            .name("notchi-frame-clock".into())
            .spawn(move || clock_thread(s, hwnd))
            .expect("spawn frame clock");
        Self { shared }
    }

    /// Arrancar (true) o parar (false) el reloj.
    pub fn set_active(&self, on: bool) {
        let mut a = self.shared.active.lock().unwrap();
        if *a != on {
            *a = on;
            self.shared.cv.notify_all();
        }
    }

    /// Enviar cada `n` vblanks (1 = cada refresco).
    pub fn set_divisor(&self, n: u32) {
        self.shared.set_divisor(n);
    }

    /// Seguir la pantalla en la que está el notch y releer su frecuencia
    /// (puede haber cambiado entre 60 y 144 Hz en el mismo monitor).
    pub fn set_monitor(&self, hmon: isize) {
        self.shared.monitor.store(hmon, Ordering::Relaxed);
        self.shared.display_changed.store(true, Ordering::Release);
    }

    /// Frecuencia del modo de pantalla en Hz (estable, a diferencia de [`Self::period`]).
    pub fn nominal_hz(&self) -> f64 {
        match self.shared.nominal_hz.load(Ordering::Relaxed) {
            hz if hz >= 20 => hz as f64,
            _ => 1.0 / self.period(),
        }
    }

    /// Periodo de refresco de la pantalla del notch (segundos).
    pub fn period(&self) -> f64 {
        f64_load(&self.shared.period)
    }

    /// Llamar cuando llega un `WM_APP_FRAME`: el vblank al que pertenece.
    pub fn tick(&self) -> FrameTick {
        FrameTick {
            vblank: f64_load(&self.shared.latest),
            period: self.period(),
            resumed: self.shared.resumed.swap(false, Ordering::AcqRel),
            periods: self.shared.periods.load(Ordering::Acquire),
        }
    }

    /// Llamar cuando un `WM_APP_FRAME` se ha atendido.
    pub fn frame_handled(&self) {
        self.shared.pending.store(false, Ordering::Release);
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
    }
}

fn clock_thread(s: Arc<ClockShared>, hwnd: SendHwnd) {
    let mut monitor = s.monitor.load(Ordering::Relaxed);
    let hmon = |m: isize| HMONITOR(m as *mut core::ffi::c_void);
    let mut src = Vblank::for_monitor(hmon(monitor));
    let mut timeline = VsyncTimeline::new(f64_load(&s.period));
    let mut hz = s.nominal_hz.load(Ordering::Relaxed);
    // Cuándo se leyó por última vez el modo de pantalla (se relee cada
    // segundo mientras corre: los modos cambian sin avisar a un hilo de fondo).
    let mut checked_at = clock::mono();
    crate::pinfo!("frame clock: {} at {:.1} Hz", src.name(), 1.0 / timeline.period());
    // Vblanks contados desde el último frame enviado.
    let mut since_post = u32::MAX;
    // Esperas que volvieron al instante o fallaron seguidas (una fuente que no bloquea).
    let mut bad = 0u32;
    // Cuándo cayó el reloj al temporizador (reintenta la pantalla de vez en
    // cuando), y el siguiente tic del temporizador.
    let mut timer_since = 0.0f64;
    let mut next_due = 0.0f64;
    let mut parked = true;
    loop {
        {
            let mut active = s.active.lock().unwrap();
            if !*active {
                parked = true;
            }
            while !*active && !s.stop.load(Ordering::Relaxed) {
                active = s.cv.wait(active).unwrap();
            }
        }
        if s.stop.load(Ordering::Relaxed) {
            break;
        }
        let mut recheck = s.display_changed.swap(false, Ordering::AcqRel)
            || timeline.off_rhythm() >= OFF_RHYTHM_LIMIT
            || clock::mono() - checked_at > 1.0;
        if parked {
            parked = false;
            recheck = true;
            timeline.reset();
            since_post = u32::MAX;
            s.resumed.store(true, Ordering::Release);
        }
        let m = s.monitor.load(Ordering::Relaxed);
        if recheck || m != monitor {
            checked_at = clock::mono();
            let now_hz = refresh_hz(hmon(m));
            if m != monitor || now_hz != hz {
                monitor = m;
                hz = now_hz;
                s.nominal_hz.store(hz, Ordering::Relaxed);
                src = Vblank::for_monitor(hmon(m));
                bad = 0;
                timeline.set_nominal_period(period_for_hz(hz));
                crate::pinfo!("frame clock: {} at {:.1} Hz", src.name(), 1.0 / timeline.period());
            } else if timeline.off_rhythm() >= OFF_RHYTHM_LIMIT {
                timeline.reset();
            }
        } else if matches!(src, Vblank::Timer) && clock::mono() - timer_since > 5.0 {
            // Puede que la pantalla vuelva a bloquear bien (estaba apagada, cambió de modo).
            src = Vblank::for_monitor(hmon(m));
            bad = 0;
        }

        let period = timeline.period();
        // Con divisor n (frames ambientales), dormir n-1 periodos menos un
        // margen y esperar solo el vblank que toca: despertar en cada
        // refresco para descartar 5 de cada 6 costaba más CPU que los
        // propios frames.
        let div = s.divisor.load(Ordering::Relaxed);
        if div > 1 && since_post != u32::MAX && since_post + 1 < div {
            let skip = (div - since_post - 1) as f64;
            let nap = period * skip - 0.5 * period;
            // Interrumpible: si la UI baja el divisor (empieza un movimiento),
            // el frame siguiente llega en el próximo vblank.
            if nap > 0.001 && s.nap(div, std::time::Duration::from_secs_f64(nap)) {
                continue;
            }
        }
        let t0 = clock::mono();
        let ok = src.wait(period, &mut next_due);
        let raw = clock::mono();
        // Una espera que vuelve en mucho menos de un periodo, una y otra vez,
        // no espera nada: marcar el paso con el temporizador en vez de girar.
        if !ok || raw - t0 < 0.15 * period {
            bad += 1;
            if bad >= 3 && !matches!(src, Vblank::Timer) {
                if timer_since == 0.0 {
                    crate::pwarn!(
                        "frame clock: {} isn't blocking ({}); using the timer",
                        src.name(),
                        if ok { "returns at once" } else { "fails" }
                    );
                }
                src = Vblank::Timer;
                timer_since = raw;
            }
            if !ok || bad >= 3 {
                continue;
            }
        } else {
            bad = 0;
        }

        let (t, n) = timeline.lock(raw);
        if n == 0 {
            continue;
        }
        f64_store(&s.latest, t);
        f64_store(&s.period, timeline.period());
        since_post = since_post.saturating_add(n);
        if since_post < s.divisor.load(Ordering::Relaxed) {
            continue;
        }
        if !s.pending.swap(true, Ordering::AcqRel) {
            s.periods.store(since_post.min(1000), Ordering::Release);
            since_post = 0;
            unsafe {
                let _ = PostMessageW(hwnd.hwnd(), WM_APP_FRAME, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_classes_carry_the_product_name() {
        for class in [ISLAND_CLASS, HELPER_CLASS, VISUAL_CLASS, SETTINGS_CLASS] {
            assert!(unsafe { class.to_string() }.unwrap().starts_with("Notchi."));
        }
    }

    #[test]
    fn a_lower_divisor_cuts_the_nap_short() {
        let s = Arc::new(ClockShared::new(60, 0));
        *s.active.lock().unwrap() = true;
        s.set_divisor(6);
        let waker = s.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            waker.set_divisor(1);
        });
        let t0 = std::time::Instant::now();
        let cut = s.nap(6, std::time::Duration::from_millis(800));
        t.join().unwrap();
        assert!(cut, "la siesta debía cortarse");
        assert!(t0.elapsed() < std::time::Duration::from_millis(300), "{:?}", t0.elapsed());
        // Sin cambios, la siesta dura lo pedido.
        let t1 = std::time::Instant::now();
        assert!(!s.nap(1, std::time::Duration::from_millis(40)));
        assert!(t1.elapsed() >= std::time::Duration::from_millis(35));
    }

    #[test]
    fn displays_lists_the_primary_monitor() {
        let d = displays();
        assert!(d.iter().any(|m| m.primary), "{d:?}");
        assert!(d.iter().all(|m| m.name.starts_with(r"\\.\DISPLAY")), "{d:?}");
    }
}
