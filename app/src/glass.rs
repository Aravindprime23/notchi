//! El renderer del cristal (solo GPU): los estilos Esmerilado y Líquido del
//! cuerpo del notch (D113).
//!
//! La copia de la pantalla (`services::backdrop`) se sube a una textura y se
//! esmerila dos veces con el desenfoque gaussiano de Direct2D (uno ligero y
//! uno fuerte, que se mezclan según el grosor del cristal; el esmerilado usa
//! los dos más fuertes). Antes de cada frame el sombreador de
//! `res/glass.hlsl` dibuja el cristal, la luz del filo y la sombra en una
//! textura del tamaño de la ventana; el frame dibuja esa textura donde el
//! clásico pinta su cuerpo negro, y las páginas encima como siempre.
//!
//! El sombreador se compila la primera vez con el `d3dcompiler_47.dll`
//! de System32 (como gfx.rs carga `dcomp.dll`). Lo que falle aquí deja el
//! notch con el estilo Ahumado, nunca en blanco.
//!
//! Fuera de aquí: el cristal claro y su cambio entre claro y
//! oscuro según lo de detrás (Notchi siempre usa el cristal oscuro con la
//! tinta blanca).

use notchi_core::geom::{Color, Rect};
use notchi_core::glass_prefs::BlurQuality;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::core::{s, w, Interface, Result, HRESULT, PCSTR};
use windows::Win32::Foundation::{FreeLibrary, E_FAIL, E_NOTIMPL, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const SHADER: &str = include_str!("../res/glass.hlsl");

/// Todo lo que el cristal necesita para un frame. Las longitudes, en DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassParams {
    /// El cuerpo del notch y su contorno (como `gfx::notch_segments`).
    pub body: Rect,
    pub radius: f32,
    pub shoulder: f32,
    /// Ancho de la banda del borde y cuánto mira hacia dentro su filo
    /// (`notchi_core::glass`).
    pub bevel: f32,
    pub mag: f32,
    /// 0 = esmerilado ligero (cristal fino) .. 1 = fuerte (grueso).
    pub frost_mix: f32,
    /// Los dos desenfoques (DIPs de desviación típica).
    pub frost: (f32, f32),
    /// Tinte hacia negro.
    pub tint: f32,
    /// Sin copia de la pantalla: el fondo ahumado y su opacidad.
    pub ground: Color,
    /// Brillo del filo, resplandor de dentro y de dónde viene la luz.
    pub rim: f32,
    pub glow: f32,
    pub light_dir: (f32, f32),
    pub shadow_alpha: f32,
    pub shadow_reach: f32,
    pub shadow_drop: f32,
    pub saturation: f32,
    pub dispersion: f32,
    /// Fuerza de la lupa (0 en el esmerilado) y nitidez junto al borde.
    pub lens: f32,
    pub rim_sharp: f32,
    /// Muestrear la copia de la pantalla (false = ahumado aunque la haya).
    pub use_copy: bool,
    /// Dibujar los píxeles de la sonda que se buscan en la copia.
    pub probe: bool,
    /// Dónde cae la esquina de la copia, en píxeles de esta ventana (se hizo
    /// antes de que la ventana se moviera o creciera por última vez).
    pub copy_origin: (f32, f32),
    /// El primer píxel de la sonda en la fila de arriba de la ventana (la
    /// copia se mira en el mismo sitio).
    pub probe_x: i32,
    /// 0 = cristal oscuro .. 1 = claro (D133), y el tinte hacia blanco del claro.
    pub light_mix: f32,
    pub tint_light: f32,
    /// Con qué calidad se esmerila la copia.
    pub blur_quality: BlurQuality,
}

/// La sonda: cuatro píxeles de la fila de arriba del color del primero,
/// movidos estos pasos (r, g, b, en unidades de 8 bits). Invisibles, y
/// demasiado exactos para darse por casualidad en lo que hay bajo el notch.
pub const PROBE_STEPS: [[i16; 3]; 4] = [[0, 0, 0], [2, -1, 1], [-1, 2, -1], [1, 1, -2]];

/// Dónde empieza la sonda en la fila de arriba de la ventana (píxeles).
pub fn probe_x(body: Rect, scale: f32) -> i32 {
    ((body.x + body.w / 2.0) * scale).floor() as i32 - 2
}

