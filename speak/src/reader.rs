//! A leitura: que frases preparar, o que já está na fila do som e que palavra está saindo agora.
//! Não sabe de janelas nem de vozes; recebe os sons prontos e diz os que faltam.
use crate::out::Out;
use crate::text::Phrase;
use crate::voice::{Clip, Mark};
use std::collections::{HashMap, HashSet, VecDeque};

/// Quanto som fica pronto à frente do que se ouve, em segundos.
const AHEAD: f64 = 25.0;
/// Quantas frases se pedem de uma vez.
const ASK: usize = 4;
/// Letras por segundo de uma voz na velocidade normal, até se medir a de verdade.
const PACE: f64 = 12.5;
/// A pausa depois de uma frase, e a de um parágrafo, em segundos na velocidade normal.
pub fn gap(rest: bool, rate: f64) -> f64 {
    if rest { 0.6 / rate.max(0.7) } else { 0.28 / rate.max(0.7) }
}
/// O volume que se ouve não cresce em linha reta.
pub fn loud(pcm: &[i16], volume: f32) -> Vec<i16> {
    let k = volume * volume;
    pcm.iter().map(|v| (*v as f32 * k) as i16).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Off,
    On,
    Paused,
}
/// Um som na fila: de que frase, em que amostra começa a sair e quanto dele ficou de fora.
struct Slot {
    i: usize,
    from: u64,
    skip: usize,
    marks: Vec<Mark>,
}

pub struct Reader {
    out: Box<dyn Out>,
    pub phrases: Vec<Phrase>,
    clips: HashMap<usize, Clip>,
    asked: HashSet<usize>,
    /// Quanto dura cada frase já preparada, com a pausa.
    lens: Vec<Option<f64>>,
    queue: VecDeque<Slot>,
    /// A próxima a entrar na fila, e a partir de que letra dela.
    next: usize,
    letter: usize,
    pushed: u64,
    hz: u32,
    /// Muda quando os pedidos feitos deixam de servir.
    pub turn: u64,
    pub state: State,
    pub rate: f64,
    pub volume: f32,
}
/// A frase que se ouve, e a palavra dela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub i: usize,
    pub word: Option<(usize, usize)>,
}

