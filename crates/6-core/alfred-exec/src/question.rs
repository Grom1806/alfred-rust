//! Ответ мозга на вопрос программы: «Да» под «Удалить файл безвозвратно?» не нажимается, пока
//! хозяин сам не велел именно это. Вопрос пересказывается ему.
//!
//! Подпись «Да» безобидна, поэтому защита, решающая по имени кнопки, такое согласие пропускала бы.
//! Здесь читаются надписи вопроса. С `Enter` то же делает `hands::question_refusal`.

use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, UiRole, normalize};
use alfred_domain::{
    ActionOutcome, ActionRequest, FailReason, Origin, Reversibility, WindowRef, found_risk,
    starts_word,
};
use alfred_lessons::only_ok;

pub(crate) use self::loss::{LOST, UNSAVED, taken};
use self::loss::{Loss, ahead, leaves_unsaved};
use crate::{Clock, Detail, Executor, ForeignText, IntentLog};

mod loss;

/// Слова согласия: сами по себе они не говорят, на что соглашаются.
pub(crate) const AGREE: &[&str] = &[
    "да",
    "ок",
    "окей",
    "подтвердить",
    "подтверждаю",
    "продолжить",
    "согласен",
    "принять",
    "применить",
    "выполнить",
    "yes",
    "ok",
    "okay",
    "confirm",
    "continue",
    "proceed",
    "accept",
    "agree",
    "apply",
    "ja",
    "bestätigen",
    "fortfahren",
    "weiter",
    "akzeptieren",
];

/// Кнопка из одних этих слов под «Удалить безвозвратно?» то же согласие, а в мастере и в «Найти
/// далее» просто шаг вперёд. Поэтому она в счёт, только когда вопрос опасен.
pub(crate) const ONWARD: &[&str] = &["далее", "next"];

/// Длиннее этого вопрос вслух не пересказывается.
const TOLD_MAX: usize = 300;

/// «Нет» под «Сохранить рисунок?» значит то же, что «Не сохранять».
pub(crate) const DENY: &[&str] = &["нет", "no", "nein"];
const SAVE: &[&str] = &["сохран", "save", "speicher"];

/// Состоит ли подпись только из слов `lists`. Пустая не состоит.
pub(crate) fn only_words(text: &str, lists: &[&[&str]]) -> bool {
    let low = text.to_lowercase();
    let mut words = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .peekable();
    words.peek().is_some() && words.all(|w| lists.iter().any(|l| l.contains(&w)))
}

/// Назвал ли хозяин эту кнопку сам: «нажми Нет».
fn names_button(told: &str, label: &str) -> bool {
    const PRESS: &[&str] = &["нажм", "нажат", "жми", "press", "click", "drück", "klick"];
    let split = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (said, named) = (split(told), split(label));
    !named.is_empty()
        && said.iter().enumerate().any(|(i, w)| {
            PRESS.iter().any(|p| w.starts_with(p))
                && (i == 0 || !["не", "not", "don"].contains(&&*said[i - 1]))
                && said[i + 1..].windows(named.len()).any(|w| w == named)
        })
}

/// Отказ, если `label` соглашается с вопросом программы, а хозяин велел не это. Читается только под
/// словами согласия и под «Нет», «Не сохранять», «Заменить»: у остальных кнопок опасность видна по имени.
pub(crate) fn vet<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    label: &str,
) -> Result<(), ActionOutcome> {
    // Хозяин, назвавший кнопку сам, её нажимает.
    if !matches!(req.origin, Origin::Model { .. }) {
        return Ok(());
    }
    let low = label.to_lowercase();
    let says = |list: &[&str]| {
        low.split(|c: char| !c.is_alphanumeric())
            .any(|w| list.contains(&w))
    };
    let (agrees, denies) = (says(AGREE), says(DENY));
    let onward = only_words(label, &[ONWARD]);
    let named = Loss::of(label);
    // О кнопке, опасной по имени («Удалить»), защита уже решила.
    let judged = found_risk(label, false) != Reversibility::Reversible;
    if !agrees && !onward && !denies && (judged || !named.any()) {
        return Ok(());
    }
    let said = ex.told.as_ref();
    if said.is_some_and(|(phrase, _)| names_button(phrase, label)) {
        return Ok(());
    }
    let told = said.and_then(|(phrase, settles)| settles.then_some(&**phrase));
    let Ok(questions) = questions(ex, hands, window) else {
        return Err(refused(ex, None));
    };
    for asked in questions {
        // «Произведено замен: 5» с одной кнопкой «ОК»: отвечать не на что.
        if asked.notice && !asked.text.contains('?') && !ahead(&asked.text) {
            continue;
        }
        let own = Loss::of(&asked.text);
        let risky = if agrees || onward {
            own.any() && !own.ordered(&asked.text, told)
        } else if denies {
            asked.on_saving() && !told.is_some_and(leaves_unsaved)
        } else {
            // «Заменить» без вопроса это обычная команда окна «Найти и заменить».
            (named.unsaved || asked.text.contains('?') || taken(&asked.text))
                && !named.ordered(&asked.text, told)
        };
        if risky || (agrees && asked.mute) {
            return Err(refused(ex, Some(&asked.text)));
        }
    }
    Ok(())
}

