//! Mede o computador uma vez por segundo, fora da linha da janela: processador, memória, cada disco, cada rede, cada
//! placa de vídeo, e os contadores do Windows que a pessoa escolheu.
use smooth_base::files::size;
use smooth_base::{lang, tr};
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetTickCount64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
}
/// Uma parte do computador, como está agora.
#[derive(Clone, Debug)]
pub struct Dev {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// O modelo, quando se sabe.
    pub note: String,
    /// O que vai para o gráfico: uso em 0 a 100, ou o que entra e o que sai, em bytes por segundo.
    pub now: [f32; 2],
    /// Uma linha para o cartão.
    pub short: String,
    pub facts: Vec<(&'static str, String)>,
    /// Cada núcleo do processador, ou as partes da memória em bytes: em uso, modificada, em espera e livre.
    pub parts: Vec<f32>,
    /// A temperatura, em graus, quando a peça a conta.
    pub heat: Option<f32>,
}
impl Dev {
    /// Se tem duas linhas de bytes por segundo, em vez de uma de porcentagem.
    pub fn flow(&self) -> bool {
        matches!(self.kind, Kind::Disk | Kind::Net)
    }
}
#[derive(Default)]
pub struct Frame {
    pub devs: Vec<Dev>,
    /// Os contadores escolhidos, na ordem. `None`: sem valor agora.
    pub mine: Vec<Option<f64>>,
}
pub enum Order {
    /// Estes contadores, no lugar dos de antes.
    Watch(Vec<String>),
    Pause(bool),
}

/// Um número curto: quanto maior, menos casas.
pub fn num(v: f64) -> String {
    let a = v.abs();
    if a >= 1e6 {
        return if a >= 1e9 { tr!("{} bi", num(v / 1e9)) } else { tr!("{} mi", num(v / 1e6)) };
    }
    let n = if a >= 100.0 || v == v.trunc() { 0 } else if a >= 10.0 { 1 } else if a >= 0.1 { 2 } else { 4 };
    let s = format!("{v:.n$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let s = if s == "-0" { "0".into() } else { s };
    s.replace('.', lang::comma())
}
pub fn percent(v: f32) -> String {
    format!("{:.0}%", v.clamp(0.0, 100.0))
}
pub fn rate(v: f32) -> String {
    format!("{}/s", size(v.max(0.0) as u64))
}
/// Há quanto tempo está ligado.
pub fn since(s: u64) -> String {
    let (d, h, m) = (s / 86_400, s / 3600 % 24, s / 60 % 60);
    if d > 0 { tr!("{} d {} h", d, h) } else if h > 0 { tr!("{} h {} min", h, m) } else { tr!("{} min", m) }
}
/// Números de rede contam em mil, não em 1024.
fn link(bits: u64) -> String {
    match bits {
        0 | u64::MAX => "?".into(),
        b if b >= 1_000_000_000 => format!("{} Gb/s", num(b as f64 / 1e9)),
        b => format!("{} Mb/s", num(b as f64 / 1e6)),
    }
}

struct Query(PDH_HQUERY);
impl Query {
    fn new() -> Option<Query> {
        let mut q = PDH_HQUERY::default();
        (unsafe { PdhOpenQueryW(None, 0, &mut q) } == 0).then_some(Query(q))
    }
    /// Um contador que falte neste computador só fica em branco. Os nomes daqui são em inglês em qualquer Windows.
    fn add(&self, p: &str) -> PDH_HCOUNTER {
        let mut c = PDH_HCOUNTER::default();
        unsafe { PdhAddEnglishCounterW(self.0, &HSTRING::from(p), 0, &mut c) };
        c
    }
    /// Na língua do Windows, como na lista em que a pessoa escolhe.
    fn local(&self, p: &str) -> PDH_HCOUNTER {
        let mut c = PDH_HCOUNTER::default();
        unsafe { PdhAddCounterW(self.0, &HSTRING::from(p), 0, &mut c) };
        c
    }
    fn collect(&self) {
        unsafe { PdhCollectQueryData(self.0) };
    }
}
impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.0) };
    }
}
/// Um programa em quatro núcleos usa 400%: sem isto o Windows para em 100. (`PDH_FMT_NOCAP100`)
const NOCAP: u32 = 0x8000;
fn one(c: PDH_HCOUNTER) -> Option<f64> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    let ok = !c.is_invalid() && unsafe { PdhGetFormattedCounterValue(c, PDH_FMT(PDH_FMT_DOUBLE.0 | NOCAP), None, &mut v) } == 0 && v.CStatus <= 1;
    ok.then(|| unsafe { v.Anonymous.doubleValue }).filter(|v| v.is_finite())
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

