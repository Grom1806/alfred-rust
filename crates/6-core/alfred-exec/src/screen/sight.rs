//! Что из окна можно показать мозгу картинкой.
//!
//! Картинка говорит то же, что слова экрана, и дверь у них одна: обычная программа, папки и консоль
//! открыты, почту и переписку открывает просьба о них, из браузера идёт одна проверенная страница.
//! Банк, пароли и чужие компьютеры закрыты всегда, что бы ни стояло в таблице защиты: снимок хозяин
//! разрешил «кроме банка и паролей». Код входа и пароль, которых мозг не получил бы словами,
//! закрашиваются на кадре раньше, чем он станет картинкой.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::Duration;

use alfred_app_maps::workplace;
use alfred_desktop::{
    Desktop, ElementState, UiElement, UiQuery, UiRect, UiRole, WindowEyes, WindowFrame,
};
use alfred_domain::{ActionKind, Guard, Held, MouseDo, Target, WindowRef};
use alfred_pocket::hide_codes;

use super::page::{PageSight, most_of};
use super::{ai_chat, app_guards, error, guards_of};
use crate::{Clock, Executor, IntentLog};

/// Что из окна уходит картинкой.
#[derive(Clone)]
pub(crate) enum Sight {
    /// Окно обычной программы как есть.
    Whole,
    /// Окно с закрашенными кодами и паролями.
    Veiled(Veil),
    /// Одна страница браузера, без вкладок и строки адреса.
    Page(Arc<PageSight>),
}

/// Что на кадре закрашивается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Veil {
    /// Почта и переписка: коды входа и пароли.
    Letters,
    /// Папки, консоль, чаты с ИИ и страницы: пароли. Число рядом со словом «код» здесь товар.
    Rest,
}

impl Sight {
    /// Чем закрывается текст этого окна; у обычной программы ничем.
    pub(crate) fn veil(&self) -> Option<Veil> {
        match self {
            Self::Whole => None,
            Self::Veiled(veil) => Some(*veil),
            Self::Page(page) if page.letters() => Some(Veil::Letters),
            Self::Page(_) => Some(Veil::Rest),
        }
    }
}

/// Как исполнить строку мыши по снимку, который видел мозг.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnShot {
    /// Как она написана.
    AsIs,
    /// Там элемент с именем: нажать его по имени. Тогда о нём судят те же правила, что и о кнопке,
    /// названной словами.
    Press(Target),
    /// На странице у этого места нет имени, а мышью по голому месту на ней не щёлкают.
    Nameless,
    /// В папках и консоли двойной щелчок, правая кнопка и протяжка запускают, вставляют и переносят.
    NotHere,
}

