//! O que a pessoa escolheu, num texto simples, e quando é hora de copiar sozinho.
use crate::names::{key, DAY};
use smooth_base::lock;
use std::path::{Path, PathBuf};

pub const SKIP: [&str; 5] = ["node_modules", "target", "Temp", "*.tmp", "Thumbs.db"];
pub const KEEP: [Option<i64>; 4] = [Some(30), Some(90), Some(365), None];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Auto {
    /// Só quando a pessoa manda.
    Never,
    Plug,
    Hour,
    Day,
}
const AUTO: [(Auto, &str); 4] = [(Auto::Never, "nunca"), (Auto::Plug, "ligar"), (Auto::Hour, "hora"), (Auto::Day, "dia")];

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub path: PathBuf,
    /// Da última vez que se contou: quantos arquivos e quantos bytes.
    pub size: Option<(u64, u64)>,
    /// Já entrou inteira numa cópia deste destino.
    pub safe: bool,
}
impl Folder {
    pub fn new(path: PathBuf) -> Folder {
        Folder { path, size: None, safe: false }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub id: String,
    /// A pasta com o nome do computador: continua a mesma se ele trocar de nome.
    pub house: String,
    pub dest: Option<PathBuf>,
    /// Já houve uma rodada neste destino: dali em diante a pasta não é mais criada do nada.
    pub begun: bool,
    pub folders: Vec<Folder>,
    pub skip: Vec<String>,
    pub keep: Option<i64>,
    pub auto: Auto,
    pub check: bool,
    /// A última rodada que chegou ao fim, e a última tentativa.
    pub last: i64,
    pub tried: i64,
    /// O último aviso de que faz tempo.
    pub warned: i64,
}
impl Set {
    pub fn new(id: String, house: String) -> Set {
        Set { id, house, dest: None, begun: false, folders: vec![], skip: SKIP.map(String::from).to_vec(), keep: Some(90), auto: Auto::Never, check: false, last: 0, tried: 0, warned: 0 }
    }
    pub fn parse(s: &str, blank: Set) -> Set {
        let mut c = Set { skip: vec![], ..blank };
        for (k, v) in s.lines().filter_map(|l| l.split_once('=')) {
            let num = || v.parse::<i64>().unwrap_or(0);
            match k {
                "id" if !v.is_empty() => c.id = v.into(),
                "casa" if !v.is_empty() => c.house = v.into(),
                "destino" => c.dest = Some(v.into()),
                "comecou" => c.begun = v == "1",
                "pasta" => {
                    let p: Vec<&str> = v.split('\t').collect();
                    let size = p.get(1).zip(p.get(2)).and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
                    c.folders.push(Folder { path: p[0].into(), size, safe: p.last() == Some(&"ok") });
                }
                "fora" => c.skip.push(v.into()),
                // Um prazo que não se entende não pode virar "apague tudo": fica para sempre.
                "prazo" => c.keep = v.parse().ok().filter(|n| *n > 0),
                "quando" => c.auto = AUTO.iter().find(|a| a.1 == v).map_or(Auto::Never, |a| a.0),
                "conferir" => c.check = v == "1",
                "ultima" => c.last = num(),
                "tentada" => c.tried = num(),
                "avisada" => c.warned = num(),
                _ => {}
            }
        }
        c
    }
    pub fn text(&self) -> String {
        let mut s = format!("id={}\ncasa={}\ncomecou={}\n", self.id, self.house, self.begun as u8);
        if let Some(d) = &self.dest {
            s += &format!("destino={}\n", d.display());
        }
        for f in &self.folders {
            s += &format!("pasta={}{}{}\n", f.path.display(), f.size.map(|z| format!("\t{}\t{}", z.0, z.1)).unwrap_or_default(), if f.safe { "\tok" } else { "" });
        }
        for p in &self.skip {
            s += &format!("fora={p}\n");
        }
        let auto = AUTO.iter().find(|a| a.0 == self.auto).unwrap().1;
        s + &format!("prazo={}\nquando={auto}\nconferir={}\nultima={}\ntentada={}\navisada={}\n", self.keep.map_or("sempre".into(), |n| n.to_string()), self.check as u8, self.last, self.tried, self.warned)
    }
    pub fn load(p: &Path, blank: Set) -> Set {
        std::fs::read_to_string(p).map_or(blank.clone(), |s| Set::parse(&s, blank))
    }
    pub fn save(&self, p: &Path) -> bool {
        lock::swap(p, self.text().as_bytes())
    }
    pub fn has(&self, p: &Path) -> bool {
        self.folders.iter().any(|f| key(&f.path) == key(p))
    }
    pub fn ready(&self) -> bool {
        self.dest.is_some() && !self.folders.is_empty()
    }
    /// Hora de copiar sozinho? `plugged`: o disco acabou de aparecer.
    pub fn due(&self, now: i64, plugged: bool) -> bool {
        if !self.ready() || self.auto == Auto::Never {
            return false;
        }
        // Com o relógio atrasado, a última vez parece estar no futuro: não se espera por ela.
        let since = |t: i64| if t > now { i64::MAX } else { now - t };
        if plugged && since(self.tried) > 5 * 60 {
            return true;
        }
        // Depois de um erro, tenta de novo de hora em hora.
        since(self.tried) >= 3600
            && match self.auto {
                Auto::Hour => since(self.last) >= 3600,
                Auto::Day => self.last.div_euclid(DAY) != now.div_euclid(DAY),
                _ => false,
            }
    }
    /// Faz mais de sete dias, e hoje ainda não se avisou.
    pub fn late(&self, now: i64) -> bool {
        self.ready() && self.last > 0 && now - self.last > 7 * DAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarda_e_le() {
        let mut s = Set::new("abc".into(), "Casa".into());
        assert_eq!(Set::parse(&s.text(), Set::new("x".into(), "y".into())), s);
        s.dest = Some(r"E:\Cópias".into());
        s.folders = vec![Folder { path: r"C:\a = b".into(), size: Some((3, 900)), safe: true }, Folder { path: r"C:\Férias".into(), size: None, safe: true }, Folder::new(r"D:\b".into())];
        (s.keep, s.auto, s.check, s.begun, s.last, s.skip) = (None, Auto::Day, true, true, 1234, vec!["*.bak".into()]);
        assert_eq!(Set::parse(&s.text(), Set::new("x".into(), "y".into())), s);
        // Um prazo estragado nunca encurta o que se guarda.
        assert_eq!(Set::parse("prazo=x\n", s.clone()).keep, None);
        assert_eq!(Set::parse("prazo=-5\n", s).keep, None);
    }
    #[test]
    fn hora_de_copiar() {
        let now = 20_000 * DAY + 10 * 3600;
        let mut s = Set { dest: Some("E:\\".into()), folders: vec![Folder::new("C:\\a".into())], ..Set::new("a".into(), "b".into()) };
        assert!(!s.due(now, true));
        s.auto = Auto::Plug;
        assert!(s.due(now, true) && !s.due(now, false));
        (s.last, s.tried) = (now - 60, now - 60);
        // Um mau contato que liga e desliga não dispara uma cópia por vez.
        assert!(!s.due(now, true));
        s.auto = Auto::Hour;
        assert!(!s.due(now, false) && s.due(now + 3600, false));
        s.auto = Auto::Day;
        assert!(!s.due(now + 3600 * 5, false) && s.due(now + 3600 * 15, false));
        // Não deu certo: espera uma hora, e não o dia seguinte.
        (s.last, s.tried) = (now - DAY, now);
        assert!(!s.due(now + 600, false) && s.due(now + 3600, false));
        (s.last, s.tried) = (now + DAY * 900, now + DAY * 900);
        assert!(s.due(now, false));
        s.last = now - 8 * DAY;
        assert!(s.late(now) && !s.late(now - 2 * DAY));
    }
}
