//! Клетка таблицы по адресу: `set B5 = 120`.
//!
//! Печатая клетку за клеткой, мозг теряет место: `Enter` после `Tab` уводит в начало следующей
//! строки, и сумма легла поверх слова «Итого» (24.12). По адресу не промахнуться: где курсор,
//! говорит сама программа, дорогу считает код, а печатает он, только дойдя. Годится любая таблица,
//! клетки которой называют свой адрес.

use std::time::Duration;

use alfred_desktop::{Desktop, UiHands};
use alfred_domain::{ActionOutcome, ActionRequest, AppId, Origin, Proof, WindowRef};

use super::{locate::refuse, verify::logged};
use crate::hands::{asks_in, cancelled_before, done, resolve_window, type_into, typing_refusal};
use crate::key::vet_enter;
use crate::open_app::fail;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Дальше стрелками не ходим: у таблицы для этого есть поле адреса.
const FAR: u32 = 60;
/// Столько раз уточняем дорогу: скрытые и объединённые клетки сбивают счёт.
const TRIES: u32 = 4;
/// Столько клавиш уходит за один раз.
const AT_ONCE: usize = 4;
/// Столько ждём, пока программа назовёт новую клетку.
const SETTLE: Duration = Duration::from_millis(500);
/// Столько ждём, пока после набора клетка откроется для правки.
const OPENS: Duration = Duration::from_millis(150);

const NOT_TAKEN: &str = "таблица не приняла эту запись";

/// Столбец и строка, с единицы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    col: u32,
    row: u32,
}

/// Левая верхняя клетка: туда ведёт `Ctrl+Home`.
const FIRST: Cell = Cell { col: 1, row: 1 };

impl Cell {
    /// Адрес целиком: «B5», «$b$5». Русские буквы, похожие на латинские, это они и есть.
    fn at(text: &str) -> Option<Self> {
        let plain: String = text.trim().chars().filter(|&c| c != '$').collect();
        let digits = plain.find(|c: char| c.is_ascii_digit())?;
        let (letters, row) = plain.split_at(digits);
        let mut col = 0;
        for c in letters.chars() {
            col = col * 26 + u32::from(latin(c)? as u8 - b'A') + 1;
            if col > 16_384 {
                return None;
            }
        }
        let row = row.parse().ok()?;
        (col > 0 && row > 0).then_some(Self { col, row })
    }

    /// Клетка, которой называет себя элемент: «B5», «Ячейка B5». Два адреса это диапазон.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let mut found = name.split_whitespace().filter_map(Self::at);
        found.next().filter(|_| found.next().is_none())
    }

    const fn steps(self, to: Self) -> u32 {
        self.col.abs_diff(to.col) + self.row.abs_diff(to.row)
    }

    /// Стрелки отсюда до `to`.
    fn way(self, to: Self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        for (from, to, back, on) in [
            (self.row, to.row, "up", "down"),
            (self.col, to.col, "left", "right"),
        ] {
            keys.extend((from..to).map(|_| on).chain((to..from).map(|_| back)));
        }
        keys
    }
}

/// Большая латинская буква; «В» и «С» в адресе бывают русскими.
fn latin(c: char) -> Option<char> {
    let c = c.to_uppercase().next()?;
    if c.is_ascii_uppercase() {
        return Some(c);
    }
    "АВЕКМНОРСТХ"
        .chars()
        .zip("ABEKMHOPCTX".chars())
        .find_map(|(theirs, ours)| (theirs == c).then_some(ours))
}

/// Клетка, в которой стоит курсор. `None`: он не в таблице, в клетке печатают или своего адреса
/// она не называет.
pub(crate) fn here(hands: &dyn UiHands) -> Option<Cell> {
    if !hands.focused_is_cell().ok()? {
        return None;
    }
    Cell::named(&hands.focused_element().ok()??.name)
}

/// Дописывает ли таблица такую запись по столбцу: «Хлеб» под «Хлеб белый» становится «Хлеб белый».
/// Дописанное стоит выделенным, и `Delete` его убирает, а без него стирать справа от курсора
/// нечего. Числа и формулы таблицы не дописывают.
fn completed(text: &str) -> bool {
    !text.starts_with(['=', '+', '-']) && text.contains(char::is_alphabetic)
}

