//! O que está rodando e quanto cada coisa usa. Tudo é só leitura e nada precisa de administrador.
use smooth_base::tr;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, out: *mut c_void, len: u32, need: *mut u32) -> i32;
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    len: u16,
    max: u16,
    at: *const u16,
}
/// SYSTEM_PROCESS_INFORMATION, em 64 bits.
#[repr(C)]
struct Raw {
    next: u32,
    threads: u32,
    private: i64,
    _faults: u32,
    _peak: u32,
    _cycles: u64,
    born: i64,
    user: i64,
    kernel: i64,
    name: Text,
    _priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    _key: usize,
    _virtual: [usize; 2],
    _page_faults: u32,
    _sets: [usize; 2],
    _quota: [usize; 4],
    _file: [usize; 2],
    _pages: usize,
    _ops: [i64; 3],
    read: i64,
    write: i64,
    _other: i64,
}
const _: () = assert!(size_of::<Raw>() == 0x100);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: u32,
    /// Quando começou: o Windows reaproveita os números, e isto diz se ainda é o mesmo processo.
    pub born: i64,
    pub exe: String,
    pub path: Option<PathBuf>,
    /// O nome que o programa se dá.
    pub name: String,
    /// Nos processos de serviços, quais são.
    pub services: String,
    /// De 0 a 100, do computador todo.
    pub cpu: f32,
    pub mem: u64,
    /// Bytes por segundo que lê e grava, contando o que sai da memória.
    pub io: f32,
    pub gpu: f32,
    /// As janelas à vista.
    pub windows: Vec<isize>,
    pub hung: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Total {
    pub cpu: f32,
    pub mem: (u64, u64),
    pub gpu: f32,
    pub video: (u64, u64),
    /// Quanto do tempo o disco passou ocupado, e bytes por segundo lidos e gravados.
    pub disk: (f32, f32, f32),
    /// Bytes por segundo que chegam e que saem.
    pub net: (f32, f32),
    pub up: u64,
}
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub all: Vec<Proc>,
    pub total: Total,
}

struct Pdh {
    q: PDH_HQUERY,
    gpu: PDH_HCOUNTER,
    video: PDH_HCOUNTER,
    idle: PDH_HCOUNTER,
    read: PDH_HCOUNTER,
    write: PDH_HCOUNTER,
}
struct Before {
    at: Instant,
    /// Processador e bytes de cada um.
    of: HashMap<(u32, i64), (i64, i64)>,
    idle: i64,
    net: (u64, u64),
}
struct Known {
    path: Option<PathBuf>,
    name: String,
    /// O nome ainda é o do arquivo; o verdadeiro vem numa próxima leitura.
    soon: bool,
}
pub struct Reader {
    buf: Vec<u64>,
    before: Option<Before>,
    pdh: Option<Pdh>,
    known: HashMap<(u32, i64), Known>,
    names: HashMap<PathBuf, String>,
    /// Até quando esta leitura pode gastar tempo abrindo programas para ver o nome deles.
    until: Instant,
    services: HashMap<u32, Vec<String>>,
    services_at: Option<Instant>,
    drives: Vec<(String, String)>,
    video: u64,
    cores: f32,
}

fn wide(p: &[u16]) -> String {
    String::from_utf16_lossy(&p[..p.iter().position(|c| *c == 0).unwrap_or(p.len())])
}

