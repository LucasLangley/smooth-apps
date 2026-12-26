//! O Windows carrega esta biblioteca em cada programa que abre a janela comum de abrir ou salvar.
//! Ela tem sempre a janela do Windows à mão e repassa tudo a ela; só na hora de aparecer decide
//! quem mostra. Quando o programa pede algo que o Smooth Files não faz, como botões próprios, ou
//! quando algo dá errado, quem aparece é a do Windows.
mod item;

use smooth_ask::{Answer, Kind, Request};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;

/// Onde o Windows guarda as janelas de verdade.
fn real(class: &GUID) -> Result<IClassFactory> {
    type Get = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
    unsafe {
        let m = LoadLibraryExW(w!("comdlg32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f = GetProcAddress(m, s!("DllGetClassObject")).ok_or_else(|| Error::from(E_FAIL))?;
        let f: Get = std::mem::transmute(f);
        let mut p = std::ptr::null_mut();
        f(class, &IClassFactory::IID, &mut p).ok()?;
        Ok(IClassFactory::from_raw(p))
    }
}
/// O Smooth Files, que mora na mesma pasta que esta biblioteca.
fn program() -> Option<PathBuf> {
    unsafe {
        let mut m = HMODULE::default();
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, PCWSTR(program as *const () as _), &mut m).ok()?;
        let mut b = [0u16; 1024];
        let n = GetModuleFileNameW(Some(m), &mut b) as usize;
        smooth_ask::program(&PathBuf::from(String::from_utf16_lossy(&b[..n])))
    }
}
/// Quem está pedindo.
fn host() -> String {
    std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().to_lowercase())).unwrap_or_default()
}
fn text(s: &PCWSTR) -> String {
    if s.is_null() { String::new() } else { unsafe { s.to_string() }.unwrap_or_default() }
}

#[derive(Default)]
struct State {
    types: Vec<(String, String)>,
    /// A partir de 1, como o Windows conta.
    at: u32,
    title: String,
    ok: String,
    name: String,
    ext: String,
    dir: Option<PathBuf>,
    hint: Option<PathBuf>,
    guid: Option<GUID>,
    events: Vec<(u32, IFileDialogEvents)>,
    /// O que foi escolhido na nossa janela.
    got: Option<Vec<PathBuf>>,
}
struct Core {
    inner: IFileDialog,
    save: bool,
    s: RefCell<State>,
    /// O programa mexeu em algo que só a janela do Windows tem.
    native: Cell<bool>,
    closed: Cell<Option<HRESULT>>,
}

