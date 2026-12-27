//! As opções avançadas de um plano de energia: as mesmas que o Windows mostra, com os nomes dele.
use crate::sys::{from_wide, scheme, REAL};
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Power::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Uma de algumas opções com nome.
    Pick(Vec<String>),
    /// Um número entre dois, e a unidade.
    Range(u32, u32, u32, String),
}
#[derive(Clone, Debug)]
pub struct Opt {
    pub group: String,
    pub name: String,
    pub kind: Kind,
    /// Na tomada e na bateria.
    pub now: [u32; 2],
    at: (GUID, GUID),
}

/// O texto que o Windows guarda, em duas idas: o tamanho e o conteúdo.
fn text(f: impl Fn(Option<*mut u8>, *mut u32) -> WIN32_ERROR) -> Option<String> {
    let mut n = 0;
    let r = f(None, &mut n);
    if r != ERROR_SUCCESS && r != ERROR_MORE_DATA || n < 2 {
        return None;
    }
    let mut b = vec![0u16; n as usize / 2 + 1];
    f(Some(b.as_mut_ptr() as _), &mut n).is_ok().then(|| from_wide(&b).trim().to_string()).filter(|s| !s.is_empty())
}
fn each(plan: &GUID, group: Option<&GUID>) -> Vec<GUID> {
    let what = if group.is_some() { ACCESS_INDIVIDUAL_SETTING } else { ACCESS_SUBGROUP };
    let next = |i| {
        let (mut g, mut n) = (GUID::zeroed(), 16u32);
        unsafe { PowerEnumerate(None, Some(plan), group.map(|g| g as _), what, i, Some(&mut g as *mut _ as _), &mut n) }.is_ok().then_some(g)
    };
    (0..).map_while(next).collect()
}
/// `POWER_ATTRIBUTE_HIDE`: o Windows também não mostra.
fn hidden(group: &GUID, id: &GUID) -> bool {
    unsafe { PowerReadSettingAttributes(Some(group), Some(id)) & 1 != 0 }
}
fn kind(s: &GUID, i: &GUID) -> Option<Kind> {
    let (s, i) = (Some(s as *const _), Some(i as *const _));
    let one = |n| text(|b, l| unsafe { PowerReadPossibleFriendlyName(None, s, i, n, b, l) });
    // Num número, o Windows responde com o próprio nome da opção, sem parar.
    if !unsafe { PowerIsSettingRangeDefined(s, i) } {
        return Some((0..64).map_while(one).collect::<Vec<_>>()).filter(|v| v.len() > 1).map(Kind::Pick);
    }
    let (mut lo, mut hi, mut by) = (0, 0, 0);
    unsafe {
        PowerReadValueMin(None, s, i, &mut lo).ok().ok()?;
        PowerReadValueMax(None, s, i, &mut hi).ok().ok()?;
        let _ = PowerReadValueIncrement(None, s, i, &mut by);
    }
    let unit = text(|b, l| unsafe { PowerReadValueUnitsSpecifier(None, s, i, b, l) }).unwrap_or_default();
    (lo < hi).then_some(Kind::Range(lo, hi, by.max(1), unit))
}
fn values(plan: &GUID, s: &GUID, i: &GUID) -> Option<[u32; 2]> {
    let mut v = [0; 2];
    unsafe {
        PowerReadACValueIndex(None, Some(plan), Some(s), Some(i), &mut v[0]).ok().ok()?;
        WIN32_ERROR(PowerReadDCValueIndex(None, Some(plan), Some(s), Some(i), &mut v[1])).ok().ok()?;
    }
    Some(v)
}
/// O que não serve a ninguém: o Internet Explorer, que já saiu do Windows 11.
const OLD: GUID = GUID::from_u128(0x02f815b5_a5cf_4c84_bf20_649d1f75d3d8);
const BATTERY: GUID = GUID::from_u128(0xe73a048d_bf27_4f12_9731_8b2076e8891f);
/// Tudo o que o plano de agora deixa mudar.
pub fn all() -> Vec<Opt> {
    let bat = crate::sys::battery().is_some();
    let Some(plan) = scheme() else { return vec![] };
    let mut v = vec![];
    for s in each(&plan, None).into_iter().filter(|s| *s != OLD && (bat || *s != BATTERY)) {
        let Some(group) = text(|b, l| unsafe { PowerReadFriendlyName(None, Some(&plan), Some(&s), None, b, l) }) else { continue };
        for i in each(&plan, Some(&s)).into_iter().filter(|i| !hidden(&s, i)) {
            let name = text(|b, l| unsafe { PowerReadFriendlyName(None, Some(&plan), Some(&s), Some(&i), b, l) });
            if let (Some(name), Some(kind), Some(now)) = (name, kind(&s, &i), values(&plan, &s, &i)) {
                v.push(Opt { group: group.clone(), name, kind, now, at: (s, i) });
            }
        }
    }
    v
}
pub fn set(o: &Opt, battery: bool, n: u32) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let good = match &o.kind {
        Kind::Pick(v) => (n as usize) < v.len(),
        Kind::Range(lo, hi, ..) => (*lo..=*hi).contains(&n),
    };
    let plan = scheme().filter(|_| good).ok_or_else(|| Error::from(E_INVALIDARG))?;
    unsafe {
        if battery {
            WIN32_ERROR(PowerWriteDCValueIndex(None, &plan, Some(&o.at.0), Some(&o.at.1), n)).ok()?;
        } else {
            PowerWriteACValueIndex(None, &plan, Some(&o.at.0), Some(&o.at.1), n).ok()?;
        }
        // Só passa a valer quando o plano é escolhido de novo.
        PowerSetActiveScheme(None, Some(&plan)).ok()
    }
}

