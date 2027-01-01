//! Препятствия урока: что делать, когда программа не даёт продолжить, вместо «способ не вышел».
//!
//! Живые сбои первых уроков: стартовая страница не слышит `Ctrl+N`, в окне остались пробные
//! вкладки, окно выбора цвета повесило программу, сообщение «ОК» закрылось не тем. Во всех случаях
//! урок сдавался, хотя лечение известно и от программы не зависит. [`classify`] называет
//! препятствие по состоянию окна, [`Doctor`] подаёт лечение по очереди и запоминает, что помогло.
//!
//! Защита важнее скорости: чужое (окно, вкладка или диалог хозяина), нажатие «Да», «Сохранить»
//! и «Удалить» лечением не бывают никогда; в таких случаях ответ один, [`Act::GiveUp`].

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;

use alfred_knowledge::{Bank, Card, Entry, Shelf};
use serde::{Deserialize, Serialize};

use crate::file;

/// Диалог программы, как его видит урок.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    /// Диалог открыт из окна урока, а не из чужого.
    pub own: bool,
    /// Подписи кнопок.
    pub buttons: Vec<String>,
}

#[allow(clippy::struct_excessive_bools)]
/// Что видно в окне программы сейчас. Собирает вызывающий: события окна и одно чтение.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// Окно отзывается.
    pub responsive: bool,
    /// Окно урока спереди: хозяин ничего другого не открыл.
    pub own_front: bool,
    /// Открытые диалоги.
    pub dialogs: Vec<Dialog>,
    /// Показана стартовая страница вместо листа.
    pub start_screen: bool,
    /// Вкладки, которые открыл сам урок и не закрыл.
    pub own_tabs: u8,
    /// В окне есть вкладки, которых урок не открывал: документы хозяина.
    pub foreign_tabs: bool,
    /// Идёт правка ячейки или поля.
    pub editing: bool,
    /// Свой лист найден.
    pub sheet_found: bool,
}

impl Look {
    /// Всё спокойно: ничего, что мешало бы шагу.
    #[must_use]
    pub fn clear() -> Self {
        Self {
            responsive: true,
            own_front: true,
            dialogs: Vec::new(),
            start_screen: false,
            own_tabs: 0,
            foreign_tabs: false,
            editing: false,
            sheet_found: true,
        }
    }
}

/// Вид препятствия.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Чужое: хозяин, его вкладки или диалоги. Лечить нельзя.
    Foreign,
    /// Окно не отзывается.
    Hung,
    /// Сообщение с одной безопасной кнопкой.
    Message,
    /// Вопрос: «сохранить?», «заменить?».
    Question,
    /// Стартовая страница.
    StartScreen,
    /// Свои пробные вкладки остались.
    OwnTabs,
    /// Незаконченная правка.
    Editing,
    /// Свой лист не найден.
    LostSheet,
}

/// Вид лечения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cure {
    /// Подождать секунду.
    Wait,
    /// Безопасная кнопка диалога.
    PressSafe,
    /// Клавиша «Escape».
    Escape,
    /// Закрыть свои пробные вкладки.
    CloseOwnTabs,
}

/// Что сделать сейчас.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Препятствий нет, шаг можно делать.
    Proceed,
    /// Подождать, миллисекунд.
    Wait(u16),
    /// Нажать кнопку диалога с этой подписью.
    Press(String),
    /// Нажать клавишу из белого списка.
    Key(&'static str),
    /// Закрыть вкладки, которые открыл сам урок.
    CloseOwnTabs,
    /// Лечить нельзя или нечем: урок честно останавливается и записывает причину.
    GiveUp(Kind),
}

/// Подпись кнопки безопасна: закрывает диалог, ничего не решая за хозяина.
fn safe(label: &str) -> bool {
    const OK: &[&str] = &[
        "ok",
        "ок",
        "закрыть",
        "close",
        "schließen",
        "отмена",
        "cancel",
        "abbrechen",
    ];
    OK.contains(&alfred_desktop::normalize(label).as_str())
}

