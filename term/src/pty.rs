//! O programa que roda dentro do terminal, ligado pelo ConPTY do Windows.
use smooth_base::tr;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;

/// Um programa que se pode abrir numa aba.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    pub name: &'static str,
    pub line: String,
}
/// Os que existem neste computador.
pub fn shells() -> Vec<Shell> {
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from).unwrap_or_default();
    let (files, sys, local) = (var("ProgramFiles"), var("SystemRoot").join("System32"), var("LOCALAPPDATA"));
    let mut v = vec![];
    // As versões de teste não leem o perfil nem escrevem no histórico de ninguém.
    let quiet = if cfg!(debug_assertions) { " -NoProfile -NoExit -Command \"Set-PSReadLineOption -HistorySaveStyle SaveNothing\"" } else { "" };
    let mut add = |name, p: PathBuf, more: &str| {
        if p.exists() || p.symlink_metadata().is_ok() {
            v.push(Shell { name, line: format!("\"{}\"{more}", p.display()) });
        }
    };
    let pwsh = [files.join(r"PowerShell\7\pwsh.exe"), local.join(r"Microsoft\WindowsApps\pwsh.exe")].into_iter().find(|p| p.symlink_metadata().is_ok());
    add("PowerShell 7", pwsh.unwrap_or_default(), &format!(" -NoLogo{quiet}"));
    add("Windows PowerShell", sys.join(r"WindowsPowerShell\v1.0\powershell.exe"), &format!(" -NoLogo{quiet}"));
    add(tr!("Prompt de comando"), sys.join("cmd.exe"), "");
    let bash = [files.join(r"Git\bin\bash.exe"), local.join(r"Programs\Git\bin\bash.exe")].into_iter().find(|p| p.exists());
    add("Git Bash", bash.unwrap_or_default(), " -i -l");
    // O wsl.exe existe mesmo sem nenhum Linux instalado.
    let mut key = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Lxss"), None, KEY_READ, &mut key).is_ok() {
            let mut n = 0;
            let _ = RegQueryInfoKeyW(key, None, None, None, Some(&mut n), None, None, None, None, None, None, None);
            let _ = RegCloseKey(key);
            if n > 0 {
                add("Linux (WSL)", sys.join("wsl.exe"), " ~");
            }
        }
    }
    v
}

#[derive(Default)]
struct Pipe {
    data: Mutex<Vec<u8>>,
    room: Condvar,
    rung: AtomicBool,
    over: AtomicBool,
    code: AtomicU32,
    closed: AtomicBool,
}
/// O que se junta antes de o programa ter de esperar.
const MOST: usize = 4 << 20;

pub struct Pty {
    con: HPCON,
    process: HANDLE,
    pub pid: u32,
    pipe: Arc<Pipe>,
    keys: Sender<Vec<u8>>,
}
fn coord(c: usize, r: usize) -> COORD {
    COORD { X: c.clamp(1, 9999) as i16, Y: r.clamp(1, 9999) as i16 }
}
/// As variáveis de sempre, mais as que contam que aqui há cores.
fn env() -> Vec<u16> {
    let mut all: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (k, v) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor"), ("TERM_PROGRAM", "SmoothTerminal")] {
        all.insert(k.into(), v.into());
    }
    if cfg!(debug_assertions) {
        all.insert("HISTFILE".into(), "/dev/null".into());
    }
    let mut out = vec![];
    for (k, v) in all {
        out.extend(k.encode_wide());
        out.push(b'=' as u16);
        out.extend(v.encode_wide());
        out.push(0);
    }
    out.push(0);
    out
}

