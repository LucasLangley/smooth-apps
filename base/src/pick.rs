//! As janelas de abrir e salvar: o Smooth Files, ou a do Windows quando ele não está na mesma pasta.
//! Têm um laço só delas: chamar por `Desk::modal`.
use crate::lang::find;
use smooth_ask::{Kind, Request};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

fn path(i: IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = i.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(p.to_hstring().to_os_string());
        CoTaskMemFree(Some(p.0 as _));
        Some(path)
    }
}
/// `None` quando não deu para mostrar a nossa.
fn ours(h: HWND, kind: Kind, types: &[(&str, &str)], ext: &str, name: &str) -> Option<Vec<PathBuf>> {
    let me = std::env::current_exe().ok()?;
    let key = me.file_name()?.to_string_lossy().to_lowercase();
    let types = types.iter().map(|t| (find(t.0).to_string(), t.1.to_string())).collect();
    let r = Request { kind, owner: h.0 as isize, name: name.into(), ext: ext.into(), types, key, exists: true, overwrite: true, ..Default::default() };
    let a = smooth_ask::show(&smooth_ask::program(&me)?, &r, |_| true).ok()?;
    Some(a.map(|a| a.paths).unwrap_or_default())
}
/// `types`: nome e padrões, como `("Texto", "*.txt;*.md")`.
fn filter<R>(types: &[(&str, &str)], f: impl FnOnce(&[COMDLG_FILTERSPEC]) -> R) -> R {
    let s: Vec<(HSTRING, HSTRING)> = types.iter().map(|t| (find(t.0).into(), t.1.into())).collect();
    let v: Vec<COMDLG_FILTERSPEC> = s.iter().map(|t| COMDLG_FILTERSPEC { pszName: PCWSTR(t.0.as_ptr()), pszSpec: PCWSTR(t.1.as_ptr()) }).collect();
    f(&v)
}
pub fn open(h: HWND, types: &[(&str, &str)]) -> Vec<PathBuf> {
    if let Some(v) = ours(h, Kind::Many, types, "", "") {
        return v;
    }
    let go = || unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        filter(types, |t| d.SetFileTypes(t))?;
        d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM)?;
        d.Show(Some(h))?;
        let all = d.GetResults()?;
        Ok::<_, Error>((0..all.GetCount()?).filter_map(|i| path(all.GetItemAt(i).ok()?)).collect())
    };
    go().unwrap_or_default()
}
/// Onde salvar. A janela já pergunta antes de trocar um arquivo que existe.
pub fn save(h: HWND, types: &[(&str, &str)], ext: &str, name: &str) -> Option<PathBuf> {
    if let Some(v) = ours(h, Kind::Save, types, ext, name) {
        return v.into_iter().next();
    }
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        filter(types, |t| d.SetFileTypes(t)).ok()?;
        d.SetDefaultExtension(&HSTRING::from(ext)).ok()?;
        d.SetFileName(&HSTRING::from(name)).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(h)).ok()?;
        path(d.GetResult().ok()?)
    }
}
pub fn dir(h: HWND) -> Option<PathBuf> {
    if let Some(v) = ours(h, Kind::Folder, &[], "", "") {
        return v.into_iter().next();
    }
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(h)).ok()?;
        path(d.GetResult().ok()?)
    }
}
