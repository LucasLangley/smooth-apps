//! Quando o computador ligou, dormiu e desligou, por quê, e o que ainda pode acordá-lo.
use crate::events::{pairs, walk};
use crate::rely::{day, local, name, now, DAY, DAYS};
use crate::table::{Dot, Line};
use smooth_base::files::when;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::IO::DeviceIoControl;

const SECOND: u64 = 10_000_000;
const MINUTE: u64 = 60 * SECOND;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    On,
    Sleep,
    /// Guardou tudo no disco e desligou.
    Deep,
    Off,
    /// Parou sem ser desligado: ninguém sabe a hora certa, só a do último sinal.
    Lost,
}
/// Um pedaço da vida do computador, num estado só.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub from: u64,
    pub to: u64,
    pub state: State,
    /// Foi desligar para ligar de novo.
    again: bool,
    /// Ligou, ou acordou, sem ninguém pedir.
    alone: bool,
    /// Ligou a partir de um sono.
    woke: bool,
    why: String,
    more: Vec<(&'static str, String)>,
}
/// O que um registro do diário conta.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Boot,
    Stop,
    Asked { by: String, who: String, note: String },
    Again,
    Sleep { state: State, why: String },
    Wake { why: String, alone: bool },
}
const FROM: [(&str, &[u32]); 4] = [
    ("Microsoft-Windows-Kernel-General", &[12, 13]),
    ("Microsoft-Windows-Kernel-Power", &[42, 107, 109, 506, 507]),
    ("Microsoft-Windows-Power-Troubleshooter", &[1]),
    ("User32", &[1074]),
];

