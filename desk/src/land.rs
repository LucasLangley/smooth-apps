//! Receber arquivos arrastados de outros programas, e os nossos que voltam.
use crate::real::BIN;
use smooth_base::ops::{self, Op};
use smooth_base::undo::Step;
use smooth_shapes::Rect;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;

pub enum Told {
    /// Só mudar de lugar aqui dentro.
    Put(Vec<PathBuf>),
    Do(Op),
    /// Já feito: quem mandou podia apagar os arquivos logo depois.
    Did(Op, Result<(bool, Vec<Step>)>),
}
/// O que a janela e quem recebe combinam entre si.
#[derive(Default)]
pub struct Spot {
    /// As pastas à vista e a Lixeira, em pixels.
    pub into: RefCell<Vec<(Rect, PathBuf)>>,
    /// As pastas que formam a área de trabalho; a primeira é a da pessoa.
    pub homes: Vec<PathBuf>,
    /// Sobre qual delas o ponteiro está agora.
    pub over: RefCell<Option<Rect>>,
    pub at: Cell<(i32, i32)>,
    pub told: RefCell<Vec<Told>>,
}

#[implement(IDropTarget)]
pub struct Land {
    hwnd: HWND,
    spot: Rc<Spot>,
    bell: Box<dyn Fn()>,
    files: RefCell<Vec<PathBuf>>,
    helper: Option<IDropTargetHelper>,
}
impl Land {
    pub fn open(hwnd: HWND, spot: Rc<Spot>, bell: impl Fn() + 'static) -> Result<()> {
        unsafe {
            let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
            let t: IDropTarget = Land { hwnd, spot, bell: Box::new(bell), files: Default::default(), helper }.into();
            RegisterDragDrop(hwnd, &t)
        }
    }
    fn look(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, can: DROPEFFECT) -> (DROPEFFECT, Option<Told>) {
        let mut p = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        self.spot.at.set((p.x, p.y));
        let files = self.files.borrow();
        let hit = self.spot.into.borrow().iter().find(|d| d.0.contains(p.x as f32, p.y as f32) && !files.contains(&d.1)).cloned();
        let was = self.spot.over.replace(hit.as_ref().map(|h| h.0));
        if was != *self.spot.over.borrow() {
            (self.bell)();
        }
        if files.is_empty() {
            return (DROPEFFECT_NONE, None);
        }
        let Some(home) = self.spot.homes.first() else { return (DROPEFFECT_NONE, None) };
        match hit {
            Some((_, to)) if to.as_os_str() == BIN => match can.contains(DROPEFFECT_MOVE) || ops::dragging() {
                true => (DROPEFFECT_MOVE, Some(Told::Do(Op::Recycle(files.clone())))),
                false => (DROPEFFECT_NONE, None),
            },
            // De volta para onde já estava: só muda de lugar.
            None if !keys.contains(MK_CONTROL) && files.iter().all(|f| f.parent().is_some_and(|d| self.spot.homes.iter().any(|h| h == d))) => (DROPEFFECT_MOVE, Some(Told::Put(files.clone()))),
            hit => {
                let to = hit.map_or(home.clone(), |h| h.1);
                match ops::verdict(&files, &to, keys.contains(MK_CONTROL), keys.contains(MK_SHIFT), can) {
                    Some(true) => (DROPEFFECT_MOVE, Some(Told::Do(Op::Move(files.clone(), to)))),
                    Some(false) => (DROPEFFECT_COPY, Some(Told::Do(Op::Copy(files.clone(), to)))),
                    None => (DROPEFFECT_NONE, None),
                }
            }
        }
    }
}
impl IDropTarget_Impl for Land_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        *self.files.borrow_mut() = ops::unpack(d);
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
        self.spot.over.take();
        (self.bell)();
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        unsafe {
            let (e, told) = self.look(keys, pt, *effect);
            self.spot.over.take();
            if let Some(h) = &self.helper {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, e);
            }
            // Nós mesmos movemos. Responder "movido" faria alguns programas apagarem o original.
            *effect = if e == DROPEFFECT_MOVE { DROPEFFECT_NONE } else { e };
            let patient = ops::dragging() || d.cast::<IDataObjectAsyncCapability>().and_then(|a| a.GetAsyncMode()).is_ok_and(|b| b.as_bool());
            let told = match told {
                // Alguns programas (compactadores) apagam os arquivos assim que esta função volta.
                Some(Told::Do(op)) if !patient => {
                    let r = ops::run_noted(&op, self.hwnd.0 as isize, false);
                    Some(Told::Did(op, r))
                }
                t => t,
            };
            self.spot.told.borrow_mut().extend(told);
            (self.bell)();
            Ok(())
        }
    }
}
