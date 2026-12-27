//! O Registro: o do Windows e um inventado, em memória, para os testes e para a versão de teste.
use crate::value::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Registry::*;

/// Nome por extenso, nome curto.
pub const ROOTS: [(&str, &str); 5] = [("HKEY_CURRENT_USER", "HKCU"), ("HKEY_LOCAL_MACHINE", "HKLM"), ("HKEY_CLASSES_ROOT", "HKCR"), ("HKEY_USERS", "HKU"), ("HKEY_CURRENT_CONFIG", "HKCC")];

/// Uma chave: a raiz e o caminho depois dela. Maiúsculas não contam.
#[derive(Clone, Debug)]
pub struct Key {
    pub root: usize,
    pub path: String,
}
impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.root == o.root && (self.path == o.path || low(&self.path) == low(&o.path))
    }
}
pub fn low(s: &str) -> String {
    s.to_lowercase()
}
impl Key {
    pub fn root(root: usize) -> Key {
        Key { root, path: String::new() }
    }
    /// Aceita o nome curto ou por extenso, e o que os outros programas põem na frente.
    pub fn parse(s: &str) -> Option<Key> {
        let s = s.trim().trim_matches('"').trim();
        let s = s.strip_prefix("Microsoft.PowerShell.Core\\").unwrap_or(s);
        let s = s.strip_prefix("Registry::").unwrap_or(s);
        let s = s.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(s);
        let mut parts = s.split('\\').filter(|p| !p.is_empty()).peekable();
        if parts.peek().is_some_and(|p| ["computer", "computador", "este computador", "this pc"].contains(&low(p).as_str())) {
            parts.next();
        }
        let head = parts.next()?.trim().trim_end_matches(':');
        let root = ROOTS.iter().position(|r| r.0.eq_ignore_ascii_case(head) || r.1.eq_ignore_ascii_case(head))?;
        Some(Key { root, path: parts.collect::<Vec<_>>().join("\\") })
    }
    pub fn full(&self) -> String {
        let r = ROOTS[self.root].0;
        if self.path.is_empty() { r.into() } else { format!("{r}\\{}", self.path) }
    }
    pub fn name(&self) -> &str {
        if self.path.is_empty() { ROOTS[self.root].0 } else { self.path.rsplit('\\').next().unwrap_or("") }
    }
    pub fn parent(&self) -> Option<Key> {
        if self.path.is_empty() {
            return None;
        }
        Some(Key { root: self.root, path: self.path.rsplit_once('\\').map_or("", |p| p.0).into() })
    }
    pub fn join(&self, name: &str) -> Key {
        Key { root: self.root, path: if self.path.is_empty() { name.into() } else { format!("{}\\{name}", self.path) } }
    }
    /// Da raiz até esta, com as duas pontas.
    pub fn trail(&self) -> Vec<Key> {
        let mut v = vec![self.clone()];
        while let Some(p) = v.last().and_then(Key::parent) {
            v.push(p);
        }
        v.reverse();
        v
    }
    /// Se é esta mesma ou está dentro dela.
    pub fn within(&self, top: &Key) -> bool {
        let (a, b) = (low(&self.path), low(&top.path));
        self.root == top.root && (b.is_empty() || a == b || a.strip_prefix(&b).is_some_and(|r| r.starts_with('\\')))
    }
    /// Para guardar em conjuntos.
    pub fn id(&self) -> String {
        format!("{}\\{}", self.root, low(&self.path))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Val {
    /// Vazio é o valor padrão.
    pub name: String,
    pub kind: u32,
    pub data: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Oops {
    Denied,
    Missing,
    /// Já há uma chave com o nome novo.
    Exists,
    /// É um atalho para outra chave: apagar atingiria a outra.
    Link,
    /// Não cabe na memória reservada para desfazer.
    Big,
    /// Tudo voltou, menos a permissão própria de alguma chave.
    Guard,
    /// A cópia que se guarda antes de apagar não pôde ser gravada.
    Copy,
    Code(u32),
}
pub type Res<T> = std::result::Result<T, Oops>;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Full {
    pub link: bool,
    pub kids: Vec<String>,
    pub vals: Vec<Val>,
}

pub trait Reg: Send + Sync {
    /// O que há dentro; `vals` diz se os valores interessam.
    fn read(&self, k: &Key, vals: bool) -> Res<Full>;
    /// Se tem chaves dentro.
    fn deep(&self, k: &Key) -> Res<bool>;
    fn value(&self, k: &Key, name: &str) -> Res<Option<Val>>;
    /// Cria a chave e as que faltarem até ela.
    fn create(&self, k: &Key) -> Res<()>;
    /// Só apaga chave sem outras dentro.
    fn cut(&self, k: &Key) -> Res<()>;
    fn set(&self, k: &Key, v: &Val) -> Res<()>;
    fn unset(&self, k: &Key, name: &str) -> Res<()>;
    fn rename(&self, k: &Key, to: &str) -> Res<()>;
    /// Se a permissão deixa mudar o que há na chave, e se deixa apagá-la.
    fn may(&self, k: &Key, cut: bool) -> bool;
    /// Quem pode o quê na chave, como o Windows guarda.
    fn guard(&self, k: &Key) -> Option<Vec<u8>>;
    fn set_guard(&self, k: &Key, g: &[u8]) -> bool;
    /// Em `HKEY_USERS`, os nomes que repetem `HKEY_CURRENT_USER`.
    fn me(&self) -> Vec<String>;
    fn exists(&self, k: &Key) -> bool {
        !matches!(self.deep(k), Err(Oops::Missing | Oops::Code(_)))
    }
}
/// O de verdade só na versão final.
pub fn open() -> Arc<dyn Reg> {
    if cfg!(debug_assertions) { Arc::new(Fake::sample()) } else { Arc::new(Real) }
}

pub struct Real;
struct Held(HKEY);
impl Drop for Held {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}
fn check(e: WIN32_ERROR) -> Res<()> {
    match e {
        ERROR_SUCCESS => Ok(()),
        ERROR_ACCESS_DENIED => Err(Oops::Denied),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_KEY_DELETED => Err(Oops::Missing),
        ERROR_ALREADY_EXISTS => Err(Oops::Exists),
        e => Err(Oops::Code(e.0)),
    }
}
fn hive(k: &Key) -> HKEY {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_CLASSES_ROOT, HKEY_USERS, HKEY_CURRENT_CONFIG][k.root]
}
fn held(k: &Key, opt: u32, sam: REG_SAM_FLAGS) -> Res<Held> {
    let mut h = HKEY::default();
    check(unsafe { RegOpenKeyExW(hive(k), &HSTRING::from(&k.path), Some(opt), sam | KEY_WOW64_64KEY, &mut h) })?;
    Ok(Held(h))
}
/// A chave aberta para ler, e se ela é um atalho para outra.
fn look(k: &Key) -> Res<(Held, bool)> {
    if let Ok(h) = held(k, REG_OPTION_OPEN_LINK.0, KEY_READ) {
        let mut t = REG_VALUE_TYPE(0);
        let link = unsafe { RegQueryValueExW(h.0, w!("SymbolicLinkValue"), None, Some(&mut t), None, None) } == ERROR_SUCCESS && t == REG_LINK;
        if !link {
            return Ok((h, false));
        }
        return Ok((held(k, 0, KEY_READ)?, true));
    }
    Ok((held(k, 0, KEY_READ)?, false))
}
/// Numa versão de teste, só a chave dos testes pode mudar.
fn allowed(k: &Key) -> Res<()> {
    let test = Key { root: 0, path: "Software\\SmoothTesteReg".into() };
    if cfg!(debug_assertions) && !k.within(&test) { Err(Oops::Denied) } else { Ok(()) }
}
impl Reg for Real {
    fn read(&self, k: &Key, vals: bool) -> Res<Full> {
        let (h, link) = look(k)?;
        let mut f = Full { link, ..Default::default() };
        unsafe {
            let mut name = [0u16; 260];
            for i in 0.. {
                let mut n = name.len() as u32;
                if RegEnumKeyExW(h.0, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                    break;
                }
                f.kids.push(String::from_utf16_lossy(&name[..n as usize]));
            }
            if !vals {
                return Ok(f);
            }
            let (mut long, mut most) = (0, 0);
            let _ = RegQueryInfoKeyW(h.0, None, None, None, None, None, None, None, Some(&mut long), Some(&mut most), None, None);
            let (mut name, mut data) = (vec![0u16; long as usize + 2], vec![0u8; most as usize + 16]);
            let mut i = 0;
            loop {
                let (mut n, mut m, mut t) = (name.len() as u32, data.len() as u32, 0);
                match RegEnumValueW(h.0, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut t), Some(data.as_mut_ptr()), Some(&mut m)) {
                    ERROR_SUCCESS => f.vals.push(Val { name: String::from_utf16_lossy(&name[..n as usize]), kind: t, data: data[..m as usize].to_vec() }),
                    // Cresceu entre uma leitura e outra.
                    ERROR_MORE_DATA if name.len() < 40_000 || data.len() < m as usize => {
                        name.resize(40_000, 0);
                        data.resize(data.len().max(m as usize) + 64, 0);
                        continue;
                    }
                    _ => break,
                }
                i += 1;
            }
        }
        Ok(f)
    }
    fn deep(&self, k: &Key) -> Res<bool> {
        let h = held(k, 0, KEY_READ)?;
        let mut n = 0;
        check(unsafe { RegQueryInfoKeyW(h.0, None, None, None, Some(&mut n), None, None, None, None, None, None, None) })?;
        Ok(n > 0)
    }
    fn value(&self, k: &Key, name: &str) -> Res<Option<Val>> {
        let h = held(k, 0, KEY_READ)?;
        let s = HSTRING::from(name);
        let mut data = vec![];
        loop {
            let (mut t, mut n) = (REG_VALUE_TYPE(0), data.len() as u32);
            let to = if data.is_empty() { None } else { Some(data.as_mut_ptr()) };
            match unsafe { RegQueryValueExW(h.0, &s, None, Some(&mut t), to, Some(&mut n)) } {
                ERROR_FILE_NOT_FOUND => return Ok(None),
                ERROR_SUCCESS if n == 0 || to.is_some() => {
                    data.truncate(n as usize);
                    return Ok(Some(Val { name: name.into(), kind: t.0, data }));
                }
                ERROR_SUCCESS | ERROR_MORE_DATA => data.resize(n as usize, 0),
                e => check(e)?,
            }
        }
    }
    fn create(&self, k: &Key) -> Res<()> {
        allowed(k)?;
        let make = |opt| {
            let mut h = HKEY::default();
            let e = unsafe { RegCreateKeyExW(hive(k), &HSTRING::from(&k.path), None, PCWSTR::null(), opt, KEY_READ | KEY_WOW64_64KEY, None, &mut h, None) };
            if e == ERROR_SUCCESS {
                drop(Held(h));
            }
            e
        };
        // Dentro de uma chave que some ao desligar, as novas também têm que sumir.
        check(match make(REG_OPTION_NON_VOLATILE) {
            ERROR_CHILD_MUST_BE_VOLATILE => make(REG_OPTION_VOLATILE),
            e => e,
        })
    }
    fn cut(&self, k: &Key) -> Res<()> {
        allowed(k)?;
        if k.path.is_empty() {
            return Err(Oops::Denied);
        }
        check(unsafe { RegDeleteKeyExW(hive(k), &HSTRING::from(&k.path), KEY_WOW64_64KEY.0, None) })
    }
    fn set(&self, k: &Key, v: &Val) -> Res<()> {
        allowed(k)?;
        let h = held(k, 0, KEY_SET_VALUE)?;
        check(unsafe { RegSetValueExW(h.0, &HSTRING::from(&v.name), None, REG_VALUE_TYPE(v.kind), Some(&v.data)) })
    }
    fn unset(&self, k: &Key, name: &str) -> Res<()> {
        allowed(k)?;
        let h = held(k, 0, KEY_SET_VALUE)?;
        check(unsafe { RegDeleteValueW(h.0, &HSTRING::from(name)) })
    }
    fn rename(&self, k: &Key, to: &str) -> Res<()> {
        allowed(k)?;
        let up = k.parent().ok_or(Oops::Denied)?;
        if low(to) != low(k.name()) && self.exists(&up.join(to)) {
            return Err(Oops::Exists);
        }
        let h = held(&up, 0, KEY_READ | KEY_WRITE)?;
        check(unsafe { RegRenameKey(h.0, &HSTRING::from(k.name()), &HSTRING::from(to)) })
    }
    fn may(&self, k: &Key, cut: bool) -> bool {
        held(k, 0, if cut { REG_SAM_FLAGS(DELETE_RIGHT) } else { KEY_SET_VALUE | KEY_CREATE_SUB_KEY }).is_ok()
    }
    fn guard(&self, k: &Key) -> Option<Vec<u8>> {
        let h = held(k, 0, KEY_READ).ok()?;
        unsafe {
            let mut n = 0;
            let _ = RegGetKeySecurity(h.0, DACL_SECURITY_INFORMATION, None, &mut n);
            // Alinhado como o Windows espera; a sobra no fim não atrapalha.
            let mut b = vec![0u64; (n as usize).div_ceil(8).max(1)];
            n = b.len() as u32 * 8;
            let sd = PSECURITY_DESCRIPTOR(b.as_mut_ptr() as _);
            check(RegGetKeySecurity(h.0, DACL_SECURITY_INFORMATION, Some(sd), &mut n)).ok()?;
            Some(b.iter().flat_map(|x| x.to_le_bytes()).collect())
        }
    }
    fn set_guard(&self, k: &Key, g: &[u8]) -> bool {
        const WRITE_DAC: u32 = 0x40000;
        let mut b: Vec<u64> = g.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or_default())).collect();
        allowed(k).is_ok() && held(k, 0, REG_SAM_FLAGS(WRITE_DAC)).is_ok_and(|h| unsafe { RegSetKeySecurity(h.0, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR(b.as_mut_ptr() as _)) } == ERROR_SUCCESS)
    }
    fn me(&self) -> Vec<String> {
        use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        unsafe {
            let mut t = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
                return vec![];
            }
            let mut b = [0u64; 32];
            let mut n = 0;
            let ok = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as _), size_of_val(&b) as u32, &mut n).is_ok();
            let _ = CloseHandle(t);
            let mut s = PWSTR::null();
            if !ok || ConvertSidToStringSidW((*(b.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s).is_err() {
                return vec![];
            }
            let sid = s.to_string().unwrap_or_default();
            LocalFree(Some(HLOCAL(s.0 as _)));
            vec![format!("{sid}_Classes"), sid]
        }
    }
}
const DELETE_RIGHT: u32 = 0x10000;

