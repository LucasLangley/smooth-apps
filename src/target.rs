//! Receber arquivos arrastados de qualquer lugar.
use crate::app;
use crate::ops::{self, Op};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;

#[implement(IDropTarget)]
pub struct Target {
    hwnd: HWND,
    files: std::cell::RefCell<Vec<PathBuf>>,
    data: std::cell::RefCell<Option<IDataObject>>,
    helper: Option<IDropTargetHelper>,
}
impl Target {
    pub fn new(hwnd: HWND) -> IDropTarget {
        let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        Target { hwnd, files: Default::default(), data: Default::default(), helper }.into()
    }
    fn look(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, can: DROPEFFECT) -> (DROPEFFECT, Option<Op>) {
        let mut p = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut p);
        }
        let files = self.files.borrow();
        let to = crate::with(|a| a.dragged(p.x, p.y, |to| ops::verdict(&files, to, keys.contains(MK_CONTROL), keys.contains(MK_SHIFT), can).is_some())).flatten();
        let go = to.as_ref().and_then(|t| ops::verdict(&files, t, keys.contains(MK_CONTROL), keys.contains(MK_SHIFT), can));
        match (go, to) {
            (Some(true), Some(t)) => (DROPEFFECT_MOVE, Some(Op::Move(files.clone(), t))),
            (Some(false), Some(t)) => (DROPEFFECT_COPY, Some(Op::Copy(files.clone(), t))),
            _ => (DROPEFFECT_NONE, None),
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        *self.files.borrow_mut() = ops::unpack(d);
        *self.data.borrow_mut() = Some(d.clone());
        unsafe {
            *effect = self.look(keys, pt, *effect).0;
            if let Some(h) = &self.helper {
                let _ = h.DragEnter(self.hwnd, d, &POINT { x: pt.x, y: pt.y }, *effect);
            }
        }
        Ok(())
    }
    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *effect = self.look(keys, pt, *effect).0;
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, *effect);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.data.take();
        crate::with(|a| a.undrag());
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        self.data.take();
        unsafe {
            let (e, op) = self.look(keys, pt, *effect);
            crate::with(|a| a.undrag());
            if let Some(h) = &self.helper {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, e);
            }
            // Nós mesmos movemos. Responder "movido" faria alguns programas apagarem o original.
            *effect = if e == DROPEFFECT_MOVE { DROPEFFECT_NONE } else { e };
            let Some(op) = op else { return Ok(()) };
            // Alguns programas (compactadores) apagam os arquivos assim que esta função volta.
            let patient = ops::dragging() || d.cast::<IDataObjectAsyncCapability>().and_then(|a| a.GetAsyncMode()).is_ok_and(|b| b.as_bool());
            if patient {
                crate::with(|a| a.start(op, None));
            } else {
                let wish = crate::with(|a| a.wish(&op));
                let r = ops::run_noted(&op, self.hwnd.0 as isize, false);
                crate::with(|a| wish.map(|w| a.finish(w, None, app::App::called(&op), r)));
            }
            Ok(())
        }
    }
}
