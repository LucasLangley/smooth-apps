//! Os desenhos do ponteiro: os conjuntos do Windows, os que a pessoa trouxe, e cada um em separado.
use crate::sys::{from_wide, string, values, write, REAL};
use smooth_base::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::WindowsAndMessaging::*;

const CURSORS: &str = r"Control Panel\Cursors";
/// Os que vêm com o Windows, para todos.
const THEIRS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\Cursors\Schemes";
/// Os desta conta.
const MINE: &str = r"Control Panel\Cursors\Schemes";
/// O que o Windows usa quando ninguém mexeu.
pub const OWN: &str = "Windows Aero";
/// Cada ponteiro, na ordem em que os conjuntos guardam: o nome no registro e o que os pacotes
/// costumam dar ao arquivo.
const PARTS: [(&str, &str); 17] = [
    ("Arrow", "Normal Select"),
    ("Help", "Help Select"),
    ("AppStarting", "Working in Background"),
    ("Wait", "Busy"),
    ("Crosshair", "Precision Select"),
    ("IBeam", "Text Select"),
    ("NWPen", "Handwriting"),
    ("No", "Unavailable"),
    ("SizeNS", "Vertical Resize"),
    ("SizeWE", "Horizontal Resize"),
    ("SizeNWSE", "Diagonal Resize 1"),
    ("SizeNESW", "Diagonal Resize 2"),
    ("SizeAll", "Move"),
    ("UpArrow", "Alternate Select"),
    ("Hand", "Link Select"),
    ("Pin", "Location Select"),
    ("Person", "Person Select"),
];
pub const COUNT: usize = PARTS.len();
/// O nome de cada um no registro e nos temas.
pub fn keys() -> [&'static str; COUNT] {
    PARTS.map(|p| p.0)
}
pub fn names() -> [&'static str; COUNT] {
    [
        tr!("Normal"),
        tr!("Ajuda"),
        tr!("Trabalhando, mas dá para usar"),
        tr!("Ocupado"),
        tr!("Precisão"),
        tr!("Em cima de um texto"),
        tr!("Escrever à mão"),
        tr!("Não pode"),
        tr!("Esticar para cima e para baixo"),
        tr!("Esticar para os lados"),
        tr!("Esticar em diagonal, para a direita"),
        tr!("Esticar em diagonal, para a esquerda"),
        tr!("Mover"),
        tr!("Alternativo"),
        tr!("Em cima de um link"),
        tr!("Um lugar"),
        tr!("Uma pessoa"),
    ]
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Set {
    pub id: String,
    pub name: String,
    /// Da pessoa: dá para apagar.
    pub mine: bool,
    /// Como estão no registro, com `%SystemRoot%` e tudo.
    files: Vec<String>,
}
pub fn full(s: &str) -> String {
    let mut b = [0u16; 1024];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut b)) };
    if n == 0 || n > 1024 { s.into() } else { from_wide(&b) }
}
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn text(b: &[u8]) -> String {
    from_wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}
