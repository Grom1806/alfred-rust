//! Логика настроек поверх трейта `Os`: прежнее значение, запись, проверка чтением, откат.
//! Ничего Windows-специфичного: на Linux гоняется с поддельной системой в тестах.

use std::path::{Path, PathBuf};

use alfred_domain::Seek;

use crate::allow::{self, RegTarget};
use crate::error::{SHORTER, SystemError};
use crate::setting::{Applied, Kind, ROLES, RadioKind, Setting, SettingValue, Undo};
use crate::sound::{OutputDevice, pick};

type Res<T> = Result<T, SystemError>;

/// Что нужно от системы. Запись в реестр идёт только через `Guarded`.
pub(crate) trait Os {
    fn reg_u32(&self, key: &str, name: &str) -> Res<Option<u32>>;
    fn reg_str(&self, key: &str, name: &str) -> Res<Option<String>>;
    /// Сырая запись; зовёт только `Guarded` после проверки белого списка.
    fn reg_set_u32(&self, key: &str, name: &str, v: u32) -> Res<()>;
    /// То же для `REG_EXPAND_SZ`.
    fn reg_set_expand(&self, key: &str, name: &str, v: &str) -> Res<()>;
    /// `WM_SETTINGCHANGE` всем окнам с областью `area`.
    fn broadcast(&self, area: &str) -> Res<()>;
    /// `SPI_SETCURSORS`.
    fn reload_cursors(&self) -> Res<()>;
    fn mouse_speed(&self) -> Res<u32>;
    fn set_mouse_speed(&self, v: u32) -> Res<()>;
    fn wallpaper(&self) -> Res<PathBuf>;
    fn set_wallpaper(&self, p: &Path) -> Res<()>;
    fn volume(&self) -> Res<u8>;
    fn set_volume(&self, v: u8) -> Res<()>;
    fn muted(&self) -> Res<bool>;
    fn set_muted(&self, m: bool) -> Res<()>;
    /// Играет ли плеер хозяина.
    fn playing(&self) -> Res<bool>;
    fn set_playing(&self, on: bool) -> Res<()>;
    /// Название того, что играет.
    fn track(&self) -> Res<String>;
    fn skip(&self, next: bool) -> Res<()>;
    /// На какой секунде плеер.
    fn place(&self) -> Res<u32>;
    /// Перемотать. Секунда, где плеер стоял, и та, где он, по его же словам, встал.
    fn seek(&self, to: Seek) -> Res<(u32, u32)>;
    /// Нынешнее устройство вывода.
    fn output(&self) -> Res<String>;
    fn outputs(&self) -> Res<Vec<OutputDevice>>;
    fn set_output(&self, id: &str) -> Res<()>;
    /// Слышит ли микрофон хоть одна программа, кроме самого Альфреда.
    fn mic(&self) -> Res<bool>;
    fn set_mic(&self, on: bool) -> Res<()>;
    /// Включён ли радиомодуль.
    fn radio(&self, which: RadioKind) -> Res<bool>;
    fn set_radio(&self, which: RadioKind, on: bool) -> Res<()>;
    /// Яркость внешнего монитора, проценты.
    fn brightness(&self) -> Res<u8>;
    fn set_brightness(&self, v: u8) -> Res<()>;
    /// Есть ли файл (с раскрытием `%SystemRoot%`).
    fn file_exists(&self, p: &str) -> bool;
}

/// Единственный путь записи в реестр: пускает только цели из белого списка.
pub(crate) struct Guarded<'a, O: Os>(pub(crate) &'a O);

