//! Arrastrar y soltar con OLE: los archivos y carpetas que se sueltan sobre
//! el notch van al Shelf (spec del Shelf 6.2, D83), y las tarjetas del
//! Shelf se sacan a cualquier sitio que acepte archivos, con el objeto de
//! datos del propio Shell (6.3, D85). Solo `CF_HDROP`: texto, enlaces y
//! archivos virtuales (imágenes del navegador, adjuntos) se rechazan.
//!
//! Corre en el hilo de UI, un STA que `main.rs` abre con `OleInitialize`.
//! OLE llama al destino desde el bucle de mensajes, fuera de cualquier
//! préstamo de la app, así que el destino le pregunta con `with_app`; si la
//! app estuviera prestada, el arrastre se rechaza. Sacar ([`drag_out`]) corre
//! el bucle modal de `DoDragDrop` desde un `Deferred`, fuera del préstamo.

use crate::app::with_app;
use std::cell::{Cell, OnceCell};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{implement, Interface, Result, HRESULT, HSTRING};
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_E_NOTREGISTERED, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, POINTL, S_OK,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, MK_ALT,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, DragQueryFileW, IDragSourceHelper, IDragSourceHelper2, IDropTargetHelper, IShellItemArray,
    SHCreateShellItemArrayFromIDLists, SHParseDisplayName, DSH_ALLOWDROPDESCRIPTIONTEXT, HDROP,
};

/// Rutas que se leen como mucho de un arrastre (uno de miles no cabe igual).
const MAX_READ: u32 = 10_000;

/// Mientras el propio Shelf saca algo (el notch rechaza su propio arrastre).
static DRAGGING_OUT: AtomicBool = AtomicBool::new(false);

pub fn is_dragging_out() -> bool {
    DRAGGING_OUT.load(Ordering::Relaxed)
}

fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn point(pt: &POINTL) -> POINT {
    POINT { x: pt.x, y: pt.y }
}

#[implement(IDropTarget)]
struct DropTarget {
    hwnd: HWND,
    /// El ayudante del Shell que dibuja la imagen del arrastre sobre el notch.
    /// Se crea con el primer arrastre, no al arrancar: carga parte del Shell
    /// y quien no arrastra nunca no tiene por qué pagarla (D86).
    helper: OnceCell<Option<IDropTargetHelper>>,
    /// La app acepta lo que se arrastra (cabe en el Shelf).
    accept: Cell<bool>,
    /// La app abrió el notch para este arrastre (hay que avisarla al salir).
    entered: Cell<bool>,
}

impl DropTarget {
    fn helper(&self) -> Option<&IDropTargetHelper> {
        self.helper
            .get_or_init(
                || match unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) } {
                    Ok(h) => Some(h),
                    Err(e) => {
                        crate::pinfo!("drop target: no drag image helper ({e})");
                        None
                    }
                },
            )
            .as_ref()
    }

    /// Copiar, o vínculo con Alt, dentro de lo que permite el origen. Nunca
    /// "mover": el Shelf solo guarda la ruta, y un "mover" haría que el
    /// origen borrara el archivo.
    fn effect(&self, keys: MODIFIERKEYS_FLAGS, allowed: DROPEFFECT) -> DROPEFFECT {
        if !self.accept.get() {
            return DROPEFFECT_NONE;
        }
        let want = if keys.0 & MK_ALT != 0 { DROPEFFECT_LINK } else { DROPEFFECT_COPY };
        [want, DROPEFFECT_COPY, DROPEFFECT_LINK]
            .into_iter()
            .find(|e| allowed.0 & e.0 != 0)
            .unwrap_or(DROPEFFECT_NONE)
    }

    fn leave(&self) {
        self.accept.set(false);
        if self.entered.replace(false) {
            with_app(|a| a.drag_leave());
        }
    }
}

/// Lee y escribe el parámetro de entrada y salida `pdweffect`.
fn allowed_effects(p: *mut DROPEFFECT) -> DROPEFFECT {
    if p.is_null() {
        DROPEFFECT_COPY | DROPEFFECT_LINK
    } else {
        unsafe { *p }
    }
}