/// Os motivos de dormir, pela tabela do próprio Windows (`Pop:MapSleepReason`).
fn slept(n: u32) -> &'static str {
    match n {
        0 => tr!("Botão ou tampa"),
        1 => tr!("Esquentou demais"),
        2 | 10 | 13 | 14 => tr!("Bateria no fim"),
        4 | 5 | 15 => tr!("Alguém ou um programa pediu"),
        6 | 11 | 12 => tr!("Muito tempo dormindo"),
        7 => tr!("Ninguém estava usando"),
        _ => "",
    }
}
/// Entrar e sair da espera dos notebooks novos (`Pop:MapCsEnterExitReason`): só os que dizem algo.
fn modern(n: u32) -> &'static str {
    match n {
        1 => tr!("Botão de ligar"),
        2 => tr!("Alguém entrou pela rede"),
        4 | 31..=36 | 54 => tr!("Mexeram no teclado, no mouse ou na tela"),
        14 => tr!("Botão de dormir"),
        15 => tr!("Tampa"),
        12 | 21 => tr!("Ninguém estava usando"),
        16 | 55 => tr!("Bateria"),
        44 => tr!("Impressão digital"),
        _ => "",
    }
}
/// "C:\Windows\System32\shutdown.exe (PC-1)": só o nome do programa.
fn asker(s: &str) -> String {
    let s = s.trim();
    let s = match s.rfind(" (") {
        Some(i) if s.ends_with(')') => &s[..i],
        _ => s,
    };
    let s = crate::util::leaf(s);
    let low = s.to_lowercase();
    if ["mousocoreworker.exe", "usoclient.exe", "trustedinstaller.exe", "musnotification.exe", "musnotificationux.exe"].contains(&low.as_str()) { tr!("Atualização do Windows").into() } else { s.into() }
}
pub fn read(from: &str, id: u32, v: &[(String, String)]) -> Option<Step> {
    let get = |name: &str| v.iter().find(|x| x.0 == name).map(|x| x.1.trim()).unwrap_or_default();
    let num = |name: &str| get(name).parse::<u32>().unwrap_or(u32::MAX);
    Some(match (from, id) {
        (_, 12) => Step::Boot,
        (_, 13) => Step::Stop,
        // 5 é desligar para ligar de novo (`Pop:MapPowerAction`).
        (_, 109) if num("ShutdownActionType") == 5 => Step::Again,
        // O desligamento com início rápido é anotado como um sono que vai até o fim.
        (_, 42) => Step::Sleep { state: match num("TargetState") { 6 => State::Off, 5 => State::Deep, _ => State::Sleep }, why: slept(num("Reason")).into() },
        (_, 506) => Step::Sleep { state: State::Sleep, why: modern(num("Reason")).into() },
        (_, 507) => Step::Wake { why: modern(num("Reason")).into(), alone: false },
        (_, 107) => Step::Wake { why: String::new(), alone: false },
        ("User32", 1074) => Step::Asked { by: asker(get("param1")), who: get("param7").into(), note: get("param6").into() },
        // De onde veio o despertar (`pots:mapWakeSource`).
        ("Microsoft-Windows-Power-Troubleshooter", 1) => {
            let what = |a: &'static str, b: &str| if b.is_empty() { a.to_string() } else { format!("{a}: {b}") };
            let owner = get("WakeTimerContext");
            let owner = if owner.is_empty() { crate::util::leaf(get("WakeTimerOwner")) } else { owner };
            let (why, alone) = match num("WakeSourceType") {
                1 => (tr!("Botão de ligar").to_string(), false),
                2 => (tr!("Botão de dormir").into(), false),
                3 => (tr!("Só para guardar tudo no disco").into(), true),
                4 => (tr!("Percebeu alguém por perto").into(), false),
                5 => (what(tr!("Aparelho"), get("WakeSourceText")), false),
                6 | 8 => (what(tr!("Despertador"), owner), true),
                7 => (tr!("Despertador de um driver").into(), true),
                _ => (String::new(), false),
            };
            Step::Wake { why, alone }
        }
        _ => return None,
    })
}
/// Emenda os registros, do mais velho para o mais novo. `alive` diz qual foi o último sinal antes de uma hora.
pub fn spans(mut steps: Vec<(u64, Step)>, now: u64, alive: impl Fn(u64) -> u64) -> Vec<Span> {
    steps.sort_by_key(|s| s.0);
    let new = |from, state| Span { from, to: from, state, again: false, alone: false, woke: false, why: String::new(), more: vec![] };
    let mut out: Vec<Span> = vec![];
    let (mut asked, mut again): (Option<(u64, String, String, String)>, bool) = (None, false);
    for (t, s) in steps {
        let last = out.last().map(|s| s.state);
        // Fecha o pedaço de antes e começa outro.
        let mut next = |mut s: Span| {
            if let Some(l) = out.last_mut() {
                s.from = s.from.max(l.from);
                l.to = s.from;
            }
            out.push(s);
        };
        // Quem pediu, se foi agora há pouco: um pedido cancelado não conta para o próximo.
        let mut close = |mut s: Span| {
            s.again = std::mem::take(&mut again);
            if let Some((_, by, who, note)) = asked.take().filter(|a| t - a.0 < 15 * MINUTE) {
                s.why = by;
                s.more = vec![(tr!("Conta"), who), (tr!("Anotação"), note)];
            }
            s
        };
        match s {
            Step::Asked { by, who, note } => asked = Some((t, by, who, note)),
            Step::Again => again = true,
            Step::Stop if last != Some(State::Off) => next(close(new(t, State::Off))),
            Step::Stop => {}
            Step::Sleep { state: State::Off, .. } if last != Some(State::Off) => next(close(new(t, State::Off))),
            Step::Sleep { state: State::Off, .. } => {}
            // A espera dos notebooks novos se repete enquanto ele dorme.
            Step::Sleep { state, .. } if last == Some(state) => {}
            Step::Sleep { state, why } => next(Span { why, ..new(t, state) }),
            Step::Boot => {
                match last {
                    Some(State::On) => {
                        let mut s = new(alive(t).min(t), State::Lost);
                        s.why = tr!("Faltou energia ou travou").into();
                        next(s);
                    }
                    Some(State::Sleep) => {
                        let mut s = new(t, State::Lost);
                        s.why = tr!("Faltou energia enquanto dormia").into();
                        next(s);
                    }
                    _ => {}
                }
                (asked, again) = (None, false);
                next(new(t, State::On));
            }
            Step::Wake { why, alone } => match out.last_mut() {
                // Dois registros contam o mesmo despertar, e só um sabe o motivo.
                Some(l) if l.state == State::On => {
                    if l.woke && l.why.is_empty() && t - l.from < 2 * MINUTE {
                        (l.why, l.alone) = (why, alone);
                    }
                }
                None => {}
                Some(l) => {
                    let woke = l.state != State::Off;
                    l.to = t;
                    // Ao ligar com início rápido, "despertar" não quer dizer nada.
                    out.push(if woke { Span { why, alone, woke, ..new(t, State::On) } } else { new(t, State::On) });
                }
            },
        }
    }
    if let Some(l) = out.last_mut() {
        l.to = now.max(l.from);
    }
    out
}
/// "3 dias 4 h", "5 h 12 min", "40 s".
pub fn long(t: u64) -> String {
    let s = t / SECOND;
    match s {
        0..=59 => tr!("{} s", s),
        60..=3599 => tr!("{} min", s / 60),
        3600..=86_399 => tr!("{} h {} min", s / 3600, s % 3600 / 60),
        86_400..=172_799 => tr!("1 dia {} h", s % 86_400 / 3600),
        _ => tr!("{} dias {} h", s / 86_400, s % 86_400 / 3600),
    }
}
/// Os mais novos primeiro.
pub fn lines(v: &[Span], now: u64) -> Vec<Line> {
    let today = day(now);
    v.iter()
        .enumerate()
        .rev()
        .filter(|(_, s)| today.saturating_sub(day(s.to)) < DAYS as u64)
        .map(|(i, s)| {
            let (what, dot) = match s.state {
                State::On if s.woke && s.alone => (tr!("Acordou sozinho"), Dot::Warn),
                State::On if s.woke => (tr!("Acordou"), Dot::Good),
                State::On => (tr!("Ligou"), Dot::Good),
                State::Sleep => (tr!("Dormiu"), Dot::Off),
                State::Deep => (tr!("Hibernou"), Dot::Off),
                State::Off if s.again => (tr!("Reiniciou"), Dot::Off),
                State::Off => (tr!("Desligou"), Dot::Off),
                State::Lost => (tr!("Desligou de repente"), Dot::Bad),
            };
            let d = day(s.from);
            let g = match today.saturating_sub(d) {
                0 => tr!("Hoje").to_string(),
                1 => tr!("Ontem").to_string(),
                _ => name(d),
            };
            let at = when(s.from);
            let last = i + 1 == v.len();
            let time = long(s.to - s.from);
            let mut l = Line::new(format!("{}/{i}", s.from), vec![what.into(), at.rsplit(' ').next().unwrap_or_default().into(), if last { tr!("{} até agora", time) } else { time.clone() }, s.why.clone()]).dot(dot).group(g);
            l = l.with(tr!("Quando"), at).with(tr!("Até"), if last { tr!("agora").to_string() } else { when(s.to) }).with(tr!("Por quanto tempo"), time).with(tr!("Por quê"), s.why.clone());
            if s.state == State::Lost {
                l = l.with(tr!("Como se sabe"), tr!("Ele ligou de novo sem ter anotado que ia desligar. A hora é a do último sinal antes disso."));
            }
            for (k, x) in &s.more {
                l = l.with(k, x.clone());
            }
            l.nums = vec![0, s.from, s.to - s.from, 0];
            l
        })
        .collect()
}
/// Para o gráfico: os pedaços de cada um dos últimos dias, de 0 a 1 pela hora daqui. O de hoje é o último.
pub fn days(v: &[Span], now: u64) -> Vec<Vec<(f32, f32, State)>> {
    let today = day(now);
    let mut out = vec![vec![]; DAYS];
    for s in v {
        let (a, b) = (local(s.from), local(s.to));
        for d in (a / DAY).max(today + 1 - DAYS as u64)..=(b / DAY).min(today) {
            let (x, y) = (a.max(d * DAY) - d * DAY, b.min((d + 1) * DAY) - d * DAY);
            out[(d + DAYS as u64 - 1 - today) as usize].push((x as f32 / DAY as f32, y as f32 / DAY as f32, s.state));
        }
    }
    out
}
/// Quanto ficou ligado por dia, em média, nos dias inteiros que se conhecem.
pub fn mean(all: &[Vec<(f32, f32, State)>], since: u64, today: u64) -> Option<u64> {
    let v: Vec<f32> = all[..DAYS - 1].iter().enumerate().filter(|(i, _)| today + 1 + *i as u64 - DAYS as u64 > since).map(|(_, d)| d.iter().filter(|s| s.2 == State::On).map(|s| s.1 - s.0).sum()).collect();
    (!v.is_empty()).then(|| (v.iter().sum::<f32>() as f64 / v.len() as f64 * DAY as f64) as u64)
}
/// Os aparelhos que passam por este filtro, pelo nome que o Windows lhes dá.
fn devices(filter: u32) -> Vec<String> {
    let mut out = vec![];
    unsafe {
        for i in 0..1000 {
            let mut b = vec![0u16; 1024];
            let mut n = (b.len() * 2) as u32;
            if !DevicePowerEnumDevices(i, filter | DEVICEPOWER_FILTER_DEVICES_PRESENT, 0, Some(b.as_mut_ptr() as _), &mut n) {
                break;
            }
            out.push(crate::util::cut(&b));
        }
        DevicePowerClose();
    }
    out.retain(|s| !s.is_empty());
    out
}
/// Deixa ou não um aparelho acordar o computador. Só o administrador pode.
pub fn set(name: &str, on: bool) -> Result<()> {
    let r = unsafe { DevicePowerSetDeviceState(&HSTRING::from(name), if on { DEVICEPOWER_SET_WAKEENABLED } else { DEVICEPOWER_CLEAR_WAKEENABLED }, None) };
    unsafe { DevicePowerClose() };
    WIN32_ERROR(r).ok()
}
pub struct Cell {
    /// Em mWh.
    pub new: u32,
    pub full: u32,
    pub turns: u32,
}
/// As baterias, com o que cabia nelas novas e o que cabe hoje.
fn cells() -> Vec<Cell> {
    let mut out = vec![];
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(Some(&GUID_DEVICE_BATTERY), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else { return out };
        for i in 0..16 {
            let mut face = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVICE_BATTERY, i, &mut face).is_err() {
                break;
            }
            // Alinhado para a estrutura que vem na frente do caminho.
            let mut b = vec![0u32; 512];
            let p = b.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*p).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &face, Some(p), 2048, None, None).is_err() {
                continue;
            }
            let path = PCWSTR(&raw const (*p).DevicePath as *const u16);
            let Ok(h) = CreateFileW(path, FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) else { continue };
            let h = Owned::new(h);
            let (wait, mut tag, mut n) = (0u32, 0u32, 0u32);
            if DeviceIoControl(*h, IOCTL_BATTERY_QUERY_TAG, Some(&raw const wait as _), 4, Some(&raw mut tag as _), 4, Some(&mut n), None).is_err() || tag == 0 {
                continue;
            }
            let ask = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
            let mut got = BATTERY_INFORMATION::default();
            if DeviceIoControl(*h, IOCTL_BATTERY_QUERY_INFORMATION, Some(&raw const ask as _), size_of_val(&ask) as u32, Some(&raw mut got as _), size_of_val(&got) as u32, Some(&mut n), None).is_ok() {
                out.push(Cell { new: got.DesignedCapacity, full: got.FullChargedCapacity, turns: got.CycleCount });
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}
pub fn battery(c: &Cell, i: usize) -> Option<Line> {
    // O Windows usa o maior número para "não sei".
    if c.new == 0 || c.new == u32::MAX || c.full == u32::MAX {
        return None;
    }
    let k = (c.full as f32 / c.new as f32 * 100.0).round().min(100.0);
    let wh = |v: u32| format!("{:.1} Wh", v as f32 / 1000.0).replace('.', smooth_base::lang::comma());
    let why = if k < 60.0 { tr!("Dura bem menos do que quando nova") } else if k < 80.0 { tr!("Já perdeu uma boa parte") } else { tr!("Está boa") };
    Some(Line::new(format!("bateria:{i}"), vec![tr!("Saúde da bateria").into(), String::new(), format!("{k:.0}%"), why.into()]).dot(if k < 60.0 { Dot::Bad } else if k < 80.0 { Dot::Warn } else { Dot::Good }).group(tr!("Agora")).with(tr!("Cabia, quando nova"), wh(c.new)).with(tr!("Cabe hoje"), wh(c.full)).with(tr!("Cargas completas"), if c.turns > 0 { c.turns.to_string() } else { String::new() }))
}
/// O que vale agora: a bateria e o que não deixa dormir.
pub fn today() -> Vec<Line> {
    let mut v: Vec<Line> = cells().iter().enumerate().filter_map(|(i, c)| battery(c, i)).collect();
    let mut s = 0u32;
    if unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some(&raw mut s as _), 4) }.is_ok() {
        awake(s & 1 != 0, s & 2 != 0).into_iter().for_each(|l| v.push(l));
    }
    v
}
/// Tudo de novo, agora com os aparelhos: o Windows leva uns segundos para dizer quais são.
pub fn whole(mut l: Vec<Line>) -> Vec<Line> {
    let (on, off): (Vec<Line>, Vec<Line>) = wakers(&devices(DEVICEPOWER_FILTER_WAKEENABLED), &devices(DEVICEPOWER_FILTER_WAKEPROGRAMMABLE)).into_iter().partition(|l| l.on);
    // Os que podem, as tarefas, e os que não podem; tudo antes do histórico.
    let first = |l: &[Line], f: &dyn Fn(&Line) -> bool| l.iter().position(f).unwrap_or(l.len());
    let i = first(&l, &|l| l.id.starts_with("tarefa:") || l.nums.len() > 1);
    l.splice(i..i, on);
    let i = first(&l, &|l| l.nums.len() > 1);
    l.splice(i..i, off);
    l
}
/// Um programa pediu para o computador, ou a tela, não dormir.
fn awake(all: bool, screen: bool) -> Option<Line> {
    (all || screen).then(|| {
        Line::new("acordado", vec![if screen { tr!("Tela sempre acesa") } else { tr!("Sem dormir") }.into(), String::new(), tr!("por enquanto").into(), tr!("Um programa pediu").into()])
            .dot(Dot::Warn)
            .group(tr!("Agora"))
            .with(tr!("O que é"), tr!("Um programa pediu para o computador continuar acordado. Costuma ser um vídeo tocando, uma chamada ou uma cópia longa. Quando ele terminar, tudo volta ao normal."))
    })
}
pub fn wakers(on: &[String], all: &[String]) -> Vec<Line> {
    let mut names: Vec<&String> = on.iter().chain(all).collect();
    names.sort_by_key(|n| (!on.contains(n), n.to_lowercase()));
    names.dedup();
    names
        .into_iter()
        .map(|n| {
            let yes = on.contains(n);
            let mut l = Line::new(format!("acorda:{n}"), vec![n.clone(), String::new(), if yes { tr!("Pode") } else { tr!("Não pode") }.into(), tr!("Aparelho").into()]).dot(if yes { Dot::Good } else { Dot::Off }).group(tr!("Pode acordar o computador"));
            l.on = yes;
            l.with(tr!("O que é"), tr!("Um aparelho que sabe acordar o computador. Se ele acorda sozinho à noite, desligue isto no mouse e deixe só no teclado."))
        })
        .collect()
}
/// As tarefas agendadas que têm licença para acordar o computador.
fn alarms() -> Vec<Line> {
    let all = crate::tasks::load().unwrap_or_default();
    all.into_iter()
        .filter(|l| l.on && l.more.iter().any(|m| m.0.is_empty() && m.1 == "acorda"))
        .map(|l| {
            let next = l.nums.get(3).copied().unwrap_or(0);
            let mut n = Line::new(format!("tarefa:{}", l.id), vec![l.cells[0].clone(), String::new(), if next > 0 { when(next) } else { tr!("Sem hora marcada").into() }, tr!("Tarefa agendada").into()]).dot(Dot::Good).group(tr!("Pode acordar o computador"));
            n.more = l.more.into_iter().filter(|m| !m.0.is_empty()).collect();
            n
        })
        .collect()
}
pub fn load() -> Result<(Vec<Span>, Vec<Line>)> {
    let tasks = std::thread::spawn(alarms);
    let mut v = vec![];
    for (from, ids) in FROM {
        let ids = ids.iter().map(|i| format!("EventID={i}")).collect::<Vec<_>>().join(" or ");
        let q = format!("*[System[Provider[@Name='{from}'] and ({ids}) and TimeCreated[timediff(@SystemTime) <= {}]]]", (DAYS as u64 + 1) * 86_400_000);
        walk("System", &q, 4000, |e| v.extend(read(from, e.id as u32, &pairs(&e.xml())).map(|s| (e.time, s))))?;
    }
    let t = now();
    let alive = |at: u64| {
        let mut last = 0;
        // O próprio ligar escreve alguns registros com a hora do mesmo segundo.
        let q = format!("*[System[TimeCreated[timediff(@SystemTime) >= {}]]]", (t.saturating_sub(at) / 10_000) + 2000);
        let _ = walk("System", &q, 1, |e| last = e.time);
        if last == 0 { at } else { last }
    };
    let s = spans(v, t, alive);
    let mut l = today();
    l.extend(tasks.join().unwrap_or_default());
    l.extend(lines(&s, t));
    Ok((s, l))
}

