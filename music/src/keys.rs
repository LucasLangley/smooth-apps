//! As teclas de música do teclado, o painel do Windows e a barra do Smooth.
use super::data::Item;
use super::lyrics::{bare, together};
use super::pics::sized;
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::*;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Play(bool),
    Next,
    Back,
    Seek(f64),
}
pub struct Keys(SystemMediaTransportControls);
fn span(s: f64) -> TimeSpan {
    TimeSpan { Duration: (s.max(0.0) * 1e7) as i64 }
}
impl Keys {
    pub fn new(h: HWND, tell: impl Fn(Press) + Send + Sync + Clone + 'static) -> Result<Keys> {
        let c: SystemMediaTransportControls = unsafe { factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(h)? };
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsNextEnabled(true)?;
        c.SetIsPreviousEnabled(true)?;
        c.SetIsEnabled(false)?;
        let t = tell.clone();
        c.ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, SystemMediaTransportControlsButtonPressedEventArgs>::new(move |_, a| {
            match a.as_ref().map(|a| a.Button()) {
                Some(Ok(SystemMediaTransportControlsButton::Play)) => t(Press::Play(true)),
                Some(Ok(SystemMediaTransportControlsButton::Pause | SystemMediaTransportControlsButton::Stop)) => t(Press::Play(false)),
                Some(Ok(SystemMediaTransportControlsButton::Next)) => t(Press::Next),
                Some(Ok(SystemMediaTransportControlsButton::Previous)) => t(Press::Back),
                _ => {}
            }
            Ok(())
        }))?;
        c.PlaybackPositionChangeRequested(&TypedEventHandler::<SystemMediaTransportControls, PlaybackPositionChangeRequestedEventArgs>::new(move |_, a| {
            if let Some(Ok(p)) = a.as_ref().map(|a| a.RequestedPlaybackPosition()) {
                tell(Press::Seek(p.Duration as f64 / 1e7));
            }
            Ok(())
        }))?;
        Ok(Keys(c))
    }
    pub fn song(&self, i: &Item) -> Result<()> {
        self.0.SetIsEnabled(!cfg!(any(debug_assertions, feature = "teste")))?;
        let u = self.0.DisplayUpdater()?;
        u.ClearAll()?;
        u.SetType(MediaPlaybackType::Music)?;
        let m = u.MusicProperties()?;
        // Escritos como nos outros tocadores: é por eles que a barra do Smooth acha a letra.
        m.SetTitle(&HSTRING::from(bare(&i.title)))?;
        m.SetArtist(&HSTRING::from(if i.who.is_empty() { i.sub.clone() } else { together(&i.who) }))?;
        if i.pic.starts_with("https://") {
            u.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&HSTRING::from(sized(&i.pic, 300)))?)?)?;
        }
        u.Update()
    }
    pub fn state(&self, on: bool, at: f64, len: f64) -> Result<()> {
        self.0.SetPlaybackStatus(if on { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        t.SetEndTime(span(len))?;
        t.SetMaxSeekTime(span(len))?;
        t.SetPosition(span(at.min(len)))?;
        self.0.UpdateTimelineProperties(&t)
    }
}
