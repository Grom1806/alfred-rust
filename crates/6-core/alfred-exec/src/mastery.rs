//! Опыт программ в исполнителе: освоенное на уроках и то, что получалось в настоящей работе.
//! Уроки идут в своём потоке со своей книгой, поэтому книга перечитывается, когда банк сменился.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, UiElement, UiQuery, UiRole};
use alfred_domain::{ActionKind, AppId, Reversibility, command_risk};
use alfred_lessons::tasks::{Check, Sheet, sheet_of};
use alfred_lessons::{Book, Trails};

use crate::ui_ops::LINE_MAX_PX;
use crate::{Clock, Executor, IntentLog};

/// Книга мастерства прежних сборок рядом с картами программ; теперь её записи в банке знаний.
pub const MASTERY_FILE: &str = "mastery.jsonl";
/// Счёт команд из настоящей работы.
const TRAILS_FILE: &str = "trails.jsonl";
/// Знаков на способы с уроков в контексте мозга.
const BOOK_CHARS: usize = 700;
/// Знаков на опыт работы.
const TRAIL_CHARS: usize = 400;

struct Inner {
    book: Book,
    trails: Trails,
}

/// Опыт программ одного исполнителя.
pub(crate) struct Experience {
    inner: Mutex<Inner>,
}

impl Experience {
    /// Нечитаемые файлы не мешают работать: просто без подсказок.
    pub(crate) fn open(dir: &std::path::Path) -> Self {
        let inner = Inner {
            book: Book::open(&dir.join(MASTERY_FILE)).unwrap_or_default(),
            trails: Trails::open(&dir.join(TRAILS_FILE)).unwrap_or_default(),
        };
        Self {
            inner: Mutex::new(inner),
        }
    }

    /// Всё, что мозгу стоит знать о программе до плана; пусто, если опыта нет. Умения под просьбу
    /// `wish` идут первыми.
    pub(crate) fn hints(&self, app: &str, version: &str, wish: &str) -> String {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.book.refresh();
        let mut out = g.book.know_how(app, version, wish, BOOK_CHARS);
        out.push_str(&g.trails.tips(app, version, TRAIL_CHARS));
        out
    }

    /// Освоенный способ, который целиком закрывает простую просьбу хозяина.
    fn direct(&self, app: &str, version: &str, text: &str) -> Option<Vec<String>> {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.book.refresh();
        g.book.direct(app, version, text)
    }

    /// Хозяин поправил дело с этой просьбой: умение, которое его сделало, учится заново.
    fn corrected(&self, app: &str, text: &str) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = g.book.corrected(app, text);
    }

    /// Удался ли в работе шаг освоенного способа. Два срыва подряд, и умение учится заново.
    /// Сверяется с книгой, сам текст шага никуда не пишется.
    pub(crate) fn stepped(&self, app: &str, step: &str, ok: bool) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = g.book.stepped(app, step, ok);
    }

    /// Итог команды в настоящей работе. `step` уже проверен [`command_step`] и картой.
    pub(crate) fn note(&self, app: &str, version: &str, step: &str, ok: bool) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = g.trails.note(app, version, step, ok);
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// План для просьбы `text` из уроков программы впереди, без мозга.
    pub fn known_way(&self, text: &str) -> Option<Vec<String>> {
        // Выученный приём: то же дело с открытым документом, без первого мозга.
        if let Some(draw) = &self.draw
            && let Some(window) = self.desktop.foreground().ok().flatten()
            && let Ok(screen) = self.desktop.observe(window)
            && draw.knows(&screen.app, text)
        {
            return Some(vec![format!("draw {text}")]);
        }
        self.lesson_way(text)
    }

    /// Хозяин поправил дело `text`: выученное на уроках снять и здесь. `drew`: дело делал `draw`,
    /// тогда и его приём.
    pub fn way_corrected(&self, app: &str, text: &str, drew: bool) {
        if let Some(known) = &self.mastery {
            known.corrected(app, text);
        }
        if let Some(draw) = self.draw.as_ref().filter(|_| drew) {
            draw.corrected();
        }
    }

    /// См. [`crate::DrawHands::approved`].
    pub fn drawing_approved(&self) -> bool {
        self.draw.as_ref().is_some_and(|d| d.approved())
    }

    /// Похоже, что `text` умеют без мозга: дёшево, годится для ещё не законченной фразы.
    pub fn may_know_way(&self, text: &str) -> bool {
        let learned = self.draw.as_ref().is_some_and(|draw| {
            self.desktop
                .foreground()
                .ok()
                .flatten()
                .and_then(|window| self.desktop.observe(window).ok())
                .is_some_and(|screen| draw.may_know(&screen.app, text))
        });
        learned || self.lesson_way(text).is_some()
    }

    /// Подпись команды, как она стоит в карте программы. `None`: в карте её нет, это может быть
    /// содержимое документа.
    pub fn map_label(&self, app: &AppId, label: &str) -> Option<String> {
        let maps = self.maps.as_ref()?;
        maps.command(app, label, self.clock.now()).map(|c| c.0)
    }

    fn lesson_way(&self, text: &str) -> Option<Vec<String>> {
        if !alfred_lessons::may_know(text) {
            return None;
        }
        let known = self.mastery.as_ref()?;
        let window = self.desktop.foreground().ok().flatten()?;
        let app = self.desktop.observe(window).ok()?.app;
        known.direct(app.as_str(), &self.desktop.version_hint(window), text)
    }
}

