//! Fuso horário, hora pela internet, país, o jeito de escrever datas e números, e os teclados.
use crate::sys::{announce, string, subkeys, REAL};
use smooth_base::{moment, tr};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Security::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, SetLocalTime};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Time::*;

/// Uma escolha numa lista comprida.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub sub: String,
    pub on: bool,
}
fn text(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

// O fuso.

const ZONES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones";
fn here() -> DYNAMIC_TIME_ZONE_INFORMATION {
    let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
    unsafe { GetDynamicTimeZoneInformation(&mut z) };
    z
}
fn each() -> impl Iterator<Item = DYNAMIC_TIME_ZONE_INFORMATION> {
    (0..).map_while(|i| {
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        (unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } == 0).then_some(z)
    })
}
/// `(UTC-03:00) Brasília` em duas partes.
fn cut(s: &str) -> (String, String) {
    match s.strip_prefix('(').and_then(|r| r.split_once(')')) {
        Some((a, b)) => (b.trim().into(), a.into()),
        None => (s.trim().into(), String::new()),
    }
}
fn label(key: &str) -> (String, String) {
    cut(&string(HKEY_LOCAL_MACHINE, &format!(r"{ZONES}\{key}"), "Display").unwrap_or_else(|| key.into()))
}
/// Do oeste para o leste.
pub fn zones() -> Vec<Row> {
    let now = text(&here().TimeZoneKeyName);
    let mut v: Vec<(i32, Row)> = each()
        .map(|z| {
            let id = text(&z.TimeZoneKeyName);
            let (name, sub) = label(&id);
            (-z.Bias, Row { on: id == now, id, name, sub })
        })
        .collect();
    v.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    v.into_iter().map(|x| x.1).collect()
}
pub fn zone() -> (String, String) {
    label(&text(&here().TimeZoneKeyName))
}
pub fn set_zone(id: &str) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let z = each().find(|z| text(&z.TimeZoneKeyName) == id).ok_or_else(|| Error::from(E_INVALIDARG))?;
    unsafe {
        // Todo mundo pode trocar o fuso, mas é preciso avisar que vai usar esse direito.
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t)?;
        let mut id = LUID::default();
        let r = LookupPrivilegeValueW(None, SE_TIME_ZONE_NAME, &mut id).and_then(|_| {
            let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
            AdjustTokenPrivileges(t, false, Some(&p), 0, None, None)
        });
        let _ = CloseHandle(t);
        r?;
        SetDynamicTimeZoneInformation(&z)?;
    }
    announce("intl");
    Ok(())
}
/// A hora vem da internet.
pub fn online() -> bool {
    string(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters", "Type").is_some_and(|t| t != "NoSync")
}
/// Se quem usa este computador escreve o mês primeiro.
pub fn month_first() -> bool {
    info(LOCALE_SSHORTDATE).trim_start_matches(['\'', ' ']).starts_with('M')
}
/// A hora de agora, do jeito que `moment::parse` entende.
pub fn written() -> String {
    let t = unsafe { GetLocalTime() };
    let (a, b) = if month_first() { (t.wMonth, t.wDay) } else { (t.wDay, t.wMonth) };
    format!("{a:02}/{b:02}/{} {:02}:{:02}", t.wYear, t.wHour, t.wMinute)
}
/// Só como administrador.
pub fn set_clock(s: &str) -> Result<()> {
    let t = moment::parse(s, false).ok_or_else(|| Error::from(E_INVALIDARG))?;
    unsafe {
        SetLocalTime(&t)?;
        // Na segunda vez o Windows já sabe se vale o horário de verão da data nova.
        SetLocalTime(&t)
    }
}

// O país.

unsafe extern "system" fn land(p: PCWSTR, v: LPARAM) -> BOOL {
    unsafe { (*(v.0 as *mut Vec<String>)).push(p.to_string().unwrap_or_default()) };
    true.into()
}
fn land_name(id: &str) -> String {
    let mut b = [0u16; 128];
    unsafe { GetGeoInfoEx(&HSTRING::from(id), GEO_FRIENDLYNAME, Some(&mut b)) };
    text(&b)
}
fn home() -> String {
    let mut b = [0u16; 16];
    unsafe { GetUserDefaultGeoName(&mut b) };
    text(&b)
}
pub fn country() -> String {
    land_name(&home())
}
pub fn countries() -> Vec<Row> {
    let (mut v, now) = (Vec::<String>::new(), home());
    unsafe {
        let _ = EnumSystemGeoNames(GEOCLASS_NATION.0 as u32, Some(land), LPARAM(&mut v as *mut _ as _));
    }
    let mut v: Vec<Row> = v.into_iter().map(|id| Row { name: land_name(&id), on: id == now, sub: String::new(), id }).filter(|r| !r.name.is_empty()).collect();
    v.sort_by_key(|r| smooth_base::files::plain(&r.name));
    v
}
pub fn set_country(id: &str) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { SetUserGeoName(&HSTRING::from(id)) }?;
    announce("intl");
    Ok(())
}

