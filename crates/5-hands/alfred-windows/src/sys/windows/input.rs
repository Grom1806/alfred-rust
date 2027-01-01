//! Клавиатурный ввод: набор текста и сочетания клавиш через `SendInput`.

use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_RETURN, VK_SHIFT, VK_TAB,
};

use super::{foreground_root, private_in_front};

/// Сколько символов уходит в `SendInput` за один вызов: длинный текст не забивает очередь ввода.
const TYPE_CHUNK_CHARS: usize = 64;

/// Одно нажатие и отпускание клавиши: `vk` для служебных, иначе `unit` как код Unicode.
fn key_pair(vk: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS, out: &mut Vec<INPUT>) {
    for up in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
        out.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: unit,
                    dwFlags: KEYBD_EVENT_FLAGS(flags.0 | up.0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
}

/// Набрать текст в окне впереди клавишами `KEYEVENTF_UNICODE`: без буфера обмена и без смены
/// раскладки. Порциями по [`TYPE_CHUNK_CHARS`] символов. `\n` и `\t` идут настоящими клавишами
/// Enter и Tab (многие поля игнорируют Unicode-перевод строки), `\r` пропускается.
/// `unsent` — новая строка идёт как Shift+Enter, чтобы переписка не отправила её.
///
/// Ошибка — система приняла не все события (окно с повышенными правами, блокировка ввода):
/// частично набранное остаётся, повторять вслепую нельзя, поэтому ошибка о нём говорит.
pub(crate) fn type_text(text: &str, unsent: bool) -> Result<(), &'static str> {
    let size = i32::try_from(size_of::<INPUT>()).map_err(|_| "размер ввода")?;
    let mut chars = text.chars().peekable();
    let mut events: Vec<INPUT> = Vec::with_capacity(TYPE_CHUNK_CHARS * 2);
    // Весь текст идёт в одно окно: сменилось во время пауз, остаток не посылается.
    let window = foreground_root().ok_or("нет окна впереди")?;
    if private_in_front() {
        return Err(alfred_desktop::OWN_PRIVATE);
    }
    let mut pacer = crate::responsive::Pacer::new();
    let mut begun = false;
    while chars.peek().is_some() {
        events.clear();
        for c in chars.by_ref().take(TYPE_CHUNK_CHARS) {
            match c {
                '\r' => {}
                '\n' if unsent => {
                    let mut shift = Vec::with_capacity(2);
                    key_pair(VK_SHIFT, 0, KEYBD_EVENT_FLAGS(0), &mut shift);
                    // Нажатие Shift до Enter, отпускание после.
                    let up = shift.pop();
                    events.append(&mut shift);
                    key_pair(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0), &mut events);
                    events.extend(up);
                }
                '\n' => key_pair(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0), &mut events),
                '\t' => key_pair(VK_TAB, 0, KEYBD_EVENT_FLAGS(0), &mut events),
                other => {
                    let mut units = [0u16; 2];
                    for &unit in other.encode_utf16(&mut units).iter() {
                        key_pair(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE, &mut events);
                    }
                }
            }
        }
        if events.is_empty() {
            continue;
        }
        if foreground_root() != Some(window) {
            return Err(if begun {
                "часть текста уже набрана, потом окно сменилось"
            } else {
                "окно сменилось, дальше не печатаю"
            });
        }
        // SAFETY: `events` — живой срез корректно заполненных `INPUT` (клавиатурные события),
        // `size` равен размеру `INPUT`; система только читает массив на время вызова.
        let sent = crate::owner::own_input(|| unsafe { SendInput(&events, size) })?;
        if usize::try_from(sent).ok() != Some(events.len()) {
            return Err(if begun || sent > 0 {
                "часть текста уже набрана, остальное система не приняла"
            } else {
                "система не приняла ввод"
            });
        }
        begun = true;
        // Не быстрее, чем окно впереди разбирает ввод; не успевает долго — остановиться.
        if chars.peek().is_some() {
            crate::responsive::pace(&mut pacer, window.handle)
                .map_err(|_| "часть текста уже набрана, дальше программа не успевает")?;
        }
    }
    Ok(())
}

/// Одно событие клавиши: нажатие или отпускание, расширенные клавиши с признаком.
fn vk_event(vk: u16, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP.0 } else { 0 };
    if crate::chord::is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY.0;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Зажать (`down`) или отпустить клавиши, пока работает мышь. Отпускание уходит всегда, даже если
/// хозяин уже вернулся.
pub(in crate::sys) fn hold_keys(keys: &[u16], down: bool) -> Result<(), &'static str> {
    let size = i32::try_from(size_of::<INPUT>()).map_err(|_| "размер ввода")?;
    let events: Vec<INPUT> = keys.iter().map(|&vk| vk_event(vk, !down)).collect();
    // SAFETY: `events` это живой срез корректно заполненных клавиатурных `INPUT`, `size` равен
    // размеру `INPUT`; система только читает массив на время вызова.
    let post = || unsafe { SendInput(&events, size) };
    let sent = if down {
        crate::owner::own_input(post)?
    } else {
        crate::owner::own_release(post)
    };
    if usize::try_from(sent).ok() == Some(events.len()) {
        Ok(())
    } else {
        Err("система не приняла ввод")
    }
}

/// Нажать сочетание в окне впереди: модификаторы вниз, клавиша нажата и отпущена, модификаторы
/// вверх, всё одним вызовом `SendInput`, чтобы чужой ввод не вклинился между событиями.
///
/// Если система приняла не всё, модификаторы отпускаются отдельно: «залипший» `Ctrl` хуже
/// любой ошибки. Ошибка значит, что сочетание могло дойти не целиком.
pub(crate) fn send_chord(chord: &crate::chord::Chord) -> Result<(), &'static str> {
    if private_in_front() {
        return Err(alfred_desktop::OWN_PRIVATE);
    }
    send_keys(chord.mods(), chord.key())
}

/// То же по кодам клавиш. Отдельно только для сочетаний самой Windows (`shell_windows`): в
/// [`crate::chord::Chord`] клавиши `Win` нет нарочно.
pub(in crate::sys) fn send_keys(mods: &[u16], key: u16) -> Result<(), &'static str> {
    let size = i32::try_from(size_of::<INPUT>()).map_err(|_| "размер ввода")?;
    let mut events: Vec<INPUT> = Vec::with_capacity(mods.len() * 2 + 2);
    events.extend(mods.iter().map(|&vk| vk_event(vk, false)));
    events.push(vk_event(key, false));
    events.push(vk_event(key, true));
    events.extend(mods.iter().rev().map(|&vk| vk_event(vk, true)));
    // SAFETY: `events` — живой срез корректно заполненных `INPUT` (клавиатурные события),
    // `size` равен размеру `INPUT`; система только читает массив на время вызова.
    let sent = crate::owner::own_input(|| unsafe { SendInput(&events, size) })?;
    if usize::try_from(sent).ok() == Some(events.len()) {
        return Ok(());
    }
    let release: Vec<INPUT> = mods
        .iter()
        .map(|&vk| vk_event(vk, true))
        .chain([vk_event(key, true)])
        .collect();
    // SAFETY: то же, что выше; отпускаем всё, что могло остаться нажатым.
    let _ = crate::owner::own_release(|| unsafe { SendInput(&release, size) });
    Err("система не приняла ввод")
}
