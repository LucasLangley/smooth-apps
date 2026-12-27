//! Junta os processos de um mesmo programa, põe em ordem e filtra.
use smooth_base::tr;
use crate::read::Proc;
use smooth_base::files::plain;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Name,
    Cpu,
    Mem,
    Gpu,
    Io,
}
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub key: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub kids: Vec<Proc>,
    pub cpu: f32,
    pub mem: u64,
    pub gpu: f32,
    pub io: f32,
    pub window: bool,
    pub hung: bool,
}

/// Sem estes o Windows para, reinicia ou sai da conta.
pub fn vital(p: &Proc) -> bool {
    const ALL: [&str; 13] = ["system", "registry", "secure system", "memory compression", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe", "dwm.exe", "fontdrvhost.exe"];
    // Um programa qualquer pode ter o mesmo nome; o do Windows está na pasta dele, ou não tem arquivo.
    let ours = p.path.as_ref().is_none_or(|p| plain(&p.to_string_lossy()).contains("\\windows\\system32\\"));
    p.pid <= 4 || ours && ALL.contains(&p.exe.to_lowercase().as_str())
}

/// Um programa por arquivo: as dezenas de processos de um navegador viram uma linha.
pub fn group(all: Vec<Proc>) -> Vec<Group> {
    let mut by: BTreeMap<String, Group> = BTreeMap::new();
    for p in all {
        let key = p.path.as_ref().map_or_else(|| p.exe.to_lowercase(), |x| x.to_string_lossy().to_lowercase());
        let g = by.entry(key).or_insert_with_key(|k| Group { key: k.clone(), name: p.name.clone(), path: p.path.clone(), ..Default::default() });
        g.cpu += p.cpu;
        g.mem += p.mem;
        g.gpu += p.gpu;
        g.io += p.io;
        g.window |= !p.windows.is_empty();
        g.hung |= p.hung;
        g.kids.push(p);
    }
    by.into_values()
        .map(|mut g| {
            g.cpu = g.cpu.min(100.0);
            g.gpu = g.gpu.min(100.0);
            g
        })
        .collect()
}

/// Do maior para o menor; o nome é de A a Z. O que aparece igual na tela não troca de lugar.
pub fn compare(by: By, a: (&str, f32, u64, f32, f32), b: (&str, f32, u64, f32, f32)) -> Ordering {
    let tenth = |v: f32| (v * 10.0).round() as i64;
    let name = || plain(a.0).cmp(&plain(b.0));
    let mem = b.2.cmp(&a.2);
    match by {
        By::Name => name(),
        By::Cpu => tenth(b.1).cmp(&tenth(a.1)).then(mem),
        By::Mem => mem,
        By::Gpu => tenth(b.3).cmp(&tenth(a.3)).then(mem),
        By::Io => ((b.4 / 102_400.0) as i64).cmp(&((a.4 / 102_400.0) as i64)).then(mem),
    }
    .then_with(name)
}

/// O que a busca acha: `None` se nada; senão, se foi o programa todo ou só alguns processos dele.
pub fn matches(g: &Group, q: &str) -> Option<Vec<usize>> {
    if q.is_empty() || plain(&g.name).contains(q) || g.kids.first().is_some_and(|k| plain(&k.exe).contains(q)) {
        return Some((0..g.kids.len()).collect());
    }
    let v: Vec<usize> = (0..g.kids.len()).filter(|i| plain(&g.kids[*i].services).contains(q) || g.kids[*i].pid.to_string() == q).collect();
    (!v.is_empty()).then_some(v)
}

pub fn percent(v: f32) -> String {
    match v {
        v if v < 0.05 => "0%".into(),
        v if v < 9.95 => format!("{v:.1}%").replace('.', smooth_base::lang::comma()),
        v => format!("{v:.0}%"),
    }
}
pub fn rate(v: f32) -> String {
    if v < 100.0 { "0".into() } else { format!("{}/s", smooth_base::files::size(v as u64)) }
}
pub fn since(s: u64) -> String {
    let (d, h, m) = (s / 86_400, s / 3600 % 24, s / 60 % 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        (1, _) => tr!("1 dia e {} h", h),
        _ => tr!("{} dias e {} h", d, h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(pid: u32, exe: &str, path: Option<&str>, cpu: f32, mem: u64) -> Proc {
        Proc { pid, exe: exe.into(), name: exe.into(), path: path.map(Into::into), cpu, mem, ..Default::default() }
    }
    #[test]
    fn junta_por_arquivo() {
        let mut a = p(10, "nav.exe", Some("C:\\A\\nav.exe"), 2.0, 5);
        a.windows = vec![1];
        let g = group(vec![a, p(11, "nav.exe", Some("c:\\a\\NAV.exe"), 3.0, 7), p(12, "nav.exe", Some("C:\\B\\nav.exe"), 1.0, 1)]);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].kids.len(), g[0].cpu, g[0].mem, g[0].window), (2, 5.0, 12, true));
        assert!(!g[1].window);
    }
    #[test]
    fn os_do_windows_sao_protegidos() {
        assert!(vital(&p(4, "System", None, 0.0, 0)));
        assert!(vital(&p(900, "csrss.exe", Some("C:\\Windows\\System32\\csrss.exe"), 0.0, 0)));
        assert!(vital(&p(900, "LSASS.exe", None, 0.0, 0)));
        // O mesmo nome fora da pasta do Windows é um programa comum, talvez até um disfarçado.
        assert!(!vital(&p(900, "csrss.exe", Some("C:\\Users\\x\\csrss.exe"), 0.0, 0)));
        assert!(!vital(&p(900, "notepad.exe", Some("C:\\Windows\\System32\\notepad.exe"), 0.0, 0)));
    }
    #[test]
    fn ordem_e_textos() {
        let a = ("b", 1.04, 5, 0.0, 0.0);
        let b = ("a", 1.01, 9, 0.0, 0.0);
        // Os dois aparecem como 1,0%: vale a memória.
        assert_eq!(compare(By::Cpu, a, b), Ordering::Greater);
        assert_eq!(compare(By::Name, a, b), Ordering::Greater);
        assert_eq!((percent(0.0), percent(1.44), percent(37.6)), ("0%".into(), "1,4%".into(), "38%".into()));
        assert_eq!((since(300), since(5000), since(90_000), since(200_000)), ("5 min".into(), "1 h 23 min".into(), "1 dia e 1 h".into(), "2 dias e 7 h".into()));
    }
    #[test]
    fn busca_por_servico_e_numero() {
        let mut a = p(10, "svchost.exe", None, 0.0, 0);
        a.services = "Áudio do Windows".into();
        let mut g = group(vec![a, p(11, "svchost.exe", None, 0.0, 0)]).remove(0);
        g.name = "Serviços do Windows".into();
        assert_eq!(matches(&g, "audio"), Some(vec![0]));
        assert_eq!(matches(&g, "11"), Some(vec![1]));
        assert_eq!(matches(&g, "servicos"), Some(vec![0, 1]));
        assert_eq!(matches(&g, "nada"), None);
    }
}