/// Si una copia de la pantalla (BGRA, `w` de ancho) enseña la sonda en `x`:
/// Windows metió el notch en su propia copia.
pub fn probe_in(px: &[u8], w: i32, x: i32) -> bool {
    if x < 0 || x + 4 > w {
        return false;
    }
    let rgb = |i: usize| {
        px.get((x as usize + i) * 4..(x as usize + i) * 4 + 3)
            .map(|p| [p[2] as i16, p[1] as i16, p[0] as i16])
    };
    let Some(base) = rgb(0) else { return false };
    // Cerca del negro o del blanco los empujones se recortan: ahí no se lee.
    if base.iter().any(|&v| !(3..=252).contains(&v)) {
        return false;
    }
    (1..4).all(|i| rgb(i).is_some_and(|c| (0..3).all(|k| c[k] - base[k] == PROBE_STEPS[i][k])))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Consts {
    body: [f32; 4],
    shape: [f32; 4],
    lens: [f32; 4],
    tint: [f32; 4],
    light: [f32; 4],
    shadow: [f32; 4],
    copy: [f32; 4],
    probe: [f32; 4],
    origin: [f32; 4],
    lite: [f32; 4],
}

type D3DCompileFn = unsafe extern "system" fn(
    *const c_void,
    usize,
    PCSTR,
    *const c_void,
    *const c_void,
    PCSTR,
    PCSTR,
    u32,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HRESULT;

/// Los dos sombreadores (vértices y píxeles) compilados (O6, D121): una vez
/// por proceso y, entre arranques, en `<caché>\glass-<huella>.cso`; así
/// `d3dcompiler_47.dll` solo se carga la primera vez y cuando cambia
/// `glass.hlsl`, y se suelta al acabar. Antes se compilaba en el hilo de UI
/// con cada creación del dispositivo y la DLL (4,5 MB) se quedaba cargada.
fn shader_code() -> Result<(Vec<u8>, Vec<u8>)> {
    static CODE: std::sync::Mutex<Option<(Vec<u8>, Vec<u8>)>> = std::sync::Mutex::new(None);
    let mut kept = CODE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(c) = kept.as_ref() {
        return Ok(c.clone());
    }
    let dir = crate::paths::cache_dir();
    let name = format!("glass-{:016x}.cso", shader_key(SHADER));
    let path = dir.join(&name);
    let code = match std::fs::read(&path).ok().and_then(|b| unpack_code(&b)) {
        Some(c) => c,
        None => {
            let c = unsafe { compile_both()? };
            // Las de otras versiones del sombreador sobran.
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for e in entries.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.starts_with("glass-") && n.ends_with(".cso") && n != name {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::fs::write(&path, pack_code(&c.0, &c.1)) {
                crate::pwarn!("glass: compiled shader not cached ({e})");
            }
            c
        }
    };
    *kept = Some(code.clone());
    Ok(code)
}

/// Huella del texto del sombreador (FNV-1a de 64 bits) para el nombre del
/// archivo de la caché: otro HLSL, otro archivo.
fn shader_key(src: &str) -> u64 {
    src.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// `[largo del de vértices: u32 LE][vértices][píxeles]`.
fn pack_code(vs: &[u8], ps: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + vs.len() + ps.len());
    out.extend_from_slice(&(vs.len() as u32).to_le_bytes());
    out.extend_from_slice(vs);
    out.extend_from_slice(ps);
    out
}

fn unpack_code(b: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let vs = b.get(4..4 + n)?;
    let ps = b.get(4 + n..)?;
    (!vs.is_empty() && !ps.is_empty() && is_dxbc(vs) && is_dxbc(ps)).then(|| (vs.to_vec(), ps.to_vec()))
}

/// El bytecode de D3D empieza por "DXBC"; un archivo de prueba o dañado no.
fn is_dxbc(code: &[u8]) -> bool {
    code.starts_with(b"DXBC")
}

/// Compila los dos sombreadores con el compilador de System32 y lo suelta.
unsafe fn compile_both() -> Result<(Vec<u8>, Vec<u8>)> {
    let lib = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
    let out = match GetProcAddress(lib, s!("D3DCompile")) {
        Some(f) => {
            let f: D3DCompileFn = std::mem::transmute(f);
            compile(f, s!("vs_main"), s!("vs_4_0")).and_then(|vs| Ok((vs, compile(f, s!("ps_main"), s!("ps_4_0"))?)))
        }
        None => Err(E_NOTIMPL.into()),
    };
    let _ = FreeLibrary(lib);
    out
}

/// Compila `entry` del sombreador para `target` con `D3DCompile`.
unsafe fn compile(f: D3DCompileFn, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    // D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3
    let flags = (1 << 11) | (1 << 15);
    let (mut code, mut errors) = (std::ptr::null_mut(), std::ptr::null_mut());
    let hr = f(
        SHADER.as_ptr() as *const c_void,
        SHADER.len(),
        s!("glass.hlsl"),
        std::ptr::null(),
        std::ptr::null(),
        entry,
        target,
        flags,
        0,
        &mut code,
        &mut errors,
    );
    if !errors.is_null() {
        let e = ID3DBlob::from_raw(errors);
        let msg = std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize());
        let msg = String::from_utf8_lossy(msg);
        if hr.is_err() {
            crate::pwarn!("glass: shader didn't compile: {}", msg.trim());
        }
    }
    hr.ok()?;
    if code.is_null() {
        return Err(E_FAIL.into());
    }
    let blob = ID3DBlob::from_raw(code);
    Ok(std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec())
}

/// Una textura que lee el sombreador, y lo que ve Direct2D de ella.
struct Tex {
    tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    bmp: ID2D1Bitmap1,
}

unsafe fn texture(d3d: &ID3D11Device, dc: &ID2D1DeviceContext, w: i32, h: i32, target: bool, dpi: f32) -> Result<Tex> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w as u32,
        Height: h as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | if target { D3D11_BIND_RENDER_TARGET.0 } else { 0 }) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut tex = None;
    d3d.CreateTexture2D(&desc, None, Some(&mut tex))?;
    let tex = tex.ok_or(windows::core::Error::from(E_FAIL))?;
    let mut srv = None;
    d3d.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
    let srv = srv.ok_or(windows::core::Error::from(E_FAIL))?;
    let surface: IDXGISurface = tex.cast()?;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: if target {
            D2D1_BITMAP_OPTIONS_TARGET
        } else {
            D2D1_BITMAP_OPTIONS_NONE
        },
        colorContext: ManuallyDrop::new(None),
    };
    let bmp = dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
    Ok(Tex { tex, srv, bmp })
}

/// La copia de la pantalla y sus dos esmerilados.
struct Copy {
    sharp: Tex,
    lo: Tex,
    hi: Tex,
    w: i32,
    h: i32,
    /// Para qué escala (px por DIP), qué desenfoques y qué calidad se esmeriló.
    frosted: Option<Frosted>,
}

type Frosted = (f32, (f32, f32), BlurQuality);