/// Um conjunto como o registro guarda: os arquivos com vírgula, e às vezes o nome no idioma do
/// Windows no fim, como `@…\main.cpl,-1020`.
fn split(id: &str, s: &str, mine: bool) -> Set {
    let v: Vec<&str> = s.split(',').map(str::trim).collect();
    let mut name = if mine && id == PAINTED { tr!("De uma cor só").to_string() } else { id.to_string() };
    if let (Some(a), Some(b)) = (v.get(COUNT).filter(|s| s.starts_with('@')), v.get(COUNT + 1)) {
        let mut out = [0u16; 260];
        if unsafe { SHLoadIndirectString(&HSTRING::from(format!("{},{b}", full(a))), &mut out, None) }.is_ok() {
            name = Some(from_wide(&out)).filter(|s| !s.is_empty()).unwrap_or(name);
        }
    }
    Set { id: id.into(), name, mine, files: (0..COUNT).map(|i| v.get(i).filter(|s| !s.starts_with('@')).unwrap_or(&"").to_string()).collect() }
}
pub fn sets() -> Vec<Set> {
    let read = |root, key, mine| values(root, key).into_iter().filter(|v| !v.0.is_empty()).map(move |(id, b)| split(&id, &text(&b), mine)).collect::<Vec<_>>();
    let mut v = read(HKEY_LOCAL_MACHINE, THEIRS, false);
    v.sort_by_key(|s| (s.id != OWN, s.name.to_lowercase()));
    // Os que a pessoa trouxe não aparecem na versão de teste.
    if REAL {
        let mut own = read(HKEY_CURRENT_USER, MINE, true);
        own.sort_by_key(|s| s.name.to_lowercase());
        v.splice(0..0, own);
    }
    v
}
/// O arquivo de cada ponteiro agora. Vazio é o desenho que o Windows tem por dentro.
pub fn now() -> Vec<String> {
    if !REAL {
        return sets().iter().find(|s| s.id == OWN).map(|s| s.paths()).unwrap_or(vec![String::new(); COUNT]);
    }
    let all: HashMap<String, Vec<u8>> = values(HKEY_CURRENT_USER, CURSORS).into_iter().collect();
    PARTS.iter().map(|p| all.get(p.0).map(|b| full(&text(b))).unwrap_or_default()).collect()
}
/// O conjunto em uso, se nada nele foi trocado depois.
pub fn which(now: &[String], all: &[Set]) -> Option<usize> {
    // Os dois últimos são mais novos: numa conta que nunca mexeu nos ponteiros eles nem estão no registro.
    let fits = |s: &Set| s.files.iter().zip(now).enumerate().all(|(i, (a, b))| full(a).eq_ignore_ascii_case(b) || b.is_empty() && i >= COUNT - 2);
    let id = if REAL { string(HKEY_CURRENT_USER, CURSORS, "").unwrap_or_default() } else { OWN.into() };
    all.iter().position(|s| s.id == id && fits(s)).or_else(|| all.iter().position(fits))
}
fn store(i: usize, file: &str) -> Result<()> {
    write(HKEY_CURRENT_USER, CURSORS, PARTS[i].0, REG_EXPAND_SZ, &wide(file))
}
/// Faz valer na hora.
fn wake() -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SPIF_SENDCHANGE) }
}
pub fn wear(s: &Set) -> Result<()> {
    for (i, f) in s.files.iter().enumerate() {
        store(i, f)?;
    }
    write(HKEY_CURRENT_USER, CURSORS, "", REG_SZ, &wide(&s.id))?;
    write(HKEY_CURRENT_USER, CURSORS, "Scheme Source", REG_DWORD, &(if s.id.is_empty() { 0u32 } else if s.mine { 1 } else { 2 }).to_le_bytes())?;
    wake()
}
/// Troca um só. Sem arquivo, volta o do Windows.
pub fn swap(i: usize, file: Option<&Path>) -> Result<String> {
    let f = match file {
        Some(p) if good(p) => p.to_string_lossy().into_owned(),
        Some(_) => return Err(E_INVALIDARG.into()),
        None => sets().iter().find(|s| s.id == OWN).and_then(|s| s.files.get(i).cloned()).unwrap_or_default(),
    };
    store(i, &f)?;
    write(HKEY_CURRENT_USER, CURSORS, "", REG_SZ, &wide(""))?;
    write(HKEY_CURRENT_USER, CURSORS, "Scheme Source", REG_DWORD, &0u32.to_le_bytes())?;
    wake()?;
    Ok(full(&f))
}
/// Se é mesmo um ponteiro, pelo que tem dentro, e de um tamanho que faz sentido.
pub fn good(p: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(p) else { return false };
    let long = f.metadata().is_ok_and(|m| m.is_file() && m.len() <= 20 << 20);
    let mut b = [0u8; 12];
    long && f.read_exact(&mut b).is_ok() && (b[..4] == [0, 0, 2, 0] && b[4] > 0 || &b[..4] == b"RIFF" && &b[8..] == b"ACON")
}
impl Set {
    pub fn paths(&self) -> Vec<String> {
        self.files.iter().map(|f| full(f)).collect()
    }
}
/// O conjunto que tem estes arquivos, ou um sem nome só com eles.
pub fn from(files: &[String]) -> Set {
    let all = sets();
    let same = |s: &&Set| s.paths().iter().zip(files).enumerate().all(|(i, (a, b))| a.eq_ignore_ascii_case(b) || b.is_empty() && i >= COUNT - 2);
    all.iter().find(same).cloned().unwrap_or_else(|| Set { files: files.to_vec(), mine: true, ..Default::default() })
}
/// O arquivo que o Windows usaria para este.
pub fn theirs(i: usize, all: &[Set]) -> String {
    all.iter().find(|s| s.id == OWN).and_then(|s| s.files.get(i)).map(|f| full(f)).unwrap_or_default()
}
/// O desenho de um ponteiro num quadrado de `n` pontos. O Windows não faz miniatura deles.
pub fn picture(p: &Path, n: u32) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::*;
    if !good(p) {
        return None;
    }
    unsafe {
        let c = LoadImageW(None, &HSTRING::from(p), IMAGE_CURSOR, n as i32, n as i32, LR_LOADFROMFILE).ok()?;
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: n as i32, biHeight: -(n as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        // Em cima do preto e do branco: a diferença diz quanto de cada ponto é transparente, tenha o
        // arquivo transparência de verdade ou só uma máscara.
        let on = |back: u8| {
            let mut bits = std::ptr::null_mut();
            let b = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, b.into());
            let px = std::slice::from_raw_parts_mut(bits as *mut u8, (n * n * 4) as usize);
            px.fill(back);
            let r = DrawIconEx(dc, 0, 0, HICON(c.0), n as i32, n as i32, 0, None, DI_NORMAL);
            let _ = GdiFlush();
            let v = px.to_vec();
            SelectObject(dc, old);
            let _ = DeleteObject(b.into());
            r.ok().map(|_| v)
        };
        let both = on(0).zip(on(255));
        let _ = DeleteDC(dc);
        let _ = DestroyCursor(HCURSOR(c.0));
        let (black, white) = both?;
        let mut out = black.clone();
        for (o, w) in out.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
            let clear = (0..3).map(|i| w[i].saturating_sub(o[i])).max().unwrap_or(0);
            o[3] = 255 - clear;
            (0..3).for_each(|i| o[i] = o[i].min(o[3]));
        }
        Some(center(&out, n as usize))
    }
}
/// O desenho no meio do quadrado: nos arquivos ele fica encostado num canto.
fn center(px: &[u8], n: usize) -> Vec<u8> {
    let full: Vec<_> = (0..n * n).filter(|i| px[i * 4 + 3] > 8).map(|i| (i % n, i / n)).collect();
    let ends = |v: &dyn Fn(&(usize, usize)) -> usize| full.iter().map(v).min().zip(full.iter().map(v).max());
    let (Some((x0, x1)), Some((y0, y1))) = (ends(&|p| p.0), ends(&|p| p.1)) else { return px.to_vec() };
    let (dx, dy) = ((n - 1 - (x1 - x0)) / 2, (n - 1 - (y1 - y0)) / 2);
    let mut out = vec![0; px.len()];
    for (x, y) in full {
        let (from, to) = ((y * n + x) * 4, ((y - y0 + dy) * n + x - x0 + dx) * 4);
        out[to..to + 4].copy_from_slice(&px[from..from + 4]);
    }
    out
}