impl<O: Os> Guarded<'_, O> {
    fn check(t: &RegTarget, name: &str) -> Res<()> {
        let ok = allow::is_allowed(t.key, name) && allow::ALLOWED.contains(t);
        if ok {
            Ok(())
        } else {
            Err(SystemError::Forbidden(t.key))
        }
    }
    pub(crate) fn set_u32(&self, t: &RegTarget, name: &str, v: u32) -> Res<()> {
        Self::check(t, name)?;
        self.0.reg_set_u32(t.key, name, v)
    }
    pub(crate) fn set_expand(&self, t: &RegTarget, name: &str, v: &str) -> Res<()> {
        Self::check(t, name)?;
        self.0.reg_set_expand(t.key, name, v)
    }
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Читает текущее значение.
pub(crate) fn read<O: Os>(os: &O, kind: Kind) -> Res<SettingValue> {
    Ok(match kind {
        Kind::DarkMode => {
            let dark = |t: &RegTarget| {
                os.reg_u32(t.key, t.name.unwrap_or_default())
                    .map(|v| v == Some(0))
            };
            SettingValue::Dark {
                apps: dark(&allow::APPS_LIGHT)?,
                system: dark(&allow::SYSTEM_LIGHT)?,
            }
        }
        Kind::Cursors => SettingValue::Cursors(
            ROLES
                .iter()
                .map(|(role, _)| {
                    let v = os.reg_str(allow::CURSORS.key, role)?.unwrap_or_default();
                    Ok(((*role).to_owned(), v))
                })
                .collect::<Res<Vec<_>>>()?,
        ),
        Kind::CursorSize => SettingValue::Number(
            os.reg_u32(allow::CURSOR_SIZE.key, "CursorSize")?
                .unwrap_or(1),
        ),
        Kind::TextScale => SettingValue::Number(
            os.reg_u32(allow::TEXT_SCALE.key, "TextScaleFactor")?
                .unwrap_or(100),
        ),
        Kind::MouseSpeed => SettingValue::Number(os.mouse_speed()?),
        Kind::Wallpaper => SettingValue::Path(os.wallpaper()?),
        Kind::Volume => SettingValue::Percent(os.volume()?),
        Kind::Mute => SettingValue::Bool(os.muted()?),
        Kind::Playing => SettingValue::Bool(os.playing()?),
        Kind::Track => SettingValue::Id(os.track()?),
        Kind::Place => SettingValue::Number(os.place()?),
        Kind::Output => SettingValue::Id(os.output()?),
        Kind::Mic => SettingValue::Bool(os.mic()?),
        Kind::Wifi => SettingValue::Bool(os.radio(RadioKind::Wifi)?),
        Kind::Bluetooth => SettingValue::Bool(os.radio(RadioKind::Bluetooth)?),
        Kind::Brightness => SettingValue::Percent(os.brightness()?),
    })
}

fn write<O: Os>(os: &O, kind: Kind, v: &SettingValue) -> Res<()> {
    let g = Guarded(os);
    match (kind, v) {
        (Kind::DarkMode, SettingValue::Dark { apps, system }) => {
            g.set_u32(&allow::APPS_LIGHT, "AppsUseLightTheme", u32::from(!apps))?;
            g.set_u32(
                &allow::SYSTEM_LIGHT,
                "SystemUsesLightTheme",
                u32::from(!system),
            )?;
            os.broadcast("ImmersiveColorSet")
        }
        (Kind::Cursors, SettingValue::Cursors(entries)) => {
            for (role, value) in entries {
                if !ROLES.iter().any(|(r, _)| r == role) {
                    return Err(SystemError::BadUndo);
                }
                g.set_expand(&allow::CURSORS, role, value)?;
            }
            os.reload_cursors()
        }
        (Kind::CursorSize, SettingValue::Number(n)) => {
            g.set_u32(&allow::CURSOR_SIZE, "CursorSize", *n)?;
            os.reload_cursors()
        }
        (Kind::TextScale, SettingValue::Number(n)) => {
            g.set_u32(&allow::TEXT_SCALE, "TextScaleFactor", *n)?;
            os.broadcast("WindowMetrics")
        }
        (Kind::MouseSpeed, SettingValue::Number(n)) => os.set_mouse_speed(*n),
        (Kind::Wallpaper, SettingValue::Path(p)) => os.set_wallpaper(p),
        (Kind::Volume, SettingValue::Percent(p)) => os.set_volume(*p),
        (Kind::Mute, SettingValue::Bool(m)) => os.set_muted(*m),
        (Kind::Playing, SettingValue::Bool(on)) => os.set_playing(*on),
        (Kind::Output, SettingValue::Id(id)) => os.set_output(id),
        (Kind::Mic, SettingValue::Bool(on)) => os.set_mic(*on),
        (Kind::Wifi, SettingValue::Bool(on)) => os.set_radio(RadioKind::Wifi, *on),
        (Kind::Bluetooth, SettingValue::Bool(on)) => os.set_radio(RadioKind::Bluetooth, *on),
        (Kind::Brightness, SettingValue::Percent(p)) => os.set_brightness(*p),
        _ => Err(SystemError::BadUndo),
    }
}

/// Совпадение после записи. Громкость: шаг устройства бывает грубее процента, допуск ±1.
fn same(want: &SettingValue, got: &SettingValue) -> bool {
    match (want, got) {
        (SettingValue::Path(a), SettingValue::Path(b)) => norm(a) == norm(b),
        (SettingValue::Percent(a), SettingValue::Percent(b)) => a.abs_diff(*b) <= 1,
        (SettingValue::Cursors(a), SettingValue::Cursors(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| x.0 == y.0 && x.1.eq_ignore_ascii_case(&y.1))
        }
        _ => want == got,
    }
}

/// Сколько раз сверяем радиомодуль, плеер и яркость после записи и через сколько мс: они меняются не
/// мгновенно, и первое чтение может показать прежнее.
const SETTLE_TRIES: u32 = 4;
const SETTLE_MS: u64 = 150;

