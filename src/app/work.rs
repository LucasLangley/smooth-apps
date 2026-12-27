//! Os trabalhos demorados que são nossos (compactar, extrair) e o voltar atrás.
use smooth_base::tr;
use super::*;
use smooth_base::undo::{self, Step};
use smooth_zip::{Archive, Item};
use std::io::{Error as IoError, ErrorKind};
use std::sync::atomic::AtomicBool;

pub(super) const DONE: usize = 7;
/// Quantas operações dá para desfazer.
const DEEP: usize = 60;
/// Arrastar de dentro de um zip espera os arquivos saírem; mais do que isto pareceria travado.
const HEAVY: u64 = 150 << 20;

/// O que fazer com os arquivos quando saírem do zip.
#[derive(Clone, Copy, PartialEq)]
pub enum Then {
    Keep,
    Hold,
    Launch,
    /// Nada sai: só a lista do que há dentro, num que esconde até os nomes.
    Look,
}
pub struct Work {
    what: &'static str,
    /// De 0 a 1000.
    at: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    hand: Option<std::thread::JoinHandle<()>>,
    since: Instant,
    /// Para tentar outra vez, quando faltar a senha.
    again: Option<Again>,
}
type Again = (PathBuf, Vec<PathBuf>, Option<Then>);
/// A senha que falta para tirar algo de um zip.
pub struct Ask {
    zip: PathBuf,
    /// O que ia sair, e para quê. `None`: ia arrastado, e arrastar de novo é com a pessoa.
    v: Vec<PathBuf>,
    then: Option<Then>,
    pub f: Field,
    pub wrong: bool,
    /// Onde o texto começa na janela.
    pub x: f32,
}
impl Drop for Ask {
    fn drop(&mut self) {
        self.f.wipe();
    }
}
/// O zip quer uma senha: nenhuma foi dada, ou não era esta.
const NONE: &str = smooth_zip::NO_KEY;
const WRONG: &str = "senha errada";
pub(super) fn want(e: &IoError) -> Option<bool> {
    let s = e.to_string();
    (e.kind() == ErrorKind::PermissionDenied && (s == NONE || s == WRONG)).then(|| s == WRONG)
}
/// O que um trabalho deixou: os arquivos, e o erro que houve no caminho.
pub struct Fruit {
    made: Vec<PathBuf>,
    then: Then,
    trouble: Option<IoError>,
}
/// Algo que dá para desfazer, e como se chama.
#[derive(Clone)]
pub struct Past {
    pub name: &'static str,
    steps: Vec<Step>,
}

/// Se foi até o fim, e como desfazer.
pub type Told = (bool, Vec<Step>);

