//! Caminhos no formato em que o Windows os entrega aos programas.
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, WIN32_FIND_DATAW};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

/// Deixa criar o item de um arquivo que ainda não existe, como o que vai ser salvo.
#[implement(IFileSystemBindData)]
struct Soon;
impl IFileSystemBindData_Impl for Soon_Impl {
    fn SetFindData(&self, _: *const WIN32_FIND_DATAW) -> Result<()> {
        Ok(())
    }
    fn GetFindData(&self, d: *mut WIN32_FIND_DATAW) -> Result<()> {
        if d.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *d = WIN32_FIND_DATAW { dwFileAttributes: FILE_ATTRIBUTE_NORMAL.0, ..Default::default() } };
        Ok(())
    }
}

pub fn of(p: &Path) -> Result<IShellItem> {
    let name = HSTRING::from(p.as_os_str());
    unsafe {
        if let Ok(i) = SHCreateItemFromParsingName(&name, None) {
            return Ok(i);
        }
        let c = CreateBindCtx(0)?;
        let o = BIND_OPTS { cbStruct: size_of::<BIND_OPTS>() as u32, grfMode: STGM_CREATE.0, ..Default::default() };
        c.SetBindOptions(&o)?;
        c.RegisterObjectParam(w!("File System Bind Data"), &IFileSystemBindData::from(Soon))?;
        SHCreateItemFromParsingName(&name, &c)
    }
}
pub fn array(v: &[PathBuf]) -> Result<IShellItemArray> {
    unsafe {
        let ids: Vec<*mut ITEMIDLIST> = v.iter().map(|p| SHGetIDListFromObject(&of(p)?)).collect::<Result<_>>()?;
        let all: Vec<*const ITEMIDLIST> = ids.iter().map(|p| *p as _).collect();
        let r = SHCreateShellItemArrayFromIDLists(&all);
        ids.iter().for_each(|p| ILFree(Some(*p)));
        r
    }
}
pub fn path(i: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = i.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(Into::into)
    }
}
/// Um texto que quem recebe devolve ao Windows.
pub fn string(s: &str) -> Result<PWSTR> {
    unsafe { SHStrDupW(&HSTRING::from(s)) }
}