/// Открылась ли клетка для правки: курсор ушёл из неё самой в строку набора. Где набор не принят,
/// он остаётся в клетке, и `Delete` стёр бы прежнюю запись; не узнали: считаем, что не открылась.
fn opened<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, hands: &dyn UiHands) -> bool {
    let until = ex.clock.now().saturating_add(OPENS);
    while !matches!(hands.focused_is_cell(), Ok(false)) {
        if ex.clock.now() >= until {
            return false;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
    true
}

/// Дождаться клетки, которая подходит `good`; срок вышел: какая есть.
fn settled<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    good: impl Fn(Cell) -> bool,
) -> Option<Cell> {
    let until = ex.clock.now().saturating_add(SETTLE);
    loop {
        let at = here(hands);
        if at.is_some_and(&good) || ex.clock.now() >= until {
            return at;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Дойти до клетки `want`. Ошибка: ничего не напечатано.
fn reach<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    (window, want): (WindowRef, Cell),
    cancel: &CancelToken,
) -> Result<(), ActionOutcome> {
    let mut at = here(hands);
    for _ in 0..TRIES {
        let from = at.ok_or_else(|| refuse("не вижу, в какой клетке курсор"))?;
        if from == want {
            return Ok(());
        }
        let (keys, goal) = if from.steps(want) <= FAR {
            (from.way(want), want)
        } else if FIRST.steps(want) <= FAR {
            (vec!["ctrl+home"], FIRST)
        } else {
            return Err(refuse(
                "до этой клетки далеко: сначала перейди к ней через поле адреса",
            ));
        };
        for part in keys.chunks(AT_ONCE) {
            if cancel.is_cancelled() {
                return Err(cancelled_before());
            }
            hands
                .send_sequence(window, &part.join(" "))
                .map_err(|e| fail(&e))?;
        }
        at = settled(ex, hands, |now| now == goal);
    }
    (at == Some(want))
        .then_some(())
        .ok_or_else(|| refuse("до этой клетки не дошёл, ничего не напечатал"))
}

/// Записать `text` в клетку с адресом `name`. `None`: это не адрес или курсор не в таблице, тогда
/// ищется поле с таким именем.
pub(super) fn write<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    (name, text): (&str, &str),
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let want = Cell::at(name)?;
    let hands = ex.hands.as_deref()?;
    let window = resolve_window(ex, app).ok()?;
    let front = ex.desktop.foreground().ok().flatten() == Some(window);
    if !front || !hands.can_send_sequence("enter") {
        return None;
    }
    here(hands)?;
    let owner = matches!(req.origin, Origin::Owner { .. });
    Some(logged(ex, req, || {
        fill(ex, hands, (window, want), (text, owner), cancel)
            .map_or_else(|o| o, |()| done(&ex.desktop, window, Proof::Typed))
    }))
}

fn fill<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    (window, want): (WindowRef, Cell),
    (text, owner): (&str, bool),
    cancel: &CancelToken,
) -> Result<(), ActionOutcome> {
    // Перевод строки ушёл бы в клетку ниже и стёр её.
    if text.contains(['\n', '\r', '\t']) {
        return Err(refuse(
            "в клетку пишется одна строка, остальное по своим адресам",
        ));
    }
    reach(ex, hands, (window, want), cancel)?;
    // Всё, что может отказать, до первой буквы: иначе в клетке осталось бы набранное.
    vet_enter(ex, hands, window)?;
    if let Some(why) = typing_refusal(ex, window, text, owner) {
        return Err(refuse(why));
    }
    if here(hands) != Some(want) {
        return Err(refuse("курсор ушёл из этой клетки, ничего не напечатал"));
    }
    type_into(ex, window, text).map_err(|e| fail(&e))?;
    let extra = completed(text) && opened(ex, hands);
    // Курсор ушёл не в строку набора, а в вопрос программы: «клетка защищена».
    if extra && asks_in(&ex.desktop, hands, window) {
        return Err(refuse(NOT_TAKEN));
    }
    let keys = if extra { "delete enter" } else { "enter" };
    hands.send_sequence(window, keys).map_err(|e| fail(&e))?;
    // Курсор снова в клетке: запись принята. Иначе программа о чём-то спрашивает.
    settled(ex, hands, |_| true)
        .map(|_| ())
        .ok_or_else(|| refuse(NOT_TAKEN))
}

#[cfg(test)]
mod tests {
    use super::Cell;

    #[test]
    fn an_address_is_a_column_and_a_row() {
        let cell = |col, row| Some(Cell { col, row });
        for (name, is) in [
            ("A1", cell(1, 1)),
            ("$b$5", cell(2, 5)),
            ("AA10", cell(27, 10)),
            ("В5", cell(2, 5)), // русская «В»
            ("Ячейка C7", cell(3, 7)),
            ("A1:B4", None),
            ("A1 B4", None),
            ("Итого", None),
            ("5", None),
            ("A0", None),
            ("Поле 5", None),
            ("ZZZZ1", None),
        ] {
            assert_eq!(Cell::named(name), is, "{name}");
        }
    }
}