/// Кнопка отказывается от вопроса, ничего не меняя.
#[must_use]
pub fn declines(label: &str) -> bool {
    ["отмена", "cancel", "abbrechen"].contains(&alfred_desktop::normalize(label).as_str())
}

/// Единственная кнопка сообщения: крестик в заголовке рядом с «ОК» выбором не считается.
fn sole(buttons: &[String]) -> Option<&String> {
    let names: Vec<Box<str>> = buttons
        .iter()
        .map(|b| alfred_desktop::normalize(b).into())
        .collect();
    match (crate::only_ok(&names), buttons) {
        (Some(at), _) => buttons.get(at),
        (None, [one]) if safe(one) => Some(one),
        _ => None,
    }
}

/// Название препятствия. Чужое побеждает всё: пока хозяин тут, ничего не лечится.
#[must_use]
pub fn classify(look: &Look) -> Option<Kind> {
    if !look.own_front || look.foreign_tabs || look.dialogs.iter().any(|d| !d.own) {
        return Some(Kind::Foreign);
    }
    if !look.responsive {
        return Some(Kind::Hung);
    }
    if let Some(d) = look.dialogs.first() {
        return Some(if sole(&d.buttons).is_some() {
            Kind::Message
        } else {
            Kind::Question
        });
    }
    if look.start_screen {
        return Some(Kind::StartScreen);
    }
    if look.own_tabs > 0 {
        return Some(Kind::OwnTabs);
    }
    if look.editing {
        return Some(Kind::Editing);
    }
    (!look.sheet_found).then_some(Kind::LostSheet)
}

/// Лечения по умолчанию, лучшее первым.
fn defaults(kind: Kind) -> &'static [Cure] {
    match kind {
        Kind::Foreign => &[],
        Kind::Hung => &[Cure::Wait],
        // Escape на вопросе без кнопки «Отмена» мог бы значить «Нет» или «Закрыть без записи»: не нажимаем.
        Kind::Message | Kind::Question => &[Cure::PressSafe],
        Kind::StartScreen | Kind::LostSheet => &[Cure::Escape, Cure::Wait],
        Kind::OwnTabs => &[Cure::CloseOwnTabs],
        Kind::Editing => &[Cure::Escape],
    }
}

/// Ожидание: не дольше этого, секунд подряд (ожидание само по себе лечение зависшей программы).
const PATIENCE: u8 = 10;
/// Одно лечение пробуется не больше раз.
const TRIES: u8 = 2;

#[derive(Serialize, Deserialize)]
struct Line {
    kind: Kind,
    cure: Cure,
    ok: u32,
    fail: u32,
}

/// Что помогало раньше: по виду препятствия и лечению.
#[derive(Debug, Default)]
pub struct Cures {
    bank: Option<Arc<Bank>>,
    seen: BTreeMap<(Kind, Cure), (u32, u32)>,
}

fn on_shelf(kind: Kind, cure: Cure) -> io::Result<String> {
    Ok(serde_json::to_string(&(kind, cure))?)
}

fn entry(line: &Line) -> io::Result<Entry> {
    let key = on_shelf(line.kind, line.cure)?;
    Entry::new(Shelf::Cures, &key, Card::default(), line)
}

impl Cures {
    /// Из банка папки, где лежит `path`; сам `path` это файл прежних сборок, он один раз
    /// переезжает в банк.
    ///
    /// # Errors
    /// Банк или прежний файл есть, но не читаются.
    pub fn open(path: &Path) -> io::Result<Self> {
        let bank = Bank::at(file::dir_of(path))?;
        bank.import(Shelf::Cures, path, |l: Line| entry(&l))?;
        let seen = bank
            .all::<Line>(Shelf::Cures)
            .into_iter()
            .map(|l| ((l.kind, l.cure), (l.ok, l.fail)))
            .collect();
        Ok(Self {
            bank: Some(bank),
            seen,
        })
    }

