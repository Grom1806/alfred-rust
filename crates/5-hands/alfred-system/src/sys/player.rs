//! То, что играет у хозяина: вкладка с видео, плеер. Через сеансы Windows
//! (`GlobalSystemMediaTransportControlsSessionManager`), а не клавишей: клавиша ушла бы в игру или
//! запустила бы не то, и узнать, что вышло, было бы нечем.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ::windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use alfred_domain::Seek;

use super::{Com, Res, bounded, hr};
use crate::error::SystemError;
use crate::ops::seek_target;

fn status(s: &Session) -> Option<Status> {
    s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).ok()
}

fn plays(s: &Session) -> bool {
    status(s) == Some(Status::Playing)
}

/// Все сеансы, тот, который Windows считает главным, первым.
fn sessions() -> Res<Vec<Session>> {
    let manager = Manager::RequestAsync()
        .and_then(|op| op.join())
        .map_err(hr("MediaSessionManager"))?;
    let mut all: Vec<Session> = manager.GetCurrentSession().into_iter().collect();
    all.extend(manager.GetSessions().map_err(hr("GetSessions"))?);
    if all.is_empty() {
        return Err(SystemError::Unavailable);
    }
    Ok(all)
}

fn agreed(answer: ::windows::core::Result<bool>, call: &'static str) -> Res<()> {
    if answer.map_err(hr(call))? {
        Ok(())
    } else {
        Err(SystemError::Verify("плеер отказал"))
    }
}

/// Играет ли что-нибудь. Нет ни одного плеера: `Unavailable`.
pub(super) fn playing() -> Res<bool> {
    bounded(|| {
        let _com = Com::init();
        Ok(sessions()?.iter().any(plays))
    })
}

/// Остановить всё, что играет, или продолжить остановленное.
pub(super) fn set_playing(on: bool) -> Res<()> {
    bounded(move || {
        let _com = Com::init();
        let all = sessions()?;
        if !on {
            for s in all.iter().filter(|s| plays(s)) {
                // Ответ не важен: главный сеанс стоит в списке дважды и второй раз откажет, а
                // замолчало ли, вызывающий читает сам.
                let _ = s.TryPauseAsync().and_then(|op| op.join());
            }
            return Ok(());
        }
        if all.iter().any(plays) {
            return Ok(());
        }
        let Some(paused) = all.iter().find(|s| status(s) == Some(Status::Paused)) else {
            return Err(SystemError::Unavailable);
        };
        agreed(
            paused.TryPlayAsync().and_then(|op| op.join()),
            "TryPlayAsync",
        )
    })
}

/// Играющий сеанс, иначе главный.
fn chosen() -> Res<Session> {
    let mut all = sessions()?;
    let at = all.iter().position(plays).unwrap_or(0);
    Ok(all.swap_remove(at))
}

/// Название того, что играет. Нужно только сравнить до и после, дальше не уходит.
pub(super) fn track() -> Res<String> {
    bounded(|| {
        let _com = Com::init();
        chosen()?
            .TryGetMediaPropertiesAsync()
            .and_then(|op| op.join())
            .and_then(|p| p.Title())
            .map(|t| t.to_string_lossy())
            .map_err(hr("TryGetMediaPropertiesAsync"))
    })
}

/// Следующее или предыдущее в списке плеера.
pub(super) fn skip(next: bool) -> Res<()> {
    bounded(move || {
        let _com = Com::init();
        let s = chosen()?;
        let answer = if next {
            s.TrySkipNextAsync()
        } else {
            s.TrySkipPreviousAsync()
        };
        agreed(answer.and_then(|op| op.join()), "TrySkipAsync")
    })
}

/// Место в том, что играет: секунда, сколько их всего и насколько это точно.
struct Place {
    at: u32,
    end: u32,
    /// Плеер стоит, недавно сказал о себе или играет с обычной скоростью.
    sure: bool,
    /// Когда плеер говорил о себе, мс от 1970 года.
    told: i64,
}

