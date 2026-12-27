//! Uma cor e os jeitos de escrevê-la.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone(pub [u8; 3]);

fn byte(v: f64) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}
fn light(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
fn dark(v: f64) -> f64 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}
pub const FORMS: [&str; 6] = ["HEX", "RGB", "HSL", "HSV", "CMYK", "OKLCH"];

impl Tone {
    fn f(self) -> [f64; 3] {
        self.0.map(|b| b as f64 / 255.0)
    }
    /// Volta (graus), quanto de cor e o brilho, de 0 a 1.
    pub fn hsv(self) -> [f64; 3] {
        let [r, g, b] = self.f();
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        let h = if d == 0.0 { 0.0 } else if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
        [h * 60.0, if max == 0.0 { 0.0 } else { d / max }, max]
    }
    pub fn from_hsv([h, s, v]: [f64; 3]) -> Tone {
        let f = |n: f64| {
            let k = (n + h / 60.0).rem_euclid(6.0);
            v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Tone([byte(f(5.0)), byte(f(3.0)), byte(f(1.0))])
    }
    pub fn hsl(self) -> [f64; 3] {
        let [r, g, b] = self.f();
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let l = (max + min) / 2.0;
        let s = if max == min { 0.0 } else { (max - min) / (1.0 - (2.0 * l - 1.0).abs()) };
        [self.hsv()[0], s, l]
    }
    pub fn from_hsl([h, s, l]: [f64; 3]) -> Tone {
        let v = l + s * l.min(1.0 - l);
        Tone::from_hsv([h, if v == 0.0 { 0.0 } else { 2.0 * (1.0 - l / v) }, v])
    }
    pub fn cmyk(self) -> [f64; 4] {
        let [r, g, b] = self.f();
        let k = 1.0 - r.max(g).max(b);
        if k >= 1.0 { [0.0, 0.0, 0.0, 1.0] } else { let f = |c: f64| (1.0 - c - k) / (1.0 - k); [f(r), f(g), f(b), k] }
    }
    /// Claridade (0 a 1), quanto de cor e a volta: a conta que segue o olho.
    pub fn oklch(self) -> [f64; 3] {
        let [r, g, b] = self.f().map(light);
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let (x, a, y) = (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s);
        let c = a.hypot(y);
        [x, c, if c < 0.0005 { 0.0 } else { y.atan2(a).to_degrees().rem_euclid(360.0) }]
    }
    pub fn from_oklch([x, c, h]: [f64; 3]) -> Tone {
        let (a, y) = (c * h.to_radians().cos(), c * h.to_radians().sin());
        let l = (x + 0.3963377774 * a + 0.2158037573 * y).powi(3);
        let m = (x - 0.1055613458 * a - 0.0638541728 * y).powi(3);
        let s = (x - 0.0894841775 * a - 1.2914855480 * y).powi(3);
        Tone([4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s].map(|v| byte(dark(v.max(0.0)))))
    }
    /// Da mais clara para a mais escura, no mesmo tom.
    pub fn shades(self) -> [Tone; 9] {
        let [_, c, h] = self.oklch();
        [0.96, 0.89, 0.81, 0.72, 0.63, 0.53, 0.43, 0.33, 0.23].map(|l: f64| {
            // Perto do branco e do preto não cabe tanta cor.
            Tone::from_oklch([l, c * (1.0 - ((l - 0.62) / 0.5).powi(2)).clamp(0.12, 1.0), h])
        })
    }
    /// Quanto brilha para o olho, de 0 a 1.
    fn glow(self) -> f64 {
        let [r, g, b] = self.f().map(light);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    /// De 1 (iguais) a 21 (preto no branco).
    pub fn contrast(self, o: Tone) -> f64 {
        let (a, b) = (self.glow(), o.glow());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    pub fn write(self, form: usize) -> String {
        let Tone([r, g, b]) = self;
        let p = |v: f64| format!("{}%", (v * 100.0).round());
        match form {
            0 => format!("#{r:02X}{g:02X}{b:02X}"),
            1 => format!("rgb({r}, {g}, {b})"),
            2 => { let [h, s, l] = self.hsl(); format!("hsl({}, {}, {})", h.round() % 360.0, p(s), p(l)) }
            3 => { let [h, s, v] = self.hsv(); format!("hsv({}, {}, {})", h.round() % 360.0, p(s), p(v)) }
            4 => { let [c, m, y, k] = self.cmyk(); format!("cmyk({}, {}, {}, {})", p(c), p(m), p(y), p(k)) }
            _ => { let [l, c, h] = self.oklch(); format!("oklch({}% {:.3} {})", (l * 1000.0).round() / 10.0, c, (h * 10.0).round() / 10.0) }
        }
    }
    /// Lê qualquer um dos jeitos acima, com ou sem os parênteses.
    pub fn read(s: &str) -> Option<Tone> {
        let s = s.trim().to_lowercase();
        let hex = s.strip_prefix('#').unwrap_or(&s);
        if hex.chars().all(|c| c.is_ascii_hexdigit()) && (s.starts_with('#') || hex.len() == 6) {
            let v: Vec<u8> = hex.chars().map(|c| c.to_digit(16).unwrap() as u8).collect();
            return match v.len() {
                3 | 4 => Some(Tone([v[0] * 17, v[1] * 17, v[2] * 17])),
                6 | 8 => Some(Tone([v[0] * 16 + v[1], v[2] * 16 + v[3], v[4] * 16 + v[5]])),
                _ => None,
            };
        }
        let name: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        let nums: Vec<(f64, bool)> = s[name.len()..].split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '%' || c == '-')).filter(|x| !x.is_empty()).map(|x| Some((x.trim_end_matches('%').parse::<f64>().ok()?, x.ends_with('%')))).collect::<Option<_>>()?;
        let n = |i: usize| nums.get(i).copied().filter(|x| x.0.is_finite());
        // "50%" e "50" são o mesmo onde só cabe porcentagem.
        let part = |i: usize| n(i).map(|x| (x.0 / 100.0).clamp(0.0, 1.0));
        match name.as_str() {
            "" | "rgb" | "rgba" if nums.len() >= 3 && (name != "" || nums.len() == 3) => {
                let f = |i: usize| n(i).map(|(v, p)| if p { byte(v / 100.0) } else { v.round().clamp(0.0, 255.0) as u8 });
                Some(Tone([f(0)?, f(1)?, f(2)?]))
            }
            "hsl" | "hsla" => Some(Tone::from_hsl([n(0)?.0, part(1)?, part(2)?])),
            "hsv" | "hsb" => Some(Tone::from_hsv([n(0)?.0, part(1)?, part(2)?])),
            "cmyk" => {
                let k = 1.0 - part(3)?;
                Some(Tone([byte((1.0 - part(0)?) * k), byte((1.0 - part(1)?) * k), byte((1.0 - part(2)?) * k)]))
            }
            "oklch" => {
                let l = n(0)?;
                Some(Tone::from_oklch([if l.1 || l.0 > 1.0 { l.0 / 100.0 } else { l.0 }.clamp(0.0, 1.0), n(1)?.0.clamp(0.0, 0.5), n(2)?.0]))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contas_conhecidas() {
        let t = Tone([30, 144, 255]);
        assert_eq!([0, 1, 2, 3, 4].map(|i| t.write(i)), ["#1E90FF", "rgb(30, 144, 255)", "hsl(210, 100%, 56%)", "hsv(210, 88%, 100%)", "cmyk(88%, 44%, 0%, 0%)"]);
        let r = Tone([255, 0, 0]).oklch();
        assert!((r[0] - 0.628).abs() < 0.001 && (r[1] - 0.2577).abs() < 0.001 && (r[2] - 29.23).abs() < 0.1, "{r:?}");
        assert_eq!(Tone([0, 0, 0]).write(4), "cmyk(0%, 0%, 0%, 100%)");
        assert!((Tone([0; 3]).contrast(Tone([255; 3])) - 21.0).abs() < 0.001);
        assert!((Tone([119; 3]).contrast(Tone([255; 3])) - 4.48).abs() < 0.01);
    }
    #[test]
    fn vai_e_volta() {
        for r in (0..=255).step_by(17) {
            for g in (0..=255).step_by(17) {
                for b in (0..=255).step_by(17) {
                    let t = Tone([r, g, b]);
                    assert_eq!((Tone::from_hsv(t.hsv()), Tone::from_hsl(t.hsl()), Tone::from_oklch(t.oklch())), (t, t, t));
                    for i in [0, 1] {
                        assert_eq!(Tone::read(&t.write(i)), Some(t));
                    }
                }
            }
        }
        assert_eq!(Tone([80, 80, 80]).shades().len(), 9);
    }
    #[test]
    fn le_o_que_a_pessoa_cola() {
        let blue = Some(Tone([0, 0, 255]));
        for s in ["#00f", "#0000FF", "0000ff", "#0000ff80", " rgb(0,0,255) ", "0, 0, 255", "rgb(0% 0% 100%)", "hsl(240, 100%, 50%)", "hsl(240 100 50)", "hsv(240,100%,100%)", "cmyk(100%,100%,0%,0%)"] {
            assert_eq!(Tone::read(s), blue, "{s}");
        }
        for s in ["", "azul", "#12", "rgb(1,2)", "1 2", "hsl(a,b,c)", "#ggg", "rgb(1,2,-)"] {
            assert_eq!(Tone::read(s), None, "{s}");
        }
    }
}
