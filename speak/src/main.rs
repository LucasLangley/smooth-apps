//! Lê textos em voz alta com as vozes do Windows, marcando a palavra que está sendo lida.
#![windows_subsystem = "windows"]

mod out;
mod reader;
mod save;
mod text;
mod voice;

use reader::{Reader, State};
use save::{Done, Order, Shared};
use smooth_base::area::Area;
use smooth_base::field::{word, Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE};
use smooth_base::win::{self, Ev};
use smooth_base::{lang, lock, ops, pick, style, tr};
use smooth_compose::painter::Para;
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use text::clock;
use voice::{How, Voice};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TICK: usize = MINE;
/// Parou de escrever: hora de refazer as frases.
const REST: usize = MINE + 1;
const DECK: f32 = 164.0;
/// Mais que isto a caixa não mostra com folga; é mais que um livro comum.
const MOST: usize = 600_000;
const COPIED: &str = "--copiado";
const KINDS: &str = "*.txt;*.md";
/// A linha da caixa de texto.
const ROW: f32 = 20.0;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Text,
    Open,
    Save,
    Stop,
    Play,
    Go(i32),
    Voices,
    Voice(Option<usize>),
    More,
    Seek,
    Rate,
    Pitch,
    Loud,
    Cancel,
    Leave,
}
/// O que a thread das vozes faz.
enum Job {
    List,
    Say(u64, usize, String, How),
}
enum News {
    Voices(Vec<Voice>),
    Said(u64, usize, std::result::Result<voice::Clip, String>),
    Saved(PathBuf, Done),
}
struct Saving {
    shared: Arc<Shared>,
    total: usize,
    work: Option<JoinHandle<()>>,
}
struct App {
    dir: PathBuf,
    text: Field,
    area: Area,
    /// O mesmo texto com as mesmas quebras, para achar onde está cada frase.
    page: Option<(Para, f32)>,
    /// O texto mudou, e as frases ainda não.
    stale: bool,
    words: usize,
    tongue: Option<&'static str>,
    reader: Reader,
    voices: Option<Vec<Voice>>,
    names: Vec<&'static str>,
    chosen: String,
    pitch: f32,
    /// Pediram para ler antes de as vozes chegarem.
    eager: bool,
    fails: usize,
    /// O que está à vista: a frase e a palavra marcadas, e o segundo no mostrador.
    shown: (Option<reader::Spot>, u64),
    goal: Option<f32>,
    /// A pessoa rolou: a caixa espera um pouco antes de voltar a acompanhar.
    alone: Option<Instant>,
    /// Arrastando a linha do tempo.
    seek: Option<f32>,
    held: bool,
    file: Option<PathBuf>,
    back: Vec<Field>,
    ahead: Vec<Field>,
    /// Quando foi a última letra: as seguidas se desfazem juntas.
    typed: Option<Instant>,
    saving: Option<Saving>,
    turn: Arc<AtomicU64>,
    jobs: Sender<Job>,
    tx: Sender<News>,
    rx: Receiver<News>,
}

struct Plan {
    card: Rect,
    page: Rect,
    deck: Rect,
    seek: Rect,
    keys: Rect,
    voice: Rect,
    sliders: [Rect; 3],
}
fn plan(w: f32, h: f32) -> Plan {
    let deck = rect(16.0, h - DECK - 16.0, w - 32.0, DECK);
    let card = rect(16.0, BAR + 2.0, w - 32.0, deck.y - 12.0 - BAR - 2.0);
    let (x, wide) = (deck.x + 18.0, deck.w - 36.0);
    let gap = if wide > 600.0 { 28.0 } else { 18.0 };
    let one = (wide - 3.0 * gap) / 4.6;
    let from = x + one * 1.6 + gap;
    Plan {
        card,
        page: card.inset(18.0, 14.0),
        deck,
        seek: rect(x + 56.0, deck.y + 12.0, wide - 56.0 - 116.0, 22.0),
        keys: rect(x, deck.y + 40.0, wide, 48.0),
        voice: rect(x, deck.y + 118.0, one * 1.6, 32.0),
        sliders: [0.0, 1.0, 2.0].map(|i| rect(from + 8.0 + i * (one + gap), deck.y + 122.0, one - 16.0, 24.0)),
    }
}
/// A velocidade cresce por vezes, não por soma: o meio do caminho entre metade e o triplo.
fn rate(v: f32) -> f64 {
    ((0.5 * 6f64.powf(v.clamp(0.0, 1.0) as f64)) * 20.0).round() / 20.0
}
fn unrate(r: f64) -> f32 {
    ((r / 0.5).ln() / 6f64.ln()).clamp(0.0, 1.0) as f32
}
fn comma(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', lang::comma())
}
fn home() -> String {
    let mut b = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut b) };
    String::from_utf16_lossy(&b[..(n - 1).max(0) as usize])
}
fn clean(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(MOST).collect()
}
/// Um nome de arquivo tirado do começo do texto.
fn title(s: &str) -> String {
    let s: String = s.trim().lines().next().unwrap_or("").chars().filter(|c| ops::allowed(*c)).collect();
    let mut n = String::new();
    for w in s.split_whitespace() {
        if !n.is_empty() && n.chars().count() + w.chars().count() > 40 {
            break;
        }
        n += if n.is_empty() { "" } else { " " };
        n.extend(w.chars().take(40));
    }
    let n = n.trim_matches(['.', ' ', ',', ':', ';']).to_string();
    if n.is_empty() { tr!("Leitura").into() } else { n }
}
/// Nos testes, um texto inventado e o que se quer ver.
fn scene() -> String {
    if cfg!(debug_assertions) { std::env::var("SMOOTH_SPEAK_CENA").unwrap_or_default() } else { String::new() }
}
fn sample() -> String {
    let s = tr!("O farol da ilha\n\nTodas as tardes, o faroleiro subia os cento e doze degraus com a mesma calma. Levava uma lanterna, um caderno e um pedaço de pão. Lá de cima, o mar parecia um tecido azul que alguém sacudia devagar.\n\nNaquele dia, porém, algo estava diferente. As gaivotas tinham ido embora cedo, e o vento cheirava a chuva. Ele abriu o caderno e anotou: “Céu fechado às 17h30. Dois barcos ao norte.” Depois acendeu a lâmpada e esperou.\n\nO primeiro barco passou sem pressa. O segundo demorou... e só apareceu quando a noite já tinha caído. O faroleiro sorriu, fechou o caderno e desceu para o jantar.");
    if scene() == "longo" { [s; 40].join("\n\n") } else { s.into() }
}