/// Меньше этого знаков называет страница, которая рисует себя сама: таблица, доска, просмотр файла.
const FEW_LETTERS: usize = 200;
/// Срок на вопрос, что вписано в поля страницы. Не ответила: читается сама картинка.
const FIELDS_WAIT: Duration = Duration::from_millis(300);
/// Слово короче этого бывает и паролем, и предлогом: одинаковые закрашиваются, только если длиннее.
const RARE: usize = 4;
/// Больше этого сверок слов на одну строку не делается: такая строка закрывается целиком.
const COMPARED: usize = 1 << 20;

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Чем окно можно показать картинкой. `None`: ничем.
    pub(crate) fn sight_of(&self, window: WindowRef) -> Option<Sight> {
        if self.capture_allowed(window) {
            return Some(Sight::Whole);
        }
        // Красное окно полного доступа решает хозяин: мозг его не видит.
        if self.asks_full() {
            return None;
        }
        if self.browser_in(window) {
            let page = self.page_sight(window)?;
            return Some(Sight::Page(Arc::new(page)));
        }
        self.veil_of(window).map(Sight::Veiled)
    }

    /// Можно ли снимать это окно программы: мозгу и самому коду, чтобы увидеть, отозвалось ли оно.
    /// Окно браузера целиком не снимается никогда.
    pub(crate) fn picture_allowed(&self, window: WindowRef) -> bool {
        self.capture_allowed(window)
            || !self.asks_full() && !self.browser_in(window) && self.veil_of(window).is_some()
    }

    /// Есть ли смысл просить картинку окна впереди. О странице судит последний экран, саму её
    /// проверит снимок.
    pub fn may_picture(&self) -> bool {
        let front = self.desktop.foreground().ok().flatten();
        self.can_look()
            && front.is_some_and(|front| {
                if self.browser_in(front) {
                    !self.asks_full() && self.page_site().is_some()
                } else {
                    self.picture_allowed(front)
                }
            })
    }

    /// Снимок всё ещё можно отдать: впереди то же, и оно не стало закрытым.
    pub(crate) fn still_sight(&self, window: WindowRef, sight: &Sight) -> bool {
        self.desktop.foreground().ok().flatten() == Some(window)
            && match sight {
                Sight::Whole => self.capture_allowed(window),
                Sight::Veiled(_) => self.picture_allowed(window),
                Sight::Page(page) => !self.asks_full() && self.still_page(window, page),
            }
    }

    /// Что закрасить в окне программы, которую снимать целиком нельзя. `None`: окно закрыто.
    fn veil_of(&self, window: WindowRef) -> Option<Veil> {
        let app = self.desktop.observe(window).ok()?.app;
        let title = self.desktop.window_title(window).ok().flatten()?;
        let exe = self.desktop.window_exe(window).ok()?;
        let file = exe.as_deref().and_then(|e| e.rsplit(['\\', '/']).next());
        let mut guards = guards_of(Some(&app), Some(&title))?;
        if let Some(file) = file {
            guards.extend(app_guards(Some(file))?);
        }
        if guards.is_empty() {
            let known = workplace(app.as_str()) && file.is_none_or(workplace);
            return known.then_some(Veil::Rest);
        }
        if guards.iter().any(|g| *g != Guard::Chats) {
            return None;
        }
        let leave = self.leave_in(Some(window), self.told_of(&app));
        let ai = ai_chat(app.as_str()) || file.is_some_and(ai_chat);
        let veil = if ai { Veil::Rest } else { Veil::Letters };
        leave.opens(&guards).then_some(veil)
    }

    /// Кадр таким, каким его увидит мозг: одна страница, закрытое закрашено. `None`: за картинку
    /// нельзя поручиться, и её не будет.
    pub(crate) fn veiled(
        &self,
        eyes: &dyn WindowEyes,
        window: WindowRef,
        frame: &WindowFrame,
        sight: &Sight,
    ) -> Option<WindowFrame> {
        let hands = self.hands.as_ref()?;
        let veil = sight.veil()?;
        let (mut view, mut hidden) = if let Sight::Page(page) = sight {
            // Пока снимали, хозяин мог открыть другую вкладку.
            if !self.still_page(window, page) {
                return None;
            }
            let view = frame.cut(page.area)?;
            // Имя поля не говорит, что в нём вписано, а на картинке это видно.
            let fields = page.inside.iter().filter(|e| field(e));
            let fields: Vec<UiElement> = fields.cloned().collect();
            let written = if fields.is_empty() {
                Vec::new()
            } else {
                hands.states(window, &fields, FIELDS_WAIT)
            };
            let told = written.iter().flatten().filter(|s| s.value.is_some());
            let unread = told.count() < fields.len();
            let texts = filled(&page.inside, &written);
            let texts: Vec<_> = texts.iter().map(|(text, r)| (&**text, *r)).collect();
            let mut hidden = self.secret_places(&texts, veil);
            hidden.extend(page.over.iter().copied().map(Some));
            // Закрасить нечего или вместе со всей страницей: картинки нет.
            if hidden
                .iter()
                .any(|r| r.is_none_or(|r| most_of(r, page.area)))
            {
                return None;
            }
            let letters = page.inside.iter().map(|e| e.name.chars().count());
            if unread || letters.sum::<usize>() < FEW_LETTERS {
                hidden.extend(self.read_secrets(eyes, &view, veil).unwrap_or_default());
            }
            (view, hidden)
        } else {
            // Прочитать картинку нечем: что на ней написано, не проверить.
            let mut hidden = self.read_secrets(eyes, frame, veil)?;
            let all = hands
                .find(window, &UiQuery::new("", None))
                .unwrap_or_default();
            hidden.extend(self.secret_places(&named(&all), veil));
            // Рамка вокруг всей переписки закрыла бы и её: слова в ней уже нашло чтение картинки.
            hidden.retain(|r| r.is_some_and(|r| !most_of(r, frame.rect)));
            (frame.clone(), hidden)
        };
        hidden.sort_unstable_by_key(|r| r.map(|r| (r.top, r.left)));
        for place in hidden.into_iter().flatten() {
            view.cover(place);
        }
        Some(view)
    }

    /// Текст этого окна для мозга без того, что закрашено на снимке.
    pub(crate) fn veiled_text(&self, text: String, veil: Option<Veil>) -> String {
        let shown = match veil {
            None => return text,
            Some(Veil::Letters) => error::without_passwords(&hide_codes(&text)),
            Some(Veil::Rest) => error::without_passwords(&text),
        };
        self.without_mine(shown)
    }

    /// Места закрытого, которое видно только на самой картинке. `None`: прочитать её нечем.
    fn read_secrets(
        &self,
        eyes: &dyn WindowEyes,
        view: &WindowFrame,
        veil: Veil,
    ) -> Option<Vec<Option<UiRect>>> {
        let words = eyes.words(view, view.rect);
        if words.is_empty() {
            return None;
        }
        let words: Vec<(&str, Option<UiRect>)> =
            words.iter().map(|w| (&*w.text, Some(w.rect))).collect();
        Some(self.secret_places(&words, veil))
    }

    /// Места надписей, в которых правило что-то закрывает. Судятся они вместе, в порядке чтения:
    /// «Ваш код» и само число бывают соседними надписями.
    fn secret_places(&self, texts: &[(&str, Option<UiRect>)], veil: Veil) -> Vec<Option<UiRect>> {
        let mut whole = String::new();
        let mut words: Vec<(&str, usize)> = Vec::new();
        for (i, (text, rect)) in texts.iter().enumerate() {
            // Соседние слова одной строки остаются в строке: правило смотрит и на неё.
            let above = i.checked_sub(1).and_then(|i| texts[i].1).zip(*rect);
            let beside = above
                .is_some_and(|(a, b)| b.left >= a.left && b.top < i32::midpoint(a.top, a.bottom));
            whole.push(if beside { ' ' } else { '\n' });
            whole.push_str(text);
            words.extend(text.split_whitespace().map(|w| (w, i)));
        }
        let shown = self.veiled_text(whole.clone(), Some(veil));
        let closed: Vec<_> = closed_words(&whole, &shown)
            .into_iter()
            .filter_map(|i| words.get(i))
            .collect();
        let mut found: BTreeSet<usize> = closed.iter().map(|(_, owner)| *owner).collect();
        // То же слово в другом месте закрывается там тоже.
        let rare = |word: &str| letters_of(word).chars().count() >= RARE;
        let same: HashSet<&str> = closed.iter().map(|(word, _)| letters_of(word)).collect();
        let again = words
            .iter()
            .filter(|(word, _)| rare(word) && same.contains(letters_of(word)));
        found.extend(again.map(|(_, owner)| *owner));
        found.into_iter().map(|i| texts[i].1).collect()
    }

    /// Как исполнить строку мыши `kind` по последнему снимку: названное на странице, в папке и в
    /// переписке нажимается по имени.
    pub fn on_shot(&self, kind: &ActionKind) -> OnShot {
        let click = MouseDo::Click;
        let (number, place, act, held) = match kind {
            ActionKind::ClickNumber { n } => (Some(*n), None, click, Held::default()),
            ActionKind::ClickPoint { x, y } => (None, Some((*x, *y)), click, Held::default()),
            ActionKind::Mouse { act } => {
                let place = act.path.first().map(|p| (p.x, p.y));
                (act.mark, place, act.act, act.held)
            }
            _ => return OnShot::AsIs,
        };
        let Some(shot) = self.seen_shot() else {
            return OnShot::AsIs;
        };
        // Щелчок с клавишей выделяет ещё одно, по имени так не нажать.
        let named = (act == click && held == Held::default())
            .then(|| shot.named(number, place))
            .flatten();
        match (&shot.sight, named) {
            (Sight::Whole, _) => OnShot::AsIs,
            (_, Some((name, id))) => {
                let target = Target::new(&name);
                self.screen.lock().by_shot = Some((name, id));
                OnShot::Press(target)
            }
            (Sight::Page(_), None) => OnShot::Nameless,
            (Sight::Veiled(Veil::Rest), None) if act != click && !act.only_looks() => {
                OnShot::NotHere
            }
            (Sight::Veiled(_), None) => OnShot::AsIs,
        }
    }
}

