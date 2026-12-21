//! Lo que ve el cristal de la pantalla (D113): una copia del trozo bajo la
//! ventana del notch, para que el cristal la doble, la esmerile y la tiña.
//!
//! Solo corre con el Esmerilado o el Líquido elegidos y el notch a la vista.
//! Un hilo propio tiene un dispositivo Direct3D en el adaptador del monitor
//! del notch y duplica esa salida (DXGI Desktop Duplication). La ventana del
//! notch queda fuera de las capturas (`window::exclude_from_capture`), así
//! que la copia enseña lo que hay debajo, nunca el notch. Windows solo
//! entrega un fotograma cuando el escritorio cambió; el hilo copia el
//! rectángulo de la ventana y, si esos píxeles de verdad difieren de la
//! última copia, la guarda y despierta al hilo de la UI.
//!
//! La copia vive en memoria y se sobrescribe cada vez: nunca se guarda, se
//! anota en el log ni se envía. Las interrupciones (el escritorio seguro de
//! un aviso de UAC, un cambio de modo o una reconexión de la pantalla, un
//! reinicio de la GPU) se esperan. Solo lo que no va a cambiar hace rendirse
//! del todo, y el notch pasa al ahumado: una pantalla girada, o una que este
//! PC no deja copiar (Escritorio remoto, o ningún adaptador que la enseñe la
//! puede copiar). Una pantalla en HDR se copia en medios flotantes y se pasa
//! aquí a sRGB de 8 bits (`notchi_core::hdr`); a cualquier otra se le piden
//! 8 bits, a los que Windows convierte aunque su gestión del color componga
//! el escritorio en 16. El log dice por qué.

use crate::events::{AppEvent, EventSink};
use notchi_core::hdr::{white_from_level, HalfToSrgb, DEFAULT_WHITE};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;

/// Una copia del rectángulo de la ventana: BGRA, de arriba abajo, `w * 4`
/// bytes por fila, hecha con la esquina de la ventana en (`left`, `top`)
/// píxeles de pantalla.
pub struct Frame {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u8>,
    pub left: i32,
    pub top: i32,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Starting,
    Running,
    /// Se rindió del todo (el notch pinta el ahumado); por qué, para el log.
    Failed(String),
}

struct Shared {
    /// El rectángulo de la ventana del notch en píxeles de pantalla.
    rect: Mutex<RECT>,
    /// Sube cuando el rectángulo se mueve: el hilo empieza una duplicación
    /// nueva, que entrega la pantalla entera de una vez.
    rect_gen: AtomicU64,
    latest: Mutex<Option<Arc<Frame>>>,
    generation: AtomicU64,
    status: Mutex<Status>,
    stop: AtomicBool,
    /// Lo mínimo entre dos esperas de un fotograma, en ms (O2): el notch
    /// cerrado no necesita más de 20 copias por segundo de lo de detrás, y así
    /// el puntero y lo que cambia en el resto del monitor no despiertan al
    /// hilo cientos de veces por segundo.
    pace_ms: AtomicU32,
    /// La frecuencia del monitor copiado (Hz; 0 mientras no se sabe), para la
    /// fluidez Máxima (D134).
    refresh_hz: AtomicU32,
}

pub struct Backdrop {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    taken: u64,
}

impl Backdrop {
    /// Empieza a copiar `rect` (píxeles de pantalla) en `monitor`.
    pub fn start(sink: EventSink, monitor: isize, rect: RECT) -> Self {
        let shared = Arc::new(Shared {
            rect: Mutex::new(rect),
            rect_gen: AtomicU64::new(0),
            latest: Mutex::new(None),
            generation: AtomicU64::new(0),
            status: Mutex::new(Status::Starting),
            stop: AtomicBool::new(false),
            pace_ms: AtomicU32::new(notchi_core::glass_prefs::pace_ms(
                notchi_core::glass_prefs::Fluency::Normal,
                false,
                0,
            )),
            refresh_hz: AtomicU32::new(0),
        });
        let s = shared.clone();
        let tell = sink.clone();
        let thread = std::thread::Builder::new()
            .name("notchi-backdrop".into())
            .spawn(move || {
                let status = match run(&s, &sink, monitor) {
                    Ok(()) => return,
                    Err(why) => why,
                };
                crate::pinfo!("glass: screen copy stopped ({status}); smoke style instead");
                *s.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Failed(status);
                sink.send(AppEvent::Backdrop);
            })
            .ok();
        if thread.is_none() {
            *shared.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Failed("couldn't start the copy thread".into());
            tell.send(AppEvent::Backdrop);
        }
        Self { shared, thread, taken: 0 }
    }

