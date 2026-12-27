//! As notas no disco: um arquivo de texto por nota, com poucas linhas de cabeçalho, uma linha vazia e
//! o texto. Também diz quem está com cada nota aberta.
use smooth_base::{lock, shell};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// As versões de teste têm a sua pasta.
pub const FOLDER: &str = if cfg!(debug_assertions) { "Smooth Sticky Teste" } else { "Smooth Sticky" };
pub const CLASS: &str = "SmoothStickyNote";
/// Abrir sem tirar a pessoa do que ela está fazendo.
pub const QUIET: &str = "--quieta";
pub const COLORS: [&str; 6] = ["amarelo", "verde", "azul", "rosa", "roxo", "cinza"];
const PROP: PCWSTR = w!("SmoothNota");

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub color: u8,
    /// O canto da janela, em pixels da tela; e o tamanho, sem escala.
    pub at: Option<(i32, i32)>,
    pub size: (f32, f32),
    pub top: bool,
    pub open: bool,
    /// Quando o texto mudou, em segundos desde 1970.
    pub when: i64,
}
impl Note {
    pub fn new(id: u64) -> Note {
        Note { id, text: String::new(), color: 0, at: None, size: (300.0, 300.0), top: false, open: false, when: now() }
    }
    fn parse(id: u64, s: &str) -> Note {
        let mut n = Note::new(id);
        let s = s.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        // Um texto qualquer que alguém pôs na pasta também é uma nota.
        let Some((head, text)) = s.split_once("\n\n").filter(|_| s.starts_with("cor=")) else {
            n.text = s;
            return n;
        };
        let (mut x, mut y) = (None, None);
        for (k, v) in head.lines().filter_map(|l| l.split_once('=')) {
            let size = |d: f32| v.parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(d).clamp(100.0, 4000.0);
            match k {
                "cor" => n.color = COLORS.iter().position(|c| *c == v).unwrap_or(0) as u8,
                "x" => x = v.parse().ok(),
                "y" => y = v.parse().ok(),
                "largura" => n.size.0 = size(n.size.0),
                "altura" => n.size.1 = size(n.size.1),
                "frente" => n.top = v == "1",
                "aberta" => n.open = v == "1",
                "mudou" => n.when = v.parse().unwrap_or(n.when),
                _ => {}
            }
        }
        (n.at, n.text) = (x.zip(y), text.into());
        n
    }
    fn write(&self) -> String {
        let at = self.at.map_or(String::new(), |(x, y)| format!("x={x}\ny={y}\n"));
        format!("cor={}\n{at}largura={:.0}\naltura={:.0}\nfrente={}\naberta={}\nmudou={}\n\n{}", COLORS[self.color as usize % 6], self.size.0, self.size.1, self.top as u8, self.open as u8, self.when, self.text)
    }
    pub fn load(dir: &Path, id: u64) -> Option<Note> {
        let p = path(dir, id);
        let b = std::fs::read(&p).ok()?;
        let s = String::from_utf8(b).unwrap_or_else(|e| {
            // O que não se lê por inteiro fica guardado ao lado antes de qualquer gravação.
            let aside = p.with_extension("ilegivel");
            if !aside.exists() {
                let _ = std::fs::write(aside, e.as_bytes());
            }
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        });
        Some(Note::parse(id, &s))
    }
    pub fn save(&self, dir: &Path) -> bool {
        lock::swap(&path(dir, self.id), self.write().as_bytes())
    }
}

pub fn dir() -> PathBuf {
    shell::folder(FOLDER).unwrap_or_default()
}
pub fn trash(dir: &Path) -> PathBuf {
    dir.join("Apagadas")
}
pub fn path(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("{id}.txt"))
}
pub fn ids(dir: &Path) -> Vec<u64> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "txt"));
    names.filter_map(|p| p.file_stem()?.to_str()?.parse().ok()).collect()
}
/// Todas, da que mudou por último à mais antiga.
pub fn all(dir: &Path) -> Vec<Note> {
    let mut v: Vec<Note> = ids(dir).into_iter().filter_map(|i| Note::load(dir, i)).collect();
    v.sort_by_key(|n| std::cmp::Reverse((n.when, n.id)));
    v
}
/// Muda de pasta, sem nunca passar por cima de outra.
pub fn carry(id: u64, from: &Path, to: &Path) -> bool {
    let new = path(to, id);
    std::fs::create_dir_all(to).is_ok() && !new.exists() && std::fs::rename(path(from, id), new).is_ok()
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
/// Quanto o relógio daqui está à frente de UTC, em segundos.
pub fn ahead() -> i64 {
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let day = |t: &SYSTEMTIME| (t.wYear, t.wMonth, t.wDay);
    let min = |t: &SYSTEMTIME| t.wHour as i64 * 60 + t.wMinute as i64;
    (min(&l) - min(&u) + day(&l).cmp(&day(&u)) as i64 * 1440) * 60
}

/// Enquanto existe, a nota é só de quem o tem.
pub struct Lock(HANDLE);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
pub fn lock(id: u64) -> Option<Lock> {
    unsafe {
        let h = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{FOLDER} {id}"))).ok()?;
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        let l = Lock(h);
        (!taken).then_some(l)
    }
}
/// Um número que ninguém usa.
pub fn fresh(dir: &Path) -> Option<(u64, Lock)> {
    let from = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_millis() as u64);
    (from..from + 1000).filter(|i| !path(dir, *i).exists() && !path(&trash(dir), *i).exists()).find_map(|i| Some((i, lock(i)?)))
}
/// Diz de que nota é a janela.
pub fn sign(h: HWND, id: u64) {
    let _ = unsafe { SetPropW(h, PROP, Some(HANDLE(id as usize as _))) };
}
/// As notas abertas agora.
pub fn windows() -> Vec<(u64, HWND)> {
    let (mut v, mut last) = (vec![], None);
    let class = HSTRING::from(CLASS);
    while let Ok(h) = unsafe { FindWindowExW(None, last, &class, None) } {
        v.push((unsafe { GetPropW(h, PROP) }.0 as usize as u64, h));
        last = Some(h);
    }
    v
}
pub fn window(id: u64) -> Option<HWND> {
    windows().into_iter().find(|w| w.0 == id).map(|w| w.1)
}
pub fn spawn(args: &[&str]) {
    if let Ok(me) = std::env::current_exe() {
        let _ = std::process::Command::new(me).args(args).spawn();
    }
}

