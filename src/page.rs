//! O conteúdo de uma pasta: uma grade ou uma lista que rola. Só é pintado o que está perto da
//! vista, em faixas; rolar é só o compositor mudando a posição delas.
use crate::art::{self, Key};
use crate::field::{text_field, Field};
pub use smooth_base::style;
use crate::files::{self, Entry, Place};
use crate::halo::Halo;
use smooth_compose::glass::{fade, go, put, scale};
use smooth_compose::parts::{glide, soft_edges, Caret};
use smooth_compose::{Align, Bitmap, Gfx, Layer, Painter};
use smooth_motion::{Animated, Motion, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub struct Art {
    pub image: Option<Rc<Bitmap>>,
    pub thumb: bool,
    pub used: u64,
    /// Quando pedir de novo uma miniatura que ainda não estava pronta.
    pub again: Option<Instant>,
    pub tries: u8,
}

/// O que é preciso saber para pintar.
pub struct Look<'a> {
    pub pal: &'a Palette,
    pub art: &'a HashMap<Key, Art>,
    pub places: &'a [Place],
    /// Durante uma busca, a pasta em que se procura.
    pub root: Option<&'a Path>,
    /// Recortados, à espera de serem colados: aparecem apagados.
    pub cut: &'a HashSet<PathBuf>,
}

/// Medidas, sem escala.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub list: bool,
    pub cols: usize,
    n: usize,
    w: f32,
    h: f32,
    gap: f32,
    side: f32,
    top: f32,
    /// Linhas em cada faixa pintada.
    per: usize,
}
impl Grid {
    pub fn new(list: bool, width: f32, n: usize) -> Grid {
        if list {
            return Grid { list, cols: 1, n, w: (width - 28.0).max(50.0), h: 44.0, gap: 2.0, side: 12.0, top: 4.0, per: 8 };
        }
        let (gap, side) = (8.0, 14.0);
        let room = width - side * 2.0 - 6.0;
        let cols = ((room + gap) / (116.0 + gap)).floor().max(1.0);
        Grid { list, cols: cols as usize, n, w: (room - gap * (cols - 1.0)) / cols, h: 148.0, gap, side, top: 4.0, per: 2 }
    }
    fn rows(&self) -> usize {
        self.n.div_ceil(self.cols)
    }
    pub fn total(&self) -> f32 {
        self.top + self.rows() as f32 * (self.h + self.gap) + 14.0
    }
    pub fn cell(&self, i: usize) -> Rect {
        let (c, r) = (i % self.cols, i / self.cols);
        rect(self.side + c as f32 * (self.w + self.gap), self.top + r as f32 * (self.h + self.gap), self.w, self.h)
    }
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let r = ((y - self.top) / (self.h + self.gap)).floor();
        let c = ((x - self.side) / (self.w + self.gap)).floor();
        if r < 0.0 || c < 0.0 || c as usize >= self.cols {
            return None;
        }
        let i = r as usize * self.cols + c as usize;
        // Numa lista não há vão entre as linhas onde o clique se perca.
        let c = self.cell(i);
        (i < self.n && x < c.right() && (self.list || c.contains(x, y))).then_some(i)
    }
    /// Os itens que um retângulo toca.
    pub fn touching(&self, b: Rect) -> BTreeSet<usize> {
        let step = self.h + self.gap;
        let row = |y: f32| ((y - self.top) / step).max(0.0);
        let (from, to) = (row(b.y).floor() as usize, row(b.bottom()).ceil() as usize);
        // Na grade, encostar só na folga em volta do item não conta.
        let slack = if self.list { 0.0 } else { 12.0 };
        let hit = |i: &usize| {
            let c = self.cell(*i).inset(slack, slack * 0.7);
            c.x < b.right() && b.x < c.right() && c.y < b.bottom() && b.y < c.bottom()
        };
        (from * self.cols..(to * self.cols).min(self.n)).filter(hit).collect()
    }
    fn strip_h(&self) -> f32 {
        self.per as f32 * (self.h + self.gap)
    }
    fn strips(&self) -> usize {
        self.rows().div_ceil(self.per)
    }
    pub fn strip_of(&self, i: usize) -> usize {
        i / self.cols / self.per
    }
    fn items(&self, strip: usize) -> std::ops::Range<usize> {
        let n = self.per * self.cols;
        (strip * n).min(self.n)..((strip + 1) * n).min(self.n)
    }
}