fn is_seconds(unit: &str) -> bool {
    matches!(smooth_base::files::plain(unit).as_str(), "segundos" | "segundo" | "seconds" | "second")
}
/// O valor do jeito que uma pessoa diria.
pub fn say(kind: &Kind, n: u32) -> String {
    match kind {
        Kind::Pick(v) => v.get(n as usize).cloned().unwrap_or_else(|| n.to_string()),
        Kind::Range(.., u) if is_seconds(u) => match n {
            0 => tr!("Nunca").into(),
            60 => tr!("1 minuto").into(),
            3600 => tr!("1 hora").into(),
            n if n % 3600 == 0 => tr!("{} horas", n / 3600),
            n if n % 60 == 0 => tr!("{} minutos", n / 60),
            n => tr!("{} segundos", n),
        },
        Kind::Range(.., u) if u == "%" => format!("{n}%"),
        Kind::Range(.., u) => format!("{n} {u}").trim().to_string(),
    }
}
/// O que oferecer. O valor de agora entra mesmo que não seja um dos redondos.
pub fn steps(kind: &Kind, now: u32) -> Vec<u32> {
    let mut v: Vec<u32> = match kind {
        Kind::Pick(v) => return (0..v.len() as u32).collect(),
        Kind::Range(lo, hi, _, u) if is_seconds(u) => [30, 60, 120, 300, 600, 900, 1200, 1800, 3600, 7200, 10800, 18000, 0].into_iter().filter(|n| (lo..=hi).contains(&n)).collect(),
        Kind::Range(lo, hi, by, _) => {
            let (lo, hi, by) = (*lo as u64, *hi as u64, *by as u64);
            // No máximo onze degraus, cada um num valor que o Windows aceita.
            let step = ((hi - lo) / by).div_ceil(10).max(1) * by;
            (0..).map(|i| lo + i * step).take_while(|n| *n < hi).chain([hi]).map(|n| n as u32).collect()
        }
    };
    if !v.contains(&now) {
        // "Nunca" fica no fim.
        let at = v.iter().position(|n| *n > now || *n == 0 && v[0] != 0).unwrap_or(v.len());
        v.insert(at, now);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_que_oferece() {
        let r = |lo, hi, by, u: &str| Kind::Range(lo, hi, by, u.into());
        assert_eq!(steps(&r(0, 100, 1, "%"), 50), [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
        assert_eq!(steps(&r(0, 100, 1, "%"), 7)[..3], [0, 7, 10]);
        assert_eq!(steps(&r(1, 4, 1, ""), 2), [1, 2, 3, 4]);
        let s = r(0, u32::MAX, 1, "Segundos");
        assert_eq!((steps(&s, 45)[..3].to_vec(), *steps(&s, 45).last().unwrap()), (vec![30, 45, 60], 0));
        assert_eq!(steps(&s, 90_000)[12..], [90_000, 0]);
        assert_eq!(steps(&r(0, u32::MAX, 1, "x"), 0).len(), 11);
        assert_eq!((say(&s, 0), say(&s, 7200), say(&s, 90)), (tr!("Nunca").to_string(), tr!("{} horas", 2), tr!("{} segundos", 90)));
        assert_eq!((say(&r(0, 9, 1, "%"), 5), say(&r(0, 9, 1, ""), 5)), ("5%".to_string(), "5".to_string()));
        assert_eq!(say(&Kind::Pick(vec!["a".into()]), 3), "3");
    }
    #[test]
    fn le_o_plano_de_agora() {
        let v = all();
        assert!(v.len() > 5 && v.iter().all(|o| !o.name.is_empty() && !o.group.is_empty()));
        for o in &v {
            assert!(steps(&o.kind, o.now[0]).contains(&o.now[0]), "{}", o.name);
        }
    }
    #[test]
    #[ignore = "mostra as opções deste computador"]
    fn mostra() {
        for o in all() {
            println!("{} | {} | {} | {}", o.group, o.name, say(&o.kind, o.now[0]), steps(&o.kind, o.now[0]).iter().map(|n| say(&o.kind, *n)).collect::<Vec<_>>().join(", "));
        }
    }
    #[test]
    #[ignore = "grava de novo os mesmos valores, na versão final"]
    fn grava_o_mesmo() {
        let v = all();
        for o in &v {
            set(o, false, o.now[0]).unwrap();
        }
        assert!(all().iter().zip(&v).all(|(a, b)| a.now == b.now));
    }
}
