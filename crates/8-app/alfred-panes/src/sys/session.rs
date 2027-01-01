//! Плеер для самой Windows: клавиши наушников и клавиатуры, карточка у регулятора громкости.
//!
//! Через неё же работают «пауза» и «дальше», которые Альфред говорит любому плееру, поэтому свой
//! плеер слушается тех же слов без особого пути.

use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs as Moved,
    SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
    SystemMediaTransportControlsTimelineProperties as Timeline,
};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Ref, factory};

use super::{Bell, Result, What, Window};
use crate::player::Do;

/// Карточка плеера в Windows.
pub(crate) struct Session {
    controls: Controls,
    pressed: Receiver<Do>,
}

impl Session {
    /// Завести карточку для этого окна.
    pub(crate) fn new(window: &Window, bell: &Bell) -> Result<Self> {
        const WHAT: &str = "клавиши плеера";
        let (tx, pressed) = channel();
        let maker = factory::<Controls, ISystemMediaTransportControlsInterop>().what(WHAT)?;
        // SAFETY: окно своё и живо; карточка закрывается раньше него.
        let controls: Controls = unsafe { maker.GetForWindow(window.handle()) }.what(WHAT)?;
        ready(&controls, &tx, bell).what(WHAT)?;
        Ok(Self { controls, pressed })
    }

    /// Что нажали с прошлого раза.
    pub(crate) fn take(&self) -> impl Iterator<Item = Do> + '_ {
        self.pressed.try_iter()
    }

    /// Играет или стоит.
    pub(crate) fn status(&self, on: bool) {
        let now = if on {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        let _ = self.controls.SetPlaybackStatus(now);
    }

    /// Что играет. Отказ не важен: карточка покажет прежнее, а плеер работает и без неё.
    pub(crate) fn name(&self, title: &str, author: &str) {
        let _ = named(&self.controls, title, author);
    }

    /// Где мы в записи.
    pub(crate) fn place(&self, at: f32, secs: f32) {
        let _ = placed(&self.controls, at, secs);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        let _ = self.controls.SetIsEnabled(false);
    }
}

fn ready(controls: &Controls, tx: &Sender<Do>, bell: &Bell) -> windows::core::Result<()> {
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsNextEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;
    controls.SetIsFastForwardEnabled(true)?;
    controls.SetIsRewindEnabled(true)?;
    let (say, ring) = (tx.clone(), bell.clone());
    controls.ButtonPressed(&TypedEventHandler::new(move |_, args: Ref<'_, Pressed>| {
        let button = args.ok()?.Button()?;
        if let Some(what) = meant(button) {
            let _ = say.send(what);
            ring.ring();
        }
        Ok(())
    }))?;
    let (say, ring) = (tx.clone(), bell.clone());
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
        move |_, args: Ref<'_, Moved>| {
            let asked = args.ok()?.RequestedPlaybackPosition()?;
            let _ = say.send(Do::Seek(asked.duration as f32 / 1e7));
            ring.ring();
            Ok(())
        },
    ))?;
    controls.SetIsEnabled(true)
}

fn meant(button: Button) -> Option<Do> {
    const JUMP: f32 = 15.0;
    Some(match button {
        Button::Play => Do::Play,
        Button::Pause | Button::Stop => Do::Pause,
        Button::Next => Do::Next,
        Button::Previous => Do::Back,
        Button::FastForward => Do::By(JUMP),
        Button::Rewind => Do::By(-JUMP),
        _ => return None,
    })
}

fn named(controls: &Controls, title: &str, author: &str) -> windows::core::Result<()> {
    let card = controls.DisplayUpdater()?;
    card.SetType(MediaPlaybackType::Music)?;
    let words = card.MusicProperties()?;
    words.SetTitle(&HSTRING::from(title))?;
    words.SetArtist(&HSTRING::from(author))?;
    card.Update()
}

fn placed(controls: &Controls, at: f32, secs: f32) -> windows::core::Result<()> {
    let span = |secs: f32| TimeSpan {
        duration: (f64::from(secs) * 1e7) as i64,
    };
    let line = Timeline::new()?;
    line.SetStartTime(span(0.0))?;
    line.SetMinSeekTime(span(0.0))?;
    line.SetEndTime(span(secs))?;
    line.SetMaxSeekTime(span(secs))?;
    line.SetPosition(span(at.min(secs)))?;
    controls.UpdateTimelineProperties(&line)
}