struct Strip {
    layer: Layer,
    dirty: bool,
}

/// Um nome sendo trocado ali mesmo.
struct Edit {
    i: usize,
    field: Field,
    /// Onde o texto começa dentro da caixa, já com o deslizamento.
    from: f32,
}

pub struct Page {
    pub root: ContainerVisual,
    pub scroller: ContainerVisual,
    /// As faixas pintadas ficam aqui, sobre os destaques e sob o campo do nome.
    sheet: ContainerVisual,
    pub hover: Halo,
    pub sel: Halo,
    drop: Halo,
    pub band: Halo,
    pen: Layer,
    caret: Caret,
    edit: Option<Edit>,
    pub items: Vec<Entry>,
    /// Todos os escolhidos.
    pub picked: BTreeSet<usize>,
    /// O último deles, que o teclado move.
    pub chosen: Option<usize>,
    /// De onde Shift conta.
    pub anchor: Option<usize>,
    pal: Palette,
    pub grid: Grid,
    scroll: Animated,
    strips: HashMap<usize, Strip>,
    note: Layer,
    pub message: Option<(char, String)>,
    gfx: Rc<Gfx>,
    k: f32,
    view: (f32, f32),
}

impl Page {
    pub fn new(gfx: &Rc<Gfx>, pal: &Palette, k: f32, view: (f32, f32), list: bool, items: Vec<Entry>) -> Result<Page> {
        let c = &gfx.compositor;
        let (root, scroller) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let hover = Halo::new(gfx, 12.0 * k, pal.glow, Color::WHITE.alpha(0.0))?;
        let sel = Halo::new(gfx, 12.0 * k, pal.accent.alpha(if pal.dark { 0.20 } else { 0.16 }), pal.accent.alpha(0.55))?;
        let drop = Halo::new(gfx, 12.0 * k, pal.accent.alpha(0.30), pal.accent)?;
        let band = Halo::new(gfx, 6.0 * k, pal.accent.alpha(0.14), pal.accent.alpha(0.70))?;
        let (note, pen, sheet) = (gfx.layer()?, gfx.layer()?, c.CreateContainerVisual()?);
        let caret = Caret::new(gfx, pal.accent)?;
        pen.visual.Children()?.InsertAtTop(&caret.visual)?;
        pen.visual.SetIsVisible(false)?;
        let kids = scroller.Children()?;
        for v in [&hover.visual, &sel.visual, &drop.visual] {
            kids.InsertAtTop(v)?;
        }
        kids.InsertAtTop(&sheet)?;
        kids.InsertAtTop(&pen.visual)?;
        kids.InsertAtTop(&band.visual)?;
        root.Children()?.InsertAtTop(&scroller)?;
        root.Children()?.InsertAtTop(&note.visual)?;
        let grid = Grid::new(list, view.0, items.len());
        let p = Page { root, scroller, sheet, hover, sel, drop, band, pen, caret, edit: None, items, picked: BTreeSet::new(), chosen: None, anchor: None, pal: *pal, grid, scroll: Animated::new(0.0), strips: HashMap::new(), note, message: None, gfx: gfx.clone(), k, view };
        p.root.SetSize(Vector2 { X: view.0 * k, Y: view.1 * k })?;
        Ok(p)
    }

