//! As chamadas do Windows para scanners (`Windows.Devices.Scanners`). O projeto não liga as partes do pacote
//! `windows` que as trazem (`Devices_Scanners` e `Storage_Search`), então elas estão escritas aqui. O que importa é
//! a ordem das funções, que é a do Windows.
#![allow(dead_code)]
use std::ffi::c_void;
use windows::core::*;
use windows::Foundation::{Rect, Size};
use windows::Win32::System::WinRT::RoGetActivationFactory;

type P = *mut c_void;
pub const FLATBED: i32 = 1;
pub const FEEDER: i32 = 2;
pub const AUTO: i32 = 3;
/// Folha em pé.
pub const UPRIGHT: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Dots {
    pub x: f32,
    pub y: f32,
}

/// O começo de todos os outros (`IInspectable`).
#[interface("af86e2e0-b12d-4c6a-9c5a-d7aa65101e90")]
pub unsafe trait IBase: IUnknown {
    pub fn iids(&self, n: *mut u32, v: *mut P) -> HRESULT;
    pub fn class(&self, s: *mut P) -> HRESULT;
    pub fn trust(&self, v: *mut i32) -> HRESULT;
}
#[interface("bc57e70e-d804-4477-9fb5-b911b5473897")]
pub unsafe trait IStatics: IBase {
    pub fn from_id(&self, id: P, op: *mut P) -> HRESULT;
    pub fn selector(&self, s: *mut P) -> HRESULT;
}
#[interface("53a88f78-5298-48a0-8da3-8087519665e0")]
pub unsafe trait IScanner: IBase {
    pub fn device_id(&self, s: *mut P) -> HRESULT;
    pub fn default_source(&self, v: *mut i32) -> HRESULT;
    pub fn has_source(&self, s: i32, v: *mut bool) -> HRESULT;
    pub fn flatbed(&self, c: *mut P) -> HRESULT;
    pub fn feeder(&self, c: *mut P) -> HRESULT;
    pub fn auto(&self, c: *mut P) -> HRESULT;
    pub fn has_preview(&self, s: i32, v: *mut bool) -> HRESULT;
    pub fn preview(&self, s: i32, to: P, op: *mut P) -> HRESULT;
    pub fn scan(&self, s: i32, folder: P, op: *mut P) -> HRESULT;
}
#[interface("ae275d11-dadf-4010-bf10-cca5c83dcbb0")]
pub unsafe trait IFormat: IBase {
    pub fn default_format(&self, v: *mut i32) -> HRESULT;
    pub fn format(&self, v: *mut i32) -> HRESULT;
    pub fn set_format(&self, v: i32) -> HRESULT;
    pub fn has_format(&self, f: i32, v: *mut bool) -> HRESULT;
}
/// O que o vidro e o alimentador têm em comum. Tamanhos em polegadas.
#[interface("bfb50055-0b44-4c82-9e89-205f9c234e59")]
pub unsafe trait ISource: IBase {
    pub fn min_area(&self, v: *mut Size) -> HRESULT;
    pub fn max_area(&self, v: *mut Size) -> HRESULT;
    pub fn region(&self, v: *mut Rect) -> HRESULT;
    pub fn set_region(&self, v: Rect) -> HRESULT;
    pub fn cropping(&self, v: *mut i32) -> HRESULT;
    pub fn set_cropping(&self, v: i32) -> HRESULT;
    pub fn has_cropping(&self, m: i32, v: *mut bool) -> HRESULT;
    pub fn min_dots(&self, v: *mut Dots) -> HRESULT;
    pub fn max_dots(&self, v: *mut Dots) -> HRESULT;
    pub fn optical_dots(&self, v: *mut Dots) -> HRESULT;
    pub fn dots(&self, v: *mut Dots) -> HRESULT;
    pub fn set_dots(&self, v: Dots) -> HRESULT;
    pub fn actual_dots(&self, v: *mut Dots) -> HRESULT;
    pub fn default_color(&self, v: *mut i32) -> HRESULT;
    pub fn color(&self, v: *mut i32) -> HRESULT;
    pub fn set_color(&self, v: i32) -> HRESULT;
    pub fn has_color(&self, c: i32, v: *mut bool) -> HRESULT;
}
#[interface("74bdacee-fa97-4c17-8280-40e39c6dcc67")]
pub unsafe trait IFeeder: IBase {
    pub fn can_detect(&self, v: *mut bool) -> HRESULT;
    pub fn detect(&self, v: *mut bool) -> HRESULT;
    pub fn set_detect(&self, v: bool) -> HRESULT;
    pub fn page(&self, v: *mut i32) -> HRESULT;
    pub fn set_page(&self, v: i32) -> HRESULT;
    pub fn way(&self, v: *mut i32) -> HRESULT;
    pub fn set_way(&self, v: i32) -> HRESULT;
    pub fn page_size(&self, v: *mut Size) -> HRESULT;
    pub fn has_page(&self, size: i32, way: i32, v: *mut bool) -> HRESULT;
    pub fn most(&self, v: *mut u32) -> HRESULT;
    pub fn set_most(&self, v: u32) -> HRESULT;
    pub fn can_duplex(&self, v: *mut bool) -> HRESULT;
    pub fn duplex(&self, v: *mut bool) -> HRESULT;
    pub fn set_duplex(&self, v: bool) -> HRESULT;
}
#[interface("08b7fe8e-8891-441d-be9c-176fa109c8bb")]
pub unsafe trait IPreview: IBase {
    pub fn good(&self, v: *mut bool) -> HRESULT;
}
#[interface("08f327ff-85d5-48b9-aee9-28511e339f9f")]
pub unsafe trait IFolders: IBase {
    pub fn from_path(&self, path: P, op: *mut P) -> HRESULT;
}
/// O andamento de qualquer trabalho demorado do Windows.
#[interface("00000036-0000-0000-c000-000000000046")]
pub unsafe trait IInfo: IBase {
    pub fn id(&self, v: *mut u32) -> HRESULT;
    pub fn status(&self, v: *mut i32) -> HRESULT;
    pub fn error(&self, v: *mut HRESULT) -> HRESULT;
    pub fn cancel(&self) -> HRESULT;
    pub fn close(&self) -> HRESULT;
}
/// Um trabalho que devolve algo. O código verdadeiro depende do que ele devolve; aqui o ponteiro já vem certo e
/// nunca se pergunta por este.
#[interface("00000000-0000-0000-0000-000000000001")]
pub unsafe trait IJob: IBase {
    pub fn set_done(&self, h: P) -> HRESULT;
    pub fn done(&self, h: *mut P) -> HRESULT;
    pub fn results(&self, v: *mut P) -> HRESULT;
}

/// Chama uma função que devolve um valor simples.
pub fn ask<T: Default>(f: impl FnOnce(*mut T) -> HRESULT) -> Result<T> {
    let mut v = T::default();
    f(&mut v).ok().map(|_| v)
}
/// O mesmo para um objeto.
pub fn take<T: Interface>(f: impl FnOnce(*mut P) -> HRESULT) -> Result<T> {
    let mut p: P = std::ptr::null_mut();
    f(&mut p).ok()?;
    if p.is_null() {
        return Err(Error::empty());
    }
    Ok(unsafe { T::from_raw(p) })
}
pub fn scanners() -> Result<IStatics> {
    unsafe { RoGetActivationFactory(h!("Windows.Devices.Scanners.ImageScanner")) }
}
pub fn folders() -> Result<IFolders> {
    unsafe { RoGetActivationFactory(h!("Windows.Storage.StorageFolder")) }
}
/// Um texto como o Windows recebe: o ponteiro vale enquanto `s` viver.
pub fn text(s: &HSTRING) -> P {
    unsafe { std::mem::transmute_copy(s) }
}