    /// El ritmo máximo de la copia, en ms entre dos esperas (O2, D134;
    /// `notchi_core::glass_prefs::pace_ms`).
    pub fn set_pace(&self, ms: u32) {
        self.shared.pace_ms.store(ms, Ordering::Relaxed);
    }

    /// La frecuencia del monitor copiado (0 mientras no se sabe).
    pub fn refresh_hz(&self) -> u32 {
        self.shared.refresh_hz.load(Ordering::Relaxed)
    }

    /// La ventana del notch se movió o cambió de tamaño.
    pub fn set_rect(&self, rect: RECT) {
        let mut r = self.shared.rect.lock().unwrap_or_else(|p| p.into_inner());
        if *r != rect {
            *r = rect;
            self.shared.rect_gen.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// La copia más nueva, una vez cada una.
    pub fn take_new(&mut self) -> Option<Arc<Frame>> {
        if self.shared.generation.load(Ordering::Acquire) == self.taken {
            return None;
        }
        let f = self.shared.latest.lock().unwrap_or_else(|p| p.into_inner()).clone()?;
        self.taken = f.generation;
        Some(f)
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // O27: no se espera al hilo en el de la UI (hasta 250 ms al cambiar
        // de estilo, A19). Despierta al menos cada 250 ms, ve `stop` y termina
        // solo; lo que comparte vive en el `Arc`.
        drop(self.thread.take());
    }
}

/// Cada salida que enseña `monitor`, con su adaptador. Los portátiles con dos
/// GPU pueden listar la pantalla en las dos; solo la que la mueve la copia.
unsafe fn find_outputs(monitor: isize) -> std::result::Result<Vec<(IDXGIAdapter1, IDXGIOutput, DXGI_OUTPUT_DESC)>, String> {
    let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| format!("no DXGI factory: {e}"))?;
    let mut found = Vec::new();
    let mut a = 0;
    while let Ok(adapter) = factory.EnumAdapters1(a) {
        let mut o = 0;
        while let Ok(output) = adapter.EnumOutputs(o) {
            if let Ok(desc) = output.GetDesc() {
                if desc.Monitor == HMONITOR(monitor as *mut core::ffi::c_void) {
                    found.push((adapter.clone(), output, desc));
                }
            }
            o += 1;
        }
        a += 1;
    }
    if found.is_empty() {
        return Err("the notch's monitor isn't on any adapter's outputs".into());
    }
    Ok(found)
}

fn luid(adapter: &IDXGIAdapter1) -> Option<(u32, i32)> {
    unsafe { adapter.GetDesc1().ok().map(|d| (d.AdapterLuid.LowPart, d.AdapterLuid.HighPart)) }
}

unsafe fn device_on(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
        D3D_FEATURE_LEVEL_9_3,
    ];
    let (mut dev, mut ctx) = (None, None);
    D3D11CreateDevice(
        adapter,
        D3D_DRIVER_TYPE_UNKNOWN,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        Some(&levels),
        D3D11_SDK_VERSION,
        Some(&mut dev),
        None,
        Some(&mut ctx),
    )?;
    match (dev, ctx) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(windows::Win32::Foundation::E_FAIL.into()),
    }
}

/// La pantalla está en HDR (Windows le manda HDR10).
unsafe fn is_hdr(output: &IDXGIOutput) -> bool {
    output
        .cast::<IDXGIOutput6>()
        .ok()
        .and_then(|o| o.GetDesc1().ok())
        .is_some_and(|d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)
}