/// Onde pôr a janela: onde estava, se a faixa de cima ainda dá para pegar; senão, para dentro da tela
/// mais próxima. Tudo em pixels; `size` vem sem escala.
pub fn fit((x, y): (i32, i32), size: (f32, f32), screens: &[(RECT, f32)]) -> ((i32, i32), (i32, i32)) {
    let far = |r: &RECT| {
        let gap = |v: i32, a: i32, b: i32| (a - v).max(v - b).max(0) as i64;
        gap(x, r.left, r.right).pow(2) + gap(y, r.top, r.bottom).pow(2)
    };
    let px = |k: f32| ((size.0 * k).round() as i32, (size.1 * k).round() as i32);
    let grip = |(r, k): &(RECT, f32)| {
        let w = (x + px(*k).0).min(r.right) - x.max(r.left);
        w >= (80.0 * k) as i32 && y >= r.top - 4 && y + (30.0 * k) as i32 <= r.bottom
    };
    if let Some((_, k)) = screens.iter().filter(|s| grip(s)).min_by_key(|s| far(&s.0)) {
        return ((x, y), px(*k));
    }
    let Some((r, k)) = screens.iter().min_by_key(|s| far(&s.0)) else { return ((x, y), px(1.0)) };
    let (w, h) = (px(*k).0.min(r.right - r.left), px(*k).1.min(r.bottom - r.top));
    ((x.clamp(r.left, r.right - w), y.clamp(r.top, r.bottom - h)), (w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-sticky-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
    #[test]
    fn vai_e_volta_do_disco() {
        let d = temp("ida");
        let mut n = Note { text: "Comprar:\n\n[ ] pão\ncor=azul\n".into(), color: 3, at: Some((-1200, 40)), size: (320.0, 250.0), top: true, open: true, ..Note::new(7) };
        assert!(n.save(&d));
        assert_eq!(Note::load(&d, 7), Some(n.clone()));
        (n.text, n.at) = (String::new(), None);
        assert!(n.save(&d));
        assert_eq!(all(&d), [n]);
        // Só notas contam; o que sobrou de uma gravação, não.
        std::fs::write(d.join("estado.txt"), "x=1").unwrap();
        std::fs::write(d.join("9.novo"), "").unwrap();
        assert_eq!(ids(&d), [7]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn arquivos_estranhos() {
        assert_eq!(Note::parse(1, "só um texto\n\ncom linhas").text, "só um texto\n\ncom linhas");
        let n = Note::parse(1, "cor=marrom\r\nx=abc\r\ny=3\r\nlargura=NaN\r\naltura=9999999\r\n\r\noi");
        assert_eq!((n.color, n.at, n.size, n.text.as_str()), (0, None, (300.0, 4000.0), "oi"));
        let d = temp("estranho");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(path(&d, 5), b"cor=azul\n\nabc\xff").unwrap();
        assert_eq!(Note::load(&d, 5).unwrap().text, "abc\u{fffd}");
        assert_eq!(std::fs::read(d.join("5.ilegivel")).unwrap(), b"cor=azul\n\nabc\xff");
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn apagar_tem_volta() {
        let d = temp("volta");
        let n = Note { text: "oi".into(), ..Note::new(3) };
        assert!(n.save(&d) && carry(3, &d, &trash(&d)));
        assert!(ids(&d).is_empty() && all(&trash(&d)) == [n.clone()]);
        // Voltar não passa por cima de outra.
        assert!(n.save(&d) && !carry(3, &trash(&d), &d));
        std::fs::remove_file(path(&d, 3)).unwrap();
        assert!(carry(3, &trash(&d), &d) && all(&d) == [n]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn uma_dona_por_vez() {
        let id = 1_000_000 + std::process::id() as u64;
        let a = lock(id);
        assert!(a.is_some() && lock(id).is_none() && lock(id + 1).is_some());
        drop(a);
        assert!(lock(id).is_some());
    }
    #[test]
    fn volta_para_a_tela() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let two = [(r(0, 0, 1920, 1040), 1.0), (r(1920, 0, 4480, 1400), 1.5)];
        let s = (300.0, 200.0);
        assert_eq!(fit((100, 100), s, &two), ((100, 100), (300, 200)));
        // Na segunda tela, com a escala dela.
        assert_eq!(fit((2000, 100), s, &two), ((2000, 100), (450, 300)));
        // Meio para fora, mas ainda dá para pegar.
        assert_eq!(fit((-200, 500), s, &two).0, (-200, 500));
        // A tela foi embora, ou a faixa ficou acima dela.
        assert_eq!(fit((2000, 100), s, &two[..1]).0, (1620, 100));
        assert_eq!(fit((-900, -700), s, &two).0, (0, 0));
        assert_eq!(fit((300, 1035), s, &two[..1]).0, (300, 840));
        // Maior que a tela que restou.
        assert_eq!(fit((9000, 9000), (3000.0, 3000.0), &two[..1]), ((0, 0), (1920, 1040)));
        assert_eq!(fit((5, 5), s, &[]).0, (5, 5));
    }
}