// O jeito de escrever.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Way {
    Date,
    Clock,
    Week,
    Dot,
    Units,
}
const DATES: [&str; 8] = ["dd/MM/yyyy", "dd/MM/yy", "d/M/yyyy", "dd-MM-yyyy", "dd.MM.yyyy", "yyyy-MM-dd", "MM/dd/yyyy", "dd MMM yyyy"];
const CLOCKS: [&str; 4] = ["HH:mm", "H:mm", "hh:mm tt", "h:mm tt"];
fn info(what: u32) -> String {
    let mut b = [0u16; 128];
    unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut b)) };
    text(&b)
}
pub fn date(f: &str) -> String {
    let mut b = [0u16; 128];
    unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(&GetLocalTime()), &HSTRING::from(f), Some(&mut b), PCWSTR::null()) };
    text(&b)
}
pub fn clock(f: &str) -> String {
    let mut b = [0u16; 64];
    unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_FORMAT_FLAGS(0), Some(&GetLocalTime()), &HSTRING::from(f), Some(&mut b)) };
    text(&b)
}
/// As escolhas e a de agora. A que a pessoa tem entra mesmo que não seja uma das nossas.
pub fn ways(w: Way) -> (Vec<(String, String)>, usize) {
    let pick = |all: Vec<(String, String)>, now: String, show: &dyn Fn(&str) -> String| {
        let mut all = all;
        let at = all.iter().position(|a| a.0 == now).unwrap_or_else(|| {
            all.insert(0, (now.clone(), show(&now)));
            0
        });
        (all, at)
    };
    let list = |v: &[&str], f: &dyn Fn(&str) -> String| v.iter().map(|s| (s.to_string(), f(s))).collect::<Vec<_>>();
    match w {
        Way::Date => pick(list(&DATES, &date), info(LOCALE_SSHORTDATE), &date),
        Way::Clock => pick(list(&CLOCKS, &clock), info(LOCALE_SSHORTTIME), &clock),
        Way::Week => {
            let days = [tr!("Segunda-feira"), tr!("Terça-feira"), tr!("Quarta-feira"), tr!("Quinta-feira"), tr!("Sexta-feira"), tr!("Sábado"), tr!("Domingo")];
            pick(days.iter().enumerate().map(|(i, d)| (i.to_string(), d.to_string())).collect(), info(LOCALE_IFIRSTDAYOFWEEK), &|s| s.into())
        }
        Way::Dot => pick(vec![(",".into(), "1.234,56".into()), (".".into(), "1,234.56".into())], info(LOCALE_SDECIMAL), &|s| format!("1234{s}56")),
        Way::Units => pick(vec![("0".into(), tr!("Metros e quilos").into()), ("1".into(), tr!("Pés e libras").into())], info(LOCALE_IMEASURE), &|s| s.into()),
    }
}
/// O que gravar: a hora curta e a comprida andam juntas, e o ponto troca com a vírgula.
fn writes(w: Way, v: &str) -> Vec<(u32, String)> {
    let one = |n: u32| vec![(n, v.to_string())];
    match w {
        Way::Date => one(LOCALE_SSHORTDATE),
        Way::Clock => vec![(LOCALE_SSHORTTIME, v.into()), (LOCALE_STIMEFORMAT, v.replace("mm", "mm:ss"))],
        Way::Week => one(LOCALE_IFIRSTDAYOFWEEK),
        Way::Units => one(LOCALE_IMEASURE),
        Way::Dot => {
            let t = if v == "," { "." } else { "," };
            vec![(LOCALE_SDECIMAL, v.into()), (LOCALE_STHOUSAND, t.into()), (LOCALE_SMONDECIMALSEP, v.into()), (LOCALE_SMONTHOUSANDSEP, t.into())]
        }
    }
}
pub fn set_way(w: Way, v: &str) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    for (n, s) in writes(w, v) {
        unsafe { SetLocaleInfoW(LOCALE_USER_DEFAULT, n, &HSTRING::from(s)) }?;
    }
    announce("intl");
    Ok(())
}

// Os teclados.