/// Надписи одного вопроса.
struct Asked {
    text: String,
    /// В диалоге только кнопки: о чём он спрашивает, не узнать.
    mute: bool,
    /// Диалог с единственной кнопкой «ОК».
    notice: bool,
}

impl Asked {
    fn read<'a>(title: Option<&str>, items: impl Iterator<Item = (UiRole, &'a str)>) -> Self {
        let mut text = title.unwrap_or_default().to_owned();
        let mut mute = true;
        let mut buttons = Vec::new();
        for (role, name) in items.filter(|(_, name)| !name.trim().is_empty()) {
            mute &= role == UiRole::Button;
            if role == UiRole::Button {
                buttons.push(normalize(name).into_boxed_str());
            }
            if !role.is_control() && !text.contains(name) {
                if !text.is_empty() {
                    text.push_str(". ");
                }
                text.push_str(name.trim().trim_end_matches('.'));
            }
        }
        Self {
            text,
            mute,
            notice: only_ok(&buttons).is_some(),
        }
    }

    /// «Сохранить изменения?»
    fn on_saving(&self) -> bool {
        self.text.contains('?') && starts_word(&self.text, SAVE)
    }
}

/// Спрашивает ли окно впереди внутри себя, сохранить ли несохранённое.
pub(crate) fn about_saving(hands: &dyn UiHands) -> bool {
    let Ok(Some(items)) = hands.dialog_in_focus() else {
        return false;
    };
    Asked::read(None, items.iter().map(|e| (e.role, &*e.name))).on_saving()
}

/// Вопросы, на которые может отвечать кнопка: диалоги программы, диалог внутри окна и надпись со
/// знаком вопроса в самом окне.
fn questions<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) -> Result<Vec<Asked>, alfred_desktop::DesktopError> {
    // Отвечают тому диалогу, что впереди; прочие окна программы («Найти») к кнопке не относятся.
    let dialogs = match ex.desktop.front_dialog()? {
        Some(front) => vec![front],
        None => ex.desktop.dialogs_of(window.pid)?,
    };
    let every = UiQuery::new("", None);
    let pairs = |all: &[UiElement]| -> Vec<(UiRole, Box<str>)> {
        all.iter().map(|e| (e.role, e.name.clone())).collect()
    };
    let mut out = Vec::with_capacity(dialogs.len() + 2);
    for dialog in dialogs {
        let found = pairs(&hands.find(dialog, &every)?);
        let title = ex.desktop.window_title(dialog)?;
        out.push(Asked::read(
            title.as_deref(),
            found.iter().map(|(r, n)| (*r, &**n)),
        ));
    }
    if let Some(items) = hands.dialog_in_focus()? {
        out.push(Asked::read(None, items.iter().map(|e| (e.role, &*e.name))));
    }
    if out.is_empty() {
        // Программа рисует вопрос в своём окне и диалогом его не зовёт: в счёт идут сами вопросы.
        let found = pairs(&hands.find(window, &every)?);
        let asks = found
            .iter()
            .filter(|(r, n)| *r == UiRole::Text && (n.contains('?') || taken(n)))
            .map(|(r, n)| (*r, &**n));
        let mut own = Asked::read(None, asks);
        own.mute = false;
        out.push(own);
    }
    Ok(out)
}

/// Отказ. Сам вопрос слышит только хозяин: в журнал и к мозгу чужой текст не идёт.
fn refused<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    question: Option<&str>,
) -> ActionOutcome {
    if let Some(q) = question.map(str::trim).filter(|q| !q.is_empty()) {
        let mut told: String = q.chars().take(TOLD_MAX).collect();
        if told.len() < q.len() {
            told.push('…');
        }
        ex.put_detail(Detail::Results(ForeignText::new(told)));
    }
    ActionOutcome::Failed(FailReason::WaitingForOwner)
}

#[cfg(test)]
mod tests {
    use super::names_button;

    #[test]
    fn a_button_the_owner_named_is_his() {
        for (told, label, named) in [
            ("нажми да", "Да", true),
            ("Альфред, нажми кнопку «Не сохранять»", "Не сохранять", true),
            ("не нажимай да", "Да", false),
            ("да, удобно, сохрани", "Да", false),
            ("нажми сохранить", "Не сохранять", false),
        ] {
            assert_eq!(names_button(told, label), named, "{told} | {label}");
        }
    }
}