    pub fn max(&self) -> f32 {
        (self.grid.total() - self.view.1).max(0.0)
    }
    pub fn target(&self) -> f32 {
        self.scroll.target()
    }
    pub fn offset(&self, now: Instant) -> f32 {
        self.scroll.value(now)
    }
    /// Rola até `y`, sem escala.
    pub fn scroll_to(&mut self, y: f32, on: Option<Spring>, now: Instant) -> Result<()> {
        let k = self.k;
        let y = (y.clamp(0.0, self.max()) * k).round() / k;
        let (from, far) = (self.scroll.value(now), self.view.1 * 1.5);
        if on.is_some() && (from - y).abs() > far * 2.0 {
            // Longe demais para pintar o caminho todo: começa já perto.
            let near = y + (from - y).signum() * far;
            self.scroll.set(near);
            put(&self.scroller, h!("Offset.Y"), -near * k)?;
            self.scroll.go(now, y, on);
            return go(&self.scroller, h!("Offset.Y"), Some(-near * k), -y * k, on, Duration::ZERO);
        }
        if y == self.scroll.target() {
            return Ok(());
        }
        self.scroll.go(now, y, on);
        go(&self.scroller, h!("Offset.Y"), None, -y * k, on, Duration::ZERO)
    }
    /// Rola o mínimo para o item aparecer inteiro.
    pub fn reveal(&mut self, i: usize, on: Option<Spring>, now: Instant) -> Result<()> {
        let (r, t) = (self.grid.cell(i), self.scroll.target());
        let y = if r.y - 10.0 < t {
            r.y - 10.0
        } else if r.bottom() + 18.0 > t + self.view.1 {
            r.bottom() + 18.0 - self.view.1
        } else {
            t
        };
        self.scroll_to(y, on, now)
    }
    /// O item num ponto da vista.
    pub fn at(&self, x: f32, y: f32, now: Instant) -> Option<usize> {
        if x < 0.0 || y < 0.0 || x >= self.view.0 || y >= self.view.1 {
            return None;
        }
        self.grid.at(x, y + self.offset(now))
    }
    pub fn point_at(&self, i: Option<usize>, now: Instant) -> bool {
        // O destaque do ponteiro não fica sobre o do escolhido.
        i.is_some_and(|i| !self.picked.contains(&i)) && self.offset(now) >= 0.0
    }
    pub fn over(&self, i: Option<usize>, m: &Motion, now: Instant) -> Result<()> {
        match i.filter(|_| self.point_at(i, now)) {
            Some(i) => self.hover.go(self.grid.cell(i).scale(self.k), m.follow(), m.content_in()),
            None => self.hover.hide(m.content_in()),
        }
    }
    /// Só este, ou nenhum.
    pub fn choose(&mut self, i: Option<usize>, m: &Motion) -> Result<()> {
        self.anchor = i;
        self.pick(i.into_iter().collect(), i, m)
    }
    /// O destaque que desliza é o do último; os outros são pintados com o item.
    fn painted(&self) -> BTreeSet<usize> {
        self.picked.iter().copied().filter(|i| Some(*i) != self.chosen).collect()
    }
    fn soil(&mut self, i: usize) {
        if let Some(s) = self.strips.get_mut(&self.grid.strip_of(i)) {
            s.dirty = true;
        }
    }
    /// Depois é preciso pintar, para os destaques que não deslizam.
    pub fn pick(&mut self, set: BTreeSet<usize>, lead: Option<usize>, m: &Motion) -> Result<()> {
        let old = self.painted();
        let n = self.items.len();
        self.picked = set.into_iter().filter(|i| *i < n).collect();
        self.chosen = lead.filter(|i| self.picked.contains(i)).or_else(|| self.picked.last().copied());
        let new = self.painted();
        old.symmetric_difference(&new).for_each(|i| self.soil(*i));
        // Com vários, deslizar passaria por cima dos que já estão marcados.
        let on = m.follow().filter(|_| self.picked.len() < 2);
        match self.chosen {
            Some(i) => {
                self.hover.hide(Duration::ZERO)?;
                self.sel.go(self.grid.cell(i).scale(self.k), on, m.content_in())
            }
            None => self.sel.hide(m.content_in()),
        }
    }
    /// Outro conteúdo ou outro tamanho no mesmo lugar.
    pub fn set(&mut self, items: Option<Vec<Entry>>, list: bool, view: (f32, f32)) -> Result<()> {
        if let Some(v) = items {
            let path = |i: usize| self.items.get(i).map(|e| e.path.clone());
            let picked: HashSet<PathBuf> = self.picked.iter().filter_map(|i| path(*i)).collect();
            let [chosen, anchor, edit] = [self.chosen, self.anchor, self.edit.as_ref().map(|e| e.i)].map(|i| i.and_then(path));
            let find = |p: Option<PathBuf>| p.and_then(|p| v.iter().position(|e| e.path == p));
            (self.chosen, self.anchor) = (find(chosen), find(anchor));
            match (find(edit), &mut self.edit) {
                (Some(i), Some(e)) => e.i = i,
                // O arquivo sumiu enquanto se escrevia.
                _ => self.edit = None,
            }
            self.picked = v.iter().enumerate().filter(|(_, e)| picked.contains(&e.path)).map(|(i, _)| i).collect();
            self.chosen = self.chosen.or_else(|| self.picked.last().copied());
            self.items = v;
        }
        self.view = view;
        self.root.SetSize(Vector2 { X: view.0 * self.k, Y: view.1 * self.k })?;
        self.grid = Grid::new(list, view.0, self.items.len());
        for (_, s) in self.strips.drain() {
            self.sheet.Children()?.Remove(&s.layer.visual)?;
        }
        self.drop.hide(Duration::ZERO)?;
        self.hover.hide(Duration::ZERO)?;
        match self.chosen {
            Some(i) => self.sel.go(self.grid.cell(i).scale(self.k), None, Duration::ZERO)?,
            None => self.sel.hide(Duration::ZERO)?,
        }
        let t = self.scroll.target();
        if t > self.max() {
            self.scroll_to(self.max(), None, Instant::now())?;
        }
        self.write()
    }

