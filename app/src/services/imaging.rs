//! Decodificación de imágenes con WIC (carátulas). [`decode_art`] corre en
//! el hilo que llama: entra en el apartamento multihilo si el hilo aún no
//! tiene ninguno y también funciona dentro de un STA existente.
//!
//! El trabajador de miniaturas del Shelf está en `shelf_worker`, que usa los
//! ayudantes de WIC de aquí.

use crate::gfx::{Image, ImageData};
use windows::core::{Interface, Result as WinResult};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT, COINIT_MULTITHREADED};

/// Decodificación más grande que se produce (contra valores absurdos de `max_px`).
const MAX_DECODE_PX: u32 = 4096;

/// `CoInitializeEx` equilibrado para el hilo actual. Un hilo que ya vive en
/// el otro tipo de apartamento (`RPC_E_CHANGED_MODE`) puede usar COM igual,
/// así que no es un error; solo hay que no desinicializarlo.
pub(crate) struct ComInit(bool);

impl ComInit {
    pub(crate) fn new(flags: COINIT) -> Self {
        let hr = unsafe { CoInitializeEx(None, flags) };
        ComInit(hr.is_ok())
    }
}

impl Drop for ComInit {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn wic_factory() -> WinResult<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Decodifica la carátula o la miniatura de lo que suena (PNG/JPEG/BMP/…) a
/// BGRA premultiplicado, al tamaño al que se dibuja (O31): `side_px` de lado
/// como mucho, o más ancha si es la de un vídeo.
pub fn decode_art(bytes: &[u8], side_px: u32) -> Result<Image, String> {
    if bytes.is_empty() {
        return Err("no image data".into());
    }
    if u32::try_from(bytes.len()).is_err() {
        return Err("image data too large".into());
    }
    let _com = ComInit::new(COINIT_MULTITHREADED);
    let factory = wic_factory().map_err(|e| format!("WIC unavailable: {e}"))?;
    unsafe { decode_with(&factory, bytes, side_px) }.map_err(|e| format!("image decode failed: {e}"))
}

unsafe fn decode_with(factory: &IWICImagingFactory, bytes: &[u8], side_px: u32) -> WinResult<Image> {
    // El stream lee `bytes` en el sitio; todo objeto WIC creado aquí se
    // libera antes de volver, así que el préstamo los sobrevive.
    let stream = factory.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
    let frame = decoder.GetFrame(0)?;
    let source: IWICBitmapSource = frame.cast()?;
    let (w, h) = source_size(&source)?;
    let max_px = notchi_core::music_layout::art_limit(w, h, side_px);
    let limit = if max_px == 0 { MAX_DECODE_PX } else { max_px.min(MAX_DECODE_PX) };
    let (tw, th) = fit_within(w, h, limit);
    let pixels = to_pbgra(factory, &source, (w, h), (tw, th))?;
    Ok(ImageData::new(tw, th, pixels))
}

pub(crate) unsafe fn source_size(src: &IWICBitmapSource) -> WinResult<(u32, u32)> {
    let (mut w, mut h) = (0u32, 0u32);
    src.GetSize(&mut w, &mut h)?;
    if w == 0 || h == 0 {
        return Err(E_FAIL.into());
    }
    Ok((w, h))
}

/// Escala para que el lado mayor sea como mucho `max` (nunca amplía).
pub(crate) fn fit_within(w: u32, h: u32, max: u32) -> (u32, u32) {
    let max = max.max(1);
    if w <= max && h <= max {
        return (w, h);
    }
    let s = max as f64 / w.max(h) as f64;
    (
        ((w as f64 * s).round() as u32).clamp(1, max),
        ((h as f64 * s).round() as u32).clamp(1, max),
    )
}

/// Formatos que el escalador puede tomar directamente del decodificador
/// (opacos o ya premultiplicados). Escalarlos primero deja a JPEG usar su
/// decodificación escalada rápida; el resto (alfa recto, paletas, CMYK, alta
/// profundidad) se convierte antes a BGRA premultiplicado, para que los
/// bordes transparentes no cojan franjas oscuras.
fn scale_first(fmt: &windows::core::GUID) -> bool {
    [
        GUID_WICPixelFormat24bppBGR,
        GUID_WICPixelFormat24bppRGB,
        GUID_WICPixelFormat32bppBGR,
        GUID_WICPixelFormat8bppGray,
        GUID_WICPixelFormat32bppPBGRA,
        GUID_WICPixelFormat32bppPRGBA,
    ]
    .contains(fmt)
}

unsafe fn convert_pbgra(factory: &IWICImagingFactory, src: &IWICBitmapSource) -> WinResult<IWICBitmapSource> {
    let conv = factory.CreateFormatConverter()?;
    conv.Initialize(
        src,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapDitherTypeNone,
        None::<&IWICPalette>,
        0.0,
        WICBitmapPaletteTypeMedianCut,
    )?;
    conv.cast()
}

/// Escala `src` (`size`) a `target` con Fant y devuelve filas BGRA
/// premultiplicadas bien empaquetadas.
pub(crate) unsafe fn to_pbgra(
    factory: &IWICImagingFactory,
    src: &IWICBitmapSource,
    size: (u32, u32),
    target: (u32, u32),
) -> WinResult<Vec<u8>> {
    let (tw, th) = target;
    let stride = tw.checked_mul(4).ok_or(windows::core::Error::from(E_INVALIDARG))?;
    let len = stride.checked_mul(th).ok_or(windows::core::Error::from(E_INVALIDARG))?;
    let mut cur = src.clone();
    if !scale_first(&cur.GetPixelFormat()?) {
        cur = convert_pbgra(factory, &cur)?;
    }
    if target != size {
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(&cur, tw, th, WICBitmapInterpolationModeFant)?;
        cur = scaler.cast()?;
    }
    if cur.GetPixelFormat()? != GUID_WICPixelFormat32bppPBGRA {
        cur = convert_pbgra(factory, &cur)?;
    }
    let mut pixels = vec![0u8; len as usize];
    cur.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting() {
        assert_eq!(fit_within(400, 200, 100), (100, 50));
        assert_eq!(fit_within(50, 20, 100), (50, 20));
        assert_eq!(fit_within(10, 10, 0), (1, 1));
    }

    /// Un BMP de 2×2 a 24 bits escrito a mano: cabecera de archivo (14 bytes),
    /// cabecera DIB (40) y dos filas de 6 bytes rellenas a 8.
    fn tiny_bmp() -> Vec<u8> {
        let mut b = Vec::new();
        let u32le = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        let u16le = |b: &mut Vec<u8>, v: u16| b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(b"BM");
        u32le(&mut b, 70);
        u32le(&mut b, 0);
        u32le(&mut b, 54);
        u32le(&mut b, 40);
        u32le(&mut b, 2);
        u32le(&mut b, 2);
        u16le(&mut b, 1);
        u16le(&mut b, 24);
        u32le(&mut b, 0);
        u32le(&mut b, 16);
        u32le(&mut b, 2835);
        u32le(&mut b, 2835);
        u32le(&mut b, 0);
        u32le(&mut b, 0);
        // Fila inferior: rojo, verde; fila superior: azul, blanco (BGR).
        b.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        b.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]);
        assert_eq!(b.len(), 70);
        b
    }

    #[test]
    fn decodes_a_tiny_bmp() {
        let img = decode_art(&tiny_bmp(), 160).expect("a decoded image");
        assert_eq!((img.width, img.height, img.pixels.len()), (2, 2, 16));
        // Primera fila (arriba): azul opaco en BGRA premultiplicado.
        assert_eq!(&img.pixels[0..4], &[255, 0, 0, 255]);
        assert_eq!(&img.pixels[4..8], &[255, 255, 255, 255]);
        // Reducida a 1 px de lado mayor.
        let small = decode_art(&tiny_bmp(), 1).expect("a scaled image");
        assert_eq!((small.width, small.height), (1, 1));
    }

    /// Un BMP gris de `w`×`h` a 24 bits.
    fn gray_bmp(w: u32, h: u32) -> Vec<u8> {
        let row = (w * 3).div_ceil(4) * 4;
        let mut b = b"BM".to_vec();
        for v in [54 + row * h, 0, 54, 40, w, h] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[1, 0, 24, 0]);
        for v in [0, row * h, 2835, 2835, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.resize((54 + row * h) as usize, 128);
        b
    }

    #[test]
    fn a_video_thumbnail_keeps_its_height() {
        // La de una canción, como hasta ahora; la de un vídeo, más ancha.
        let size = |bmp: Vec<u8>| decode_art(&bmp, 62).map(|i| (i.width, i.height)).expect("a decoded image");
        assert_eq!(size(gray_bmp(300, 300)), (62, 62));
        assert_eq!(size(gray_bmp(480, 270)), (110, 62));
        assert_eq!(size(gray_bmp(30, 20)), (30, 20), "nunca amplía");
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(decode_art(b"no es una imagen", 160).is_err());
        assert!(decode_art(b"", 160).is_err());
    }
}
