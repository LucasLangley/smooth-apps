//! Duas pastas lado a lado. Só um lado está ativo de cada vez: é o que o resto do programa
//! enxerga. O outro fica guardado aqui, e clicar nele troca os dois de lugar.
use smooth_base::tr;
use super::*;

/// O lado que não está ativo.
pub(super) struct Pair {
    pub path: PathBuf,
    pub all: Vec<Entry>,
    pub failed: Option<String>,
    pub zip: Option<PathBuf>,
    pub back: Vec<Spot>,
    pub forward: Vec<Spot>,
    pub page: Option<Page>,
    pub watch: u32,
}
/// O que muda com o lado: o cartão, o cabeçalho e onde as pastas aparecem.
pub(super) struct Side {
    pub card: Halo,
    pub head: Layer,
    pub stage: ContainerVisual,
    pub clip: RectangleClip,
    pub thumb: Halo,
}
impl Chrome {
    /// O lado de trás passa para a frente.
    fn turn(&mut self) {
        let b = &mut self.other;
        std::mem::swap(&mut self.card, &mut b.card);
        std::mem::swap(&mut self.head, &mut b.head);
        std::mem::swap(&mut self.stage, &mut b.stage);
        std::mem::swap(&mut self.clip, &mut b.clip);
        std::mem::swap(&mut self.thumb, &mut b.thumb);
    }
}

