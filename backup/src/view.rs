//! O que aparece na janela.
use super::*;
use smooth_base::item::middle;
use smooth_base::style;
use smooth_compose::{Align, TextStyle};
use smooth_shapes::color::{Color, Palette};

pub const ROW: f32 = 46.0;
const CARD: f32 = 118.0;
const TOP: f32 = BAR + 2.0;

pub struct Status {
    icon: char,
    ink: Color,
    /// Quanto do anel está cheio.
    ring: f32,
    pub title: String,
    pub sub: String,
    go: Option<(&'static str, Tone, Act)>,
}

/// "12 novos · 3 trocados · 45 MB".
fn told(s: &round::Sum) -> String {
    let mut v = vec![];
    let one = |n: u64, a: &'static str, b: String| if n == 1 { a.to_string() } else { b };
    if s.new > 0 {
        v.push(one(s.new, tr!("1 novo"), tr!("{} novos", count(s.new))));
    }
    if s.changed > 0 {
        v.push(one(s.changed, tr!("1 trocado"), tr!("{} trocados", count(s.changed))));
    }
    if s.gone > 0 {
        v.push(one(s.gone, tr!("1 apagado"), tr!("{} apagados", count(s.gone))));
    }
    if s.missed > 0 {
        v.push(tr!("{} de fora", count(s.missed)));
    }
    if v.is_empty() {
        v.push(tr!("Nada mudou").into());
    }
    if s.bytes > 0 {
        v.push(files::size(s.bytes));
    }
    v.join(" · ")
}
fn bar(p: &Painter, pal: &Palette, r: Rect, v: f32, ink: Color) {
    p.fill(r, r.h / 2.0, pal.track);
    if v > 0.0 {
        p.fill(rect(r.x, r.y, (r.w * v.min(1.0)).max(r.h), r.h), r.h / 2.0, ink);
    }
}

impl App {
    pub fn status(&self, d: &Desk<Self>) -> Status {
        self.tell(&d.theme.pal)
    }
    fn tell(&self, pal: &Palette) -> Status {
        let s = &self.set;
        let mk = |icon, ink, title: String, sub: String, go| Status { icon, ink, ring: 1.0, title, sub, go };
        let copy = Some((tr!("Copiar agora"), Tone::Accent, Act::Go));
        let retry = Some((tr!("Tentar de novo"), Tone::Accent, Act::Go));
        if let Some(w) = &self.run {
            let p = w.ctl.at.lock().unwrap().clone();
            let stop = Some((tr!("Parar"), Tone::Plain, Act::Halt));
            if w.ctl.stop.load(Ordering::Relaxed) {
                return Status { ring: 0.0, ..mk('\u{E71A}', pal.dim, tr!("Parando…").into(), tr!("Só falta terminar o passo em curso").into(), None) };
            }
            if !p.moving {
                return Status { ring: 0.0, ..mk('\u{E721}', pal.accent, tr!("Vendo o que mudou…").into(), p.name, stop) };
            }
            let v = done(&p);
            let t = self.began.elapsed().as_secs_f64();
            let mut sub = tr!("{} de {}", files::size(p.bytes.0), files::size(p.bytes.1));
            if v > 0.02 && t > 3.0 {
                sub += &format!(" · {}", left(t * (1.0 - v) / v));
            }
            return Status { ring: v as f32, ..mk('\0', pal.accent, tr!("Copiando {} de {}", count((p.files.0 + 1).min(p.files.1)), many(p.files.1)), if p.name.is_empty() { sub } else { format!("{sub}\n{}", p.name) }, stop) };
        }
        if s.folders.is_empty() {
            return Status { ring: 0.0, ..mk('\u{E81C}', pal.accent, tr!("Escolha o que guardar").into(), tr!("Suas pastas continuam onde estão. O Backup guarda uma cópia delas em outro disco, com as versões de antes.").into(), Some((tr!("Escolher pasta"), Tone::Accent, Act::Add))) };
        }
        if s.dest.is_none() {
            return Status { ring: 0.0, ..mk('\u{E81C}', pal.accent, tr!("Escolha onde guardar").into(), tr!("Um disco externo, outra unidade ou uma pasta da rede.").into(), Some((tr!("Escolher destino"), Tone::Accent, Act::Dest))) };
        }
        if let Some(h) = self.held.first() {
            return mk('\u{E7BA}', pal.warn, tr!("Preciso de você: {}", self.title(&h.path)), tr!("{} de {} não estão mais lá. Não mexi na cópia desta pasta.", count(h.gone), many(h.total)), Some((tr!("Decidir"), Tone::Accent, Act::Held)));
        }
        match &self.trouble {
            Some(End::Full { need, free }) => {
                let sub = if *need > 0 { tr!("São precisos {} e há {} livres. Nada foi mudado.", files::size(*need), files::size(*free)) } else { tr!("O espaço acabou no meio. O que já foi copiado está inteiro.").into() };
                return mk('\u{E7BA}', pal.bad, tr!("Falta espaço no destino").into(), sub, retry);
            }
            Some(End::Alien) => return mk('\u{E7BA}', pal.bad, tr!("A cópia deste lugar não é esta").into(), tr!("Pode ser outro disco com a mesma letra. Nada foi mudado nele.").into(), Some((tr!("Escolher destino"), Tone::Accent, Act::Dest))),
            Some(End::Busy) => return mk('\u{E7BA}', pal.warn, tr!("Outra cópia está gravando aqui").into(), tr!("Espere ela terminar e tente de novo.").into(), retry),
            Some(End::Bad(e)) => return mk('\u{E7BA}', pal.bad, tr!("A cópia não terminou").into(), tr!("O destino respondeu: {}", e), retry),
            _ => {}
        }
        if let Some((p, why)) = self.shut.first() {
            return mk('\u{E7BA}', pal.warn, tr!("{} não abriu", self.title(p)), tr!("A cópia dela continua como estava ({}).", why), retry);
        }
        let since = now() - s.last;
        if self.here == Some(false) || self.trouble == Some(End::Away) {
            let sub = tr!("O disco da cópia não está ligado.").to_string();
            return match s.last {
                0 => mk('\u{E7BA}', pal.warn, tr!("Nada guardado ainda").into(), sub, retry),
                _ if since > 7 * DAY => mk('\u{E7BA}', pal.warn, tr!("Faz {} dias sem cópia", since / DAY), sub, retry),
                _ => mk('\u{E73E}', pal.dim, tr!("Tudo guardado {}", ago(since)), sub, retry),
            };
        }
        let last = self.rounds.last().map(|r| r.sum.clone().unwrap_or_default());
        if last.as_ref().is_some_and(|l| !l.whole) {
            return mk('\u{E769}', pal.warn, tr!("A cópia parou no meio").into(), tr!("O que já foi copiado está guardado. A próxima continua daí.").into(), Some((tr!("Continuar"), Tone::Accent, Act::Go)));
        }
        if s.last == 0 {
            return Status { ring: 0.0, ..mk('\u{E81C}', pal.accent, tr!("Pronto para a primeira cópia").into(), tr!("Ela demora mais. As próximas só copiam o que mudou.").into(), copy) };
        }
        let last = last.unwrap_or_default();
        if let Some(f) = s.folders.iter().find(|f| !f.safe) {
            return mk('\u{E7BA}', pal.warn, tr!("Falta copiar {}", self.title(&f.path)), tr!("O resto foi guardado {}.", ago(since)), copy);
        }
        let (n, b) = s.folders.iter().filter_map(|f| f.size).fold((0, 0), |a, x| (a.0 + x.0, a.1 + x.1));
        let mut sub = format!("{}, {}", many(n), files::size(b));
        if last.cloud > 0 {
            sub += &format!(". {}", if last.cloud == 1 { tr!("1 está só na nuvem e ficou de fora").into() } else { tr!("{} estão só na nuvem e ficaram de fora", count(last.cloud)) });
        }
        if since > 7 * DAY {
            return mk('\u{E7BA}', pal.warn, tr!("Faz {} dias sem cópia", since / DAY), sub, copy);
        }
        if last.missed > 0 {
            let sub = if last.missed == 1 { tr!("1 arquivo não pôde ser copiado").into() } else { tr!("{} arquivos não puderam ser copiados", count(last.missed)) };
            return mk('\u{E7BA}', pal.warn, tr!("Quase tudo guardado {}", ago(since)), sub, copy);
        }
        mk('\u{E73E}', pal.good, tr!("Tudo guardado {}", ago(since)), sub, copy)
    }