impl Reader {
    pub fn new() -> Reader {
        let mut i = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut i) };
        Reader { buf: vec![0; 128 * 1024], before: None, pdh: pdh(), known: HashMap::new(), names: HashMap::new(), until: Instant::now(), services: HashMap::new(), services_at: None, drives: drives(), video: video(), cores: i.dwNumberOfProcessors.max(1) as f32 }
    }

    /// Cada leitura conta o que passou desde a anterior; a primeira vem sem processador.
    pub fn read(&mut self) -> Sample {
        let at = Instant::now();
        let mut raw = self.raw();
        // A primeira precisa ser rápida: é a janela abrindo.
        self.until = at + Duration::from_millis(if self.before.is_none() { 120 } else { 600 });
        let past = self.before.as_ref().map(|b| (at - b.at).as_secs_f32().max(0.05));
        let mut total = Total { video: (0, self.video), up: unsafe { GetTickCount64() } / 1000, ..Default::default() };
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            total.mem = (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys);
        }
        let gpu = self.counters(&mut total);
        let net = net();
        let mut windows = windows();
        raw.sort_by_key(|p| !windows.contains_key(&p.0.pid));
        if self.services_at.is_none_or(|t| t.elapsed().as_secs() > 20) {
            self.services = services();
            self.services_at = Some(at);
        }

        let mut of = HashMap::with_capacity(raw.len());
        let mut idle = 0;
        let mut all = Vec::with_capacity(raw.len());
        for (p, exe, busy, bytes) in raw {
            if p.pid == 0 {
                idle = busy;
                continue;
            }
            let id = (p.pid, p.born);
            of.insert(id, (busy, bytes));
            let mut p = Proc { exe, ..p };
            if let (Some(b), Some(t)) = (&self.before, past) {
                // Um processo que nasceu agora usou tudo o que usou neste intervalo.
                let was = b.of.get(&id).copied().unwrap_or((0, 0));
                p.cpu = ((busy - was.0).max(0) as f32 / (t * 1e7 * self.cores) * 100.0).min(100.0);
                p.io = (bytes - was.1).max(0) as f32 / t;
            }
            p.gpu = gpu.get(&p.pid).copied().unwrap_or(0.0).min(100.0);
            (p.windows, p.hung) = windows.remove(&p.pid).unwrap_or_default();
            p.services = self.services.get(&p.pid).map(|v| v.join(", ")).unwrap_or_default();
            let k = self.know(id, &p.exe);
            (p.path, p.name) = k;
            all.push(p);
        }
        if let (Some(b), Some(t)) = (&self.before, past) {
            total.cpu = (100.0 - (idle - b.idle) as f32 / (t * 1e7 * self.cores) * 100.0).clamp(0.0, 100.0);
            total.net = (net.0.saturating_sub(b.net.0) as f32 / t, net.1.saturating_sub(b.net.1) as f32 / t);
        }
        self.known.retain(|k, _| of.contains_key(k));
        self.before = Some(Before { at, of, idle, net });
        Sample { all, total }
    }

    /// A lista do Windows, com o tempo de processador e os bytes desde o começo de cada um.
    fn raw(&mut self) -> Vec<(Proc, String, i64, i64)> {
        const PROCESSES: i32 = 5;
        const SMALL: i32 = 0xC000_0004_u32 as i32;
        let mut need = 0;
        loop {
            let r = unsafe { NtQuerySystemInformation(PROCESSES, self.buf.as_mut_ptr() as _, (self.buf.len() * 8) as u32, &mut need) };
            if r == SMALL {
                self.buf.resize(need as usize / 8 + 16 * 1024, 0);
                continue;
            }
            if r < 0 {
                return vec![];
            }
            break;
        }
        let mut v = vec![];
        let mut at = self.buf.as_ptr() as *const u8;
        loop {
            // O Windows põe cada entrada alinhada, e a última tem `next` zero.
            let p = unsafe { &*(at as *const Raw) };
            let exe = if p.name.at.is_null() { String::new() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p.name.at, p.name.len as usize / 2) }) };
            v.push((Proc { pid: p.pid as u32, born: p.born, mem: p.private as u64, ..Default::default() }, exe, p.user + p.kernel, p.read + p.write));
            if p.next == 0 {
                return v;
            }
            at = unsafe { at.add(p.next as usize) };
        }
    }

    fn know(&mut self, id: (u32, i64), exe: &str) -> (Option<PathBuf>, String) {
        if let Some(k) = self.known.get(&id).filter(|k| !k.soon) {
            return (k.path.clone(), k.name.clone());
        }
        let path = image(id.0).and_then(|p| self.letter(&p));
        let mut soon = false;
        let name = match (exe.to_lowercase().as_str(), &path) {
            ("system", _) => tr!("Núcleo do Windows").into(),
            ("registry", _) => tr!("Registro do Windows").into(),
            ("memory compression", _) => tr!("Memória comprimida").into(),
            ("secure system", _) => tr!("Sistema seguro").into(),
            ("svchost.exe", _) => tr!("Serviços do Windows").into(),
            (_, Some(p)) if !self.names.contains_key(p) && Instant::now() > self.until => {
                soon = true;
                bare(exe)
            }
            (_, Some(p)) => self.names.entry(p.clone()).or_insert_with(|| described(p).unwrap_or_else(|| bare(exe))).clone(),
            _ => bare(exe),
        };
        self.known.insert(id, Known { path: path.clone(), name: name.clone(), soon });
        (path, name)
    }
    /// De `\Device\HarddiskVolume3\...` para `C:\...`.
    fn letter(&self, p: &str) -> Option<PathBuf> {
        self.drives.iter().find_map(|(dev, l)| p.strip_prefix(dev.as_str()).filter(|r| r.starts_with('\\')).map(|r| PathBuf::from(format!("{l}{r}"))))
    }

    /// O que vem dos contadores do Windows; devolve a placa de vídeo por processo.
    fn counters(&self, t: &mut Total) -> HashMap<u32, f32> {
        let mut by = HashMap::new();
        let Some(p) = &self.pdh else { return by };
        if unsafe { PdhCollectQueryData(p.q) } != 0 {
            return by;
        }
        // Cada processo aparece uma vez por motor da placa; vale o motor mais ocupado.
        let mut engines: HashMap<&str, f32> = HashMap::new();
        let mut mine: HashMap<(u32, &str), f32> = HashMap::new();
        let v = array(p.gpu);
        for (name, x) in v.iter().filter(|x| x.1 > 0.0) {
            let Some((pid, engine)) = engine(name) else { continue };
            *engines.entry(engine).or_default() += *x as f32;
            *mine.entry((pid, engine)).or_default() += *x as f32;
        }
        for ((pid, _), x) in mine {
            let m: &mut f32 = by.entry(pid).or_default();
            *m = m.max(x);
        }
        t.gpu = engines.into_values().fold(0.0, f32::max).min(100.0);
        t.video.0 = array(p.video).iter().map(|x| x.1).sum::<f64>() as u64;
        t.disk = ((100.0 - one(p.idle).unwrap_or(100.0)).clamp(0.0, 100.0) as f32, one(p.read).unwrap_or(0.0) as f32, one(p.write).unwrap_or(0.0) as f32);
        by
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(p) = &self.pdh {
            unsafe { PdhCloseQuery(p.q) };
        }
    }
}