impl Reader {
    pub fn new(out: Box<dyn Out>) -> Reader {
        Reader { out, phrases: vec![], clips: HashMap::new(), asked: HashSet::new(), lens: vec![], queue: VecDeque::new(), next: 0, letter: 0, pushed: 0, hz: 0, turn: 0, state: State::Off, rate: 1.0, volume: 1.0 }
    }
    pub fn set(&mut self, v: Vec<Phrase>) {
        self.stop();
        self.lens = vec![None; v.len()];
        self.phrases = v;
        self.renew();
    }
    /// A voz mudou: nada do que foi preparado serve.
    pub fn renew(&mut self) {
        self.clips.clear();
        self.asked.clear();
        self.lens.fill(None);
        self.turn += 1;
    }
    /// Começa, ou recomeça, nesta frase e nesta letra dela.
    pub fn play(&mut self, i: usize, letter: usize) {
        if i >= self.phrases.len() {
            return self.stop();
        }
        self.out.close();
        self.queue.clear();
        self.asked.clear();
        self.turn += 1;
        (self.next, self.letter, self.pushed, self.hz, self.state) = (i, letter, 0, 0, State::On);
        self.feed();
    }
    pub fn pause(&mut self, on: bool) {
        if self.state != State::Off {
            self.state = if on { State::Paused } else { State::On };
            self.out.pause(on);
        }
    }
    pub fn stop(&mut self) {
        self.out.close();
        self.queue.clear();
        self.clips.clear();
        self.asked.clear();
        self.turn += 1;
        (self.state, self.pushed, self.hz) = (State::Off, 0, 0);
    }
    /// Refaz a fila de onde se está: para o volume, ou a voz, mudar já.
    pub fn again(&mut self) {
        if let Some(s) = self.spot().filter(|_| self.state != State::Off) {
            let was = self.state;
            // Se nem começou a sair, ainda vale o lugar pedido antes.
            let letter = if self.queue.is_empty() { self.letter } else { s.word.map_or(0, |w| w.0) };
            self.play(s.i, letter);
            self.pause(was == State::Paused);
        }
    }
    fn est(&self, i: usize, pace: f64) -> f64 {
        self.lens[i].unwrap_or_else(|| (self.phrases[i].to - self.phrases[i].from) as f64 / pace + gap(self.phrases[i].rest, self.rate))
    }
    /// Letras por segundo, medidas no que já foi preparado.
    fn pace(&self) -> f64 {
        let (mut n, mut t) = (0.0, 0.0);
        for (p, l) in self.phrases.iter().zip(&self.lens) {
            if let Some(l) = l {
                n += (p.to - p.from) as f64;
                t += l - gap(p.rest, self.rate);
            }
        }
        if n > 40.0 && t > 1.0 { n / t } else { PACE * self.rate }
    }
    /// Quanto já foi lido até aqui, e o total, em segundos.
    pub fn times(&mut self, at: Option<usize>) -> (f64, f64) {
        let pace = self.pace();
        let all: Vec<f64> = (0..self.phrases.len()).map(|i| self.est(i, pace)).collect();
        let total = all.iter().sum();
        let Some(s) = self.spot() else { return (all[..at.unwrap_or(0).min(all.len())].iter().sum(), total) };
        let now = self.out.played();
        let inside = self.queue.iter().rfind(|q| q.i == s.i).map_or(0.0, |q| (now.saturating_sub(q.from) + q.skip as u64) as f64 / self.hz.max(1) as f64);
        (all[..s.i].iter().sum::<f64>() + inside.min(all[s.i]), total)
    }
    /// Em que frase cai uma parte do tempo todo, de 0 a 1.
    pub fn at_part(&self, part: f64) -> usize {
        let pace = self.pace();
        let all: Vec<f64> = (0..self.phrases.len()).map(|i| self.est(i, pace)).collect();
        let mut left = part.clamp(0.0, 1.0) * all.iter().sum::<f64>();
        all.iter().position(|l| { left -= l; left < 0.0 }).unwrap_or(all.len().saturating_sub(1))
    }
    fn ready(&mut self) -> f64 {
        let now = self.out.played();
        self.pushed.saturating_sub(now) as f64 / self.hz.max(1) as f64
    }
    /// As frases a preparar agora, na ordem.
    pub fn want(&mut self) -> Vec<usize> {
        if self.state == State::Off {
            return vec![];
        }
        let mut ahead = self.ready();
        let mut v = vec![];
        let pace = self.pace();
        for i in self.next..self.phrases.len() {
            if ahead > AHEAD || self.asked.len() >= ASK {
                break;
            }
            ahead += self.est(i, pace);
            if !self.clips.contains_key(&i) && self.asked.insert(i) {
                v.push(i);
            }
        }
        v
    }
    pub fn got(&mut self, i: usize, c: Clip) {
        self.asked.remove(&i);
        if let (Some(p), true) = (self.phrases.get(i), self.state != State::Off) {
            self.lens[i] = Some(c.pcm.len() as f64 / c.hz.max(1) as f64 + gap(p.rest, self.rate));
            self.clips.insert(i, c);
            self.feed();
        }
    }
    /// Uma frase que a voz não soube ler não para as outras: fica só a pausa dela.
    pub fn fail(&mut self, i: usize) {
        self.got(i, Clip { hz: if self.hz > 0 { self.hz } else { 16_000 }, ..Clip::default() });
    }
    /// Põe na fila, emendado, tudo o que já está pronto e na vez.
    pub fn feed(&mut self) {
        while self.state != State::Off && self.ready() < AHEAD {
            let Some(c) = self.clips.remove(&self.next) else { break };
            if self.hz != c.hz {
                self.hz = c.hz;
                if !self.out.open(c.hz) {
                    return self.stop();
                }
                self.out.pause(self.state == State::Paused);
                (self.pushed, self.queue) = (0, VecDeque::new());
            }
            let letter = std::mem::take(&mut self.letter);
            let skip = if letter == 0 { 0 } else { c.marks.iter().find(|m| m.to > letter).map_or(0, |m| m.at.min(c.pcm.len())) };
            let mut pcm = loud(&c.pcm[skip..], self.volume);
            let rest = self.phrases[self.next].rest;
            pcm.resize(pcm.len() + (gap(rest, self.rate) * c.hz as f64) as usize, 0);
            self.queue.push_back(Slot { i: self.next, from: self.pushed, skip, marks: c.marks });
            self.pushed += pcm.len() as u64;
            self.next += 1;
            self.out.push(pcm);
        }
        let now = self.out.played();
        while self.queue.len() > 1 && self.queue[1].from <= now {
            self.queue.pop_front();
        }
    }
    /// O que se ouve agora; enquanto o primeiro som não fica pronto, a frase que vem.
    pub fn spot(&mut self) -> Option<Spot> {
        if self.state == State::Off {
            return None;
        }
        let now = self.out.played();
        let Some(s) = self.queue.iter().rfind(|q| q.from <= now) else { return Some(Spot { i: self.next.min(self.phrases.len() - 1), word: None }) };
        let at = (now - s.from) as usize + s.skip;
        Some(Spot { i: s.i, word: s.marks.iter().rfind(|m| m.at <= at).map(|m| (m.from, m.to)) })
    }
    /// Acabou de ler tudo. O fim é uma pausa, e a conta do Windows pode parar um pouco antes.
    pub fn over(&mut self) -> bool {
        self.state != State::Off && self.next >= self.phrases.len() && self.out.played() + self.hz as u64 / 20 >= self.pushed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::Fake;
    use crate::text::split;
    use std::cell::Cell;
    use std::rc::Rc;
    const HZ: u32 = 1000;
    /// Cada letra leva um décimo de segundo, e cada palavra tem a sua marca.
    fn clip(p: &Phrase) -> Clip {
        let mut marks = vec![];
        let mut at = 0;
        for w in p.text.split(' ') {
            let n = w.chars().count();
            marks.push(Mark { at: at * 100, from: at, to: at + n });
            at += n + 1;
        }
        Clip { hz: HZ, pcm: vec![1000; (p.to - p.from) * 100], marks }
    }
    fn start(s: &str) -> (Reader, Rc<Cell<f64>>) {
        let t = Rc::new(Cell::new(0.0));
        let mut r = Reader::new(Box::new(Fake::by_hand(t.clone())));
        r.set(split(s));
        (r, t)
    }
    fn fill(r: &mut Reader) {
        loop {
            let v = r.want();
            if v.is_empty() {
                break;
            }
            for i in v {
                let c = clip(&r.phrases[i].clone());
                r.got(i, c);
            }
        }
    }
    fn word(r: &mut Reader) -> (usize, String) {
        let s = r.spot().unwrap();
        (s.i, s.word.map_or(String::new(), |(a, b)| r.phrases[s.i].text.chars().skip(a).take(b - a).collect()))
    }
    #[test]
    fn do_som_para_o_texto() {
        let (mut r, t) = start("Um dois. Três quatro.\n\nFim.");
        r.play(0, 0);
        assert_eq!(r.spot(), Some(Spot { i: 0, word: None }));
        fill(&mut r);
        assert_eq!(word(&mut r), (0, "Um".into()));
        t.set(0.35);
        assert_eq!(word(&mut r), (0, "dois.".into()));
        // 0,8 s de fala e 0,28 de pausa: a segunda começa em 1,08.
        t.set(0.72);
        assert_eq!(word(&mut r), (0, "dois.".into()));
        t.set(0.02);
        assert_eq!(word(&mut r), (1, "Três".into()));
        t.set(0.6);
        assert_eq!(word(&mut r), (1, "quatro.".into()));
        assert!(!r.over());
        t.set(60.0);
        assert_eq!(word(&mut r), (2, "Fim.".into()));
        assert!(r.over());
    }
    #[test]
    fn junta_os_trechos_sem_buraco() {
        let (mut r, t) = start(&"Uma frase de tamanho médio aqui. ".repeat(60));
        r.play(0, 0);
        fill(&mut r);
        // Prepara só um pouco à frente, e segue preparando antes de acabar.
        assert!(r.next > 5 && r.next < 15, "{}", r.next);
        let mut before = 0;
        for _ in 0..440 {
            t.set(0.5);
            r.feed();
            fill(&mut r);
            let s = r.spot().unwrap();
            assert!(s.i == before || s.i == before + 1);
            before = s.i;
            assert!(r.next == 60 || r.ready() > 5.0);
        }
        assert!(before == 59 && r.over() && r.queue.len() == 1);
    }
    #[test]
    fn pula_e_pausa() {
        let (mut r, t) = start("Primeira frase. Segunda frase. Terceira frase.");
        r.play(1, 0);
        fill(&mut r);
        t.set(1.0);
        assert_eq!(word(&mut r), (1, "frase.".into()));
        r.pause(true);
        t.set(50.0);
        assert_eq!((word(&mut r), r.state), ((1, "frase.".into()), State::Paused));
        // Trocar a voz recomeça na mesma palavra, e continua em pausa.
        let turn = r.turn;
        r.renew();
        r.again();
        r.again();
        assert!(r.turn > turn);
        fill(&mut r);
        assert_eq!((word(&mut r), r.state), ((1, "frase.".into()), State::Paused));
        r.pause(false);
        t.set(1.0);
        assert_eq!(word(&mut r).0, 2);
        r.play(9, 0);
        assert_eq!((r.state, r.spot()), (State::Off, None));
        assert!(r.want().is_empty());
    }
    #[test]
    fn tempo_que_falta() {
        let (mut r, t) = start("Uma frase para medir o tempo da voz agora. Outra frase para medir o tempo da voz.");
        let (_, guess) = r.times(None);
        assert!(guess > 4.0 && guess < 8.0, "{guess}");
        assert_eq!(r.times(Some(1)).0, r.est(0, PACE));
        r.play(0, 0);
        fill(&mut r);
        t.set(3.0);
        let (at, all) = r.times(None);
        assert!((at - 3.0).abs() < 0.01 && (all - (4.2 + 0.28 + 3.8 + 0.6)).abs() < 0.11, "{at} {all}");
        assert_eq!((r.at_part(0.0), r.at_part(0.3), r.at_part(0.7), r.at_part(1.0)), (0, 0, 1, 1));
    }
    #[test]
    fn volume() {
        assert_eq!((loud(&[1000, -1000], 1.0), loud(&[1000], 0.5), loud(&[1000], 0.0)), (vec![1000, -1000], vec![250], vec![0]));
    }
}
