//! Тонкий слой над Win32 для системных настроек. Второе (после `alfred-windows/src/sys`) место с `unsafe`.
//! Каждый блок объясняет, почему он безопасен. Файл проверен только типами (облачная Linux-сборка).

#![allow(unsafe_code)]

mod mic;
mod output;
mod player;

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use ::windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind as WinRadio, RadioState};
use ::windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use ::windows::Win32::Foundation::POINT;
use ::windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WIN32_ERROR, WPARAM,
};
use ::windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use ::windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use ::windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use ::windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
    REG_ROUTINE_FLAGS, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_GETDESKWALLPAPER, SPI_GETMOUSESPEED, SPI_SETCURSORS,
    SPI_SETDESKWALLPAPER, SPI_SETMOUSESPEED, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageTimeoutW, SystemParametersInfoW,
    WM_SETTINGCHANGE,
};
use ::windows::core::{HRESULT, PCWSTR};

use alfred_domain::Seek;

use crate::error::SystemError;
use crate::ops::Os;
use crate::setting::RadioKind;
use crate::sound::OutputDevice;

type Res<T> = Result<T, SystemError>;

/// Настоящая Windows.
pub(crate) struct WinOs;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win32(call: &'static str, e: WIN32_ERROR) -> SystemError {
    SystemError::Os {
        call,
        code: i32::try_from(e.0).unwrap_or(i32::MAX),
    }
}

fn hr(call: &'static str) -> impl Fn(::windows::core::Error) -> SystemError {
    move |e| SystemError::Os {
        call,
        code: e.code().0,
    }
}

/// Закрывает раздел реестра при выходе.
struct KeyGuard(HKEY);
impl Drop for KeyGuard {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен от `RegCreateKeyExW` и закрывается ровно один раз.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// COM на время вызова: поднимаем и опускаем только если подняли мы.
struct Com(bool);
impl Com {
    fn init() -> Self {
        // SAFETY: параметры допустимы; результат различает «поднято нами» и «уже поднято иначе».
        let r: HRESULT = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK и S_FALSE требуют парного CoUninitialize; ошибка (в т.ч. смена режима) — нет.
        Self(r.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: парный вызов к успешному `CoInitializeEx` этого же потока.
            unsafe { CoUninitialize() };
        }
    }
}

fn endpoint() -> Res<(Com, IAudioEndpointVolume)> {
    let com = Com::init();
    // SAFETY: COM поднят в этом потоке; класс и контекст допустимы.
    let en: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(hr("CoCreateInstance"))?;
    // SAFETY: перечислитель жив; роль и поток — допустимые значения.
    let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(hr("GetDefaultAudioEndpoint"))?;
    // SAFETY: `Activate` для интерфейса громкости без параметров активации.
    let vol: IAudioEndpointVolume =
        unsafe { dev.Activate(CLSCTX_ALL, None) }.map_err(hr("Activate"))?;
    Ok((com, vol))
}

/// Ответ системы на просьбу к радиомодулю.
fn access(status: RadioAccessStatus) -> Res<()> {
    if status == RadioAccessStatus::Allowed {
        Ok(())
    } else {
        Err(SystemError::Os {
            call: "Radio access",
            code: status.0,
        })
    }
}

/// Сколько ждём радиомодуль и плеер: зависший драйвер не должен держать ход.
const RADIO_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

/// Выполнить в своём потоке с пределом ожидания; зависший поток остаётся в фоне.
fn bounded<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(RADIO_WAIT)
        .unwrap_or(Err(SystemError::Verify("устройство не ответило вовремя")))
}

/// Радиомодуль нужного вида: документированный `Windows.Devices.Radios`. Нет модуля - `Unavailable`.
fn find_radio(which: RadioKind) -> Res<(Com, Radio)> {
    let com = Com::init();
    access(
        Radio::RequestAccessAsync()
            .and_then(|op| op.join())
            .map_err(hr("Radio::RequestAccessAsync"))?,
    )?;
    let want = match which {
        RadioKind::Wifi => WinRadio::WiFi,
        RadioKind::Bluetooth => WinRadio::Bluetooth,
    };
    let all = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(hr("Radio::GetRadiosAsync"))?;
    for r in all {
        if r.Kind().map_err(hr("Radio::Kind"))? == want {
            return Ok((com, r));
        }
    }
    Err(SystemError::Unavailable)
}

