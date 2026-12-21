//! Acceso HID de solo lectura para la batería de los dispositivos (spec de
//! dispositivos, 5.1 y 5.6): enumerar las colecciones, abrirlas compartidas
//! y hacer las consultas de la tabla con plazo.
//!
//! Lo incluye también la sonda (`tools/hid_probe`) por ruta, así que solo
//! usa `notchi_core` y `windows`, nada de `crate::`.
//!
//! Nunca se abre para leer o escribir una colección de ratón o de teclado
//! (Windows las tiene en exclusiva): como mucho sin derechos de acceso, para
//! pedir un informe de característica.

use notchi_core::devices::schedule::QUERY_TIMEOUT_MS;
use notchi_core::devices::table::{Collection, Query, Transport};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_PropertyW,
    CM_Locate_DevNodeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetPreparsedData, HidD_GetProductString, HidP_Feature, HidP_GetCaps,
    HidP_GetUsageValue, HidP_GetValueCaps, HidP_Input, GUID_DEVINTERFACE_HID, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_REPORT_TYPE,
    HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResultEx, OVERLAPPED};

/// El contenedor que Windows da a lo que va dentro del PC: no une nada.
const ROOT_CONTAINER: &str = "{00000000-0000-0000-FFFF-FFFFFFFFFFFF}";

/// Una colección HID presente.
#[derive(Clone, Debug)]
pub struct HidInfo {
    /// La ruta de la interfaz, terminada en 0.
    pub path: Vec<u16>,
    pub collection: Collection,
    pub instance_id: String,
    /// El contenedor PnP (`{guid}`), si no es el del propio PC.
    pub container: Option<String>,
    pub product: Option<String>,
}

impl HidInfo {
    /// El número de interfaz USB (`MI_03` → 3), si lo tiene.
    #[allow(dead_code)] // lo usa la sonda (`tools/hid_probe`)
    pub fn interface(&self) -> Option<u8> {
        let i = self.instance_id.find("MI_")?;
        u8::from_str_radix(self.instance_id.get(i + 3..i + 5)?, 16).ok()
    }
}

/// Un uso de batería que declara el descriptor (página 0x06 uso 0x20, o la
/// página 0x85).
#[derive(Clone, Copy, Debug)]
pub struct BatteryCap {
    pub report_id: u8,
    pub transport: Transport,
    pub usage_page: u16,
    pub usage: u16,
    pub link_collection: u16,
    pub logical_min: i32,
    pub logical_max: i32,
}

/// Todas las colecciones HID presentes. Las que no se dejan ni abrir sin
/// derechos se saltan.
pub fn enumerate() -> Vec<HidInfo> {
    let mut out = Vec::new();
    for path in interface_paths() {
        if let Some(info) = describe(path) {
            out.push(info);
        }
    }
    out
}

fn interface_paths() -> Vec<Vec<u16>> {
    let guid = GUID_DEVINTERFACE_HID;
    let mut len = 0u32;
    // SAFETY: los punteros son válidos durante la llamada.
    let r = unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &guid, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
    if r != CR_SUCCESS || len < 2 {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `buf` tiene el tamaño que acaba de dar la llamada anterior.
    let r = unsafe { CM_Get_Device_Interface_ListW(&guid, PCWSTR::null(), &mut buf, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
    if r != CR_SUCCESS {
        return Vec::new();
    }
    // Lista de cadenas terminadas en 0, acabada en un 0 más.
    buf.split(|c| *c == 0)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut v = s.to_vec();
            v.push(0);
            v
        })
        .collect()
}

fn describe(path: Vec<u16>) -> Option<HidInfo> {
    let h = open_raw(&path, 0)?;
    let mut attrs = HIDD_ATTRIBUTES {
        Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: `h` es un handle abierto y `attrs` vive durante la llamada.
    let ok = unsafe { HidD_GetAttributes(h, &mut attrs) }.as_bool();
    let caps = if ok { caps_of(h) } else { None };
    let product = if ok { product_of(h) } else { None };
    // SAFETY: el handle es nuestro.
    let _ = unsafe { CloseHandle(h) };
    let (caps, pre) = caps?;
    // SAFETY: lo pidió `caps_of` y no se usa más.
    unsafe { HidD_FreePreparsedData(pre) };
    let instance_id = instance_id_of(&path).unwrap_or_default();
    let container = container_of(&instance_id);
    Some(HidInfo {
        collection: Collection {
            vid: attrs.VendorID,
            pid: attrs.ProductID,
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            input_len: caps.InputReportByteLength,
            output_len: caps.OutputReportByteLength,
            feature_len: caps.FeatureReportByteLength,
        },
        path,
        instance_id,
        container,
        product,
    })
}

fn open_raw(path: &[u16], access: u32) -> Option<HANDLE> {
    // SAFETY: `path` termina en 0.
    unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            None,
        )
    }
    .ok()
    .filter(|h| !h.is_invalid())
}