/// Desenfoca la copia de `c` en su esmerilado ligero y fuerte.
unsafe fn blur_into(
    blur: &ID2D1Effect,
    dc: &ID2D1DeviceContext,
    c: &Copy,
    scale: f32,
    sigmas: (f32, f32),
    quality: BlurQuality,
) -> Result<()> {
    let opt = match quality {
        BlurQuality::Fast => D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED,
        BlurQuality::Balanced => D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
        BlurQuality::Best => D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY,
    };
    blur.SetValue(
        D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32,
        D2D1_PROPERTY_TYPE_ENUM,
        &(opt.0 as u32).to_le_bytes(),
    )?;
    blur.SetInput(0, &c.sharp.bmp, true);
    let output = blur.GetOutput()?;
    let mut r = Ok(());
    for (target, sigma) in [(&c.lo.bmp, sigmas.0), (&c.hi.bmp, sigmas.1)] {
        r = blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &(sigma * scale).to_le_bytes(),
        );
        if r.is_err() {
            break;
        }
        dc.SetTarget(target);
        dc.SetDpi(96.0, 96.0);
        dc.BeginDraw();
        dc.DrawImage(&output, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_COPY);
        r = dc.EndDraw(None, None);
        dc.SetTarget(None::<&ID2D1Image>);
        if r.is_err() {
            break;
        }
    }
    blur.SetInput(0, None::<&ID2D1Image>, true);
    r
}

/// La textura donde se dibuja el cristal.
struct Out {
    rtv: ID3D11RenderTargetView,
    tex: Tex,
    w: i32,
    h: i32,
    dpi: f32,
}

pub struct GlassPass {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blur: ID2D1Effect,
    copy: Option<Copy>,
    out: Option<Out>,
    /// Sube con cada cambio de la copia o de su esmerilado.
    rev: u64,
    /// Con qué se dibujó la salida la última vez: con lo mismo, la textura
    /// ya tiene ese cristal y el pase se salta (O14).
    drawn: Option<Drawn>,
}

/// Con qué se dibujó la salida: parámetros, zona (px) y revisión de la copia.
type Drawn = (GlassParams, (i32, i32, i32, i32), u64);

/// Lo que decide los píxeles de la salida del cristal (O14).
fn same_glass(last: Option<&Drawn>, p: &GlassParams, area: (i32, i32, i32, i32), rev: u64) -> bool {
    last.is_some_and(|(lp, la, lr)| lp == p && *la == area && *lr == rev)
}

impl GlassPass {
    pub unsafe fn new(d3d: &ID3D11Device, dc: &ID2D1DeviceContext) -> Result<Self> {
        if d3d.GetFeatureLevel().0 < D3D_FEATURE_LEVEL_10_0.0 {
            return Err(E_NOTIMPL.into());
        }
        let (vs_code, ps_code) = shader_code()?;
        let mut vs = None;
        d3d.CreateVertexShader(&vs_code, None, Some(&mut vs))?;
        let mut ps = None;
        d3d.CreatePixelShader(&ps_code, None, Some(&mut ps))?;
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<Consts>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut cb = None;
        d3d.CreateBuffer(&desc, None, Some(&mut cb))?;
        let sdesc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        let mut sampler = None;
        d3d.CreateSamplerState(&sdesc, Some(&mut sampler))?;
        let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        blur.SetValue(
            D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &(D2D1_BORDER_MODE_HARD.0 as u32).to_le_bytes(),
        )?;
        let none = || windows::core::Error::from(E_FAIL);
        Ok(Self {
            vs: vs.ok_or_else(none)?,
            ps: ps.ok_or_else(none)?,
            cb: cb.ok_or_else(none)?,
            sampler: sampler.ok_or_else(none)?,
            blur,
            copy: None,
            out: None,
            rev: 0,
            drawn: None,
        })
    }

    pub fn has_copy(&self) -> bool {
        self.copy.is_some()
    }

    pub fn clear_copy(&mut self) {
        self.copy = None;
        self.rev += 1;
    }