/// `pid_123_luid_0x0_0x1_phys_0_eng_3_engtype_3D`: o processo e o motor.
fn engine(s: &str) -> Option<(u32, &str)> {
    let r = s.strip_prefix("pid_")?;
    let (pid, engine) = r.split_once('_')?;
    Some((pid.parse().ok()?, engine))
}
fn bare(exe: &str) -> String {
    let n = exe.len();
    if n > 4 && exe.is_char_boundary(n - 4) && exe[n - 4..].eq_ignore_ascii_case(".exe") { exe[..n - 4].into() } else { exe.into() }
}

fn pdh() -> Option<Pdh> {
    unsafe {
        let mut q = PDH_HQUERY::default();
        if PdhOpenQueryW(None, 0, &mut q) != 0 {
            return None;
        }
        // Um contador que falte neste computador só fica em branco.
        let add = |p: PCWSTR| {
            let mut c = PDH_HCOUNTER::default();
            PdhAddEnglishCounterW(q, p, 0, &mut c);
            c
        };
        let p = Pdh {
            q,
            gpu: add(w!("\\GPU Engine(*)\\Utilization Percentage")),
            video: add(w!("\\GPU Adapter Memory(*)\\Dedicated Usage")),
            idle: add(w!("\\PhysicalDisk(_Total)\\% Idle Time")),
            read: add(w!("\\PhysicalDisk(_Total)\\Disk Read Bytes/sec")),
            write: add(w!("\\PhysicalDisk(_Total)\\Disk Write Bytes/sec")),
        };
        PdhCollectQueryData(q);
        Some(p)
    }
}
fn one(c: PDH_HCOUNTER) -> Option<f64> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    let ok = !c.is_invalid() && unsafe { PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, None, &mut v) } == 0 && v.CStatus == 0;
    ok.then(|| unsafe { v.Anonymous.doubleValue })
}
fn array(c: PDH_HCOUNTER) -> Vec<(String, f64)> {
    unsafe {
        let (mut bytes, mut n) = (0u32, 0u32);
        if c.is_invalid() || PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut n, None) != PDH_MORE_DATA {
            return vec![];
        }
        let mut b = vec![0u64; bytes as usize / 8 + 1];
        let p = b.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut n, Some(p)) != 0 {
            return vec![];
        }
        std::slice::from_raw_parts(p, n as usize).iter().filter(|i| i.FmtValue.CStatus <= 1).map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue)).collect()
    }
}