fn set_verified<O: Os>(os: &O, kind: Kind, want: &SettingValue) -> Res<SettingValue> {
    write(os, kind, want)?;
    let slow = matches!(
        kind,
        Kind::Wifi | Kind::Bluetooth | Kind::Brightness | Kind::Playing | Kind::Output
    );
    let mut tries = if slow { SETTLE_TRIES } else { 1 };
    loop {
        let now = read(os, kind)?;
        if same(want, &now) {
            return Ok(now);
        }
        tries -= 1;
        if tries == 0 {
            return Err(SystemError::Verify("значение после записи не то"));
        }
        std::thread::sleep(std::time::Duration::from_millis(SETTLE_MS));
    }
}

/// Сколько раз смотрим, сменилось ли название: следующее видео сначала грузится.
const SKIP_TRIES: u32 = 14;

/// Следующее в плеере. Доказательство одно: название стало другим.
fn skip<O: Os>(os: &O, next: bool) -> Res<Applied> {
    let before = os.track()?;
    os.skip(next)?;
    for _ in 0..SKIP_TRIES {
        let now = os.track()?;
        if now != before && !now.is_empty() {
            let (previous, now) = (SettingValue::Id(before), SettingValue::Id(now));
            return Ok(Applied {
                undo: Undo {
                    kind: Kind::Track,
                    previous: previous.clone(),
                    set: now.clone(),
                },
                previous,
                now,
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(SETTLE_MS));
    }
    Err(SystemError::Verify("название в плеере не сменилось"))
}

/// Столько секунд до конца не трогаем: на самом конце сайт сам включил бы следующее.
const TAIL: u32 = 3;

/// Куда встать, если плеер на секунде `at`, а всего их `end`. Просьба «на пятую минуту» точная, и
/// за концом её выполнить нечем; «на минуту вперёд» останавливается перед концом.
pub(crate) fn seek_target(to: Seek, at: u32, end: u32) -> Res<u32> {
    match to {
        Seek::To(place) if place < end => Ok(place),
        Seek::To(_) => Err(SystemError::Invalid(SHORTER)),
        Seek::Share(part) => Ok(u32::try_from(u64::from(end) * u64::from(part) / 100)
            .unwrap_or(end)
            .min(end.saturating_sub(TAIL))),
        Seek::By(by) => Ok(at
            .saturating_add_signed(by)
            .min(end.saturating_sub(TAIL).max(at))),
    }
}

/// Перемотка. Где плеер встал, говорит он сам.
fn seek<O: Os>(os: &O, to: Seek) -> Res<Applied> {
    let (was, is) = os.seek(to)?;
    let (previous, now) = (SettingValue::Number(was), SettingValue::Number(is));
    Ok(Applied {
        undo: Undo {
            kind: Kind::Place,
            previous: previous.clone(),
            set: now.clone(),
        },
        previous,
        now,
    })
}

/// Применяет настройку: прежнее значение, запись, проверка чтением.
pub(crate) fn apply<O: Os>(os: &O, s: &Setting) -> Res<Applied> {
    s.validate()?;
    if let Setting::Wallpaper(p) = s
        && !os.file_exists(&p.to_string_lossy())
    {
        return Err(SystemError::Invalid("файла обоев нет"));
    }
    let want = match s {
        Setting::Track(next) => return skip(os, *next),
        Setting::Seek(to) => return seek(os, *to),
        Setting::Output(out) => SettingValue::Id(pick(*out, &os.output()?, os.outputs()?)?),
        _ => s
            .value()
            .ok_or(SystemError::Invalid("значение неизвестно"))?,
    };
    if let SettingValue::Cursors(entries) = &want
        && entries.iter().any(|(_, f)| !os.file_exists(f))
    {
        return Err(SystemError::Invalid(
            "файлов этой схемы курсоров нет в системе",
        ));
    }
    let kind = s.kind();
    let previous = read(os, kind)?;
    let now = set_verified(os, kind, &want)?;
    Ok(Applied {
        undo: Undo {
            kind,
            previous: previous.clone(),
            set: now.clone(),
        },
        previous,
        now,
    })
}

/// Возвращает как было. Откат сам тоже откатываем: в `undo` лежит то, что стояло перед ним.
pub(crate) fn undo<O: Os>(os: &O, u: &Undo) -> Res<Applied> {
    // Видео с тех пор ушло дальше само, это не чужая правка: мотаем на столько же обратно.
    if let (Kind::Place, SettingValue::Number(was), SettingValue::Number(set)) =
        (u.kind, &u.previous, &u.set)
    {
        let by = i32::try_from(i64::from(*was) - i64::from(*set));
        return seek(os, Seek::By(by.map_err(|_| SystemError::BadUndo)?));
    }
    let before = read(os, u.kind)?;
    if !same(&u.set, &before) {
        return Err(SystemError::Changed);
    }
    let now = set_verified(os, u.kind, &u.previous)?;
    Ok(Applied {
        undo: Undo {
            kind: u.kind,
            previous: before.clone(),
            set: now.clone(),
        },
        previous: before,
        now,
    })
}

#[cfg(test)]
mod tests;