/// Физические мониторы основного экрана для DDC/CI; закрываются при выходе.
struct Monitors(Vec<PHYSICAL_MONITOR>);

impl Monitors {
    fn primary() -> Res<Self> {
        // SAFETY: точка (0,0) допустима; `MONITOR_DEFAULTTOPRIMARY` всегда даёт экран.
        let mon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        let mut n = 0_u32;
        // SAFETY: `n` - место для результата.
        unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(mon, &raw mut n) }
            .map_err(hr("GetNumberOfPhysicalMonitorsFromHMONITOR"))?;
        if n == 0 {
            return Err(SystemError::Unavailable);
        }
        let mut list = vec![PHYSICAL_MONITOR::default(); n as usize];
        // SAFETY: срез нужной длины; монитор жив.
        unsafe { GetPhysicalMonitorsFromHMONITOR(mon, &mut list) }
            .map_err(hr("GetPhysicalMonitorsFromHMONITOR"))?;
        Ok(Self(list))
    }

    fn first(&self) -> Res<::windows::Win32::Foundation::HANDLE> {
        self.0
            .first()
            .map(|m| m.hPhysicalMonitor)
            .ok_or(SystemError::Unavailable)
    }
}

impl Drop for Monitors {
    fn drop(&mut self) {
        // SAFETY: дескрипторы получены от `GetPhysicalMonitorsFromHMONITOR` и закрываются раз.
        unsafe {
            let _ = DestroyPhysicalMonitors(&self.0);
        }
    }
}

fn get_flags(sz: bool) -> REG_ROUTINE_FLAGS {
    if sz {
        RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND
    } else {
        RRF_RT_REG_DWORD
    }
}

fn set_value(key: &str, name: &str, ty: REG_VALUE_TYPE, data: &[u8]) -> Res<()> {
    let k = wide(key);
    let n = wide(name);
    let mut h = HKEY::default();
    // SAFETY: строки оканчиваются нулём и живут до конца вызова; `h` — место для результата.
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &raw mut h,
            None,
        )
    };
    if r != ERROR_SUCCESS {
        return Err(win32("RegCreateKeyExW", r));
    }
    let _g = KeyGuard(h);
    // SAFETY: раздел открыт на запись; данные — срез нужного типа.
    let r = unsafe { RegSetValueExW(h, PCWSTR(n.as_ptr()), None, ty, Some(data)) };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(win32("RegSetValueExW", r))
    }
}

fn get_value(key: &str, name: &str, sz: bool, buf: Option<&mut [u8]>, len: &mut u32) -> Res<bool> {
    let k = wide(key);
    let n = wide(name);
    let ptr = buf.map(|b| b.as_mut_ptr().cast::<c_void>());
    // SAFETY: строки с нулём; `ptr` либо пуст, либо указывает на буфер длиной `*len` байт.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            get_flags(sz),
            None,
            ptr,
            Some(len),
        )
    };
    if r == ERROR_FILE_NOT_FOUND {
        Ok(false)
    } else if r == ERROR_SUCCESS {
        Ok(true)
    } else {
        Err(win32("RegGetValueW", r))
    }
}

fn spi(
    action: ::windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_ACTION,
    ui: u32,
    pv: *mut c_void,
    flags: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    call: &'static str,
) -> Res<()> {
    // SAFETY: вызывающий передаёт `pv`, подходящий для `action` (см. места вызова).
    unsafe { SystemParametersInfoW(action, ui, Some(pv), flags) }.map_err(hr(call))
}

impl Os for WinOs {
    fn reg_u32(&self, key: &str, name: &str) -> Res<Option<u32>> {
        let mut v = [0u8; 4];
        let mut len = 4u32;
        Ok(get_value(key, name, false, Some(&mut v), &mut len)?.then(|| u32::from_ne_bytes(v)))
    }

