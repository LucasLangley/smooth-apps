//! Que teclas mandar, e em que ordem. Shift, Ctrl, Alt e Win prendem com um toque e valem para a
//! próxima tecla; com dois, ficam travados até o terceiro.
use crate::board::{Scan, ALT, ALT_R, CTRL, CTRL_R, SHIFT, SHIFT_R, WIN};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mod {
    Ctrl,
    Shift,
    Alt,
    AltGr,
    Win,
}
/// Na ordem em que são apertados.
pub const MODS: [Mod; 5] = [Mod::Ctrl, Mod::Shift, Mod::Alt, Mod::AltGr, Mod::Win];
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Grip {
    #[default]
    Off,
    /// Vale para a próxima tecla.
    Once,
    /// Apertado de verdade até ser solto.
    Lock,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub scan: Scan,
    pub up: bool,
}
fn down(scan: Scan) -> Stroke {
    Stroke { scan, up: false }
}
fn up(scan: Scan) -> Stroke {
    Stroke { scan, up: true }
}

#[derive(Default)]
pub struct Hands {
    grips: [Grip; 5],
    /// A tecla apertada agora, e quem está preso por ela.
    key: Option<(Scan, Vec<Mod>)>,
    /// O Alt direito é AltGr neste layout.
    pub gr: bool,
}
impl Hands {
    pub fn role(&self, s: Scan) -> Option<Mod> {
        Some(match s {
            CTRL | CTRL_R => Mod::Ctrl,
            SHIFT | SHIFT_R => Mod::Shift,
            ALT_R if self.gr => Mod::AltGr,
            ALT | ALT_R => Mod::Alt,
            WIN => Mod::Win,
            _ => return None,
        })
    }
    pub fn grip(&self, m: Mod) -> Grip {
        self.grips[m as usize]
    }
    pub fn on(&self, m: Mod) -> bool {
        self.grip(m) != Grip::Off
    }
    /// O AltGr é o Ctrl junto com o Alt direito.
    pub fn scans(m: Mod) -> &'static [Scan] {
        match m {
            Mod::Ctrl => &[CTRL],
            Mod::Shift => &[SHIFT],
            Mod::Alt => &[ALT],
            Mod::AltGr => &[CTRL, ALT_R],
            Mod::Win => &[WIN],
        }
    }
    fn lift(m: Mod) -> impl Iterator<Item = Stroke> {
        Self::scans(m).iter().rev().map(|s| up(*s))
    }
    /// Nada está preso, travado nem apertado.
    pub fn idle(&self) -> bool {
        self.key.is_none() && self.grips == [Grip::Off; 5]
    }
    /// Um toque numa das que prendem.
    pub fn tap(&mut self, m: Mod) -> Vec<Stroke> {
        let mut v = self.release();
        let g = &mut self.grips[m as usize];
        *g = match g {
            Grip::Off => Grip::Once,
            Grip::Once => {
                v.extend(Self::scans(m).iter().map(|s| down(*s)));
                Grip::Lock
            }
            Grip::Lock => {
                v.extend(Self::lift(m));
                Grip::Off
            }
        };
        v
    }
    pub fn press(&mut self, s: Scan) -> Vec<Stroke> {
        let mut v = self.release();
        let mods: Vec<Mod> = MODS.into_iter().filter(|m| self.grip(*m) == Grip::Once).collect();
        v.extend(mods.iter().flat_map(|m| Self::scans(*m)).map(|s| down(*s)));
        v.push(down(s));
        self.key = Some((s, mods));
        v
    }
    /// Continua apertada: repete, como o teclado faz.
    pub fn again(&self) -> Vec<Stroke> {
        self.key.iter().map(|k| down(k.0)).collect()
    }
    /// Solta a tecla, e depois quem estava preso, do último ao primeiro.
    pub fn release(&mut self) -> Vec<Stroke> {
        let Some((s, mods)) = self.key.take() else { return vec![] };
        let mut v = vec![up(s)];
        for m in mods.into_iter().rev() {
            v.extend(Self::lift(m));
            self.grips[m as usize] = Grip::Off;
        }
        v
    }
    /// Solta tudo. Nada pode ficar apertado depois que o programa fecha.
    pub fn free(&mut self) -> Vec<Stroke> {
        let mut v = self.release();
        for m in MODS.into_iter().rev() {
            if self.grip(m) == Grip::Lock {
                v.extend(Self::lift(m));
            }
        }
        self.grips = Default::default();
        v
    }
    /// Outra pessoa a soltou: a de verdade no teclado, ou o Windows ao trancar a tela.
    pub fn lost(&mut self, m: Mod) {
        self.grips[m as usize] = Grip::Off;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: Scan = 0x1e;
    /// "+1e" aperta, "-1e" solta.
    fn s(v: Vec<Stroke>) -> String {
        v.iter().map(|k| format!("{}{:x}", if k.up { '-' } else { '+' }, k.scan)).collect::<Vec<_>>().join(" ")
    }
    #[test]
    fn tecla_sozinha() {
        let mut h = Hands::default();
        assert_eq!(s(h.press(A)), "+1e");
        assert_eq!((s(h.again()), s(h.again())), ("+1e".into(), "+1e".into()));
        assert_eq!(s(h.release()), "-1e");
        assert_eq!((s(h.release()), s(h.again())), (String::new(), String::new()));
        // Uma tecla nova solta a que ficou.
        h.press(A);
        assert_eq!(s(h.press(0x30)), "-1e +30");
    }
    #[test]
    fn preso_vale_uma_vez() {
        let mut h = Hands::default();
        // Prender ainda não manda nada.
        assert_eq!(s(h.tap(Mod::Shift)), "");
        assert_eq!(s(h.tap(Mod::Ctrl)), "");
        assert_eq!(s(h.press(A)), "+1d +2a +1e");
        // A repetição não repete quem está preso.
        assert_eq!(s(h.again()), "+1e");
        assert!(h.on(Mod::Shift));
        assert_eq!(s(h.release()), "-1e -2a -1d");
        assert!(!h.on(Mod::Shift) && !h.on(Mod::Ctrl));
        assert_eq!(s(h.press(A)), "+1e");
    }
    #[test]
    fn travado_fica_ate_o_terceiro_toque() {
        let mut h = Hands::default();
        h.tap(Mod::Alt);
        assert_eq!(s(h.tap(Mod::Alt)), "+38");
        assert_eq!(h.grip(Mod::Alt), Grip::Lock);
        // Alt+Tab, Tab: o Alt não solta entre um e outro.
        assert_eq!([s(h.press(0xf)), s(h.release()), s(h.press(0xf)), s(h.release())].join(" "), "+f -f +f -f");
        assert_eq!(s(h.tap(Mod::Alt)), "-38");
        assert_eq!(h.grip(Mod::Alt), Grip::Off);
    }
    #[test]
    fn travado_com_preso() {
        let mut h = Hands::default();
        h.tap(Mod::Ctrl);
        h.tap(Mod::Ctrl);
        h.tap(Mod::Shift);
        assert_eq!(s(h.press(A)), "+2a +1e");
        assert_eq!(s(h.release()), "-1e -2a");
        assert_eq!((h.grip(Mod::Ctrl), h.grip(Mod::Shift)), (Grip::Lock, Grip::Off));
    }
    #[test]
    fn altgr_e_ctrl_com_alt() {
        let mut h = Hands { gr: true, ..Default::default() };
        assert_eq!((h.role(ALT_R), h.role(ALT)), (Some(Mod::AltGr), Some(Mod::Alt)));
        h.tap(Mod::AltGr);
        assert_eq!(s(h.press(0x3)), "+1d +e038 +3");
        assert_eq!(s(h.release()), "-3 -e038 -1d");
        h.gr = false;
        assert_eq!(h.role(ALT_R), Some(Mod::Alt));
    }
    #[test]
    fn fechar_solta_tudo() {
        let mut h = Hands::default();
        for m in [Mod::Ctrl, Mod::Ctrl, Mod::Win, Mod::Win, Mod::Shift] {
            h.tap(m);
        }
        h.press(A);
        assert_eq!(s(h.free()), "-1e -2a -e05b -1d");
        assert_eq!(s(h.free()), "");
        // Quem já foi solto por fora não é solto de novo.
        h.tap(Mod::Alt);
        h.tap(Mod::Alt);
        h.lost(Mod::Alt);
        assert_eq!(s(h.free()), "");
    }
}
