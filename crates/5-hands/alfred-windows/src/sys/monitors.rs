//! Окна по экранам: второй экран для уроков, половины экрана и перенос по просьбе хозяина.
//!
//! Уроки ставят окно сразу. По просьбе хозяина окно едет плавно, если его кто-то провожает
//! (см. [`Escort`]): сначала провожатый берётся за окно, и только потом оно трогается.

use std::thread::sleep;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use ::windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromRect, MonitorFromWindow,
};
use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use ::windows::Win32::UI::WindowsAndMessaging::{
    MONITORINFOF_PRIMARY, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
};
use ::windows::core::BOOL;

use alfred_desktop::{Standing, UiRect};

use super::glide::{edges, frame_of, put, ride};
use super::windows::{Show, is_fullscreen, is_iconic, is_zoomed, show, u64_to_hwnd};
use crate::escort::{Carried, Escort, Grip};
use crate::glide::{Edges, Glide, Spot, inside, resized, size};

/// Столько ждём, пока окно восстановится или переедет.
const MOVE_WAIT: Duration = Duration::from_millis(1500);
/// Округления и свои правила программ: на столько точек окно может не совпасть с половиной.
const FRAME_SLACK: i32 = 24;
/// Ближе этого окно и так почти на месте: провожать его незачем.
const NEAR: i32 = 8;
/// Столько самое большее окно стоит и ждёт провожатого. Точкам, чтобы его обнять, хватает
/// полсекунды, остальное уходит на дорогу просьбы; дольше хозяин решил бы, что его не услышали.
const REACH: Duration = Duration::from_millis(900);
const POLL: Duration = Duration::from_millis(30);

