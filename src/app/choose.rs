//! O Smooth Files como a janela de abrir e salvar de outro programa.
use smooth_base::tr;
use super::*;
use smooth_ask::{fits, names, Answer, Kind, Request};
use std::io::Write;

pub(super) const FOOT: f32 = 62.0;

pub(super) struct Pick {
    pub req: Request,
    pub name: Field,
    /// O teclado escreve no nome.
    pub on: bool,
    pub x: f32,
    /// O tipo escolhido.
    pub at: usize,
    /// De onde veio o nome escrito, quando foi de um clique.
    from: Vec<PathBuf>,
    seen: Vec<PathBuf>,
    /// Já existe: falta dizer se é para trocar.
    swap: Option<PathBuf>,
    waiting: bool,
    done: bool,
    heard: Receiver<bool>,
}

fn tell(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes()).and_then(|_| o.flush());
}
fn notebook() -> Option<PathBuf> {
    Some(memory()?.with_file_name("ultimas-pastas.txt"))
}
fn last(key: &str) -> Option<PathBuf> {
    let t = std::fs::read_to_string(notebook()?).ok()?;
    let p = t.lines().find_map(|l| l.split_once('\t').filter(|(k, _)| *k == key))?.1;
    Some(PathBuf::from(p)).filter(|p| p.is_dir())
}
fn remember(key: &str, dir: &Path) {
    let Some(f) = notebook().filter(|_| !key.is_empty()) else { return };
    let old = std::fs::read_to_string(&f).unwrap_or_default();
    let mut v = vec![format!("{key}\t{}", dir.display())];
    v.extend(old.lines().filter(|l| l.split_once('\t').is_some_and(|(k, _)| k != key)).take(80).map(str::to_string));
    let _ = std::fs::create_dir_all(f.parent().unwrap());
    let _ = std::fs::write(f, v.join("\n"));
}
/// "Imagens (*.png;*.jpg)" vira "Imagens": os padrões já filtram o que se vê.
pub(super) fn short(s: &str) -> String {
    match s.rfind('(') {
        Some(i) if i > 0 && s[i..].contains('*') => s[..i].trim().to_string(),
        _ => s.trim().to_string(),
    }
}
fn clean(s: &str) -> String {
    s.replace('&', "").trim().trim_end_matches(':').to_string()
}

impl Pick {
    pub fn new(mut req: Request, tx: Sender<Msg>, h: isize) -> Pick {
        let (say, heard) = channel();
        std::thread::spawn(move || {
            let each = |yes: bool| {
                let _ = say.send(yes);
                let _ = tx.send(Msg::Heard);
                post(h);
            };
            for l in std::io::stdin().lines().map_while(std::result::Result::ok) {
                each(l != "nao");
            }
            // Quem pediu não está mais lá.
            each(true);
        });
        (req.title, req.ok) = (clean(&req.title), clean(&req.ok));
        let (title, ok) = match req.kind {
            Kind::Save => (tr!("Salvar como"), tr!("Salvar")),
            Kind::Folder => (tr!("Selecionar pasta"), tr!("Selecionar pasta")),
            _ => (tr!("Abrir"), tr!("Abrir")),
        };
        for (s, d) in [(&mut req.title, title), (&mut req.ok, ok)] {
            if s.is_empty() {
                *s = d.into();
            }
        }
        // Um nome com pasta diz também onde começar.
        let n = PathBuf::from(&req.name);
        if let Some(d) = n.parent().filter(|d| n.is_absolute() && d.is_dir()) {
            req.dir = Some(d.to_path_buf());
            req.name = n.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        }
        let mut name = Field::new(&req.name);
        // Marca o nome sem a extensão, para escrever por cima.
        let stem = Path::new(&req.name).file_stem().map_or(0, |s| s.to_string_lossy().chars().count());
        name.mark(0, stem);
        let at = req.at.min(req.types.len().saturating_sub(1));
        Pick { on: req.kind == Kind::Save, name, x: 0.0, at, from: vec![], seen: vec![], swap: None, waiting: false, done: false, heard, req }
    }
    /// Onde começar: onde foi pedido, onde se esteve por último, ou onde foi sugerido.
    pub fn begin(&self) -> Option<PathBuf> {
        let dir = |p: &Option<PathBuf>| p.clone().filter(|p| p.is_dir());
        dir(&self.req.dir).or_else(|| last(&self.req.key)).or_else(|| dir(&self.req.hint))
    }
    /// Este item aparece?
    pub fn shows(&self, e: &Entry) -> bool {
        if e.dir {
            return true;
        }
        if self.req.kind == Kind::Folder {
            return false;
        }
        let m = self.req.masks(self.at);
        let n = e.name.to_lowercase();
        m.is_empty() || m.iter().any(|m| fits(m, &n))
    }
}