/// O texto de um `.inf`, que pode vir em UTF-16.
pub fn decode(b: &[u8]) -> String {
    match b {
        [0xff, 0xfe, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xef, 0xbb, 0xbf, r @ ..] => String::from_utf8_lossy(r).into_owned(),
        _ => String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|c| *c as char).collect()),
    }
}
/// Os pedaços de uma linha separados por vírgula; entre aspas a vírgula não separa.
fn fields(l: &str) -> Vec<String> {
    let (mut v, mut quoted) = (vec![String::new()], false);
    for c in l.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => v.push(String::new()),
            _ => v.last_mut().unwrap().push(c),
        }
    }
    v.into_iter().map(|s| s.trim().to_string()).collect()
}
/// O nome do conjunto e os arquivos, na ordem, como um pacote de ponteiros os descreve. Nada dele é
/// executado: só se leem os nomes.
fn recipe(s: &str) -> Option<(String, Vec<String>)> {
    let mut words = HashMap::new();
    let mut inside = false;
    for l in s.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l.to_ascii_lowercase().starts_with("[strings");
        } else if let Some((k, v)) = l.split_once('=').filter(|_| inside && !l.starts_with(';')) {
            words.entry(k.trim().to_lowercase()).or_insert_with(|| fields(v).into_iter().next().unwrap_or_default());
        }
    }
    let fill = |s: &str| {
        let mut out = String::new();
        // Os pedaços ímpares estão entre dois sinais de porcentagem.
        for (i, p) in s.split('%').enumerate() {
            out += if i % 2 == 0 { p } else { words.get(&p.to_lowercase()).map_or("", String::as_str) };
        }
        out
    };
    let l = s.lines().map(str::trim).find(|l| !l.starts_with(';') && l.to_ascii_lowercase().contains(r"control panel\cursors\schemes"))?;
    let f = fields(l);
    let files = f.get(4)?.split(',').map(|s| fill(s).trim().rsplit(['\\', '/']).next().unwrap_or_default().to_string()).take(COUNT).collect();
    Some((fill(f.get(2)?).trim().to_string(), files))
}
/// Dos arquivos de uma pasta, qual é cada ponteiro, pelo nome que costumam ter.
fn guess(all: &[PathBuf]) -> Vec<Option<PathBuf>> {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    PARTS.iter().map(|(a, b)| all.iter().find(|p| p.file_stem().is_some_and(|s| [plain(a), plain(b)].contains(&plain(&s.to_string_lossy())))).cloned()).collect()
}
/// Onde ficam os que a pessoa trouxe: o pacote pode ser apagado depois.
fn home() -> Option<PathBuf> {
    if !REAL {
        return Some(std::env::temp_dir().join("smooth-ponteiros-teste"));
    }
    Some(smooth_base::shell::folder("Smooth Settings")?.join("ponteiros"))
}
/// Acha os ponteiros de um pacote a partir de um arquivo dele: o `.inf`, ou qualquer desenho.
fn pack(from: &Path) -> Option<(String, Vec<Option<PathBuf>>)> {
    let dir = from.parent()?;
    let all: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).take(2000).collect();
    let kind = |p: &Path, k: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(k));
    let inf = if kind(from, "inf") { Some(from.to_path_buf()) } else { all.iter().find(|p| kind(p, "inf")).cloned() };
    let read = inf.filter(|p| p.metadata().is_ok_and(|m| m.len() < 1 << 20)).and_then(|p| recipe(&decode(&std::fs::read(p).ok()?)));
    let (name, files) = match read {
        // Só vale arquivo que esteja junto do pacote, seja qual for o caminho escrito nele.
        Some((n, f)) => (n, (0..COUNT).map(|i| f.get(i).filter(|s| !s.is_empty()).and_then(|s| all.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(s))).cloned())).collect()),
        None => (String::new(), guess(&all)),
    };
    let files: Vec<_> = files.into_iter().map(|f: Option<PathBuf>| f.filter(|p| good(p))).collect();
    let name = if name.is_empty() { dir.file_name()?.to_string_lossy().into_owned() } else { name };
    // No registro a vírgula separa os arquivos, e o nome vira pasta.
    let name: String = name.chars().filter(|c| !c.is_control() && !r#"\/:*?"<>|,%"#.contains(*c)).take(60).collect();
    let name = name.trim().trim_end_matches('.').to_string();
    // Este lugar é dos pintados por nós.
    let name = if name.eq_ignore_ascii_case(PAINTED) { format!("{name} 2") } else { name };
    // Sem o ponteiro normal não é um conjunto.
    (files[0].is_some() && !name.is_empty()).then_some((name, files))
}
fn bring_to(from: &Path, home: &Path) -> Result<Set> {
    let io = |e: std::io::Error| Error::from(HRESULT::from_win32(e.raw_os_error().unwrap_or(5) as u32));
    let (name, files) = pack(from).ok_or_else(|| Error::from(ERROR_FILE_NOT_FOUND))?;
    let dir = home.join(&name);
    std::fs::create_dir_all(&dir).map_err(io)?;
    let mut out = vec![];
    for (i, f) in files.iter().enumerate() {
        out.push(match f {
            Some(f) => {
                let ext = if std::fs::read(f).map_err(io)?.starts_with(b"RIFF") { "ani" } else { "cur" };
                let to = dir.join(format!("{}.{ext}", PARTS[i].0));
                std::fs::copy(f, &to).map_err(io)?;
                to.to_string_lossy().into_owned()
            }
            None => String::new(),
        });
    }
    Ok(Set { id: name.clone(), name, mine: true, files: out })
}
/// Traz um pacote para a lista. Demora um pouco: copia os arquivos.
pub fn bring(from: &Path) -> Result<Set> {
    if !REAL {
        let (name, _) = pack(from).ok_or_else(|| Error::from(ERROR_FILE_NOT_FOUND))?;
        return Ok(Set { id: name.clone(), name, mine: true, files: vec![String::new(); COUNT] });
    }
    let s = bring_to(from, &home().ok_or_else(|| Error::from(E_FAIL))?)?;
    write(HKEY_CURRENT_USER, MINE, &s.id, REG_EXPAND_SZ, &wide(&s.files.join(",")))?;
    Ok(s)
}

