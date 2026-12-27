//! As miniaturas. O editor do Windows leva meio segundo por quadro; aqui o arquivo fica aberto e o
//! quadro sai direto do decodificador.
use crate::reel::{is, PHOTO};
use smooth_base::pic::Image;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub enum Eye {
    Photo(Image),
    /// `flip`: as linhas vêm de baixo para cima.
    Film { reader: IMFSourceReader, size: (u32, u32), turn: u32, flip: bool },
}
fn pair(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}
/// Cada thread que usa o decodificador chama isto antes.
pub fn start() {
    unsafe {
        let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    }
}
impl Eye {
    pub fn open(p: &Path, tall: u32) -> Result<Eye> {
        if is(p, &PHOTO) {
            let i = Image::load(p).map_err(|e| Error::new(windows::Win32::Foundation::E_FAIL, e))?;
            let w = (i.w as f64 * tall as f64 / i.h.max(1) as f64).round().max(1.0) as u32;
            return Ok(Eye::Photo(i.resize(w, tall)?));
        }
        unsafe {
            let mut a = None;
            MFCreateAttributes(&mut a, 1)?;
            let a = a.ok_or_else(Error::empty)?;
            a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(p), &a)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let turn = reader.GetNativeMediaType(VIDEO, 0)?.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO, None, &t)?;
            let now = reader.GetCurrentMediaType(VIDEO)?;
            let size = pair(now.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let flip = now.GetUINT32(&MF_MT_DEFAULT_STRIDE).is_ok_and(|s| (s as i32) < 0);
            Ok(Eye::Film { reader, size, turn, flip })
        }
    }
    /// O quadro perto de `at`, já em pé e com `tall` de altura.
    pub fn frame(&self, at: f64, tall: u32) -> Result<Image> {
        let (reader, (w, h), turn, flip) = match self {
            Eye::Photo(i) => return Ok(Image { w: i.w, h: i.h, px: i.px.clone() }),
            Eye::Film { reader, size, turn, flip } => (reader, *size, *turn, flip),
        };
        let want = (at * 1e7) as i64;
        let sample = unsafe {
            reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(want))?;
            // O salto cai no quadro inteiro anterior; daí anda até o pedido, sem demorar demais.
            let (begun, mut last) = (Instant::now(), None);
            for _ in 0..600 {
                let (mut flags, mut time, mut s) = (0u32, 0i64, None);
                reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut s))?;
                let done = s.is_some() && (time >= want || begun.elapsed() > Duration::from_millis(60));
                last = s.or(last);
                if done || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
            last.ok_or_else(Error::empty)?
        };
        let mut px = vec![255u8; w as usize * h as usize * 4];
        unsafe {
            let b = sample.ConvertToContiguousBuffer()?;
            let (mut from, mut n) = (std::ptr::null_mut(), 0);
            b.Lock(&mut from, None, Some(&mut n))?;
            let (row, n) = (w as usize * 4, n as usize);
            if n >= px.len() {
                let all = std::slice::from_raw_parts(from, px.len());
                for (y, to) in px.chunks_mut(row).enumerate() {
                    let y = if *flip { h as usize - 1 - y } else { y };
                    to.copy_from_slice(&all[y * row..][..row]);
                }
            }
            b.Unlock()?;
            if n < px.len() {
                return Err(Error::empty());
            }
        }
        // O quarto byte vem sem valor.
        px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        let i = Image { w, h, px };
        let up = turn % 180 == 0;
        let (iw, ih) = if up { ((w * tall / h.max(1)).max(1), tall) } else { (tall, (h * tall / w.max(1)).max(1)) };
        let mut i = i.resize(iw, ih)?;
        for _ in 0..turn / 90 % 4 {
            i = i.turn(true);
        }
        Ok(i)
    }
}