    /// Um lugar que se aperta, também pelo teclado: o contorno diz onde o Tab está.
    fn tap(&mut self, p: &Painter, ui: &mut Ui<Act>, r: Rect, radius: f32, a: Act, inner: bool) {
        ui.round(r, radius, a);
        self.ring(p, ui, r, radius, a, inner);
    }
    fn ring(&mut self, p: &Painter, ui: &Ui<Act>, r: Rect, radius: f32, a: Act, inner: bool) {
        self.stops.all.push((a, r, inner));
        if self.stops.at == Some(a) {
            p.stroke(r.inset(1.0, 1.0), radius, 2.0, ui.pal.accent);
        }
    }
    fn button(&mut self, p: &Painter, ui: &mut Ui<Act>, r: Rect, text: &str, tone: Tone, a: Act, inner: bool) {
        ui.button(p, r, text, tone, a);
        // Sobre o botão colorido o contorno da mesma cor não apareceria.
        self.stops.all.push((a, r, inner));
        if self.stops.at == Some(a) {
            p.stroke(r.inset(-2.5, -2.5), 13.0, 1.6, ui.pal.text);
        }
    }
    fn icon(&mut self, p: &Painter, ui: &mut Ui<Act>, r: Rect, glyph: char, tip: &'static str, a: Act, inner: bool) {
        ui.icon(p, r, glyph, false, tip, a);
        self.ring(p, ui, r, 10.0, a, inner);
    }
    fn choice(&mut self, p: &Painter, ui: &mut Ui<Act>, r: Rect, all: &[(&str, Act)], on: usize, inner: bool) {
        ui.choice(p, r, all, on);
        let w = (r.w - 6.0) / all.len() as f32;
        for (i, x) in all.iter().enumerate() {
            self.ring(p, ui, rect(r.x + 3.0 + i as f32 * w, r.y + 3.0, w, r.h - 6.0), 9.0, x.1, inner);
        }
    }
    /// Um campo de texto com o seu cursor.
    fn input(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, glyph: char, hint: &str, i: usize, inner: bool) {
        let f = self.fields[i].clone();
        self.left[i] = ui.field(p, r, glyph, hint, &f, self.focus == i, Act::Field(i));
        self.stops.all.push((Act::Field(i), r, inner));
    }

    fn side(&self, w: f32) -> f32 {
        if w < 860.0 { 256.0 } else { 300.0 }
    }
    pub fn area(&self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        // Vai até a borda da janela: a barra de rolagem fica na margem, e o conteúdo se alinha com o resto.
        let full = |y: f32, tall: f32| Some((rect(PAD, y, w - PAD, h - y - PAD), tall));
        match self.view {
            View::Home => {
                let left = 34.0 + self.set.folders.len() as f32 * 56.0 + if self.set.folders.is_empty() { 0.0 } else { 8.0 } + self.extra().len() as f32 * 48.0 + if self.extra().is_empty() { 0.0 } else { 30.0 };
                let right = 34.0 + 84.0 + 14.0 + 34.0 + self.past().max(1) as f32 * 46.0;
                full(TOP + CARD + PAD, left.max(right) + 6.0)
            }
            View::Round => full(TOP + 50.0, self.log.as_ref().and_then(|l| l.1.as_ref()).map_or(0, |v| v.len()) as f32 * 42.0 + 8.0),
            View::Restore => {
                self.shelf.as_ref()?;
                let n = if self.list == List::Dates { self.dates().len() } else { self.rows.len() };
                let y = TOP + 76.0;
                Some((rect(PAD, y, w - PAD * 3.0 - self.side(w), h - y - PAD), n as f32 * ROW + 6.0))
            }
            View::Set => full(TOP, 454.0 + self.chips(w - PAD * 2.0 - 36.0).1),
        }
    }
    /// As pastas sugeridas que ainda não estão na lista.
    fn extra(&self) -> Vec<usize> {
        (0..self.places.len()).filter(|i| !self.set.has(&self.places[*i].path)).collect()
    }
    fn past(&self) -> usize {
        self.rounds.len().min(60)
    }