/// Слово без кавычек, скобок и знаков по краям.
fn letters_of(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Номера слов текста `was`, которых в `now` на их месте нет: их закрыло правило.
fn closed_words(was: &str, now: &str) -> Vec<usize> {
    let split = |text: &'_ str| text.split('\n').count();
    // Закрытое в кавычках бывает в несколько строк: тогда сверяется сразу весь текст.
    let lines: Vec<(&str, &str)> = if split(was) == split(now) {
        was.split('\n').zip(now.split('\n')).collect()
    } else {
        vec![(was, now)]
    };
    let (mut closed, mut before) = (Vec::new(), 0);
    for (was, now) in lines {
        let words: Vec<&str> = was.split_whitespace().collect();
        if was != now {
            let left: Vec<&str> = now.split_whitespace().collect();
            closed.extend(missing(&words, &left).into_iter().map(|i| before + i));
        }
        before += words.len();
    }
    closed
}

/// Какие из слов `was` не дошли до `now`. Порядок у слов прежний, а точки стоят на месте закрытого:
/// из двух одинаковых слов закрыто то, на чьём месте они стоят.
fn missing(was: &[&str], now: &[&str]) -> Vec<usize> {
    if was.len().saturating_mul(now.len()) > COMPARED {
        return (0..was.len()).collect();
    }
    let fits = |i: usize, j: usize| {
        if was[i] == now[j] {
            2
        } else {
            u32::from(now[j].contains('•'))
        }
    };
    let wide = now.len() + 1;
    // Лучшее совпадение остатков: слова `was` с номера `i` и слова `now` с номера `j`.
    let mut best = vec![0; (was.len() + 1) * wide];
    for i in (0..was.len()).rev() {
        for j in (0..now.len()).rev() {
            let both = best[(i + 1) * wide + j + 1] + fits(i, j);
            best[i * wide + j] = both
                .max(best[(i + 1) * wide + j])
                .max(best[i * wide + j + 1]);
        }
    }
    let (mut i, mut j, mut closed) = (0, 0, Vec::new());
    while i < was.len() {
        let here = best[i * wide + j];
        if j < now.len() && fits(i, j) > 0 && here == best[(i + 1) * wide + j + 1] + fits(i, j) {
            if was[i] != now[j] {
                closed.push(i);
            }
            (i, j) = (i + 1, j + 1);
        } else if j < now.len() && here == best[i * wide + j + 1] {
            j += 1;
        } else {
            closed.push(i);
            i += 1;
        }
    }
    closed
}

/// Поле, в которое пишут.
fn field(el: &UiElement) -> bool {
    matches!(el.role, UiRole::Edit | UiRole::ComboBox)
}

/// Имена элементов страницы и их места; к имени поля прибавлено то, что в нём стоит. `written`:
/// состояния полей по порядку.
fn filled<'a>(
    elements: &'a [UiElement],
    written: &'a [Option<ElementState>],
) -> Vec<(Cow<'a, str>, Option<UiRect>)> {
    let mut written = written.iter();
    let texts = elements.iter().map(|e| {
        let state = if field(e) { written.next() } else { None };
        let value = state.and_then(|s| s.as_ref()?.value.as_deref());
        let text = match value.filter(|v| !v.trim().is_empty()) {
            Some(value) if e.name.trim().is_empty() => Cow::Borrowed(value),
            Some(value) => Cow::Owned(format!("{}: {value}", e.name)),
            None => Cow::Borrowed(&*e.name),
        };
        (text, e.rect)
    });
    texts.filter(|(text, _)| !text.trim().is_empty()).collect()
}

/// Имена элементов и их места.
fn named(elements: &[UiElement]) -> Vec<(&str, Option<UiRect>)> {
    let named = elements.iter().filter(|e| !e.name.trim().is_empty());
    named.map(|e| (&*e.name, e.rect)).collect()
}

#[cfg(test)]
mod tests;