    // ---- trocar o nome -------------------------------------------------------------------------

    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }
    pub fn field(&mut self) -> Option<&mut Field> {
        self.edit.as_mut().map(|e| &mut e.field)
    }
    pub fn rename(&mut self, i: usize) -> Result<()> {
        let Some(e) = self.items.get(i) else { return Ok(()) };
        let mut field = Field::new(&e.name);
        // A extensão fica de fora, para não ser trocada sem querer.
        let n = e.name.chars().count();
        let stem = if e.dir { n } else { e.name.rfind('.').filter(|b| *b > 0).map_or(n, |b| e.name[..b].chars().count()) };
        field.mark(0, stem);
        self.edit = Some(Edit { i, field, from: 0.0 });
        self.soil(i);
        self.write()
    }
    /// Fecha o campo e devolve qual item era e o que ficou escrito.
    pub fn close(&mut self) -> Result<Option<(usize, String)>> {
        let e = self.edit.take();
        if let Some(e) = &e {
            self.soil(e.i);
        }
        self.write()?;
        Ok(e.map(|e| (e.i, e.field.string())))
    }
    /// A caixa do nome, no conteúdo que rola.
    fn slot(&self) -> Option<Rect> {
        let r = self.grid.cell(self.edit.as_ref()?.i);
        if self.grid.list {
            return Some(rect(r.x + 44.0, r.cy() - 15.0, (r.w * 0.5).clamp(180.0, 440.0), 30.0));
        }
        let w = r.w.max(210.0).min(self.view.0 - 24.0);
        Some(rect((r.cx() - w / 2.0).clamp(8.0, (self.view.0 - w - 14.0).max(8.0)), r.y + 101.0, w, 30.0))
    }
    /// Que letra está num ponto da vista, se ele cair na caixa do nome.
    pub fn letter(&self, x: f32, y: f32, now: Instant, anywhere: bool) -> Option<usize> {
        let (e, b) = (self.edit.as_ref()?, self.slot()?.offset(0.0, -self.offset(now)));
        (anywhere || b.contains(x, y)).then(|| self.gfx.shared.char_at(&e.field.string(), 13.0, 500, x - b.x - e.from))
    }
    /// Pinta a caixa do nome como está agora.
    pub fn write(&mut self) -> Result<()> {
        let (k, pal, list) = (self.k, self.pal, self.grid.list);
        let b = self.slot();
        self.pen.visual.SetIsVisible(b.is_some())?;
        let (Some(b), Some(e)) = (b, &mut self.edit) else { return Ok(()) };
        let mut at = (0.0, 0.0);
        self.pen.paint(b.w, b.h, k, |p| {
            p.fill(p.area(), 8.0, pal.solid);
            p.fill(p.area(), 8.0, pal.well);
            p.stroke(p.area(), 8.0, 1.4, pal.accent);
            at = text_field(p, &e.field, p.area().inset(9.0, 0.0), 500, &pal, !list);
        })?;
        e.from = at.1;
        glide(&self.pen.visual, (b.x * k).round(), (b.y * k).round(), None)?;
        let (from, to) = e.field.span();
        self.caret.visual.SetIsVisible(from == to)?;
        self.caret.place(rect(at.0, 6.0, 1.4, 18.0).scale(k))
    }

    /// Mostra em que pasta os arquivos vão cair.
    pub fn aim(&self, i: Option<usize>, m: &Motion) -> Result<()> {
        match i {
            Some(i) => self.drop.go(self.grid.cell(i).scale(self.k), m.follow(), m.content_in()),
            None => self.drop.hide(m.content_out()),
        }
    }

    /// As faixas entre onde está e para onde vai, com uma folga.
    fn range(&self, now: Instant) -> std::ops::Range<usize> {
        let (a, b) = (self.scroll.value(now), self.scroll.target());
        let slack = self.view.1 * 0.35;
        let h = self.grid.strip_h();
        let from = ((a.min(b) - slack - self.grid.top) / h).floor().max(0.0) as usize;
        let to = ((a.max(b) + self.view.1 + slack - self.grid.top) / h).ceil().max(0.0) as usize;
        let n = self.grid.strips();
        from.min(n)..to.min(n)
    }
    pub fn visible(&self, now: Instant) -> std::ops::Range<usize> {
        let r = self.range(now);
        self.grid.items(r.start).start..if r.is_empty() { 0 } else { self.grid.items(r.end - 1).end }
    }
    /// Uma imagem chegou: marca as faixas que a mostram.
    pub fn touch(&mut self, key: &Key, now: Instant) {
        for i in self.visible(now) {
            if art::job(&self.items[i], 0).is_some_and(|j| j.key == *key) {
                if let Some(s) = self.strips.get_mut(&self.grid.strip_of(i)) {
                    s.dirty = true;
                }
            }
        }
    }
    /// Pinta o que falta e solta o que ficou longe.
    pub fn paint(&mut self, l: &Look, now: Instant) -> Result<()> {
        let (k, view, g) = (self.k, self.view, self.grid);
        let want = self.range(now);
        let gone: Vec<usize> = self.strips.keys().copied().filter(|s| !want.contains(s)).collect();
        let mut spare = vec![];
        for s in gone {
            if let Some(s) = self.strips.remove(&s) {
                self.sheet.Children()?.Remove(&s.layer.visual)?;
                spare.push(s.layer);
            }
        }
        for s in want {
            let new = !self.strips.contains_key(&s);
            if new {
                let layer = spare.pop().map_or_else(|| self.gfx.layer(), Ok)?;
                self.strips.insert(s, Strip { layer, dirty: true });
            }
            let st = self.strips.get_mut(&s).unwrap();
            if !st.dirty && !st.layer.stale() {
                continue;
            }
            let top = g.top + s as f32 * g.strip_h();
            let (items, picked, chosen, edit) = (&self.items, &self.picked, self.chosen, self.edit.as_ref().map(|e| e.i));
            st.layer.paint(view.0, g.strip_h(), k, |p| {
                for i in g.items(s) {
                    let r = g.cell(i).offset(0.0, -top);
                    if picked.contains(&i) && chosen != Some(i) {
                        p.fill(r, 12.0, l.pal.accent.alpha(if l.pal.dark { 0.20 } else { 0.16 }));
                        p.stroke(r, 12.0, 1.0, l.pal.accent.alpha(0.40));
                    }
                    draw(p, &items[i], r, g.list, l, edit == Some(i));
                }
            })?;
            st.dirty = false;
            if new {
                let y = (top * k).round();
                st.layer.visual.SetOffset(Vector3 { X: 0.0, Y: y, Z: 0.0 })?;
                soft_edges(&self.gfx, &st.layer, &self.scroller.cast()?, y, view.1 * k, g.total() * k, 18.0 * k)?;
                self.sheet.Children()?.InsertAtTop(&st.layer.visual)?;
            }
        }
        self.note.visual.SetIsVisible(self.message.is_some())?;
        if let Some((icon, text)) = &self.message {
            self.note.paint(view.0, view.1, k, |p| {
                let a = p.area();
                let c = rect(a.x, a.cy() - 66.0, a.w, 66.0);
                p.icon(*icon, c.center(60.0, 60.0), 38.0, l.pal.faint);
                p.text(text, rect(a.x + 20.0, a.cy() + 4.0, a.w - 40.0, 26.0), style(14.0, 500, l.pal.dim, Align::Center));
            })?;
        }
        Ok(())
    }

    /// Entra em cena crescendo (`from` < 1) ou diminuindo a partir de um ponto, em pixels.
    pub fn enter(&self, at: (f32, f32), from: f32, m: &Motion) -> Result<()> {
        self.root.SetCenterPoint(Vector3 { X: at.0, Y: at.1, Z: 0.0 })?;
        scale(&self.root, Some(from), 1.0, m.panel(), Duration::ZERO)?;
        fade(&self.root, Some(0.0), 1.0, m.content_in(), Duration::ZERO)
    }
    pub fn leave(&self, at: (f32, f32), to: f32, m: &Motion) -> Result<()> {
        self.root.SetCenterPoint(Vector3 { X: at.0, Y: at.1, Z: 0.0 })?;
        scale(&self.root, None, to, m.retreat(), Duration::ZERO)?;
        fade(&self.root, None, 0.0, m.content_out(), Duration::ZERO)
    }
}