    /// Лечения вида в порядке: чаще помогавшие первыми, при равенстве порядок по умолчанию.
    fn order(&self, kind: Kind) -> Vec<Cure> {
        let mut list: Vec<Cure> = defaults(kind).to_vec();
        let rate = |c: &Cure| {
            let (ok, fail) = self.seen.get(&(kind, *c)).copied().unwrap_or((0, 0));
            // Нераспробованное идёт с половиной: не хуже и не лучше проверенного.
            if ok + fail == 0 {
                0.5
            } else {
                f64::from(ok) / f64::from(ok + fail)
            }
        };
        list.sort_by(|a, b| rate(b).total_cmp(&rate(a)));
        list
    }

    fn note(&mut self, kind: Kind, cure: Cure, helped: bool) -> io::Result<()> {
        let e = self.seen.entry((kind, cure)).or_default();
        if helped {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
        let Some(bank) = &self.bank else {
            return Ok(());
        };
        // Счёт прибавляется к тому, что в банке: рядом может учиться второй Альфред.
        bank.update(Shelf::Cures, &on_shelf(kind, cure)?, |now: Option<Line>| {
            let (ok, fail) = now.map_or((0, 0), |l| (l.ok, l.fail));
            entry(&Line {
                kind,
                cure,
                ok: ok + u32::from(helped),
                fail: fail + u32::from(!helped),
            })
            .map(Some)
        })
    }
}

/// Врач одного шага: подаёт лечение по очереди, пока препятствие не уйдёт или не кончится терпение.
#[derive(Debug, Default)]
pub struct Doctor {
    pending: Option<(Kind, Cure)>,
    tries: BTreeMap<(Kind, Cure), u8>,
    waited: u8,
}

impl Doctor {
    /// Следующее действие по виду окна. Вызывать до шага и после каждого лечения.
    pub fn treat(&mut self, look: &Look, cures: &mut Cures) -> Act {
        let now = classify(look);
        if let Some((kind, cure)) = self.pending.take() {
            // Лечение помогло, если именно этого препятствия больше нет. Ожидание не в счёт:
            // оно лишь даёт время. Зависло или впереди чужое: чем кончилось, не видно.
            if cure != Cure::Wait && !matches!(now, Some(Kind::Hung | Kind::Foreign)) {
                let _ = cures.note(kind, cure, now != Some(kind));
            }
        }
        let Some(kind) = now else {
            return Act::Proceed;
        };
        if kind == Kind::Foreign {
            return Act::GiveUp(kind);
        }
        for cure in cures.order(kind) {
            let n = self.tries.entry((kind, cure)).or_default();
            if cure == Cure::Wait {
                if self.waited >= PATIENCE {
                    continue;
                }
                self.waited += 1;
                self.pending = Some((kind, cure));
                return Act::Wait(1000);
            }
            if *n >= TRIES {
                continue;
            }
            if let Some(act) = act_of(cure, look) {
                *n += 1;
                self.pending = Some((kind, cure));
                return act;
            }
        }
        Act::GiveUp(kind)
    }
}

/// Действие лечения в этом окне; `None`: лечение тут неприменимо (нет безопасной кнопки).
fn act_of(cure: Cure, look: &Look) -> Option<Act> {
    match cure {
        Cure::Wait => Some(Act::Wait(1000)),
        Cure::Escape => Some(Act::Key("escape")),
        Cure::CloseOwnTabs => Some(Act::CloseOwnTabs),
        Cure::PressSafe => {
            // Рядом с другими кнопками «ОК» и «Закрыть» это уже выбор: там годится только отказ.
            let buttons = &look.dialogs.first()?.buttons;
            sole(buttons)
                .or_else(|| buttons.iter().find(|b| declines(b)))
                .map(|b| Act::Press(b.clone()))
        }
    }
}

#[cfg(test)]
mod tests;
