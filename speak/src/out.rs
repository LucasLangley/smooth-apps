//! Por onde o som sai. A versão de teste nunca toca: conta o tempo como se tocasse.
use std::collections::VecDeque;
use std::time::Instant;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::{MMTIME, TIME_BYTES, TIME_SAMPLES};

pub trait Out {
    /// Joga fora o que estava na fila e começa outra, nesta velocidade de amostras.
    fn open(&mut self, hz: u32) -> bool;
    /// Põe no fim da fila; toca emendado no que já estava lá.
    fn push(&mut self, pcm: Vec<i16>) -> bool;
    /// Quantas amostras já saíram desde `open`.
    fn played(&mut self) -> u64;
    fn pause(&mut self, on: bool);
    fn close(&mut self);
}
pub fn open() -> Box<dyn Out> {
    if cfg!(debug_assertions) { Box::new(Fake::default()) } else { Box::new(Wave::default()) }
}

#[derive(Default)]
pub struct Wave {
    h: Option<HWAVEOUT>,
    /// O Windows lê daqui enquanto toca: nada disto pode mudar de lugar.
    queue: VecDeque<(Box<WAVEHDR>, Vec<i16>)>,
}
const HEAD: u32 = size_of::<WAVEHDR>() as u32;
impl Out for Wave {
    fn open(&mut self, hz: u32) -> bool {
        self.close();
        let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: hz, nAvgBytesPerSec: hz * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let mut h = HWAVEOUT::default();
        let ok = unsafe { waveOutOpen(Some(&mut h), WAVE_MAPPER, &f, None, None, CALLBACK_NULL) } == 0;
        self.h = ok.then_some(h);
        ok
    }
    fn push(&mut self, mut pcm: Vec<i16>) -> bool {
        let Some(h) = self.h else { return false };
        unsafe {
            while self.queue.front().is_some_and(|q| std::ptr::read_volatile(&*q.0).dwFlags & WHDR_DONE != 0) {
                if let Some((mut w, _)) = self.queue.pop_front() {
                    waveOutUnprepareHeader(h, &mut *w, HEAD);
                }
            }
            let mut w = Box::new(WAVEHDR { lpData: windows::core::PSTR(pcm.as_mut_ptr() as _), dwBufferLength: pcm.len() as u32 * 2, ..Default::default() });
            let ok = waveOutPrepareHeader(h, &mut *w, HEAD) == 0 && waveOutWrite(h, &mut *w, HEAD) == 0;
            self.queue.push_back((w, pcm));
            ok
        }
    }
    fn played(&mut self) -> u64 {
        let Some(h) = self.h else { return 0 };
        let mut t = MMTIME { wType: TIME_SAMPLES, ..Default::default() };
        unsafe {
            waveOutGetPosition(h, &mut t, size_of::<MMTIME>() as u32);
            // Um dispositivo pode responder em bytes, mesmo quando se pede em amostras.
            if t.wType == TIME_BYTES { t.u.cb as u64 / 2 } else { t.u.sample as u64 }
        }
    }
    fn pause(&mut self, on: bool) {
        if let Some(h) = self.h {
            unsafe { if on { waveOutPause(h) } else { waveOutRestart(h) } };
        }
    }
    fn close(&mut self) {
        if let Some(h) = self.h.take() {
            unsafe {
                waveOutReset(h);
                for (w, _) in &mut self.queue {
                    waveOutUnprepareHeader(h, &mut **w, HEAD);
                }
                waveOutClose(h);
            }
        }
        self.queue.clear();
    }
}
impl Drop for Wave {
    fn drop(&mut self) {
        self.close();
    }
}

#[derive(Default)]
pub struct Fake {
    hz: u32,
    all: u64,
    at: f64,
    last: Option<Instant>,
    held: bool,
    /// Nos testes o tempo só anda quando se manda.
    hand: Option<std::rc::Rc<std::cell::Cell<f64>>>,
}
#[cfg(test)]
impl Fake {
    pub fn by_hand(t: std::rc::Rc<std::cell::Cell<f64>>) -> Fake {
        Fake { hand: Some(t), ..Fake::default() }
    }
}
impl Out for Fake {
    fn open(&mut self, hz: u32) -> bool {
        (self.hz, self.all, self.at, self.held) = (hz, 0, 0.0, false);
        self.last = Some(Instant::now());
        true
    }
    fn push(&mut self, pcm: Vec<i16>) -> bool {
        self.played();
        self.all += pcm.len() as u64;
        true
    }
    fn played(&mut self) -> u64 {
        let now = Instant::now();
        let gone = match &self.hand {
            Some(h) => h.take(),
            None => self.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f64()),
        };
        if !self.held {
            // Como numa caixa de som: sem nada na fila, a conta para.
            self.at = (self.at + gone * self.hz as f64).min(self.all as f64);
        }
        self.at as u64
    }
    fn pause(&mut self, on: bool) {
        self.played();
        self.held = on;
    }
    fn close(&mut self) {
        (self.all, self.at) = (0, 0.0);
    }
}
