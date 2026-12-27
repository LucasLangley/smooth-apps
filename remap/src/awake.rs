//! Manter o computador acordado, por um tempo ou até desligar.
use crate::hook::TEST;
use smooth_base::tr;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Em minutos; o último é até desligar.
pub const TIMES: [u32; 5] = [30, 60, 120, 240, 0];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Awake {
    pub on: bool,
    /// Quando termina, em segundos desde 1970. `None`: só quando desligarem.
    pub end: Option<u64>,
    /// A tela também não apaga.
    pub screen: bool,
}
pub fn secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
impl Awake {
    pub fn start(&mut self, minutes: u32, now: u64) {
        (self.on, self.end) = (true, (minutes > 0).then(|| now + minutes as u64 * 60));
    }
    /// Se acabou o tempo agora. O relógio pode ter pulado: o computador dormiu, por exemplo.
    pub fn over(&mut self, now: u64) -> bool {
        let over = self.on && self.end.is_some_and(|e| now >= e);
        if over {
            (self.on, self.end) = (false, None);
        }
        over
    }
    /// Quantos minutos faltam, para cima.
    pub fn left(&self, now: u64) -> Option<u64> {
        self.end.filter(|_| self.on).map(|e| e.saturating_sub(now).div_ceil(60))
    }
    /// Diz ao Windows. Vale enquanto o programa estiver aberto.
    pub fn apply(&self) {
        if TEST {
            return;
        }
        let v = if !self.on { ES_CONTINUOUS } else { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | if self.screen { ES_DISPLAY_REQUIRED } else { Default::default() } };
        unsafe { SetThreadExecutionState(v) };
    }
}
pub fn long(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => tr!("{} min", m),
        (h, 0) => tr!("{} h", h),
        (h, m) => tr!("{} h {} min", h, m),
    }
}
/// Que horas serão daqui a tantos minutos.
pub fn clock(minutes: u64) -> String {
    let t = unsafe { GetLocalTime() };
    at(t.wHour as u64 * 60 + t.wMinute as u64 + minutes)
}
fn at(m: u64) -> String {
    format!("{:02}:{:02}", m / 60 % 24, m % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conta_o_tempo() {
        let mut a = Awake::default();
        assert!(!a.over(100) && a.left(100).is_none());
        a.start(30, 1000);
        assert_eq!((a.left(1000), a.left(1001), a.left(1000 + 1741)), (Some(30), Some(30), Some(1)));
        assert!(!a.over(1000 + 1799) && a.on);
        assert!(a.over(1000 + 1800) && !a.on && a.left(3000).is_none());
        // Só uma vez, e muito depois também.
        assert!(!a.over(9000));
        a.start(60, 0);
        assert!(a.over(1_000_000));
        a.start(0, 50);
        assert!(!a.over(u64::MAX) && a.on && a.left(60).is_none());
    }
    #[test]
    fn escreve_o_tempo() {
        assert_eq!([long(5), long(60), long(95)], ["5 min", "1 h", "1 h 35 min"]);
        assert_eq!([at(0), at(605), at(24 * 60 + 7)], ["00:00", "10:05", "00:07"]);
    }
}