    fn reg_str(&self, key: &str, name: &str) -> Res<Option<String>> {
        let mut len = 0u32;
        if !get_value(key, name, true, None, &mut len)? {
            return Ok(None);
        }
        let mut buf = vec![0u8; len as usize];
        if !get_value(key, name, true, Some(&mut buf), &mut len)? {
            return Ok(None);
        }
        let u: Vec<u16> = buf[..len as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_ne_bytes(*c))
            .collect();
        let end = u.iter().position(|c| *c == 0).unwrap_or(u.len());
        Ok(Some(String::from_utf16_lossy(&u[..end])))
    }

    fn reg_set_u32(&self, key: &str, name: &str, v: u32) -> Res<()> {
        set_value(key, name, REG_DWORD, &v.to_ne_bytes())
    }

    fn reg_set_expand(&self, key: &str, name: &str, v: &str) -> Res<()> {
        let bytes: Vec<u8> = wide(v).iter().flat_map(|c| c.to_ne_bytes()).collect();
        set_value(key, name, REG_EXPAND_SZ, &bytes)
    }

    fn broadcast(&self, area: &str) -> Res<()> {
        let a = wide(area);
        // SAFETY: строка с нулём живёт до возврата (рассылка синхронная); зависшие окна отсекает
        // SMTO_ABORTIFHUNG, общий предел на окно 200 мс.
        let r = unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(a.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                200,
                None,
            )
        };
        // Ноль — рассылка не удалась целиком; одно зависшее окно не ошибка.
        if r.0 == 0 {
            Err(SystemError::Os {
                call: "SendMessageTimeoutW",
                code: 0,
            })
        } else {
            Ok(())
        }
    }

    fn reload_cursors(&self) -> Res<()> {
        // SAFETY (внутри spi): для SPI_SETCURSORS uiParam = 0, pvParam = NULL.
        spi(
            SPI_SETCURSORS,
            0,
            std::ptr::null_mut(),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            "SPI_SETCURSORS",
        )
    }

    fn mouse_speed(&self) -> Res<u32> {
        let mut v = 0u32;
        // SAFETY (внутри spi): для SPI_GETMOUSESPEED pvParam указывает на UINT.
        spi(
            SPI_GETMOUSESPEED,
            0,
            (&raw mut v).cast(),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            "SPI_GETMOUSESPEED",
        )?;
        Ok(v)
    }

    fn set_mouse_speed(&self, v: u32) -> Res<()> {
        // Для SPI_SETMOUSESPEED сама скорость передаётся значением в pvParam, а не указателем.
        spi(
            SPI_SETMOUSESPEED,
            0,
            std::ptr::without_provenance_mut(v as usize),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            "SPI_SETMOUSESPEED",
        )
    }

    fn wallpaper(&self) -> Res<PathBuf> {
        let mut buf = [0u16; 260];
        // SAFETY (внутри spi): буфер на MAX_PATH символов, uiParam — его размер в символах.
        spi(
            SPI_GETDESKWALLPAPER,
            260,
            buf.as_mut_ptr().cast(),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            "SPI_GETDESKWALLPAPER",
        )?;
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Ok(PathBuf::from(String::from_utf16_lossy(&buf[..end])))
    }

    fn set_wallpaper(&self, p: &Path) -> Res<()> {
        let mut w = wide(&p.to_string_lossy());
        // SAFETY (внутри spi): pvParam — путь с нулём; система копирует его до возврата.
        spi(
            SPI_SETDESKWALLPAPER,
            0,
            w.as_mut_ptr().cast(),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            "SPI_SETDESKWALLPAPER",
        )
    }

    fn volume(&self) -> Res<u8> {
        let (_com, v) = endpoint()?;
        // SAFETY: интерфейс жив, COM поднят в этом потоке.
        let f =
            unsafe { v.GetMasterVolumeLevelScalar() }.map_err(hr("GetMasterVolumeLevelScalar"))?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok((f.clamp(0.0, 1.0) * 100.0).round() as u8)
    }

    fn set_volume(&self, v: u8) -> Res<()> {
        let (_com, ep) = endpoint()?;
        // SAFETY: интерфейс жив; уровень в 0.0..=1.0; контекст событий пуст (NULL допустим).
        unsafe { ep.SetMasterVolumeLevelScalar(f32::from(v) / 100.0, std::ptr::null()) }
            .map_err(hr("SetMasterVolumeLevelScalar"))
    }

    fn muted(&self) -> Res<bool> {
        let (_com, v) = endpoint()?;
        // SAFETY: интерфейс жив, COM поднят в этом потоке.
        unsafe { v.GetMute() }
            .map(::windows::core::BOOL::as_bool)
            .map_err(hr("GetMute"))
    }

    fn set_muted(&self, m: bool) -> Res<()> {
        let (_com, v) = endpoint()?;
        // SAFETY: интерфейс жив; контекст событий пуст.
        unsafe { v.SetMute(m, std::ptr::null()) }.map_err(hr("SetMute"))
    }

    fn playing(&self) -> Res<bool> {
        player::playing()
    }

    fn set_playing(&self, on: bool) -> Res<()> {
        player::set_playing(on)
    }

    fn track(&self) -> Res<String> {
        player::track()
    }

    fn skip(&self, next: bool) -> Res<()> {
        player::skip(next)
    }

    fn place(&self) -> Res<u32> {
        player::place()
    }

    fn seek(&self, to: Seek) -> Res<(u32, u32)> {
        player::seek(to)
    }

    fn output(&self) -> Res<String> {
        output::current()
    }

    fn outputs(&self) -> Res<Vec<OutputDevice>> {
        output::all()
    }

    fn set_output(&self, id: &str) -> Res<()> {
        output::set(id)
    }

    fn mic(&self) -> Res<bool> {
        mic::heard()
    }

    fn set_mic(&self, on: bool) -> Res<()> {
        mic::set(on)
    }

    fn radio(&self, which: RadioKind) -> Res<bool> {
        bounded(move || {
            let (_com, radio) = find_radio(which)?;
            Ok(radio.State().map_err(hr("Radio::State"))? == RadioState::On)
        })
    }

    fn set_radio(&self, which: RadioKind, on: bool) -> Res<()> {
        bounded(move || {
            let (_com, radio) = find_radio(which)?;
            let state = if on { RadioState::On } else { RadioState::Off };
            let status = radio
                .SetStateAsync(state)
                .and_then(|op| op.join())
                .map_err(hr("Radio::SetStateAsync"))?;
            access(status)
        })
    }

    fn brightness(&self) -> Res<u8> {
        let monitors = Monitors::primary()?;
        let (mut lo, mut cur, mut hi) = (0_u32, 0_u32, 0_u32);
        // SAFETY: дескриптор физического монитора жив до конца `monitors`; указатели на локальные.
        if unsafe {
            GetMonitorBrightness(monitors.first()?, &raw mut lo, &raw mut cur, &raw mut hi)
        } == 0
        {
            return Err(SystemError::Unavailable);
        }
        let span = hi.saturating_sub(lo).max(1);
        let pct = cur.saturating_sub(lo).saturating_mul(100) / span;
        Ok(u8::try_from(pct.min(100)).unwrap_or(100))
    }

    fn set_brightness(&self, v: u8) -> Res<()> {
        let monitors = Monitors::primary()?;
        let (mut lo, mut cur, mut hi) = (0_u32, 0_u32, 0_u32);
        // SAFETY: как в `brightness`.
        if unsafe {
            GetMonitorBrightness(monitors.first()?, &raw mut lo, &raw mut cur, &raw mut hi)
        } == 0
        {
            return Err(SystemError::Unavailable);
        }
        let target = lo + hi.saturating_sub(lo) * u32::from(v.min(100)) / 100;
        // SAFETY: значение внутри диапазона, который назвал сам монитор.
        if unsafe { SetMonitorBrightness(monitors.first()?, target) } == 0 {
            return Err(SystemError::Unavailable);
        }
        Ok(())
    }

    fn file_exists(&self, p: &str) -> bool {
        let root = std::env::var("SystemRoot").unwrap_or_default();
        Path::new(&p.replace("%SystemRoot%", &root)).is_file()
    }
}
