//! Микрофон для других программ: звонка, записи, браузера.
//!
//! Выключать само устройство нельзя: вместе со всеми оглох бы Альфред, и «включи микрофон» он бы
//! уже не услышал. Поэтому звук снимается у каждой программы отдельно, у её сеанса записи.

use ::windows::Win32::Media::Audio::{
    AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture,
};
use ::windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use ::windows::core::Interface;

use super::{Com, Res, bounded, hr};
use crate::error::SystemError;

/// Громкость каждой чужой программы, которая открыла микрофон. COM поднят вызывающим.
fn others() -> Res<Vec<ISimpleAudioVolume>> {
    let mut all = Vec::new();
    // SAFETY: COM поднят в этом потоке; все интерфейсы живы, пока ими пользуемся, числа и
    // флаги допустимы.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(hr("CoCreateInstance"))?;
        let mics = devices
            .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            .map_err(hr("EnumAudioEndpoints"))?;
        for i in 0..mics.GetCount().map_err(hr("GetCount"))? {
            let manager: IAudioSessionManager2 = mics
                .Item(i)
                .and_then(|mic| mic.Activate(CLSCTX_ALL, None))
                .map_err(hr("Activate"))?;
            let sessions = manager
                .GetSessionEnumerator()
                .map_err(hr("GetSessionEnumerator"))?;
            for k in 0..sessions.GetCount().map_err(hr("GetCount"))? {
                // Программа могла закрыться за это время: её сеанс уже не важен.
                let Ok(control) = sessions
                    .GetSession(k)
                    .and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                let gone = control
                    .GetState()
                    .is_ok_and(|s| s == AudioSessionStateExpired);
                // Не узнали, чей сеанс: он может быть нашим, его не трогаем.
                let theirs = control
                    .GetProcessId()
                    .is_ok_and(|pid| pid != std::process::id());
                if theirs && !gone {
                    all.push(control.cast().map_err(hr("ISimpleAudioVolume"))?);
                }
            }
        }
    }
    if all.is_empty() {
        return Err(SystemError::Unavailable);
    }
    Ok(all)
}

/// Слышит ли микрофон хоть одна чужая программа. Не открыла ни одна: `Unavailable`.
pub(super) fn heard() -> Res<bool> {
    bounded(|| {
        let _com = Com::init();
        for one in others()? {
            // SAFETY: интерфейс жив, COM поднят в этом потоке.
            if !unsafe { one.GetMute() }.map_err(hr("GetMute"))?.as_bool() {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

/// Снять или вернуть звук микрофона всем чужим программам.
pub(super) fn set(on: bool) -> Res<()> {
    bounded(move || {
        let _com = Com::init();
        for one in others()? {
            // SAFETY: интерфейс жив; контекст событий пуст.
            unsafe { one.SetMute(!on, std::ptr::null()) }.map_err(hr("SetMute"))?;
        }
        Ok(())
    })
}