// O ponteiro da cor que a pessoa quiser.

/// As sugestões; qualquer outra se escreve.
pub const INKS: [u32; 12] = [0xffd000, 0xff8c00, 0xff3b30, 0xff2d92, 0xc44dff, 0x7a5cff, 0x2f80ff, 0x00b7ff, 0x00d5c8, 0x2ecc40, 0x9be000, 0x8e8e93];
/// O conjunto pintado, no registro e na pasta.
const PAINTED: &str = "Smooth";

/// A cor do primeiro destes, se fomos nós que pintamos: está no nome do arquivo.
pub fn color(now: &[String]) -> Option<u32> {
    let p = Path::new(now.first()?);
    (p.parent()?.file_name()? == PAINTED).then_some(())?;
    u32::from_str_radix(p.file_stem()?.to_str()?.split_once('-')?.1, 16).ok()
}
/// A cor de um ponto. O branco do desenho vira a cor, e o preto, o contorno; o que já é colorido,
/// como o anel de espera, continua como é. `dark`: neste desenho o miolo é que é preto.
fn dye(p: [u8; 3], c: u32, dark: bool) -> [u8; 3] {
    let (lo, hi) = (*p.iter().min().unwrap(), *p.iter().max().unwrap());
    if hi - lo > 60 {
        return p;
    }
    let fill = [c >> 16, c >> 8, c].map(|v| (v & 0xff) as f32);
    let light = fill[0] * 0.299 + fill[1] * 0.587 + fill[2] * 0.114;
    // Uma cor escura precisa de um contorno claro para aparecer.
    let edge = if light > 90.0 { 0.0 } else { 255.0 };
    let l = (hi as f32 + lo as f32) / 510.0;
    let l = if dark { 1.0 - l } else { l };
    fill.map(|f| (edge + (f - edge) * l).round() as u8)
}
fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}
fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
/// Um `.cur` com cada tamanho dele pintado, sempre em 32 bits.
fn dye_cur(b: &[u8], c: u32, dark: bool) -> Option<Vec<u8>> {
    let n = u16_at(b, 4).filter(|n| (1..=32).contains(n))?;
    let (mut dir, mut data) = (b.get(..6)?.to_vec(), vec![]);
    for e in 0..n {
        let e = b.get(6 + e * 16..22 + e * 16)?;
        let one = b.get(u32_at(e, 12)?..)?;
        let (head, w, h) = (u32_at(one, 0)?, u32_at(one, 4)?, u32_at(one, 8)? / 2);
        let (bits, packed) = (u16_at(one, 14)?, u32_at(one, 16)?);
        if head != 40 || packed != 0 || !(1..=256).contains(&w) || !(1..=256).contains(&h) || !matches!(bits, 1 | 4 | 8 | 32) {
            return None;
        }
        let colors = if bits > 8 { 0 } else { Some(u32_at(one, 32)?).filter(|n| *n > 0).unwrap_or(1 << bits) };
        let (row, thin) = ((w * bits).div_ceil(32) * 4, w.div_ceil(32) * 4);
        let px = one.get(40 + colors * 4..)?;
        let mask = px.get(row * h..row * h + thin * h)?;
        let (mut out, mut holes) = (one[..40].to_vec(), vec![0u8; thin * h]);
        out[14..16].copy_from_slice(&32u16.to_le_bytes());
        out[20..24].copy_from_slice(&((w * h * 4 + thin * h) as u32).to_le_bytes());
        out[32..40].fill(0);
        for y in 0..h {
            for x in 0..w {
                let hole = mask[y * thin + x / 8] >> (7 - x % 8) & 1 == 1;
                let (p, a) = if bits == 32 {
                    let i = y * row + x * 4;
                    ([px[i + 2], px[i + 1], px[i]], px[i + 3])
                } else {
                    let i = px[y * row + x * bits / 8] as usize >> (8 - bits - x * bits % 8) & ((1 << bits) - 1);
                    let q = one.get(40 + i * 4..43 + i * 4)?;
                    ([q[2], q[1], q[0]], if hole { 0 } else { 255 })
                };
                let q = if a == 0 { [0; 3] } else { dye(p, c, dark) };
                out.extend([q[2], q[1], q[0], a]);
                holes[y * thin + x / 8] |= u8::from(a == 0) << (7 - x % 8);
            }
        }
        out.extend(holes);
        dir.extend(&e[..2]);
        dir.extend([0, 0]);
        dir.extend(&e[4..8]);
        dir.extend((out.len() as u32).to_le_bytes());
        dir.extend(((6 + n * 16 + data.len()) as u32).to_le_bytes());
        data.extend(out);
    }
    dir.extend(data);
    Some(dir)
}
/// Um `.ani` é uma pilha de `.cur`. Só serve se cada um continuar do mesmo tamanho.
fn dye_ani(b: &[u8], c: u32) -> Option<Vec<u8>> {
    let (mut out, mut at, mut n) = (b.to_vec(), 12, 0);
    while let (Some(id), Some(long)) = (b.get(at..at + 4), u32_at(b, at + 4)) {
        // As figuras ficam dentro de uma lista; o resto se pula.
        if id == b"LIST" && b.get(at + 8..at + 12)? == b"fram" {
            at += 12;
            continue;
        }
        if id == b"icon" {
            let new = dye_cur(b.get(at + 8..at + 8 + long)?, c, false)?;
            out.get_mut(at + 8..at + 8 + new.len()).filter(|_| new.len() == long)?.copy_from_slice(&new);
            n += 1;
        }
        at += 8 + long + long % 2;
    }
    (n > 0).then_some(out)
}
fn paint_to(c: u32, own: &Set, dir: &Path) -> Result<Set> {
    let io = |e: std::io::Error| Error::from(HRESULT::from_win32(e.raw_os_error().unwrap_or(5) as u32));
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut files = vec![];
    for (i, f) in own.paths().into_iter().enumerate() {
        // Estes dois o Windows desenha por dentro; os do conjunto preto têm a mesma forma.
        let (from, dark) = match (f.is_empty(), PARTS[i].0) {
            (true, "Crosshair") => (full(r"%SystemRoot%\cursors\cross_r.cur"), true),
            (true, "IBeam") => (full(r"%SystemRoot%\cursors\beam_r.cur"), true),
            (true, _) => {
                files.push(f);
                continue;
            }
            _ => (f, false),
        };
        let b = std::fs::read(&from).map_err(io)?;
        let ani = b.starts_with(b"RIFF");
        let new = if ani { dye_ani(&b, c) } else { dye_cur(&b, c, dark) }.ok_or_else(|| Error::from(ERROR_INVALID_DATA))?;
        let to = dir.join(format!("{}-{c:06X}.{}", PARTS[i].0, if ani { "ani" } else { "cur" }));
        std::fs::write(&to, new).map_err(io)?;
        files.push(to.to_string_lossy().into_owned());
    }
    Ok(Set { id: PAINTED.into(), name: tr!("De uma cor só").into(), mine: true, files })
}
/// Pinta os do Windows e passa a usar. Os da cor de antes saem.
pub fn paint(c: u32) -> Result<Set> {
    let all = sets();
    let own = all.iter().find(|s| s.id == OWN).ok_or_else(|| Error::from(E_FAIL))?;
    let dir = home().ok_or_else(|| Error::from(E_FAIL))?.join(PAINTED);
    let s = paint_to(c, own, &dir)?;
    write(HKEY_CURRENT_USER, MINE, &s.id, REG_EXPAND_SZ, &wide(&s.files.join(",")))?;
    wear(&s)?;
    let tail = format!("-{c:06X}");
    for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
        // Só os que têm o nome que nós damos.
        let old = f.file_stem().and_then(|n| n.to_str()).is_some_and(|n| !n.ends_with(&tail) && n.rsplit_once('-').is_some_and(|(p, h)| PARTS.iter().any(|x| x.0 == p) && h.len() == 6 && u32::from_str_radix(h, 16).is_ok()));
        if old {
            let _ = std::fs::remove_file(f);
        }
    }
    Ok(s)
}
/// Apaga um que a pessoa trouxe. Os arquivos só saem se estão na nossa pasta.
pub fn drop(s: &Set) -> Result<()> {
    if !REAL || !s.mine {
        return Ok(());
    }
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(MINE), &HSTRING::from(&s.id)) }.ok()?;
    if let Some(h) = home() {
        clear(s, &h);
    }
    Ok(())
}
fn clear(s: &Set, home: &Path) {
    let dir = home.join(&s.id);
    if dir.parent() != Some(home) {
        return;
    }
    for f in s.files.iter().map(PathBuf::from).filter(|f| f.parent() == Some(&dir)) {
        let _ = std::fs::remove_file(f);
    }
    let _ = std::fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    const CUR: [u8; 16] = [0, 0, 2, 0, 1, 0, 32, 32, 0, 0, 0, 0, 0, 0, 0, 0];
    #[test]
    fn os_do_windows() {
        let v = sets();
        assert!(v.len() >= 10 && v[0].id == OWN && v.iter().all(|s| s.files.len() == COUNT && !s.name.starts_with('@')), "{v:?}");
        let n = now();
        assert!(good(Path::new(&n[0])), "{}", n[0]);
        assert_eq!(which(&n, &v).map(|i| v[i].id.as_str()), Some(OWN));
        let px = picture(Path::new(&n[0]), 32).unwrap();
        assert_eq!((from(&n).id.as_str(), from(&vec!["x".to_string(); COUNT]).id.as_str()), (OWN, ""));
        // A seta fica no meio, com os cantos vazios.
        assert!(px.chunks_exact(4).any(|p| p[3] == 255 && p[0] > 200) && [0, 31, 31 * 32, 32 * 32 - 1].iter().all(|i| px[i * 4 + 3] == 0));
        let mut old = n.clone();
        old[COUNT - 2..].fill(String::new());
        assert_eq!(which(&old, &v).map(|i| v[i].id.as_str()), Some(OWN));
        let mut other = n.clone();
        other[0] = r"C:\x.cur".into();
        assert_eq!(which(&other, &v), None);
    }
    #[test]
    fn le_um_pacote() {
        let s = "; pacote\r\n[Scheme.Reg]\r\nHKCU,\"Control Panel\\Cursors\\Schemes\",\"%SCHEME_NAME%\",,\"%10%\\%CUR_DIR%\\%pointer%,%10%\\%CUR_DIR%\\%help%,,%10%\\%CUR_DIR%\\%busy%\"\r\n[Strings]\r\nCUR_DIR = \"Cursors\\Neve\"\r\nSCHEME_NAME = \"Neve, azul\"\r\npointer = \"a b.cur\"\r\nHELP=\"ajuda.cur\"\r\nbusy = \"..\\..\\fora.ani\"\r\n";
        let (n, f) = recipe(s).unwrap();
        assert_eq!((n.as_str(), f), ("Neve, azul", ["a b.cur", "ajuda.cur", "", "fora.ani"].map(String::from).to_vec()));
        assert!(recipe("[Strings]\r\na=b").is_none());
        let u: Vec<u8> = [0xff, 0xfe].into_iter().chain(s.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(recipe(&decode(&u)).unwrap().0, "Neve, azul");
    }
    #[test]
    fn traz_e_apaga() {
        let root = std::env::temp_dir().join(format!("smooth-ponteiros-{}", std::process::id()));
        let (from, home) = (root.join("Pacote azul"), root.join("casa"));
        std::fs::create_dir_all(&from).unwrap();
        for f in ["Normal Select.cur", "Link-Select.cur"] {
            std::fs::write(from.join(f), CUR).unwrap();
        }
        // Não é um ponteiro, só tem o nome de um.
        std::fs::write(from.join("Busy.ani"), b"MZ qualquer coisa que nao serve").unwrap();
        let s = bring_to(&from.join("Normal Select.cur"), &home).unwrap();
        assert_eq!((s.name.as_str(), s.mine, s.files.iter().filter(|f| !f.is_empty()).count()), ("Pacote azul", true, 2));
        assert!(good(Path::new(&s.files[0])) && s.files[14].ends_with("Hand.cur") && s.files[3].is_empty());
        // Outro arquivo na pasta não é nosso: fica.
        std::fs::write(home.join("Pacote azul").join("meu.txt"), "x").unwrap();
        clear(&s, &home);
        assert!(!Path::new(&s.files[0]).exists() && home.join("Pacote azul").join("meu.txt").exists());
        clear(&Set { id: "..".into(), ..s.clone() }, &home);
        std::fs::remove_file(from.join("Normal Select.cur")).unwrap();
        assert!(bring_to(&from.join("Link-Select.cur"), &home).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn pinta() {
        // Branco vira a cor, preto o contorno, o meio fica no meio e o azul da espera não muda.
        assert_eq!(dye([255; 3], 0xff0080, false), [255, 0, 128]);
        assert_eq!(dye([0; 3], 0x202080, false), [255; 3]);
        assert_eq!((dye([0; 3], 0xffd000, false), dye([0; 3], 0xffd000, true)), ([0; 3], [255, 208, 0]));
        assert_eq!(dye([0, 120, 215], 0xff0080, false), [0, 120, 215]);
        let dir = std::env::temp_dir().join(format!("smooth-cor-{}", std::process::id())).join(PAINTED);
        let all = sets();
        let own = all.iter().find(|s| s.id == OWN).unwrap();
        let s = paint_to(0xffd000, own, &dir).unwrap();
        assert!(s.files.len() == COUNT && s.files.iter().all(|f| good(Path::new(f))), "{s:?}");
        assert_eq!((color(&s.paths()), color(&own.paths())), (Some(0xffd000), None));
        for (i, f) in s.files.iter().enumerate() {
            let px = picture(Path::new(f), 32).unwrap();
            let tinted = px.chunks_exact(4).filter(|p| p[3] == 255 && p[2] > 200 && p[1] > 150 && p[0] < 40).count();
            // Só o anel de espera não tem nada de branco para pintar.
            assert!(tinted > 8 || PARTS[i].0 == "Wait", "{} {tinted}", PARTS[i].0);
        }
        // O ponto que clica continua no mesmo lugar.
        let (a, b) = (std::fs::read(&own.paths()[0]).unwrap(), std::fs::read(&s.files[0]).unwrap());
        assert_eq!((a.len(), &a[10..14]), (b.len(), &b[10..14]));
        assert!(dye_cur(&a[..200], 0, false).is_none() && dye_ani(&a, 0).is_none());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
    #[test]
    #[ignore = "grava de novo os mesmos ponteiros, na versão final"]
    fn grava_o_mesmo() {
        assert!(REAL, "use --release");
        let before = values(HKEY_CURRENT_USER, CURSORS);
        for (i, p) in PARTS.iter().enumerate() {
            if let Some((_, b)) = before.iter().find(|v| v.0 == p.0) {
                store(i, &text(b)).unwrap();
            }
        }
        wake().unwrap();
        let read = |v: &[(String, Vec<u8>)]| v.iter().map(|(n, b)| (n.clone(), if PARTS.iter().any(|p| p.0 == n) { text(b).into_bytes() } else { b.clone() })).collect::<HashMap<_, _>>();
        assert_eq!(read(&values(HKEY_CURRENT_USER, CURSORS)), read(&before));
    }
}