impl Core {
    fn new(inner: IFileDialog, save: bool) -> Core {
        Core { inner, save, s: RefCell::new(State { at: 1, ..Default::default() }), native: Cell::new(false), closed: Cell::new(None) }
    }
    fn plain(&self) -> Result<IFileDialogCustomize> {
        self.native.set(true);
        self.inner.cast()
    }
    /// O Edge põe em toda janela de abrir um atalho dele. Sem o atalho, a escolha funciona igual.
    fn extra(&self) -> Result<IFileDialogCustomize> {
        if host() == "msedge.exe" { self.inner.cast() } else { self.plain() }
    }
    fn request(&self, owner: HWND) -> Result<Request> {
        let o = unsafe { self.inner.GetOptions()? };
        let has = |f: FILEOPENDIALOGOPTIONS| o.0 & f.0 != 0;
        let s = self.s.borrow();
        let kind = match (self.save, has(FOS_PICKFOLDERS), has(FOS_ALLOWMULTISELECT)) {
            // Salvar escolhendo pastas, ou várias pastas de uma vez: a nossa não faz.
            (true, true, _) | (_, true, true) => return Err(E_NOTIMPL.into()),
            (true, ..) => Kind::Save,
            (_, true, _) => Kind::Folder,
            (_, _, true) => Kind::Many,
            _ => Kind::Open,
        };
        if has(FOS_ALLNONSTORAGEITEMS) {
            return Err(E_NOTIMPL.into());
        }
        Ok(Request {
            kind,
            owner: owner.0 as isize,
            title: s.title.clone(),
            ok: s.ok.clone(),
            name: s.name.clone(),
            ext: s.ext.trim_start_matches('.').split(';').next().unwrap_or("").to_string(),
            types: if kind == Kind::Folder { vec![] } else { s.types.clone() },
            at: s.at.max(1) as usize - 1,
            dir: s.dir.clone(),
            hint: s.hint.clone(),
            key: format!("{} {}", host(), s.guid.map(|g| format!("{g:?}")).unwrap_or_default()).trim().to_string(),
            exists: has(FOS_FILEMUSTEXIST),
            overwrite: has(FOS_OVERWRITEPROMPT),
            links: has(FOS_NODEREFERENCELINKS),
        })
    }
    /// Pergunta a quem pediu se a escolha serve. Só um "não" claro a recusa.
    fn fine(&self, me: &IFileDialog, a: &Answer) -> bool {
        let all: Vec<IFileDialogEvents> = {
            let mut s = self.s.borrow_mut();
            s.got = Some(a.paths.clone());
            s.at = a.at as u32 + 1;
            if let Some(n) = a.paths.first().and_then(|p| p.file_name()) {
                s.name = n.to_string_lossy().into_owned();
            }
            s.events.iter().map(|e| e.1.clone()).collect()
        };
        all.iter().all(|e| {
            let r = unsafe { (e.vtable().OnFileOk)(e.as_raw(), me.as_raw()) };
            r.is_ok() && r != S_FALSE || r == E_NOTIMPL
        })
    }
    fn show(&self, me: IFileDialog, owner: HWND) -> Result<()> {
        self.s.borrow_mut().got = None;
        self.closed.set(None);
        let ours = || {
            let exe = program().filter(|_| !self.native.get())?;
            let req = self.request(owner).ok()?;
            smooth_ask::show(&exe, &req, |a| self.fine(&me, a) || self.closed.get().is_some()).ok()
        };
        let Some(r) = ours() else { return unsafe { self.inner.Show(Some(owner)) } };
        if let Some(hr) = self.closed.take() {
            return hr.ok();
        }
        match r {
            Some(_) => Ok(()),
            None => {
                self.s.borrow_mut().got = None;
                Err(HRESULT::from_win32(ERROR_CANCELLED.0).into())
            }
        }
    }
    fn one(&self) -> Option<Result<IShellItem>> {
        let p = self.s.borrow().got.as_ref()?.first()?.clone();
        Some(item::of(&p))
    }
    fn many(&self) -> Option<Result<IShellItemArray>> {
        let v = self.s.borrow().got.clone()?;
        Some(item::array(&v))
    }
}

#[implement(IFileOpenDialog, IFileDialog2, IFileDialogCustomize)]
struct Open(Core);
#[implement(IFileSaveDialog, IFileDialog2, IFileDialogCustomize)]
struct Save(Core);