struct Counters {
    q: Query,
    cores: PDH_HCOUNTER,
    kernel: PDH_HCOUNTER,
    speed: PDH_HCOUNTER,
    queue: PDH_HCOUNTER,
    switches: PDH_HCOUNTER,
    interrupts: PDH_HCOUNTER,
    pages: PDH_HCOUNTER,
    modified: PDH_HCOUNTER,
    free: PDH_HCOUNTER,
    file: PDH_HCOUNTER,
    /// Parado, leu, gravou, tempo de cada pedido, fila, pedidos.
    disk: [PDH_HCOUNTER; 6],
    engine: PDH_HCOUNTER,
    video: PDH_HCOUNTER,
    shared: PDH_HCOUNTER,
}
impl Counters {
    fn new() -> Option<Counters> {
        let q = Query::new()?;
        let d = |s: &str| q.add(&format!("\\PhysicalDisk(*)\\{s}"));
        let c = Counters {
            cores: q.add("\\Processor Information(*)\\% Processor Time"),
            kernel: q.add("\\Processor Information(_Total)\\% Privileged Time"),
            speed: q.add("\\Processor Information(_Total)\\% Processor Performance"),
            queue: q.add("\\System\\Processor Queue Length"),
            switches: q.add("\\System\\Context Switches/sec"),
            interrupts: q.add("\\Processor Information(_Total)\\Interrupts/sec"),
            pages: q.add("\\Memory\\Pages Input/sec"),
            modified: q.add("\\Memory\\Modified Page List Bytes"),
            free: q.add("\\Memory\\Free & Zero Page List Bytes"),
            file: q.add("\\Paging File(_Total)\\% Usage"),
            disk: [d("% Idle Time"), d("Disk Read Bytes/sec"), d("Disk Write Bytes/sec"), d("Avg. Disk sec/Transfer"), d("Current Disk Queue Length"), d("Disk Transfers/sec")],
            engine: q.add("\\GPU Engine(*)\\Utilization Percentage"),
            video: q.add("\\GPU Adapter Memory(*)\\Dedicated Usage"),
            shared: q.add("\\GPU Adapter Memory(*)\\Shared Usage"),
            q,
        };
        c.q.collect();
        Some(c)
    }
}
/// `0,3`: o processador e o núcleo. Os totais não têm número.
fn core(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(',')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}
/// A placa e o motor de `pid_1_luid_0x00000000_0x0000C9F1_phys_0_eng_3_engtype_3D`, e o que ele faz.
fn engine(s: &str) -> Option<(u64, u32, &str)> {
    let r = s.split_once("luid_")?.1;
    let id = luid(r)?;
    let r = r.split_once("_eng_")?.1;
    let (n, what) = r.split_once("_engtype_").unwrap_or((r, ""));
    Some((id, n.parse().ok()?, what))
}
fn luid(s: &str) -> Option<u64> {
    let mut p = s.trim_start_matches("luid_").split('_');
    let mut hex = || u64::from_str_radix(p.next()?.strip_prefix("0x")?, 16).ok();
    Some(hex()? << 32 | hex()?)
}
struct Card {
    id: u64,
    name: String,
    video: u64,
    shared: u64,
}
fn cards() -> Vec<Card> {
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return vec![] };
        let mut v: Vec<Card> = vec![];
        for d in (0..).map_while(|i| f.EnumAdapters1(i).ok()).filter_map(|a| a.GetDesc1().ok()) {
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let id = (d.AdapterLuid.HighPart as u32 as u64) << 32 | d.AdapterLuid.LowPart as u64;
            if v.iter().all(|c| c.id != id) {
                v.push(Card { id, name: wide(&d.Description), video: d.DedicatedVideoMemory as u64, shared: d.SharedSystemMemory as u64 });
            }
        }
        v
    }
}
/// A temperatura da placa, em graus, e as voltas da ventoinha: o que o programa da placa conta ao
/// Windows, sem precisar de permissão. As que não contam dizem zero.
fn warmth(id: u64) -> Option<(f32, u32)> {
    use windows::Wdk::Graphics::Direct3D::*;
    unsafe {
        let mut o = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: windows::Win32::Foundation::LUID { LowPart: id as u32, HighPart: (id >> 32) as i32 }, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut o).is_err() {
            return None;
        }
        let mut d = D3DKMT_ADAPTER_PERFDATA::default();
        let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: o.hAdapter, Type: KMTQAITYPE_ADAPTERPERFDATA, pPrivateDriverData: &mut d as *mut _ as _, PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32 };
        let ok = D3DKMTQueryAdapterInfo(&mut q).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: o.hAdapter });
        // Em décimos de grau.
        ok.then_some((d.Temperature as f32 / 10.0, d.FanRPM))
    }
}
fn wide(p: &[u16]) -> String {
    String::from_utf16_lossy(&p[..p.iter().position(|c| *c == 0).unwrap_or(p.len())]).trim().into()
}
fn chip() -> (String, u32) {
    const KEY: PCWSTR = w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    let (mut b, mut n, mut mhz, mut m) = ([0u16; 256], 512u32, 0u32, 4u32);
    unsafe {
        let _ = RegGetValueW(HKEY_LOCAL_MACHINE, KEY, w!("ProcessorNameString"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n));
        let _ = RegGetValueW(HKEY_LOCAL_MACHINE, KEY, w!("~MHz"), RRF_RT_REG_DWORD, None, Some(&mut mhz as *mut _ as _), Some(&mut m));
    }
    (wide(&b).split_whitespace().collect::<Vec<_>>().join(" "), mhz)
}
struct Wire {
    id: u64,
    name: String,
    note: String,
    speed: u64,
    bytes: (u64, u64),
    bad: u64,
}
/// As placas de rede de verdade que estão ligadas.
fn wires() -> Vec<Wire> {
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() {
            return vec![];
        }
        let all = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        const HARDWARE: u8 = 1;
        let v = all
            .iter()
            .filter(|i| i.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0 && i.OperStatus == IfOperStatusUp)
            .map(|i| Wire { id: i.InterfaceLuid.Value, name: wide(&i.Alias), note: wide(&i.Description), speed: i.ReceiveLinkSpeed, bytes: (i.InOctets, i.OutOctets), bad: i.InErrors + i.OutErrors })
            .collect();
        FreeMibTable(t as _);
        v
    }
}

