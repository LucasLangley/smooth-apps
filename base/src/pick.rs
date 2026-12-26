//! As janelas do Windows de abrir e salvar. Têm um laço só delas: chamar por `Desk::modal`.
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
/// `types`: nome e padrões, como `("Texto", "*.txt;*.md")`.
fn filter<R>(types: &[(&str, &str)], f: impl FnOnce(&[COMDLG_FILTERSPEC]) -> R) -> R {
    let s: Vec<(HSTRING, HSTRING)> = types.iter().map(|t| (t.0.into(), t.1.into())).collect();
    let v: Vec<COMDLG_FILTERSPEC> = s.iter().map(|t| COMDLG_FILTERSPEC { pszName: PCWSTR(t.0.as_ptr()), pszSpec: PCWSTR(t.1.as_ptr()) }).collect();
    f(&v)
}
pub fn open(h: HWND, types: &[(&str, &str)]) -> Vec<PathBuf> {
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
/// Onde salvar. O Windows já pergunta antes de trocar um arquivo que existe.
pub fn save(h: HWND, types: &[(&str, &str)], ext: &str, name: &str) -> Option<PathBuf> {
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
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(h)).ok()?;
        path(d.GetResult().ok()?)
    }
}