/// Uma pasta nossa e só nossa para o que sai de um zip por um instante.
fn nook() -> std::io::Result<PathBuf> {
    static TURN: AtomicU64 = AtomicU64::new(0);
    let p = std::env::temp_dir().join("Smooth Files").join(format!("{}-{}", std::process::id(), TURN.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&p).map(|_| p)
}
/// Joga fora o que ficou de outros dias.
pub fn sweep() {
    std::thread::spawn(|| {
        for d in std::fs::read_dir(std::env::temp_dir().join("Smooth Files")).into_iter().flatten().flatten() {
            let old = d.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(2 * 86400)));
            if old {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
    });
}
/// Os caminhos escolhidos (o próprio zip é tudo) e a pasta a partir da qual contam.
fn wanted<'a>(a: &'a Archive, v: &[PathBuf]) -> (Vec<&'a Item>, String) {
    let names: Vec<String> = v.iter().filter_map(|p| files::zipped(p)).map(|x| x.1).collect();
    let from = names.first().and_then(|n| n.rsplit_once('/')).map_or(String::new(), |x| x.0.into());
    (a.items.iter().filter(|i| names.iter().any(|n| n.is_empty() || i.name == *n || i.name.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with('/')))).collect(), from)
}
/// Tira `v` do zip para `to`. `whole`: o zip inteiro, que ganha uma pasta com o nome dele se não
/// tiver uma só dentro. Devolve o que apareceu e o primeiro problema.
fn unpack(zip: &Path, key: Option<String>, v: &[PathBuf], to: &Path, whole: bool, tick: &mut impl FnMut(u64, u64) -> bool) -> std::io::Result<(Vec<PathBuf>, Option<IoError>)> {
    let mut a = Archive::open_with(zip, key.as_deref())?;
    a.key = key;
    let (items, from) = wanted(&a, v);
    if a.asks() && items.iter().any(|i| i.shut == Some(smooth_zip::Why::Locked) && !i.dir) {
        if a.key.is_none() {
            return Err(IoError::new(ErrorKind::PermissionDenied, NONE));
        }
        if !a.fits() {
            return Err(IoError::new(ErrorKind::PermissionDenied, WRONG));
        }
    }
    let total: u64 = items.iter().map(|i| i.size).sum();
    // Tudo sai escondido ao lado e só aparece pronto.
    let nest = ops::free(to, &format!(".extraindo-{}", std::process::id()), "");
    std::fs::create_dir(&nest)?;
    unsafe {
        let _ = windows::Win32::Storage::FileSystem::SetFileAttributesW(&HSTRING::from(nest.as_path()), windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN);
    }
    let mut n = 0;
    let r = a.extract(items.into_iter(), &from, &nest, &mut |k| {
        n += k;
        tick(n, total)
    });
    let place = || -> std::io::Result<Vec<PathBuf>> {
        let kids: Vec<PathBuf> = std::fs::read_dir(&nest)?.flatten().map(|d| d.path()).collect();
        let to = if whole && kids.len() > 1 {
            let name = smooth_zip::stem(zip);
            let d = ops::free(to, name.strip_suffix(".tar").unwrap_or(&name), "");
            std::fs::create_dir(&d)?;
            Some(d)
        } else {
            None
        }
        .map_or((to.to_path_buf(), None), |d| (d.clone(), Some(d)));
        let mut out = vec![];
        for k in kids {
            let ext = if k.is_dir() { String::new() } else { k.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default() };
            let name = k.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let p = ops::free(&to.0, name.strip_suffix(&ext).unwrap_or(&name), &ext);
            std::fs::rename(&k, &p)?;
            out.push(p);
        }
        Ok(to.1.map_or(out, |d| vec![d]))
    };
    let made = match &r {
        Err(e) if [ErrorKind::Interrupted, ErrorKind::StorageFull].contains(&e.kind()) => Ok(vec![]),
        _ => place(),
    };
    let _ = std::fs::remove_dir_all(&nest);
    Ok((made?, r.err()))
}
fn why(e: &IoError) -> &'static str {
    match e.kind() {
        _ if e.to_string() == smooth_zip::MISSING => tr!("Falta um pedaço deste arquivo nesta pasta"),
        ErrorKind::PermissionDenied if e.to_string().contains("senha") => tr!("Este arquivo tem uma senha de um tipo que ainda não sei abrir"),
        ErrorKind::PermissionDenied => tr!("O Windows não deixa gravar aqui"),
        ErrorKind::Unsupported => tr!("Este arquivo usa uma compactação que o Windows não conhece"),
        ErrorKind::StorageFull => tr!("Não há espaço no disco"),
        ErrorKind::InvalidData | ErrorKind::UnexpectedEof => tr!("Parte do arquivo está estragada"),
        _ => tr!("Não consegui terminar"),
    }
}