/// Las capacidades y los datos preparados (que hay que soltar).
fn caps_of(h: HANDLE) -> Option<(HIDP_CAPS, PHIDP_PREPARSED_DATA)> {
    let mut pre = PHIDP_PREPARSED_DATA::default();
    // SAFETY: `h` es un handle HID abierto.
    if !unsafe { HidD_GetPreparsedData(h, &mut pre) }.as_bool() {
        return None;
    }
    let mut caps = HIDP_CAPS::default();
    // SAFETY: `pre` es válido hasta que se suelte.
    if unsafe { HidP_GetCaps(pre, &mut caps) } != HIDP_STATUS_SUCCESS {
        // SAFETY: lo acabamos de pedir.
        unsafe { HidD_FreePreparsedData(pre) };
        return None;
    }
    Some((caps, pre))
}

fn product_of(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 128];
    // SAFETY: el tamaño va en bytes.
    let ok = unsafe { HidD_GetProductString(h, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as u32) };
    if !ok.as_bool() {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn instance_id_of(path: &[u16]) -> Option<String> {
    let mut ty = DEVPROPTYPE::default();
    let mut buf = [0u16; 512];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: `path` termina en 0 y el búfer vive durante la llamada.
    let r = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut ty,
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    if r != CR_SUCCESS {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn container_of(instance_id: &str) -> Option<String> {
    if instance_id.is_empty() {
        return None;
    }
    let id: Vec<u16> = instance_id.encode_utf16().chain(Some(0)).collect();
    let mut devinst = 0u32;
    // SAFETY: `id` termina en 0.
    if unsafe { CM_Locate_DevNodeW(&mut devinst, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return None;
    }
    let mut ty = DEVPROPTYPE::default();
    let mut guid = GUID::zeroed();
    let mut size = std::mem::size_of::<GUID>() as u32;
    // SAFETY: el búfer es un GUID de 16 bytes.
    let r = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            &DEVPKEY_Device_ContainerId,
            &mut ty,
            Some((&mut guid as *mut GUID).cast()),
            &mut size,
            0,
        )
    };
    if r != CR_SUCCESS {
        return None;
    }
    let s = format!("{{{guid:?}}}").to_uppercase();
    (s != ROOT_CONTAINER).then_some(s)
}

/// IOCTL de la clase HID (`hidclass.h`).
const IOCTL_HID_SET_FEATURE: u32 = 0x000B_0191;
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;
const IOCTL_HID_GET_INPUT_REPORT: u32 = 0x000B_01A2;

/// Qué informes de batería se pueden pedir a una colección: a una de ratón o
/// teclado (exclusivas de Windows) solo de característica (D138).
fn cap_allowed(page: u16, usage: u16, transport: Transport) -> bool {
    let exclusive = page == 0x01 && matches!(usage, 0x02 | 0x06);
    !exclusive || transport == Transport::Feature
}

/// Una colección abierta, con su evento para la E/S superpuesta.
pub struct HidHandle {
    h: HANDLE,
    event: HANDLE,
    pre: PHIDP_PREPARSED_DATA,
    caps: HIDP_CAPS,
}

// SAFETY: los handles y los datos preparados se pueden usar desde otro hilo;
// solo un hilo los usa a la vez.
unsafe impl Send for HidHandle {}

/// Abre la colección compartida. Con `zero_access`, sin derechos (solo para
/// pedir informes de característica). Una colección de ratón o teclado solo
/// se abre así.
pub fn open(info: &HidInfo, zero_access: bool) -> Option<HidHandle> {
    if !zero_access && info.collection.is_mouse_or_keyboard() {
        return None;
    }
    let access = if zero_access { 0 } else { (GENERIC_READ | GENERIC_WRITE).0 };
    let h = open_raw(&info.path, access)?;
    let Some((caps, pre)) = caps_of(h) else {
        // SAFETY: el handle es nuestro.
        let _ = unsafe { CloseHandle(h) };
        return None;
    };
    // SAFETY: un evento sin nombre de reinicio manual.
    let event = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
        Ok(e) => e,
        Err(_) => {
            // SAFETY: lo acabamos de abrir.
            unsafe {
                HidD_FreePreparsedData(pre);
                let _ = CloseHandle(h);
            }
            return None;
        }
    };
    Some(HidHandle { h, event, pre, caps })
}

impl Drop for HidHandle {
    fn drop(&mut self) {
        // SAFETY: todo es nuestro; no queda E/S pendiente (se cancela y se
        // espera en `wait`).
        unsafe {
            HidD_FreePreparsedData(self.pre);
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.h);
        }
    }
}