    pub fn draw_all(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let b = ui.bar;
        let tabs = [(tr!("Início"), Act::Tab(View::Home)), (tr!("Restaurar"), Act::Tab(View::Restore)), (tr!("Ajustes"), Act::Tab(View::Set))];
        let on = match self.view {
            View::Restore => 1,
            View::Set => 2,
            _ => 0,
        };
        let w = b.w.min(318.0);
        self.choice(p, ui, rect(b.right() - w - 6.0, b.y, w, 34.0), &tabs, on, false);
        match self.view {
            View::Home => self.draw_status(p, ui),
            View::Round => self.draw_round_head(p, ui),
            View::Restore => self.draw_restore(p, ui),
            View::Set => {}
        }
    }
    pub fn draw_inner(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        match self.view {
            View::Home => self.draw_home(p, ui),
            View::Round => self.draw_round(p, ui),
            View::Restore if self.list == List::Dates => self.draw_dates(p, ui),
            View::Restore => self.draw_rows(p, ui),
            View::Set => self.draw_set(p, ui),
        }
    }

    fn draw_status(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let c = rect(PAD, TOP, ui.size.0 - PAD * 2.0, CARD);
        let s = self.tell(&pal);
        p.fill(c, 16.0, s.ink.alpha(if self.run.is_some() || s.ring == 0.0 { 0.07 } else { 0.10 }));
        p.stroke(c, 16.0, 1.0, pal.line);
        let (x, y) = (c.x + 62.0, c.cy());
        p.ring(x, y, 34.0, 6.0, s.ring, s.ink, pal.track);
        let r = rect(x - 30.0, y - 30.0, 60.0, 60.0);
        if s.icon == '\0' {
            p.text(&format!("{:.0}%", s.ring * 100.0), r, style(15.0, 650, pal.text, Align::Center));
        } else {
            p.icon(s.icon, r, 24.0, s.ink);
        }
        let mut right = c.right() - 18.0;
        if let Some((text, tone, a)) = s.go {
            let w = (p.measure(text, 13.0, 600) + 40.0).max(120.0);
            self.button(p, ui, rect(right - w, y - 20.0, w, 40.0), text, tone, a, false);
            right -= w + 18.0;
        }
        let t = rect(c.x + 116.0, 0.0, right - c.x - 116.0, 0.0);
        let missed = self.run.is_none() && s.icon == '\u{E7BA}' && s.go.is_some_and(|g| g.2 == Act::Go) && self.trouble.is_none() && self.shut.is_empty() && self.here == Some(true) && self.rounds.last().and_then(|r| r.sum.as_ref()).is_some_and(|x| x.whole && x.missed > 0);
        let tall = p.height(&s.sub, 13.0, 450, t.w).min(36.0);
        let all = 28.0 + 3.0 + tall + if missed { 26.0 } else { 0.0 };
        let top = y - all / 2.0;
        p.text(&s.title, rect(t.x, top, t.w, 28.0), style(20.0, 650, pal.text, Align::Left));
        let sub = rect(t.x, top + 31.0, t.w, tall);
        if s.sub.contains('\n') {
            // O nome do arquivo muda sem parar: cada parte na sua linha, para nada pular.
            for (i, l) in s.sub.split('\n').enumerate() {
                let l = middle(p, l, t.w, 13.0, 450);
                p.text(&l, rect(t.x, sub.y + i as f32 * 18.0, t.w, 18.0), style(13.0, 450, if i == 0 { pal.dim } else { pal.faint }, Align::Left));
            }
        } else if tall > 20.0 {
            p.text(&s.sub, sub, TextStyle { wrap: true, ..style(13.0, 450, pal.dim, Align::Left) });
        } else {
            p.text(&s.sub, rect(t.x, sub.y, t.w, 18.0), style(13.0, 450, pal.dim, Align::Left));
        }
        if missed {
            let text = tr!("Ver quais");
            let w = p.measure(text, 12.5, 600) + 20.0;
            let r = rect(t.x - 10.0, sub.bottom() + 2.0, w, 26.0);
            p.text(text, r, style(12.5, 600, pal.accent, Align::Center));
            self.tap(p, ui, r, 9.0, Act::Missed, false);
        }
    }
    fn draw_home(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let c = rect(0.0, 0.0, ui.size.0 - PAD, 0.0).columns(2, 14.0);
        let (l, r) = (c[0], c[1]);
        let head = |p: &Painter, x: f32, y: f32, w: f32, s: &str| p.text(s, rect(x + 6.0, y, w, 26.0), style(14.0, 650, pal.text, Align::Left));

        head(p, l.x, 2.0, l.w - 50.0, tr!("Pastas"));
        self.icon(p, ui, rect(l.right() - 32.0, 0.0, 30.0, 30.0), '\u{E710}', tr!("Guardar mais uma pasta"), Act::Add, true);
        let mut y = 34.0;
        for i in 0..self.set.folders.len() {
            let f = self.set.folders[i].clone();
            let q = rect(l.x, y, l.w, 50.0);
            ui.card(p, q);
            let bad = self.held.iter().any(|h| h.path == f.path) || self.shut.iter().any(|h| h.0 == f.path);
            p.icon(if bad { '\u{E7BA}' } else { '\u{E8B7}' }, rect(q.x + 10.0, q.y, 26.0, q.h), 16.0, if bad { pal.warn } else { pal.accent });
            let (size, n) = f.size.map_or((tr!("Contando…").to_string(), String::new()), |z| (files::size(z.1), many(z.0)));
            let w = p.measure(&size, 12.5, 600).max(p.measure(&n, 11.5, 450)) + 4.0;
            let t = rect(q.x + 46.0, q.y, q.w - 46.0 - w - 22.0, 0.0);
            p.text(&self.title(&f.path), rect(t.x, q.y + 7.0, t.w, 19.0), style(13.5, 600, pal.text, Align::Left));
            let path = middle(p, &self.shown(&f.path), t.w, 11.5, 450);
            p.text(&path, rect(t.x, q.y + 26.0, t.w, 16.0), style(11.5, 450, pal.dim, Align::Left));
            p.text(&size, rect(q.right() - w - 14.0, q.y + if n.is_empty() { 16.0 } else { 7.0 }, w, 19.0), style(12.5, 600, if n.is_empty() { pal.dim } else { pal.text }, Align::Right));
            p.text(&n, rect(q.right() - w - 14.0, q.y + 26.0, w, 16.0), style(11.5, 450, pal.dim, Align::Right));
            self.tap(p, ui, q, 16.0, Act::Folder(i), true);
            y += 56.0;
        }
        let extra = self.extra();
        if !extra.is_empty() {
            if !self.set.folders.is_empty() {
                y += 8.0;
            }
            p.text(tr!("Sugestões"), rect(l.x + 6.0, y, l.w - 12.0, 22.0), style(12.0, 600, pal.dim, Align::Left));
            y += 26.0;
            for i in extra {
                let x = self.places[i].clone();
                let q = rect(l.x, y, l.w, 42.0);
                p.stroke(q, 14.0, 1.0, pal.line);
                p.icon(x.icon, rect(q.x + 10.0, q.y, 26.0, q.h), 15.0, pal.dim);
                p.text(&x.name, rect(q.x + 46.0, q.y, q.w - 90.0, q.h), style(13.0, 550, pal.text, Align::Left));
                p.icon('\u{E710}', rect(q.right() - 38.0, q.y, 28.0, q.h), 12.0, pal.accent);
                self.tap(p, ui, q, 14.0, Act::Suggest(i), true);
                y += 48.0;
            }
        }

        head(p, r.x, 2.0, r.w, tr!("Destino"));
        let q = rect(r.x, 34.0, r.w, 84.0);
        ui.card(p, q);
        let on = self.here == Some(true);
        p.icon('\u{E88E}', rect(q.x + 10.0, q.y + 9.0 + if on && self.room.is_some() { 0.0 } else { 14.0 }, 26.0, 36.0), 17.0, if on { pal.accent } else { pal.dim });
        // Sem a barra, o texto fica no meio.
        let lift = if on && self.room.is_some() { 0.0 } else { 14.0 };
        let t = rect(q.x + 46.0, q.y + lift, q.w - 60.0, 0.0);
        let name = self.set.dest.as_ref().map_or(tr!("Nenhum ainda").to_string(), |x| middle(p, &self.shown(x), t.w, 13.5, 600));
        p.text(&name, rect(t.x, t.y + 9.0, t.w, 19.0), style(13.5, 600, pal.text, Align::Left));
        let sub = match (&self.set.dest, self.here, self.room) {
            (None, ..) => tr!("Clique para escolher").to_string(),
            (_, None, _) => tr!("Procurando…").into(),
            (_, Some(false), _) => tr!("Não está ligado").into(),
            (_, _, Some(z)) => tr!("{} livres de {}", files::size(z.free), files::size(z.total)),
            _ => String::new(),
        };
        p.text(&sub, rect(t.x, t.y + 28.0, t.w, 17.0), style(12.0, 450, if self.here == Some(false) && self.set.dest.is_some() { pal.warn } else { pal.dim }, Align::Left));
        if let (true, Some(z)) = (on, self.room) {
            let used = 1.0 - z.free as f32 / z.total.max(1) as f32;
            bar(p, &pal, rect(q.x + 16.0, q.bottom() - 20.0, q.w - 32.0, 6.0), used, if used > 0.93 { pal.bad } else if used > 0.85 { pal.warn } else { pal.accent });
        }
        self.tap(p, ui, q, 16.0, Act::Dest, true);

        let y = 34.0 + 84.0 + 14.0;
        head(p, r.x, y + 2.0, r.w, tr!("Histórico"));
        let y = y + 34.0;
        if self.rounds.is_empty() {
            p.text(if self.set.begun && self.here == Some(false) { tr!("Aparece quando o disco for ligado") } else { tr!("As cópias feitas aparecem aqui") }, rect(r.x + 6.0, y, r.w - 12.0, 30.0), style(12.5, 450, pal.faint, Align::Left));
        }
        for n in 0..self.past() {
            let i = self.rounds.len() - 1 - n;
            let q = rect(r.x, y + n as f32 * 46.0, r.w, 44.0);
            let x = self.rounds[i].clone();
            let s = x.sum.clone().unwrap_or_default();
            if p.sees(q) {
                let (icon, ink) = if !s.whole { ('\u{E769}', pal.warn) } else if s.missed > 0 { ('\u{E7BA}', pal.warn) } else { ('\u{E73E}', pal.good) };
                p.icon(icon, rect(q.x + 8.0, q.y, 26.0, q.h), 13.0, ink);
                p.text(&when(x.t), rect(q.x + 44.0, q.y + 4.0, q.w - 74.0, 18.0), style(13.0, 550, pal.text, Align::Left));
                let what = if s.whole { told(&s) } else { format!("{} · {}", tr!("Interrompida"), told(&s)) };
                p.text(&what, rect(q.x + 44.0, q.y + 22.0, q.w - 74.0, 17.0), style(11.5, 450, pal.dim, Align::Left));
                p.icon('\u{E76C}', rect(q.right() - 28.0, q.y, 20.0, q.h), 9.0, pal.faint);
            }
            self.tap(p, ui, q, 12.0, Act::Round(i), true);
        }
    }