    /// Sube una copia de la pantalla (BGRA, `w`×`h`, el rectángulo de la
    /// ventana) y la esmerila para `scale` píxeles por DIP con `sigmas`.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn set_copy(
        &mut self,
        d3d: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        dc: &ID2D1DeviceContext,
        px: &[u8],
        w: i32,
        h: i32,
        scale: f32,
        sigmas: (f32, f32),
        quality: BlurQuality,
    ) -> Result<()> {
        if w <= 0 || h <= 0 || px.len() < (w * h * 4) as usize {
            return Err(E_FAIL.into());
        }
        if !self.copy.as_ref().is_some_and(|c| c.w == w && c.h == h) {
            self.copy = None;
            let sharp = texture(d3d, dc, w, h, false, 96.0)?;
            let lo = texture(d3d, dc, w, h, true, 96.0)?;
            let hi = texture(d3d, dc, w, h, true, 96.0)?;
            self.copy = Some(Copy {
                sharp,
                lo,
                hi,
                w,
                h,
                frosted: None,
            });
        }
        let Some(c) = self.copy.as_mut() else { return Err(E_FAIL.into()) };
        ctx.UpdateSubresource(&c.sharp.tex, 0, None, px.as_ptr() as *const c_void, (w * 4) as u32, 0);
        c.frosted = None;
        self.rev += 1;
        self.frost(dc, scale, sigmas, quality)
    }

    /// Desenfoca la copia en sus dos esmerilados (otra vez si cambiaron la
    /// escala, los desenfoques o la calidad desde la última).
    unsafe fn frost(&mut self, dc: &ID2D1DeviceContext, scale: f32, sigmas: (f32, f32), quality: BlurQuality) -> Result<()> {
        let key = Some((scale, sigmas, quality));
        let r = match self.copy.as_ref() {
            Some(c) if c.frosted != key => blur_into(&self.blur, dc, c, scale, sigmas, quality),
            _ => return Ok(()),
        };
        self.rev += 1;
        match r {
            Ok(()) => {
                if let Some(c) = self.copy.as_mut() {
                    c.frosted = key;
                }
                Ok(())
            }
            Err(e) => {
                self.copy = None;
                Err(e)
            }
        }
    }

    /// Dibuja el cristal de `p` en la textura de salida, dentro de `area`
    /// (píxeles de la ventana). El frame dibuja luego [`GlassPass::output`]
    /// sobre la misma zona.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn render(
        &mut self,
        d3d: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        dc: &ID2D1DeviceContext,
        surf_w: i32,
        surf_h: i32,
        dpi: f32,
        p: &GlassParams,
        area: RECT,
    ) -> Result<()> {
        let scale = dpi / 96.0;
        if self.copy.is_some() {
            self.frost(dc, scale, p.frost, p.blur_quality)?;
        }
        if !self.out.as_ref().is_some_and(|o| o.w == surf_w && o.h == surf_h && o.dpi == dpi) {
            self.out = None;
            self.drawn = None;
            let tex = texture(d3d, dc, surf_w, surf_h, true, dpi)?;
            let mut rtv = None;
            d3d.CreateRenderTargetView(&tex.tex, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or(windows::core::Error::from(E_FAIL))?;
            self.out = Some(Out {
                rtv,
                tex,
                w: surf_w,
                h: surf_h,
                dpi,
            });
        }
        let Some(out) = self.out.as_ref() else { return Err(E_FAIL.into()) };
        let key = (area.left, area.top, area.right, area.bottom);
        if same_glass(self.drawn.as_ref(), p, key, self.rev) {
            return Ok(());
        }
        self.drawn = None;
        let use_copy = p.use_copy && self.copy.is_some();
        let (cw, ch) = self.copy.as_ref().map_or((1, 1), |c| (c.w, c.h));
        let b = p.body;
        let r = p.radius.min(b.h).min(b.w / 2.0).max(0.0);
        let k = Consts {
            body: [b.x * scale, b.y * scale, (b.x + b.w) * scale, (b.y + b.h) * scale],
            shape: [r * scale, p.shoulder.max(0.0) * scale, scale, if use_copy { 1.0 } else { 0.0 }],
            lens: [
                (p.bevel * scale).max(1.0),
                p.mag * scale,
                notchi_core::glass::RIM_POWER,
                p.frost_mix.clamp(0.0, 1.0),
            ],
            tint: [p.ground.r, p.ground.g, p.ground.b, p.tint],
            light: [p.light_dir.0, p.light_dir.1, p.rim, p.glow],
            shadow: [
                p.shadow_alpha,
                (p.shadow_reach * scale).max(1.0),
                p.shadow_drop * scale,
                if use_copy { 1.0 } else { p.ground.a },
            ],
            copy: [cw as f32, ch as f32, p.saturation, p.dispersion],
            probe: [p.probe_x as f32, if p.probe { 1.0 } else { 0.0 }, p.lens, p.rim_sharp],
            origin: [p.copy_origin.0, p.copy_origin.1, 0.0, 0.0],
            lite: [p.light_mix.clamp(0.0, 1.0), p.tint_light, 0.0, 0.0],
        };
        ctx.UpdateSubresource(&self.cb, 0, None, &k as *const Consts as *const c_void, 0, 0);
        let (x0, y0) = (area.left.clamp(0, surf_w), area.top.clamp(0, surf_h));
        let (x1, y1) = (area.right.clamp(x0, surf_w), area.bottom.clamp(y0, surf_h));
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        let vp = D3D11_VIEWPORT {
            TopLeftX: x0 as f32,
            TopLeftY: y0 as f32,
            Width: (x1 - x0) as f32,
            Height: (y1 - y0) as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        ctx.OMSetRenderTargets(Some(&[Some(out.rtv.clone())]), None::<&ID3D11DepthStencilView>);
        ctx.RSSetViewports(Some(&[vp]));
        ctx.RSSetState(None::<&ID3D11RasterizerState>);
        ctx.OMSetBlendState(None::<&ID3D11BlendState>, None, 0xffff_ffff);
        ctx.IASetInputLayout(None::<&ID3D11InputLayout>);
        ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx.VSSetShader(&self.vs, None);
        ctx.PSSetShader(&self.ps, None);
        let views = match self.copy.as_ref() {
            Some(c) if use_copy => [Some(c.sharp.srv.clone()), Some(c.lo.srv.clone()), Some(c.hi.srv.clone())],
            _ => [None, None, None],
        };
        ctx.PSSetShaderResources(0, Some(&views));
        ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
        ctx.Draw(3, 0);
        ctx.PSSetShaderResources(0, Some(&[None, None, None]));
        ctx.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        self.drawn = Some((*p, key, self.rev));
        Ok(())
    }

    /// Lee de la GPU lo que [`GlassPass::render`] dibujó dentro de `area`
    /// (píxeles de la ventana): BGRA premultiplicado, para seguir enseñando
    /// el cristal por software en el reposo largo (O23).
    pub unsafe fn read_output(&self, d3d: &ID3D11Device, ctx: &ID3D11DeviceContext, area: RECT) -> Result<(u32, u32, Vec<u8>)> {
        let Some(out) = self.out.as_ref().filter(|_| self.drawn.is_some()) else {
            return Err(E_FAIL.into());
        };
        let (x0, y0) = (area.left.clamp(0, out.w), area.top.clamp(0, out.h));
        let (x1, y1) = (area.right.clamp(x0, out.w), area.bottom.clamp(y0, out.h));
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        if w == 0 || h == 0 {
            return Err(E_FAIL.into());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut st = None;
        d3d.CreateTexture2D(&desc, None, Some(&mut st))?;
        let st = st.ok_or(windows::core::Error::from(E_FAIL))?;
        let src = D3D11_BOX {
            left: x0 as u32,
            top: y0 as u32,
            front: 0,
            right: x1 as u32,
            bottom: y1 as u32,
            back: 1,
        };
        ctx.CopySubresourceRegion(&st, 0, 0, 0, 0, &out.tex.tex, 0, Some(&src));
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let row = w as usize * 4;
        let mut px = vec![0u8; row * h as usize];
        for y in 0..h as usize {
            let line = (m.pData as *const u8).add(y * m.RowPitch as usize);
            px[y * row..(y + 1) * row].copy_from_slice(std::slice::from_raw_parts(line, row));
        }
        ctx.Unmap(&st, 0);
        Ok((w, h, px))
    }

    /// Lo que dibujó [`GlassPass::render`], para Direct2D (al DPI del frame).
    pub fn output(&self) -> Option<&ID2D1Bitmap1> {
        self.out.as_ref().map(|o| &o.tex.bmp)
    }
}

// ---------------------------------------------------------------- el cristal en marcha

use crate::events::EventSink;
use crate::gfx::Gfx;
use crate::services::backdrop::{Backdrop, Frame, Status};
use crate::window;
use notchi_core::glass::{shadow_alpha, thickness, tint_for_contrast, Flip, Tuning, LIGHT_DIR, LIGHT_TINT, LIGHT_WHITE};
use notchi_core::glass_prefs::{pace_ms, shadow_scaled, GlassMode, GlassPrefs};
use std::sync::Arc;
use windows::Win32::Foundation::HWND;

/// Lo que dura el fundido entre el cristal oscuro y el claro (segundos).
const FLIP_TIME: f32 = 0.2;

/// El cristal de un frame y lo que la app tiene que hacer con él.
pub struct GlassFrame {
    pub params: GlassParams,
    /// Tinta oscura (`light_mix` >= 0,5): el frame usa `look::GLASS_LIGHT`.
    /// Cambia a mitad del fundido, sin pasar por un gris ilegible.
    pub dark_ink: bool,
    /// El fundido sigue: hace falta otro frame.
    pub fading: bool,
    /// Cuándo vence la espera de un cambio de lado, si la hay: hace falta un
    /// frame entonces (nada más entre medias).
    pub flip_due: Option<f64>,
}

/// Si el cristal es claro este frame. En Automático sigue a lo de detrás con
/// el notch cerrado; abierto se queda con el lado que tenía (spec 5.1). Oscuro
/// y Claro no miran nada y dejan que Automático vuelva a tomar el lado de
/// golpe (`seeded` a false).
pub(crate) fn light_side(mode: GlassMode, flip: &mut Flip, seeded: &mut bool, lum: Option<f32>, open: bool, now: f64) -> bool {
    match mode {
        GlassMode::Dark | GlassMode::Light => {
            *seeded = false;
            flip.light = mode == GlassMode::Light;
            flip.light
        }
        GlassMode::Auto => {
            if let (Some(l), false) = (lum, open) {
                if *seeded {
                    flip.update(l, now);
                } else {
                    flip.settle(l);
                    *seeded = true;
                }
            }
            flip.light
        }
    }
}

/// La mezcla hacia el claro tras `dt` segundos: `FLIP_TIME` de punta a
/// punta, o de golpe con `snap`.
pub(crate) fn step_mix(mix: f32, light: bool, dt: f32, snap: bool) -> f32 {
    let target = if light { 1.0 } else { 0.0 };
    if snap {
        return target;
    }
    let step = dt / FLIP_TIME;
    if mix < target {
        (mix + step).min(target)
    } else {
        (mix - step).max(target)
    }
}

/// Windows 10 versión 2004: la primera que sabe dejar una ventana fuera de
/// las capturas (las anteriores la pintan de negro, y la copia enseñaría un
/// agujero).
pub(crate) const EXCLUDE_FROM_CAPTURE_BUILD: u32 = 19041;

/// El cristal mientras está elegido: la copia de la pantalla, lo que hay
/// bajo el notch y el cristal de cada frame.
pub struct Glass {
    copy: Option<Backdrop>,
    /// El monitor del que es la copia.
    monitor: isize,
    rect: RECT,
    /// El notch está fuera de las capturas.
    excluded: bool,
    /// La copia más reciente, para mirar lo que hay bajo el notch y volver a
    /// subirla tras perder la GPU.
    frame: Option<Arc<Frame>>,
    under: Option<notchi_core::glass::Backdrop>,
    under_px: RECT,
    /// Por qué se dejó de copiar para siempre (ahumado desde entonces, hasta
    /// que el cristal se apague y se vuelva a encender).
    stopped: Option<String>,
    probe_hits: u32,
    /// Dónde dibuja la sonda esta ventana (se pone en cada frame).
    probe_px: i32,
    /// Solo pruebas (`STABAR_SIMULATE=1` con `STABAR_GLASS_CAPTURE=1`): tras
    /// la primera copia se para el hilo, se congela esa copia y se quita la
    /// exclusión, para que las capturas de prueba vean el notch.
    capture_test: bool,
    frozen: bool,
    /// La generación de la copia que está en la GPU: cada copia nueva se
    /// sube (D116).
    uploaded: Option<u64>,
    /// El cambio entre claro y oscuro (D133): el lado, si ya lo tomó, la
    /// mezcla del fundido y si el siguiente frame salta sin fundido.
    flip: Flip,
    flip_seeded: bool,
    light_mix: f32,
    snap: bool,
    /// El modo y el cristal (su `Tuning` de serie) del último frame: si
    /// cambian, se salta sin fundido.
    last_key: Option<(GlassMode, usize)>,
}

impl Glass {
    pub fn new(capture_test: bool) -> Self {
        Self {
            copy: None,
            monitor: 0,
            rect: RECT::default(),
            excluded: false,
            frame: None,
            under: None,
            under_px: RECT::default(),
            stopped: None,
            probe_hits: 0,
            probe_px: 0,
            capture_test,
            frozen: false,
            uploaded: None,
            flip: Flip::new(false),
            flip_seeded: false,
            light_mix: 0.0,
            snap: true,
            last_key: None,
        }
    }

    /// El ritmo de la copia de la pantalla (O2, D134): según la fluidez
    /// elegida, rápido abierto o moviéndose.
    pub fn set_pace(&self, prefs: &GlassPrefs, open: bool, moving: bool) {
        if let Some(c) = &self.copy {
            c.set_pace(pace_ms(prefs.fluency, open || moving, c.refresh_hz()));
        }
    }

    /// Arranca o para la copia de la pantalla: `on` con un estilo de cristal,
    /// el notch a la vista y el renderer GPU dibujando (el ahumado no
    /// necesita copia). `rect` es la ventana en píxeles de pantalla.
    pub fn sync(&mut self, on: bool, hwnd: HWND, sink: &EventSink, monitor: isize, rect: RECT, gfx: &mut Gfx) {
        if !on {
            self.stop(hwnd, gfx);
            return;
        }
        if self.frozen {
            if monitor == self.monitor && rect == self.rect {
                return;
            }
            // La copia congelada ya no es de este sitio: otra nueva.
            self.frozen = false;
            self.drop_frame(gfx);
        }
        if self.copy.is_some() && (monitor != self.monitor || rect != self.rect) {
            if monitor != self.monitor {
                // Otra pantalla: se duplica esa.
                self.copy = None;
                self.drop_frame(gfx);
            } else if let Some(c) = &self.copy {
                // La ventana se movió o creció: se sigue viendo la última copia
                // donde se hizo hasta que llegue la nueva.
                c.set_rect(rect);
                self.under = None;
            }
            self.rect = rect;
        }
        if self.copy.is_some() || self.stopped.is_some() {
            return;
        }
        match window::windows_build() {
            Some(b) if b >= EXCLUDE_FROM_CAPTURE_BUILD => {}
            b => {
                let b = b.map_or("unknown".into(), |b| b.to_string());
                self.stop_for(hwnd, gfx, format!("Windows build {b} can't leave a window out of capture"));
                return;
            }
        }
        if !self.excluded {
            if !window::exclude_from_capture(hwnd, true) {
                self.stop_for(hwnd, gfx, "Windows didn't leave the notch out of capture".into());
                return;
            }
            self.excluded = true;
        }
        self.monitor = monitor;
        self.rect = rect;
        pinfo!("glass: screen copy starting");
        self.copy = Some(Backdrop::start(sink.clone(), monitor, rect));
    }

    fn drop_frame(&mut self, gfx: &mut Gfx) {
        self.frame = None;
        self.under = None;
        self.uploaded = None;
        gfx.glass_clear_copy();
    }

    /// El cristal puede estar en marcha: no se rindió (sin copia posible,
    /// pantalla girada, Windows que no deja excluir el notch...).
    pub fn can_run(&self) -> bool {
        self.stopped.is_none()
    }

    fn include_in_capture(&mut self, hwnd: HWND) {
        if self.excluded {
            window::exclude_from_capture(hwnd, false);
            self.excluded = false;
        }
    }

    fn stop_for(&mut self, hwnd: HWND, gfx: &mut Gfx, why: String) {
        pinfo!("glass: smoke instead ({why})");
        self.stopped = Some(why);
        self.copy = None;
        self.include_in_capture(hwnd);
        self.drop_frame(gfx);
    }

    /// Un aviso del hilo de la copia: toma la copia más nueva. True si el
    /// notch tiene que redibujarse.
    pub fn on_backdrop(&mut self, hwnd: HWND, gfx: &mut Gfx) -> bool {
        let probe_x = self.probe_px;
        let Some(c) = self.copy.as_mut() else { return false };
        if let Status::Failed(why) = c.status() {
            self.stop_for(hwnd, gfx, why);
            return true;
        }
        let Some(f) = c.take_new() else { return false };
        if probe_in(&f.px, f.w, probe_x) {
            // Vista dos veces seguidas: Windows sí mete el notch en la copia.
            self.probe_hits += 1;
            if self.probe_hits >= 2 {
                self.stop_for(hwnd, gfx, "Windows put the notch into its own screen copy".into());
                return true;
            }
            return false;
        }
        self.probe_hits = 0;
        self.frame = Some(f);
        self.under = None;
        if self.capture_test {
            // Pruebas de capturas: la copia se congela y el notch vuelve a
            // las capturas (la copia ya no lo verá).
            self.copy = None;
            self.frozen = true;
            self.include_in_capture(hwnd);
            pinfo!("glass: screen copy frozen for capture tests");
        }
        true
    }

    /// El cristal de este frame para un notch `body` (DIPs) con radio
    /// `radius`, dibujado con los ajustes `prefs` sobre el cristal de serie
    /// `base`. `open`: el notch abierto (no cambia de lado). None si no hay
    /// copia en la GPU (la app pinta el ahumado).
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        body: Rect,
        radius: f32,
        shoulder: f32,
        scale: f32,
        prefs: &GlassPrefs,
        base: &'static Tuning,
        open: bool,
        now: f64,
        dt: f32,
        gfx: &mut Gfx,
    ) -> Option<GlassFrame> {
        let tuning = &prefs.tuning(base);
        // Cada copia nueva se sube (y se esmerila) una vez; también la última
        // otra vez si se perdió la GPU (D116).
        if let Some(f) = self.frame.as_ref() {
            if notchi_core::glass::needs_upload(f.generation, self.uploaded, gfx.glass_has_copy()) {
                if gfx.glass_copy(&f.px, f.w, f.h, tuning.frost, prefs.blur_quality) {
                    self.uploaded = Some(f.generation);
                } else {
                    self.uploaded = None;
                }
            }
        }
        if !gfx.glass_has_copy() {
            return None;
        }
        // La copia puede ser de antes del último movimiento de la ventana:
        // dónde cae ahora.
        let origin = match self.frame.as_ref() {
            Some(f) => (f.left - self.rect.left, f.top - self.rect.top),
            None => (0, 0),
        };
        let px = RECT {
            left: (body.x * scale).floor() as i32 - origin.0,
            top: (body.y * scale).floor() as i32 - origin.1,
            right: ((body.x + body.w) * scale).ceil() as i32 - origin.0,
            bottom: ((body.y + body.h) * scale).ceil() as i32 - origin.1,
        };
        if self.under.is_none() || px != self.under_px {
            let step = (2.0 * scale).max(2.0) as usize;
            self.under = self
                .frame
                .as_ref()
                .and_then(|f| notchi_core::glass::sample_backdrop(&f.px, f.w as usize * 4, (px.left, px.top, px.right, px.bottom), step));
            self.under_px = px;
        }
        let th = thickness(body.h);
        self.probe_px = probe_x(body, scale);
        // Claro u oscuro (D133): un cambio de modo o de cristal salta sin
        // fundido, como el primer frame.
        let key = (prefs.mode, base as *const Tuning as usize);
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            self.snap = true;
            self.flip_seeded = false;
        }
        let light = light_side(
            prefs.mode,
            &mut self.flip,
            &mut self.flip_seeded,
            self.under.map(|u| u.lum),
            open,
            now,
        );
        self.light_mix = step_mix(self.light_mix, light, dt, std::mem::take(&mut self.snap));
        // El material como lo hace el sombreador, esmerilado y avivado.
        let saturated = |c: [f32; 3]| {
            let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            c.map(|v| (l + (v - l) * tuning.saturation).clamp(0.0, 1.0))
        };
        let ink_dark = notchi_core::look::LIGHT.ink;
        let ink_dark = [ink_dark.r, ink_dark.g, ink_dark.b];
        let (tint, tint_light, busy) = match self.under {
            // El oscuro, desde la parte clara de lo de detrás (percentil 85):
            // con un fondo mitad claro y mitad oscuro, el texto blanco se lee
            // también sobre lo claro (D116). El claro, al revés, desde la parte
            // oscura (percentil 15), para la tinta oscura.
            Some(u) => (
                tint_for_contrast(
                    saturated(u.bright),
                    [1.0; 3],
                    [0.0; 3],
                    tuning.tint.0,
                    tuning.tint.1,
                    tuning.contrast,
                ),
                tint_for_contrast(
                    saturated(u.dark),
                    ink_dark,
                    [LIGHT_WHITE; 3],
                    prefs.light_tint_min(),
                    LIGHT_TINT.1,
                    tuning.contrast,
                ),
                u.busy,
            ),
            None => (tuning.tint.0, prefs.light_tint_min(), 0.0),
        };
        let smoke = &notchi_core::look::SMOKE;
        let fading = self.light_mix != if light { 1.0 } else { 0.0 };
        let flip_due = if prefs.mode == GlassMode::Auto && !open {
            self.flip.pending_until()
        } else {
            None
        };
        let params = GlassParams {
            body,
            radius,
            shoulder,
            bevel: th.bevel,
            mag: th.mag * tuning.lens,
            frost_mix: th.t,
            frost: tuning.frost,
            tint,
            ground: smoke.ground,
            rim: tuning.rim,
            glow: tuning.glow,
            light_dir: LIGHT_DIR,
            shadow_alpha: shadow_scaled(shadow_alpha(busy, th.t), prefs.shadow),
            shadow_reach: th.shadow_reach,
            shadow_drop: th.shadow_drop,
            saturation: tuning.saturation,
            dispersion: tuning.dispersion,
            lens: tuning.lens,
            rim_sharp: tuning.rim_sharp,
            use_copy: true,
            probe: self.copy.is_some(),
            copy_origin: (origin.0 as f32, origin.1 as f32),
            probe_x: self.probe_px,
            light_mix: self.light_mix,
            tint_light,
            blur_quality: prefs.blur_quality,
        };
        Some(GlassFrame {
            params,
            dark_ink: self.light_mix >= 0.5,
            fading,
            flip_due,
        })
    }

    /// Todo parado: otro estilo, el notch escondido o la app que se cierra.
    /// La copia suelta su hilo, la memoria de la copia se libera y el notch
    /// vuelve a las capturas. Sin nada en marcha no hace nada.
    pub fn stop(&mut self, hwnd: HWND, gfx: &mut Gfx) {
        if self.copy.take().is_some() {
            pinfo!("glass: screen copy off");
        }
        // La próxima vez empieza de cero, aunque se hubiera rendido; y toma
        // el lado de lo de detrás de golpe (también al volver del reposo).
        self.stopped = None;
        self.probe_hits = 0;
        self.frozen = false;
        self.flip_seeded = false;
        self.snap = true;
        self.include_in_capture(hwnd);
        if self.frame.is_some() {
            self.drop_frame(gfx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> GlassParams {
        GlassParams {
            body: Rect::new(10.0, 0.0, 200.0, 36.0),
            radius: 12.0,
            shoulder: 6.0,
            bevel: 3.0,
            mag: 1.0,
            frost_mix: 0.5,
            frost: (4.0, 12.0),
            tint: 0.3,
            ground: notchi_core::look::SMOKE.ground,
            rim: 0.5,
            glow: 0.2,
            light_dir: (0.0, -1.0),
            shadow_alpha: 0.3,
            shadow_reach: 8.0,
            shadow_drop: 2.0,
            saturation: 1.2,
            dispersion: 0.1,
            lens: 1.0,
            rim_sharp: 0.5,
            use_copy: true,
            probe: false,
            copy_origin: (0.0, 0.0),
            probe_x: 0,
            light_mix: 0.0,
            tint_light: 0.42,
            blur_quality: BlurQuality::Balanced,
        }
    }

    #[test]
    fn a_mode_change_snaps() {
        let (mut f, mut seeded) = (Flip::new(false), false);
        assert!(!light_side(GlassMode::Dark, &mut f, &mut seeded, Some(0.9), false, 0.0));
        assert!(light_side(GlassMode::Light, &mut f, &mut seeded, Some(0.1), false, 0.1));
        // De vuelta en Automático, el lado de lo de detrás sin esperar.
        assert!(!light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), false, 0.2));
        assert!(!light_side(GlassMode::Dark, &mut f, &mut seeded, Some(0.9), false, 0.3));
        assert!(light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.9), false, 0.4));
    }

    #[test]
    fn the_open_notch_keeps_its_side() {
        let (mut f, mut seeded) = (Flip::new(false), false);
        assert!(light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.9), false, 0.0));
        for t in [0.1, 0.5, 1.0] {
            assert!(
                light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), true, t),
                "abierto, a {t}"
            );
        }
        // Cerrado: empieza a esperar y cambia pasada la espera.
        assert!(light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), false, 1.1));
        assert_eq!(f.pending_until(), Some(1.1 + notchi_core::glass::FLIP_HOLD));
        assert!(!light_side(GlassMode::Auto, &mut f, &mut seeded, Some(0.1), false, 1.4));
    }

    #[test]
    fn light_mix_fades_in_flip_time() {
        assert!((step_mix(0.0, true, 0.1, false) - 0.5).abs() < 1e-6);
        assert_eq!(step_mix(0.0, true, 0.1, true), 1.0);
        assert_eq!(step_mix(0.9, true, 0.5, false), 1.0);
        assert_eq!(step_mix(0.1, false, 0.5, false), 0.0);
        assert_eq!(step_mix(1.0, false, 0.0, true), 0.0);
    }

    #[test]
    fn the_glass_pass_is_skipped_only_with_the_same_inputs() {
        let p = params();
        let area = (0, 0, 220, 40);
        let last = Some((p, area, 7));
        assert!(same_glass(last.as_ref(), &p, area, 7));
        assert!(!same_glass(None, &p, area, 7), "la primera vez se dibuja");
        assert!(!same_glass(last.as_ref(), &p, area, 8), "otra copia de la pantalla");
        assert!(!same_glass(last.as_ref(), &p, (0, 0, 230, 40), 7), "otra zona");
        let moved = GlassParams {
            body: Rect::new(11.0, 0.0, 200.0, 36.0),
            ..p
        };
        assert!(!same_glass(last.as_ref(), &moved, area, 7), "el contorno se movió");
        let fading = GlassParams { light_mix: 0.5, ..p };
        assert!(!same_glass(last.as_ref(), &fading, area, 7), "a mitad del fundido");
        let best = GlassParams {
            blur_quality: BlurQuality::Best,
            ..p
        };
        assert!(!same_glass(last.as_ref(), &best, area, 7), "otra calidad del desenfoque");
    }

    /// Una fila BGRA de 12 píxeles de color `rgb`, con la sonda desde `at`.
    fn row_with_probe(rgb: [u8; 3], at: usize) -> Vec<u8> {
        let mut px = Vec::new();
        for _ in 0..12 {
            px.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
        }
        for (i, step) in PROBE_STEPS.iter().enumerate() {
            let o = (at + i) * 4;
            px[o] = (rgb[2] as i16 + step[2]) as u8;
            px[o + 1] = (rgb[1] as i16 + step[1]) as u8;
            px[o + 2] = (rgb[0] as i16 + step[0]) as u8;
        }
        px
    }

    #[test]
    fn the_probe_is_found_only_where_it_was_drawn() {
        let px = row_with_probe([140, 120, 100], 5);
        assert!(probe_in(&px, 12, 5));
        assert!(!probe_in(&px, 12, 4));
        assert!(!probe_in(&px, 12, 6));
        assert!(!probe_in(&px, 12, 10), "se sale de la fila");
        assert!(!probe_in(&px, 12, -1));
        // Cerca del negro los empujones se recortan: no se da por vista.
        assert!(!probe_in(&row_with_probe([2, 120, 100], 5), 12, 5));
    }

    #[test]
    fn the_probe_sits_on_the_middle_of_the_body() {
        let body = Rect::new(100.0, 0.0, 150.0, 30.0);
        assert_eq!(probe_x(body, 1.0), 173);
        assert_eq!(probe_x(body, 2.0), 348);
    }

    #[test]
    fn the_shader_compiles_with_the_system_compiler() {
        // El sombreador se compila la primera vez que arranca el cristal: si
        // no compilase, el cristal se quedaría siempre en el ahumado sin que
        // se notara.
        let (vs, ps) = unsafe { compile_both() }.expect("glass.hlsl compila");
        assert!(!vs.is_empty() && !ps.is_empty());
    }

    #[test]
    fn compiled_shaders_round_trip_through_the_cache_file() {
        let (vs, ps) = (b"DXBCvert".to_vec(), b"DXBCpix".to_vec());
        let packed = pack_code(&vs, &ps);
        assert_eq!(unpack_code(&packed), Some((vs.clone(), ps.clone())));
        // Un archivo cortado, vacío o que no es bytecode no vale: se vuelve a
        // compilar.
        assert_eq!(unpack_code(&packed[..packed.len() - 4]), None);
        assert_eq!(unpack_code(&[]), None);
        assert_eq!(unpack_code(&pack_code(&[], &ps)), None);
        assert_eq!(unpack_code(&pack_code(b"hola", &ps)), None);
    }

    #[test]
    fn the_cache_key_follows_the_shader_text() {
        assert_eq!(shader_key("a"), shader_key("a"));
        assert_ne!(shader_key("a"), shader_key("b"));
    }
}
