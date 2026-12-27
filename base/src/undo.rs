//! Voltar atrás. Cada operação do Windows conta, item por item, o que fez; daqui sai o contrário.
use crate::ops;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

/// Onde um item está agora. Na Lixeira ele tem outro nome, que só o Windows entende.
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Path(PathBuf),
    Bin(Vec<u8>),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Leva o item para este caminho.
    Place(At, PathBuf),
    /// Para a Lixeira: não existia antes.
    Throw(PathBuf),
    /// Vários nomes de uma vez.
    Names(Vec<(PathBuf, String)>),
}

type Log = Rc<RefCell<Vec<Step>>>;

#[implement(IFileOperationProgressSink)]
struct Notes {
    log: Log,
    /// O que está saindo agora: depois de sair, o Windows já não sabe dizer de onde era.
    from: RefCell<Option<PathBuf>>,
}
fn path(i: &Ref<IShellItem>) -> Option<PathBuf> {
    unsafe {
        let p = i.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_hstring();
        CoTaskMemFree(Some(p.0 as _));
        Some(PathBuf::from(s.to_os_string()))
    }
}
fn bytes(i: &Ref<IShellItem>) -> Option<Vec<u8>> {
    unsafe {
        let p = SHGetIDListFromObject(i.as_ref()?).ok()?;
        let v = std::slice::from_raw_parts(p as *const u8, ILGetSize(Some(p)) as usize).to_vec();
        ILFree(Some(p));
        Some(v)
    }
}
fn in_bin(p: &Path) -> bool {
    p.components().nth(2).is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
}
impl Notes_Impl {
    fn moved(&self, hr: HRESULT, new: &Ref<IShellItem>) {
        let from = self.from.take();
        // Pular um item também é sucesso, mas não cria nada.
        if let (true, Some(old), Some(new)) = (hr.is_ok(), from, path(new)) {
            self.log.borrow_mut().push(if in_bin(&old) { Step::Throw(new) } else { Step::Place(At::Path(new), old) });
        }
    }
}
impl IFileOperationProgressSink_Impl for Notes_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, i: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.from.replace(path(&i));
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.moved(hr, &new);
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        self.from.replace(path(&i));
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        // Numa pasta que vai para outro disco, os itens de dentro passam por aqui antes dela.
        if self.from.borrow().is_none() {
            self.from.replace(path(&i));
        }
        self.moved(hr, &new);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(p)) = (hr.is_ok(), path(&new)) {
            self.log.borrow_mut().push(Step::Throw(p));
        }
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, i: Ref<IShellItem>) -> Result<()> {
        self.from.replace(path(&i));
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, i: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        let from = self.from.take().or_else(|| path(&i));
        // Sem item novo, foi apagado de vez, e não há o que desfazer.
        if let (true, Some(old), Some(b)) = (hr.is_ok(), from, bytes(&new)) {
            self.log.borrow_mut().push(Step::Place(At::Bin(b), old));
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Liga a anotação a uma operação. Depois de feita, `take` devolve como desfazer.
pub(crate) struct Trace(Log);
impl Trace {
    pub fn on(f: &IFileOperation) -> Result<Trace> {
        let log = Log::default();
        let s: IFileOperationProgressSink = Notes { log: log.clone(), from: Default::default() }.into();
        unsafe { f.Advise(&s)? };
        Ok(Trace(log))
    }
    pub fn take(self) -> Vec<Step> {
        neat(self.0.take())
    }
}
/// O que está dentro de uma pasta que volta inteira volta com ela.
fn neat(v: Vec<Step>) -> Vec<Step> {
    let covered = |s: &Step| {
        v.iter().any(|o| match (s, o) {
            (Step::Throw(a), Step::Throw(b)) => a != b && a.starts_with(b),
            (Step::Place(At::Path(a), x), Step::Place(At::Path(b), y)) => a != b && a.strip_prefix(b).is_ok_and(|r| x.strip_prefix(y).is_ok_and(|s| r == s)),
            _ => false,
        })
    };
    let keep: Vec<bool> = v.iter().map(|s| !covered(s)).collect();
    v.into_iter().zip(keep).filter(|x| x.1).map(|x| x.0).collect()
}

/// Faz os passos, do último para o primeiro. Devolve se foi até o fim e como desfazer isto.
pub fn back(steps: &[Step], owner: isize, quiet: bool) -> Result<(bool, Vec<Step>)> {
    if let [Step::Names(v)] = steps {
        return Ok((true, vec![Step::Names(ops::names(v)?)]));
    }
    unsafe {
        let f: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_SHOWELEVATIONPROMPT;
        if quiet {
            flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMATION;
        } else {
            f.SetOwnerWindow(HWND(owner as _))?;
        }
        if steps.iter().any(|s| matches!(s, Step::Throw(_))) {
            flags |= FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING;
        }
        let (mut any, mut lost) = (false, None);
        for s in steps.iter().rev() {
            let r = (|| -> Result<()> {
                match s {
                    Step::Throw(p) => f.DeleteItem(&ops::item(p)?, None),
                    // Sempre vem sozinho.
                    Step::Names(_) => Ok(()),
                    Step::Place(from, to) => {
                        let i: IShellItem = match from {
                            At::Path(p) => ops::item(p)?,
                            At::Bin(b) => SHCreateItemFromIDList(b.as_ptr() as *const ITEMIDLIST)?,
                        };
                        let (dir, name) = (to.parent().ok_or_else(Error::empty)?, HSTRING::from(to.file_name().unwrap_or_default()));
                        if matches!(from, At::Path(p) if p.parent() == Some(dir)) {
                            return f.RenameItem(&i, &name, None);
                        }
                        std::fs::create_dir_all(dir)?;
                        f.MoveItem(&i, &ops::item(dir)?, &name, None)
                    }
                }
            })();
            match r {
                Ok(()) => any = true,
                // Já não está onde estava; os outros ainda voltam.
                Err(e) => lost = Some(e),
            }
        }
        if !any {
            return Err(lost.unwrap_or_else(Error::empty));
        }
        f.SetOperationFlags(flags)?;
        let t = Trace::on(&f)?;
        f.PerformOperations()?;
        let whole = !f.GetAnyOperationsAborted()?.as_bool() && lost.is_none();
        Ok((whole, t.take()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{exists, run_noted, Op};

    /// Vai e volta com arquivos de verdade, passando pela Lixeira de verdade. No fim nada sobra nela.
    #[test]
    fn tudo_volta() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).unwrap() };
        let d = std::env::temp_dir().join(format!("smooth-files-volta-{}", std::process::id()));
        let (a, b) = (d.join("a"), d.join("b"));
        std::fs::create_dir_all(a.join("pasta")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("ação.txt"), "um").unwrap();
        std::fs::write(a.join("pasta/dentro.txt"), "dois").unwrap();
        let both = vec![a.join("ação.txt"), a.join("pasta")];
        let whole = || both.iter().all(|p| exists(p)) && std::fs::read_to_string(a.join("pasta/dentro.txt")).is_ok_and(|s| s == "dois");

        // Mover, desfazer, refazer, desfazer.
        let (ok, u) = run_noted(&Op::Move(both.clone(), b.clone()), 0, true).unwrap();
        assert!(ok && u.len() == 2 && !whole() && exists(&b.join("pasta/dentro.txt")));
        let (ok, r) = back(&u, 0, true).unwrap();
        assert!(ok && whole() && !exists(&b.join("pasta")));
        let (ok, u) = back(&r, 0, true).unwrap();
        assert!(ok && !whole() && exists(&b.join("ação.txt")));
        assert!(back(&u, 0, true).unwrap().0 && whole());

        let (_, u) = run_noted(&Op::Rename(both[0].clone(), "outro.txt".into()), 0, true).unwrap();
        assert!(exists(&a.join("outro.txt")));
        assert!(back(&u, 0, true).unwrap().0 && whole() && !exists(&a.join("outro.txt")));

        // Da Lixeira volta com o nome e o conteúdo.
        let (_, u) = run_noted(&Op::Recycle(both.clone()), 0, true).unwrap();
        assert_eq!(u.len(), 2, "{u:?}");
        assert!(both.iter().all(|p| !exists(p)));
        let (ok, r) = back(&u, 0, true).unwrap();
        assert!(ok && whole());
        assert!(r.iter().all(|s| matches!(s, Step::Throw(p) if both.contains(p))), "{r:?}");

        // Desfazer uma cópia tira a cópia e deixa o original.
        let (_, u) = run_noted(&Op::Copy(both.clone(), b.clone()), 0, true).unwrap();
        assert_eq!(u.len(), 2, "{u:?}");
        let (ok, r) = back(&u, 0, true).unwrap();
        assert!(ok && whole() && std::fs::read_dir(&b).unwrap().count() == 0);
        // Tira da Lixeira o que o teste pôs lá.
        assert!(back(&r, 0, true).unwrap().0 && exists(&b.join("pasta/dentro.txt")));

        // O que não está mais lá dá erro, sem mexer em nada.
        std::fs::remove_file(b.join("ação.txt")).unwrap();
        assert!(back(&[Step::Place(At::Path(b.join("ação.txt")), a.join("x.txt"))], 0, true).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn dentro_volta_com_a_pasta() {
        let p = |s: &str| PathBuf::from(s);
        let place = |a: &str, b: &str| Step::Place(At::Path(p(a)), p(b));
        let v = vec![place(r"D:\x\p\1", r"C:\p\1"), place(r"D:\x\p", r"C:\p"), place(r"D:\x\p\2", r"C:\q\2"), Step::Throw(p(r"C:\n\1")), Step::Throw(p(r"C:\n"))];
        assert_eq!(neat(v), [place(r"D:\x\p", r"C:\p"), place(r"D:\x\p\2", r"C:\q\2"), Step::Throw(p(r"C:\n"))]);
    }
}