    fn draw_round_head(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        self.icon(p, ui, rect(PAD, TOP + 4.0, 34.0, 34.0), '\u{E72B}', tr!("Voltar"), Act::Back, false);
        let Some((stamp, lines)) = &self.log else { return };
        let r = self.rounds.iter().find(|r| r.stamp == *stamp);
        let w = ui.size.0 - PAD * 2.0 - 60.0;
        p.text(&r.map_or(stamp.clone(), |r| tr!("Cópia: {}", when(r.t))), rect(PAD + 46.0, TOP, w, 24.0), style(16.0, 650, pal.text, Align::Left));
        let s = r.and_then(|r| r.sum.clone()).unwrap_or_default();
        let mut sub = told(&s);
        if s.cloud > 0 {
            sub += &format!(" · {}", tr!("{} só na nuvem", count(s.cloud)));
        }
        if s.links > 0 {
            sub += &format!(" · {}", tr!("{} atalhos não seguidos", count(s.links)));
        }
        if lines.as_ref().is_some_and(|v| v.len() == LINES) {
            sub += &format!(" · {}", tr!("aqui, só os primeiros {}", count(LINES as u64)));
        }
        p.text(&sub, rect(PAD + 46.0, TOP + 24.0, w, 18.0), style(12.0, 450, pal.dim, Align::Left));
        let empty = match lines {
            None => tr!("Lendo…"),
            Some(v) if v.is_empty() => tr!("Nenhum arquivo mudou nesta cópia"),
            _ => return,
        };
        p.text(empty, rect(PAD, TOP + 60.0, ui.size.0 - PAD * 2.0, 120.0), style(13.5, 500, pal.dim, Align::Center));
    }
    fn draw_round(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let Some((_, Some(v))) = &self.log else { return };
        let w = ui.size.0 - PAD;
        for (i, (what, path, tail)) in v.iter().enumerate() {
            let q = rect(0.0, i as f32 * 42.0, w, 42.0);
            if !p.sees(q) {
                continue;
            }
            let (icon, ink, say) = match what.as_str() {
                "novo" => ('\u{E710}', pal.good, tr!("Novo")),
                "trocado" => ('\u{E72C}', pal.accent, tr!("Trocado")),
                "apagado" => ('\u{E74D}', pal.dim, tr!("Apagado da origem")),
                _ => ('\u{E7BA}', pal.warn, tr!("Não copiado")),
            };
            p.icon(icon, rect(q.x + 8.0, q.y, 26.0, q.h), 13.0, ink);
            let path = Path::new(path);
            let miss = what == "nao copiado";
            let right = if miss { tail.clone() } else { tail.parse().map(files::size).unwrap_or_default() };
            let rw = (p.measure(&right, 12.0, 500).max(p.measure(say, 11.5, 450)) + 6.0).min(q.w * 0.42);
            let t = rect(q.x + 44.0, q.y, q.w - 44.0 - rw - 20.0, 0.0);
            let name = middle(p, &path.file_name().unwrap_or_default().to_string_lossy(), t.w, 13.0, 550);
            p.text(&name, rect(t.x, q.y + 4.0, t.w, 18.0), style(13.0, 550, pal.text, Align::Left));
            p.text(&path.parent().unwrap_or(path).to_string_lossy(), rect(t.x, q.y + 21.0, t.w, 16.0), style(11.5, 450, pal.dim, Align::Left));
            p.text(&right, rect(q.right() - rw - 8.0, q.y + 4.0, rw, 18.0), style(12.0, 500, if miss { pal.warn } else { pal.text }, Align::Right));
            p.text(say, rect(q.right() - rw - 8.0, q.y + 21.0, rw, 16.0), style(11.5, 450, pal.dim, Align::Right));
        }
    }