/// Bytes que já entraram e saíram pelas placas de rede de verdade.
fn net() -> (u64, u64) {
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() {
            return (0, 0);
        }
        let v = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        const HARDWARE: u8 = 1;
        let r = v.iter().filter(|i| i.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0 && i.OperStatus == IfOperStatusUp).fold((0, 0), |a, i| (a.0 + i.InOctets, a.1 + i.OutOctets));
        FreeMibTable(t as _);
        r
    }
}

/// A memória da maior placa de vídeo.
fn video() -> u64 {
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return 0 };
        (0..).map_while(|i| f.EnumAdapters1(i).ok()).filter_map(|a| a.GetDesc1().ok()).filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0).map(|d| d.DedicatedVideoMemory as u64).max().unwrap_or(0)
    }
}

/// Letra de cada disco e o nome que o Windows usa por dentro.
fn drives() -> Vec<(String, String)> {
    let mut v = vec![];
    for l in b'A'..=b'Z' {
        let l = format!("{}:", l as char);
        let mut b = [0u16; 512];
        if unsafe { QueryDosDeviceW(&HSTRING::from(&l), Some(&mut b)) } > 0 {
            v.push((wide(&b), l));
        }
    }
    v
}

/// O arquivo de um processo, sem precisar abri-lo.
fn image(pid: u32) -> Option<String> {
    #[repr(C)]
    struct Ask {
        pid: usize,
        name: Text,
    }
    const PROCESS_ID: i32 = 88;
    let mut b = vec![0u16; 1024];
    let mut a = Ask { pid: pid as usize, name: Text { len: 0, max: (b.len() * 2) as u16, at: b.as_mut_ptr() } };
    let r = unsafe { NtQuerySystemInformation(PROCESS_ID, &mut a as *mut _ as _, size_of::<Ask>() as u32, std::ptr::null_mut()) };
    (r >= 0 && a.name.len > 0).then(|| String::from_utf16_lossy(&b[..a.name.len as usize / 2]))
}

/// O nome escrito dentro do programa, na língua que ele tiver.
fn described(p: &Path) -> Option<String> {
    unsafe {
        let f = HSTRING::from(p);
        let n = GetFileVersionInfoSizeW(&f, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&f, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
        let mut lang = (0x0409u16, 0x04b0u16);
        if VerQueryValueW(b.as_ptr() as _, w!("\\VarFileInfo\\Translation"), &mut at, &mut len).as_bool() && len >= 4 {
            lang = *(at as *const (u16, u16));
        }
        let key = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang.0, lang.1));
        if !VerQueryValueW(b.as_ptr() as _, &key, &mut at, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = wide(std::slice::from_raw_parts(at as *const u16, len as usize)).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

/// O nome dos serviços que cada processo carrega.
fn services() -> HashMap<u32, Vec<String>> {
    let mut by: HashMap<u32, Vec<String>> = HashMap::new();
    unsafe {
        let Ok(m) = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) else { return by };
        let (mut need, mut n) = (0, 0);
        let _ = EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, None, &mut need, &mut n, None, None);
        let mut b = vec![0u64; need as usize / 8 + 512];
        let bytes = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8);
        if EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, Some(bytes), &mut need, &mut n, None, None).is_ok() {
            for s in std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize) {
                by.entry(s.ServiceStatusProcess.dwProcessId).or_default().push(s.lpDisplayName.to_string().unwrap_or_default());
            }
        }
        let _ = CloseServiceHandle(m);
    }
    by
}