fn draw(p: &mut Painter, e: &Entry, r: Rect, list: bool, l: &Look, naming: bool) {
    let mut pal = *l.pal;
    if l.cut.contains(&e.path) {
        for c in [&mut pal.text, &mut pal.dim, &mut pal.faint] {
            c.a *= 0.5;
        }
    }
    let pal = &pal;
    let art = art::job(e, 0).and_then(|j| l.art.get(&j.key));
    if list {
        picture(p, e, art, rect(r.x + 10.0, r.cy() - 15.0, 30.0, 30.0), l, true);
        let t = |c: Color, a: Align| style(12.5, 400, c, a);
        let mut a = rect(r.x + 52.0, r.y, r.w - 64.0, r.h);
        let mut column = |w: f32, s: &str, al: Align| {
            let c = a.cut_right(w);
            p.text(s, c, t(pal.dim, al));
            a.cut_right(14.0);
        };
        column(76.0, &if e.dir { String::new() } else { files::size(e.size) }, Align::Right);
        // Na busca há uma coluna a mais; estreita, a data dá lugar ao nome.
        if r.w > if l.root.is_some() { 640.0 } else { 480.0 } {
            column(118.0, &files::when(e.time), Align::Left);
        }
        if let Some(root) = l.root {
            // Na busca importa mais onde o arquivo está.
            let dir = e.path.parent().and_then(|d| d.strip_prefix(root).ok()).map(|d| d.to_string_lossy().replace('\\', " › ")).unwrap_or_default();
            column((r.w * 0.28).min(260.0), if dir.is_empty() { "Nesta pasta" } else { &dir }, Align::Left);
        } else if r.w > 640.0 {
            column(76.0, &e.kind(), Align::Left);
        }
        if e.cloud && !e.dir {
            let c = a.cut_right(18.0);
            p.icon('\u{E753}', c, 13.0, pal.faint);
            a.cut_right(8.0);
        }
        if !naming {
            p.text(&e.name, a, style(13.5, 500, pal.text, Align::Left));
        }
        return;
    }
    picture(p, e, art, rect(r.x + 8.0, r.y + 10.0, r.w - 16.0, 90.0), l, false);
    if e.cloud && !e.dir {
        // Está só na nuvem: abrir vai baixar.
        p.icon('\u{E753}', rect(r.right() - 25.0, r.y + 7.0, 18.0, 18.0), 13.0, pal.dim);
    }
    if naming {
        return;
    }
    let name = rect(r.x + 6.0, r.y + 107.0, r.w - 12.0, 18.0);
    let t = style(12.5, 500, pal.text, Align::Center);
    let (one, two) = split(p, &e.name, name.w, 12.5, 500);
    p.text(one, name, t);
    p.text(&middle(p, two, name.w, 12.5, 500), name.offset(0.0, 17.0), t);
}

