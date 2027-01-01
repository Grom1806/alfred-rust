//! Холст в контексте мозга: что лежит на листе программы, рядом с картой кнопок.
//!
//! Всё считается на этом компьютере, кадр наружу не уходит и не хранится. Личные программы
//! (банки, пароли, почта, переписка, браузеры) не снимаются никогда.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use alfred_desktop::{
    ContentItem, ContentKind, ContentLimits, Desktop, UiElement, UiHands, UiRect, UiRole,
    WindowEyes, WindowFrame,
};
use alfred_domain::{AppId, WindowRef};
use alfred_sight::{Label, canvas_area, describe, look_at};

use crate::{Clock, Executor, IntentLog};

/// Дольше контекст мозга холст не ждёт: лучше ответить без него, чем опоздать.
const WAIT: Duration = Duration::from_millis(150);
/// Знаков на холст в контексте мозга.
const CANVAS_CHARS: usize = 700;
/// Объектов программы на одно окно.
const MAX_OBJECTS: usize = 200;

/// Не личное ли это окно: программа, её файл и заголовок. Любое сомнение значит личное. Нужно и
/// тому, кто снимает позже разрешения: за это время в том же окне могли открыть другое.
#[must_use]
pub fn may_show(desktop: &impl Desktop, window: WindowRef) -> bool {
    let Ok(state) = desktop.observe(window) else {
        return false;
    };
    if !alfred_app_maps::may_capture(state.app.as_str()) {
        return false;
    }
    // Не удалось узнать exe — отказ.
    match desktop.window_exe(window) {
        Ok(Some(exe)) if !alfred_app_maps::may_capture(&exe) => return false,
        Err(_) => return false,
        _ => {}
    }
    // Заголовок самого окна обязан читаться.
    let Ok(Some(title)) = desktop.window_title(window) else {
        return false;
    };
    !alfred_app_maps::surely_private(&title)
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Подключить глаза: холст программы виден мозгу вместе с кнопками.
    #[must_use]
    pub fn with_eyes(mut self, eyes: Arc<dyn WindowEyes>) -> Self {
        self.eyes = Some(eyes);
        self
    }

    /// Можно ли снять это окно (облаку или локальному холсту): программа не личная, заголовок
    /// читается и не личный. Соседние окна программы не в счёт: снимается одно это окно.
    /// Не узнали, чьё окно или какой заголовок, — нельзя.
    #[must_use]
    pub fn capture_allowed(&self, window: WindowRef) -> bool {
        // Красное окно полного доступа решает хозяин: мозг его не видит.
        !self.asks_full() && may_show(&self.desktop, window)
    }

    /// Холст окна словами. `None`: глаз нет, программа личная, холста нет или не успели.
    pub(crate) fn canvas_text(
        &self,
        window: WindowRef,
        app: &AppId,
        elements: &[UiElement],
        names: Option<&mpsc::Receiver<Vec<Label>>>,
    ) -> Option<String> {
        let eyes = Arc::clone(self.eyes.as_ref()?);
        // Без единой кнопки не понять, где кончается лента и начинается лист.
        let controls = controls(elements);
        if controls.is_empty()
            || !alfred_app_maps::may_capture(app.as_str())
            || !self.capture_allowed(window)
        {
            return None;
        }
        // Прошлый просмотр ещё висит на зависшей программе: второго рядом не будет.
        let busy = Arc::clone(&self.looking);
        if Arc::strong_count(&busy) > 2 {
            return None;
        }
        // Картинка и текст читаются рядом с именами от программы (`start_reading`).
        let (read, texts) = mpsc::channel();
        let wait = self.look_wait.unwrap_or(WAIT);
        let until = Instant::now() + wait;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("alfred-canvas".into())
            .spawn(move || {
                if let Some((frame, area)) = see(eyes.as_ref(), window, &controls) {
                    std::thread::scope(|s| {
                        s.spawn(|| read.send(written(eyes.as_ref(), &frame, area)));
                        let _ = tx.send(look_at(&frame, area));
                    });
                }
                drop(busy);
            })
            .ok()?;
        let canvas = rx.recv_timeout(wait).ok().flatten()?;
        // Слова не успели: форма и цвет полезны и без них.
        let mut words: Vec<Label> = Vec::new();
        let left = || until.saturating_duration_since(Instant::now());
        if let Some(more) = names.and_then(|n| n.recv_timeout(left()).ok()) {
            words.extend(more);
        }
        while let Ok(more) = texts.recv_timeout(left()) {
            words.extend(more);
        }
        Some(describe(&canvas, &words, CANVAS_CHARS))
    }
}

