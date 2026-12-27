#![windows_subsystem = "windows"]
//! Smooth Voice: grava o microfone ou o som do computador, e guarda tudo numa pasta só.
mod sound;

use smooth_base::tr;
use smooth_base::field::{Did, Field};
use smooth_base::files::{self, Entry, Sort};
use smooth_base::menu::{Item, Row};
use smooth_base::ops::{self, Op};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::style;
use smooth_base::win::{self, Ev};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::rgb;
use smooth_shapes::{rect, Rect};
use sound::{Recorder, Source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::*;
use windows::Storage::StorageFile;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Music, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

const TICK: usize = MINE;
const TOP: f32 = 248.0;
const ROW: f32 = 58.0;
const DRAFT: &str = "gravando.wav.parte";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Record,
    Pause,
    Done,
    Drop,
    DropYes,
    Sources,
    Use(usize),
    Kind,
    Pick(usize),
    Play,
    Jump(i32),
    Seek,
    Rename(usize),
    Name,
    Recycle(usize),
    Folder,
    Out,
}
enum Found {
    Length(PathBuf, f64),
    Wave(PathBuf, Vec<f32>),
    Saved(std::result::Result<PathBuf, String>),
}
struct Take {
    e: Entry,
    secs: f64,
}
struct Voice {
    dir: PathBuf,
    takes: Vec<Take>,
    /// Escolhida, com a onda dela.
    pick: Option<PathBuf>,
    wave: Vec<f32>,
    player: MediaPlayer,
    ended: Receiver<()>,
    rec: Option<Recorder>,
    paused: bool,
    saving: bool,
    source: Source,
    mics: Vec<(String, String)>,
    m4a: bool,
    rename: Option<(PathBuf, Field)>,
    from: f32,
    selecting: bool,
    seek: Option<f32>,
    live: Arc<AtomicU32>,
    tx: Sender<Found>,
    found: Receiver<Found>,
}

fn home() -> PathBuf {
    if cfg!(debug_assertions) {
        return shell::folder(Voice::ABOUT.folder).unwrap_or_default().join("gravacoes");
    }
    unsafe { SHGetKnownFolderPath(&FOLDERID_Music, KF_FLAG_DEFAULT, None).ok().and_then(|p| p.to_string().ok()) }.map(PathBuf::from).unwrap_or_default().join(tr!("Gravações"))
}
fn time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}
/// "Gravação 26-12 às 18h43", com um número se já houver uma.
fn fresh(dir: &Path, ext: &str) -> PathBuf {
    let t = unsafe { GetLocalTime() };
    let name = tr!("Gravação {}-{} às {}h{}", format_args!("{:02}", t.wDay), format_args!("{:02}", t.wMonth), format_args!("{:02}", t.wHour), format_args!("{:02}", t.wMinute));
    (1..).map(|i| dir.join(if i == 1 { format!("{name}.{ext}") } else { format!("{name} ({i}).{ext}") })).find(|p| !p.exists()).unwrap()
}
/// O rascunho em WAV vira o arquivo final.
fn finish(dir: &Path, draft: &Path, m4a: bool) -> std::result::Result<PathBuf, String> {
    if m4a {
        let to = fresh(dir, "m4a");
        match sound::to_m4a(draft, &to) {
            Ok(()) => {
                let _ = std::fs::remove_file(draft);
                return Ok(to);
            }
            // Sem o compressor, fica em WAV: melhor grande do que perdido.
            Err(_) => drop(std::fs::remove_file(&to)),
        }
    }
    let to = fresh(dir, "wav");
    std::fs::rename(draft, &to).map_err(|e| tr!("Não consegui guardar a gravação: {}", e))?;
    Ok(to)
}

