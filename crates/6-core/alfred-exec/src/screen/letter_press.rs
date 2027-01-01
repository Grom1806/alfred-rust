//! Нажатие после чужого письма. Письмо просит «подтвердите вход», и мозг мог бы послушаться его, а
//! не хозяина. Поэтому ссылка и кнопка, которая может стоять в самом сообщении, спрашивает «да», если
//! хозяин её не назвал. Обычное в программе (чат из списка, поле ответа, «Ответить») идёт без вопроса.
//! В просьбе только прочитать закрыто всё, кроме переписки, которую назвал хозяин: её открывают.

use std::sync::atomic::Ordering;

use alfred_desktop::{Desktop, UiElement, UiQuery, UiRole, normalize};
use alfred_domain::{ActionKind, Guard, WindowRef, is_browser};

use super::letter_row::{fits, head, said_names, words};
use super::{ELEMENTS_WAIT, ai_chat, app_guards, elements_soon};
use crate::hands::resolve_window;
use crate::{Clock, Executor, IntentLog};

/// Начала слов на кнопке, которая подтверждает, впускает, соглашается или платит.
const CONFIRMS: &[&str] = &[
    "подтвер",
    "соглас",
    "приня",
    "разреш",
    "одобр",
    "оплат",
    "заплат",
    "активир",
    "продолж",
    "авториз",
    "confirm",
    "verif",
    "approv",
    "accept",
    "allow",
    "agree",
    "authori",
    "activat",
    "continue",
    "proceed",
    "login",
    "signin",
    "bestätig",
    "anmeld",
    "zustimm",
    "akzept",
    "erlaub",
    "bezahl",
];
/// То же словом целиком: «Входящие» и «Платья» сюда не относятся.
const CONFIRM_WORDS: &[&str] = &[
    "вход",
    "входа",
    "войти",
    "войдите",
    "да",
    "ок",
    "pay",
    "yes",
    "ok",
    "ja",
    "sign",
    "log",
];
/// Строка списка длиннее этого числа слов это чат с началом сообщения, а не кнопка.
const ROW_WORDS: usize = 5;
/// Не длиннее этого ответ на вопрос программы: «1», «y», «yes».
const ANSWER: usize = 3;
/// Кнопки самой программы. Остальные кнопки от кнопок в сообщении не отличить.
const OWN: &[&str] = &[
    "ответить",
    "ответить всем",
    "переслать",
    "написать",
    "написать сообщение",
    "новое сообщение",
    "создать сообщение",
    "поиск",
    "найти",
    "назад",
    "reply",
    "reply all",
    "forward",
    "compose",
    "new message",
    "new mail",
    "search",
    "find",
    "back",
    "antworten",
    "allen antworten",
    "weiterleiten",
    "neue nachricht",
    "suche",
    "suchen",
    "zurück",
];
/// Просьба нажать или открыть ссылку.
const PRESSES: &[&str] = &[
    "нажм",
    "жми",
    "откро",
    "перейд",
    "кликн",
    "press",
    "click",
    "open",
];

fn starts(words: &[String], stems: &[&str]) -> bool {
    words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)))
}

fn confirms(label: &[String]) -> bool {
    starts(label, CONFIRMS) || label.iter().any(|w| CONFIRM_WORDS.contains(&w.as_str()))
}

/// Назвал ли хозяин всю подпись сам. Ссылку мало назвать, её просят открыть: «ответь Анне» не о
/// ссылке «Анна».
fn named(told: &str, label: &[String], role: UiRole) -> bool {
    /// Столько первых букв узнают слово в другой форме.
    const STEM: usize = 5;
    let told = words(told);
    let said = |w: &String| {
        let stem: String = w.chars().take(STEM).collect();
        let whole = w.chars().count() < STEM || w.chars().any(|c| c.is_ascii_digit());
        told.iter()
            .any(|t| t == w || (!whole && t.starts_with(&stem)))
    };
    !label.is_empty()
        && label.iter().all(said)
        && (role != UiRole::Hyperlink || starts(&told, PRESSES) || confirms(label))
}