/// Corta no meio o que não cabe: o fim do nome é o que distingue "foto 1" de "foto 2".
fn middle(p: &Painter, s: &str, w: f32, size: f32, weight: u16) -> String {
    if p.measure(s, size, weight) <= w {
        return s.into();
    }
    let c: Vec<char> = s.chars().collect();
    let ext = c.iter().rev().position(|x| *x == '.').filter(|n| *n <= 5).map_or(0, |n| n + 1);
    let mut tail = (ext + 5).min(c.len() / 2);
    let mut head = c.len() - tail;
    loop {
        let t = format!("{}…{}", c[..head].iter().collect::<String>().trim_end(), c[c.len() - tail..].iter().collect::<String>());
        if p.measure(&t, size, weight) <= w || head + tail < 3 {
            return t;
        }
        if head > 3 {
            head -= 1;
        } else {
            tail = tail.saturating_sub(1);
            head = head.clamp(1, 3);
            if tail == 0 {
                return t;
            }
        }
    }
}

/// Quebra um nome em duas linhas, de preferência num espaço, num sinal ou antes de uma maiúscula.
fn split<'a>(p: &Painter, s: &'a str, w: f32, size: f32, weight: u16) -> (&'a str, &'a str) {
    if p.measure(s, size, weight) <= w {
        return (s, "");
    }
    let (mut fits, mut soft, mut wide, mut small) = (0, 0, 0.0, false);
    for (i, c) in s.char_indices() {
        wide += p.measure(c.encode_utf8(&mut [0; 4]), size, weight);
        if small && c.is_uppercase() {
            soft = i;
        }
        small = c.is_lowercase();
        if wide > w {
            break;
        }
        fits = i + c.len_utf8();
        if matches!(c, ' ' | '-' | '_' | '.' | ')') {
            soft = fits;
        }
    }
    let at = if soft * 3 > fits { soft } else { fits };
    (s[..at].trim_end(), s[at..].trim_start())
}