impl Voice {
    fn draft(&self) -> PathBuf {
        self.dir.join(DRAFT)
    }
    fn list(&mut self, d: &Desk<Self>) {
        let mut v: Vec<Entry> = files::list(&self.dir).unwrap_or_default().into_iter().filter(|e| ["m4a", "wav", "mp3", "wma", "flac"].contains(&e.ext().as_str())).collect();
        files::sort(&mut v, Sort::Time, true);
        let old = std::mem::take(&mut self.takes);
        self.takes = v.into_iter().map(|e| Take { secs: old.iter().find(|o| o.e == e).map_or(0.0, |o| o.secs), e }).collect();
        let miss: Vec<PathBuf> = self.takes.iter().filter(|t| t.secs == 0.0).map(|t| t.e.path.clone()).collect();
        if !miss.is_empty() {
            let (tx, bell) = (self.tx.clone(), d.bell());
            std::thread::spawn(move || {
                for p in miss {
                    let s = sound::length(&p).unwrap_or(-1.0);
                    if tx.send(Found::Length(p, s)).is_err() {
                        return;
                    }
                }
                bell();
            });
        }
    }
    fn chosen(&self) -> Option<&Take> {
        self.takes.iter().find(|t| Some(&t.e.path) == self.pick.as_ref())
    }
    fn choose(&mut self, d: &mut Desk<Self>, p: Option<PathBuf>, play: bool) {
        self.wave.clear();
        self.seek = None;
        self.pick = p.clone();
        let id = self.live.fetch_add(1, Ordering::Relaxed) + 1;
        d.paint();
        let Some(p) = p else {
            let _ = self.player.SetSource(None);
            return;
        };
        let open = || -> Result<()> {
            let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_path()))?.join()?;
            self.player.SetSource(&MediaSource::CreateFromStorageFile(&f)?)?;
            if play { self.player.Play() } else { self.player.Pause() }
        };
        if open().is_err() {
            d.say(tr!("Não consegui abrir esta gravação"));
        }
        let (tx, bell, live) = (self.tx.clone(), d.bell(), self.live.clone());
        std::thread::spawn(move || {
            if let Ok(v) = sound::wave(&p, || live.load(Ordering::Relaxed) == id) {
                let _ = tx.send(Found::Wave(p, v));
                bell();
            }
        });
        self.pace(d);
    }
    fn playing(&self) -> bool {
        self.player.PlaybackSession().and_then(|s| s.PlaybackState()).is_ok_and(|s| s == MediaPlaybackState::Playing || s == MediaPlaybackState::Opening)
    }
    fn position(&self) -> f64 {
        self.player.PlaybackSession().and_then(|s| s.Position()).map_or(0.0, |t| t.Duration as f64 / 1e7)
    }
    fn length(&self) -> f64 {
        self.player.PlaybackSession().and_then(|s| s.NaturalDuration()).map(|t| t.Duration as f64 / 1e7).ok().filter(|n| *n > 0.0 && *n < 1e8).or(self.chosen().map(|t| t.secs)).unwrap_or(0.0)
    }
    fn seek_to(&self, s: f64) -> Result<()> {
        self.player.PlaybackSession()?.SetPosition(TimeSpan { Duration: (s.clamp(0.0, self.length()) * 1e7) as i64 })
    }
    fn pace(&self, d: &Desk<Self>) {
        if self.rec.is_some() || self.pick.is_some() { d.timer(TICK, 33) } else { d.stop(TICK) }
    }
    fn begin(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.saving {
            return Ok(());
        }
        let _ = self.player.Pause();
        self.pick = None;
        self.rename = None;
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            d.say(tr!("Não consegui criar a pasta das gravações: {}", e));
            return Ok(());
        }
        self.rec = Some(Recorder::start(self.source.clone(), self.draft(), d.bell()));
        self.paused = false;
        // Uma gravação longa não pode ser cortada porque o computador dormiu.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        self.pace(d);
        d.scroll_to(0.0, None)
    }
    fn halt(&mut self, d: &Desk<Self>) -> Option<std::result::Result<(), String>> {
        let r = self.rec.take()?.stop();
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        self.pace(d);
        Some(r)
    }
    fn done(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let some = self.rec.as_ref().is_some_and(|r| r.secs() > 0.2);
        if let Some(Err(e)) = self.halt(d) {
            d.say(e);
        }
        if !some {
            let _ = std::fs::remove_file(self.draft());
            return Ok(());
        }
        self.saving = true;
        let (tx, bell, dir, draft, m4a) = (self.tx.clone(), d.bell(), self.dir.clone(), self.draft(), self.m4a);
        std::thread::spawn(move || {
            let _ = tx.send(Found::Saved(finish(&dir, &draft, m4a)));
            bell();
        });
        Ok(())
    }
    fn name(&self) -> String {
        match &self.source {
            Source::Default => tr!("Microfone padrão").into(),
            Source::Computer => tr!("Som do computador").into(),
            Source::Mic(id) => self.mics.iter().find(|m| m.0 == *id).map_or(tr!("Microfone padrão").into(), |m| m.1.clone()),
        }
    }
    fn rename(&mut self, d: &mut Desk<Self>) {
        let Some((p, f)) = self.rename.take() else { return };
        let stem = f.string().trim().to_string();
        let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let to = p.with_file_name(format!("{stem}{ext}"));
        if stem.is_empty() || to == p {
            return;
        }
        if ops::exists(&to) {
            return d.say(tr!("Já existe uma gravação com esse nome"));
        }
        // O player segura o arquivo aberto.
        let open = self.pick.as_ref() == Some(&p);
        if open {
            let _ = self.player.SetSource(None);
        }
        let r = std::fs::rename(&p, &to);
        if let Err(e) = &r {
            d.say(tr!("Não deu para mudar o nome: {}", e));
        }
        self.list(d);
        if open {
            self.choose(d, Some(if r.is_ok() { to } else { p }), false);
        }
    }
    fn wave_at(&self, w: f32) -> Rect {
        rect(PAD + 18.0, BAR + 18.0, w - PAD * 2.0 - 36.0, 92.0)
    }
    fn bars(&self, p: &Painter, r: Rect, v: &[f32], done: f32, on: smooth_shapes::color::Color, off: smooth_shapes::color::Color) {
        let step = r.w / v.len().max(1) as f32;
        for (i, h) in v.iter().enumerate() {
            // Voz baixa também precisa aparecer.
            let h = (h.powf(0.6) * r.h).clamp(3.0, r.h);
            let x = r.x + i as f32 * step;
            p.fill(rect(x + step * 0.2, r.cy() - h / 2.0, step * 0.6, h), step * 0.3, if (i as f32 + 0.5) / v.len() as f32 <= done { on } else { off });
        }
    }
}