pub struct Meter {
    c: Option<Counters>,
    chip: (String, u32),
    cards: Vec<Card>,
    net: HashMap<u64, (u64, u64)>,
    at: Instant,
    mine: Option<(Query, Vec<PDH_HCOUNTER>)>,
}
impl Meter {
    pub fn new() -> Meter {
        let net = wires().into_iter().map(|w| (w.id, w.bytes)).collect();
        Meter { c: Counters::new(), chip: chip(), cards: cards(), net, at: Instant::now(), mine: None }
    }
    pub fn watch(&mut self, v: &[String]) {
        self.mine = Query::new().filter(|_| !v.is_empty()).map(|q| {
            let c = v.iter().map(|p| q.local(p)).collect();
            q.collect();
            (q, c)
        });
    }
    pub fn read(&mut self) -> Frame {
        let mut f = Frame::default();
        if let Some(c) = &self.c {
            c.q.collect();
        }
        let mut info = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
        let known = unsafe { GetPerformanceInfo(&mut info, info.cb) }.is_ok();
        if let Some(c) = &self.c {
            f.devs.push(self.cpu(c, &info));
            if known {
                f.devs.push(memory(c, &info));
            }
            f.devs.extend(disks(c));
        }
        let gone = self.at.elapsed().as_secs_f32().max(0.05);
        self.at = Instant::now();
        for w in wires() {
            let was = self.net.insert(w.id, w.bytes).unwrap_or(w.bytes);
            let per = |a: u64, b: u64| a.saturating_sub(b) as f32 / gone;
            let now = [per(w.bytes.0, was.0), per(w.bytes.1, was.1)];
            let facts = vec![(tr!("Baixando"), rate(now[0])), (tr!("Enviando"), rate(now[1])), (tr!("Velocidade da placa"), link(w.speed)), (tr!("Baixou desde que ligou"), size(w.bytes.0)), (tr!("Enviou desde que ligou"), size(w.bytes.1)), (tr!("Pacotes com erro"), w.bad.to_string())];
            f.devs.push(Dev { id: format!("net{}", w.id), kind: Kind::Net, name: w.name, note: w.note, now, short: format!("↓ {}   ↑ {}", rate(now[0]), rate(now[1])), facts, parts: vec![], heat: None });
        }
        if let Some(c) = &self.c {
            f.devs.extend(self.video(c));
        }
        if let Some((q, v)) = &self.mine {
            q.collect();
            f.mine = v.iter().map(|c| one(*c)).collect();
        }
        f
    }
    fn cpu(&self, c: &Counters, i: &PERFORMANCE_INFORMATION) -> Dev {
        let all = array(c.cores);
        let total = all.iter().find(|x| x.0 == "_Total").map_or(0.0, |x| x.1 as f32);
        let mut v: Vec<((u32, u32), f32)> = all.iter().filter_map(|x| Some((core(&x.0)?, x.1 as f32))).collect();
        v.sort_by_key(|x| x.0);
        let ghz = |m: f64| format!("{} GHz", num((m / 10.0).round() / 100.0));
        let mhz = self.chip.1 as f64;
        let mut facts = vec![(tr!("Uso"), percent(total))];
        if let Some(p) = one(c.speed).filter(|p| *p > 0.0) {
            facts.push((tr!("Velocidade agora"), ghz(mhz * p / 100.0)));
        }
        facts.push((tr!("Velocidade normal"), ghz(mhz)));
        facts.push((tr!("Núcleos lógicos"), v.len().to_string()));
        if let Some(p) = one(c.kernel) {
            facts.push((tr!("Usado pelo Windows"), percent(p as f32)));
        }
        facts.extend([(tr!("Processos"), i.ProcessCount.to_string()), (tr!("Linhas de trabalho"), i.ThreadCount.to_string()), (tr!("Identificadores"), i.HandleCount.to_string())]);
        for (name, x) in [(tr!("Esperando a vez"), c.queue), (tr!("Trocas por segundo"), c.switches), (tr!("Interrupções por segundo"), c.interrupts)] {
            if let Some(x) = one(x) {
                facts.push((name, num(x.round())));
            }
        }
        facts.push((tr!("Ligado há"), since(unsafe { GetTickCount64() } / 1000)));
        Dev { id: "cpu".into(), kind: Kind::Cpu, name: tr!("Processador").into(), note: self.chip.0.clone(), now: [total, 0.0], short: percent(total), facts, parts: v.into_iter().map(|x| x.1).collect(), heat: None }
    }
    fn video(&self, c: &Counters) -> Vec<Dev> {
        // Cada motor soma o que os programas usam dele; a placa está tão ocupada quanto o motor mais ocupado.
        let mut by: BTreeMap<(u64, u32), (String, f32)> = BTreeMap::new();
        for (s, x) in array(c.engine) {
            if let Some((id, n, what)) = engine(&s) {
                by.entry((id, n)).or_insert_with(|| (what.into(), 0.0)).1 += x as f32;
            }
        }
        let (own, shared) = (array(c.video), array(c.shared));
        let sum = |v: &[(String, f64)], id: u64| v.iter().filter(|x| luid(&x.0) == Some(id)).map(|x| x.1).sum::<f64>() as u64;
        self.cards
            .iter()
            .enumerate()
            .map(|(n, k)| {
                let mut kinds: BTreeMap<&str, f32> = BTreeMap::new();
                for (_, (what, x)) in by.iter().filter(|e| e.0 .0 == k.id) {
                    let m = kinds.entry(what).or_default();
                    *m = m.max(*x);
                }
                let busy = kinds.values().copied().fold(0.0, f32::max).min(100.0);
                let mut facts = vec![(tr!("Uso"), percent(busy))];
                if k.video > 0 {
                    facts.push((tr!("Memória da placa"), tr!("{} de {}", size(sum(&own, k.id)), size(k.video))));
                }
                facts.push((tr!("Memória do computador"), tr!("{} de {}", size(sum(&shared, k.id)), size(k.shared))));
                for (key, name) in [("3D", "3D"), ("Copy", tr!("Cópia")), ("VideoDecode", tr!("Abrir vídeo")), ("VideoEncode", tr!("Gravar vídeo")), ("Compute", tr!("Cálculo"))] {
                    // Uma placa tem "Compute_0", "Compute_1"…
                    let m = kinds.iter().filter(|e| e.0.starts_with(key)).map(|e| *e.1).fold(None, |a: Option<f32>, x| Some(a.unwrap_or(0.0).max(x)));
                    if let Some(x) = m {
                        facts.push((name, percent(x)));
                    }
                }
                let more = warmth(k.id);
                let heat = more.map(|m| m.0).filter(|t| *t > 0.0);
                if let Some(t) = heat {
                    facts.push((tr!("Temperatura"), format!("{t:.0} °C")));
                }
                if let Some(f) = more.map(|m| m.1).filter(|f| *f > 0) {
                    facts.push((tr!("Ventoinha"), format!("{f} rpm")));
                }
                // Com mais de uma, o número diz qual é.
                let name = if self.cards.len() > 1 { tr!("Placa de vídeo {}", n + 1) } else { tr!("Placa de vídeo").into() };
                Dev { id: format!("gpu{n}"), kind: Kind::Gpu, name, note: k.name.clone(), now: [busy, 0.0], short: percent(busy), facts, parts: vec![], heat }
            })
            .collect()
    }
}
fn memory(c: &Counters, i: &PERFORMANCE_INFORMATION) -> Dev {
    let b = |n: usize| (n * i.PageSize) as u64;
    let (total, can) = (b(i.PhysicalTotal), b(i.PhysicalAvailable));
    let (free, modified) = (one(c.free).unwrap_or(0.0) as u64, one(c.modified).unwrap_or(0.0) as u64);
    let used = total.saturating_sub(can + modified);
    let share = (total - can) as f32 / total.max(1) as f32 * 100.0;
    let mut facts = vec![
        (tr!("Em uso"), tr!("{} de {}", size(total - can), size(total))),
        (tr!("Disponível"), size(can)),
        (tr!("Em cache"), size(b(i.SystemCache))),
        (tr!("Prometida"), tr!("{} de {}", size(b(i.CommitTotal)), size(b(i.CommitLimit)))),
        (tr!("Do Windows, fixa"), size(b(i.KernelNonpaged))),
        (tr!("Do Windows, que sai"), size(b(i.KernelPaged))),
    ];
    if let Some(x) = one(c.pages) {
        facts.push((tr!("Idas ao disco por segundo"), num(x.round())));
    }
    if let Some(x) = one(c.file) {
        facts.push((tr!("Arquivo de paginação"), percent(x as f32)));
    }
    let parts = vec![used as f32, modified as f32, can.saturating_sub(free) as f32, free as f32];
    Dev { id: "mem".into(), kind: Kind::Mem, name: tr!("Memória").into(), note: size(total), now: [share, 0.0], short: tr!("{} de {}", size(total - can), size(total)), facts, parts, heat: None }
}
fn disks(c: &Counters) -> Vec<Dev> {
    let v: Vec<HashMap<String, f64>> = c.disk.iter().map(|c| array(*c).into_iter().collect()).collect();
    let mut names: Vec<&String> = v[0].keys().filter(|s| *s != "_Total").collect();
    let number = |s: &str| s.split(' ').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(u32::MAX);
    names.sort_by_key(|s| number(s));
    names
        .into_iter()
        .map(|s| {
            let at = |i: usize| v[i].get(s).copied().unwrap_or(0.0);
            let busy = (100.0 - at(0)).clamp(0.0, 100.0) as f32;
            let now = [at(1) as f32, at(2) as f32];
            let (n, letters) = s.split_once(' ').unwrap_or((s, ""));
            // O Windows as dá na ordem em que estão no disco.
            let mut letters: Vec<&str> = letters.split(' ').collect();
            letters.sort();
            let letters = letters.join(" ");
            let name = if letters.is_empty() { tr!("Disco {}", n) } else { tr!("Disco {} ({})", n, letters) };
            let facts = vec![(tr!("Ocupado"), percent(busy)), (tr!("Lendo"), rate(now[0])), (tr!("Gravando"), rate(now[1])), (tr!("Demora de cada pedido"), format!("{} ms", num((at(3) * 1e5).round() / 100.0))), (tr!("Pedidos por segundo"), num(at(5).round())), (tr!("Esperando a vez"), num(at(4)))];
            Dev { id: format!("disk{n}"), kind: Kind::Disk, name, note: String::new(), now, short: format!("{}   {}", percent(busy), rate(now[0] + now[1])), facts, parts: vec![], heat: None }
        })
        .collect()
}