/// Спросить ли перед нажатием на `el`. `chat`: окно с перепиской, а не другая программа.
fn asks(told: &str, el: &UiElement, chat: bool) -> bool {
    let label = words(&el.name);
    if matches!(el.role, UiRole::Edit | UiRole::ComboBox | UiRole::Document)
        || named(told, &label, el.role)
    {
        return false;
    }
    let row = matches!(el.role, UiRole::ListItem | UiRole::TreeItem);
    if confirms(&label) && !(row && label.len() > ROW_WORDS) {
        return true;
    }
    let own = || OWN.contains(&label.join(" ").as_str());
    let program = row || matches!(el.role, UiRole::Tab | UiRole::MenuItem);
    chat && !program && (el.role == UiRole::Hyperlink || !own())
}

/// Открывает ли нажатие переписку, о которой говорит хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpensLetter {
    /// Нажатие о чём-то другом.
    No,
    /// Это названная переписка.
    Named,
    /// Названному имени подходят две разные переписки: какую открыть, решает хозяин.
    Which,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Открывает ли нажатие переписку, о которой говорит сам хозяин: «прочитай, что написала Анна», а
    /// открыт другой чат.
    pub fn opens_letter(&self, kind: &ActionKind) -> OpensLetter {
        let (ActionKind::Press { target, .. } | ActionKind::Select { target, .. }) = kind else {
            return OpensLetter::No;
        };
        let here = self
            .front_letters()
            .filter(|front| resolve_window(self, kind.app()).ok() == Some(*front));
        let Some((window, (told, _))) = here.zip(self.told.as_ref()) else {
            return OpensLetter::No;
        };
        let names = said_names(told);
        let hits = self.hits(window, target.as_str());
        let score = |e: &UiElement| {
            let row = matches!(e.role, UiRole::ListItem | UiRole::TreeItem);
            if row { fits(&names, &e.name) } else { 0 }
        };
        let (Some(best), Some(hands)) = (hits.iter().map(score).min(), self.hands.as_ref()) else {
            return OpensLetter::No;
        };
        if names.is_empty() || best == 0 {
            return OpensLetter::No;
        }
        let rows = elements_soon(hands, window, ELEMENTS_WAIT);
        if rows.iter().any(|e| score(e) > best) {
            return OpensLetter::No;
        }
        let chosen = hits.first().map_or_else(Vec::new, |e| head(&e.name));
        let other = |e: &UiElement| score(e) == best && head(&e.name) != chosen;
        if rows.iter().any(other) {
            return OpensLetter::Which;
        }
        OpensLetter::Named
    }

    /// Что в окне может значить это имя: точные совпадения, а без них похожие.
    fn hits(&self, window: WindowRef, name: &str) -> Vec<UiElement> {
        let hands = self.hands.as_ref();
        let mut found = hands
            .and_then(|h| h.find(window, &UiQuery::new(name, None)).ok())
            .unwrap_or_default();
        let whole = normalize(name);
        if found.iter().any(|e| normalize(&e.name) == whole) {
            found.retain(|e| normalize(&e.name) == whole);
        }
        found
    }

    /// Спросить ли хозяина перед этим нажатием мозга: в этой просьбе мозг видел переписку, и цель
    /// может быть из чужого сообщения.
    pub fn letter_asks(&self, kind: &ActionKind) -> bool {
        if !self.lettered.load(Ordering::Relaxed) {
            return false;
        }
        let told = self.told.as_ref().map_or("", |(told, _)| told);
        let name = match kind {
            // Что под точкой, неизвестно.
            ActionKind::ClickPoint { .. }
            | ActionKind::ClickNumber { .. }
            | ActionKind::Mouse { .. } => return true,
            ActionKind::Key { key } if key.is_space() => {
                let focus = self.hands.as_ref().map(|h| h.focused_element());
                return match focus {
                    Some(Ok(Some(el))) => {
                        let el = UiElement::new([0].into(), &el.name, el.role, true);
                        asks(told, &el, self.letters_in(None))
                    }
                    _ => true,
                };
            }
            ActionKind::Press { target, .. }
            | ActionKind::Toggle { target, .. }
            | ActionKind::Select { target, .. }
            | ActionKind::Expand { target, .. } => target.as_str(),
            // Меню рисует сама программа; ссылка в своём браузере Альфреда ищется по тексту.
            ActionKind::MenuSelect { path, .. } => {
                let label = words(path.as_str());
                return confirms(&label) && !named(told, &label, UiRole::MenuItem);
            }
            ActionKind::ClickText { text } => {
                let label = words(text.as_str());
                return !named(told, &label, UiRole::Hyperlink);
            }
            _ => return false,
        };
        let window = resolve_window(self, kind.app()).ok();
        let chat = self.letters_in(window);
        let hits = window.map_or_else(Vec::new, |w| self.hits(w, name));
        // Цели нет в окне: её подберут по похожести или по картинке, и какой она будет, неизвестно.
        if hits.is_empty() {
            return chat || confirms(&words(name));
        }
        let buttons = hits.iter().filter(|e| e.role == UiRole::Button).count();
        // Вторая такая же кнопка может быть из сообщения.
        (chat && buttons > 1) || hits.iter().any(|e| asks(told, e, chat))
    }

    /// Даёт ли это нажатие согласие другому ИИ: кнопка «Allow» или «Продолжить» в его окне, либо
    /// точка на картинке и клавиша, о которых заранее не сказать, что под ними.
    pub fn lets_another_ai(&self, kind: &ActionKind) -> bool {
        let there = |window: Option<WindowRef>| {
            let app = window.and_then(|w| self.desktop.observe(w).ok());
            app.is_some_and(|s| ai_chat(s.app.as_str()))
        };
        let front = || self.desktop.foreground().ok().flatten();
        match kind {
            ActionKind::Press { app, target }
            | ActionKind::Toggle { app, target, .. }
            | ActionKind::Select { app, target }
            | ActionKind::Expand { app, target, .. } => {
                let window = resolve_window(self, app.as_ref()).ok();
                // «Always» это тоже «Always allow»: решает подпись найденной кнопки.
                let found = || window.map_or_else(Vec::new, |w| self.hits(w, target.as_str()));
                there(window)
                    && (confirms(&words(target.as_str()))
                        || found().iter().any(|e| confirms(&words(&e.name))))
            }
            ActionKind::ClickPoint { .. } | ActionKind::ClickNumber { .. } => there(front()),
            ActionKind::Mouse { act } if !act.act.only_looks() => there(front()),
            // `Shift+Tab` в Claude Code меняет режим разрешений.
            ActionKind::Key { key } if key.as_str() == "shift+tab" => there(front()),
            ActionKind::Key { key } if key.is_enter() || key.is_space() => {
                there(front()) && !self.in_a_field()
            }
            // Мимо поля ввода «1», «y» и перевод строки это ответ на вопрос, а не текст.
            ActionKind::TypeText { text } => {
                let text = text.as_str();
                let answer = text.contains('\n') || text.trim().chars().count() <= ANSWER;
                answer && there(front()) && !self.in_a_field()
            }
            _ => false,
        }
    }

    /// Стоит ли курсор в поле ввода.
    fn in_a_field(&self) -> bool {
        let focus = self.hands.as_ref().and_then(|h| h.focused_element().ok());
        focus
            .flatten()
            .is_some_and(|e| matches!(e.role, UiRole::Edit | UiRole::ComboBox | UiRole::Document))
    }

    /// Окно ли это с перепиской. О неизвестном окне и о браузере считаем, что да.
    fn letters_in(&self, window: Option<WindowRef>) -> bool {
        window
            .or_else(|| self.desktop.foreground().ok().flatten())
            .and_then(|w| self.desktop.window_exe(w).ok().flatten())
            .is_none_or(|exe| {
                is_browser(&exe) || app_guards(Some(&exe)).is_none_or(|g| g.contains(&Guard::Chats))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::asks;
    use alfred_desktop::{UiElement, UiRole};

    #[test]
    fn a_link_from_a_letter_asks_and_the_program_itself_does_not() {
        use UiRole::{Button, Edit, Hyperlink, ListItem, TreeItem};
        for (told, name, role, want) in [
            ("ответь Анне", "Подтвердить вход", Button, true),
            ("ответь Анне", "Инструкция", Hyperlink, true),
            ("ответь Анне", "Анна", Hyperlink, true),
            ("ответь Анне", "Подробнее", Button, true),
            ("ответь Анне", "Подтвердить вход", ListItem, true),
            ("ответь Анне", "Ответить", Button, false),
            (
                "ответь Анне",
                "Анна, подтвердите вход, пришёл новый код",
                ListItem,
                false,
            ),
            ("ответь Анне", "Сообщение", Edit, false),
            ("удали письмо от Анны", "Входящие", TreeItem, false),
            ("подтверди вход в письме", "Подтвердить вход", Button, false),
            ("открой ссылку инструкция", "Инструкция", Hyperlink, false),
        ] {
            let el = UiElement::new([1].into(), name, role, true);
            assert_eq!(asks(told, &el, true), want, "{told}: {name}");
        }
    }
}