/// As janelas que a pessoa vê, por processo, e se alguma parou de responder.
fn windows() -> HashMap<u32, (Vec<isize>, bool)> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let by = &mut *(l.0 as *mut HashMap<u32, (Vec<isize>, bool)>);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let app = ex & WS_EX_APPWINDOW.0 != 0;
            if !IsWindowVisible(h).as_bool() || ex & WS_EX_TOOLWINDOW.0 != 0 || GetWindow(h, GW_OWNER).is_ok() && !app || GetWindowTextLengthW(h) == 0 {
                return true.into();
            }
            // Janelas de aplicativos da loja continuam existindo, invisíveis, depois de fechadas.
            let mut hidden = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as _, 4);
            if hidden != 0 {
                return true.into();
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            // A moldura desses aplicativos é de outro processo; o dono está dentro.
            let mut c = [0u16; 64];
            let n = GetClassNameW(h, &mut c) as usize;
            if wide(&c[..n]) == "ApplicationFrameWindow" {
                if let Ok(core) = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) {
                    GetWindowThreadProcessId(core, Some(&mut pid));
                }
            }
            let e = by.entry(pid).or_default();
            e.0.push(h.0 as isize);
            e.1 |= IsHungAppWindow(h).as_bool();
            true.into()
        }
    }
    let mut by = HashMap::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut by as *mut _ as isize));
    }
    by
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_os_motores_da_placa() {
        assert_eq!(engine("pid_1234_luid_0x0_0x1_phys_0_eng_3_engtype_3D"), Some((1234, "luid_0x0_0x1_phys_0_eng_3_engtype_3D")));
        assert_eq!(engine("outra coisa"), None);
        assert_eq!((bare("Nota.EXE").as_str(), bare("System").as_str(), bare("ção").as_str()), ("Nota", "System", "ção"));
    }
    /// Um núcleo ocupado por este teste aparece, e a soma bate com o computador todo.
    #[test]
    fn mede_este_processo() {
        let mut r = Reader::new();
        let t = Instant::now();
        r.read();
        println!("primeira em {:?}", t.elapsed());
        while r.known.values().any(|k| k.soon) {
            r.read();
        }
        println!("todos os nomes em {:?}", t.elapsed());
        r.read();
        let t = Instant::now();
        let mut x = 1u64;
        while t.elapsed() < Duration::from_millis(500) {
            x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
        }
        let t = Instant::now();
        let s = r.read();
        println!("leitura em {:?}, {} processos, total {:?}", t.elapsed(), s.all.len(), s.total);
        let me = s.all.iter().find(|p| p.pid == std::process::id()).unwrap();
        let core = 100.0 / r.cores;
        assert!(me.cpu > core * 0.6 && me.cpu < core * 3.5, "{} de {core}", me.cpu);
        assert_eq!(me.path.as_deref().map(|p| p.to_string_lossy().to_lowercase()), std::env::current_exe().ok().map(|p| p.to_string_lossy().to_lowercase()));
        assert!(me.mem > 1 << 20 && s.total.mem.0 < s.total.mem.1);
        let sum: f32 = s.all.iter().map(|p| p.cpu).sum();
        assert!((sum - s.total.cpu).abs() < 12.0, "{sum} e {}", s.total.cpu);
        assert!(s.all.iter().any(|p| p.exe.eq_ignore_ascii_case("svchost.exe") && !p.services.is_empty()));
    }
}