fn picture(p: &mut Painter, e: &Entry, art: Option<&Art>, a: Rect, l: &Look, small: bool) {
    let cut = l.cut.contains(&e.path);
    let o = if cut { 0.42 } else { 1.0 };
    if e.dir {
        let icon = l.places.iter().skip(1).find(|x| x.path == e.path).map(|x| x.icon);
        let (w, h) = if small { (28.0, 23.0) } else { (88.0, 72.0) };
        return folder(p, a.center(w, h), l.pal, icon, cut);
    }
    match art.and_then(|x| x.image.as_ref().map(|i| (i, x.thumb))) {
        Some((i, true)) => {
            let (w, h) = (i.w as f32, i.h as f32);
            // Imagem pequena não é esticada além do dobro.
            let k = (a.w / w).min(a.h / h).min(2.0);
            let f = a.center(w * k, h * k);
            let q = if small { 4.0 } else { 8.0 };
            p.image(i, f, q, o);
            p.stroke(f, q, 1.0, Color::WHITE.alpha(0.10));
            if !small && ["mp4", "mov", "mkv", "avi", "webm", "wmv", "m4v"].contains(&e.ext().as_str()) {
                p.circle(f.cx(), f.cy(), 14.0, Color::BLACK.alpha(0.55));
                p.icon('\u{F5B0}', rect(f.cx() - 13.0, f.cy() - 14.0, 28.0, 28.0), 12.0, Color::WHITE);
            }
        }
        Some((i, false)) => p.image_fit(i, if small { a } else { a.center(68.0, 68.0) }, o),
        None => {
            let (w, h) = if small { (20.0, 26.0) } else { (52.0, 66.0) };
            p.fill(a.center(w, h), if small { 4.0 } else { 9.0 }, l.pal.track);
        }
    }
}