fn set_effect(p: *mut DROPEFFECT, e: DROPEFFECT) {
    if !p.is_null() {
        unsafe { *p = e };
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = pdataobj.and_then(|d| unsafe { dropped_paths(d) }).unwrap_or_default();
        self.accept.set(false);
        self.entered.set(false);
        if !paths.is_empty() {
            // `None`: la app estaba prestada; se rechaza sin abrir nada.
            if let Some(accept) = with_app(|a| a.drag_enter(&paths)) {
                self.entered.set(true);
                self.accept.set(accept);
            }
        }
        let effect = self.effect(grfkeystate, allowed_effects(pdweffect));
        set_effect(pdweffect, effect);
        if let (Some(h), Some(d)) = (self.helper(), pdataobj) {
            unsafe {
                let _ = h.DragEnter(self.hwnd, d, &point(pt), effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        let effect = self.effect(grfkeystate, allowed_effects(pdweffect));
        set_effect(pdweffect, effect);
        if let Some(h) = self.helper.get().and_then(|h| h.as_ref()) {
            unsafe {
                let _ = h.DragOver(&point(pt), effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = self.helper.get().and_then(|h| h.as_ref()) {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        self.leave();
        Ok(())
    }

    fn Drop(&self, pdataobj: Option<&IDataObject>, grfkeystate: MODIFIERKEYS_FLAGS, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> Result<()> {
        let mut effect = self.effect(grfkeystate, allowed_effects(pdweffect));
        let paths = if effect == DROPEFFECT_NONE {
            Vec::new()
        } else {
            pdataobj.and_then(|d| unsafe { dropped_paths(d) }).unwrap_or_default()
        };
        if paths.is_empty() {
            effect = DROPEFFECT_NONE;
        }
        set_effect(pdweffect, effect);
        if let (Some(h), Some(d)) = (self.helper(), pdataobj) {
            unsafe {
                let _ = h.Drop(d, &point(pt), effect);
            }
        }
        if paths.is_empty() {
            self.leave();
        } else {
            self.accept.set(false);
            self.entered.set(false);
            with_app(|a| a.drop_in(paths));
        }
        Ok(())
    }
}

/// Las rutas de un `CF_HDROP`, en el orden del arrastre; None si el
/// arrastre no trae archivos.
unsafe fn dropped_paths(data: &IDataObject) -> Option<Vec<String>> {
    if data.QueryGetData(&hdrop_format()) != S_OK {
        return None;
    }
    let mut medium = data.GetData(&hdrop_format()).ok()?;
    let mut out = Vec::new();
    if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let hdrop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, u32::MAX, None).min(MAX_READ);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
            if n > 0 {
                out.push(String::from_utf16_lossy(&buf[..n.min(len as usize)]));
            }
        }
    }
    ReleaseStgMedium(&mut medium);
    Some(out)
}

/// Hace del notch un destino de arrastre.
pub fn register(hwnd: HWND) -> windows::core::Result<()> {
    let target: IDropTarget = DropTarget {
        hwnd,
        helper: OnceCell::new(),
        accept: Cell::new(false),
        entered: Cell::new(false),
    }
    .into();
    // OLE guarda su propia referencia hasta `RevokeDragDrop`.
    unsafe { RegisterDragDrop(hwnd, &target) }
}

pub fn revoke(hwnd: HWND) {
    if let Err(e) = unsafe { RevokeDragDrop(hwnd) } {
        if e.code() != DRAGDROP_E_NOTREGISTERED {
            crate::pwarn!("RevokeDragDrop failed: {e}");
        }
    }
}

// ---------------------------------------------------------------- sacar

#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() || grfkeystate.contains(MK_RBUTTON) {
            DRAGDROP_S_CANCEL
        } else if !grfkeystate.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Cómo acabó un arrastre hacia fuera.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragOutcome {
    /// Se soltó en un destino (`DRAGDROP_S_DROP`); no con Escape, el
    /// botón derecho o un fallo.
    pub dropped: bool,
    /// Las rutas que salieron de verdad (las que el Shell pudo leer).
    pub parsed: Vec<String>,
}

/// PIDL de `SHParseDisplayName`, que se liberan con `CoTaskMemFree`.
struct Pidls(Vec<*mut ITEMIDLIST>);

impl Drop for Pidls {
    fn drop(&mut self) {
        for p in self.0.drain(..) {
            unsafe { CoTaskMemFree(Some(p as *const _)) };
        }
    }
}

/// Saca estas rutas con un arrastre OLE modal (copiar, mover o vínculo, lo
/// que elija el destino), con el objeto de datos del Shell: el destino
/// recibe lo mismo que si vinieran del Explorador, con su vista previa y los
/// rótulos "Copiar a…"/"Mover a…". Las que ya no existen se saltan.
pub fn drag_out(paths: &[String]) -> windows::core::Result<DragOutcome> {
    unsafe {
        let mut pidls = Pidls(Vec::with_capacity(paths.len()));
        let mut parsed = Vec::with_capacity(paths.len());
        for p in paths {
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.0.push(pidl);
                parsed.push(p.clone());
            }
        }
        if pidls.0.is_empty() {
            return Ok(DragOutcome::default());
        }
        let list: Vec<*const ITEMIDLIST> = pidls.0.iter().map(|p| *p as *const ITEMIDLIST).collect();
        let items: IShellItemArray = SHCreateShellItemArrayFromIDLists(&list)?;
        drop(pidls);
        let data: IDataObject = items.BindToHandler(None, &BHID_DataObject)?;

        // La imagen del arrastre estándar del Shell (miniatura o icono y la
        // cuenta), con los rótulos de los destinos.
        match CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) {
            Ok(helper) => {
                if let Ok(h2) = helper.cast::<IDragSourceHelper2>() {
                    let _ = h2.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32);
                }
                let _ = helper.InitializeFromWindow(None, None, &data);
            }
            Err(e) => crate::pinfo!("drag out: no drag image helper ({e})"),
        }

        let source: IDropSource = DropSource.into();
        let mut effect = DROPEFFECT_NONE;
        let was = DRAGGING_OUT.swap(true, Ordering::Relaxed);
        // DRAGDROP_S_DROP y DRAGDROP_S_CANCEL son éxitos.
        let hr = DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, &mut effect);
        DRAGGING_OUT.store(was, Ordering::Relaxed);
        hr.ok()?;
        Ok(DragOutcome {
            dropped: hr == DRAGDROP_S_DROP,
            parsed,
        })
    }
}