fn padded(bytes: &[u8], len: u16) -> Vec<u8> {
    let mut v = bytes.to_vec();
    v.resize((len as usize).max(bytes.len()), 0);
    v
}

impl HidHandle {
    /// Hace una consulta de la tabla y devuelve la respuesta que empieza por
    /// su prefijo, o `None` si no llega a tiempo.
    pub fn query(&self, q: &Query, timeout_ms: u32) -> Option<Vec<u8>> {
        match q.transport {
            Transport::Feature => {
                let req = padded(q.request, self.caps.FeatureReportByteLength);
                self.ioctl(IOCTL_HID_SET_FEATURE, Some(&req), None, timeout_ms)?;
                let id = q.reply_prefix.first().or(q.request.first()).copied().unwrap_or(0);
                let reply = self.get_report(id, Transport::Feature)?;
                reply.starts_with(q.reply_prefix).then_some(reply)
            }
            Transport::Output => {
                let req = padded(q.request, self.caps.OutputReportByteLength);
                self.write(&req, timeout_ms)?;
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64);
                loop {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        return None;
                    }
                    let reply = self.read(left.as_millis() as u32)?;
                    if reply.starts_with(q.reply_prefix) {
                        return Some(reply);
                    }
                }
            }
        }
    }

    /// Escribe un informe de salida (relleno hasta su longitud).
    pub fn write_raw(&self, buf: &[u8], timeout_ms: u32) -> Option<()> {
        self.write(&padded(buf, self.caps.OutputReportByteLength), timeout_ms)
    }

    fn write(&self, buf: &[u8], timeout_ms: u32) -> Option<()> {
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `buf` y `ov` viven hasta que la operación acaba (`wait`).
        let started = unsafe { WriteFile(self.h, Some(buf), None, Some(&mut ov)) };
        self.wait(started, &ov, timeout_ms).map(|_| ())
    }

    /// Lee un informe de entrada (el siguiente que llegue).
    pub fn read(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; self.caps.InputReportByteLength as usize];
        if buf.is_empty() {
            return None;
        }
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        // SAFETY: `buf` y `ov` viven hasta que la operación acaba (`wait`).
        let started = unsafe { ReadFile(self.h, Some(&mut buf), None, Some(&mut ov)) };
        let n = self.wait(started, &ov, timeout_ms)?;
        buf.truncate(n as usize);
        Some(buf)
    }

    /// Espera la E/S superpuesta; al vencer el plazo la cancela y espera a
    /// que de verdad acabe, para no dejar el búfer en uso.
    fn wait(&self, started: windows::core::Result<()>, ov: &OVERLAPPED, timeout_ms: u32) -> Option<u32> {
        use windows::Win32::Foundation::ERROR_IO_PENDING;
        if let Err(e) = started {
            if e.code() != ERROR_IO_PENDING.to_hresult() {
                return None;
            }
        }
        let mut n = 0u32;
        // SAFETY: `ov` es la estructura de la operación en curso.
        if unsafe { GetOverlappedResultEx(self.h, ov, &mut n, timeout_ms, false) }.is_ok() {
            return Some(n);
        }
        // SAFETY: cancelar y esperar a que acabe sin plazo.
        unsafe {
            let _ = CancelIoEx(self.h, Some(ov));
            let _ = GetOverlappedResultEx(self.h, ov, &mut n, u32::MAX, false);
        }
        None
    }

    /// Los usos de batería que declara el descriptor.
    pub fn battery_caps(&self) -> Vec<BatteryCap> {
        let mut out = Vec::new();
        for (ty, count, transport) in [
            (HidP_Input, self.caps.NumberInputValueCaps, Transport::Output),
            (HidP_Feature, self.caps.NumberFeatureValueCaps, Transport::Feature),
        ] {
            out.extend(self.value_caps(ty, count, transport));
        }
        out
    }

    fn value_caps(&self, ty: HIDP_REPORT_TYPE, count: u16, transport: Transport) -> Vec<BatteryCap> {
        if count == 0 {
            return Vec::new();
        }
        let mut caps = vec![HIDP_VALUE_CAPS::default(); count as usize];
        let mut len = count;
        // SAFETY: `caps` tiene `len` elementos.
        if unsafe { HidP_GetValueCaps(ty, caps.as_mut_ptr(), &mut len, self.pre) } != HIDP_STATUS_SUCCESS {
            return Vec::new();
        }
        caps.truncate(len as usize);
        caps.iter()
            .filter(|c| !c.IsRange.as_bool())
            .filter(|_| cap_allowed(self.caps.UsagePage, self.caps.Usage, transport))
            .filter_map(|c| {
                // SAFETY: sin rango, la variante es `NotRange`.
                let usage = unsafe { c.Anonymous.NotRange.Usage };
                let battery = (c.UsagePage == 0x06 && usage == 0x20) || (c.UsagePage == 0x85 && matches!(usage, 0x64 | 0x65));
                battery.then_some(BatteryCap {
                    report_id: c.ReportID,
                    // Con `Output` aquí se quiere decir "informe de entrada"
                    // (se pide con `HidD_GetInputReport`).
                    transport,
                    usage_page: c.UsagePage,
                    usage,
                    link_collection: c.LinkCollection,
                    logical_min: c.LogicalMin,
                    logical_max: c.LogicalMax,
                })
            })
            .collect()
    }

    /// Pide un informe (`Feature`: característica; `Output`: de entrada).
    pub fn get_report(&self, id: u8, t: Transport) -> Option<Vec<u8>> {
        let len = match t {
            Transport::Feature => self.caps.FeatureReportByteLength,
            Transport::Output => self.caps.InputReportByteLength,
        } as usize;
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        buf[0] = id;
        let code = match t {
            Transport::Feature => IOCTL_HID_GET_FEATURE,
            Transport::Output => IOCTL_HID_GET_INPUT_REPORT,
        };
        self.ioctl(code, None, Some(&mut buf), QUERY_TIMEOUT_MS)?;
        Some(buf)
    }

    /// Un `DeviceIoControl` de HID con E/S superpuesta y plazo (las
    /// `HidD_*` de informes no tienen plazo y un dispositivo dormido las
    /// deja colgadas). Para pedir, el búfer va de entrada y de salida, como
    /// hace hidapi.
    fn ioctl(&self, code: u32, input: Option<&[u8]>, output: Option<&mut [u8]>, timeout_ms: u32) -> Option<u32> {
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        let (in_ptr, in_len, out_ptr, out_len) = match (input, output) {
            (Some(i), None) => (Some(i.as_ptr().cast()), i.len() as u32, None, 0),
            (None, Some(o)) => {
                let p = o.as_mut_ptr();
                (Some(p as *const _), o.len() as u32, Some(p.cast()), o.len() as u32)
            }
            _ => return None,
        };
        // SAFETY: los búferes y `ov` viven hasta que la operación acaba (`wait`).
        let started = unsafe { DeviceIoControl(self.h, code, in_ptr, in_len, out_ptr, out_len, None, Some(&mut ov)) };
        self.wait(started, &ov, timeout_ms)
    }

    /// El valor de un uso de batería dentro de un informe ya leído.
    pub fn usage_value(&self, cap: &BatteryCap, report: &[u8]) -> Option<i32> {
        let ty = match cap.transport {
            Transport::Feature => HidP_Feature,
            Transport::Output => HidP_Input,
        };
        let mut v = 0u32;
        // SAFETY: `report` es el informe del mismo tipo y `pre` es válido.
        let r = unsafe { HidP_GetUsageValue(ty, cap.usage_page, cap.link_collection, cap.usage, &mut v, self.pre, report) };
        (r == HIDP_STATUS_SUCCESS).then_some(v as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private_bytes() -> usize {
        use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        // SAFETY: la estructura vive durante la llamada.
        unsafe {
            let _ = K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            );
        }
        c.PrivateUsage
    }

    #[test]
    fn mouse_and_keyboard_give_only_feature_reports() {
        assert!(!cap_allowed(0x01, 0x02, Transport::Output));
        assert!(cap_allowed(0x01, 0x02, Transport::Feature));
        assert!(!cap_allowed(0x01, 0x06, Transport::Output));
        assert!(cap_allowed(0xFF00, 0x01, Transport::Output));
    }

    /// Enumerar muchas veces no hace crecer la memoria (lee el HID real, sin
    /// escribir nada; ignorado en la suite: `cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn enumerate_does_not_leak() {
        let _ = enumerate();
        let before = private_bytes();
        for _ in 0..300 {
            let _ = enumerate();
        }
        let grown = private_bytes().saturating_sub(before);
        assert!(grown < 512 * 1024, "creció {grown} bytes en 300 enumeraciones");
    }
}