impl Pty {
    pub fn start(line: &str, dir: &Path, cols: usize, rows: usize, bell: impl Fn() + Send + Sync + Clone + 'static) -> Result<Pty> {
        unsafe {
            let (mut in_r, mut in_w, mut out_r, mut out_w) = (HANDLE::default(), HANDLE::default(), HANDLE::default(), HANDLE::default());
            CreatePipe(&mut in_r, &mut in_w, None, 0)?;
            CreatePipe(&mut out_r, &mut out_w, None, 1 << 16)?;
            let con = CreatePseudoConsole(coord(cols, rows), in_r, out_w, 0);
            let _ = (CloseHandle(in_r), CloseHandle(out_w));
            // Fecham sozinhos se algo falhar daqui em diante.
            let (mut read, mut write) = (std::fs::File::from_raw_handle(out_r.0), std::fs::File::from_raw_handle(in_w.0));
            let con = con?;

            let mut size = 0;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
            let mut list = vec![0usize; size / 8 + 1];
            let attrs = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr() as _);
            let mut si = STARTUPINFOEXW { lpAttributeList: attrs, ..Default::default() };
            si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // Sem isto o programa herdaria a saída de quem abriu o terminal.
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            let mut cmd: Vec<u16> = line.encode_utf16().chain([0]).collect();
            let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
            let vars = env();
            let mut pi = PROCESS_INFORMATION::default();
            let r = InitializeProcThreadAttributeList(Some(attrs), 1, None, &mut size)
                .and_then(|_| UpdateProcThreadAttribute(attrs, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, Some(con.0 as _), size_of::<HPCON>(), None, None))
                .and_then(|_| {
                    let how = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
                    CreateProcessW(None, Some(PWSTR(cmd.as_mut_ptr())), None, None, false, how, Some(vars.as_ptr() as _), PCWSTR(dir.as_ptr()), &si.StartupInfo, &mut pi)
                });
            DeleteProcThreadAttributeList(attrs);
            if let Err(e) = r {
                drop(read);
                ClosePseudoConsole(con);
                return Err(e);
            }
            let _ = CloseHandle(pi.hThread);

            let pipe = Arc::new(Pipe::default());
            let (p, ring) = (pipe.clone(), bell.clone());
            std::thread::spawn(move || {
                let mut b = vec![0u8; 1 << 16];
                while let Ok(n) = read.read(&mut b) {
                    if n == 0 {
                        break;
                    }
                    let mut d = p.data.lock().unwrap();
                    // Um programa que fala sem parar espera a janela acompanhar.
                    while d.len() > MOST && !p.closed.load(Relaxed) {
                        d = p.room.wait(d).unwrap();
                    }
                    if !p.closed.load(Relaxed) {
                        d.extend_from_slice(&b[..n]);
                    }
                    drop(d);
                    if !p.rung.swap(true, AcqRel) {
                        ring();
                    }
                }
            });
            // Colar muito texto não pode travar a janela.
            let (keys, typed) = channel::<Vec<u8>>();
            std::thread::spawn(move || {
                for b in typed {
                    if write.write_all(&b).is_err() {
                        break;
                    }
                }
            });
            let mut own = HANDLE::default();
            DuplicateHandle(GetCurrentProcess(), pi.hProcess, GetCurrentProcess(), &mut own, 0, false, DUPLICATE_SAME_ACCESS)?;
            let (p, h) = (pipe.clone(), own.0 as isize);
            std::thread::spawn(move || {
                let h = HANDLE(h as _);
                WaitForSingleObject(h, INFINITE);
                let mut code = 0;
                let _ = GetExitCodeProcess(h, &mut code);
                let _ = CloseHandle(h);
                // As últimas palavras ainda podem estar a caminho.
                std::thread::sleep(std::time::Duration::from_millis(80));
                p.code.store(code, Relaxed);
                p.over.store(true, Release);
                bell();
            });
            Ok(Pty { con, process: pi.hProcess, pid: pi.dwProcessId, pipe, keys })
        }
    }
    pub fn take(&self) -> Vec<u8> {
        self.pipe.rung.store(false, Release);
        let v = std::mem::take(&mut *self.pipe.data.lock().unwrap());
        self.pipe.room.notify_all();
        v
    }
    pub fn send(&self, b: impl Into<Vec<u8>>) {
        let _ = self.keys.send(b.into());
    }
    pub fn resize(&self, cols: usize, rows: usize) {
        unsafe {
            let _ = ResizePseudoConsole(self.con, coord(cols, rows));
        }
    }
    /// O código com que terminou.
    pub fn over(&self) -> Option<u32> {
        self.pipe.over.load(Acquire).then(|| self.pipe.code.load(Relaxed))
    }
    /// Se o shell está rodando algum programa.
    pub fn busy(&self) -> bool {
        unsafe {
            let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut any = false;
            let mut ok = Process32FirstW(s, &mut e);
            while ok.is_ok() {
                let name = String::from_utf16_lossy(&e.szExeFile).to_lowercase();
                // O Git Bash é um programa que abre outro igual.
                any |= e.th32ParentProcessID == self.pid && !["conhost.exe", "openconsole.exe", "bash.exe"].iter().any(|n| name.starts_with(n));
                ok = Process32NextW(s, &mut e);
            }
            let _ = CloseHandle(s);
            any
        }
    }
}
impl Drop for Pty {
    fn drop(&mut self) {
        self.pipe.closed.store(true, Relaxed);
        self.pipe.room.notify_all();
        let (con, h) = (self.con.0, self.process.0 as isize);
        // Fechar espera o programa sair; a janela não precisa esperar junto.
        std::thread::spawn(move || unsafe {
            ClosePseudoConsole(HPCON(con));
            let _ = CloseHandle(HANDLE(h as _));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vt::Screen;
    #[test]
    fn um_programa_de_verdade() {
        let s = shells();
        assert!(s.iter().any(|s| s.name == "Windows PowerShell") && s.iter().any(|s| s.name == "Prompt de comando"));
        let cmd = &s.iter().find(|s| s.name == "Prompt de comando").unwrap().line;
        let p = Pty::start(&format!("{cmd} /d /q /k prompt $g"), Path::new("C:\\"), 60, 10, || ()).unwrap();
        let mut scr = Screen::new(60, 10);
        let all = |s: &Screen| (0..s.len()).map(|i| s.line(i).text(0, 99)).collect::<Vec<_>>().join("\n");
        let until = |scr: &mut Screen, f: &dyn Fn(&str) -> bool| {
            for _ in 0..300 {
                scr.feed(&p.take());
                p.send(std::mem::take(&mut scr.reply));
                if f(&all(scr)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            panic!("não chegou: {:?}", all(scr));
        };
        until(&mut scr, &|s| s.contains('>'));
        p.send("echo um^dois & cd\r");
        until(&mut scr, &|s| s.contains("umdois") && s.contains("C:\\"));
        assert!(!p.busy());
        p.send("exit 7\r");
        for _ in 0..200 {
            if p.over().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(p.over(), Some(7));
    }
}