/// El brillo del contenido SDR de Windows en la pantalla `gdi`
/// ("\\.\DISPLAY1"), en unidades scRGB (1,0 = 80 nits): dónde queda el blanco
/// de las ventanas en un escritorio HDR.
unsafe fn sdr_white(gdi: &str) -> Option<f32> {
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
    for p in paths.iter().take(np as usize) {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
            continue;
        }
        if !String::from_utf16_lossy(&source.viewGdiDeviceName)
            .trim_end_matches('\0')
            .eq_ignore_ascii_case(gdi)
        {
            continue;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size: std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                adapterId: p.targetInfo.adapterId,
                id: p.targetInfo.id,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut white.header) != 0 {
            return None;
        }
        return Some(white_from_level(white.SDRWhiteLevel));
    }
    None
}

/// Duplica `output`: una pantalla en HDR en medios flotantes (la versión de 8
/// bits de Windows sale pálida), cualquier otra en el BGRA de 8 bits que
/// muestrea el cristal. La gestión del color de Windows también puede
/// componer un escritorio SDR en 16 bits; pedir 8 hace que Windows convierta.
unsafe fn duplicate(output: &IDXGIOutput, dev: &ID3D11Device, hdr: bool) -> std::result::Result<IDXGIOutputDuplication, String> {
    let formats: &[DXGI_FORMAT] = if hdr {
        &[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM]
    } else {
        &[DXGI_FORMAT_B8G8R8A8_UNORM]
    };
    let dup = match output.cast::<IDXGIOutput5>() {
        Ok(o5) => o5.DuplicateOutput1(dev, 0, formats),
        Err(_) => output
            .cast::<IDXGIOutput1>()
            .map_err(|e| format!("no IDXGIOutput1: {e}"))?
            .DuplicateOutput(dev),
    };
    dup.map_err(|e| {
        if e.code() == DXGI_ERROR_UNSUPPORTED {
            format!("Windows can't copy this display from the adapter that drives it ({e})")
        } else if e.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE {
            format!("too many screen copies running ({e})")
        } else {
            format!("screen copy refused ({e})")
        }
    })
}

/// `r` menos `origin`, recortado a `w`×`h`.
fn local(r: RECT, origin: (i32, i32), w: i32, h: i32) -> RECT {
    RECT {
        left: (r.left - origin.0).clamp(0, w),
        top: (r.top - origin.1).clamp(0, h),
        right: (r.right - origin.0).clamp(0, w),
        bottom: (r.bottom - origin.1).clamp(0, h),
    }
}

