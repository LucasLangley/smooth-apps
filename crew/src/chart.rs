//! Um gráfico que um agente escreveu num bloco `grafico`: barras, colunas ou linhas.
use smooth_base::files::plain;
use smooth_base::{lang, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// Deitadas: os nomes cabem inteiros.
    Bars,
    Columns,
    Line,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    form: Form,
    title: String,
    unit: String,
    series: Vec<String>,
    /// O nome de cada linha, e os valores; `None` é um que falta.
    rows: Vec<(String, Vec<Option<f64>>)>,
}
/// Mais que isto não se lê.
const SERIES: usize = 6;
const ROWS: usize = 60;
const PLOT: f32 = 168.0;
/// As cores das séries, sempre nesta ordem: vizinhas se distinguem também por quem é daltônico.
const DARK: [u32; SERIES] = [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23];
const LIGHT: [u32; SERIES] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17];

/// "R$ 1.234,5", "12%" e "-3.2" são números.
pub fn number(s: &str) -> Option<f64> {
    let t: String = s.trim().trim_start_matches("R$").trim_start_matches(['$', '€', '+', ' ']).trim_end_matches(['%', ' ']).replace('−', "-");
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || ".,-".contains(c)) || !t.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let point = match (t.rfind(','), t.rfind('.')) {
        (Some(a), Some(b)) => Some(a.max(b)),
        // Um só sinal, uma vez só, separa os centavos; repetido, separa os milhares.
        (a, b) => a.or(b).filter(|i| t.matches(&t[*i..*i + 1]).count() == 1),
    };
    let whole = |s: &str| s.replace([',', '.'], "");
    match point {
        Some(i) => format!("{}.{}", whole(&t[..i]), &t[i + 1..]),
        None => whole(&t),
    }.parse().ok()
}
/// O número curto, na língua da pessoa: 12,5 · 1.284 · 12,9 mil · 4,2 mi.
fn shown(v: f64) -> String {
    let en = lang::english();
    let (n, tail) = match v.abs() {
        a if a >= 999_950.0 => (v / 1e6, if en { "M" } else { " mi" }),
        a if a >= 10_000.0 => (v / 1e3, if en { "K" } else { " mil" }),
        _ => (v, ""),
    };
    let places = if n.abs() < 1.0 { 2 } else if n.abs() < 1000.0 { 1 + (tail.is_empty() && n.abs() < 100.0) as usize } else { 0 };
    let s = format!("{n:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    let (whole, part) = s.split_once('.').unwrap_or((s, ""));
    let digits = whole.trim_start_matches('-').len();
    let mut out: String = whole.chars().rev().enumerate().flat_map(|(i, c)| (i > 0 && i % 3 == 0 && i < digits).then_some(if en { ',' } else { '.' }).into_iter().chain([c])).collect::<Vec<_>>().into_iter().rev().collect();
    if !part.is_empty() {
        out += &format!("{}{part}", if en { '.' } else { ',' });
    }
    out + tail
}
impl Chart {
    /// `None` quando não dá para entender: aí o bloco aparece como foi escrito.
    pub fn read(s: &str) -> Option<Chart> {
        let mut c = Chart { form: Form::Bars, title: String::new(), unit: String::new(), series: vec![], rows: vec![] };
        for l in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
            // O nome pode ter dois pontos ("09:00: 3"): o último é o que separa.
            let (k, v) = l.rsplit_once(':').map(|(k, v)| (k.trim(), v.trim()))?;
            let first = l.split_once(':').map_or("", |x| x.0);
            let after = || l[first.len() + 1..].trim().to_string();
            match plain(first).trim() {
                "tipo" if c.rows.is_empty() => c.form = match plain(&after()).as_str() { "barra" | "barras" => Form::Bars, "coluna" | "colunas" => Form::Columns, "linha" | "linhas" => Form::Line, _ => return None },
                "titulo" if c.rows.is_empty() => c.title = after(),
                "unidade" if c.rows.is_empty() => c.unit = after(),
                "series" if c.rows.is_empty() => c.series = after().split(';').map(|s| s.trim().to_string()).collect(),
                _ => {
                    let v: Option<Vec<Option<f64>>> = v.split(';').map(|s| if matches!(s.trim(), "" | "-") { Some(None) } else { number(s).map(Some) }).collect();
                    c.rows.push((k.into(), v?));
                }
            }
        }
        let n = c.rows.first()?.1.len();
        if c.series.is_empty() && n == 1 {
            c.series.push(String::new());
        }
        // Uma linha com um ponto só não é uma linha.
        (c.series.len() == n && n <= SERIES && c.rows.len() <= ROWS && c.rows.iter().all(|r| r.1.len() == n) && (c.form != Form::Line || c.rows.len() > 1)).then_some(c)
    }
    /// Os dados, para colar numa planilha.
    pub fn sheet(&self) -> String {
        let num = |v: &Option<f64>| v.map_or(String::new(), |v| if lang::english() { v.to_string() } else { v.to_string().replace('.', ",") });
        let head = self.series.iter().any(|s| !s.is_empty()).then(|| format!("\t{}", self.series.join("\t")));
        head.into_iter().chain(self.rows.iter().map(|r| format!("{}\t{}", r.0, r.1.iter().map(num).collect::<Vec<_>>().join("\t")))).collect::<Vec<_>>().join("\n")
    }
    fn with(&self, v: f64) -> String {
        let s = shown(v);
        match self.unit.as_str() {
            "" => s,
            "%" => s + "%",
            u @ ("R$" | "$" | "US$" | "€") => if let Some(p) = s.strip_prefix('-') { format!("-{u} {p}") } else { format!("{u} {s}") },
            u => format!("{s} {u}"),
        }
    }
    fn many(&self) -> bool {
        self.series.len() > 1
    }
    fn top(&self) -> f32 {
        40.0 + if self.many() { 20.0 } else { 0.0 }
    }
    fn thick(&self) -> f32 {
        if self.many() { 11.0 } else { 16.0 }
    }
    fn pitch(&self) -> f32 {
        let n = self.series.len() as f32;
        n * (self.thick() + 2.0) - 2.0 + 11.0
    }
    pub fn height(&self) -> f32 {
        self.top() + if self.form == Form::Bars { self.rows.len() as f32 * self.pitch() + 8.0 } else { PLOT + 46.0 }
    }
    fn hue(&self, pal: &Palette, i: usize) -> Color {
        if self.many() { rgb(if pal.dark { DARK[i] } else { LIGHT[i] }) } else { pal.accent }
    }
    fn span(&self) -> (f64, f64) {
        self.rows.iter().flat_map(|r| &r.1).flatten().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)))
    }
    /// `r` é a caixa inteira. O botão de copiar fica por conta de quem chama.
    pub fn draw(&self, p: &Painter, pal: &Palette, r: Rect) {
        let small = |c, a| style(11.5, 450, c, a);
        p.text(&self.title, rect(r.x + 14.0, r.y + 8.0, r.w - 56.0, 20.0), style(13.0, 650, pal.text, Align::Left));
        if self.many() {
            let mut x = r.x + 14.0;
            for (i, s) in self.series.iter().enumerate() {
                let w = p.measure(s, 11.5, 500) + 4.0;
                p.fill(rect(x, r.y + 37.0, 10.0, 10.0), 3.0, self.hue(pal, i));
                p.text(s, rect(x + 15.0, r.y + 32.0, w.min(r.right() - x - 20.0), 20.0), style(11.5, 500, pal.dim, Align::Left));
                x += w + 29.0;
            }
        }
        let y = r.y + self.top();
        if self.form == Form::Bars { self.bars(p, pal, rect(r.x + 14.0, y, r.w - 28.0, r.h - self.top())) } else { self.plot(p, pal, rect(r.x + 14.0, y + 10.0, r.w - 28.0, PLOT), &small) }
    }
    fn bars(&self, p: &Painter, pal: &Palette, r: Rect) {
        let (lo, hi) = self.span();
        let (lo, hi) = (lo.min(0.0), hi.max(0.0));
        let names = self.rows.iter().map(|x| p.measure(&x.0, 12.5, 450)).fold(0.0, f32::max).min(r.w * 0.38) + 14.0;
        let tip = self.rows.iter().flat_map(|x| &x.1).flatten().map(|v| p.measure(&self.with(*v), 12.0, 600)).fold(0.0, f32::max) + 12.0;
        // Com números negativos, os dois lados precisam de lugar para o valor.
        let left = if lo < 0.0 { tip } else { 0.0 };
        let room = (r.w - names - tip - left).max(10.0);
        let k = room as f64 / (hi - lo).max(f64::MIN_POSITIVE);
        let zero = r.x + names + left + (-lo * k) as f32;
        let t = self.thick();
        for (i, (name, v)) in self.rows.iter().enumerate() {
            let y = r.y + i as f32 * self.pitch();
            let high = self.pitch() - 11.0;
            p.text(name, rect(r.x, y - 2.0, names - 12.0, high + 4.0), style(12.5, 450, pal.text, Align::Left));
            for (n, v) in v.iter().enumerate() {
                let y = y + n as f32 * (t + 2.0);
                let Some(v) = v else { continue };
                let w = (v.abs() * k) as f32;
                let b = rect(if *v < 0.0 { zero - w } else { zero }, y, w, t);
                end(p, b, self.hue(pal, n), if *v < 0.0 { Side::Left } else { Side::Right });
                let s = self.with(*v);
                let q = if *v < 0.0 { rect(b.x - tip, y - 3.0, tip - 6.0, t + 6.0) } else { rect(b.right() + 6.0, y - 3.0, tip, t + 6.0) };
                p.text(&s, q, style(12.0, 600, pal.text, if *v < 0.0 { Align::Right } else { Align::Left }));
            }
        }
        p.fill(rect(zero - 1.0, r.y - 3.0, 1.0, self.rows.len() as f32 * self.pitch() - 5.0), 0.0, pal.faint);
    }
    fn plot(&self, p: &Painter, pal: &Palette, r: Rect, small: &impl Fn(Color, Align) -> smooth_compose::TextStyle) {
        let line = self.form == Form::Line;
        let (mut lo, hi) = self.span();
        // Uma coluna sempre parte do zero; uma linha que anda longe dele não precisa.
        if !line || lo < 0.0 || lo < hi * 0.6 {
            lo = lo.min(0.0);
        }
        let (lo, hi, step) = ticks(lo, if line && lo > 0.0 { hi } else { hi.max(0.0) });
        let marks: Vec<f64> = (0..).map(|i| lo + step * i as f64).take_while(|v| *v <= hi + step * 0.01).collect();
        let side = marks.iter().map(|v| p.measure(&self.with(*v), 11.5, 450)).fold(0.0, f32::max) + 10.0;
        let wide = self.rows.iter().flat_map(|x| &x.1).flatten().map(|v| p.measure(&self.with(*v), 11.5, 600)).fold(0.0, f32::max) + 6.0;
        let last = if line { (wide / 2.0 - 4.0).max(10.0) } else { 0.0 };
        let q = rect(r.x + side, r.y, r.w - side - last, r.h);
        let at = |v: f64| q.bottom() - ((v - lo) / (hi - lo)) as f32 * q.h;
        for v in &marks {
            p.fill(rect(q.x, at(*v).round(), q.w, 1.0), 0.0, if *v == 0.0 { pal.faint } else { pal.line });
            p.text(&self.with(*v), rect(r.x, at(*v) - 9.0, side - 10.0, 18.0), small(pal.dim, Align::Right));
        }
        let n = self.rows.len();
        let slot = q.w / n as f32;
        let mid = |i: usize| q.x + slot * (i as f32 + 0.5);
        // Os nomes que não cabem lado a lado se pulam, por igual.
        let name = self.rows.iter().map(|x| p.measure(&x.0, 11.5, 450)).fold(0.0, f32::max).min(120.0) + 12.0;
        let skip = (name / slot).ceil().max(1.0) as usize;
        for (i, (s, _)) in self.rows.iter().enumerate().filter(|x| x.0 % skip == 0) {
            let w = (name - 8.0).max(8.0);
            let x = (mid(i) - w / 2.0).clamp(r.x, (r.right() - w).max(r.x));
            p.text(s, rect(x, q.bottom() + 7.0, w, 18.0), small(pal.dim, Align::Center));
        }
        let label = |i: usize, v: f64, up: bool, lean: f32| {
            let y = if up { at(v) - 21.0 } else { at(v) + 5.0 };
            let x = (mid(i) - wide / 2.0 + lean * (wide / 2.0 - 6.0)).min(r.right() - wide);
            p.text(&self.with(v), rect(x, y, wide, 17.0), style(11.5, 600, pal.text, Align::Center));
        };
        let s = self.series.len();
        if line {
            for c in 0..s {
                let hue = self.hue(pal, c);
                let v: Vec<Option<(f32, f32)>> = self.rows.iter().enumerate().map(|(i, r)| r.1[c].map(|v| (mid(i), at(v)))).collect();
                // Um valor que falta deixa um buraco, e não uma reta por cima dele.
                for part in v.split(Option::is_none) {
                    p.line(&part.iter().flatten().copied().collect::<Vec<_>>(), 2.0, hue);
                }
                let dots = slot > 26.0;
                for (i, (x, y)) in v.iter().enumerate().filter_map(|(i, d)| d.map(|d| (i, d))) {
                    if dots || i + 1 == n {
                        p.circle(x, y, 4.0, hue);
                    }
                }
            }
            if s == 1 {
                let v: Vec<(usize, f64)> = self.rows.iter().enumerate().filter_map(|(i, r)| r.1[0].map(|v| (i, v))).collect();
                let top = v.iter().copied().reduce(|a, b| if b.1 > a.1 { b } else { a });
                for (k, (i, v0)) in v.iter().enumerate() {
                    let all = slot >= wide;
                    if all || k + 1 == v.len() || top.is_some_and(|t| t.0 == *i && (v.len() - 1 - k) as f32 * slot > wide) {
                        // Num vale, o número vai embaixo, longe da linha.
                        let low = k > 0 && k + 1 < v.len() && v[k - 1].1 > *v0 && v[k + 1].1 > *v0 && at(*v0) + 24.0 < q.bottom();
                        // Numa subida o número fica do lado de fora da curva, e numa descida, do outro.
                        let (a, b) = (k.checked_sub(1).map_or(*v0, |k| v[k].1), v.get(k + 1).map_or(*v0, |v| v.1));
                        let lean = if low { 0.0 } else { (a > *v0) as u8 as f32 - (b > *v0) as u8 as f32 };
                        label(*i, *v0, !low, lean);
                    }
                }
            }
            return;
        }
        let t = ((slot * 0.72 + 2.0) / s as f32 - 2.0).clamp(2.0, 24.0);
        let group = s as f32 * (t + 2.0) - 2.0;
        for (i, (_, v)) in self.rows.iter().enumerate() {
            for (c, v) in v.iter().enumerate().filter_map(|(c, v)| v.map(|v| (c, v))) {
                let (a, b) = (at(v.max(0.0)), at(v.min(0.0)));
                end(p, rect(mid(i) - group / 2.0 + c as f32 * (t + 2.0), a, t, b - a), self.hue(pal, c), if v < 0.0 { Side::Bottom } else { Side::Top });
                if s == 1 && slot >= wide {
                    label(i, v, v >= 0.0, 0.0);
                }
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}
/// Uma barra redonda só na ponta do valor: do lado do zero ela é reta.
fn end(p: &Painter, b: Rect, c: Color, s: Side) {
    // No lugar exato dos pontos da tela, as duas metades se encaixam sem emenda.
    let snap = |v: f32| (v * p.scale).round() / p.scale;
    let (x, y) = (snap(b.x), snap(b.y));
    let b = rect(x, y, snap(b.right()) - x, snap(b.bottom()) - y);
    let long = if matches!(s, Side::Left | Side::Right) { b.w } else { b.h };
    let r = 4.0f32.min(long / 2.0).min(b.w.min(b.h) / 2.0);
    if long < 0.5 {
        return;
    }
    p.fill(b, r, c);
    p.fill(match s {
        Side::Right => rect(b.x, b.y, b.w / 2.0, b.h),
        Side::Left => rect(b.x + b.w / 2.0, b.y, b.w / 2.0, b.h),
        Side::Top => rect(b.x, b.y + b.h / 2.0, b.w, b.h / 2.0),
        Side::Bottom => rect(b.x, b.y, b.w, b.h / 2.0),
    }, 0.0, c);
}
/// De onde a onde vai o eixo, e de quanto em quanto, em números redondos.
fn ticks(lo: f64, hi: f64) -> (f64, f64, f64) {
    let hi = if hi > lo { hi } else { lo + 1.0 };
    let raw = (hi - lo) / 4.0;
    let ten = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|m| m * ten).find(|s| *s >= raw * 0.999).unwrap_or(raw);
    ((lo / step).floor() * step, (hi / step - 1e-9).ceil() * step, step)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn le_os_numeros() {
        for (s, n) in [("12", 12.0), ("R$ 1.234,50", 1234.5), ("1,234.5", 1234.5), ("-3,2", -3.2), ("+45%", 45.0), ("1.234.567", 1_234_567.0), ("0.5", 0.5)] {
            assert_eq!(number(s), Some(n), "{s}");
        }
        for s in ["", "-", "ok", "24 chamadas", "1a", "27/12"] {
            assert_eq!(number(s), None, "{s}");
        }
    }
    #[test]
    fn le_um_grafico() {
        let c = Chart::read("tipo: colunas\ntítulo: Vendas: loja\nunidade: R$\nséries: Loja; Site\n09:00: 10; 2,5\n10:00: 7; -").unwrap();
        assert_eq!((c.form, c.title.as_str(), c.rows[0].0.as_str(), c.rows[0].1.clone(), c.rows[1].1.clone()), (Form::Columns, "Vendas: loja", "09:00", vec![Some(10.0), Some(2.5)], vec![Some(7.0), None]));
        assert_eq!(c.with(-1234.0), "-R$ 1.234");
        assert_eq!(c.sheet().lines().count(), 3);
        for s in ["", "tipo: barras", "tipo: torta\na: 1", "a: 1; 2", "a: muito", "tipo: linha\na: 1", "séries: x; y\na: 1", "só um texto"] {
            assert!(Chart::read(s).is_none(), "{s}");
        }
    }
    #[test]
    fn numeros_curtos_e_eixo_redondo() {
        assert_eq!([12.5, 1284.0, 12_900.0, 4_200_000.0, 0.05, 0.0, 100.0, -1500.0].map(shown), ["12,5", "1.284", "12,9 mil", "4,2 mi", "0,05", "0", "100", "-1.500"]);
        assert_eq!((ticks(0.0, 34.0), ticks(0.0, 0.0), ticks(-5.0, 10.0)), ((0.0, 40.0, 10.0), (0.0, 1.0, 0.25), (-5.0, 10.0, 5.0)));
    }
}