#[cfg(test)]
impl App {
    pub fn sides(&self) -> (PathBuf, Option<PathBuf>) {
        (self.path.clone(), self.pair.as_ref().map(|o| o.path.clone()))
    }
    pub fn lado(&mut self, p: PathBuf) -> Result<()> {
        self.beside(p)
    }
    /// Um ponto vazio do outro lado, em pixels da janela.
    pub fn far_spot(&self) -> (i32, i32) {
        let s = self.far_stage().unwrap();
        (((s.right() - 12.0) * self.k) as i32, ((s.bottom() - 12.0) * self.k) as i32)
    }
}
impl App {
    /// O retângulo de um lado, em volta de tudo dele.
    pub(super) fn half(&self, other: bool) -> Rect {
        let t = if self.tabs.len() > 1 { TABS } else { 0.0 };
        let all = rect(SIDE, BAR + t, self.size.0 - SIDE - PAD, self.size.1 - BAR - t - PAD);
        if self.pair.is_none() {
            return all;
        }
        let w = (all.w - PAD) / 2.0;
        rect(if self.right != other { all.x + w + PAD } else { all.x }, all.y, w, all.h)
    }
    pub(super) fn far_stage(&self) -> Option<Rect> {
        self.pair.as_ref()?;
        let c = self.half(true);
        Some(rect(c.x, c.y + HEAD, c.w, c.h - HEAD))
    }
    /// Abre `p` do outro lado, que passa a existir se não havia.
    pub(super) fn beside(&mut self, p: PathBuf) -> Result<()> {
        if self.pick.is_some() {
            return Ok(());
        }
        if self.pair.is_some() {
            self.cross()?;
            return self.act(Act::Go(p));
        }
        if self.path.as_os_str().is_empty() || self.trip.is_some() {
            return Ok(());
        }
        self.settle()?;
        // O lado de agora vira o de trás, e o novo nasce vazio à direita, já ativo.
        self.pair = Some(Pair {
            path: std::mem::take(&mut self.path),
            all: std::mem::take(&mut self.all),
            failed: self.failed.take(),
            zip: self.zip.take(),
            back: std::mem::take(&mut self.back),
            forward: std::mem::take(&mut self.forward),
            page: self.page.take(),
            watch: std::mem::take(&mut self.watch),
        });
        self.right = true;
        self.ch.turn();
        self.go(p, How::Aside, Trail::Tab, None);
        self.layout(self.theme.motion.follow())
    }
    /// Volta a um lado só: fica o ativo.
    pub(super) fn alone(&mut self) -> Result<()> {
        let Some(p) = self.pair.take() else { return Ok(()) };
        ops::unwatch(p.watch);
        self.right = false;
        let b = &self.ch.other;
        b.stage.Children()?.RemoveAll()?;
        b.stage.SetIsVisible(false)?;
        b.head.visual.SetIsVisible(false)?;
        b.card.hide(Duration::ZERO)?;
        b.thumb.hide(Duration::ZERO)?;
        self.layout(self.theme.motion.follow())
    }
    /// Termina o que só faz sentido no lado ativo: um nome, uma busca, uma página que ainda sai.
    fn settle(&mut self) -> Result<()> {
        self.commit()?;
        self.unmenu()?;
        self.blur();
        if !self.query.is_empty() {
            self.type_in(Field::default())?;
        }
        let stage = self.ch.stage.Children()?;
        for (p, _) in self.leaving.drain(..) {
            stage.Remove(&p.root)?;
        }
        self.hold = None;
        if let Some(p) = &self.page {
            p.over(None, &self.theme.motion, Instant::now())?;
            p.band.hide(Duration::ZERO)?;
        }
        Ok(())
    }
    /// O outro lado passa a ser o ativo.
    pub(super) fn cross(&mut self) -> Result<()> {
        // Um lado que ainda não abriu nada não pode ir para trás.
        if self.pair.is_none() || self.path.as_os_str().is_empty() {
            return Ok(());
        }
        self.settle()?;
        if self.trip.take().is_some() {
            self.gen.fetch_add(1, Ordering::SeqCst);
        }
        let Some(o) = &mut self.pair else { return Ok(()) };
        std::mem::swap(&mut self.path, &mut o.path);
        std::mem::swap(&mut self.all, &mut o.all);
        std::mem::swap(&mut self.failed, &mut o.failed);
        std::mem::swap(&mut self.zip, &mut o.zip);
        std::mem::swap(&mut self.back, &mut o.back);
        std::mem::swap(&mut self.forward, &mut o.forward);
        std::mem::swap(&mut self.page, &mut o.page);
        std::mem::swap(&mut self.watch, &mut o.watch);
        self.right = !self.right;
        self.ch.turn();
        self.tabs[self.tab].spot = self.spot();
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(self.title(&self.path))) };
        self.bind()?;
        self.fill()?;
        self.chrome(self.theme.motion.follow())
    }
    /// Se o ponto é do outro lado, passa para lá. Diz se ainda há o que fazer com o clique: no
    /// cabeçalho ele só troca de lado, porque os botões ainda não estavam à vista.
    pub(super) fn cross_at(&mut self, x: f32, y: f32) -> Result<bool> {
        if self.pair.is_none() || !self.half(true).contains(x, y) {
            return Ok(true);
        }
        let deep = self.far_stage().is_some_and(|s| s.contains(x, y));
        self.cross()?;
        Ok(deep)
    }
    /// Uma leitura nova da pasta do outro lado.
    pub(super) fn far_again(&mut self, p: &Path, v: &[Entry]) -> Result<()> {
        if self.pair.as_ref().is_none_or(|o| o.path != p) {
            return Ok(());
        }
        let mut v = v.to_vec();
        files::sort(&mut v, self.sort.0, self.sort.1);
        let (s, list) = (self.far_stage().unwrap_or_default(), self.list);
        let Some(o) = self.pair.as_mut().filter(|o| o.all != v) else { return Ok(()) };
        o.failed = None;
        o.all = v.clone();
        if let Some(p) = &mut o.page {
            p.message = v.is_empty().then(|| ('\u{E8B7}', tr!("Esta pasta está vazia").into()));
            p.set(Some(v), list, (s.w, s.h))?;
        }
        self.bind()?;
        self.fill()?;
        self.chrome(None)
    }
    /// A ordem mudou.
    pub(super) fn far_sort(&mut self) -> Result<()> {
        let (s, list) = (self.far_stage().unwrap_or_default(), self.list);
        let Some(o) = &mut self.pair else { return Ok(()) };
        files::sort(&mut o.all, self.sort.0, self.sort.1);
        if let Some(p) = &mut o.page {
            p.set(Some(o.all.clone()), list, (s.w, s.h))?;
        }
        self.bind()?;
        self.fill()
    }
    /// Põe o outro lado no lugar.
    pub(super) fn far_layout(&mut self, on: Option<Spring>) -> Result<()> {
        let (k, list) = (self.k, self.list);
        let Some(s) = self.far_stage() else { return Ok(()) };
        let c = self.half(true);
        let b = &self.ch.other;
        b.card.go(c.scale(k), on, Duration::ZERO)?;
        slide(&b.head.visual, (c.x * k).round(), (c.y * k).round(), on)?;
        slide(&b.stage, (s.x * k).round(), (s.y * k).round(), on)?;
        b.stage.SetSize(Vector2 { X: s.w * k, Y: s.h * k })?;
        b.stage.SetIsVisible(true)?;
        b.head.visual.SetIsVisible(true)?;
        b.clip.SetRight(s.w * k)?;
        b.clip.SetBottom(s.h * k - 1.0)?;
        let q = Vector2 { X: 16.0 * k, Y: 16.0 * k };
        b.clip.SetBottomLeftRadius(q)?;
        b.clip.SetBottomRightRadius(q)?;
        if let Some(p) = self.pair.as_mut().and_then(|o| o.page.as_mut()) {
            p.set(None, list, (s.w, s.h))?;
        }
        Ok(())
    }
    /// O cabeçalho do outro lado: só o nome e a conta.
    pub(super) fn far_head(&mut self) -> Result<()> {
        self.ch.stage.SetOpacity(1.0)?;
        let Some(o) = &self.pair else { return Ok(()) };
        let (title, n, w) = (self.title(&o.path), o.page.as_ref().map_or(0, |p| p.items.len()), self.half(true).w);
        let (pal, k) = (self.theme.pal, self.k);
        // O lado que não está em uso fica um pouco apagado.
        self.ch.other.stage.SetOpacity(0.66)?;
        self.ch.other.head.paint(w, HEAD, k, |p| {
            p.text(&title, rect(20.0, 9.0, w - 40.0, 26.0), style(18.0, 650, pal.dim, Align::Left));
            p.text(&if n == 1 { tr!("1 item").into() } else { tr!("{} itens", n) }, rect(20.0, 33.0, w - 40.0, 18.0), style(12.0, 400, pal.faint, Align::Left));
        })
    }
    /// Arrastando: em que pasta do outro lado cairia, e sobre qual item.
    pub(super) fn far_drop(&self, x: f32, y: f32) -> Option<(PathBuf, Option<usize>)> {
        let (s, o) = (self.far_stage()?, self.pair.as_ref()?);
        if !self.half(true).contains(x, y) || o.failed.is_some() {
            return None;
        }
        let p = o.page.as_ref()?;
        let i = p.at(x - s.x, y - s.y, Instant::now()).filter(|i| s.contains(x, y) && p.items.get(*i).is_some_and(|e| e.dir));
        Some((i.map_or_else(|| o.path.clone(), |i| p.items[i].path.clone()), i))
    }
    /// A pasta do outro lado, se dá para mandar coisas para lá.
    pub(super) fn far_path(&self) -> Option<PathBuf> {
        self.pair.as_ref().filter(|o| o.failed.is_none() && o.zip.is_none() && o.path != self.path).map(|o| o.path.clone())
    }
    pub(super) fn far_scroll(&mut self, x: f32, y: f32, by: f32) -> Result<bool> {
        if self.far_stage().is_none_or(|s| !s.contains(x, y)) {
            return Ok(false);
        }
        if let Some(p) = self.pair.as_mut().and_then(|o| o.page.as_mut()) {
            p.scroll_to(p.target() + by, self.theme.motion.sink(), Instant::now())?;
        }
        self.fill()?;
        self.later(CLEAN, 450);
        self.point()?;
        Ok(true)
    }
}