fn overlaps(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Si algún rectángulo sucio o movido del fotograma toca `area`. `meta` es el
/// tamaño en bytes de los metadatos del fotograma, que acota las dos listas.
unsafe fn frame_touches(
    dup: &IDXGIOutputDuplication,
    meta: u32,
    area: &RECT,
    moves: &mut Vec<DXGI_OUTDUPL_MOVE_RECT>,
    dirty: &mut Vec<RECT>,
) -> bool {
    if meta == 0 {
        return true;
    }
    let move_size = std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>();
    moves.resize(meta as usize / move_size + 1, DXGI_OUTDUPL_MOVE_RECT::default());
    let mut used = 0u32;
    if dup
        .GetFrameMoveRects((moves.len() * move_size) as u32, moves.as_mut_ptr(), &mut used)
        .is_err()
    {
        return true;
    }
    if moves[..(used as usize / move_size).min(moves.len())]
        .iter()
        .any(|m| overlaps(&m.DestinationRect, area))
    {
        return true;
    }
    let rect_size = std::mem::size_of::<RECT>();
    dirty.resize(meta as usize / rect_size + 1, RECT::default());
    let mut used = 0u32;
    if dup
        .GetFrameDirtyRects((dirty.len() * rect_size) as u32, dirty.as_mut_ptr(), &mut used)
        .is_err()
    {
        return true;
    }
    dirty[..(used as usize / rect_size).min(dirty.len())]
        .iter()
        .any(|d| overlaps(d, area))
}

/// Las interrupciones se esperan con una pausa que crece; una pantalla que
/// nunca se dejó copiar ni una vez se da por perdida pasado este tiempo.
const NEVER_WORKED: Duration = Duration::from_secs(10);

/// Pausa antes de reintentar tras una interrupción (`tries` hasta ahora).
fn backoff(s: &Shared, tries: u32) -> bool {
    let wait = Duration::from_millis((100u64 << tries.min(4)).min(1000));
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if s.stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// El bucle de copia. Ok(()) cuando se le pide parar; Err(por qué) si no puede seguir.
fn run(s: &Shared, sink: &EventSink, monitor: isize) -> std::result::Result<(), String> {
    unsafe {
        let started = Instant::now();
        let mut device: Option<(ID3D11Device, ID3D11DeviceContext)> = None;
        // El adaptador en el que vive `device`.
        let mut device_on_luid = None;
        let mut staging: Option<(ID3D11Texture2D, i32, i32, DXGI_FORMAT)> = None;
        // Donde se copia; pasa a la `Frame` solo si cambió algo.
        let mut spare: Vec<u8> = Vec::new();
        // De medios flotantes a sRGB de 8 bits, para el blanco SDR para el que
        // se hizo (solo con una pantalla en HDR).
        let mut to_srgb: Option<HalfToSrgb> = None;
        let (mut moves, mut dirty) = (Vec::new(), Vec::new());
        let mut last: Option<Arc<Frame>> = None;
        let mut announced = false;
        let mut tries = 0u32;
        // Reintentar tras una interrupción, salvo al parar o si esta pantalla
        // nunca funcionó (entonces `why` es el motivo para rendirse).
        let retry = |tries: &mut u32, announced: bool, why: String| -> std::result::Result<bool, String> {
            if !announced && started.elapsed() > NEVER_WORKED {
                return Err(why);
            }
            *tries += 1;
            Ok(backoff(s, *tries))
        };
        'dup: loop {
            if s.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            // Las pantallas se mueven, giran y reconectan: se busca de nuevo cada vez.
            let found = match find_outputs(monitor) {
                Ok(v) => v,
                Err(why) => {
                    if !retry(&mut tries, announced, why)? {
                        return Ok(());
                    }
                    continue;
                }
            };
            let rect_gen = s.rect_gen.load(Ordering::Relaxed);
            // Primero el adaptador que funcionó la última vez, luego los demás.
            let mut order: Vec<usize> = (0..found.len()).collect();
            order.sort_by_key(|&i| luid(&found[i].0) != device_on_luid);
            let mut why = String::new();
            let mut got = None;
            for i in order {
                let (adapter, output, odesc) = &found[i];
                if !matches!(odesc.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED) {
                    return Err("the display is rotated".into());
                }
                if device.is_none() || luid(adapter) != device_on_luid {
                    match device_on(adapter) {
                        Ok(d) => {
                            device = Some(d);
                            device_on_luid = luid(adapter);
                            staging = None;
                        }
                        Err(e) => {
                            why = format!("no Direct3D device on the display's adapter: {e}");
                            device = None;
                            continue;
                        }
                    }
                }
                let Some((dev, _)) = device.as_ref() else { continue };
                let hdr = is_hdr(output);
                match duplicate(output, dev, hdr) {
                    Ok(d) => {
                        got = Some((d, *odesc, hdr));
                        break;
                    }
                    Err(e) => {
                        // Se niega mientras hay un aviso de UAC o la pantalla de
                        // bloqueo, o durante un cambio de modo; el dispositivo puede
                        // ser de antes de un reinicio; o este adaptador solo lista la
                        // pantalla que mueve otra GPU.
                        why = e;
                        device = None;
                    }
                }
            }
            let Some((dup, odesc, hdr)) = got else {
                if !retry(&mut tries, announced, why)? {
                    return Ok(());
                }
                continue;
            };
            let Some((dev, ctx)) = device.clone() else { continue };
            let origin = (odesc.DesktopCoordinates.left, odesc.DesktopCoordinates.top);
            let name = String::from_utf16_lossy(&odesc.DeviceName).trim_end_matches('\0').to_string();
            // Las ventanas SDR quedan al brillo SDR de Windows en un escritorio
            // HDR; cualquier otra cosa en medios flotantes tiene el blanco en 1,0.
            let white = if hdr { sdr_white(&name).unwrap_or(DEFAULT_WHITE) } else { 1.0 };
            // La tabla (64 KB) solo hace falta con HDR.
            if !hdr {
                to_srgb = None;
            } else if to_srgb.as_ref().map(|t| t.white()) != Some(white) {
                to_srgb = Some(HalfToSrgb::new(white));
            }
            let ddesc = dup.GetDesc();
            let (ow, oh) = (ddesc.ModeDesc.Width as i32, ddesc.ModeDesc.Height as i32);
            let rate = ddesc.ModeDesc.RefreshRate;
            s.refresh_hz.store(rate.Numerator / rate.Denominator.max(1), Ordering::Relaxed);
            let mut fresh = true; // una duplicación nueva empieza con la pantalla entera
            let mut last_wait: Option<Instant> = None;
            loop {
                if s.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                // O2: como mucho una vuelta por `pace_ms`. Desktop Duplication
                // acumula lo que cambia entre medias (rectángulos sucios
                // incluidos), así que no se pierde nada: solo se agrupa.
                if let Some(t) = last_wait {
                    let pace = Duration::from_millis(s.pace_ms.load(Ordering::Relaxed) as u64);
                    let left = pace.saturating_sub(t.elapsed());
                    if !left.is_zero() {
                        std::thread::sleep(left);
                        continue;
                    }
                }
                last_wait = Some(Instant::now());
                if s.rect_gen.load(Ordering::Relaxed) != rect_gen {
                    continue 'dup;
                }
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res: Option<IDXGIResource> = None;
                match dup.AcquireNextFrame(250, &mut info, &mut res) {
                    Ok(()) => {}
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                    Err(e) => {
                        // Perdida (cambio de escritorio o de modo) o la GPU se
                        // reinició: de nuevo desde la pantalla, tras una pausa.
                        if e.code() == DXGI_ERROR_DEVICE_REMOVED || e.code() == DXGI_ERROR_DEVICE_RESET {
                            device = None;
                        }
                        if !retry(&mut tries, announced, format!("frame wait failed: {e}"))? {
                            return Ok(());
                        }
                        continue 'dup;
                    }
                }
                let rect = *s.rect.lock().unwrap_or_else(|p| p.into_inner());
                let area = local(rect, origin, ow, oh);
                let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
                let wanted = w > 0
                    && h > 0
                    && area.right > area.left
                    && area.bottom > area.top
                    && info.LastPresentTime != 0
                    && (fresh || frame_touches(&dup, info.TotalMetadataBufferSize, &area, &mut moves, &mut dirty));
                let mut copied = None;
                if wanted {
                    if let Some(tex) = res.as_ref().and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                        let mut tdesc = D3D11_TEXTURE2D_DESC::default();
                        tex.GetDesc(&mut tdesc);
                        let half = tdesc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT;
                        if tdesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM && !half {
                            let _ = dup.ReleaseFrame();
                            return Err(format!("the display sends {:?} pixels", tdesc.Format));
                        }
                        let convert = if half { to_srgb.as_ref() } else { None };
                        match copy_area(
                            &dev,
                            &ctx,
                            &tex,
                            tdesc.Format,
                            convert,
                            &mut staging,
                            area,
                            rect,
                            origin,
                            w,
                            h,
                            &mut spare,
                        ) {
                            Ok(()) => copied = Some(()),
                            Err(e) => crate::pwarn!("glass: copying the screen failed ({e})"),
                        }
                    }
                }
                let _ = dup.ReleaseFrame();
                tries = 0;
                if copied.is_some() {
                    fresh = false;
                    // Los rectángulos sucios también cubren redibujados que no
                    // cambiaron nada: entonces el búfer se queda para la próxima.
                    let same = last
                        .as_ref()
                        .is_some_and(|l| l.w == w && l.h == h && l.left == rect.left && l.top == rect.top && l.px == spare);
                    if !same {
                        let px = std::mem::take(&mut spare);
                        let generation = s.generation.load(Ordering::Relaxed) + 1;
                        let f = Arc::new(Frame {
                            w,
                            h,
                            px,
                            left: rect.left,
                            top: rect.top,
                            generation,
                        });
                        *s.latest.lock().unwrap_or_else(|p| p.into_inner()) = Some(f.clone());
                        s.generation.store(generation, Ordering::Release);
                        last = Some(f);
                        if !announced {
                            announced = true;
                            *s.status.lock().unwrap_or_else(|p| p.into_inner()) = Status::Running;
                            let mode = if hdr {
                                format!(", HDR, SDR white {:.0} nits", white * 80.0)
                            } else {
                                String::new()
                            };
                            crate::pinfo!("glass: screen copy on ({name}, {ow}x{oh}{mode}, window {w}x{h} px)");
                        }
                        sink.send(AppEvent::Backdrop);
                    }
                }
            }
        }
    }
}