macro_rules! common {
    ($t:ident) => {
        impl IModalWindow_Impl for $t {
            fn Show(&self, owner: HWND) -> Result<()> {
                let me: IFileDialog2 = self.to_interface();
                self.0.show(me.into(), owner)
            }
        }
        impl IFileDialog_Impl for $t {
            fn SetFileTypes(&self, n: u32, v: *const COMDLG_FILTERSPEC) -> Result<()> {
                // Muitos programas mandam uma lista vazia quando qualquer arquivo serve.
                let v = if n == 0 || v.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(v, n as usize) } };
                unsafe { self.0.inner.SetFileTypes(v)? };
                self.0.s.borrow_mut().types = v.iter().map(|t| (text(&t.pszName), text(&t.pszSpec))).collect();
                Ok(())
            }
            fn SetFileTypeIndex(&self, i: u32) -> Result<()> {
                self.0.s.borrow_mut().at = i;
                unsafe { self.0.inner.SetFileTypeIndex(i) }
            }
            fn GetFileTypeIndex(&self) -> Result<u32> {
                if self.0.s.borrow().got.is_some() {
                    return Ok(self.0.s.borrow().at);
                }
                unsafe { self.0.inner.GetFileTypeIndex() }
            }
            fn Advise(&self, e: Ref<IFileDialogEvents>) -> Result<u32> {
                let e = e.ok()?;
                let id = unsafe { self.0.inner.Advise(e)? };
                self.0.s.borrow_mut().events.push((id, e.clone()));
                Ok(id)
            }
            fn Unadvise(&self, id: u32) -> Result<()> {
                self.0.s.borrow_mut().events.retain(|e| e.0 != id);
                unsafe { self.0.inner.Unadvise(id) }
            }
            fn SetOptions(&self, o: FILEOPENDIALOGOPTIONS) -> Result<()> {
                unsafe { self.0.inner.SetOptions(o) }
            }
            fn GetOptions(&self) -> Result<FILEOPENDIALOGOPTIONS> {
                unsafe { self.0.inner.GetOptions() }
            }
            fn SetDefaultFolder(&self, i: Ref<IShellItem>) -> Result<()> {
                self.0.s.borrow_mut().hint = i.as_ref().and_then(item::path);
                unsafe { self.0.inner.SetDefaultFolder(i.as_ref()) }
            }
            fn SetFolder(&self, i: Ref<IShellItem>) -> Result<()> {
                self.0.s.borrow_mut().dir = i.as_ref().and_then(item::path);
                unsafe { self.0.inner.SetFolder(i.as_ref()) }
            }
            fn GetFolder(&self) -> Result<IShellItem> {
                let up = self.0.s.borrow().got.as_ref().and_then(|v| Some(v.first()?.parent()?.to_path_buf()));
                match up {
                    Some(p) => item::of(&p),
                    None => unsafe { self.0.inner.GetFolder() },
                }
            }
            fn GetCurrentSelection(&self) -> Result<IShellItem> {
                self.0.one().unwrap_or_else(|| unsafe { self.0.inner.GetCurrentSelection() })
            }
            fn SetFileName(&self, n: &PCWSTR) -> Result<()> {
                self.0.s.borrow_mut().name = text(n);
                unsafe { self.0.inner.SetFileName(*n) }
            }
            fn GetFileName(&self) -> Result<PWSTR> {
                if self.0.s.borrow().got.is_none() {
                    return unsafe { self.0.inner.GetFileName() };
                }
                item::string(&self.0.s.borrow().name)
            }
            fn SetTitle(&self, t: &PCWSTR) -> Result<()> {
                self.0.s.borrow_mut().title = text(t);
                unsafe { self.0.inner.SetTitle(*t) }
            }
            fn SetOkButtonLabel(&self, t: &PCWSTR) -> Result<()> {
                self.0.s.borrow_mut().ok = text(t);
                unsafe { self.0.inner.SetOkButtonLabel(*t) }
            }
            fn SetFileNameLabel(&self, t: &PCWSTR) -> Result<()> {
                unsafe { self.0.inner.SetFileNameLabel(*t) }
            }
            fn GetResult(&self) -> Result<IShellItem> {
                self.0.one().unwrap_or_else(|| unsafe { self.0.inner.GetResult() })
            }
            fn AddPlace(&self, i: Ref<IShellItem>, at: FDAP) -> Result<()> {
                unsafe { self.0.inner.AddPlace(i.as_ref(), at) }
            }
            fn SetDefaultExtension(&self, e: &PCWSTR) -> Result<()> {
                self.0.s.borrow_mut().ext = text(e);
                unsafe { self.0.inner.SetDefaultExtension(*e) }
            }
            fn Close(&self, hr: HRESULT) -> Result<()> {
                self.0.closed.set(Some(hr));
                let _ = unsafe { self.0.inner.Close(hr) };
                Ok(())
            }
            fn SetClientGuid(&self, g: *const GUID) -> Result<()> {
                self.0.s.borrow_mut().guid = unsafe { g.as_ref() }.copied();
                unsafe { self.0.inner.SetClientGuid(g) }
            }
            fn ClearClientData(&self) -> Result<()> {
                unsafe { self.0.inner.ClearClientData() }
            }
            fn SetFilter(&self, f: Ref<IShellItemFilter>) -> Result<()> {
                self.0.native.set(true);
                unsafe { self.0.inner.SetFilter(f.as_ref()) }
            }
        }
        impl IFileDialog2_Impl for $t {
            fn SetCancelButtonLabel(&self, t: &PCWSTR) -> Result<()> {
                unsafe { self.0.inner.cast::<IFileDialog2>()?.SetCancelButtonLabel(*t) }
            }
            fn SetNavigationRoot(&self, i: Ref<IShellItem>) -> Result<()> {
                self.0.native.set(true);
                unsafe { self.0.inner.cast::<IFileDialog2>()?.SetNavigationRoot(i.as_ref()) }
            }
        }
        // Quem põe botões próprios na janela precisa da do Windows.
        impl IFileDialogCustomize_Impl for $t {
            common!(@plain EnableOpenDropDown(id: u32));
            common!(@plain AddMenu(id: u32, t: &PCWSTR));
            fn AddPushButton(&self, id: u32, t: &PCWSTR) -> Result<()> {
                unsafe { self.0.extra()?.AddPushButton(id, *t) }
            }
            common!(@plain AddComboBox(id: u32));
            common!(@plain AddRadioButtonList(id: u32));
            fn AddCheckButton(&self, id: u32, t: &PCWSTR, on: BOOL) -> Result<()> {
                unsafe { self.0.plain()?.AddCheckButton(id, *t, on.as_bool()) }
            }
            common!(@plain AddEditBox(id: u32, t: &PCWSTR));
            common!(@plain AddSeparator(id: u32));
            common!(@plain AddText(id: u32, t: &PCWSTR));
            common!(@plain SetControlLabel(id: u32, t: &PCWSTR));
            fn GetControlState(&self, id: u32) -> Result<CDCONTROLSTATEF> {
                unsafe { self.0.plain()?.GetControlState(id) }
            }
            fn SetControlState(&self, id: u32, s: CDCONTROLSTATEF) -> Result<()> {
                unsafe { self.0.plain()?.SetControlState(id, s) }
            }
            fn GetEditBoxText(&self, id: u32) -> Result<*mut u16> {
                unsafe { self.0.plain()?.GetEditBoxText(id) }
            }
            common!(@plain SetEditBoxText(id: u32, t: &PCWSTR));
            fn GetCheckButtonState(&self, id: u32) -> Result<BOOL> {
                unsafe { self.0.plain()?.GetCheckButtonState(id) }
            }
            fn SetCheckButtonState(&self, id: u32, on: BOOL) -> Result<()> {
                unsafe { self.0.plain()?.SetCheckButtonState(id, on.as_bool()) }
            }
            fn AddControlItem(&self, id: u32, i: u32, t: &PCWSTR) -> Result<()> {
                unsafe { self.0.plain()?.AddControlItem(id, i, *t) }
            }
            fn RemoveControlItem(&self, id: u32, i: u32) -> Result<()> {
                unsafe { self.0.plain()?.RemoveControlItem(id, i) }
            }
            common!(@plain RemoveAllControlItems(id: u32));
            fn GetControlItemState(&self, id: u32, i: u32) -> Result<CDCONTROLSTATEF> {
                unsafe { self.0.plain()?.GetControlItemState(id, i) }
            }
            fn SetControlItemState(&self, id: u32, i: u32, s: CDCONTROLSTATEF) -> Result<()> {
                unsafe { self.0.plain()?.SetControlItemState(id, i, s) }
            }
            fn GetSelectedControlItem(&self, id: u32) -> Result<u32> {
                unsafe { self.0.plain()?.GetSelectedControlItem(id) }
            }
            fn SetSelectedControlItem(&self, id: u32, i: u32) -> Result<()> {
                unsafe { self.0.plain()?.SetSelectedControlItem(id, i) }
            }
            fn StartVisualGroup(&self, id: u32, t: &PCWSTR) -> Result<()> {
                unsafe { self.0.extra()?.StartVisualGroup(id, *t) }
            }
            fn EndVisualGroup(&self) -> Result<()> {
                unsafe { self.0.extra()?.EndVisualGroup() }
            }
            common!(@plain MakeProminent(id: u32));
            fn SetControlItemText(&self, id: u32, i: u32, t: &PCWSTR) -> Result<()> {
                unsafe { self.0.plain()?.SetControlItemText(id, i, *t) }
            }
        }
    };
    (@plain $f:ident($id:ident: u32)) => {
        fn $f(&self, $id: u32) -> Result<()> {
            unsafe { self.0.plain()?.$f($id) }
        }
    };
    (@plain $f:ident($id:ident: u32, $t:ident: &PCWSTR)) => {
        fn $f(&self, $id: u32, $t: &PCWSTR) -> Result<()> {
            unsafe { self.0.plain()?.$f($id, *$t) }
        }
    };
}
common!(Open_Impl);
common!(Save_Impl);