/// Поле больше этой доли окна (одна шестая) — сам лист, а не поле ввода.
const SHEET_SHARE: i64 = 6;

fn apart(a: &UiRect, b: &UiRect) -> bool {
    a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top
}

/// Места кнопок, полей и списков: всё, что не холст. Большое поле ввода не поле: так программы
/// отдают страницу документа или весь лист редактора. Но если рядом с ним, а не вокруг него, есть
/// место побольше (переписка над полем ответа), лист не оно.
#[must_use]
pub fn controls(elements: &[UiElement]) -> Vec<UiRect> {
    let size = |r: &UiRect| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    let whole = elements
        .iter()
        .filter_map(|e| e.rect)
        .filter(|r| !r.is_empty())
        .reduce(|a, b| UiRect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .map_or(0, |r| size(&r));
    elements
        .iter()
        .filter(|e| e.role.is_control())
        .filter(|e| {
            e.role != UiRole::Edit
                || e.rect.is_none_or(|r| {
                    size(&r) * SHEET_SHARE < whole
                        || elements
                            .iter()
                            .filter_map(|other| other.rect)
                            .any(|other| size(&other) > size(&r) && apart(&other, &r))
                })
        })
        .filter_map(|e| e.rect)
        .collect()
}

/// Снять окно и найти в нём холст. Личные программы отсекает вызывающий.
#[must_use]
pub fn see(
    eyes: &dyn WindowEyes,
    window: WindowRef,
    controls: &[UiRect],
) -> Option<(WindowFrame, UiRect)> {
    let frame = eyes.frame(window)?;
    let area = canvas_area(frame.rect, controls)?;
    Some((frame, area))
}

/// Строки текста на холсте.
#[must_use]
pub fn written(eyes: &dyn WindowEyes, frame: &WindowFrame, area: UiRect) -> Vec<Label> {
    eyes.read(frame, area)
        .into_iter()
        .map(|l| Label {
            rect: l.rect,
            text: l.text,
            selected: false,
        })
        .collect()
}

/// Объекты окна, которые называет сама программа: фигуры, ячейки, абзацы. Пусто, если не умеет.
#[must_use]
pub fn objects(hands: &dyn UiHands, window: WindowRef) -> Vec<Label> {
    let limits = ContentLimits {
        max_items: MAX_OBJECTS,
    };
    let content = hands.content(window, limits, WAIT).unwrap_or_default();
    labels(&content.items)
}

/// Имена объектов окна как надписи холста.
pub(crate) fn labels(items: &[ContentItem]) -> Vec<Label> {
    items
        .iter()
        // Документ это сам лист, а поле уже есть среди кнопок.
        .filter(|i| !matches!(i.kind, ContentKind::Document | ContentKind::Field))
        .filter(|i| !i.name.is_empty())
        .take(MAX_OBJECTS)
        .map(|i| Label {
            rect: i.rect,
            text: i.name.clone(),
            selected: i.selected,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Живая проба: страница текстового редактора пришла полем ввода, и лист искали мимо неё.
    #[test]
    fn a_page_given_as_a_big_field_is_the_sheet_and_a_small_field_is_not() {
        let el = |role, left, top, right, bottom| {
            let mut e = UiElement::new(Box::new([1]), "x", role, true);
            e.rect = Some(UiRect {
                left,
                top,
                right,
                bottom,
            });
            e
        };
        let ribbon = el(UiRole::Button, 0, 0, 1900, 200);
        let field = el(UiRole::Edit, 200, 100, 300, 130);
        let page = el(UiRole::Edit, 500, 220, 1400, 1400);
        let taken = controls(&[ribbon.clone(), field.clone(), page]);
        assert_eq!(taken, controls(&[ribbon, field]));
        assert_eq!(taken.len(), 2);
        // Поле ответа под перепиской велико, но лист не оно.
        let talk = el(UiRole::Other, 0, 0, 900, 700);
        let reply = el(UiRole::Edit, 0, 700, 900, 1000);
        assert_eq!(controls(&[talk, reply]).len(), 1);
    }
}