/// Copia el rectángulo de la ventana de la imagen del escritorio (BGRA de 8
/// bits, o medios flotantes pasados por `to_srgb`) a memoria como BGRA de 8
/// bits. (La ventana está en esta pantalla; lo que quede fuera conserva una
/// copia anterior.)
#[allow(clippy::too_many_arguments)]
unsafe fn copy_area(
    dev: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    desktop: &ID3D11Texture2D,
    format: DXGI_FORMAT,
    to_srgb: Option<&HalfToSrgb>,
    staging: &mut Option<(ID3D11Texture2D, i32, i32, DXGI_FORMAT)>,
    area: RECT,
    rect: RECT,
    origin: (i32, i32),
    w: i32,
    h: i32,
    out: &mut Vec<u8>,
) -> Result<()> {
    if !staging.as_ref().is_some_and(|s| s.1 == w && s.2 == h && s.3 == format) {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut tex = None;
        dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
        *staging = tex.map(|t| (t, w, h, format));
    }
    let Some((st, ..)) = staging.as_ref() else {
        return Err(windows::Win32::Foundation::E_FAIL.into());
    };
    // Dónde cae dentro de la ventana la parte visible de ella.
    let (dx, dy) = ((area.left + origin.0 - rect.left) as u32, (area.top + origin.1 - rect.top) as u32);
    let src = D3D11_BOX {
        left: area.left as u32,
        top: area.top as u32,
        front: 0,
        right: area.right as u32,
        bottom: area.bottom as u32,
        back: 1,
    };
    ctx.CopySubresourceRegion(st, 0, dx, dy, 0, desktop, 0, Some(&src));
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
    let row = w as usize * 4;
    // El búfer de la copia anterior si no se publicó (era igual): sin
    // reservar memoria en cada vuelta (O2).
    out.resize(row * h as usize, 0);
    let half = format == DXGI_FORMAT_R16G16B16A16_FLOAT;
    let built;
    let to_srgb = match (half, to_srgb) {
        (true, None) => {
            built = HalfToSrgb::new(1.0);
            Some(&built)
        }
        (_, t) => t,
    };
    for y in 0..h as usize {
        let line = (m.pData as *const u8).add(y * m.RowPitch as usize);
        let dst = &mut out[y * row..(y + 1) * row];
        if let (true, Some(t)) = (half, to_srgb) {
            t.convert_row(std::slice::from_raw_parts(line, row * 2), dst);
        } else {
            dst.copy_from_slice(std::slice::from_raw_parts(line, row));
        }
    }
    // El alfa del escritorio no significa nada; el esmerilado trata la copia
    // como opaca.
    for a in out.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    ctx.Unmap(st, 0);
    Ok(())
}