impl App {
    /// Estamos dentro de um zip.
    pub(super) fn packed(&self) -> bool {
        self.zip.is_some()
    }
    fn begin(&mut self, what: &'static str, job: impl FnOnce(&mut dyn FnMut(u64, u64) -> bool) -> std::io::Result<Fruit> + Send + 'static) {
        if self.work.is_some() {
            return self.say(tr!("Espere terminar o que está em andamento"));
        }
        let w = self.wish(&Op::Recycle(vec![]));
        let (at, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, h, a, s) = (self.tx.clone(), self.hwnd.0 as isize, at.clone(), stop.clone());
        let hand = std::thread::spawn(move || {
            let r = job(&mut |n, total| {
                a.store((n as u128 * 1000 / total.max(1) as u128) as u64, Ordering::Relaxed);
                !s.load(Ordering::Relaxed)
            });
            let _ = tx.send(Msg::Fruit(w, r));
            post(h);
        });
        self.work = Some(Work { what, at, stop, hand: Some(hand), since: Instant::now(), again: None });
        self.later(DONE, 120);
    }
    pub(super) fn pack(&mut self, v: Vec<PathBuf>) {
        let Some(one) = v.first() else { return };
        let stem = match &v[..] {
            [p] if !p.is_dir() => p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            [p] => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            _ => self.path.file_name().map_or(tr!("Arquivos").into(), |n| n.to_string_lossy().into_owned()),
        };
        let to = ops::free(one.parent().unwrap_or(&self.path), &stem, ".zip");
        self.begin(tr!("Compactando"), move |tick| smooth_zip::pack(&v, &to, &mut |a, b| tick(a, b)).map(|_| Fruit { made: vec![to], then: Then::Keep, trouble: None }));
    }
    /// `v` é um zip inteiro, ou coisas dentro dele.
    pub(super) fn unpack(&mut self, v: Vec<PathBuf>, then: Then) {
        let Some((zip, rest)) = v.first().and_then(|p| files::zipped(p)) else { return };
        let whole = rest.is_empty();
        let side = zip.parent().unwrap_or(&self.path).to_path_buf();
        let key = self.known(&zip);
        let again = (zip.clone(), v.clone(), Some(then));
        let what = if then == Then::Keep { tr!("Extraindo") } else { tr!("Abrindo") };
        self.begin(what, move |tick| {
            let to = if then == Then::Keep { side } else { nook()? };
            let (made, trouble) = unpack(&zip, key, &v, &to, whole, &mut |a, b| tick(a, b))?;
            if then == Then::Launch {
                // O que for mudado aqui não volta para o zip: melhor o programa avisar.
                for p in &made {
                    if let Ok(m) = std::fs::metadata(p) {
                        let mut m = m.permissions();
                        m.set_readonly(true);
                        let _ = std::fs::set_permissions(p, m);
                    }
                }
            }
            Ok(Fruit { made, then, trouble })
        });
        if let Some(w) = &mut self.work {
            w.again.get_or_insert(again);
        }
    }
    /// Um 7z que não mostra nem os nomes sem a senha: pede, a não ser que já a saiba.
    pub(super) fn closed_book(&mut self, zip: PathBuf, wrong: bool) -> Result<()> {
        if self.known(&zip).is_some() && !wrong {
            self.look_in(zip);
            return Ok(());
        }
        self.ask((zip.clone(), vec![zip], Some(Then::Look)), wrong)
    }
    fn look_in(&mut self, zip: PathBuf) {
        let (key, z) = (self.known(&zip), zip.clone());
        self.begin(tr!("Abrindo"), move |_| Archive::open_with(&z, key.as_deref()).map(|_| Fruit { made: vec![], then: Then::Look, trouble: None }));
        if let Some(w) = &mut self.work {
            w.again.get_or_insert((zip.clone(), vec![zip], Some(Then::Look)));
        }
    }
    /// Um pedido de senha para olhar por dentro não segue quem já saiu de lá.
    pub(super) fn left_book(&mut self) {
        if self.ask.as_ref().is_some_and(|a| a.then == Some(Then::Look) && Some(&a.zip) != self.zip.as_ref()) {
            self.ask = None;
        }
    }
    /// A senha que já serviu neste zip.
    fn known(&self, zip: &Path) -> Option<String> {
        self.key.as_ref().filter(|k| k.0 == zip).map(|k| k.1.clone())
    }
    fn ask(&mut self, (zip, v, then): Again, wrong: bool) -> Result<()> {
        self.commit()?;
        self.blur();
        let mut f = Field::default();
        if let Some(k) = self.key.take().filter(|k| k.0 == zip) {
            f.insert(&k.1);
            f.mark_all();
        }
        self.ask = Some(Ask { zip, v, then, f, wrong, x: 0.0 });
        self.chrome(None)
    }
    pub(super) fn unask(&mut self) -> Result<()> {
        if self.ask.take().is_some() {
            return self.chrome(None);
        }
        Ok(())
    }
    /// Tenta com a senha escrita.
    pub(super) fn unlock(&mut self) -> Result<()> {
        if self.ask.as_ref().is_none_or(|a| a.f.is_empty()) || self.work.is_some() {
            return Ok(());
        }
        let Some(mut a) = self.ask.take() else { return Ok(()) };
        self.key = Some((a.zip.clone(), a.f.string()));
        let v = std::mem::take(&mut a.v);
        match a.then {
            Some(Then::Look) => self.look_in(a.zip.clone()),
            Some(t) => self.unpack(v, t),
            None => self.say(tr!("Agora é só arrastar de novo")),
        }
        self.chrome(None)
    }
    pub(super) fn ask_key(&mut self, k: VIRTUAL_KEY) -> Result<()> {
        match k {
            VK_ESCAPE => return self.unask(),
            VK_RETURN => return self.unlock(),
            // A senha não sai daqui pela área de transferência.
            VK_C | VK_X if win::held(VK_CONTROL) => {}
            _ => {
                if let Some(a) = &mut self.ask {
                    Self::edit(self.hwnd, &mut a.f, k, |c| !c.is_control());
                    a.wrong &= k == VK_LEFT || k == VK_RIGHT;
                }
            }
        }
        self.chrome(None)
    }
    pub(super) fn fruit(&mut self, mut w: Wish, r: std::io::Result<Fruit>) -> Result<()> {
        let mut name = "";
        let mut again = None;
        if let Some(mut k) = self.work.take() {
            again = k.again.take();
            name = if k.what == tr!("Compactando") { tr!("o zip novo") } else { tr!("a extração") };
            if let Some(h) = k.hand.take() {
                let _ = h.join();
            }
        }
        self.chrome(None)?;
        let f = match r {
            Ok(f) => f,
            Err(e) => {
                match (want(&e), again) {
                    (Some(wrong), Some(again)) => return self.ask(again, wrong),
                    // A senha serviu, e o problema é outro: ele toma o lugar do pedido.
                    (None, Some((_, _, Some(Then::Look)))) if self.failed.is_some() => {
                        self.failed = Some(why(&e).into());
                        self.renew(vec![])?;
                    }
                    _ if e.kind() != ErrorKind::Interrupted => self.say(why(&e)),
                    _ => {}
                }
                return Ok(());
            }
        };
        if let Some(e) = f.trouble.as_ref().filter(|e| e.kind() != ErrorKind::Interrupted) {
            self.say(why(e));
        }
        if f.then == Then::Look {
            self.again();
            return Ok(());
        }
        if f.made.is_empty() {
            return Ok(());
        }
        match f.then {
            Then::Look => {}
            Then::Keep => {
                self.past(name, f.made.iter().cloned().map(Step::Throw).collect());
                if self.path == w.dir && !self.packed() {
                    w.after = f.made;
                    self.hope = Some(w);
                    self.again();
                } else if f.trouble.is_none() {
                    let n = f.made[0].file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.say(&if f.made.len() == 1 { tr!("“{}” está ao lado do arquivo compactado", n) } else { tr!("{} itens estão ao lado do arquivo compactado", f.made.len()) });
                }
            }
            Then::Hold => {
                let n = f.made.len();
                self.copy(f.made, false)?;
                if f.trouble.is_none() && self.note.is_none() {
                    self.say(if n == 1 { tr!("Copiado") } else { tr!("Copiados") });
                }
            }
            Then::Launch => f.made.into_iter().take(15).for_each(launch),
        }
        Ok(())
    }
    /// Os arquivos de dentro do zip, já do lado de fora, para o ponteiro levar.
    pub(super) fn carry(&mut self, v: &[PathBuf]) -> Option<Vec<PathBuf>> {
        let zip = files::zipped(v.first()?)?.0;
        let a = Archive::open_with(&zip, self.known(&zip).as_deref()).ok()?;
        if wanted(&a, v).0.iter().map(|i| i.size).sum::<u64>() > HEAVY {
            self.say(tr!("É grande para arrastar; use Copiar ou Extrair"));
            return None;
        }
        match nook().and_then(|to| unpack(&zip, self.known(&zip), v, &to, false, &mut |_, _| true)) {
            Ok((made, None)) if !made.is_empty() => Some(made),
            r => {
                let e = r.err().unwrap_or(ErrorKind::InvalidData.into());
                match want(&e) {
                    Some(wrong) => {
                        let _ = self.ask((zip, v.to_vec(), None), wrong);
                    }
                    None => self.say(why(&e)),
                }
                None
            }
        }
    }
    pub(super) fn halt(&mut self) {
        if let Some(w) = &self.work {
            w.stop.store(true, Ordering::Relaxed);
        }
    }
    /// Antes de fechar: para o trabalho e espera ele limpar o que deixou pela metade.
    pub fn rest(&mut self) {
        self.halt();
        if let Some(h) = self.work.take().and_then(|mut w| w.hand.take()) {
            let _ = h.join();
        }
    }
    /// O pedido da senha, no mesmo lugar da pílula. Devolve onde vai o cursor.
    fn door(&mut self, hits: &mut Vec<Hit>) -> Result<Option<Rect>> {
        let (pal, k, s) = (self.theme.pal, self.k, self.stage());
        let (wide, tall) = (400.0f32.min(s.w - 24.0), 104.0);
        let r = rect((s.x + (s.w - wide) / 2.0).round(), (s.bottom() - tall - 12.0).round(), wide, tall);
        let Some(a) = &mut self.ask else { return Ok(None) };
        let name = a.zip.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bw = self.gfx.shared.measure(tr!("Abrir"), 13.0, 600, None).0 + 32.0;
        let (field, open, close) = (rect(16.0, 52.0, wide - 16.0 - bw - 26.0, 36.0), rect(wide - bw - 16.0, 52.0, bw, 36.0), rect(wide - 40.0, 9.0, 30.0, 30.0));
        self.ch.pill.visual.SetIsVisible(true)?;
        self.ch.pill.visual.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
        let (dots, wrong) = (a.f.dots(), a.wrong);
        let mut at = (0.0, 0.0);
        self.ch.pill.paint(wide, tall, k, |p| {
            let b = rect(0.5, 0.5, wide - 1.0, tall - 1.0);
            p.fill(b, 16.0, pal.solid.alpha(1.0));
            p.stroke(b, 16.0, 1.0, pal.line);
            p.icon('\u{E72E}', rect(16.0, 14.0, 20.0, 20.0), 13.0, if wrong { pal.bad } else { pal.dim });
            let t = if wrong { tr!("Não é esta a senha").to_string() } else { tr!("“{}” tem senha", name) };
            p.text(&t, rect(42.0, 13.0, wide - 90.0, 22.0), style(13.0, 600, if wrong { pal.bad } else { pal.text }, Align::Left));
            p.icon('\u{E711}', close, 10.0, pal.dim);
            p.fill(field, 10.0, pal.track);
            p.stroke(field.inset(0.5, 0.5), 10.0, 1.0, if wrong { pal.bad.alpha(0.7) } else { pal.accent.alpha(0.6) });
            let inner = rect(field.x + 12.0, field.y, field.w - 24.0, field.h);
            if dots.is_empty() {
                p.text(tr!("Senha"), inner, style(13.0, 450, pal.faint, Align::Left));
            }
            at = smooth_base::field::text_field(p, &dots, inner, 450, &pal, false);
            p.fill(open, 10.0, if dots.is_empty() { pal.track } else { pal.accent });
            p.text(tr!("Abrir"), open, style(13.0, 600, if dots.is_empty() { pal.faint } else { pal.on_accent }, Align::Center));
        })?;
        a.x = r.x + at.1;
        for (q, act) in [(field, Act::Key), (open, Act::Unlock), (close, Act::Halt)] {
            hits.push(Hit { r: q.offset(r.x, r.y), act });
        }
        Ok((a.f.span().0 == a.f.span().1).then(|| rect(r.x + at.0, r.y + field.y + 9.0, 1.4, 18.0)))
    }
    /// A pílula do trabalho em andamento, no pé da janela. Com um campo nela, o cursor é dela.
    pub(super) fn pill(&mut self, hits: &mut Vec<Hit>) -> Result<Option<Option<Rect>>> {
        if self.ask.is_some() {
            return self.door(hits).map(Some);
        }
        // O que acaba logo não chega a aparecer.
        let Some(w) = self.work.as_ref().filter(|w| w.since.elapsed().as_millis() > 350) else { return self.ch.pill.visual.SetIsVisible(false).map(|_| None) };
        let (pal, k, s) = (self.theme.pal, self.k, self.stage());
        let (wide, tall) = (300.0, 46.0);
        let r = rect(s.x + (s.w - wide) / 2.0, s.bottom() - tall - 12.0, wide, tall);
        self.ch.pill.visual.SetIsVisible(true)?;
        self.ch.pill.visual.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
        let part = w.at.load(Ordering::Relaxed) as f32 / 1000.0;
        self.ch.pill.paint(wide, tall, k, |p| {
            let b = rect(0.5, 0.5, wide - 1.0, tall - 1.0);
            p.fill(b, 15.0, pal.solid.alpha(1.0));
            p.stroke(b, 15.0, 1.0, pal.line);
            p.text(w.what, rect(18.0, 7.0, 160.0, 18.0), style(13.0, 600, pal.text, Align::Left));
            p.text(&format!("{:.0}%", part * 100.0), rect(wide - 110.0, 7.0, 62.0, 18.0), style(12.0, 450, pal.dim, Align::Right));
            let t = rect(18.0, 31.0, wide - 66.0, 4.0);
            p.fill(t, 2.0, pal.track);
            p.fill(rect(t.x, t.y, (t.w * part).max(4.0), t.h), 2.0, pal.accent);
            p.icon('\u{E711}', rect(wide - 40.0, 8.0, 30.0, 30.0), 10.0, pal.dim);
        })?;
        hits.push(Hit { r: rect(r.right() - 40.0, r.y + 8.0, 30.0, 30.0), act: Act::Halt });
        Ok(None)
    }
    pub(super) fn working(&mut self) -> Result<()> {
        if self.work.is_some() {
            self.later(DONE, 120);
            return self.chrome(None);
        }
        Ok(())
    }

