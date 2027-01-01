//! Второй взгляд локального глаза: точка принимается, только если модель подтвердила её дважды.
//!
//! Замер 22.12 на 45 целях (`tools/eye-bench`): указывая точку, модель промахивается в 4 случаях из 39
//! и ни разу не признаётся, что цели нет. Вопрос «есть ли это здесь» и повторный показ на вырезе
//! вокруг точки отсекли все промахи и все отсутствующие цели, верных осталось 33. Несогласие не
//! ошибка: такую просьбу решает старший мозг. Порог подобран на тех же 45 целях, поэтому честный счёт
//! даёт только второй набор картинок (`tools/eye-bench/look.py`).

use std::time::{Duration, Instant};

use crate::eye::{LocalEye, Seen};

/// Вырез для повторного показа, в пикселях снимка.
const PART: (u32, u32) = (480, 300);
/// На сколько пикселей могут разойтись два показа одной и той же цели.
const APART: u32 = 20;

/// Снимок окна в настоящем размере.
pub trait Picture {
    /// Ширина и высота в пикселях.
    fn size(&self) -> (u32, u32);
    /// Часть снимка (`left`, `top`, `width`, `height`) картинкой JPEG.
    fn part(&self, left: u32, top: u32, width: u32, height: u32) -> Option<Vec<u8>>;
}

/// Чем кончился взгляд.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Подтверждённая точка в тысячных долях снимка.
    Sure(u16, u16),
    /// Цели нет или показы не сошлись.
    Doubt,
    /// Сервер не ответил на первый же вопрос, снимок не собрался или отмена.
    Silent,
}

/// Найти `target` и проверить себя. Дольше `wait` не длится.
pub fn look_twice(
    eye: &LocalEye,
    picture: &dyn Picture,
    target: &str,
    wait: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Look {
    let deadline = Instant::now() + wait;
    let (width, height) = picture.size();
    let whole = picture.part(0, 0, width, height);
    let first = whole
        .as_ref()
        .and_then(|jpeg| eye.point(jpeg, target, wait, cancelled));
    match (whole, first) {
        (Some(whole), Some(Seen::At(x, y))) => {
            let first = (pixel(x, width), pixel(y, height));
            // Сервер жив, раз ответил на первый вопрос: дальше любая заминка это сомнение.
            confirm(eye, picture, &whole, first, target, deadline, cancelled).unwrap_or(Look::Doubt)
        }
        (_, Some(Seen::Absent)) => Look::Doubt,
        _ => Look::Silent,
    }
}

/// Есть ли цель на снимке и сходится ли с `first` показ на вырезе вокруг неё. `None`: нет.
fn confirm(
    eye: &LocalEye,
    picture: &dyn Picture,
    whole: &[u8],
    first: (u32, u32),
    target: &str,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> Option<Look> {
    let left = || deadline.saturating_duration_since(Instant::now());
    let (width, height) = picture.size();
    if !eye.has(whole, target, left(), cancelled)? {
        return None;
    }
    let (w, h) = (PART.0.min(width), PART.1.min(height));
    let from = (corner(first.0, w, width), corner(first.1, h, height));
    let near = picture.part(from.0, from.1, w, h)?;
    let Seen::At(x, y) = eye.point(&near, target, left(), cancelled)? else {
        return None;
    };
    let second = (from.0 + pixel(x, w), from.1 + pixel(y, h));
    let apart = first.0.abs_diff(second.0).pow(2) + first.1.abs_diff(second.1).pow(2);
    let near_enough = apart <= APART.pow(2);
    let sure = Look::Sure(share(second.0, width)?, share(second.1, height)?);
    near_enough.then_some(sure)
}

fn pixel(share: u16, side: u32) -> u32 {
    u32::from(share) * side / 1000
}

fn share(pixel: u32, side: u32) -> Option<u16> {
    u16::try_from((pixel * 1000 + side / 2).checked_div(side)?).ok()
}

/// Начало выреза длиной `part` вокруг `at`, не выходящее за снимок.
fn corner(at: u32, part: u32, side: u32) -> u32 {
    at.saturating_sub(part / 2).min(side - part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eye::EyeStyle;
    use crate::stream::testserver::serve_each;

    struct Screen;

    impl Picture for Screen {
        fn size(&self) -> (u32, u32) {
            (1800, 1000)
        }
        fn part(&self, left: u32, top: u32, _: u32, _: u32) -> Option<Vec<u8>> {
            Some(format!("{left},{top}").into_bytes())
        }
    }

    /// Ответы модели по порядку вопросов.
    fn look(replies: &[&str]) -> Look {
        let base = serve_each(replies);
        let eye = LocalEye::new(&format!("{base}/v1"), EyeStyle::Venus)
            .unwrap_or_else(|_| unreachable!());
        look_twice(
            &eye,
            &Screen,
            "сохранить",
            Duration::from_secs(5),
            &|| false,
        )
    }

    #[test]
    fn only_a_point_confirmed_twice_is_pressed() {
        // Точка (900, 500), вырез от (660, 350): его середина это она же.
        assert_eq!(
            look(&["[500,500]", "Yes", "[500,500]"]),
            Look::Sure(500, 500)
        );
        assert_eq!(look(&["[500,500]", "No"]), Look::Doubt);
        assert_eq!(look(&["[500,500]", "Yes", "[900,500]"]), Look::Doubt);
        assert_eq!(look(&["[500,500]", "Yes", "[-1,-1]"]), Look::Doubt);
        assert_eq!(look(&["[500,500]", "maybe"]), Look::Doubt);
        // Сервер замолчал посреди проверки: сомнение; не ответил сразу: его нет.
        assert_eq!(look(&["[500,500]"]), Look::Doubt);
        assert_eq!(look(&[]), Look::Silent);
        // У края вырез не выходит за снимок: от (1320, 700), точка (1764, 970).
        assert_eq!(
            look(&["[980,970]", "yes", "[925,900]"]),
            Look::Sure(980, 970)
        );
    }
}