    fn draw_restore(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let Some(s) = &self.shelf else {
            let (title, sub, go) = if self.run.is_some() {
                (tr!("Copiando agora"), tr!("Dá para restaurar quando a cópia terminar.").to_string(), None)
            } else if !self.set.begun {
                (tr!("Nada guardado ainda"), tr!("Depois da primeira cópia, os arquivos aparecem aqui, em cada data.").into(), Some((tr!("Ir para o Início"), Act::Tab(View::Home))))
            } else if self.here == Some(false) {
                (tr!("Ligue o disco da cópia"), tr!("Os arquivos guardados aparecem assim que ele for encontrado.").into(), Some((tr!("Escolher destino"), Act::Dest)))
            } else if let Some(e) = &self.wrong {
                (tr!("Não deu para ler a cópia"), e.clone(), Some((tr!("Tentar de novo"), Act::Tab(View::Restore))))
            } else {
                (tr!("Lendo a cópia…"), String::new(), None)
            };
            let c = rect(PAD, BAR, w - PAD * 2.0, h - BAR - PAD);
            let y = c.cy() - 60.0;
            p.icon('\u{E81C}', rect(c.x, y - 50.0, c.w, 44.0), 34.0, pal.faint);
            p.text(title, rect(c.x, y, c.w, 28.0), style(18.0, 650, pal.text, Align::Center));
            p.text(&sub, rect(c.x, y + 30.0, c.w, 20.0), style(13.0, 450, pal.dim, Align::Center));
            if let Some((t, a)) = go {
                self.button(p, ui, rect(c.cx() - 80.0, y + 68.0, 160.0, 38.0), t, Tone::Accent, a, false);
            }
            return;
        };
        let side = self.side(w);
        let (at, last) = (self.at, s.rounds.len().saturating_sub(1));
        let label = s.rounds.get(at).map(|r| if at == last { tr!("Mais nova: {}", when(r.t)) } else { when(r.t) }).unwrap_or_default();
        let (oldest, some) = (self.dates().last() == Some(&at), !s.rounds.is_empty());
        let dir = self.dir_at.clone();
        // A data, com a de antes e a de depois.
        let a = rect(PAD, TOP, w - PAD * 3.0 - side, 34.0);
        let dim = |on: bool| if on { pal.text } else { pal.faint.alpha(pal.faint.a * 0.6) };
        let (b, n) = (rect(a.x, a.y, 32.0, 34.0), rect(a.right() - 32.0, a.y, 32.0, 34.0));
        p.icon('\u{E76B}', b, 12.0, dim(!oldest && some));
        p.icon('\u{E76C}', n, 12.0, dim(at != last && some));
        if !oldest && some {
            ui.push_tip(b, Act::Older, tr!("Data de antes (Alt+seta para a esquerda)"));
            self.ring(p, ui, b, 10.0, Act::Older, false);
        }
        let m = rect(b.right() + 4.0, a.y, n.x - b.right() - 8.0, 34.0);
        p.fill(m, 11.0, if self.list == List::Dates { pal.accent.alpha(0.22) } else { pal.track });
        p.icon('\u{E787}', rect(m.x + 8.0, m.y, 24.0, m.h), 13.0, pal.accent);
        p.text(&label, rect(m.x + 38.0, m.y, m.w - 66.0, m.h), style(13.0, 600, pal.text, Align::Left));
        p.icon('\u{E70D}', rect(m.right() - 26.0, m.y, 18.0, m.h), 9.0, pal.dim);
        self.tap(p, ui, m, 11.0, Act::Dates, false);
        if at != last && some {
            ui.push_tip(n, Act::Newer, tr!("Data de depois (Alt+seta para a direita)"));
            self.ring(p, ui, n, 10.0, Act::Newer, false);
        }
        self.input(p, ui, rect(w - PAD - side, TOP, side, 34.0), '\u{E721}', tr!("Procurar em todas as datas"), FIND, false);

        // Onde se está.
        let c = rect(PAD, TOP + 40.0, a.w, 30.0);
        match self.list {
            List::Dates => p.text(tr!("Escolha uma data"), c.inset(8.0, 0.0), style(13.0, 600, pal.text, Align::Left)),
            List::Found => {
                let n = self.rows.len();
                let s = if n == 0 { tr!("Nada com este nome").to_string() } else if n >= 300 { tr!("Os primeiros 300. Escreva mais para achar o certo.").into() } else { tr!("{} em todas as datas", many(n as u64)) };
                p.text(&s, c.inset(8.0, 0.0), style(13.0, 600, pal.text, Align::Left));
            }
            List::Folder => {
                let mut v = vec![tr!("Tudo").to_string()];
                v.extend(dir.components().map(|x| x.as_os_str().to_string_lossy().into_owned()));
                let long = |p: &Painter, s: &str| (p.measure(s, 13.0, 650).ceil() + 18.0).min(170.0);
                let mut from = 0;
                while from + 1 < v.len() && v[from..].iter().map(|s| long(p, s) + 14.0).sum::<f32>() > c.w {
                    from += 1;
                }
                let mut x = c.x;
                for (i, s) in v.iter().enumerate().skip(from) {
                    if i > from {
                        p.icon('\u{E76C}', rect(x, c.y, 14.0, c.h), 8.0, pal.faint);
                        x += 14.0;
                    }
                    let last = i + 1 == v.len();
                    let r = rect(x, c.y, long(p, s).min(c.right() - x), c.h);
                    p.text(s, r.inset(8.0, 0.0), style(13.0, if last { 650 } else { 500 }, if last { pal.text } else { pal.dim }, Align::Left));
                    if !last {
                        self.tap(p, ui, r, 9.0, Act::Crumb(i), false);
                    }
                    x += r.w;
                }
            }
        }
        self.draw_side(p, ui, rect(w - PAD - side, TOP + 44.0, side, h - TOP - 44.0 - PAD));
    }
    /// O que está escolhido: as versões de um arquivo, ou a pasta, e o que fazer.
    fn draw_side(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        ui.card(p, c);
        let Some(s) = &self.shelf else { return };
        let x = c.inset(14.0, 0.0);
        let row = self.sel.and_then(|i| self.rows.get(i)).cloned();
        let mut versions: Vec<(shelf::Copy, String)> = vec![];
        let (icon, name, sub, home, size) = match &row {
            Some(Row::File { key, .. }) => {
                let e = &s.files[key];
                versions = e.all().into_iter().map(|c| (c, c.from.map_or(tr!("A mais nova").to_string(), |r| tr!("Valeu até: {}", when(s.rounds[r].t))))).collect();
                let n = versions.len();
                ('\u{E8A5}', e.name(), if n == 1 { tr!("1 versão").into() } else { tr!("{} versões", n) }, s.home(e.rel.parent().unwrap_or(&e.rel)), 0)
            }
            Some(Row::Dir { rel, count: n, bytes }) => ('\u{E8B7}', rel.file_name().unwrap_or_default().to_string_lossy().into_owned(), format!("{}, {}", many(*n), files::size(*bytes)), s.home(rel), *n),
            None if self.list != List::Folder => {
                p.text(tr!("Escolha um item da lista"), c, style(13.0, 450, pal.faint, Align::Center));
                return;
            }
            None => {
                let (n, b) = self.rows.iter().fold((0, 0), |a, r| match r {
                    Row::Dir { count, bytes, .. } => (a.0 + count, a.1 + bytes),
                    Row::File { copy, .. } => (a.0 + 1, a.1 + copy.meta.size),
                });
                let name = self.dir_at.file_name().map_or(tr!("Tudo").to_string(), |n| n.to_string_lossy().into_owned());
                ('\u{E8B7}', name, format!("{}, {}", many(n), files::size(b)), s.home(&self.dir_at), n)
            }
        };
        let home = home.map(|h| self.shown(&h));
        p.icon(icon, rect(x.x, c.y + 14.0, 24.0, 38.0), 20.0, pal.accent);
        let t = rect(x.x + 34.0, c.y, x.w - 34.0, 0.0);
        let shown = middle(p, &name, t.w, 14.0, 650);
        p.text(&shown, rect(t.x, c.y + 13.0, t.w, 20.0), style(14.0, 650, pal.text, Align::Left));
        p.text(&sub, rect(t.x, c.y + 33.0, t.w, 17.0), style(12.0, 450, pal.dim, Align::Left));
        let mut y = c.y + 60.0;
        if let Some(h) = &home {
            p.text(tr!("Veio de"), rect(x.x, y, x.w, 16.0), style(11.5, 500, pal.faint, Align::Left));
            let h = middle(p, h, x.w, 12.0, 450);
            p.text(&h, rect(x.x, y + 15.0, x.w, 17.0), style(12.0, 450, pal.dim, Align::Left));
            y += 42.0;
        }
        let file = !versions.is_empty();
        let foot = c.bottom() - if file { 142.0 } else { 98.0 };
        if file {
            // Cabem quantas a altura deixar; a escolhida fica sempre à vista.
            let fit = (((foot - y - 6.0) / 42.0) as usize).max(1);
            let from = (self.ver + 1).saturating_sub(fit).min(versions.len().saturating_sub(fit));
            for (i, (v, said)) in versions.iter().enumerate().skip(from).take(fit) {
                let q = rect(x.x - 6.0, y, x.w + 12.0, 40.0);
                let on = i == self.ver;
                if on {
                    p.fill(q, 10.0, pal.accent.alpha(0.18));
                }
                let z = files::size(v.meta.size);
                let zw = p.measure(&z, 12.0, 550) + 4.0;
                p.text(&files::when(v.meta.time), rect(q.x + 10.0, q.y + 3.0, q.w - zw - 26.0, 18.0), style(12.5, if on { 650 } else { 550 }, pal.text, Align::Left));
                p.text(said, rect(q.x + 10.0, q.y + 20.0, q.w - 20.0, 16.0), style(11.0, 450, pal.dim, Align::Left));
                p.text(&z, rect(q.right() - zw - 10.0, q.y + 3.0, zw, 18.0), style(12.0, 550, pal.text, Align::Right));
                self.tap(p, ui, q, 10.0, Act::Version(i), false);
                y += 42.0;
            }
        }
        if !file && size == 0 {
            return;
        }
        let mut b = rect(x.x, foot + 6.0, x.w, 38.0);
        if home.is_some() || self.dir_at.as_os_str().is_empty() {
            self.button(p, ui, b, if file { tr!("Restaurar") } else { if self.dir_at.as_os_str().is_empty() && self.sel.is_none() { tr!("Restaurar tudo") } else { tr!("Restaurar a pasta") } }, Tone::Accent, Act::Put, false);
        }
        b = b.offset(0.0, 44.0);
        self.button(p, ui, b, tr!("Restaurar em outra pasta…"), Tone::Plain, Act::PutIn, false);
        if file {
            self.button(p, ui, b.offset(0.0, 44.0), tr!("Prévia"), Tone::Plain, Act::Peek, false);
        }
    }
    fn draw_rows(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0 - 9.0;
        for i in 0..self.rows.len() {
            let q = rect(0.0, i as f32 * ROW, w, ROW - 2.0);
            if !p.sees(q) {
                continue;
            }
            let Some(s) = &self.shelf else { return };
            let (icon, name, sub, size) = match &self.rows[i] {
                Row::Dir { rel, count, bytes } => ('\u{E8B7}', rel.file_name().unwrap_or_default().to_string_lossy().into_owned(), many(*count), files::size(*bytes)),
                Row::File { key, copy } => {
                    let e = &s.files[key];
                    let time = files::when(copy.meta.time);
                    let up = || e.rel.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    let sub = match (self.list == List::Found, copy.from) {
                        (true, Some(_)) => format!("{} · {}", tr!("Apagado"), up()),
                        (true, None) => up(),
                        _ => time,
                    };
                    ('\u{E8A5}', e.name(), sub, files::size(copy.meta.size))
                }
            };
            if self.sel == Some(i) {
                p.fill(q, 12.0, pal.accent.alpha(0.18));
            }
            p.icon(icon, rect(q.x + 8.0, q.y, 26.0, q.h), 16.0, if icon == '\u{E8B7}' { pal.accent } else { pal.dim });
            let zw = p.measure(&size, 12.5, 550) + 4.0;
            let t = rect(q.x + 44.0, q.y, q.w - 44.0 - zw - 22.0, 0.0);
            let name = middle(p, &name, t.w, 13.0, 550);
            p.text(&name, rect(t.x, q.y + 5.0, t.w, 18.0), style(13.0, 550, pal.text, Align::Left));
            p.text(&sub, rect(t.x, q.y + 23.0, t.w, 16.0), style(11.5, 450, pal.dim, Align::Left));
            p.text(&size, rect(q.right() - zw - 12.0, q.y, zw, q.h), style(12.5, 550, pal.dim, Align::Right));
            ui.round(q, 12.0, Act::Line(i));
        }
    }
    fn draw_dates(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0 - 9.0;
        for (n, i) in self.dates().into_iter().enumerate() {
            let q = rect(0.0, n as f32 * ROW, w, ROW - 2.0);
            let Some(r) = self.shelf.as_ref().and_then(|s| s.rounds.get(i)).cloned() else { return };
            if p.sees(q) {
                if self.at == i {
                    p.fill(q, 12.0, pal.accent.alpha(0.18));
                }
                p.icon('\u{E787}', rect(q.x + 8.0, q.y, 26.0, q.h), 14.0, pal.dim);
                p.text(&when(r.t), rect(q.x + 44.0, q.y + 5.0, q.w - 56.0, 18.0), style(13.0, 550, pal.text, Align::Left));
                p.text(&r.sum.map(|s| told(&s)).unwrap_or_default(), rect(q.x + 44.0, q.y + 23.0, q.w - 56.0, 16.0), style(11.5, 450, pal.dim, Align::Left));
            }
            self.tap(p, ui, q, 12.0, Act::Date(i), true);
        }
    }