/// Mede sem parar numa linha própria. Ela termina quando quem manda some.
pub fn start(ring: impl Fn() + Send + 'static) -> (Sender<Order>, Receiver<Frame>) {
    let (order, orders) = channel();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut m = Meter::new();
        let (mut hush, mut next) = (false, Instant::now() + Duration::from_millis(400));
        loop {
            let wait = if hush { Duration::from_secs(3600) } else { next.saturating_duration_since(Instant::now()) };
            match orders.recv_timeout(wait) {
                Ok(Order::Watch(v)) => m.watch(&v),
                Ok(Order::Pause(on)) => {
                    if hush && !on {
                        next = Instant::now();
                    }
                    hush = on;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) if hush => {}
                Err(RecvTimeoutError::Timeout) => {
                    if tx.send(m.read()).is_err() {
                        return;
                    }
                    ring();
                    // Se atrasou, não corre atrás do que passou.
                    next = (next + Duration::from_secs(1)).max(Instant::now() + Duration::from_millis(200));
                }
            }
        }
    });
    (order, rx)
}

fn split(b: &[u16]) -> Vec<String> {
    b.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}
/// Os assuntos que o Windows sabe contar, em ordem.
pub fn topics() -> Vec<String> {
    let mut n = 0u32;
    unsafe {
        PdhEnumObjectsW(None, None, None, &mut n, PERF_DETAIL_WIZARD, true);
        let mut b = vec![0u16; n as usize + 2];
        if PdhEnumObjectsW(None, None, Some(PWSTR(b.as_mut_ptr())), &mut n, PERF_DETAIL_WIZARD, false) != 0 {
            return vec![];
        }
        let mut v = split(&b);
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup();
        v
    }
}
/// De um assunto: o que dá para contar, e de quem (cada disco, cada programa…).
pub fn items(topic: &str) -> (Vec<String>, Vec<String>) {
    let t = HSTRING::from(topic);
    let (mut a, mut b) = (0u32, 0u32);
    unsafe {
        PdhEnumObjectItemsW(None, None, &t, None, &mut a, None, &mut b, PERF_DETAIL_WIZARD, 0);
        let (mut x, mut y) = (vec![0u16; a as usize + 2], vec![0u16; b as usize + 2]);
        let who = (b > 0).then_some(PWSTR(y.as_mut_ptr()));
        if PdhEnumObjectItemsW(None, None, &t, Some(PWSTR(x.as_mut_ptr())), &mut a, who, &mut b, PERF_DETAIL_WIZARD, 0) != 0 {
            return (vec![], vec![]);
        }
        let (mut what, mut who) = (split(&x), number(split(&y)));
        what.sort_by_key(|s| s.to_lowercase());
        what.dedup();
        who.sort_by_key(|s| (s != "_Total", s.to_lowercase()));
        (what, who)
    }
}
/// Dois programas com o mesmo nome: o Windows chama o segundo de `nome#1`, o terceiro de `nome#2`.
fn number(v: Vec<String>) -> Vec<String> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    v.into_iter()
        .map(|s| {
            let n = seen.entry(s.clone()).or_default();
            *n += 1;
            if *n == 1 { s } else { format!("{s}#{}", *n - 1) }
        })
        .collect()
}
pub fn path(topic: &str, who: Option<&str>, what: &str) -> String {
    match who {
        Some(w) => format!("\\{topic}({w})\\{what}"),
        None => format!("\\{topic}\\{what}"),
    }
}
/// De volta: o assunto, de quem, e o quê. O nome de quem pode ter parênteses.
pub fn parts(p: &str) -> Option<(&str, Option<&str>, &str)> {
    let p = p.strip_prefix('\\')?;
    if let Some((a, what)) = p.rsplit_once(")\\") {
        let (topic, who) = a.split_once('(')?;
        return Some((topic, Some(who), what));
    }
    let (topic, what) = p.split_once('\\')?;
    Some((topic, None, what))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros_curtos() {
        let c = lang::comma();
        let f = |a: f64| num(a);
        assert_eq!([f(0.0), f(7.0), f(1234.4), f(-0.0), f(3.14159), f(0.05)], ["0".into(), "7".into(), "1234".into(), "0".into(), format!("3{c}14"), format!("0{c}05")]);
        assert_eq!(f(2_500_000.0), tr!("{} mi", format!("2{c}5")));
        assert_eq!((percent(-3.0), percent(99.6)), ("0%".into(), "100%".into()));
        assert_eq!(since(3 * 86_400 + 7200), tr!("{} d {} h", 3, 2));
        assert_eq!((link(1_000_000_000), link(u64::MAX)), ("1 Gb/s".into(), "?".into()));
    }
    #[test]
    fn nomes_do_windows() {
        assert_eq!((core("0,11"), core("_Total"), core("0,_Total")), (Some((0, 11)), None, None));
        assert_eq!(engine("pid_12_luid_0x00000001_0x0000C9F1_phys_0_eng_3_engtype_3D"), Some((0x1_0000_c9f1, 3, "3D")));
        assert_eq!(engine("nada"), None);
        assert_eq!(luid("luid_0x00000001_0x0000C9F1_phys_0"), Some(0x1_0000_c9f1));
        for (t, w, c) in [("Disco", Some("0 C:"), "% ocioso"), ("Memória", None, "Bytes/s"), ("Rede", Some("Placa (2) x"), "Total")] {
            assert_eq!(parts(&path(t, w, c)), Some((t, w, c)));
        }
        assert_eq!(number(["a", "b", "a", "a"].map(String::from).to_vec()), ["a", "b", "a#1", "a#2"]);
    }
    /// Mede este computador e só diz se os números fazem sentido.
    #[test]
    #[ignore]
    fn mede_de_verdade() {
        let mut m = Meter::new();
        let all = topics();
        let mut mine = None;
        for t in &all {
            let (what, who) = items(t);
            if who.is_empty() && !what.is_empty() {
                mine = Some(path(t, None, &what[0]));
                break;
            }
        }
        m.watch(&mine.into_iter().collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(1100));
        let t = Instant::now();
        let f = m.read();
        println!("{} assuntos; uma leitura leva {:?}", all.len(), t.elapsed());
        for d in &f.devs {
            println!("{:?}: {} dados, {} partes, no lugar: {}", d.kind, d.facts.len(), d.parts.len(), d.now.iter().all(|v| v.is_finite() && *v >= 0.0));
        }
        let has = |k| f.devs.iter().any(|d| d.kind == k);
        assert!(has(Kind::Cpu) && has(Kind::Mem) && has(Kind::Disk) && all.len() > 20 && f.mine.len() == 1);
        assert!(f.devs[0].parts.len() == std::thread::available_parallelism().unwrap().get());
        let p = &f.devs[1].parts;
        assert!(p.iter().all(|v| *v >= 0.0) && p.iter().sum::<f32>() > 1e9);
    }
}