/// Похож ли элемент на лист: документ или поле выше одной строки.
pub(crate) fn is_sheet(e: &UiElement) -> bool {
    e.role == UiRole::Document
        || matches!(e.role, UiRole::Edit | UiRole::Other)
            && e.rect.is_some_and(|r| r.bottom - r.top > LINE_MAX_PX)
}

/// Сколько раз перечитать итог: программа показывает его не сразу.
const RESULT_TRIES: u32 = 5;
const RESULT_PAUSE: Duration = Duration::from_millis(120);

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Где сейчас стоит ввод: спросить до выученного способа, чтобы потом прочитать его итог.
    pub fn sheet_in_focus(&self) -> Option<Sheet> {
        sheet_of(&**self.hands.as_ref()?)
    }

    /// Стоит ли ввод на самом листе и пуст ли лист. Не прочитать или программа личная: считаем, что
    /// нет. Пустое поле «Найти» над документом хозяина листом не считается.
    pub fn sheet_is_clean(&self) -> bool {
        let Some(window) = self.desktop.foreground().ok().flatten() else {
            return false;
        };
        let Some(hands) = self.hands.as_ref().filter(|_| self.capture_allowed(window)) else {
            return false;
        };
        let on_sheet = match self
            .sheet_in_focus()
            .filter(Sheet::writes)
            .map(|s| s.focused().role)
        {
            Some(UiRole::Document) => true,
            // Лист бывает и простым полем, но высоким и единственным: «Найти» в одну строку.
            Some(_) => hands
                .find(window, &UiQuery::new("", None))
                .is_ok_and(|all| {
                    let mut fields = all
                        .iter()
                        .filter(|e| matches!(e.role, UiRole::Document | UiRole::Edit));
                    fields.next().is_some_and(is_sheet) && fields.next().is_none()
                }),
            None => false,
        };
        on_sheet
            && hands
                .focused_value()
                .ok()
                .flatten()
                .is_some_and(|text| text.trim().is_empty())
    }

    /// Называет ли `name` лист окна впереди, где бы ни стоял ввод: документ или поле выше одной
    /// строки (редактор внутри программы документом себя не зовёт). Окно не прочиталось: да.
    pub fn names_the_sheet(&self, name: &str) -> bool {
        let Some(hands) = self.hands.as_ref() else {
            return false;
        };
        let front = self.desktop.foreground().ok().flatten();
        front
            .and_then(|w| hands.find(w, &UiQuery::new(name, None)).ok())
            .is_none_or(|found| found.iter().any(is_sheet))
    }

    /// Виден ли в окне впереди итог `check` (строка проверки задания). `None`: не прочитать, в
    /// том числе в личной программе.
    pub fn result_holds(&self, check: &str, sheet: Option<&Sheet>) -> Option<bool> {
        let hands = self.hands.as_ref()?;
        let check = Check::parse(check)?;
        let mut told = None;
        for ask in 0..RESULT_TRIES {
            if ask > 0 {
                self.clock.sleep(RESULT_PAUSE);
            }
            let window = self.desktop.foreground().ok().flatten()?;
            if !self.capture_allowed(window) {
                return None;
            }
            told = check.holds(&**hands, window, sheet, false);
            if told == Some(true) {
                break;
            }
        }
        told
    }
}

/// Команда программы в шаге: глагол и подпись. Значения, набранный текст и опасное не берутся.
pub(crate) fn command_step(kind: &ActionKind) -> Option<(&'static str, &str)> {
    let (verb, label) = match kind {
        ActionKind::Press { target, .. } => ("press", target.as_str()),
        ActionKind::Toggle { target, .. } => ("toggle", target.as_str()),
        ActionKind::Expand { target, .. } => ("expand", target.as_str()),
        _ => return None,
    };
    (command_risk(label) == Reversibility::Reversible).then_some((verb, label))
}