impl Program for Voice {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothVoice", name: "Gravador de voz", folder: "Smooth Voice", icon: '\u{E720}', size: (520.0, 640.0), min: (400.0, 460.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let player = MediaPlayer::new()?;
        player.SetIsMuted(cfg!(debug_assertions))?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let (end, ended) = channel();
        let bell = d.bell();
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            let _ = end.send(());
            bell();
            Ok(())
        }))?;
        let (tx, found) = channel();
        let source = match d.saved("origem") {
            Some("computador") => Source::Computer,
            Some(s) if !s.is_empty() => Source::Mic(s.into()),
            _ => Source::Default,
        };
        let mut v = Voice {
            dir: home(),
            takes: vec![],
            pick: None,
            wave: vec![],
            player,
            ended,
            rec: None,
            paused: false,
            saving: false,
            source,
            mics: sound::mics(),
            m4a: d.saved("formato") != Some("wav"),
            rename: None,
            from: 0.0,
            selecting: false,
            seek: None,
            live: Arc::new(AtomicU32::new(0)),
            tx,
            found,
        };
        d.free = 38.0;
        // Um rascunho esquecido é uma gravação que a luz ou o Windows interrompeu.
        let lost = v.draft();
        if std::fs::metadata(&lost).is_ok_and(|m| m.len() > 48_000) && !v.dir.as_os_str().is_empty() {
            v.saving = true;
            let (tx, bell, dir, m4a) = (v.tx.clone(), d.bell(), v.dir.clone(), v.m4a);
            std::thread::spawn(move || {
                let _ = tx.send(Found::Saved(finish(&dir, &lost, m4a)));
                bell();
            });
        }
        v.list(d);
        Ok(v)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let s = match &self.source {
            Source::Default => String::new(),
            Source::Computer => "computador".into(),
            Source::Mic(id) => id.clone(),
        };
        vec![("origem", s), ("formato", if self.m4a { "m4a" } else { "wav" }.into())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // Fechar no meio não perde nada: guarda antes de sair.
        if self.halt(d).is_some() {
            let _ = finish(&self.dir, &self.draft(), self.m4a);
        }
        true
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        ui.icon(p, rect(ui.bar.right() - 34.0, 11.0, 34.0, 34.0), '\u{E8B7}', false, tr!("Abrir a pasta das gravações"), Act::Folder);
        let c = rect(PAD, BAR, w - PAD * 2.0, TOP - 14.0);
        ui.card(p, c);
        let r = self.wave_at(w);
        let red = rgb(0xe5484d);
        let y = c.y + 116.0;
        let b = c.bottom() - 64.0;
        if let Some(rec) = &self.rec {
            let n = (r.w / 5.0) as usize;
            let v = {
                let all = rec.shared.peaks.lock().unwrap();
                let mut v = vec![0.0; n.saturating_sub(all.len())];
                v.extend(&all[all.len().saturating_sub(n)..]);
                v
            };
            self.bars(p, r, &v, 1.0, if self.paused { pal.dim } else { red }, pal.faint);
            p.text(&time(rec.secs()), rect(c.x, y, c.w, 44.0), style(34.0, 650, pal.text, Align::Center));
            ui.button(p, rect(c.cx() - 170.0, b, 108.0, 44.0), tr!("Descartar"), Tone::Plain, Act::Drop);
            ui.button(p, rect(c.cx() - 54.0, b, 108.0, 44.0), if self.paused { tr!("Continuar") } else { tr!("Pausar") }, Tone::Plain, Act::Pause);
            ui.button(p, rect(c.cx() + 62.0, b, 108.0, 44.0), tr!("Concluir"), Tone::Accent, Act::Done);
            return;
        }
        if let Some(t) = self.chosen() {
            let all = self.length();
            let at = self.seek.unwrap_or(if all > 0.0 { (self.position() / all) as f32 } else { 0.0 });
            let v = sound::bars(&self.wave, (r.w / 5.0) as usize);
            self.bars(p, r, &v, at, pal.accent, pal.faint);
            ui.drag(r, Act::Seek);
            p.text(&format!("{}  /  {}", time(at as f64 * all), time(all)), rect(c.x, y, c.w, 20.0), style(13.0, 500, pal.dim, Align::Center));
            let name = t.e.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            p.text(&name, rect(c.x + 20.0, y + 20.0, c.w - 40.0, 24.0), style(15.0, 600, pal.text, Align::Center));
            let m = rect(c.cx() - 22.0, b, 44.0, 44.0);
            p.circle(m.cx(), m.cy(), 22.0, pal.accent);
            let on = self.playing();
            p.icon(if on { '\u{E769}' } else { '\u{E768}' }, m.offset(if on { 0.0 } else { 1.5 }, 0.0), 17.0, pal.on_accent);
            ui.round(m, 22.0, Act::Play);
            ui.icon(p, rect(m.x - 48.0, b + 5.0, 34.0, 34.0), '\u{ED3C}', false, tr!("Voltar 10 segundos (←)"), Act::Jump(-10));
            ui.icon(p, rect(m.right() + 14.0, b + 5.0, 34.0, 34.0), '\u{ED3D}', false, tr!("Avançar 30 segundos (→)"), Act::Jump(30));
            ui.icon(p, rect(c.x + 14.0, b + 5.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::Out);
            let g = rect(c.right() - 56.0, b + 1.0, 42.0, 42.0);
            p.oval(g, 1.6, pal.dim);
            p.circle(g.cx(), g.cy(), 14.0, red);
            ui.round(g, 21.0, Act::Record);
        } else {
            let m = rect(c.cx() - 38.0, c.y + 34.0, 76.0, 76.0);
            p.oval(m, 2.0, pal.dim);
            p.circle(m.cx(), m.cy(), 30.0, if self.saving { pal.track } else { red });
            ui.round(m, 38.0, Act::Record);
            p.text(if self.saving { tr!("Guardando…") } else { tr!("Gravar") }, rect(c.x, m.bottom() + 12.0, c.w, 24.0), style(15.0, 600, pal.text, Align::Center));
            let s = self.name();
            let wide = (p.measure(&s, 12.5, 500) + 58.0).min(c.w - 120.0);
            let all = wide + 8.0 + 62.0;
            let q = rect(c.cx() - all / 2.0, b + 6.0, wide, 32.0);
            p.fill(q, 10.0, pal.track);
            p.icon(if self.source == Source::Computer { '\u{E7F5}' } else { '\u{E720}' }, rect(q.x + 6.0, q.y, 24.0, q.h), 12.0, pal.dim);
            p.text(&s, rect(q.x + 32.0, q.y, q.w - 54.0, q.h), style(12.5, 500, pal.text, Align::Left));
            p.icon('\u{E70D}', rect(q.right() - 24.0, q.y, 18.0, q.h), 9.0, pal.dim);
            ui.hit(q, Act::Sources);
            let f = rect(q.right() + 8.0, q.y, 62.0, 32.0);
            p.fill(f, 10.0, pal.track);
            p.text(if self.m4a { "M4A" } else { "WAV" }, f, style(12.0, 600, pal.text, Align::Center));
            ui.push_tip(f, Act::Kind, if self.m4a { tr!("M4A ocupa pouco; clique para WAV") } else { tr!("WAV não perde nada; clique para M4A") });
        }
        if self.takes.is_empty() {
            let y = BAR + TOP + (h - BAR - TOP) / 2.0 - 34.0;
            p.text(tr!("Nenhuma gravação ainda"), rect(0.0, y, w, 24.0), style(14.5, 600, pal.dim, Align::Center));
            p.text(&tr!("Elas ficam em {}", self.dir.display()), rect(PAD, y + 24.0, w - PAD * 2.0, 20.0), style(12.0, 450, pal.faint, Align::Center));
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let v = rect(PAD, BAR + TOP, size.0 - PAD * 2.0, size.1 - BAR - TOP - PAD);
        (!self.takes.is_empty() && v.h > 20.0).then_some((v, self.takes.len() as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0 - 11.0;
        let mut from = None;
        for (i, t) in self.takes.iter().enumerate() {
            let r = rect(0.0, i as f32 * ROW, w, ROW - 4.0);
            let on = self.pick.as_ref() == Some(&t.e.path);
            if on {
                p.fill(r, 13.0, pal.accent.alpha(0.18));
            }
            ui.round(r, 13.0, Act::Pick(i));
            if let Some((_, f)) = self.rename.as_ref().filter(|x| x.0 == t.e.path) {
                from = Some(ui.field(p, rect(6.0, r.y + 8.0, w - 12.0, 38.0), '\0', tr!("Nome"), f, true, Act::Name));
                continue;
            }
            let name = t.e.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            p.text(&name, rect(14.0, r.y + 8.0, w - 170.0, 21.0), style(13.5, if on { 650 } else { 550 }, if on { pal.accent } else { pal.text }, Align::Left));
            p.text(&format!("{}  ·  {}", files::when(t.e.time), files::size(t.e.size)), rect(14.0, r.y + 29.0, w - 170.0, 17.0), style(11.5, 400, pal.dim, Align::Left));
            if t.secs > 0.0 {
                p.text(&time(t.secs), rect(w - 150.0, r.y, 64.0, r.h), style(12.5, 500, pal.dim, Align::Right));
            }
            ui.icon(p, rect(w - 76.0, r.y + 10.0, 34.0, 34.0), '\u{E8AC}', false, tr!("Mudar o nome (F2)"), Act::Rename(i));
            ui.icon(p, rect(w - 40.0, r.y + 10.0, 34.0, 34.0), '\u{E74D}', false, tr!("Mandar para a Lixeira"), Act::Recycle(i));
        }
        if let Some(f) = from {
            self.from = f + PAD;
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if self.rename.is_some() && !matches!(a, Act::Name | Act::Rename(_)) {
            self.rename(d);
        }
        match a {
            Act::Record => self.begin(d),
            Act::Pause => {
                self.paused ^= true;
                if let Some(r) = &self.rec {
                    r.shared.pause.store(self.paused, Ordering::Relaxed);
                }
                Ok(())
            }
            Act::Done => self.done(d),
            Act::Drop => d.ask(tr!("Descartar esta gravação?"), tr!("Ela não vai para a Lixeira."), vec![Reply { text: tr!("Descartar"), tone: Tone::Red, act: Some(Act::DropYes) }, Reply { text: tr!("Continuar gravando"), tone: Tone::Plain, act: None }]),
            Act::DropYes => {
                self.halt(d);
                let _ = std::fs::remove_file(self.draft());
                Ok(())
            }
            Act::Sources => {
                self.mics = sound::mics();
                // O nome mora aqui até o programa fechar; são poucos.
                let mut v = vec![(tr!("Microfone padrão"), self.source == Source::Default)];
                v.extend(self.mics.iter().map(|m| (&*m.1.clone().leak(), self.source == Source::Mic(m.0.clone()))));
                v.push((tr!("Som do computador"), self.source == Source::Computer));
                let rows: Vec<_> = v.into_iter().enumerate().map(|(i, (text, on))| Row::Item(Item { icon: if on { '\u{E73E}' } else { ' ' }, text, keys: "", on: true, red: false, act: Act::Use(i) })).collect();
                d.menu((d.size.0 / 2.0 - 130.0, BAR + TOP - 40.0), &rows)
            }
            Act::Use(i) => {
                self.source = if i == 0 { Source::Default } else { self.mics.get(i - 1).map_or(Source::Computer, |m| Source::Mic(m.0.clone())) };
                Ok(())
            }
            Act::Kind => {
                self.m4a ^= true;
                Ok(())
            }
            Act::Pick(i) => {
                if self.rec.is_none() {
                    let p = self.takes[i].e.path.clone();
                    self.choose(d, Some(p), true);
                }
                Ok(())
            }
            Act::Play => {
                if self.playing() { self.player.Pause() } else { self.player.Play() }
            }
            Act::Jump(s) => self.seek_to(self.position() + s as f64),
            Act::Seek | Act::Name => Ok(()),
            Act::Rename(i) => {
                let p = self.takes[i].e.path.clone();
                let mut f = Field::new(&p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
                f.key(VK_A, true, false);
                self.rename = Some((p, f));
                Ok(())
            }
            Act::Recycle(i) => {
                let p = self.takes[i].e.path.clone();
                if self.pick.as_ref() == Some(&p) {
                    self.choose(d, None, false);
                }
                // As versões de teste só têm arquivos delas mesmas.
                let r = if cfg!(debug_assertions) { std::fs::remove_file(&p).map(|_| true).map_err(Error::from) } else { ops::run(&Op::Recycle(vec![p]), d.hwnd.0 as isize, false) };
                match r {
                    Ok(true) => d.say(tr!("Foi para a Lixeira")),
                    Ok(false) => {}
                    Err(e) => d.say(tr!("Não deu para apagar: {}", e.message())),
                }
                self.list(d);
                Ok(())
            }
            Act::Folder => {
                let _ = std::fs::create_dir_all(&self.dir);
                if !cfg!(debug_assertions) && !files::open(&self.dir) {
                    d.say(tr!("O Windows não abriu a pasta"));
                }
                Ok(())
            }
            Act::Out => {
                self.choose(d, None, false);
                self.pace(d);
                Ok(())
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Seek => {
                let r = self.wave_at(d.size.0);
                let v = ((at.0 - r.x) / r.w).clamp(0.0, 1.0);
                self.seek = (!end).then_some(v);
                if end { self.seek_to(v as f64 * self.length()) } else { Ok(()) }
            }
            Act::Name => {
                if let Some((_, f)) = &mut self.rename {
                    let to = d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.from);
                    let s = f.span();
                    let from = if !self.selecting { to } else if f.caret == s.0 { s.1 } else { s.0 };
                    f.mark(from, to);
                    self.selecting = !end;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if win::seen(d.hwnd) && (self.rec.is_some() && !self.paused || self.playing()) {
                    d.paint();
                }
                Ok(())
            }
            Ev::Active(true) if self.rec.is_none() && self.rename.is_none() => {
                self.list(d);
                d.paint();
                Ok(())
            }
            Ev::Wake => {
                while self.ended.try_recv().is_ok() {
                    self.player.Pause()?;
                    self.seek_to(0.0)?;
                }
                // Parou sozinho: o microfone sumiu ou o Windows não deixou.
                if self.rec.as_ref().is_some_and(|r| r.finished()) {
                    self.done(d)?;
                }
                while let Ok(f) = self.found.try_recv() {
                    match f {
                        Found::Length(p, s) => {
                            if let Some(t) = self.takes.iter_mut().find(|t| t.e.path == p) {
                                t.secs = s;
                            }
                        }
                        Found::Wave(p, v) if self.pick.as_ref() == Some(&p) => self.wave = v,
                        Found::Wave(..) => {}
                        Found::Saved(r) => {
                            self.saving = false;
                            match r {
                                Ok(p) => {
                                    self.list(d);
                                    d.say(tr!("Gravação guardada"));
                                    if self.rec.is_none() {
                                        self.choose(d, Some(p), false);
                                    }
                                }
                                Err(e) => d.say(e),
                            }
                        }
                    }
                }
                d.paint();
                Ok(())
            }
            Ev::Char(c) if !c.is_control() && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                if let Some((_, f)) = &mut self.rename {
                    if ops::allowed(c) {
                        f.insert(&c.to_string());
                        d.paint();
                    }
                }
                Ok(())
            }
            Ev::Key(c) => {
                let k = VIRTUAL_KEY(c);
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                d.paint();
                if let Some((_, f)) = &mut self.rename {
                    match k {
                        VK_RETURN => self.rename(d),
                        VK_ESCAPE => self.rename = None,
                        VK_V if ctrl => {
                            if let Some(s) = ops::text() {
                                f.insert(&s.lines().next().unwrap_or("").chars().filter(|c| ops::allowed(*c)).collect::<String>());
                            }
                        }
                        _ => {
                            let _: Did = f.key(k, ctrl, shift);
                        }
                    }
                    return Ok(());
                }
                let at = self.takes.iter().position(|t| Some(&t.e.path) == self.pick.as_ref());
                if self.rec.is_some() {
                    return match k {
                        VK_SPACE => self.act(d, Act::Pause),
                        VK_RETURN => self.act(d, Act::Done),
                        VK_ESCAPE => self.act(d, Act::Drop),
                        VK_R if ctrl => self.act(d, Act::Done),
                        _ => Ok(()),
                    };
                }
                match (k, at) {
                    (VK_R, _) if ctrl => self.act(d, Act::Record),
                    (VK_SPACE, Some(_)) => self.act(d, Act::Play),
                    (VK_LEFT, Some(_)) => self.act(d, Act::Jump(-10)),
                    (VK_RIGHT, Some(_)) => self.act(d, Act::Jump(30)),
                    (VK_ESCAPE, Some(_)) => self.act(d, Act::Out),
                    (VK_F2, Some(i)) => self.act(d, Act::Rename(i)),
                    (VK_DELETE, Some(i)) => self.act(d, Act::Recycle(i)),
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
}

fn main() {
    // Duas cópias disputariam o mesmo rascunho.
    if win::hand_over(Voice::ABOUT.class, None) {
        return;
    }
    shell::run::<Voice>();
}
