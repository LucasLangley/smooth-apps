//! A saúde do computador nos últimos trinta dias: o que parou de funcionar, o que travou, e o que mudou por perto.
use crate::events::{pairs, walk};
use crate::table::{Dot, Line};
use smooth_base::files::when;
use smooth_base::tr;
use std::collections::HashMap;
use windows::core::Result;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

pub const DAYS: usize = 30;
pub const DAY: u64 = 864_000_000_000;

pub fn now() -> u64 {
    crate::util::join(unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() })
}
/// Este instante pelo relógio daqui.
pub fn local(t: u64) -> u64 {
    unsafe {
        let (mut u, mut l, mut f) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 });
        let ok = FileTimeToSystemTime(&f, &mut u).is_ok() && SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_ok() && SystemTimeToFileTime(&l, &mut f).is_ok();
        if ok { crate::util::join(f) } else { t }
    }
}
/// O dia deste instante pelo relógio daqui, contado desde 1601.
pub fn day(t: u64) -> u64 {
    local(t) / DAY
}
/// "sex, 25/12". O dia 0 foi uma segunda-feira.
pub fn name(day: u64) -> String {
    let mut s = SYSTEMTIME::default();
    let t = day * DAY;
    let _ = unsafe { FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut s) };
    let w = [tr!("seg"), tr!("ter"), tr!("qua"), tr!("qui"), tr!("sex"), tr!("sáb"), tr!("dom")][(day % 7) as usize];
    format!("{w}, {}", tr!("{}/{}", format_args!("{:02}", s.wDay), format_args!("{:02}", s.wMonth)))
}

/// O que um registro do diário conta, antes de virar linha.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub t: u64,
    pub dot: Dot,
    pub what: String,
    pub who: String,
    pub why: String,
    pub file: String,
    pub more: Vec<(&'static str, String)>,
    sort: Sort,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    /// Um programa que parou: conta-se quantas vezes.
    Fell,
    /// O Windows não foi desligado direito, e o que se sabe disso: o mesmo tombo aparece em até três registros.
    Down(u8),
    Other,
}
/// Quem escreve no diário, e quais registros interessam.
const FROM: [(&str, &str, &[u32]); 11] = [
    ("Application", "Application Error", &[1000]),
    ("Application", "Application Hang", &[1002]),
    ("Application", "MsiInstaller", &[1033, 1034, 1036]),
    ("System", "Microsoft-Windows-Kernel-Power", &[41]),
    ("System", "Microsoft-Windows-WER-SystemErrorReporting", &[1001]),
    ("System", "EventLog", &[6008]),
    ("System", "Microsoft-Windows-WindowsUpdateClient", &[19, 20]),
    ("System", "Microsoft-Windows-WHEA-Logger", &[1, 18, 19, 20, 46, 47]),
    ("System", "Service Control Manager", &[7031, 7034]),
    ("System", "Display", &[4101]),
    ("System", "disk", &[7, 11, 51, 153]),
];

