//! O toque: três notas suaves que se repetem, feitas aqui mesmo.
use std::f32::consts::TAU;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::*;

const RATE: u32 = 44_100;
fn tune(notes: &[(f32, f32)], long: f32, volume: f32) -> Vec<u8> {
    let n = (long * RATE as f32) as usize;
    let mut s = vec![0f32; n];
    for (at, hz) in notes {
        let from = (at * RATE as f32) as usize;
        for (i, v) in s[from.min(n)..].iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            // Ataque curto e queda longa, como um sino pequeno.
            let e = (t * 90.0).min(1.0) * (-t * 3.2).exp();
            *v += e * ((TAU * hz * t).sin() + 0.35 * (TAU * hz * 2.0 * t).sin() * (-t * 4.0).exp() + 0.12 * (TAU * hz * 3.01 * t).sin() * (-t * 8.0).exp());
        }
    }
    let top = s.iter().fold(0.01f32, |a, b| a.max(b.abs()));
    // O fim some de leve, para emendar no começo sem estalo.
    let tail = RATE as usize / 20;
    let pcm: Vec<u8> = s.iter().enumerate().flat_map(|(i, v)| ((v / top * volume * ((n - i) as f32 / tail as f32).min(1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut w = Vec::with_capacity(pcm.len() + 44);
    w.extend(b"RIFF");
    w.extend((36 + pcm.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((pcm.len() as u32).to_le_bytes());
    w.extend(pcm);
    w
}
/// Toca até mandar parar.
pub fn start(alarm: bool) -> bool {
    static ALARM: OnceLock<Vec<u8>> = OnceLock::new();
    static TIMER: OnceLock<Vec<u8>> = OnceLock::new();
    // Nas versões de teste, toca em silêncio.
    let v = if cfg!(debug_assertions) { 0.0 } else { 0.6 };
    let w = if alarm {
        ALARM.get_or_init(|| tune(&[(0.0, 523.25), (0.22, 659.25), (0.44, 783.99), (0.9, 659.25), (1.12, 783.99), (1.34, 1046.5)], 2.8, v))
    } else {
        TIMER.get_or_init(|| tune(&[(0.0, 880.0), (0.16, 1174.66), (0.55, 880.0), (0.71, 1174.66)], 1.9, v))
    };
    unsafe { PlaySoundW(PCWSTR(w.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_LOOP | SND_NODEFAULT).as_bool() }
}
pub fn stop() {
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn som_inteiro_sem_estouro() {
        let w = super::tune(&[(0.0, 440.0), (0.1, 660.0)], 0.5, 0.6);
        assert_eq!(w.len(), 44 + 22050 * 2);
        let s: Vec<i16> = w[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        let top = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!((19000..=19700).contains(&top), "{top}");
        assert!(s[0].abs() < 50 && s.last().unwrap().abs() < 50);
    }
}