/// Prende a janela à de quem pediu e a põe no meio dela.
pub(super) fn settle(h: HWND, owner: isize) {
    use windows::Win32::Graphics::Gdi::*;
    let o = HWND(owner as _);
    // Uma cópia de teste trabalha fora da tela.
    if cfg!(debug_assertions) {
        let _ = unsafe { SetWindowPos(h, Some(HWND_BOTTOM), -6000, -5000, 1000, 640, SWP_NOACTIVATE) };
        return;
    }
    unsafe {
        if !o.is_invalid() && IsWindow(Some(o)).as_bool() {
            let o = GetAncestor(o, GA_ROOT);
            SetWindowLongPtrW(h, GWLP_HWNDPARENT, o.0 as isize);
            let (mut a, mut b) = (RECT::default(), RECT::default());
            if IsWindowVisible(o).as_bool() && !IsIconic(o).as_bool() && GetWindowRect(o, &mut a).is_ok() && GetWindowRect(h, &mut b).is_ok() {
                let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(o, MONITOR_DEFAULTTONEAREST), &mut i);
                let (w, t, s) = (b.right - b.left, b.bottom - b.top, i.rcWork);
                let x = ((a.left + a.right - w) / 2).clamp(s.left, (s.right - w).max(s.left));
                let y = ((a.top + a.bottom - t) / 2).clamp(s.top, (s.bottom - t).max(s.top));
                let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }
}
pub(super) fn ready(h: HWND) {
    if !cfg!(debug_assertions) {
        let _ = unsafe { SetForegroundWindow(h) };
    }
    tell("pronto\n");
}

impl App {
    /// Só o que pode ser escolhido.
    pub(super) fn sift(&self, v: &mut Vec<Entry>) {
        if let Some(p) = &self.pick {
            v.retain(|e| p.shows(e));
        }
    }
    pub(super) fn foot_tall(&self) -> f32 {
        if self.pick.is_some() { FOOT } else { 0.0 }
    }
    /// O que foi escolhido nas pastas passa para o campo do nome.
    pub(super) fn sync(&mut self) {
        let (Some(k), Some(p)) = (&mut self.pick, &self.page) else { return };
        let dirs = k.req.kind == Kind::Folder;
        let one: Vec<usize> = if k.req.kind == Kind::Many { p.picked.iter().copied().collect() } else { p.chosen.into_iter().collect() };
        let v: Vec<&Entry> = one.iter().filter_map(|i| p.items.get(*i)).filter(|e| e.dir == dirs).collect();
        let seen: Vec<PathBuf> = v.iter().map(|e| e.path.clone()).collect();
        if seen == k.seen {
            return;
        }
        k.seen = seen.clone();
        k.swap = None;
        if v.is_empty() {
            if !k.from.is_empty() {
                k.name = Field::default();
                k.from.clear();
            }
            return;
        }
        k.name = Field::new(&match &v[..] {
            [e] => e.name.clone(),
            v => v.iter().map(|e| format!("\"{}\"", e.name)).collect::<Vec<_>>().join(" "),
        });
        if k.req.kind != Kind::Save {
            k.from = seen;
        }
    }
    /// A faixa de baixo: nome, tipo e botões. Devolve onde fica o cursor do nome.
    pub(super) fn foot(&mut self, hits: &mut Vec<Hit>) -> Result<Option<Rect>> {
        let (c, pal) = (self.card(), self.theme.pal);
        let here = self.title(&self.path);
        let Some(k) = &mut self.pick else { return Ok(None) };
        let top = c.bottom() - FOOT;
        let mut hit = |r: Rect, act: Act| hits.push(Hit { r: r.offset(c.x, top), act });
        let mut caret = None;
        self.ch.foot.visual.SetOffset(Vector3 { X: (c.x * self.k).round(), Y: (top * self.k).round(), Z: 0.0 })?;
        self.ch.foot.paint(c.w, FOOT, self.k, |p| {
            p.fill(rect(1.0, 0.0, c.w - 2.0, 1.0), 0.0, pal.line);
            let (y, h) = (13.0, 36.0);
            let mut x = c.w - 14.0;
            let button = |p: &mut Painter, right: f32, text: &str, main: bool| {
                let w = (p.measure(text, 13.0, 650) + 34.0).clamp(92.0, 220.0);
                let r = rect(right - w, y, w, h);
                p.fill(r, 11.0, if main { pal.accent } else { pal.well });
                if !main {
                    p.stroke(r, 11.0, 1.0, pal.line);
                }
                p.text(text, r.inset(8.0, 0.0), style(13.0, if main { 650 } else { 500 }, if main { pal.on_accent } else { pal.text }, Align::Center));
                r
            };
            if let Some(s) = &k.swap {
                let r = button(p, x, tr!("Substituir"), true);
                hit(r, Act::Swap(true));
                let r = button(p, r.x - 8.0, tr!("Voltar"), false);
                hit(r, Act::Swap(false));
                x = r.x - 12.0;
                p.icon('\u{E7BA}', rect(16.0, y, 22.0, h), 15.0, pal.warn);
                let n = s.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                p.text(&tr!("“{}” já existe aqui. Quer trocar pelo novo?", n), rect(46.0, y, x - 46.0, h), style(13.0, 500, pal.text, Align::Left));
                return;
            }
            let r = button(p, x, &k.req.ok, true);
            hit(r, Act::Accept);
            let r = button(p, r.x - 8.0, tr!("Cancelar"), false);
            hit(r, Act::Cancel);
            x = r.x - 8.0;
            if let Some(t) = k.req.types.get(k.at).map(|t| short(&t.0)) {
                let w = (p.measure(&t, 13.0, 450) + 46.0).clamp(110.0, (c.w * 0.24).max(130.0));
                let r = rect(x - w, y, w, h);
                p.fill(r, 11.0, pal.well);
                p.stroke(r, 11.0, 1.0, pal.line);
                p.text(&t, rect(r.x + 13.0, r.y, r.w - 40.0, h), style(13.0, 450, pal.text, Align::Left));
                p.icon('\u{E70D}', rect(r.right() - 27.0, r.y, 16.0, h), 9.0, pal.dim);
                hit(r, Act::Kinds);
                x = r.x - 8.0;
            }
            let r = rect(14.0, y, x - 14.0, h);
            p.fill(r, 11.0, pal.well);
            if k.on {
                p.stroke(r, 11.0, 1.4, pal.accent.alpha(0.85));
            } else {
                p.stroke(r, 11.0, 1.0, pal.line);
            }
            hit(r, Act::Name);
            let t = r.inset(13.0, 0.0);
            k.x = c.x + t.x;
            let mut at = t.x;
            if k.name.is_empty() {
                let hint = if k.req.kind == Kind::Folder { here.as_str() } else { tr!("Nome do arquivo") };
                p.text(hint, t, style(13.0, 400, pal.faint, Align::Left));
            } else {
                let (c1, x1) = text_field(p, &k.name, t, 450, &pal, false);
                (at, k.x) = (c1, c.x + x1);
            }
            let (a, b) = k.name.span();
            if k.on && a == b {
                caret = Some(rect(c.x + at, top + y + 9.0, 1.4, 18.0));
            }
        })?;
        Ok(caret)
    }
    pub(super) fn name_key(&mut self, k: VIRTUAL_KEY) -> Result<()> {
        match k {
            VK_RETURN => return self.accept(),
            VK_TAB | VK_DOWN | VK_UP => {
                self.blur();
                return if k == VK_TAB { self.chrome(None) } else { self.step(0) };
            }
            _ => {}
        }
        if let Some(p) = &mut self.pick {
            if Self::edit(self.hwnd, &mut p.name, k, |c| !c.is_control()) == Did::Changed {
                p.from.clear();
            }
        }
        self.chrome(None)
    }
    pub(super) fn name_char(&mut self, c: char) -> Result<()> {
        if let Some(p) = &mut self.pick {
            p.name.insert(c.encode_utf8(&mut [0; 4]));
            p.from.clear();
        }
        self.chrome(None)
    }
    /// Outro tipo de arquivo: mostra só os dele, e ao salvar troca a extensão.
    pub(super) fn set_kind(&mut self, i: usize) -> Result<()> {
        let Some(p) = &mut self.pick else { return Ok(()) };
        if i == p.at || i >= p.req.types.len() {
            return Ok(());
        }
        let old = std::mem::replace(&mut p.at, i);
        if p.req.kind == Kind::Save && !p.req.ext.is_empty() {
            let n = p.name.string();
            if let (Some((stem, e)), Some(new)) = (n.rsplit_once('.'), p.req.exts(i).first()) {
                if p.req.exts(old).contains(&e.to_lowercase()) && !p.req.exts(i).contains(&e.to_lowercase()) {
                    p.name = Field::new(&format!("{stem}.{new}"));
                }
            }
        }
        self.again();
        self.chrome(None)
    }
    /// O botão principal, ou Enter.
    pub(super) fn accept(&mut self) -> Result<()> {
        let Some(k) = self.pick.as_ref().filter(|k| !k.waiting) else { return Ok(()) };
        if !k.from.is_empty() {
            return self.send(k.from.clone());
        }
        let kind = k.req.kind;
        let text = k.name.string();
        let all = if kind == Kind::Save { Some(text.trim().to_string()).filter(|t| !t.is_empty()).into_iter().collect() } else { names(&text) };
        if all.is_empty() {
            let on = self.page.as_ref().and_then(|p| Some((p.chosen?, p.items.get(p.chosen?)?.dir)));
            return match (kind, on) {
                (Kind::Folder, _) if self.failed.is_none() => self.send(vec![self.path.clone()]),
                (_, Some((i, true))) => self.open(i),
                (Kind::Save, _) => {
                    self.say(tr!("Dê um nome ao arquivo"));
                    Ok(())
                }
                _ => {
                    self.say(tr!("Escolha um arquivo"));
                    Ok(())
                }
            };
        }
        let mut v: Vec<PathBuf> = all.iter().filter_map(|n| way::parse(n, &self.path)).collect();
        if let [d] = &v[..] {
            if d.is_dir() {
                if kind == Kind::Folder {
                    return self.send(v);
                }
                let d = d.clone();
                if let Some(k) = &mut self.pick {
                    k.name = Field::default();
                }
                return self.act(Act::Go(d));
            }
        }
        let Some(k) = &self.pick else { return Ok(()) };
        match kind {
            Kind::Folder => {
                self.say(tr!("Essa pasta não existe"));
                Ok(())
            }
            Kind::Save => {
                let Some(p) = v.pop() else { return Ok(()) };
                let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if n.is_empty() || !n.chars().all(ops::allowed) {
                    self.say(tr!("Esse nome tem letras que o Windows não aceita"));
                    return Ok(());
                }
                let p = p.with_file_name(k.req.full(&n, k.at));
                if !p.parent().is_some_and(|d| d.is_dir()) {
                    self.say(tr!("Essa pasta não existe"));
                    return Ok(());
                }
                if p.exists() && k.req.overwrite {
                    self.blur();
                    if let Some(k) = &mut self.pick {
                        k.swap = Some(p);
                    }
                    return self.chrome(None);
                }
                self.send(vec![p])
            }
            _ => {
                let exts: Vec<String> = k.req.exts(k.at).into_iter().chain(Some(k.req.ext.clone()).filter(|e| !e.is_empty())).collect();
                for (p, n) in v.iter_mut().zip(&all) {
                    if p.is_file() {
                        continue;
                    }
                    if let Some(q) = exts.iter().map(|e| PathBuf::from(format!("{}.{e}", p.display()))).find(|q| q.is_file()) {
                        *p = q;
                    } else if k.req.exists {
                        let t = tr!("Não encontrei “{}” aqui", n);
                        self.say(&t);
                        return Ok(());
                    }
                }
                self.send(v)
            }
        }
    }
    pub(super) fn swap_file(&mut self, yes: bool) -> Result<()> {
        let Some(k) = &mut self.pick else { return Ok(()) };
        let p = k.swap.take();
        k.on = !yes;
        match p.filter(|_| yes) {
            Some(p) => self.send(vec![p]),
            None => self.chrome(None),
        }
    }
    /// Entrega a quem pediu e espera saber se serve.
    pub(super) fn send(&mut self, mut v: Vec<PathBuf>) -> Result<()> {
        let Some(k) = &mut self.pick else { return Ok(()) };
        if k.waiting || v.is_empty() {
            return Ok(());
        }
        if matches!(k.req.kind, Kind::Open | Kind::Many) && !k.req.links {
            for p in &mut v {
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                    if let Some(t) = files::target(p).filter(|t| t.is_file()) {
                        *p = t;
                    }
                }
            }
        }
        k.waiting = true;
        // Escolhendo uma pasta, a próxima vez começa na de cima dela.
        if let Some(d) = v[0].parent().or(Some(&v[0])) {
            remember(&k.req.key, d);
        }
        tell(&Answer { paths: v, at: k.at }.write());
        Ok(())
    }
    pub(super) fn heard(&mut self) {
        let Some(k) = &mut self.pick else { return };
        while let Ok(yes) = k.heard.try_recv() {
            k.waiting = false;
            if yes && !k.done {
                k.done = true;
                let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    }
    /// A janela vai fechar: se nada foi escolhido, é desistir.
    pub fn hush(&mut self) {
        if let Some(k) = self.pick.as_mut().filter(|k| !k.done) {
            tell("cancelado\n");
            let _ = k.heard.recv_timeout(Duration::from_millis(600));
        }
    }
    pub(super) fn swapping(&self) -> bool {
        self.pick.as_ref().is_some_and(|k| k.swap.is_some())
    }
}