/// Дольше этого слова плеера уже не свежие.
const FRESH_MS: i64 = 2_000;
/// Сколько раз спрашиваем плеер, где он, и через сколько: на паузе ответ почти сразу, а после
/// перемотки видео сначала догружается.
const PAUSE_TRIES: u32 = 8;
const SEEK_TRIES: u32 = 28;
const ASK_EVERY: Duration = Duration::from_millis(75);
/// На столько секунд плеер встаёт мимо просьбы: видео перематывается по ключевым кадрам.
const SLACK: u32 = 3;
/// Единиц Windows в секунде: они по 100 нс.
const TICKS: i64 = 10_000_000;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

fn usual_speed(s: &Session) -> bool {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackRate())
        .and_then(|r| r.Value())
        .is_ok_and(|rate| (rate - 1.0).abs() < 0.01)
}

/// Где плеер. Пока он играет, о себе говорит редко, и прошедшее с тех пор прибавляем мы.
fn place_of(s: &Session) -> Res<Place> {
    const CALL: &str = "GetTimelineProperties";
    let line = s.GetTimelineProperties().map_err(hr(CALL))?;
    let at = line.Position().map_err(hr(CALL))?.whole_millis();
    let end = line.MaxSeekTime().map_err(hr(CALL))?.whole_millis();
    let told = line.LastUpdatedTime().map_err(hr(CALL))?.unix_millis();
    if end <= 0 {
        return Err(SystemError::Unavailable);
    }
    let gone = if plays(s) {
        now_ms().saturating_sub(told).max(0)
    } else {
        0
    };
    let secs = |ms: i64| u32::try_from(ms.max(0) / 1_000).unwrap_or(u32::MAX);
    Ok(Place {
        at: secs(at.saturating_add(gone).min(end)),
        end: secs(end),
        sure: gone <= FRESH_MS || usual_speed(s),
        told,
    })
}

/// На какой секунде плеер, насколько это видно со стороны.
pub(super) fn place() -> Res<u32> {
    bounded(|| {
        let _com = Com::init();
        Ok(place_of(&chosen()?)?.at)
    })
}

/// Точное место и надо ли потом продолжить. Ускоренное видео ушло дальше, чем прошло времени, а
/// скорость называют не все плееры, поэтому на миг ставим его на паузу: тогда он говорит о себе сам.
fn exact(s: &Session) -> Res<(Place, bool)> {
    let guess = place_of(s)?;
    if guess.sure || !matches!(s.TryPauseAsync().and_then(|op| op.join()), Ok(true)) {
        return Ok((guess, false));
    }
    for _ in 0..PAUSE_TRIES {
        std::thread::sleep(ASK_EVERY);
        if let Ok(place) = place_of(s)
            && place.told != guess.told
            && !plays(s)
        {
            return Ok((place, true));
        }
    }
    Ok((guess, true))
}

/// Встать на секунду `to`; ответ говорит, где плеер на самом деле.
fn stand_at(s: &Session, to: u32) -> Res<u32> {
    agreed(
        s.TryChangePlaybackPositionAsync(i64::from(to) * TICKS)
            .and_then(|op| op.join()),
        "TryChangePlaybackPositionAsync",
    )?;
    for _ in 0..SEEK_TRIES {
        std::thread::sleep(ASK_EVERY);
        let at = place_of(s)?.at;
        if at.abs_diff(to) <= SLACK {
            return Ok(at);
        }
    }
    Err(SystemError::Verify("плеер не подтвердил новое место"))
}

/// Перемотать то, что играет. Обе секунды, прежняя и новая, со слов плеера. Названное место
/// («включи с пятой минуты») с него и продолжается, а «чуть назад» паузу не снимает.
pub(super) fn seek(to: Seek) -> Res<(u32, u32)> {
    bounded(move || {
        let _com = Com::init();
        let s = chosen()?;
        let named = !matches!(to, Seek::By(_));
        let (was, held) = if named {
            (place_of(&s)?, false)
        } else {
            exact(&s)?
        };
        let moved = seek_target(to, was.at, was.end).and_then(|to| stand_at(&s, to));
        // Свою паузу снимаем всегда, хозяйскую только ради места, которое он назвал.
        if held || (named && moved.is_ok() && !plays(&s)) {
            agreed(s.TryPlayAsync().and_then(|op| op.join()), "TryPlayAsync")?;
        }
        Ok((was.at, moved?))
    })
}