/// Собирает экраны; `data` это `*mut Vec<HMONITOR>` из [`second`].
extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` указывает на вектор вызвавшей функции, она ждёт конца перечисления, и
    // другого доступа к вектору в это время нет.
    if let Some(all) = unsafe { (data.0 as *mut Vec<HMONITOR>).as_mut() } {
        all.push(monitor);
    }
    TRUE
}

fn info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..MONITORINFO::default()
    };
    // SAFETY: `info` заполнен по контракту (`cbSize`), живёт до конца вызова.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .as_bool()
        .then_some(info)
}

fn until(mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + MOVE_WAIT;
    while !done() {
        if Instant::now() >= end {
            return false;
        }
        sleep(POLL);
    }
    true
}

/// Не основной экран и его рабочая область; `None`: экран один.
fn second() -> Option<(HMONITOR, RECT)> {
    let mut all: Vec<HMONITOR> = Vec::new();
    // SAFETY: обратный вызов живёт всё время программы, `all` переживает перечисление.
    let listed =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut all as isize)) };
    if !listed.as_bool() {
        return None;
    }
    all.iter().find_map(|m| {
        let i = info(*m)?;
        (i.dwFlags & MONITORINFOF_PRIMARY == 0).then_some((*m, i.rcWork))
    })
}

/// Есть ли экран, кроме основного.
pub(crate) fn has_second() -> bool {
    second().is_some()
}

/// Стоит ли окно на втором экране.
pub(crate) fn on_second(handle: u64) -> bool {
    // SAFETY: только чтение; безопасно для любого дескриптора.
    let monitor = unsafe { MonitorFromWindow(u64_to_hwnd(handle), MONITOR_DEFAULTTONEAREST) };
    info(monitor).is_some_and(|i| i.dwFlags & MONITORINFOF_PRIMARY == 0)
}

/// Перенести окно с основного экрана на другой, не меняя, какое окно впереди. `true`: окно не на
/// основном экране. Экран один: `false`, он принадлежит хозяину. Зависшее окно нас не держит: все
/// просьбы без ожидания.
pub(crate) fn aside(handle: u64) -> bool {
    let Some((target, work)) = second() else {
        return false;
    };
    let hwnd = u64_to_hwnd(handle);
    // SAFETY: только чтение; безопасно для любого дескриптора.
    let here = || unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if info(here()).is_some_and(|i| i.dwFlags & MONITORINFOF_PRIMARY == 0) {
        return true;
    }
    // Развёрнутое окно система держит за его экраном: сначала обычный вид.
    let zoomed = is_zoomed(handle);
    if zoomed && !(show(handle, Show::Restore) && until(|| !is_zoomed(handle))) {
        return false;
    }
    // SAFETY: размеры взяты у живого экрана; для исчезнувшего окна вызов вернёт ошибку.
    let asked = unsafe {
        SetWindowPos(
            hwnd,
            None,
            work.left,
            work.top,
            work.right - work.left,
            work.bottom - work.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    }
    .is_ok();
    let moved = asked && until(|| here() == target);
    if zoomed {
        show(handle, Show::Maximize);
    }
    moved
}

/// Позвать провожатого к окну, которое переедет с места `from` на место `to`, и дождаться, пока он
/// его возьмёт. [`Grip::Free`]: провожать некому или нечего, окно переставляется сразу.
///
/// Зовут его раньше, чем окно трогает [`plain`]: развёрнутое не должно съёжиться, пока его не
/// обняли. А где оно стоит, после ответа читают заново: за это время хозяин мог его подвинуть.
///
/// Свёрнутого окна не видно, а игре и фильму во весь экран поездка только помешала бы.
fn call(escort: Option<&Escort>, window: u64, from: Edges, to: Edges) -> Grip {
    let far = (0..4).any(|k| (from[k] - to[k]).abs() >= NEAR);
    let worth = far && !is_iconic(window) && !is_fullscreen(window);
    escort.filter(|_| worth).map_or(Grip::Free, |escort| {
        escort.holds(Carried { window, from, to }, REACH)
    })
}

/// Вернуть обычный вид свёрнутому или развёрнутому окну: такие система держит за краями экрана.
fn plain(handle: u64) -> bool {
    let is_plain = || !is_zoomed(handle) && !is_iconic(handle);
    // Свёрнутое из развёрнутого в первый раз становится снова развёрнутым.
    shown(handle) && (is_plain() || show(handle, Show::Restore) && until(is_plain))
}

/// Показать свёрнутое окно: система сама помнит, было ли оно развёрнуто.
fn shown(handle: u64) -> bool {
    !is_iconic(handle) || show(handle, Show::Restore) && until(|| !is_iconic(handle))
}

/// Где и каким окно стоит сейчас.
pub(crate) fn standing(handle: u64) -> Option<Standing> {
    let [left, top, right, bottom] = frame_of(handle)?.seen();
    Some(Standing {
        place: UiRect {
            left,
            top,
            right,
            bottom,
        },
        minimized: is_iconic(handle),
        maximized: is_zoomed(handle),
    })
}

/// Вернуть окно туда, где оно стояло. `true`: оно там.
pub(crate) fn stand_back(handle: u64, was: &Standing, escort: Option<&Escort>) -> bool {
    if was.minimized {
        return is_iconic(handle) || show(handle, Show::Minimize) && until(|| is_iconic(handle));
    }
    let UiRect {
        left,
        top,
        right,
        bottom,
    } = was.place;
    let place = [left, top, right, bottom];
    let at = || {
        frame_of(handle).is_some_and(|frame| {
            let now = frame.seen();
            (0..4).all(|k| (now[k] - place[k]).abs() <= FRAME_SLACK)
        })
    };
    if !shown(handle) {
        return false;
    }
    if is_zoomed(handle) == was.maximized && at() {
        return true;
    }
    if was.maximized {
        return on_screen_of(handle, place, escort)
            && show(handle, Show::Maximize)
            && until(|| is_zoomed(handle));
    }
    let from = frame_of(handle).map(|frame| frame.seen());
    let grip = from.map_or(Grip::Free, |from| call(escort, handle, from, place));
    if grip == Grip::Stay || !plain(handle) {
        return false;
    }
    if grip == Grip::Held
        && let Some(frame) = frame_of(handle)
    {
        ride(
            handle,
            &Glide::new(corner(frame.whole), corner(frame.around(place)), 0),
        );
    }
    // Второй раз, если на экране другого масштаба программа сменила размер по-своему.
    (0..2).any(|_| frame_of(handle).is_some_and(|frame| put(handle, &frame, place)) && until(at))
}

/// Развёрнутое окно возвращается на тот экран, где стояло: размером оно станет с него само.
fn on_screen_of(handle: u64, place: Edges, escort: Option<&Escort>) -> bool {
    let [left, top, right, bottom] = place;
    let rect = RECT {
        left,
        top,
        right,
        bottom,
    };
    // SAFETY: только чтение; прямоугольник живёт до конца вызова.
    let target = unsafe { MonitorFromRect(&raw const rect, MONITOR_DEFAULTTONEAREST) };
    monitor_of(handle) == target || carry(handle, target, escort)
}

/// Место у края для окна, которое не берёт ширину в половину экрана. `None`: оно почти во весь экран.
fn own_width(now: Edges, work: Edges, left: bool) -> Option<Edges> {
    let wide = size(now)[0];
    let x = if left { work[0] } else { work[2] - wide };
    (wide * 4 <= size(work)[0] * 3).then_some([x, work[1], x + wide, work[3]])
}

/// Прижать окно к левой или правой половине рабочей области того экрана, где оно стоит. Без
/// ожидания готовности окна, как у [`aside`]. `true`: окно встало на место.
pub(crate) fn snap(handle: u64, left: bool, escort: Option<&Escort>) -> bool {
    let Some(work) = info(monitor_of(handle)).map(|i| edges(&i.rcWork)) else {
        return false;
    };
    let middle = work[0] + size(work)[0] / 2;
    let place = if left {
        [work[0], work[1], middle, work[3]]
    } else {
        [middle, work[1], work[2], work[3]]
    };
    let seen = |handle| frame_of(handle).map(|frame| frame.seen());
    let grip = seen(handle).map_or(Grip::Free, |from| call(escort, handle, from, place));
    if grip == Grip::Stay || !plain(handle) {
        return false;
    }
    if grip == Grip::Held
        && let Some(frame) = frame_of(handle)
    {
        // Едет тем краем, которым прижмётся, а размер меняет один раз, уже на месте: на каждом
        // шаге программе пришлось бы раскладывать всё своё окно заново.
        let now = frame.seen();
        let [wide, high] = size(now);
        let x = if left { place[0] } else { place[2] - wide };
        let there = frame.around([x, place[1], x + wide, place[1] + high]);
        let glide = Glide::new(corner(frame.whole), corner(there), 0);
        ride(handle, &glide);
    }
    // Ответ только по тому, где окно оказалось.
    let at = |place: Edges| {
        frame_of(handle).is_some_and(|frame| put(handle, &frame, place))
            && until(|| {
                seen(handle).is_some_and(|now| {
                    (now[0] - place[0]).abs() <= FRAME_SLACK
                        && (size(now)[0] - size(place)[0]).abs() <= FRAME_SLACK * 2
                })
            })
    };
    // Уже половины программа не сжимается или размера не меняет: прижимаем её своей ширины.
    at(place) || seen(handle).is_some_and(|now| own_width(now, work, left).is_some_and(at))
}

/// Сделать окно больше или меньше. Развёрнутому «поменьше» хватает его обычного вида, если он
/// заметно меньше экрана. `true`: размер на самом деле сменился.
pub(crate) fn resize(handle: u64, grow: bool) -> bool {
    let Some(work) = info(monitor_of(handle)).map(|i| edges(&i.rcWork)) else {
        return false;
    };
    let area = |place: Edges| {
        let [wide, high] = size(place).map(i64::from);
        wide * high
    };
    let zoomed = is_zoomed(handle);
    if !plain(handle) {
        return false;
    }
    let Some(frame) = frame_of(handle) else {
        return false;
    };
    let was = frame.seen();
    if zoomed && !grow && area(was) * 5 < area(work) * 4 {
        return true;
    }
    let place = resized(was, work, grow);
    put(handle, &frame, place)
        && until(|| {
            frame_of(handle).is_some_and(|now| {
                let (now, was) = (area(now.seen()), area(was));
                if grow { now > was } else { now < was }
            })
        })
}

fn corner([left, top, ..]: Edges) -> [i32; 2] {
    [left, top]
}

/// Все экраны в порядке системы; пусто: перечисление не удалось.
fn monitors() -> Vec<HMONITOR> {
    let mut all: Vec<HMONITOR> = Vec::new();
    // SAFETY: обратный вызов живёт всё время программы, `all` переживает перечисление.
    let listed =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut all as isize)) };
    if !listed.as_bool() {
        all.clear();
    }
    all
}

fn monitor_of(handle: u64) -> HMONITOR {
    // SAFETY: только чтение; безопасно для любого дескриптора.
    unsafe { MonitorFromWindow(u64_to_hwnd(handle), MONITOR_DEFAULTTONEAREST) }
}

/// Перенести окно на экран, отличный от того, где оно стоит (в обе стороны). Экран один или
/// перенос не удался: `false`.
pub(crate) fn to_other(handle: u64, escort: Option<&Escort>) -> bool {
    let all = monitors();
    if all.len() < 2 {
        return false;
    }
    let now = monitor_of(handle);
    let at = all.iter().position(|m| *m == now).unwrap_or(0);
    carry(handle, all[(at + 1) % all.len()], escort)
}

/// Поставить окно на основной (`main`) или на дополнительный экран, где бы оно ни стояло.
/// Нужного экрана нет или перенос не удался: `false`.
pub(crate) fn to_named(handle: u64, main: bool, escort: Option<&Escort>) -> bool {
    let named =
        |m: &HMONITOR| info(*m).is_some_and(|i| (i.dwFlags & MONITORINFOF_PRIMARY != 0) == main);
    named(&monitor_of(handle)) && !is_iconic(handle)
        || monitors()
            .into_iter()
            .find(named)
            .is_some_and(|target| carry(handle, target, escort))
}

/// Во сколько раз масштаб экрана `new` крупнее, чем у `old`.
fn grows(old: HMONITOR, new: HMONITOR) -> f64 {
    let [old, new] = [old, new].map(|monitor| {
        let mut dpi = [96; 2];
        // SAFETY: оба числа живут до конца вызова; для исчезнувшего экрана они останутся прежними.
        let known = unsafe {
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi[0], &raw mut dpi[1])
        };
        f64::from(if known.is_ok() { dpi[0].max(1) } else { 96 })
    });
    new / old
}

/// Перенести окно на экран `target`, на то же место, где оно стояло на своём. Размер сохраняется,
/// развёрнутое остаётся развёрнутым.
/// `aside` остаётся для уроков: он растягивает окно на весь второй экран.
fn carry(handle: u64, target: HMONITOR, escort: Option<&Escort>) -> bool {
    let home = monitor_of(handle);
    let work = |monitor| info(monitor).map(|i| edges(&i.rcWork));
    let (Some(old), Some(new), Some(before)) = (work(home), work(target), frame_of(handle)) else {
        return false;
    };
    let grows = grows(home, target);
    let there = |seen| Spot::of(seen, old).within(new, size(seen), grows);
    let place = if is_zoomed(handle) {
        new
    } else {
        there(before.seen())
    };
    let grip = call(escort, handle, before.seen(), place);
    let zoomed = is_zoomed(handle);
    if grip == Grip::Stay || !plain(handle) {
        return false;
    }
    // Свёрнутое или развёрнутое только теперь стоит на своём обычном месте.
    let Some(frame) = frame_of(handle) else {
        return false;
    };
    let spot = Spot::of(frame.seen(), old);
    if grip == Grip::Held {
        let place = there(frame.seen());
        let above = (frame.seen()[1] - old[1]).min(place[1] - new[1]);
        let glide = Glide::new(corner(frame.whole), corner(frame.around(place)), above);
        ride(handle, &glide);
    }
    let moved = land(handle, target, new, spot, grows);
    if zoomed {
        show(handle, Show::Maximize);
    }
    moved
}

/// Поставить окно на место `spot` экрана `target` с рабочей областью `work`. Второй раз, если
/// программа по дороге изменила размер и теперь выходит за край.
fn land(handle: u64, target: HMONITOR, work: Edges, spot: Spot, grows: f64) -> bool {
    let arrived = || monitor_of(handle) == target;
    for round in 0..2 {
        let Some(frame) = frame_of(handle) else {
            return false;
        };
        let seen = frame.seen();
        if round > 0 && inside(seen, work) {
            break;
        }
        let place = if arrived() {
            spot.within(work, size(seen), 1.0)
        } else {
            spot.sent(work, size(seen), grows)
        };
        if !(put(handle, &frame, place) && until(arrived)) {
            return false;
        }
    }
    true
}
