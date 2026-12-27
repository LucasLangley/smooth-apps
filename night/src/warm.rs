//! A cor da tela, pelo filtro que a lupa do Windows usa. O caminho mais antigo, a tabela da placa
//! de vídeo (`SetDeviceGammaRamp`), é desaconselhado pela Microsoft e há computadores que o recusam.
//! Este vale para todas as telas, e o Windows o desfaz sozinho se o programa fechar de repente.
use windows::core::w;
use windows::Win32::UI::Magnification::*;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

/// Em kelvins: a luz do dia e uma lâmpada das bem amarelas.
const COOL: f32 = 6500.0;
const WARM: f32 = 2700.0;

/// Quanto fica de cada cor, de 0 (como sempre) a 1 (a mais quente).
pub fn ink(v: f32) -> [f32; 3] {
    // A aproximação de Tanner Helland para um corpo quente, com a luz do dia valendo 1.
    let part = |k: f32| {
        let t = k / 100.0;
        [99.470_8 * t.ln() - 161.119_57, 138.517_73 * (t - 10.0).ln() - 305.044_8]
    };
    let (a, b) = (part(COOL + (WARM - COOL) * v.clamp(0.0, 1.0)), part(COOL));
    [1.0, (a[0] / b[0]).clamp(0.0, 1.0), (a[1] / b[1]).clamp(0.0, 1.0)]
}
/// Linha: a cor que entra. Coluna: a que sai.
fn matrix(v: f32) -> MAGCOLOREFFECT {
    let mut m = [0.0; 25];
    for (i, k) in ink(v).into_iter().chain([1.0, 1.0]).enumerate() {
        m[i * 6] = k;
    }
    MAGCOLOREFFECT { transform: m }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Got {
    #[default]
    Good,
    /// Há uma lupa aberta: o filtro é um só, e é dela.
    Busy,
    No,
}
#[derive(Default)]
pub struct Screen {
    ready: bool,
}
impl Screen {
    /// Pinta tudo; zero devolve as cores de sempre. Nos testes não toca na tela de ninguém.
    pub fn paint(&mut self, v: f32) -> Got {
        if cfg!(debug_assertions) {
            return Got::Good;
        }
        let lens = || unsafe { FindWindowW(w!("SmoothLens"), None).is_ok() || FindWindowW(w!("MagUIClass"), None).is_ok() };
        self.put(v, v > 0.0 && lens())
    }
    fn put(&mut self, v: f32, busy: bool) -> Got {
        if v <= 0.0 || busy {
            // Sem cor, nada fica ligado: de dia não custa nada.
            if std::mem::take(&mut self.ready) {
                unsafe {
                    if !busy {
                        let _ = MagSetFullscreenColorEffect(&matrix(0.0));
                    }
                    let _ = MagUninitialize();
                }
            }
            return if busy { Got::Busy } else { Got::Good };
        }
        if !self.ready {
            self.ready = unsafe { MagInitialize() }.as_bool();
        }
        if self.ready && unsafe { MagSetFullscreenColorEffect(&matrix(v)) }.as_bool() { Got::Good } else { Got::No }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cores() {
        assert_eq!(ink(0.0), [1.0; 3]);
        let all: Vec<_> = (0..=10).map(|i| ink(i as f32 / 10.0)).collect();
        // Sempre mais quente: o azul cai mais que o verde, e o vermelho fica.
        assert!(all.windows(2).all(|w| w[1][2] < w[0][2] && w[1][1] < w[0][1]) && all[1..].iter().all(|c| c[0] == 1.0 && c[2] < c[1]));
        assert!(all[10][2] > 0.25 && all[10][1] > 0.6, "{:?}", all[10]);
        let m = matrix(1.0).transform;
        assert_eq!((m[0], m[6], m[12], m[18], m[24]), (1.0, all[10][1], all[10][2], 1.0, 1.0));
        assert_eq!(m.iter().filter(|x| **x != 0.0).count(), 5);
    }
    /// Deixa a tela mais quente por um segundo.
    #[test]
    #[ignore = "muda a cor da tela deste computador por um segundo"]
    fn pinta_de_verdade() {
        let read = || {
            let mut e = MAGCOLOREFFECT::default();
            unsafe { MagGetFullscreenColorEffect(&mut e) }.as_bool().then_some(e.transform)
        };
        let mut s = Screen::default();
        assert_eq!(s.put(0.3, false), Got::Good);
        let on = read();
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert_eq!(on, Some(matrix(0.3).transform));
        assert_eq!((s.put(0.0, false), s.ready), (Got::Good, false));
        unsafe { MagInitialize() }.unwrap();
        assert_eq!(read(), Some(matrix(0.0).transform));
        unsafe { MagUninitialize() }.unwrap();
        // Com uma lupa aberta, nem tenta.
        assert_eq!((s.put(0.3, true), s.ready), (Got::Busy, false));
    }
}