fn code(s: &str) -> Option<u32> {
    let s = s.trim();
    let s = s.strip_prefix("0x").or(s.strip_prefix("0X")).unwrap_or(s);
    u32::from_str_radix(s, 16).ok()
}
/// Por que o programa caiu, para quem não lê código de erro.
fn fell(c: u32) -> &'static str {
    match c {
        0xc000_0005 => tr!("Mexeu numa parte da memória que não era dele. É um defeito do programa, ou de um complemento dentro dele."),
        0xc000_0409 | 0xc000_0374 => tr!("Estragou a própria memória e foi fechado por segurança. É um defeito do programa."),
        0xc000_00fd => tr!("Entrou numa conta que não acabava e a memória dele encheu."),
        0xc000_0135 | 0xc000_0139 | 0xc000_007b => tr!("Falta uma peça dele, ou ela é de outra versão. Instalar o programa de novo costuma resolver."),
        0xc000_0006 => tr!("Um arquivo dele não pôde ser lido. Veja se o disco ou a rede estão bem."),
        0xc000_0017 | 0xc000_012d => tr!("Faltou memória no computador."),
        0xe043_4352 | 0xc000_027b | 0xe06d_7363 => tr!("Deu com um erro que ele não esperava, e desistiu."),
        0x8000_0003 => tr!("Achou algo errado em si mesmo e parou de propósito."),
        _ => "",
    }
}
/// O que costuma estar por trás de cada tela azul.
fn blue(c: u32) -> &'static str {
    match c {
        0x0a | 0xd1 | 0x3b | 0x7e | 0x50 | 0x1e | 0xc2 | 0x139 | 0xc4 | 0x18b => tr!("Costuma ser um driver com defeito. Atualize os drivers, a começar pelos que foram instalados há pouco."),
        0x1a | 0x4e | 0x12b => tr!("Costuma ser a memória. Vale rodar o teste de memória do Windows."),
        0x116 | 0x117 | 0x119 | 0x10e | 0x113 => tr!("Costuma ser a placa de vídeo ou o driver dela."),
        0x124 | 0x101 | 0x9c => tr!("Costuma ser uma peça: processador, memória, fonte ou calor demais."),
        0x9f | 0xa0 => tr!("Um aparelho não aceitou dormir ou acordar. Costuma ser o driver dele."),
        0x133 => tr!("Um driver demorou demais. Costuma ser o do disco ou o da rede."),
        0x7a | 0x77 | 0x7b | 0x24 | 0x154 | 0xf4 => tr!("Costuma ser o disco. Guarde uma cópia dos seus arquivos e confira o disco."),
        0xef => tr!("Uma parte do Windows parou. Confira os arquivos do Windows e o disco."),
        _ => "",
    }
}
/// Os nomes da loja vêm com o código dela na frente: "9WZDNCRFJ3PZ-Empresa.Programa".
fn title(s: &str) -> &str {
    match s.split_once('-') {
        Some((a, b)) if a.len() == 12 && a.starts_with('9') && a.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) => b,
        _ => s,
    }
}
pub fn read(from: &str, id: u32, t: u64, v: &[(String, String)]) -> Option<Fact> {
    // Por nome quando o registro tem, e pela ordem nos antigos, que não têm.
    let get = |name: &str, i: usize| v.iter().find(|x| x.0 == name && !name.is_empty()).or_else(|| v.get(i).filter(|x| x.0.is_empty())).map(|x| x.1.trim().to_string()).unwrap_or_default();
    let mut f = Fact { t, dot: Dot::Bad, what: String::new(), who: "Windows".into(), why: String::new(), file: String::new(), more: vec![], sort: Sort::Other };
    let hex = |c: u32| format!("0x{c:08X}");
    match (from, id) {
        ("Application Error", _) => {
            f.who = get("AppName", 0);
            f.what = tr!("{} parou de funcionar", f.who);
            let c = code(&get("ExceptionCode", 6)).unwrap_or(0);
            f.why = fell(c).into();
            f.file = get("AppPath", 10);
            let part = get("ModuleName", 3);
            f.more = vec![(tr!("Versão"), get("AppVersion", 1)), (tr!("Onde parou"), if part.eq_ignore_ascii_case("unknown") { String::new() } else { part }), (tr!("Código"), if c == 0 { String::new() } else { hex(c) })];
            f.sort = Sort::Fell;
        }
        ("Application Hang", _) => {
            f.who = get("Program", 0);
            f.what = tr!("{} parou de responder", f.who);
            f.why = tr!("Ficou sem responder ao Windows e foi fechado.").into();
            f.file = get("ExePath", 5);
            f.more = vec![(tr!("Versão"), get("Version", 1))];
            f.sort = Sort::Fell;
        }
        ("MsiInstaller", _) => {
            f.who = get("", 0);
            let ok = matches!(get("", 3).as_str(), "0" | "1641" | "3010");
            f.dot = if ok { Dot::Good } else { Dot::Bad };
            f.what = match (id, ok) {
                (1034, true) => tr!("{} foi desinstalado", f.who),
                (1034, false) => tr!("{} não foi desinstalado", f.who),
                (1036, true) => tr!("{} foi atualizado", f.who),
                (1036, false) => tr!("{} não foi atualizado", f.who),
                (_, true) => tr!("{} foi instalado", f.who),
                _ => tr!("{} não foi instalado", f.who),
            };
            f.more = vec![(tr!("Versão"), get("", 1)), (tr!("Fabricante"), get("", 4)), (tr!("Código"), if ok { String::new() } else { get("", 3) })];
        }
        ("Microsoft-Windows-Kernel-Power", _) => {
            // Este código vem em decimal.
            let c: u32 = get("BugcheckCode", 0).parse().unwrap_or(0);
            let held = !matches!(get("PowerButtonTimestamp", 6).as_str(), "" | "0") || get("LongPowerButtonPressDetected", 99) == "true";
            f.sort = Sort::Down(if c > 0 || held { 1 } else { 0 });
            if c > 0 {
                f.what = tr!("O Windows parou com tela azul").into();
                f.why = blue(c).into();
                f.more = vec![(tr!("Código"), hex(c))];
            } else {
                f.what = tr!("O computador desligou de repente").into();
                f.why = if held { tr!("O botão de ligar foi segurado até desligar.") } else { tr!("Faltou energia, ou ele travou de vez e foi desligado.") }.into();
            }
        }
        ("Microsoft-Windows-WER-SystemErrorReporting", _) => {
            let all = get("param1", 0);
            let c = code(all.split([' ', '(']).next().unwrap_or_default()).unwrap_or(0);
            f.sort = Sort::Down(2);
            f.what = tr!("O Windows parou com tela azul").into();
            f.why = blue(c).into();
            f.more = vec![(tr!("Código"), if c == 0 { String::new() } else { hex(c) }), (tr!("Relatório"), get("param2", 1))];
        }
        ("EventLog", _) => {
            f.sort = Sort::Down(0);
            f.what = tr!("O computador desligou de repente").into();
            f.why = tr!("Faltou energia, ou ele travou de vez e foi desligado.").into();
        }
        ("Microsoft-Windows-WindowsUpdateClient", _) => {
            let (ok, all) = (id == 19, if id == 19 { get("updateTitle", 0) } else { get("updateTitle", 1) });
            // As vacinas do antivírus chegam várias vezes por dia, e só interessam quando falham.
            if ok && all.contains("KB2267602") {
                return None;
            }
            f.dot = if ok { Dot::Good } else { Dot::Warn };
            f.who = title(&all).into();
            f.what = if ok { tr!("Atualização instalada: {}", f.who) } else { tr!("Atualização falhou: {}", f.who) };
            if !ok {
                f.more = vec![(tr!("Código"), get("errorCode", 0))];
                f.why = code(&get("errorCode", 0)).map(|c| windows::core::HRESULT(c as i32).message()).unwrap_or_default();
            }
        }
        ("Microsoft-Windows-WHEA-Logger", _) => {
            // O que a própria peça consertou é aviso; o resto derruba o computador.
            let fixed = matches!(id, 19 | 47);
            f.dot = if fixed { Dot::Warn } else { Dot::Bad };
            f.who = tr!("Peças do computador").into();
            f.what = if fixed { tr!("Uma peça errou e se consertou") } else { tr!("Uma peça do computador falhou") }.into();
            f.why = tr!("Costuma ser memória, processador ou calor demais. Uma vez só não preocupa; se repetir, vale olhar.").into();
        }
        ("Service Control Manager", _) => {
            f.who = get("param1", 0);
            f.dot = Dot::Warn;
            f.what = tr!("O serviço {} parou sozinho", f.who);
            f.sort = Sort::Fell;
        }
        ("Display", _) => {
            f.who = tr!("Vídeo").into();
            f.dot = Dot::Warn;
            f.what = tr!("O vídeo travou e voltou").into();
            f.why = tr!("O driver da placa de vídeo parou por um instante e o Windows o reiniciou.").into();
            f.more = vec![(tr!("Driver"), get("", 0))];
        }
        ("disk", _) => {
            f.who = tr!("Disco").into();
            f.dot = if id == 7 { Dot::Bad } else { Dot::Warn };
            f.what = if id == 7 { tr!("Uma parte do disco não pôde ser lida") } else { tr!("O disco demorou ou falhou ao responder") }.into();
            f.why = tr!("Guarde uma cópia dos seus arquivos e veja a saúde do disco. Num pendrive, pode ser só ele ter saído do lugar.").into();
            f.more = vec![(tr!("Disco"), get("", 0))];
        }
        _ => return None,
    }
    // Sem o nome de quem foi, a linha não diz nada.
    (!f.who.is_empty()).then_some(f)
}
/// Os mais novos primeiro, sem repetir o mesmo tombo, com quantas vezes cada um caiu.
pub fn lines(mut v: Vec<Fact>) -> Vec<Line> {
    v.sort_by_key(|f| std::cmp::Reverse(f.t));
    let downs: Vec<(u64, u8, usize)> = v.iter().enumerate().filter_map(|(i, f)| if let Sort::Down(n) = f.sort { Some((f.t, n, i)) } else { None }).collect();
    // Dos registros do mesmo religar fica o que sabe mais; empatados, o primeiro da lista.
    let lost: Vec<usize> = downs.iter().filter(|a| downs.iter().any(|b| b.2 != a.2 && a.0.abs_diff(b.0) < DAY / 144 && (b.1 > a.1 || b.1 == a.1 && b.2 < a.2))).map(|a| a.2).collect();
    let mut times: HashMap<String, usize> = HashMap::new();
    for f in v.iter().filter(|f| f.sort == Sort::Fell) {
        *times.entry(f.what.clone()).or_default() += 1;
    }
    let today = day(now());
    v.into_iter()
        .enumerate()
        .filter(|(i, _)| !lost.contains(i))
        .map(|(i, f)| {
            let d = day(f.t);
            let g = match today.saturating_sub(d) {
                0 => tr!("Hoje").to_string(),
                1 => tr!("Ontem").to_string(),
                _ => name(d),
            };
            let all = when(f.t);
            let clock = all.rsplit(' ').next().unwrap_or_default().to_string();
            let n = times.get(&f.what).copied().unwrap_or(0);
            let what = if n > 1 { tr!("{} vezes", n) } else { String::new() };
            let mut l = Line::new(format!("{}/{i}", f.t), vec![f.what, clock, f.who]).dot(f.dot).group(g).with(tr!("Quando"), all).with(tr!("Por quê"), f.why).with(tr!("Em 30 dias"), what);
            for (k, s) in f.more {
                l = l.with(k, s);
            }
            l = l.with(tr!("Programa"), f.file);
            l.nums = vec![0, f.t, 0];
            l
        })
        .collect()
}
/// Quantos problemas, avisos e mudanças teve cada um dos últimos dias; o de hoje é o último.
pub fn days(v: &[Line], today: u64) -> [[u32; 3]; DAYS] {
    let mut out = [[0; 3]; DAYS];
    for l in v {
        let back = today.saturating_sub(day(l.nums.get(1).copied().unwrap_or(0))) as usize;
        if back < DAYS {
            out[DAYS - 1 - back][match l.dot { Dot::Bad => 0, Dot::Warn => 1, _ => 2 }] += 1;
        }
    }
    out
}
pub fn load() -> Result<Vec<Line>> {
    let mut v = vec![];
    for (log, from, ids) in FROM {
        let ids = ids.iter().map(|i| format!("EventID={i}")).collect::<Vec<_>>().join(" or ");
        let q = format!("*[System[Provider[@Name='{from}'] and ({ids}) and TimeCreated[timediff(@SystemTime) <= {}]]]", DAYS as u64 * 86_400_000);
        walk(log, &q, 2000, |e| v.extend(read(from, e.id as u32, e.time, &pairs(&e.xml()))))?;
    }
    Ok(lines(v))
}
/// Desde quando os dois diários guardam: antes disso não se sabe, e não que nada aconteceu.
pub fn since() -> u64 {
    ["Application", "System"].iter().filter_map(|l| crate::events::oldest(l)).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &[(&str, &str)]) -> Vec<(String, String)> {
        s.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }
    #[test]
    fn programa_que_cai() {
        let new = v(&[("AppName", "exemplo.exe"), ("AppVersion", "1.2"), ("ModuleName", "peca.dll"), ("ExceptionCode", "c0000005"), ("AppPath", r"C:\Exemplo\exemplo.exe")]);
        let old = v(&[("", "exemplo.exe"), ("", "1.2"), ("", ""), ("", "peca.dll"), ("", ""), ("", ""), ("", "c0000005"), ("", ""), ("", ""), ("", ""), ("", r"C:\Exemplo\exemplo.exe")]);
        let a = read("Application Error", 1000, 5, &new).unwrap();
        assert_eq!(Some(&a), read("Application Error", 1000, 5, &old).as_ref());
        assert_eq!((a.dot, a.file.as_str(), a.why.is_empty()), (Dot::Bad, r"C:\Exemplo\exemplo.exe", false));
        assert_eq!(a.more[2].1, "0xC0000005");
        assert_eq!(read("Application Error", 1000, 5, &[]), None);
        let v = lines(vec![a.clone(), a.clone(), Fact { t: 9, ..a }]);
        assert!(v.len() == 3 && v[0].nums[1] == 9 && v.iter().all(|l| l.more.iter().any(|m| m.1.contains('3'))));
    }
    #[test]
    fn o_mesmo_tombo_conta_uma_vez() {
        let t = now();
        let k = |c: &str, t| read("Microsoft-Windows-Kernel-Power", 41, t, &v(&[("BugcheckCode", c)])).unwrap();
        let old = |t| read("EventLog", 6008, t, &[]).unwrap();
        let blue = |t| read("Microsoft-Windows-WER-SystemErrorReporting", 1001, t, &v(&[("param1", "0x000000d1 (0x0, 0x2)"), ("param2", "C:\\x.dmp")])).unwrap();
        let s = 10_000_000;
        assert_eq!(k("209", t).more[0].1, blue(t).more[0].1);
        let l = lines(vec![k("209", t), old(t + s), blue(t + 40 * s)]);
        assert!(l.len() == 1 && l[0].more.iter().any(|m| m.1.contains("x.dmp")));
        // Só faltou energia, e dois registros dizem isso.
        assert_eq!(lines(vec![k("0", t), old(t + s)]).len(), 1);
        assert_eq!(lines(vec![k("0", t), k("0", t - DAY)]).len(), 2);
    }
    #[test]
    fn atualizacoes_e_instalacoes() {
        let u = |id, s: &str| read("Microsoft-Windows-WindowsUpdateClient", id, 1, &v(&[("errorCode", "0x80070002"), ("updateTitle", s)]));
        assert_eq!(u(19, "Definições (KB2267602)"), None);
        assert_eq!(u(20, "Definições (KB2267602)").unwrap().dot, Dot::Warn);
        assert_eq!(u(19, "9WZDNCRFJ3PZ-Empresa.Programa").unwrap().who, "Empresa.Programa");
        assert_eq!(title("2026-12 Atualização"), "2026-12 Atualização");
        let m = |id, c: &str| read("MsiInstaller", id, 1, &v(&[("", "Exemplo"), ("", "2.0"), ("", "1046"), ("", c), ("", "Contoso")])).unwrap().dot;
        assert_eq!([m(1033, "0"), m(1033, "1603"), m(1034, "3010")], [Dot::Good, Dot::Bad, Dot::Good]);
    }
    #[test]
    fn dias() {
        let t = now();
        let l = |t, dot| Line { nums: vec![0, t], dot, ..Default::default() };
        let d = days(&[l(t, Dot::Bad), l(t, Dot::Good), l(t - 2 * DAY, Dot::Warn), l(t - 90 * DAY, Dot::Bad)], day(t));
        assert_eq!((d[DAYS - 1], d[DAYS - 3], d[0]), ([1, 0, 1], [0, 1, 0], [0; 3]));
        // 1/1/1601 foi uma segunda-feira, e 26/12/2025, uma sexta.
        assert_eq!(name(0), format!("{}, {}", tr!("seg"), tr!("{}/{}", "01", "01")));
        assert_eq!(name(155_222), format!("{}, {}", tr!("sex"), tr!("{}/{}", "26", "12")));
    }
    #[test]
    #[ignore = "lê o diário deste computador e só diz quantos vieram"]
    fn le_o_diario() {
        let t = std::time::Instant::now();
        let v = load().unwrap();
        let n = |d| v.iter().filter(|l| l.dot == d).count();
        println!("{} linhas ({} problemas, {} avisos, {} mudanças) em {:?}; o diário vai até {} dias atrás", v.len(), n(Dot::Bad), n(Dot::Warn), n(Dot::Good), t.elapsed(), (now() - since()) / DAY);
        for (_, from, _) in FROM {
            let mut n = 0;
            let (log, q) = FROM.iter().find(|f| f.1 == from).map(|f| (f.0, format!("*[System[Provider[@Name='{from}'] and ({})]]", f.2.iter().map(|i| format!("EventID={i}")).collect::<Vec<_>>().join(" or ")))).unwrap();
            walk(log, &q, 2000, |_| n += 1).unwrap();
            println!("  {from}: {n}");
        }
    }
}