    /// Onde fica cada exclusão, e a altura de todas. A largura é estimada pelo número de letras.
    fn chips(&self, w: f32) -> (Vec<Rect>, f32) {
        let (mut x, mut y, mut v) = (0.0, 0.0, vec![]);
        for s in &self.set.skip {
            let cw = (s.chars().count() as f32 * 7.6 + 50.0).min(w);
            if x > 0.0 && x + cw > w {
                (x, y) = (0.0, y + 38.0);
            }
            v.push(rect(x, y, cw, 32.0));
            x += cw + 8.0;
        }
        (v, y + 38.0)
    }
    fn draw_set(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0 - PAD;
        let line = |p: &Painter, c: Rect, y: f32, s: &str, sub: &str, room: f32| {
            p.text(s, rect(c.x + 18.0, y, c.w - 36.0 - room, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(sub, rect(c.x + 18.0, y + 20.0, c.w - 36.0 - room, 18.0), style(12.0, 450, pal.dim, Align::Left));
        };
        // Quando
        let c = rect(0.0, 0.0, w, 158.0);
        ui.card(p, c);
        line(p, c, 12.0, tr!("Quando copiar"), match self.set.auto {
            Auto::Never => tr!("Só quando você apertar Copiar agora"),
            Auto::Plug => tr!("Assim que o disco escolhido aparecer"),
            Auto::Hour => tr!("A cada hora, se o disco estiver ligado"),
            Auto::Day => tr!("Uma vez por dia, quando o disco estiver ligado"),
        }, 0.0);
        let all = [(tr!("Só quando eu mandar"), Act::Auto(Auto::Never)), (tr!("Ao ligar o disco"), Act::Auto(Auto::Plug)), (tr!("De hora em hora"), Act::Auto(Auto::Hour)), (tr!("Uma vez por dia"), Act::Auto(Auto::Day))];
        let on = [Auto::Never, Auto::Plug, Auto::Hour, Auto::Day].iter().position(|a| *a == self.set.auto).unwrap_or(0);
        self.choice(p, ui, rect(18.0, 56.0, (w - 36.0).min(660.0), 36.0), &all, on, true);
        line(p, c, 106.0, tr!("Abrir com o Windows"), tr!("Escondido, perto do relógio. Sem isso, só copia com o programa aberto."), 70.0);
        ui.switch(p, w - 62.0, 113.0, boot::on(Self::ABOUT.folder), Act::Boot);
        self.ring(p, ui, rect(w - 65.0, 110.0, 50.0, 30.0), 15.0, Act::Boot, true);
        // Versões
        let c = rect(0.0, 168.0, w, 158.0);
        ui.card(p, c);
        line(p, c, 180.0, tr!("Guardar as versões antigas por"), tr!("Vale para arquivos trocados ou apagados. A cópia mais nova nunca sai."), 0.0);
        let all = [(tr!("30 dias"), Act::Keep(0)), (tr!("90 dias"), Act::Keep(1)), (tr!("1 ano"), Act::Keep(2)), (tr!("Sempre"), Act::Keep(3))];
        self.choice(p, ui, rect(18.0, 224.0, (w - 36.0).min(660.0), 36.0), &all, KEEP.iter().position(|k| *k == self.set.keep).unwrap_or(4), true);
        line(p, c, 274.0, tr!("Conferir cada cópia"), tr!("Lê de volta o que gravou e compara. Demora mais ou menos o dobro."), 70.0);
        ui.switch(p, w - 62.0, 281.0, self.set.check, Act::Check);
        self.ring(p, ui, rect(w - 65.0, 278.0, 50.0, 30.0), 15.0, Act::Check, true);
        // Exclusões
        let (v, tall) = self.chips(w - 36.0);
        let c = rect(0.0, 336.0, w, 112.0 + tall);
        ui.card(p, c);
        line(p, c, 348.0, tr!("Deixar de fora"), tr!("Nomes de arquivos ou pastas. Um * vale por qualquer trecho, como em *.tmp."), 0.0);
        for (i, r) in v.iter().enumerate() {
            let r = r.offset(18.0, 394.0);
            p.fill(r, 10.0, pal.track);
            let s = self.set.skip[i].clone();
            p.text(&s, rect(r.x + 12.0, r.y, r.w - 40.0, r.h), style(12.5, 500, pal.text, Align::Left));
            self.icon(p, ui, rect(r.right() - 29.0, r.y + 2.0, 28.0, 28.0), '\u{E711}', tr!("Voltar a guardar"), Act::SkipOut(i), true);
        }
        let y = 394.0 + tall;
        let same = self.set.skip.iter().map(|s| s.as_str()).eq(SKIP);
        let bw = p.measure(tr!("Voltar ao padrão"), 13.0, 600) + 34.0;
        let aw = p.measure(tr!("Acrescentar"), 13.0, 600) + 34.0;
        let fw = (w - 36.0 - aw - 8.0 - if same { 0.0 } else { bw + 8.0 }).min(320.0);
        self.input(p, ui, rect(18.0, y, fw, 36.0), '\0', tr!("Nome ou *.tipo"), SKIPS, true);
        self.button(p, ui, rect(26.0 + fw, y, aw, 36.0), tr!("Acrescentar"), Tone::Plain, Act::SkipAdd, true);
        if !same {
            self.button(p, ui, rect(w - 18.0 - bw, y, bw, 36.0), tr!("Voltar ao padrão"), Tone::Plain, Act::SkipReset, true);
        }
    }
}
