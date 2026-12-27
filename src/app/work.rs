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
}
pub struct Work {
    what: &'static str,
    /// De 0 a 1000.
    at: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    hand: Option<std::thread::JoinHandle<()>>,
    since: Instant,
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
fn unpack(zip: &Path, v: &[PathBuf], to: &Path, whole: bool, tick: &mut impl FnMut(u64, u64) -> bool) -> std::io::Result<(Vec<PathBuf>, Option<IoError>)> {
    let a = Archive::open(zip)?;
    let (items, from) = wanted(&a, v);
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
            let name = zip.file_stem().unwrap_or_default().to_string_lossy().into_owned();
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
        ErrorKind::PermissionDenied if e.to_string().contains("senha") => tr!("Este arquivo tem senha, e ainda não sei abrir esses"),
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
        self.work = Some(Work { what, at, stop, hand: Some(hand), since: Instant::now() });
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
        let what = if then == Then::Keep { tr!("Extraindo") } else { tr!("Abrindo") };
        self.begin(what, move |tick| {
            let to = if then == Then::Keep { side } else { nook()? };
            let (made, trouble) = unpack(&zip, &v, &to, whole, &mut |a, b| tick(a, b))?;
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
    }
    pub(super) fn fruit(&mut self, mut w: Wish, r: std::io::Result<Fruit>) -> Result<()> {
        let mut name = "";
        if let Some(mut k) = self.work.take() {
            name = if k.what == tr!("Compactando") { tr!("o zip novo") } else { tr!("a extração") };
            if let Some(h) = k.hand.take() {
                let _ = h.join();
            }
        }
        self.chrome(None)?;
        let f = match r {
            Ok(f) => f,
            Err(e) => {
                if e.kind() != ErrorKind::Interrupted {
                    self.say(why(&e));
                }
                return Ok(());
            }
        };
        if let Some(e) = f.trouble.as_ref().filter(|e| e.kind() != ErrorKind::Interrupted) {
            self.say(why(e));
        }
        if f.made.is_empty() {
            return Ok(());
        }
        match f.then {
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
        let a = Archive::open(&zip).ok()?;
        if wanted(&a, v).0.iter().map(|i| i.size).sum::<u64>() > HEAVY {
            self.say(tr!("É grande para arrastar; use Copiar ou Extrair"));
            return None;
        }
        match nook().and_then(|to| unpack(&zip, v, &to, false, &mut |_, _| true)) {
            Ok((made, None)) if !made.is_empty() => Some(made),
            r => {
                let e = r.err().unwrap_or(ErrorKind::InvalidData.into());
                self.say(why(&e));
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
    /// A pílula do trabalho em andamento, no pé da janela.
    pub(super) fn pill(&mut self, hits: &mut Vec<Hit>) -> Result<()> {
        // O que acaba logo não chega a aparecer.
        let Some(w) = self.work.as_ref().filter(|w| w.since.elapsed().as_millis() > 350) else { return self.ch.pill.visual.SetIsVisible(false) };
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
        Ok(())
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
    pub(super) fn born(&mut self, p: &Path) {
        self.past(tr!("a pasta nova"), vec![Step::Throw(p.to_path_buf())]);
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
            let (mut m, e) = unpack(zip, v, &d, whole, &mut |_, _| true).unwrap();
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
        // Desistir não deixa nada.
        let before = std::fs::read_dir(&d).unwrap().count();
        let (m, e) = unpack(&two, &[two.clone()], &d, true, &mut |_, _| false).unwrap();
        assert!(m.is_empty() && e.unwrap().kind() == ErrorKind::Interrupted);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), before);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