#[derive(Default, Clone)]
struct Node {
    name: String,
    kids: BTreeMap<String, Node>,
    vals: Vec<Val>,
    /// Não deixa ler; não deixa mudar, nem o que está dentro; é atalho.
    shut: bool,
    fixed: bool,
    link: bool,
}
pub struct Fake(Mutex<Node>);
impl Fake {
    pub fn empty() -> Fake {
        let kids = ROOTS.iter().map(|r| (low(r.0), Node { name: r.0.into(), ..Default::default() })).collect();
        Fake(Mutex::new(Node { kids, ..Default::default() }))
    }
    fn on<T>(&self, k: &Key, write: bool, f: impl FnOnce(&mut Node) -> Res<T>) -> Res<T> {
        let mut top = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = &mut *top;
        let mut fixed = false;
        for p in k.full().split('\\') {
            n = n.kids.get_mut(&low(p)).ok_or(Oops::Missing)?;
            fixed |= n.fixed;
        }
        if n.shut || write && fixed { Err(Oops::Denied) } else { f(n) }
    }
    /// Como a chave se comporta: fechada para ler, para mudar, ou atalho.
    fn mark(&self, k: &str, shut: bool, fixed: bool, link: bool) {
        let k = Key::parse(k).expect("chave de exemplo");
        let _ = self.on(&k, false, |n| {
            (n.shut, n.fixed, n.link) = (shut, fixed, link);
            Ok(())
        });
    }
    #[cfg(test)]
    pub fn lock(&self, k: &str, shut: bool) {
        self.mark(k, shut, !shut, false);
    }
    #[cfg(test)]
    pub fn point(&self, k: &str) {
        self.mark(k, false, false, true);
    }
    pub fn fill(&self, k: &str, vals: &[(&str, u32, &str)]) {
        let k = Key::parse(k).expect("chave de exemplo");
        let _ = self.create(&k);
        for (name, kind, s) in vals {
            let data = match *kind {
                DWORD => (s.parse::<u32>().unwrap_or(0)).to_le_bytes().to_vec(),
                QWORD => (s.parse::<u64>().unwrap_or(0)).to_le_bytes().to_vec(),
                BINARY => s.bytes().cycle().take(s.len() * 3).collect(),
                MULTI => pack_many(s),
                _ => pack(s),
            };
            let _ = self.set(&k, &Val { name: name.to_string(), kind: *kind, data });
        }
    }
    /// Um computador que não existe.
    pub fn sample() -> Fake {
        let f = Fake::empty();
        let win = "Software\\Microsoft\\Windows\\CurrentVersion";
        f.fill("HKCU\\Console", &[("ColorTable00", DWORD, "789516"), ("CursorSize", DWORD, "25"), ("FaceName", SZ, "Consolas"), ("FontSize", DWORD, "1048576")]);
        f.fill("HKCU\\Control Panel\\Desktop", &[("CursorBlinkRate", SZ, "530"), ("DragFullWindows", SZ, "1"), ("PreferredUILanguages", MULTI, "pt-BR\nen-US"), ("UserPreferencesMask", BINARY, "abcdefgh"), ("WallPaper", SZ, "C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg"), ("WheelScrollLines", SZ, "3")]);
        f.fill("HKCU\\Control Panel\\Keyboard", &[("KeyboardDelay", SZ, "1"), ("KeyboardSpeed", SZ, "31")]);
        f.fill("HKCU\\Control Panel\\Mouse", &[("DoubleClickSpeed", SZ, "500"), ("MouseSensitivity", SZ, "10")]);
        f.fill("HKCU\\Environment", &[("Path", EXPAND, "%USERPROFILE%\\AppData\\Local\\Microsoft\\WindowsApps;"), ("TEMP", EXPAND, "%USERPROFILE%\\AppData\\Local\\Temp"), ("TMP", EXPAND, "%USERPROFILE%\\AppData\\Local\\Temp")]);
        f.fill("HKCU\\Software\\Exemplo\\Editor", &[("", SZ, "Editor de exemplo"), ("Aberturas", DWORD, "42"), ("Bytes lidos", QWORD, "81985529216486895"), ("Pasta", EXPAND, "%APPDATA%\\Exemplo"), ("Recentes", MULTI, "carta.txt\nlista de compras.txt\nroteiro.txt"), ("Janela", BINARY, "Smooth Registry "), ("Tema", SZ, "escuro")]);
        f.fill("HKCU\\Software\\Exemplo\\Editor\\Atalhos", &[("Abrir", SZ, "Ctrl+O"), ("Salvar", SZ, "Ctrl+S")]);
        f.fill("HKCU\\Software\\Exemplo\\Editor\\Janelas\\Principal", &[("Altura", DWORD, "700"), ("Largura", DWORD, "1080")]);
        f.fill(&format!("HKCU\\{win}\\Run"), &[("Exemplo", SZ, "\"C:\\Program Files\\Exemplo\\editor.exe\" --fundo")]);
        f.fill(&format!("HKCU\\{win}\\Explorer\\Advanced"), &[("Hidden", DWORD, "1"), ("HideFileExt", DWORD, "0"), ("TaskbarAl", DWORD, "1")]);
        f.fill(&format!("HKCU\\{win}\\Themes\\Personalize"), &[("AppsUseLightTheme", DWORD, "0"), ("EnableTransparency", DWORD, "1")]);
        f.fill("HKLM\\HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", &[("ProcessorNameString", SZ, "Processador de exemplo"), ("~MHz", DWORD, "3200")]);
        f.fill("HKLM\\SAM", &[]);
        f.fill("HKLM\\SECURITY", &[]);
        f.fill("HKLM\\SOFTWARE", &[]);
        f.fill(&format!("HKLM\\{win}\\Run"), &[("Som", EXPAND, "%windir%\\system32\\som.exe")]);
        f.fill("HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", &[("CurrentBuild", SZ, "26300"), ("ProductName", SZ, "Windows de exemplo"), ("InstallDate", DWORD, "1735689600")]);
        for s in ["Dhcp", "Dnscache", "Schedule", "Spooler", "Themes", "W32Time"] {
            f.fill(&format!("HKLM\\SYSTEM\\CurrentControlSet\\Services\\{s}"), &[("DisplayName", SZ, s), ("ImagePath", EXPAND, "%SystemRoot%\\system32\\svchost.exe -k exemplo"), ("Start", DWORD, "2"), ("DependOnService", MULTI, "RpcSs\nTcpip")]);
        }
        f.mark("HKLM\\SYSTEM\\CurrentControlSet", false, false, true);
        for (a, b) in ('a'..='z').flat_map(|a| ('a'..='z').map(move |b| (a, b))) {
            for c in ["1", "q", "x", "z"] {
                f.fill(&format!("HKCR\\.{a}{b}{c}"), &[("", SZ, &format!("{a}{b}{c}file"))]);
            }
        }
        for i in 0..3000u32 {
            f.fill(&format!("HKCR\\CLSID\\{{{:08X}-0000-1000-8000-00AA00389B71}}", i.wrapping_mul(2_654_435_761)), &[("", SZ, &format!("Componente {i}"))]);
        }
        f.fill("HKU\\.DEFAULT\\Environment", &[("TEMP", EXPAND, "%USERPROFILE%\\AppData\\Local\\Temp")]);
        f.fill("HKU\\S-1-5-18", &[]);
        f.fill("HKCC\\System\\CurrentControlSet\\Control", &[]);
        f.mark("HKLM\\SAM", true, true, false);
        f.mark("HKLM\\SECURITY", true, true, false);
        f.mark("HKLM", false, true, false);
        f
    }
}
impl Reg for Fake {
    fn read(&self, k: &Key, vals: bool) -> Res<Full> {
        self.on(k, false, |n| Ok(Full { link: n.link, kids: n.kids.values().map(|c| c.name.clone()).collect(), vals: if vals { n.vals.clone() } else { vec![] } }))
    }
    fn deep(&self, k: &Key) -> Res<bool> {
        self.on(k, false, |n| Ok(!n.kids.is_empty()))
    }
    fn value(&self, k: &Key, name: &str) -> Res<Option<Val>> {
        self.on(k, false, |n| Ok(n.vals.iter().find(|v| low(&v.name) == low(name)).cloned()))
    }
    fn create(&self, k: &Key) -> Res<()> {
        for k in k.trail().into_iter().skip(1) {
            let name = k.name().to_string();
            if !self.exists(&k) {
                self.on(&k.parent().ok_or(Oops::Denied)?, true, |n| {
                    n.kids.insert(low(&name), Node { name, ..Default::default() });
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
    fn cut(&self, k: &Key) -> Res<()> {
        self.on(k, true, |n| if n.kids.is_empty() { Ok(()) } else { Err(Oops::Denied) })?;
        self.on(&k.parent().ok_or(Oops::Denied)?, true, |n| n.kids.remove(&low(k.name())).map(|_| ()).ok_or(Oops::Missing))
    }
    fn set(&self, k: &Key, v: &Val) -> Res<()> {
        self.on(k, true, |n| {
            match n.vals.iter_mut().find(|o| low(&o.name) == low(&v.name)) {
                Some(o) => (o.kind, o.data) = (v.kind, v.data.clone()),
                None => n.vals.push(v.clone()),
            }
            Ok(())
        })
    }
    fn unset(&self, k: &Key, name: &str) -> Res<()> {
        self.on(k, true, |n| {
            let had = n.vals.len();
            n.vals.retain(|v| low(&v.name) != low(name));
            if n.vals.len() < had { Ok(()) } else { Err(Oops::Missing) }
        })
    }
    fn rename(&self, k: &Key, to: &str) -> Res<()> {
        self.on(k, true, |_| Ok(()))?;
        self.on(&k.parent().ok_or(Oops::Denied)?, true, |n| {
            if low(to) != low(k.name()) && n.kids.contains_key(&low(to)) {
                return Err(Oops::Exists);
            }
            let mut c = n.kids.remove(&low(k.name())).ok_or(Oops::Missing)?;
            c.name = to.into();
            n.kids.insert(low(to), c);
            Ok(())
        })
    }
    fn may(&self, k: &Key, _: bool) -> bool {
        self.on(k, true, |_| Ok(())).is_ok()
    }
    fn guard(&self, _: &Key) -> Option<Vec<u8>> {
        None
    }
    fn set_guard(&self, _: &Key, _: &[u8]) -> bool {
        true
    }
    fn me(&self) -> Vec<String> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caminhos() {
        let k = |s: &str| Key::parse(s).map(|k| k.full());
        let run = Some("HKEY_CURRENT_USER\\Software\\Run".to_string());
        for s in ["HKCU\\Software\\Run", "hkcu\\\\Software\\\\Run\\", "Computer\\HKEY_CURRENT_USER\\Software\\Run", "Computador\\HKEY_CURRENT_USER\\Software\\Run", " \"HKCU:\\Software\\Run\" ", "[HKEY_CURRENT_USER\\Software\\Run]", "Registry::HKEY_CURRENT_USER\\Software\\Run", "Microsoft.PowerShell.Core\\Registry::HKEY_CURRENT_USER\\Software\\Run"] {
            assert_eq!(k(s), run, "{s}");
        }
        assert_eq!(k("HKLM"), Some("HKEY_LOCAL_MACHINE".into()));
        assert_eq!((k("C:\\Windows"), k(""), k("Computer")), (None, None, None));
        let a = Key::parse("HKCU\\A\\B").unwrap();
        assert!(a.within(&Key::parse("hkcu\\a").unwrap()) && !a.within(&Key::parse("HKCU\\A\\B\\C").unwrap()) && !Key::parse("HKCU\\AB").unwrap().within(&Key::parse("HKCU\\A").unwrap()));
        assert_eq!(a.trail().len(), 3);
        assert_eq!((a.name(), a.parent().unwrap().name()), ("B", "A"));
        assert_eq!(Key::root(1).parent(), None);
        // Uma chave com barra comum no nome continua uma só.
        assert_eq!(Key::parse("HKCR\\MIME\\text/plain").unwrap().name(), "text/plain");
    }
    #[test]
    fn exemplo_tem_de_tudo() {
        let f = Fake::sample();
        let k = |s| Key::parse(s).unwrap();
        assert!(f.read(&k("HKCR"), false).unwrap().kids.len() > 2500);
        assert_eq!(f.read(&k("HKLM\\SAM"), true), Err(Oops::Denied));
        assert!(f.exists(&k("HKLM\\SAM")) && !f.exists(&k("HKLM\\Nada")));
        assert_eq!(f.create(&k("HKLM\\SOFTWARE\\Novo")), Err(Oops::Denied));
        assert!(f.read(&k("HKLM\\SYSTEM\\CurrentControlSet"), false).unwrap().link);
        assert_eq!(f.create(&k("HKCU\\software\\exemplo\\Novo")), Ok(()));
        assert!(f.exists(&k("HKCU\\Software\\Exemplo\\novo")));
    }
}