/// Uma pasta na cor do Smooth.
fn folder(p: &Painter, a: Rect, pal: &Palette, icon: Option<char>, cut: bool) {
    let c = if cut { pal.accent.mix(pal.solid, 0.55) } else { pal.accent };
    let q = a.w * 0.10;
    let back = c.mix(Color::BLACK, 0.34);
    p.fill(rect(a.x, a.y, a.w * 0.46, a.h * 0.5), q, back);
    p.fill(rect(a.x, a.y + a.h * 0.13, a.w, a.h * 0.8), q, back);
    let f = rect(a.x, a.y + a.h * 0.27, a.w, a.h * 0.73);
    p.fill_gradient(f, q, &[(0.0, c.mix(Color::WHITE, 0.20)), (1.0, c.mix(Color::BLACK, 0.10))], false);
    p.stroke(f, q, (a.w * 0.012).max(0.6), Color::WHITE.alpha(0.22));
    if let Some(i) = icon {
        p.icon(i, f, a.h * 0.32, Color::BLACK.alpha(0.42));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grade_acha_o_mesmo_item_que_desenha() {
        for list in [false, true] {
            let g = Grid::new(list, 900.0, 101);
            for i in [0, 1, 50, 100] {
                let r = g.cell(i);
                assert_eq!(g.at(r.cx(), r.cy()), Some(i));
                assert!(g.items(g.strip_of(i)).contains(&i));
                assert!(r.bottom() < g.total());
            }
            assert_eq!(g.at(1.0, 1.0), None);
            assert_eq!(g.at(g.cell(0).cx(), g.cell(0).bottom() + 1.0).is_some(), list);
        }
        assert_eq!(Grid::new(false, 900.0, 0).strips(), 0);
    }
    #[test]
    fn retangulo_pega_o_que_toca() {
        let g = Grid::new(false, 900.0, 20);
        let (a, b) = (g.cell(0), g.cell(g.cols + 1));
        let both = rect(a.cx(), a.cy(), b.cx() - a.cx(), b.cy() - a.cy());
        assert_eq!(g.touching(both), BTreeSet::from([0, 1, g.cols, g.cols + 1]));
        assert!(g.touching(rect(0.0, 9000.0, 50.0, 50.0)).is_empty());
        assert!(g.touching(rect(a.right() + 1.0, 0.0, 4.0, 900.0)).is_empty());
        assert_eq!(Grid::new(true, 900.0, 5).touching(rect(700.0, 60.0, 5.0, 60.0)).len(), 2);
    }
}