    // ---- voltar atrás ------------------------------------------------------------------------------

    pub(super) fn past(&mut self, name: &'static str, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(Past { name, steps });
        if self.undo.len() > DEEP {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    /// `again`: refazer o que foi desfeito.
    pub(super) fn rewind(&mut self, again: bool) {
        let Some(p) = (if again { self.redo.pop() } else { self.undo.pop() }) else {
            return self.say(if again { tr!("Nada para refazer") } else { tr!("Nada para desfazer") });
        };
        let mut w = self.wish(&Op::Recycle(vec![]));
        w.after = p.steps.iter().flat_map(|s| match s {
            Step::Place(_, to) => vec![to.clone()],
            Step::Names(v) => v.iter().map(|(p, n)| p.with_file_name(n)).collect(),
            Step::Throw(_) => vec![],
        }).collect();
        let (tx, h) = (self.tx.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || unsafe {
            use windows::Win32::System::Com::*;
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let r = undo::back(&p.steps, h, false);
            let _ = tx.send(Msg::Rewound(w, p.name, again, r));
            post(h);
            CoUninitialize();
        });
    }
    pub(super) fn rewound(&mut self, w: Wish, name: &'static str, again: bool, r: Result<Told>) {
        match r {
            Ok((ok, steps)) => {
                if !steps.is_empty() {
                    let p = Past { name, steps };
                    if again { self.undo.push(p) } else { self.redo.push(p) }
                }
                self.say(&match (ok, again) {
                    (false, _) => tr!("Nem tudo pôde voltar").to_string(),
                    (_, true) => tr!("Refiz {}", name),
                    _ => tr!("Desfiz {}", name),
                });
            }
            Err(_) => self.say(tr!("Isso já não dá para desfazer: os arquivos mudaram de lugar")),
        }
        if w.dir == self.path {
            self.hope = Some(w);
            self.again();
        }
    }
    /// Os nomes que uma operação tem no menu e nos recados.
    pub fn called(op: &Op) -> &'static str {
        match op {
            Op::Copy(..) => tr!("a cópia"),
            Op::Move(..) => tr!("a mudança de lugar"),
            Op::Rename(..) => tr!("a troca de nome"),
            Op::Names(_) => tr!("a troca dos nomes"),
            Op::Recycle(_) => tr!("a exclusão"),
        }
    }
    /// Algo novo nasceu nesta pasta: escolhe, e abre o nome para trocar se for um só.
    pub(super) fn born(&mut self, name: &'static str, made: Vec<PathBuf>, rename: bool) {
        let mut w = self.wish(&Op::Recycle(vec![]));
        self.past(name, made.iter().cloned().map(Step::Throw).collect());
        (w.after, w.rename) = (made, rename);
        self.hope = Some(w);
        self.again();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sai_do_zip_sem_trocar_nada() {
        let d = std::env::temp_dir().join(format!("smooth-files-extrai-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Fotos/praia")).unwrap();
        std::fs::write(d.join("Fotos/praia/mar.txt"), "azul").unwrap();
        std::fs::write(d.join("solto.txt"), "oi").unwrap();
        let go = |zip: &Path, v: &[PathBuf], whole: bool| {
            let (mut m, e) = unpack(zip, None, v, &d, whole, &mut |_, _| true).unwrap();
            assert!(e.is_none());
            m.sort();
            m
        };
        let one = d.join("um.zip");
        smooth_zip::pack(&[d.join("Fotos")], &one, &mut |_, _| true).unwrap();
        // Uma pasta só dentro: não ganha outra em volta, e a que já existe fica como está.
        assert_eq!(go(&one, &[one.clone()], true), [d.join("Fotos (2)")]);
        assert!(d.join("Fotos (2)/praia/mar.txt").is_file());
        let two = d.join("dois.zip");
        smooth_zip::pack(&[d.join("Fotos"), d.join("solto.txt")], &two, &mut |_, _| true).unwrap();
        assert_eq!(go(&two, &[two.clone()], true), [d.join("dois")]);
        assert!(d.join("dois/Fotos/praia/mar.txt").is_file() && d.join("dois/solto.txt").is_file());
        // Só o escolhido, contado da pasta em que está.
        let v = [two.join("Fotos").join("praia"), two.join("Fotos").join("praia").join("mar.txt")];
        assert_eq!(go(&two, &v[..1], false), [d.join("praia")]);
        assert_eq!(go(&two, &[two.join("solto.txt")], false), [d.join("solto (2).txt")]);
        // Com senha: pede, recusa a errada, e não deixa nada no caminho.
        let shut = d.join("trancado.zip");
        assert!(std::process::Command::new("C:\\Windows\\System32\\tar.exe").current_dir(&d).args(["--format=zip", "--options", "zip:encryption=aes256", "--passphrase", "abc", "-cf", "trancado.zip", "solto.txt"]).status().unwrap().success());
        let open = |k: Option<&str>| unpack(&shut, k.map(Into::into), &[shut.clone()], &d.join("Fotos"), true, &mut |_, _| true);
        let before = std::fs::read_dir(d.join("Fotos")).unwrap().count();
        assert_eq!(want(&open(None).unwrap_err()), Some(false));
        assert_eq!(want(&open(Some("abd")).unwrap_err()), Some(true));
        assert_eq!(std::fs::read_dir(d.join("Fotos")).unwrap().count(), before);
        let (m, e) = open(Some("abc")).unwrap();
        assert!(e.is_none() && m == [d.join("Fotos").join("solto.txt")]);
        // Desistir não deixa nada.
        let before = std::fs::read_dir(&d).unwrap().count();
        let (m, e) = unpack(&two, None, &[two.clone()], &d, true, &mut |_, _| false).unwrap();
        assert!(m.is_empty() && e.unwrap().kind() == ErrorKind::Interrupted);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), before);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