#[cfg(test)]
mod tests {
    use super::*;
    const H: u64 = 60 * MINUTE;
    fn v(s: &[(&str, &str)]) -> Vec<(String, String)> {
        s.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }
    fn sleep(state: State) -> Step {
        Step::Sleep { state, why: "x".into() }
    }
    fn ask(by: &str) -> Step {
        Step::Asked { by: by.into(), who: "Ana".into(), note: String::new() }
    }
    fn wake(why: &str, alone: bool) -> Step {
        Step::Wake { why: why.into(), alone }
    }
    #[test]
    fn registros() {
        let p = "Microsoft-Windows-Kernel-Power";
        let s = |t: &str, r: &str| match read(p, 42, &v(&[("TargetState", t), ("EffectiveState", "5"), ("Reason", r)])) {
            Some(Step::Sleep { state, why }) => (state, why),
            _ => panic!(),
        };
        assert_eq!((s("6", "4").0, s("5", "2").0, s("4", "7")), (State::Off, State::Deep, (State::Sleep, tr!("Ninguém estava usando").to_string())));
        assert_eq!(read(p, 109, &v(&[("ShutdownActionType", "6")])), None);
        assert_eq!(read(p, 109, &v(&[("ShutdownActionType", "5")])), Some(Step::Again));
        let w = |t: &str, a: &str, b: &str| read("Microsoft-Windows-Power-Troubleshooter", 1, &v(&[("WakeSourceType", t), ("WakeSourceText", a), ("WakeTimerContext", b)]));
        assert_eq!(w("5", "Mouse", ""), Some(wake(&format!("{}: Mouse", tr!("Aparelho")), false)));
        assert_eq!(w("6", "", "Cópia"), Some(wake(&format!("{}: Cópia", tr!("Despertador")), true)));
        assert_eq!(asker(r"C:\Windows\System32\shutdown.exe (PC-1)"), "shutdown.exe");
        assert_eq!(asker(r"C:\WINDOWS\uus\MoUsoCoreWorker.exe (PC-1)"), tr!("Atualização do Windows"));
    }
    #[test]
    fn a_vida_do_computador() {
        use State::*;
        let steps = vec![
            (H, Step::Boot),
            (2 * H, sleep(Sleep)),
            (3 * H, wake("", false)),
            (3 * H + SECOND, wake("Mouse", false)),
            (4 * H, ask("menu")),
            (4 * H + SECOND, Step::Again),
            (4 * H + 2 * SECOND, Step::Stop),
            (4 * H + 40 * SECOND, Step::Boot),
            // Caiu às 6, e ligou às 8.
            (8 * H, Step::Boot),
            // Com início rápido: dorme até o fim, e "acorda" ligando.
            (9 * H, sleep(Off)),
            (10 * H, wake("Botão", false)),
        ];
        let s = spans(steps, 12 * H, |t| t - 2 * H);
        assert_eq!(s.iter().map(|s| s.state).collect::<Vec<_>>(), [On, Sleep, On, Off, On, Lost, On, Off, On]);
        assert!(s.windows(2).all(|w| w[0].to == w[1].from) && s[8].to == 12 * H);
        assert_eq!((s[2].why.as_str(), s[2].woke, s[3].why.as_str(), s[3].again), ("Mouse", true, "menu", true));
        assert_eq!((s[5].from, s[7].again, s[7].why.as_str(), s[8].woke), (6 * H, false, "", false));
        // O pedido de antes não vale para um desligamento de horas depois.
        let s = spans(vec![(H, Step::Boot), (2 * H, ask("menu")), (5 * H, Step::Stop)], 6 * H, |t| t);
        assert_eq!(s[1].why, "");
        assert!(spans(vec![(H, wake("x", false))], 2 * H, |t| t).is_empty());
    }
    #[test]
    fn dias_e_media() {
        let t = now();
        let d = day(t);
        // Dois dias inteiros ligado, terminando no começo de hoje.
        let from = t - local(t) % DAY - 2 * DAY;
        let s = spans(vec![(from, Step::Boot), (from + 2 * DAY, Step::Stop)], t, |t| t);
        let all = days(&s, t);
        assert_eq!(all.len(), DAYS);
        assert!((all[DAYS - 2][0].1 - all[DAYS - 2][0].0 - 1.0).abs() < 0.05 && all[DAYS - 1].iter().any(|x| x.2 == State::Off));
        assert!(mean(&all, d - 3, d).unwrap().abs_diff(DAY) < DAY / 20);
        assert_eq!(mean(&all, d, d), None);
        let l = lines(&s, t);
        assert!(l.len() == 2 && l[0].dot == Dot::Off && l[1].nums[2] == 2 * DAY);
        assert_eq!(long(40 * SECOND), tr!("{} s", 40));
        assert_eq!(long(5 * H + 12 * MINUTE), tr!("{} h {} min", 5, 12));
        assert_eq!(long(3 * DAY + 4 * H), tr!("{} dias {} h", 3, 4));
    }
    #[test]
    fn baterias() {
        let b = |new, full| battery(&Cell { new, full, turns: 0 }, 0).map(|l| (l.dot, l.cells[2].clone()));
        assert_eq!(b(50_000, 45_000), Some((Dot::Good, "90%".into())));
        assert_eq!((b(50_000, 20_000).unwrap().0, b(50_000, 35_000).unwrap().0, b(0, 0), b(u32::MAX, 1)), (Dot::Bad, Dot::Warn, None, None));
        let w = wakers(&["Mouse".into()], &["Teclado".into(), "Mouse".into()]);
        assert_eq!(w.iter().map(|l| (l.cells[0].as_str(), l.on)).collect::<Vec<_>>(), [("Mouse", true), ("Teclado", false)]);
    }
    #[test]
    #[ignore = "lê este computador e só diz quantos vieram"]
    fn le_a_energia() {
        let t = std::time::Instant::now();
        let (s, l) = load().unwrap();
        println!("em {:?}", t.elapsed());
        let l = whole(l);
        let n = |x| s.iter().filter(|s| s.state == x).count();
        println!("{} pedaços em {:?}: {} ligado, {} dormindo, {} hibernando, {} desligado, {} de repente", s.len(), t.elapsed(), n(State::On), n(State::Sleep), n(State::Deep), n(State::Off), n(State::Lost));
        println!("com motivo: {}; aparelhos que podem: {}, que não: {}, tarefas: {}, baterias: {}", s.iter().filter(|s| !s.why.is_empty()).count(), l.iter().filter(|l| l.id.starts_with("acorda:") && l.on).count(), l.iter().filter(|l| l.id.starts_with("acorda:") && !l.on).count(), l.iter().filter(|l| l.id.starts_with("tarefa:")).count(), cells().len());
        println!("perdidos: {:?}", s.iter().filter(|s| s.state == State::Lost).map(|s| long(s.to - s.from)).collect::<Vec<_>>());
        assert!(s.windows(2).all(|w| w[0].to == w[1].from && w[0].from <= w[0].to));
    }
}