impl IFileOpenDialog_Impl for Open_Impl {
    fn GetResults(&self) -> Result<IShellItemArray> {
        self.0.many().unwrap_or_else(|| unsafe { self.0.inner.cast::<IFileOpenDialog>()?.GetResults() })
    }
    fn GetSelectedItems(&self) -> Result<IShellItemArray> {
        self.0.many().unwrap_or_else(|| unsafe { self.0.inner.cast::<IFileOpenDialog>()?.GetSelectedItems() })
    }
}
impl Save_Impl {
    fn theirs(&self) -> Result<IFileSaveDialog> {
        self.0.inner.cast()
    }
}
impl IFileSaveDialog_Impl for Save_Impl {
    fn SetSaveAsItem(&self, i: Ref<IShellItem>) -> Result<()> {
        if let Some(p) = i.as_ref().and_then(item::path) {
            self.0.s.borrow_mut().name = p.to_string_lossy().into_owned();
        }
        unsafe { self.theirs()?.SetSaveAsItem(i.as_ref()) }
    }
    fn SetProperties(&self, p: Ref<IPropertyStore>) -> Result<()> {
        unsafe { self.theirs()?.SetProperties(p.as_ref()) }
    }
    fn SetCollectedProperties(&self, p: Ref<IPropertyDescriptionList>, more: BOOL) -> Result<()> {
        // Autor, etiquetas e afins são escritos na janela do Windows.
        self.0.native.set(true);
        unsafe { self.theirs()?.SetCollectedProperties(p.as_ref(), more.as_bool()) }
    }
    fn GetProperties(&self) -> Result<IPropertyStore> {
        unsafe { self.theirs()?.GetProperties() }
    }
    fn ApplyProperties(&self, i: Ref<IShellItem>, p: Ref<IPropertyStore>, h: HWND, s: Ref<IFileOperationProgressSink>) -> Result<()> {
        unsafe { self.theirs()?.ApplyProperties(i.as_ref(), p.as_ref(), h, s.as_ref()) }
    }
}