fn worker(jobs: Receiver<Job>, tx: Sender<News>, turn: Arc<AtomicU64>, bell: impl Fn()) {
    voice::enter();
    let mut speaker = None;
    for j in jobs {
        let n = match j {
            Job::List => News::Voices(if scene() == "sem-voz" { vec![] } else { voice::all() }),
            Job::Say(t, ..) if t != turn.load(Ordering::Relaxed) => continue,
            Job::Say(t, i, s, how) => {
                let r = match &mut speaker {
                    Some(v) => Ok(v),
                    None => voice::Speaker::new().map(|v| speaker.insert(v)),
                };
                News::Said(t, i, r.and_then(|v| v.say(&s, &how)).map_err(|e| e.message()))
            }
        };
        if tx.send(n).is_err() {
            return;
        }
        bell();
    }
}

impl App {
    fn on(&self) -> bool {
        self.reader.state != State::Off
    }
    fn voice(&self) -> Option<&Voice> {
        voice::choose(self.voices.as_deref()?, &self.chosen, self.tongue, &home())
    }
    fn how(&self) -> How {
        How { voice: self.voice().map_or(String::new(), |v| v.id.clone()), rate: self.reader.rate, pitch: self.pitch as f64 }
    }
    /// Refaz as frases, se o texto mudou desde a última vez.
    fn fresh(&mut self) {
        if std::mem::take(&mut self.stale) {
            let s = self.text.string();
            self.words = s.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
            self.tongue = text::tongue(&s);
            self.reader.set(text::split(&s));
        }
    }
    fn empty(&self) -> bool {
        self.reader.phrases.is_empty()
    }
    /// Guarda como estava, para o Ctrl+Z.
    fn note(&mut self, typing: bool) {
        let now = Instant::now();
        let last = if typing { self.typed.replace(now) } else { self.typed.take() };
        if !typing || last.is_none_or(|t| now - t > Duration::from_secs(1)) {
            self.back.push(self.text.clone());
            if self.back.len() > 20 {
                self.back.remove(0);
            }
        }
        self.ahead.clear();
    }
    fn changed(&mut self, d: &mut Desk<Self>) {
        self.stale = true;
        self.area.follow = true;
        d.timer(REST, 200);
        d.paint();
    }
    fn put(&mut self, d: &mut Desk<Self>, s: &str) {
        self.halt(d);
        if !self.text.is_empty() {
            self.note(false);
        }
        self.text = Field::new(s);
        self.text.mark(0, 0);
        self.changed(d);
        self.tell(d);
    }
    fn undo(&mut self, d: &mut Desk<Self>, redo: bool) {
        let (from, to) = if redo { (&mut self.ahead, &mut self.back) } else { (&mut self.back, &mut self.ahead) };
        if let Some(f) = from.pop() {
            to.push(std::mem::replace(&mut self.text, f));
            self.typed = None;
            self.changed(d);
        }
    }
    fn open(&mut self, d: &mut Desk<Self>, p: &Path) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let big = std::fs::metadata(p).is_ok_and(|m| m.len() > 32 << 20);
        let known = p.extension().is_some_and(|e| ["txt", "md", "markdown", "text", "log"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !known || big {
            return d.say(if big { tr!("{} é grande demais", name) } else { tr!("Só abro textos: .txt e .md").into() });
        }
        match text::load(p) {
            Ok(s) => {
                let cut = s.chars().nth(MOST).is_some();
                self.put(d, &clean(&s));
                self.file = Some(p.into());
                self.tell(d);
                if cut {
                    d.say(tr!("O texto é muito longo: abri só o começo"));
                }
            }
            Err(e) => d.say(tr!("Não consegui abrir {}: {}", name, e)),
        }
    }
    /// Lê o que está copiado.
    fn copied(&mut self, d: &mut Desk<Self>) {
        let s = if cfg!(debug_assertions) { sample() } else { ops::text().unwrap_or_default() };
        if s.trim().is_empty() {
            return d.say(tr!("Não há texto copiado"));
        }
        self.put(d, &clean(&s));
        self.file = None;
        self.start(d);
    }
    fn start(&mut self, d: &mut Desk<Self>) {
        self.fresh();
        if self.empty() {
            return d.say(tr!("Escreva, cole ou abra um texto primeiro"));
        }
        // No fim do texto, onde o cursor fica depois de colar, começa do início.
        let at = self.text.span().0;
        let last = self.reader.phrases.last().map_or(0, |p| p.to);
        let i = if at >= last { 0 } else { text::find(&self.reader.phrases, at).unwrap_or(0) };
        self.play(d, i);
    }
    fn play(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(all) = &self.voices else {
            self.eager = true;
            return;
        };
        if all.is_empty() {
            return;
        }
        if let (false, Some(t), Some(v)) = (self.on(), self.tongue.filter(|_| self.chosen.is_empty()), self.voice()) {
            if !v.lang.to_lowercase().starts_with(t) {
                d.say(tr!("Não há voz na língua deste texto. O botão + instala outras."));
            }
        }
        (self.fails, self.alone, self.typed) = (0, None, None);
        self.reader.play(i, 0);
        d.timer(TICK, 40);
        self.pump();
        self.show(d);
    }
    /// Pede à thread das vozes o que falta preparar.
    fn pump(&mut self) {
        let how = self.how();
        let v = self.reader.want();
        self.turn.store(self.reader.turn, Ordering::Relaxed);
        for i in v {
            let _ = self.jobs.send(Job::Say(self.reader.turn, i, self.reader.phrases[i].text.clone(), how.clone()));
        }
    }
    fn halt(&mut self, d: &mut Desk<Self>) {
        self.eager = false;
        if let Some(s) = self.reader.spot() {
            let at = self.reader.phrases[s.i].from;
            self.text.mark(at, at);
        }
        self.reader.stop();
        self.turn.store(self.reader.turn, Ordering::Relaxed);
        self.goal = None;
        d.stop(TICK);
        self.tell(d);
        d.paint();
    }
    fn go(&mut self, d: &mut Desk<Self>, by: i32) {
        self.fresh();
        let Some(last) = self.reader.phrases.len().checked_sub(1) else { return };
        let now = match self.reader.spot() {
            Some(s) => s.i,
            None => text::find(&self.reader.phrases, self.text.caret).unwrap_or(0),
        };
        self.jump(d, (now as i32 + by).clamp(0, last as i32) as usize);
    }
    /// Vai para uma frase; parado, só leva o cursor até ela.
    fn jump(&mut self, d: &mut Desk<Self>, i: usize) {
        if self.on() {
            let held = self.reader.state == State::Paused;
            self.play(d, i);
            self.reader.pause(held);
        } else if let Some(p) = self.reader.phrases.get(i) {
            self.text.mark(p.from, p.from);
            self.area.follow = true;
        }
        self.tell(d);
        d.paint();
    }
    /// A voz, a velocidade ou o tom mudaram: refaz daqui em diante.
    fn retune(&mut self, d: &mut Desk<Self>) {
        self.reader.renew();
        self.reader.again();
        self.pump();
        self.tell(d);
        d.store();
        d.paint();
    }
    /// Marca no texto o que se ouve e leva a caixa até lá.
    fn show(&mut self, d: &mut Desk<Self>) {
        let Some(s) = self.reader.spot() else { return };
        let sec = self.reader.times(None).0 as u64;
        if self.shown != (Some(s), sec) {
            self.shown = (Some(s), sec);
            let p = &self.reader.phrases[s.i];
            let (a, b) = s.word.map_or((p.from, p.from), |w| (p.from + w.0, p.from + w.1));
            self.text.mark(a, b);
            self.tell(d);
            d.paint();
        }
        if self.alone.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) {
            return;
        }
        let room = self.area.room();
        if let (Some((page, _)), (most, top)) = (&self.page, self.area.slack()) {
            let y = page.spot(units(&self.text, self.text.span().0)).1;
            if self.goal.is_none() && (y < top || y + ROW * 2.0 > top + room.h) {
                self.goal = Some((y - room.h * 0.25).clamp(0.0, most)).filter(|g| (g - top).abs() > 1.0);
            }
            if let Some(g) = self.goal {
                let left = g - top;
                let step = if left.abs() < 2.0 || d.theme.motion.sink().is_none() { left } else { left * 0.28 };
                // A caixa anda 60 pontos a cada 120 da roda.
                if !self.area.wheel((-step * 2.0).round() as i32) || step == left {
                    self.goal = None;
                }
                d.paint();
            }
        }
    }
    fn tell(&mut self, d: &mut Desk<Self>) {
        self.fresh();
        let name = self.file.as_ref().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
        let n = match self.words {
            0 => String::new(),
            1 => tr!("1 palavra").into(),
            n => tr!("{} palavras", n),
        };
        d.sub = [name.unwrap_or_default(), n].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    }
    fn save_as(&mut self, d: &mut Desk<Self>) {
        self.fresh();
        if self.saving.is_some() {
            return;
        }
        if self.empty() {
            return d.say(tr!("Escreva, cole ou abra um texto primeiro"));
        }
        if self.voice().is_none() {
            return d.say(tr!("Sem uma voz instalada não dá para salvar"));
        }
        let name = self.file.as_ref().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).unwrap_or_else(|| title(&self.text.string()));
        // A versão de teste não abre janelas do Windows: salva na pasta dela.
        let test = cfg!(debug_assertions).then(|| self.dir.join(format!("{name}.m4a")));
        d.modal(
            move |h| test.or_else(|| pick::save(h, &[("Áudio M4A", "*.m4a"), ("Áudio WAV", "*.wav")], "m4a", &name)),
            |s, d, p| {
                if let Some(p) = p {
                    s.save(d, p);
                }
                Ok(())
            },
        );
    }
    fn save(&mut self, d: &mut Desk<Self>, to: PathBuf) {
        self.fresh();
        let order = Order { phrases: self.reader.phrases.clone(), how: self.how(), volume: self.reader.volume, to };
        let shared = Arc::new(Shared::default());
        let total = order.phrases.len();
        let (tx, bell, s) = (self.tx.clone(), d.bell(), shared.clone());
        let work = std::thread::spawn(move || {
            let r = save::run(&order, &s, &bell);
            let _ = tx.send(News::Saved(order.to, r));
            bell();
        });
        self.saving = Some(Saving { shared, total, work: Some(work) });
        d.paint();
    }
    /// Cancela e espera o arquivo provisório sumir.
    fn drop_save(&mut self) {
        if let Some(mut s) = self.saving.take() {
            s.shared.stop.store(true, Ordering::Relaxed);
            if let Some(w) = s.work.take() {
                let _ = w.join();
            }
        }
    }
    fn news(&mut self, d: &mut Desk<Self>, n: News) {
        match n {
            News::Voices(v) => {
                if self.voices.as_ref() != Some(&v) {
                    self.names = v.iter().map(|v| &*Box::leak(format!("{} ({})", v.name, v.lang).into_boxed_str())).collect();
                    self.voices = Some(v);
                }
                if std::mem::take(&mut self.eager) {
                    self.start(d);
                }
            }
            News::Said(t, i, r) if t == self.reader.turn && self.on() => {
                match r {
                    Ok(c) => {
                        self.fails = 0;
                        self.reader.got(i, c);
                    }
                    Err(e) => {
                        self.fails += 1;
                        if self.fails >= 3 || self.fails >= self.reader.phrases.len() {
                            self.halt(d);
                            return d.say(tr!("A voz não conseguiu ler: {}", e));
                        }
                        self.reader.fail(i);
                    }
                }
                if !self.on() {
                    self.halt(d);
                    return d.say(tr!("Não encontrei uma saída de som"));
                }
                self.pump();
                self.show(d);
            }
            News::Said(..) => {}
            News::Saved(p, r) => {
                if self.saving.take().is_none() {
                    return;
                }
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match r {
                    Ok(true) => d.say(tr!("Áudio salvo: {}", name)),
                    Ok(false) => d.say(tr!("Cancelado: nada foi salvo")),
                    Err(e) => d.say(tr!("Não consegui salvar o áudio. {}", e)),
                }
            }
        }
    }

    fn draw_text(&mut self, p: &mut Painter, ui: &mut Ui<Act>, q: &Plan) {
        let pal = ui.pal;
        ui.card(p, q.card);
        if self.text.is_empty() {
            p.text(tr!("Escreva ou cole um texto aqui (Ctrl+V), ou solte um arquivo .txt ou .md."), rect(q.page.x, q.page.y, q.page.w, 60.0), TextStyle { wrap: true, ..style(13.0, 400, pal.faint, Align::Left) });
        }
        let on = self.on();
        // O texto vai por cima do clique, que pega a folha toda.
        ui.text(q.card.inset(4.0, 4.0), Act::Text);
        let r = rect(q.page.x, q.page.y, q.page.w - 6.0, q.page.h);
        let caret = self.area.draw(p, &pal, r, &self.text, !on);
        if !on {
            ui.caret = caret;
            self.page = None;
        } else {
            if self.page.as_ref().is_none_or(|x| x.1 != r.w) {
                let kind = p.shared().kind("", 13.0, 450, true, ROW);
                self.page = kind.and_then(|k| p.shared().para(&k, &self.text.string(), r.w, 0.0)).ok().map(|x| (x, r.w));
            }
            if let (Some((page, _)), Some(s)) = (&self.page, self.shown.0) {
                let (f, top) = (&self.reader.phrases[s.i], self.area.slack().1);
                p.clip(r.inset(-4.0, 0.0));
                for b in page.boxes(units(&self.text, f.from), units(&self.text, f.to)) {
                    p.fill(rect(r.x + b.x - 2.0, r.y - top + b.y, b.w + 4.0, b.h), 4.0, pal.accent.alpha(0.16));
                }
                p.unclip();
            }
        }
        let (most, top) = self.area.slack();
        if most > 1.0 {
            let long = (r.h * r.h / (r.h + most)).max(28.0);
            p.fill(rect(q.card.right() - 9.0, r.y + (r.h - long) * top / most, 4.0, long), 2.0, pal.faint.alpha(pal.faint.a * 0.7));
        }
    }
    fn draw_deck(&mut self, p: &mut Painter, ui: &mut Ui<Act>, q: &Plan) {
        let pal = ui.pal;
        ui.card(p, q.deck);
        if self.voices.as_ref().is_some_and(|v| v.is_empty()) {
            let r = q.deck.inset(20.0, 0.0);
            p.icon('\u{E7BA}', rect(r.x, r.y + 22.0, 22.0, 22.0), 16.0, pal.warn);
            p.text(tr!("Este Windows não tem vozes instaladas"), rect(r.x + 32.0, r.y + 22.0, r.w - 32.0, 22.0), style(14.0, 650, pal.text, Align::Left));
            let s = tr!("As vozes são do próprio Windows e funcionam sem internet. Nas configurações de fala, escolha Adicionar vozes. Quando voltar para cá, elas já aparecem.");
            p.text(s, rect(r.x + 32.0, r.y + 48.0, r.w - 32.0, 54.0), TextStyle { wrap: true, ..style(12.5, 400, pal.dim, Align::Left) });
            return ui.button(p, rect(r.x + 32.0, q.deck.bottom() - 50.0, 170.0, 34.0), tr!("Instalar vozes"), Tone::Accent, Act::More);
        }
        // A linha do tempo.
        let at = (!self.on()).then(|| text::find(&self.reader.phrases, self.text.caret).filter(|_| self.reader.phrases.last().is_some_and(|l| self.text.caret < l.to)).unwrap_or(0));
        let (mut now, all) = self.reader.times(at);
        if let Some(s) = self.seek {
            now = s as f64 * all;
        }
        let part = if all > 0.0 { (now / all) as f32 } else { 0.0 };
        ui.slider(p, q.seek, part, Act::Seek);
        p.text(&clock(now), rect(q.seek.x - 56.0, q.seek.y, 44.0, q.seek.h), style(12.0, 500, pal.dim, Align::Left));
        let left = if self.empty() {
            String::new()
        } else if self.on() {
            tr!("faltam {}", clock(all - now))
        } else {
            tr!("cerca de {}", clock(all))
        };
        p.text(&left, rect(q.seek.right() + 12.0, q.seek.y, 104.0, q.seek.h), style(12.0, 500, pal.dim, Align::Right));
        // Os botões.
        let (c, y) = (q.keys.cx(), q.keys.cy());
        let live = self.reader.state == State::On || self.eager;
        let big = rect(c - 24.0, y - 24.0, 48.0, 48.0);
        p.circle(c, y, 24.0, pal.accent);
        p.icon(if live { '\u{F8AE}' } else { '\u{F5B0}' }, big, 18.0, pal.on_accent);
        ui.still(big, Act::Play);
        let small = |x: f32| rect(x - 18.0, y - 18.0, 36.0, 36.0);
        ui.icon(p, small(c - 52.0), '\u{E892}', false, tr!("Frase anterior (Alt+←)"), Act::Go(-1));
        ui.icon(p, small(c + 52.0), '\u{E893}', false, tr!("Próxima frase (Alt+→)"), Act::Go(1));
        ui.icon(p, small(c + 94.0), '\u{E71A}', false, tr!("Parar (Esc)"), Act::Stop);
        // A voz e os ajustes.
        let label = |p: &Painter, r: Rect, s: &str, v: &str| {
            let r = rect(r.x, q.deck.y + 98.0, r.w, 18.0);
            p.text(s, r, style(12.0, 500, pal.dim, Align::Left));
            p.text(v, r, style(12.0, 600, pal.text, Align::Right));
        };
        let auto = self.chosen.is_empty();
        label(p, q.voice, if auto { tr!("Voz automática") } else { tr!("Voz") }, "");
        let r = rect(q.voice.x, q.voice.y, q.voice.w - 36.0, q.voice.h);
        p.fill(r, 11.0, pal.track);
        let name = self.voice().map_or(String::new(), |v| v.name.clone());
        p.text(&name, rect(r.x + 12.0, r.y, r.w - 34.0, r.h), style(13.0, 600, pal.text, Align::Left));
        p.icon('\u{E70D}', rect(r.right() - 24.0, r.y, 16.0, r.h), 9.0, pal.dim);
        ui.round(r, 11.0, Act::Voices);
        ui.icon(p, rect(r.right() + 4.0, r.y, 32.0, 32.0), '\u{E710}', false, tr!("Instalar mais vozes"), Act::More);
        let tone = ((self.pitch - 1.0) * 10.0).round() as i32;
        let v = [
            (tr!("Velocidade"), format!("{}×", comma(self.reader.rate)), unrate(self.reader.rate), Act::Rate),
            (tr!("Tom"), if tone > 0 { format!("+{tone}") } else { tone.to_string().replace('-', "−") }, self.pitch / 2.0, Act::Pitch),
            (tr!("Volume"), format!("{:.0}%", self.reader.volume * 100.0), self.reader.volume, Act::Loud),
        ];
        for (r, (s, n, v, a)) in q.sliders.iter().zip(v) {
            label(p, r.inset(-8.0, 0.0), s, &n);
            ui.slider(p, *r, v, a);
        }
    }
    /// O andamento do áudio que está sendo salvo, no canto da folha.
    fn draw_saving(&self, p: &Painter, ui: &mut Ui<Act>, q: &Plan) {
        let (pal, Some(s)) = (ui.pal, &self.saving) else { return };
        let r = rect(q.card.right() - 278.0, q.card.bottom() - 66.0, 268.0, 56.0);
        let part = s.shared.done.load(Ordering::Relaxed) as f32 / s.total.max(1) as f32;
        p.fill(r, 14.0, pal.solid);
        p.stroke(r, 14.0, 1.0, pal.line);
        p.text(tr!("Salvando o áudio"), rect(r.x + 14.0, r.y + 9.0, 150.0, 18.0), style(12.5, 600, pal.text, Align::Left));
        p.text(&format!("{:.0}%", part * 100.0), rect(r.x + 120.0, r.y + 9.0, r.w - 120.0 - 50.0, 18.0), style(12.5, 500, pal.dim, Align::Right));
        let bar = rect(r.x + 14.0, r.y + 36.0, r.w - 64.0, 5.0);
        p.fill(bar, 2.5, pal.track);
        p.fill(rect(bar.x, bar.y, (bar.w * part).max(5.0), bar.h), 2.5, pal.accent);
        ui.icon(p, rect(r.right() - 42.0, r.y + 11.0, 34.0, 34.0), '\u{E711}', false, tr!("Cancelar"), Act::Cancel);
    }
}
/// De letras para as unidades de UTF-16 que o desenho usa.
fn units(f: &Field, n: usize) -> usize {
    f.part(0, n).encode_utf16().count()
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSpeak", name: "Leitor", folder: if cfg!(debug_assertions) { "Smooth Speak Teste" } else { "Smooth Speak" }, icon: '\u{E767}', size: (820.0, 620.0), min: (520.0, 420.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (jobs, todo) = channel();
        let (tx, rx) = channel();
        let turn = Arc::new(AtomicU64::new(0));
        let (tx2, turn2, bell) = (tx.clone(), turn.clone(), d.bell());
        std::thread::spawn(move || worker(todo, tx2, turn2, bell));
        let _ = jobs.send(Job::List);
        win::accept(d.hwnd);
        let num = |k: &str, no: f32, a: f32, b: f32| d.saved(k).and_then(|s| s.parse().ok()).unwrap_or(no).clamp(a, b);
        let mut reader = Reader::new(out::open());
        reader.rate = num("velocidade", 1.0, 0.5, 3.0) as f64;
        reader.volume = num("volume", 1.0, 0.0, 1.0);
        let pitch = num("tom", 1.0, 0.0, 2.0);
        let mut s = App {
            dir: shell::folder(Self::ABOUT.folder).unwrap_or_default(),
            text: Field::default(),
            area: Area::default(),
            page: None,
            stale: false,
            words: 0,
            tongue: None,
            reader,
            voices: None,
            names: vec![],
            chosen: d.saved("voz").unwrap_or("").into(),
            pitch,
            eager: false,
            fails: 0,
            shown: (None, 0),
            goal: None,
            alone: None,
            seek: None,
            held: false,
            file: None,
            back: vec![],
            ahead: vec![],
            typed: None,
            saving: None,
            turn,
            jobs,
            tx,
            rx,
        };
        let old = match cfg!(debug_assertions) {
            true if scene() == "vazio" => String::new(),
            true => sample(),
            false => std::fs::read(s.dir.join("texto.txt")).map(|b| text::decode(&b)).unwrap_or_default(),
        };
        s.put(d, &old);
        match std::env::args_os().nth(1) {
            Some(a) if a == COPIED => s.copied(d),
            Some(a) => s.open(d, Path::new(&a)),
            None => {}
        }
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("voz", self.chosen.clone()), ("velocidade", self.reader.rate.to_string()), ("tom", self.pitch.to_string()), ("volume", self.reader.volume.to_string())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.saving.is_some() && !win::leaving() {
            let r = d.ask(tr!("O áudio ainda está sendo salvo"), tr!("Fechar agora cancela, e nada é salvo."), vec![Reply { text: tr!("Continuar salvando"), tone: Tone::Accent, act: None }, Reply { text: tr!("Cancelar e fechar"), tone: Tone::Plain, act: Some(Act::Leave) }]);
            return r.is_err();
        }
        self.drop_save();
        self.reader.stop();
        if !lock::swap(&self.dir.join("texto.txt"), self.text.string().as_bytes()) && !win::leaving() {
            d.say(tr!("Não consegui guardar o texto para a próxima vez"));
        }
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let q = plan(ui.size.0, ui.size.1);
        let b = ui.bar;
        let y = b.cy() - 17.0;
        ui.icon(p, rect(b.right() - 36.0, y, 34.0, 34.0), '\u{E74E}', false, tr!("Salvar em áudio (Ctrl+S)"), Act::Save);
        ui.icon(p, rect(b.right() - 74.0, y, 34.0, 34.0), '\u{E838}', false, tr!("Abrir um texto (Ctrl+O)"), Act::Open);
        self.draw_text(p, ui, &q);
        self.draw_deck(p, ui, &q);
        self.draw_saving(p, ui, &q);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let q = plan(d.size.0, d.size.1);
        let part = |r: Rect| ((at.0 - r.x) / r.w).clamp(0.0, 1.0);
        match a {
            Act::Text if self.on() => {
                if end {
                    let n = self.area.at(at, &self.text);
                    if let Some(i) = text::find(&self.reader.phrases, n) {
                        self.jump(d, i);
                    }
                }
            }
            Act::Text => {
                let i = self.area.at(at, &self.text);
                if self.held { self.text.caret = i } else { self.text.mark(i, i) }
                self.held = !end;
                self.area.follow = true;
                self.typed = None;
            }
            Act::Seek => {
                self.fresh();
                self.seek = (!end && !self.empty()).then(|| part(q.seek));
                if end && !self.empty() {
                    let i = self.reader.at_part(part(q.seek) as f64);
                    self.jump(d, i);
                }
            }
            Act::Rate => {
                self.reader.rate = rate(part(q.sliders[0]));
                if end {
                    self.retune(d);
                }
            }
            Act::Pitch => {
                self.pitch = (part(q.sliders[1]) * 20.0).round() / 10.0;
                if end {
                    self.retune(d);
                }
            }
            Act::Loud => {
                self.reader.volume = (part(q.sliders[2]) * 20.0).round() / 20.0;
                if end {
                    self.retune(d);
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Text | Act::Seek | Act::Rate | Act::Pitch | Act::Loud => {}
            Act::Open if ops::pretend() => {}
            Act::Open => d.modal(
                |h| pick::open(h, &[("Texto", KINDS)]),
                |s, d, v| {
                    if let Some(p) = v.first() {
                        s.open(d, p);
                    }
                    Ok(())
                },
            ),
            Act::Save => self.save_as(d),
            Act::Stop => self.halt(d),
            Act::Play => match self.reader.state {
                State::Off if self.eager => self.eager = false,
                State::Off => self.start(d),
                s => {
                    self.reader.pause(s == State::On);
                    self.alone = None;
                }
            },
            Act::Go(n) => self.go(d, n),
            Act::Voices => {
                let on = |yes: bool| if yes { '\u{E73E}' } else { ' ' };
                let row = |icon: char, text: &'static str, act: Act| Row::Item(Item { icon, text, keys: "", on: true, red: false, act });
                let all = self.voices.as_deref().unwrap_or_default();
                let auto = all.iter().all(|v| v.id != self.chosen);
                let mut v = vec![row(on(auto), tr!("Automática, pela língua"), Act::Voice(None)), Row::Line];
                v.extend(self.names.iter().enumerate().map(|(i, s)| row(on(all[i].id == self.chosen), s, Act::Voice(Some(i)))));
                v.extend([Row::Line, row('\u{E710}', tr!("Instalar mais vozes"), Act::More)]);
                let q = plan(d.size.0, d.size.1).voice;
                d.menu((q.x, q.y), &v)?;
            }
            Act::Voice(i) => {
                self.chosen = i.and_then(|i| self.voices.as_ref()?.get(i)).map_or(String::new(), |v| v.id.clone());
                self.retune(d);
            }
            Act::More => {
                if !ops::pretend() {
                    ops::open_in("", Path::new("ms-settings:speech"));
                }
            }
            Act::Cancel => {
                if let Some(s) = &self.saving {
                    s.shared.stop.store(true, Ordering::Relaxed);
                }
            }
            Act::Leave => {
                self.drop_save();
                if self.closing(d) {
                    d.quit();
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok(n) = self.rx.try_recv() {
                    self.news(d, n);
                }
                d.paint();
            }
            Ev::Timer(TICK) => {
                if self.reader.over() {
                    self.halt(d);
                    let n = self.text.string().chars().count();
                    self.text.mark(n, n);
                    return Ok(());
                }
                self.reader.feed();
                self.pump();
                self.show(d);
            }
            Ev::Timer(REST) => {
                d.stop(REST);
                self.tell(d);
                d.paint();
            }
            Ev::Drop => {
                for p in win::dropped().into_iter().take(1) {
                    if p.as_os_str() == COPIED { self.copied(d) } else { self.open(d, &p) }
                }
            }
            // Pode ter ido instalar uma voz.
            Ev::Active(true) if !self.on() => {
                let _ = self.jobs.send(Job::List);
            }
            Ev::Wheel(n, ..) => {
                if self.area.wheel(n) {
                    (self.goal, self.alone) = (None, Some(Instant::now()));
                    d.paint();
                }
            }
            Ev::Double(x, y) if !self.on() => {
                let i = self.area.at((x as f32 / d.k, y as f32 / d.k), &self.text);
                let t: Vec<char> = self.text.string().chars().collect();
                let a = word(&t, (i + 1).min(t.len()), false);
                let mut b = a;
                while t.get(b).is_some_and(|c| c.is_alphanumeric()) {
                    b += 1;
                }
                self.text.mark(a, b.max(i));
                d.paint();
            }
            Ev::Char(c) if !(win::held(VK_CONTROL) && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' || c == '\t') => {
                if self.on() {
                    // Com ele lendo o texto fica parado, e a barra de espaço faz a pausa.
                    if c == ' ' {
                        return self.act(d, Act::Play);
                    }
                    d.say(tr!("Pare a leitura (Esc) para mudar o texto"));
                } else {
                    self.note(true);
                    self.text.insert(&if c == '\r' { '\n' } else { c }.to_string());
                    self.changed(d);
                }
            }
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k)),
            _ => {}
        }
        Ok(())
    }
}
impl App {
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
        d.paint();
        match k {
            VK_F5 => return self.act(d, Act::Play),
            VK_RETURN if ctrl => return self.act(d, Act::Play),
            VK_ESCAPE => self.halt(d),
            VK_LEFT | VK_UP if alt => self.go(d, -1),
            VK_RIGHT | VK_DOWN if alt => self.go(d, 1),
            VK_O if ctrl => return self.act(d, Act::Open),
            VK_S if ctrl => return self.act(d, Act::Save),
            VK_PRIOR | VK_NEXT => {
                let n = (self.area.room().h * 1.7) as i32;
                if self.area.wheel(if k == VK_PRIOR { n } else { -n }) {
                    (self.goal, self.alone) = (None, Some(Instant::now()));
                }
            }
            VK_C | VK_X if ctrl && !alt => {
                let t = self.text.marked();
                if !t.is_empty() && !self.on() && ops::put_text(d.hwnd, &t.replace('\n', "\r\n")).is_ok() && k == VK_X {
                    self.note(false);
                    self.text.insert("");
                    self.changed(d);
                }
            }
            VK_V | VK_Z | VK_Y | VK_X | VK_BACK | VK_DELETE if self.on() && (ctrl || matches!(k, VK_BACK | VK_DELETE)) => d.say(tr!("Pare a leitura (Esc) para mudar o texto")),
            _ if self.on() => {}
            VK_V if ctrl && !alt => {
                let t = clean(&ops::text().unwrap_or_default());
                if !t.is_empty() {
                    self.note(false);
                    self.text.insert(&t);
                    self.changed(d);
                }
            }
            VK_Z if ctrl && !alt => self.undo(d, shift),
            VK_Y if ctrl && !alt => self.undo(d, true),
            VK_UP | VK_DOWN | VK_HOME | VK_END if !ctrl => {
                self.area.step(&mut self.text, k, shift);
                self.typed = None;
            }
            _ => {
                if matches!(k, VK_BACK | VK_DELETE) {
                    self.note(true);
                }
                match self.text.key(k, ctrl, shift) {
                    Did::Nothing => {}
                    Did::Moved => (self.area.follow, self.typed) = (true, None),
                    Did::Changed => self.changed(d),
                }
            }
        }
        Ok(())
    }
}
fn main() {
    // Duas leituras ao mesmo tempo não se entendem: a janela aberta recebe o pedido.
    let sent = match std::env::args_os().nth(1) {
        Some(a) if a == COPIED => win::hand_text(App::ABOUT.class, a),
        a => win::hand_over(App::ABOUT.class, a.as_ref().map(Path::new)),
    };
    if !sent {
        shell::run::<App>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn as_partes_nao_se_cobrem() {
        for (w, h) in [(520.0, 420.0), (820.0, 620.0), (1900.0, 1000.0)] {
            let q = plan(w, h);
            assert!(q.card.h > 150.0 && q.card.bottom() < q.deck.y);
            let row = [q.voice, q.sliders[0], q.sliders[1], q.sliders[2]];
            assert!(row.windows(2).all(|v| v[0].right() + 8.0 < v[1].x - 7.0), "{row:?}");
            assert!(row[3].right() + 8.0 <= q.deck.right() && row[1].w > 60.0 && q.voice.w > 120.0);
        }
    }
    #[test]
    fn velocidade_vai_e_volta() {
        assert_eq!((rate(0.0), rate(1.0), rate(unrate(1.0)), rate(unrate(1.25))), (0.5, 3.0, 1.0, 1.25));
        assert_eq!((comma(1.0), comma(0.5).len()), ("1".into(), 3));
    }
    #[test]
    fn nome_do_arquivo() {
        assert_eq!(title("  O farol: capítulo 1.\nresto"), "O farol capítulo 1");
        assert_eq!(title("uma linha que vai muito além do que cabe num nome de arquivo"), "uma linha que vai muito além do que cabe");
        assert_eq!(title(&"x".repeat(200)).len(), 40);
        assert!(!title("???").is_empty());
        assert_eq!(clean("a\r\nb\u{7}\tc"), "a\nb\tc");
    }
}