/// Como o `input.dll` descreve cada um dos que estão ligados.
#[repr(C)]
#[derive(Clone, Copy)]
struct Tip {
    kind: u32,
    lang: u16,
    class: GUID,
    profile: GUID,
    group: GUID,
    other: u32,
    flags: u32,
    id: [u16; 260],
}
const LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
fn call(name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(LoadLibraryExW(w!("input.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, name) }
}
fn tongue(lang: u16) -> String {
    let mut b = [0u16; 86];
    unsafe {
        if LCIDToLocaleName(lang as u32, Some(&mut b), 0) == 0 {
            return String::new();
        }
        let mut n = [0u16; 128];
        GetLocaleInfoEx(PCWSTR(b.as_ptr()), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut n));
        text(&n)
    }
}
fn layout(id: &str) -> String {
    let key = HSTRING::from(format!(r"{LAYOUTS}\{id}"));
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &key, None, KEY_READ, &mut k).is_ok() {
            let mut b = [0u16; 200];
            let r = RegLoadMUIStringW(k, w!("Layout Display Name"), Some(PWSTR(b.as_mut_ptr())), 400, None, 0, PCWSTR::null());
            let _ = RegCloseKey(k);
            if r.is_ok() {
                return text(&b);
            }
        }
    }
    string(HKEY_LOCAL_MACHINE, &format!(r"{LAYOUTS}\{id}"), "Layout Text").unwrap_or_else(|| id.into())
}
/// Os teclados que Win+Espaço alterna. O primeiro é o padrão quando `on`.
pub fn boards() -> Vec<Row> {
    let Some(f) = call(s!("EnumEnabledLayoutOrTip")) else { return vec![] };
    unsafe {
        let f: unsafe extern "system" fn(PCWSTR, PCWSTR, PCWSTR, *mut Tip, u32) -> u32 = std::mem::transmute(f);
        let nil = PCWSTR::null();
        let n = f(nil, nil, nil, std::ptr::null_mut(), 0);
        let mut v: Vec<Tip> = vec![std::mem::zeroed(); n as usize];
        let n = f(nil, nil, nil, v.as_mut_ptr(), n).min(n);
        v.truncate(n as usize);
        v.iter()
            .map(|t| {
                let id = text(&t.id);
                let name = if t.kind == 2 { id.split_once(':').map(|x| layout(x.1)).unwrap_or_default() } else { String::new() };
                Row { name: if name.is_empty() { tongue(t.lang) } else { name }, sub: tongue(t.lang), on: t.flags & 1 != 0, id }
            })
            .collect()
    }
}
/// Todos os que dá para pôr. Cada um entra no idioma para o qual foi feito.
pub fn all_boards() -> Vec<Row> {
    let have: Vec<String> = boards().into_iter().map(|b| b.id.to_lowercase()).collect();
    let mut v: Vec<Row> = subkeys(HKEY_LOCAL_MACHINE, LAYOUTS)
        .into_iter()
        .filter_map(|k| {
            let lang = u32::from_str_radix(&k, 16).ok()? as u16;
            let id = format!("{lang:04x}:{}", k.to_lowercase());
            // Os que terminam em método de escrita próprio não são só um teclado.
            (!k.to_lowercase().starts_with('e')).then(|| Row { name: layout(&k), sub: tongue(lang), on: have.contains(&id), id })
        })
        .collect();
    v.sort_by_key(|r| (smooth_base::files::plain(&r.name), r.sub.clone()));
    v
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Board {
    Add,
    Drop,
    First,
}
pub fn set_board(id: &str, how: Board) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    // Um código estranho não vai para a função do Windows.
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || ":;{}-".contains(c)) {
        return Err(E_INVALIDARG.into());
    }
    let id = HSTRING::from(id);
    let f = call(s!("InstallLayoutOrTip")).ok_or_else(|| Error::from(E_NOTIMPL))?;
    let ok = unsafe {
        let f: unsafe extern "system" fn(PCWSTR, u32) -> BOOL = std::mem::transmute(f);
        f(PCWSTR(id.as_ptr()), match how { Board::Add => 0, Board::Drop => 1, Board::First => 2 })
    };
    if ok.as_bool() { Ok(()) } else { Err(E_FAIL.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corta_o_nome_do_fuso() {
        assert_eq!(cut("(UTC-03:00) Brasília"), ("Brasília".into(), "UTC-03:00".into()));
        assert_eq!(cut("Brasil"), ("Brasil".into(), String::new()));
    }
    #[test]
    fn o_que_cada_jeito_grava() {
        assert_eq!(writes(Way::Clock, "hh:mm tt"), [(LOCALE_SSHORTTIME, "hh:mm tt".into()), (LOCALE_STIMEFORMAT, "hh:mm:ss tt".into())]);
        assert_eq!(writes(Way::Dot, ",").iter().map(|w| w.1.as_str()).collect::<Vec<_>>(), [",", ".", ",", "."]);
    }
    #[test]
    fn le_a_hora_e_a_regiao() {
        let z = zones();
        assert!(z.len() > 100 && z.iter().filter(|r| r.on).count() == 1 && z.iter().all(|r| !r.name.is_empty()));
        assert_eq!(z.iter().find(|r| r.on).unwrap().name, zone().0);
        let c = countries();
        assert!(c.len() > 200 && c.iter().any(|r| r.id == "BR") && c.iter().filter(|r| r.on).count() <= 1);
        for w in [Way::Date, Way::Clock, Way::Week, Way::Dot, Way::Units] {
            let (all, at) = ways(w);
            assert!(at < all.len() && all.iter().all(|a| !a.1.is_empty()), "{w:?}");
        }
        online();
    }
    #[test]
    fn le_os_teclados() {
        let (b, a) = (boards(), all_boards());
        println!("{} ligados, {} no total", b.len(), a.len());
        assert!(!b.is_empty() && b.iter().all(|r| !r.name.is_empty() && r.id.contains(':')));
        assert!(a.len() > 100 && a.iter().any(|r| r.id == "0416:00010416"));
        assert!(set_board("x\"", Board::Add).is_ok(), "a versão de teste não chama o Windows");
    }
}
