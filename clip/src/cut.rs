//! A conta dos cortes: que pedaço de que arquivo aparece em cada momento. Não toca em arquivo
//! nenhum; os originais nunca mudam.
use std::path::PathBuf;

/// O menor pedaço que ainda se vê e se pega com o ponteiro.
pub const LEAST: f64 = 0.1;
/// Uma foto não tem fim; este é o mais que ela pode durar.
pub const STILL: f64 = 600.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub path: PathBuf,
    /// O trecho usado, em segundos do arquivo.
    pub from: f64,
    pub to: f64,
    /// Quanto o arquivo tem.
    pub whole: f64,
    pub volume: f32,
}
impl Piece {
    pub fn long(&self) -> f64 {
        self.to - self.from
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Music {
    pub path: PathBuf,
    pub whole: f64,
    pub volume: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cut {
    pub pieces: Vec<Piece>,
    pub music: Option<Music>,
}
impl Cut {
    pub fn total(&self) -> f64 {
        self.pieces.iter().map(Piece::long).sum()
    }
    /// Em que momento o pedaço começa.
    pub fn start(&self, i: usize) -> f64 {
        self.pieces.iter().take(i).map(Piece::long).sum()
    }
    /// O pedaço que aparece em `t`, e a que distância do começo dele.
    pub fn at(&self, t: f64) -> Option<(usize, f64)> {
        let mut left = t.max(0.0);
        for (i, p) in self.pieces.iter().enumerate() {
            if left < p.long() || i + 1 == self.pieces.len() {
                return Some((i, left.min(p.long())));
            }
            left -= p.long();
        }
        None
    }
    /// Parte em dois o que aparece em `t`. Muito perto de uma ponta, não há o que partir.
    pub fn split(&mut self, t: f64) -> bool {
        let Some((i, x)) = self.at(t) else { return false };
        if x < LEAST || self.pieces[i].long() - x < LEAST {
            return false;
        }
        let mut b = self.pieces[i].clone();
        b.from += x;
        self.pieces[i].to = b.from;
        self.pieces.insert(i + 1, b);
        true
    }
    /// Põe o começo ou o fim do trecho em `at`, em segundos do arquivo, até onde dá.
    pub fn trim(&mut self, i: usize, end: bool, at: f64) {
        let Some(p) = self.pieces.get_mut(i) else { return };
        if end {
            p.to = at.min(p.whole).max(p.from + LEAST);
        } else {
            p.from = at.max(0.0).min(p.to - LEAST);
        }
    }
    /// Leva um pedaço para antes do que está em `to` (ou para o fim). Devolve onde ele ficou.
    pub fn shift(&mut self, i: usize, to: usize) -> usize {
        if i >= self.pieces.len() {
            return i;
        }
        let to = if to > i { to - 1 } else { to }.min(self.pieces.len() - 1);
        let p = self.pieces.remove(i);
        self.pieces.insert(to, p);
        to
    }

    /// O trabalho num texto, para continuar outro dia.
    pub fn save(&self) -> String {
        let mut s = String::new();
        for p in &self.pieces {
            s += &format!("v\t{:.4}\t{:.4}\t{:.4}\t{:.2}\t{}\n", p.from, p.to, p.whole, p.volume, p.path.display());
        }
        if let Some(m) = &self.music {
            s += &format!("m\t{:.4}\t{:.2}\t{}\n", m.whole, m.volume, m.path.display());
        }
        s
    }
    /// Lê de volta, sem o que estiver estragado ou não existir mais. Diz também quantos faltaram.
    pub fn load(s: &str, there: impl Fn(&PathBuf) -> bool) -> (Cut, usize) {
        let (mut c, mut lost) = (Cut::default(), 0);
        for l in s.lines() {
            let f: Vec<&str> = l.splitn(if l.starts_with('m') { 4 } else { 6 }, '\t').collect();
            let n = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
            match f.first() {
                Some(&"v") => {
                    let (Some(from), Some(to), Some(whole), Some(volume), Some(path)) = (n(1), n(2), n(3), n(4), f.get(5).map(PathBuf::from)) else { continue };
                    if !there(&path) {
                        lost += 1;
                    } else if from >= 0.0 && to - from >= LEAST * 0.99 && to <= whole + 0.001 {
                        c.pieces.push(Piece { path, from, to, whole, volume: volume.clamp(0.0, 1.0) as f32 });
                    }
                }
                Some(&"m") => {
                    let (Some(whole), Some(volume), Some(path)) = (n(1), n(2), f.get(3).map(PathBuf::from)) else { continue };
                    if there(&path) {
                        c.music = Some(Music { path, whole, volume: volume.clamp(0.0, 1.0) as f32 });
                    } else {
                        lost += 1;
                    }
                }
                _ => {}
            }
        }
        (c, lost)
    }
}
/// O tempo como se lê num editor.
pub fn clock(t: f64, fine: bool) -> String {
    let c = (t.max(0.0) * 100.0).round() as u64;
    let (s, c) = (c / 100, c % 100);
    let m = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) };
    if fine { format!("{m}{}{c:02}", smooth_base::lang::comma()) } else { m }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn piece(n: &str, from: f64, to: f64) -> Piece {
        Piece { path: n.into(), from, to, whole: 10.0, volume: 1.0 }
    }
    fn names(c: &Cut) -> String {
        c.pieces.iter().map(|p| p.path.display().to_string()).collect()
    }
    #[test]
    fn corta_apara_e_muda_de_lugar() {
        let mut c = Cut { pieces: vec![piece("a", 0.0, 4.0), piece("b", 2.0, 5.0)], music: None };
        assert_eq!((c.total(), c.start(1), c.at(4.5), c.at(99.0)), (7.0, 4.0, Some((1, 0.5)), Some((1, 3.0))));
        assert!(c.split(5.0));
        assert_eq!((c.pieces[1].from, c.pieces[1].to, c.pieces[2].from, c.pieces[2].to), (2.0, 3.0, 3.0, 5.0));
        // Cortar não muda o que se vê.
        assert_eq!((c.total(), c.pieces.len()), (7.0, 3));
        assert!(!c.split(4.02) && !c.split(0.0) && !c.split(7.0));
        // Aparar para nas pontas do arquivo e não deixa sumir.
        c.trim(0, true, 50.0);
        assert_eq!(c.pieces[0].to, 10.0);
        c.trim(0, false, 50.0);
        assert!((c.pieces[0].long() - LEAST).abs() < 1e-9);
        c.trim(0, false, -3.0);
        assert_eq!(c.pieces[0].from, 0.0);
        let mut c = Cut { pieces: ["a", "b", "c"].map(|n| piece(n, 0.0, 1.0)).to_vec(), music: None };
        assert_eq!((c.shift(0, 3), names(&c)), (2, "bca".into()));
        assert_eq!((c.shift(2, 0), names(&c)), (0, "abc".into()));
        // Solto no próprio lugar, fica.
        assert_eq!((c.shift(1, 1), c.shift(1, 2), names(&c)), (1, 1, "abc".into()));
        assert!(Cut::default().at(0.0).is_none());
    }
    #[test]
    fn guarda_e_continua() {
        let c = Cut { pieces: vec![piece("C:\\x\ty.mp4", 0.5, 4.25), piece("sumiu.mp4", 0.0, 1.0)], music: Some(Music { path: "m.mp3".into(), whole: 9.0, volume: 0.5 }) };
        let (d, lost) = Cut::load(&(c.save() + "v\t9\t2\t10\t1\truim.mp4\nlixo\nv\tNaN\t1\t1\t1\tx\n"), |p| !p.ends_with("sumiu.mp4"));
        assert_eq!((d.pieces.len(), lost, &d.pieces[0], &d.music), (1, 1, &c.pieces[0], &c.music));
        assert_eq!((clock(65.129, true), clock(3661.0, false), clock(-1.0, false)), ("1:05,13".into(), "1:01:01".into(), "0:00".into()));
    }
}