#[implement(IClassFactory)]
struct Factory {
    real: IClassFactory,
    save: bool,
}
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        unsafe {
            if out.is_null() {
                return Err(E_POINTER.into());
            }
            *out = std::ptr::null_mut();
            let theirs = || (self.real.vtable().CreateInstance)(self.real.as_raw(), outer.as_ref().map_or(std::ptr::null_mut(), |o| o.as_raw()), iid, out).ok();
            // O Explorador fica com a dele: um defeito nosso não pode derrubar a barra e a área de trabalho.
            if !outer.is_null() || host() == "explorer.exe" || program().is_none() {
                return theirs();
            }
            let inner: IFileDialog = self.real.CreateInstance(None)?;
            let core = Core::new(inner, self.save);
            let me: IFileDialog2 = if self.save { Save(core).into() } else { Open(core).into() };
            // Há partes sem documentação que só a do Windows conhece.
            if me.query(iid, out).is_err() {
                return theirs();
            }
            Ok(())
        }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// Chamada pelo Windows, com ponteiros dele.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe {
        *out = std::ptr::null_mut();
        let class = *class;
        if class != FileOpenDialog && class != FileSaveDialog {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        match real(&class) {
            Ok(real) => IClassFactory::from(Factory { real, save: class == FileSaveDialog }).query(iid, out),
            Err(e) => e.code(),
        }
    }
}
/// Fica até o programa fechar: sair no meio de uma janela o derrubaria.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
