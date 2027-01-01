//! Глубина учёбы: от одной команды до целой работы. Следующий уровень открывают верные итоги на
//! новых данных, а не число уроков.

/// Уровней всего.
pub const LEVELS: u8 = 4;
/// Столько верных из ста открывают следующий уровень.
const OPENS: usize = 80;
/// Меньше заданий ничего не доказывают: одно удачное дало бы сразу сто из ста.
const ENOUGH: usize = 3;

/// Пройден ли уровень.
pub(super) fn passed(right: usize, total: usize) -> bool {
    total >= ENOUGH && right * 100 >= total * OPENS
}

/// Чего ждать от заданий этого уровня: для мозга, который их придумывает.
#[must_use]
pub fn level_ask(level: u8) -> &'static str {
    match level {
        0 => {
            "Level 1 of 4: each task is ONE command of the program applied to a short text or value."
        }
        1 => {
            "Level 2 of 4: each task is one command WITH A CONDITION: only the named line, word, \
             column or range, or a setting with a given value."
        }
        2 => {
            "Level 3 of 4: each task is ONE request that needs a CHAIN of 3 to 5 commands, every one \
             of them necessary for the result."
        }
        _ => {
            "Level 4 of 4: each task is a small complete JOB, as a colleague would give it: several \
             lines of raw data, then up to 7 commands that bring them to the finished form. The \
             check covers the finished whole."
        }
    }
}
