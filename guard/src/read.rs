//! O que o Windows diz sobre a própria proteção. Aqui só se lê.
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SecurityCenter::*;
use windows::Win32::System::TpmBaseServices::*;
use windows::Win32::System::Variant::*;
use windows::Win32::System::Wmi::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;

/// O antivírus que vem com o Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Av {
    pub on: bool,
    /// Olha cada arquivo na hora em que ele é aberto.
    pub live: bool,
    /// Os próprios programas não conseguem desligá-lo.
    pub firm: bool,
    /// Há quantos dias a lista de vírus não muda, e quando mudou.
    pub age: u32,
    pub list: u64,
    pub quick: u64,
    pub full: u64,
}
/// Como terminou.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    Held,
    Gone,
    Cleaned,
    Blocked,
    Allowed,
    /// Ainda está lá, ou não se sabe.
    Loose,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Threat {
    pub id: String,
    pub name: String,
    pub when: u64,
    pub fate: Fate,
    pub files: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Care {
    /// `None`: o Windows não respondeu.
    pub av: Option<Av>,
    /// Outros antivírus, e se estão ligados.
    pub others: Vec<(String, bool)>,
    /// O firewall nas redes de domínio, privada e pública.
    pub wall: Option<[bool; 3]>,
    pub ask: Option<bool>,
    pub boot: Option<bool>,
    pub chip: Option<u32>,
    pub core: Option<bool>,
    /// Se o disco do Windows só abre neste computador ou com a chave.
    pub disk: Option<bool>,
    pub threats: Vec<Threat>,
}

struct Row(IWbemClassObject);
impl Row {
    fn get(&self, name: &str) -> VARIANT {
        let mut v = VARIANT::default();
        let _ = unsafe { self.0.Get(&HSTRING::from(name), 0, &mut v, None, None) };
        v
    }
    fn word(&self, name: &str) -> String {
        BSTR::try_from(&self.get(name)).map(|b| b.to_string()).unwrap_or_default()
    }
    fn on(&self, name: &str) -> bool {
        bool::try_from(&self.get(name)).unwrap_or(false)
    }
    fn num(&self, name: &str) -> Option<i32> {
        i32::try_from(&self.get(name)).ok()
    }
    fn nums(&self, name: &str) -> Vec<i32> {
        let (mut v, mut n) = ([0; 16], 0);
        let ok = unsafe { VariantToInt32Array(&self.get(name), &mut v, &mut n) }.is_ok();
        if ok { v[..(n as usize).min(16)].to_vec() } else { vec![] }
    }
    fn words(&self, name: &str) -> Vec<String> {
        let v = self.get(name);
        let (mut p, mut n) = (std::ptr::null_mut::<PWSTR>(), 0);
        unsafe {
            if VariantToStringArrayAlloc(&v, &mut p, &mut n).is_err() || p.is_null() {
                return vec![];
            }
            let all = std::slice::from_raw_parts(p, n as usize).iter().map(|s| {
                let t = s.to_string().unwrap_or_default();
                CoTaskMemFree(Some(s.0 as _));
                t
            });
            let all = all.collect();
            CoTaskMemFree(Some(p as _));
            all
        }
    }
}
unsafe fn ask(place: &str, what: &str) -> Result<Vec<Row>> {
    let at: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
    let none = BSTR::new();
    let s = at.ConnectServer(&BSTR::from(place), &none, &none, &none, 0, &none, None)?;
    // Autenticação e autorização padrão do Windows.
    CoSetProxyBlanket(&s, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
    let all = s.ExecQuery(&BSTR::from("WQL"), &BSTR::from(what), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
    let mut out = vec![];
    loop {
        let (mut one, mut n) = ([None], 0);
        all.Next(30_000, &mut one, &mut n).ok()?;
        let Some(o) = one[0].take().filter(|_| n > 0) else { return Ok(out) };
        out.push(Row(o));
    }
}
/// `20261227053515.000000-180`: a data, e quantos minutos ela está à frente de Greenwich.
/// Vira o formato das datas dos arquivos, décimos de microssegundo desde 1601; zero é nunca.
pub fn stamp(s: &str) -> u64 {
    let n = |a: usize, b: usize| s.get(a..b).and_then(|t| t.parse::<u16>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) = (n(0, 4), n(4, 6), n(6, 8), n(8, 10), n(10, 12), n(12, 14)) else { return 0 };
    if y < 2000 {
        return 0;
    }
    let off = s.get(21..).and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
    let t = SYSTEMTIME { wYear: y, wMonth: mo, wDay: d, wHour: h, wMinute: mi, wSecond: se, ..Default::default() };
    let mut f = FILETIME::default();
    if unsafe { windows::Win32::System::Time::SystemTimeToFileTime(&t, &mut f) }.is_err() {
        return 0;
    }
    let u = (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64;
    (u - off * 600_000_000).max(0) as u64
}
/// `file:_C:\x.exe`, `containerfile:_C:\a.zip`, `webfile:_C:\x.exe|https://…`: só o lugar.
pub fn place(s: &str) -> &str {
    let s = s.split_once(":_").map_or(s, |x| x.1);
    s.split('|').next().unwrap_or(s)
}
fn fate(n: i32) -> Fate {
    match n {
        2 => Fate::Cleaned,
        3 => Fate::Held,
        4 => Fate::Gone,
        5 => Fate::Allowed,
        6 => Fate::Blocked,
        _ => Fate::Loose,
    }
}
/// Que tipo de coisa é, pelo começo do nome: `Trojan:Win32/Nome.A`.
pub fn kind(name: &str) -> &'static str {
    let k = name.split(':').next().unwrap_or("").to_lowercase();
    match k.as_str() {
        "virus" => tr!("Vírus"),
        "trojan" | "trojandropper" | "trojandownloader" | "trojanclicker" | "trojanproxy" => tr!("Cavalo de Troia"),
        "backdoor" => tr!("Abre a porta para invasores"),
        "ransom" => tr!("Sequestra arquivos"),
        "worm" => tr!("Se espalha sozinho"),
        "pws" | "trojanspy" | "spyware" | "monitoringtool" => tr!("Espião"),
        "exploit" => tr!("Aproveita uma falha"),
        "adware" | "browsermodifier" | "softwarebundler" => tr!("Propaganda indesejada"),
        "pua" | "puaadvertising" | "puabundler" | "app" => tr!("Programa indesejado"),
        "hacktool" | "tool" => tr!("Ferramenta suspeita"),
        "behavior" => tr!("Comportamento suspeito"),
        _ => tr!("Ameaça"),
    }
}
const DEFENDER: &str = r"ROOT\Microsoft\Windows\Defender";

unsafe fn av() -> Option<Av> {
    let v = ask(DEFENDER, "SELECT * FROM MSFT_MpComputerStatus").ok()?;
    let r = v.first()?;
    let date = |n: &str| stamp(&r.word(n));
    Some(Av {
        on: r.on("AntivirusEnabled"),
        live: r.on("RealTimeProtectionEnabled"),
        firm: r.on("IsTamperProtected"),
        age: r.num("AntivirusSignatureAge").unwrap_or(0).max(0) as u32,
        list: date("AntivirusSignatureLastUpdated"),
        quick: date("QuickScanEndTime"),
        full: date("FullScanEndTime"),
    })
}
/// Tudo o que o antivírus já achou, do mais novo para o mais velho.
unsafe fn threats() -> Vec<Threat> {
    let names: Vec<(String, String)> = ask(DEFENDER, "SELECT ThreatID, ThreatName FROM MSFT_MpThreat").unwrap_or_default().iter().map(|r| (r.word("ThreatID"), r.word("ThreatName"))).collect();
    let mut v: Vec<Threat> = ask(DEFENDER, "SELECT * FROM MSFT_MpThreatDetection")
        .unwrap_or_default()
        .iter()
        .map(|r| {
            let id = r.word("ThreatID");
            let mut files: Vec<String> = vec![];
            for f in r.words("Resources") {
                let p = place(&f).to_string();
                if !p.is_empty() && !files.contains(&p) {
                    files.push(p);
                }
            }
            Threat { name: names.iter().find(|n| n.0 == id).map(|n| n.1.clone()).unwrap_or_default(), id: r.word("DetectionID"), when: stamp(&r.word("InitialDetectionTime")), fate: fate(r.num("ThreatStatusID").unwrap_or(0)), files }
        })
        .collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.when));
    v
}
unsafe fn others() -> Result<Vec<(String, bool)>> {
    let l: IWSCProductList = CoCreateInstance(&WSCProductList, None, CLSCTX_INPROC_SERVER)?;
    l.Initialize(WSC_SECURITY_PROVIDER_ANTIVIRUS)?;
    let mut v = vec![];
    for i in 0..l.Count()?.max(0) as u32 {
        let p = l.get_Item(i)?;
        let name = p.ProductName()?.to_string();
        // O do Windows já é lido à parte.
        if !name.contains("Defender") && !v.iter().any(|x: &(String, bool)| x.0 == name) {
            v.push((name, p.ProductState()? == WSC_SECURITY_PRODUCT_STATE_ON));
        }
    }
    Ok(v)
}
unsafe fn wall() -> Result<[bool; 3]> {
    let p: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL)?;
    let on = |t| p.get_FirewallEnabled(t).map(|b| b.as_bool());
    Ok([on(NET_FW_PROFILE2_DOMAIN)?, on(NET_FW_PROFILE2_PRIVATE)?, on(NET_FW_PROFILE2_PUBLIC)?])
}
/// Liga o firewall nas três redes. Não há aqui como desligar.
pub fn wall_on() -> Result<()> {
    unsafe {
        let ready = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let set = || {
            let p: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_ALL)?;
            [NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC].into_iter().try_for_each(|t| p.put_FirewallEnabled(t, VARIANT_TRUE))
        };
        let r = set();
        if ready {
            CoUninitialize();
        }
        r
    }
}
fn reg(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)).is_ok().then_some(v) }
}
unsafe fn disk() -> Option<bool> {
    let c = std::env::var("SystemDrive").ok()?;
    let i: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!("{c}\\")), None).ok()?;
    let mut k = PROPERTYKEY::default();
    PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut k).ok()?;
    match i.GetInt32(&k).ok()? {
        1 | 3 | 6 => Some(true),
        // Desligada, saindo ou suspensa.
        2 | 4 | 5 => Some(false),
        _ => None,
    }
}
/// O serviço 2 é a integridade da memória.
unsafe fn core() -> Option<bool> {
    let v = ask(r"ROOT\Microsoft\Windows\DeviceGuard", "SELECT SecurityServicesRunning FROM Win32_DeviceGuard").ok()?;
    v.first().map(|r| r.nums("SecurityServicesRunning").contains(&2))
}
pub fn all() -> Care {
    if cfg!(debug_assertions) {
        return fake();
    }
    unsafe {
        let ready = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut t = TPM_DEVICE_INFO::default();
        let chip = (Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, &mut t as *mut _ as _) == 0).then_some(t.tpmVersion);
        let care = Care {
            av: av(),
            others: others().unwrap_or_default(),
            wall: wall().ok(),
            ask: reg(w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System"), w!("EnableLUA")).map(|n| n != 0),
            boot: reg(w!(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State"), w!("UEFISecureBootEnabled")).map(|n| n != 0),
            chip: Some(match chip {
                Some(TPM_VERSION_20) => 2,
                Some(_) => 1,
                None => 0,
            }),
            core: core(),
            disk: disk(),
            threats: threats(),
        };
        if ready {
            CoUninitialize();
        }
        care
    }
}
/// Para os testes, tudo inventado. `--ruim` mostra como fica quando algo falta.
pub fn fake() -> Care {
    let bad = std::env::args().any(|a| a == "--ruim");
    let ago = |h: u64| {
        let n = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
        ((n.dwHighDateTime as u64) << 32 | n.dwLowDateTime as u64) - h * 36_000_000_000
    };
    let t = |id: &str, name: &str, h, fate, file: &str| Threat { id: id.into(), name: name.into(), when: ago(h), fate, files: vec![file.into()] };
    let mut threats = vec![
        t("a", "Trojan:Win32/Exemplo.A!ml", 60, Fate::Held, r"C:\Exemplos\instalador.exe"),
        t("b", "PUA:Win32/Barrinha", 900, Fate::Gone, r"C:\Exemplos\barra-gratis.exe"),
        t("c", "Virus:DOS/EICAR_Test_File", 9000, Fate::Allowed, r"D:\Testes\eicar.com"),
    ];
    if bad {
        threats.insert(0, t("d", "Ransom:Win32/Exemplo.B", 1, Fate::Loose, r"C:\Exemplos\fotos.scr"));
    }
    Care {
        av: Some(Av { on: true, live: !bad, firm: !bad, age: if bad { 12 } else { 0 }, list: ago(if bad { 290 } else { 5 }), quick: ago(4), full: 0 }),
        others: vec![],
        wall: Some([true, true, !bad]),
        ask: Some(true),
        boot: Some(!bad),
        chip: Some(2),
        core: Some(!bad),
        disk: Some(false),
        threats,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn datas() {
        assert_eq!(stamp("20261227053515.000000-180"), stamp("20261227083515.000000+000"));
        assert_eq!(stamp("20260101000000.000000+000") - stamp("20251231235900.000000+000"), 600_000_000);
        assert_eq!((stamp("16010101000000.000000+000"), stamp(""), stamp("20261327053515.000000+000")), (0, 0, 0));
    }
    #[test]
    fn lugares() {
        assert_eq!(place(r"file:_C:\a b\x.exe"), r"C:\a b\x.exe");
        assert_eq!(place(r"webfile:_C:\x.exe|https://exemplo.com/x|pid:1"), r"C:\x.exe");
        assert_eq!(place("outra coisa"), "outra coisa");
    }
    #[test]
    fn tipos() {
        assert_eq!(kind("TrojanDropper:Win32/X"), kind("Trojan:Win32/X"));
        assert_ne!(kind("Virus:DOS/EICAR_Test_File"), kind("Novidade:X"));
        assert_eq!((fate(3), fate(5), fate(103), fate(1)), (Fate::Held, Fate::Allowed, Fate::Loose, Fate::Loose));
    }
    /// Só conta, sem dizer nada do que achou.
    #[test]
    #[ignore = "lê a proteção deste computador"]
    fn le_o_computador() {
        let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(ready.is_ok());
        let c = unsafe {
            Care { av: av(), others: others().unwrap(), wall: wall().ok(), disk: disk(), threats: threats(), core: core(), ..Default::default() }
        };
        println!("antivirus {:?}\noutros {} firewall {:?} disco {:?} memoria {:?}", c.av, c.others.len(), c.wall, c.disk, c.core);
        println!("achados {}, sem nome {}, sem data {}, sem lugar {}, soltos {}", c.threats.len(), c.threats.iter().filter(|t| t.name.is_empty()).count(), c.threats.iter().filter(|t| t.when == 0).count(), c.threats.iter().filter(|t| t.files.is_empty()).count(), c.threats.iter().filter(|t| t.fate == Fate::Loose).count());
    }
}
