//! Мозг макета берётся за документ, пока первый мозг ещё думает, и делает его по словам хозяина, а не
//! по их пересказу: пересказ шёл одну-полторы секунды, и мелочи в нём терялись (большие дела, 25.12).

use std::sync::PoisonError;

use alfred_desktop::Desktop;
use alfred_domain::AppId;
use alfred_intent::{file_said, sources, wants_picture};
use alfred_web::ForeignText;

use crate::screen::document::{about, edits_unnamed, elsewhere};
use crate::{Clock, Executor, HandsError, IntentLog, NO_SOURCE};

/// Вместо задания строка `draw` говорит это, когда пересказывать нечего: документ делается по словам
/// хозяина целиком.
pub const AS_SAID: &str = "as said";

/// Над каким документом мозг макета думает наперёд.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftOf {
    /// Над открытым впереди: по словам видно, что просьба о нём.
    Open,
    /// Над ним же, а по словам этого не видно: он уходит мозгу, только если хозяин назвал что-то из
    /// самой таблицы.
    Perhaps,
    /// Над новым.
    New,
}

/// За что мозг макета берётся наперёд в этой просьбе.
#[derive(Debug, Default)]
pub(crate) struct Drafting {
    /// Просьба, первый экран которой ещё собирается.
    asked: Option<Asked>,
    /// Документ, который он делает по словам хозяина.
    offered: Option<Offered>,
}

#[derive(Debug)]
struct Asked {
    words: Box<str>,
    app: AppId,
    of: DraftOf,
    /// Начнёт он, когда прочтут то, что в словах названо.
    waits: bool,
}

#[derive(Debug, Clone)]
struct Offered {
    words: Box<str>,
    app: AppId,
    /// Нужен новый, и его ещё нет.
    new: bool,
}

/// Задание мозгу макета.
#[derive(Debug)]
pub(crate) struct DrawTask {
    pub(crate) app: Option<AppId>,
    pub(crate) topic: Box<str>,
    /// Это слова хозяина целиком; `true`: по ним нужен новый документ.
    pub(crate) his: Option<bool>,
}

/// Что стоит за `as said`: «as said», «as said, название Расходы». `None`: это обычное задание.
fn said_and(topic: &str) -> Option<&str> {
    let head = topic.get(..AS_SAID.len())?;
    let rest = &topic[AS_SAID.len()..];
    let whole = head.eq_ignore_ascii_case(AS_SAID) && !rest.starts_with(char::is_alphanumeric);
    whole.then(|| rest.trim_matches(|c: char| !c.is_alphanumeric()))
}

/// Назван ли в просьбе файл: без его текста документа по ней не сделать.
#[must_use]
pub fn names_file(phrase: &str) -> bool {
    !file_said(phrase).after.is_empty() || !sources(phrase).is_empty()
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// См. [`crate::DrawHands::think_ahead`]. Содержимое открытого уходит мозгу, только если фраза о
    /// документе и он не личный («Пароли.xlsx»); иначе лишь по строке `draw`. Дело по файлу или странице
    /// начнёт [`Self::draft_ahead`].
    pub fn think_ahead(&self, phrase: &str) {
        let Some((d, (app, of))) = self.draw.as_ref().zip(self.draft_target(phrase)) else {
            return;
        };
        let waits = self.has_source(phrase);
        if !waits {
            d.think_ahead(&app, phrase, of, &ForeignText::default());
        }
        let mut drafting = self.drafting.lock().unwrap_or_else(PoisonError::into_inner);
        drafting.asked = Some(Asked {
            words: phrase.into(),
            app,
            of,
            waits,
        });
    }

    /// Первый экран собран, и названное в просьбе прочитано: начать документ, который этого ждал. С этой
    /// минуты [`AS_SAID`] говорит о её словах.
    pub fn draft_ahead(&self) {
        let mut drafting = self.drafting.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(asked) = drafting.asked.take() else {
            return;
        };
        let Asked {
            words,
            app,
            of,
            waits,
        } = asked;
        drafting.offered = self.offer(&words);
        if let Some(d) = self.draw.as_ref().filter(|_| waits)
            && self.has_page(&words)
            && let Ok(source) = self.paper_for_draw(&words, of == DraftOf::New)
            // Без источника новый документ был бы из головы, а открытый мозг макета видит сам.
            && (of != DraftOf::New || !source.is_empty())
        {
            d.think_ahead(&app, &words, of, &ForeignText::new(source));
        }
    }

    fn offer(&self, phrase: &str) -> Option<Offered> {
        let (app, new) = self.drafts(phrase)?;
        let words = phrase.into();
        Some(Offered { words, app, new })
    }

    /// Нужно ли мозгу макета что-то, кроме слов `phrase` и открытого документа.
    fn has_source(&self, phrase: &str) -> bool {
        names_file(phrase) || self.needs_page(phrase)
    }

    /// Прочитана ли страница, если просьба о ней.
    fn has_page(&self, phrase: &str) -> bool {
        self.keeps_page() || !self.needs_page(phrase)
    }

    /// Сделает ли мозг макета документ по одним словам `phrase`, файлам, которые в них названы, и
    /// странице, о которой они: в какой программе и новый ли он.
    pub fn drafts(&self, phrase: &str) -> Option<(AppId, bool)> {
        let d = self.draw.as_ref()?;
        let (app, of) = self.draft_target(phrase)?;
        let sure = of != DraftOf::Perhaps && !wants_picture(phrase) && !edits_unnamed(phrase);
        let takes = || self.has_page(phrase) && d.drafts(&app, self.has_source(phrase));
        (sure && takes()).then_some((app, of == DraftOf::New))
    }

    fn draft_target(&self, phrase: &str) -> Option<(AppId, DraftOf)> {
        if let Some(app) = self.new_document(phrase) {
            return Some((app, DraftOf::New));
        }
        let sure = about(phrase);
        if !sure && elsewhere(phrase) {
            return None;
        }
        let of = if sure {
            DraftOf::Open
        } else {
            DraftOf::Perhaps
        };
        self.open_front().map(|app| (app, of))
    }

    /// Программа, в которой просят сделать новый документ. Открытая впереди не в счёт, пока не сказано
    /// «новый», а «сделай таблицу» перед документом Word это таблица в нём. «Сделай тут доклад» тоже об
    /// открытом, но на странице «тут» это источник, если программа названа.
    fn new_document(&self, phrase: &str) -> Option<AppId> {
        let asked = alfred_intent::new_document(phrase)?;
        if asked.here && !(asked.named && self.front_browser().is_some()) {
            return None;
        }
        let front = self.foreground_app();
        let office = |app: &&AppId| matches!(app.as_str(), "excel" | "word" | "powerpoint");
        let open = match front.as_ref().filter(office) {
            Some(front) if asked.named => *front == asked.app && !asked.new,
            front => front.is_some(),
        };
        (!open).then_some(asked.app)
    }

    /// Задание мозгу макета из строки `draw <topic> @ <app>`. Вместо [`AS_SAID`] встают слова хозяина:
    /// те, с которых документ уже начат, а у выученного дела вся его просьба.
    ///
    /// # Errors
    /// По его словам документа не сделать: пусть первый мозг скажет задание сам.
    pub(crate) fn draw_task(
        &self,
        app: Option<&AppId>,
        topic: &str,
    ) -> Result<DrawTask, HandsError> {
        let Some(more) = said_and(topic) else {
            return Ok(DrawTask {
                app: app.cloned(),
                topic: topic.into(),
                his: None,
            });
        };
        let mut drafting = self.drafting.lock().unwrap_or_else(PoisonError::into_inner);
        if drafting.offered.is_none()
            && let Some((told, _)) = self.told.as_ref()
        {
            drafting.offered = self.offer(told);
        }
        let offered = drafting.offered.clone();
        let offered = offered.ok_or(HandsError::Failed(NO_SOURCE))?;
        let app = app.cloned().unwrap_or(offered.app);
        if !more.is_empty() {
            return Ok(DrawTask {
                app: Some(app),
                topic: format!("{}. {more}", offered.words).into(),
                his: None,
            });
        }
        // Программу успели открыть, и в ней уже есть куда писать.
        let new = offered.new && self.foreground_app().as_ref() != Some(&app);
        Ok(DrawTask {
            app: Some(app),
            topic: offered.words,
            his: Some(new),
        })
    }

    /// Документ сделан: дальше в этом деле речь о нём, а не о новом.
    pub(crate) fn drawn(&self) {
        let mut drafting = self.drafting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(offered) = drafting.offered.as_mut() {
            offered.new = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::said_and;

    #[test]
    fn his_words_are_told_from_a_task() {
        for (topic, more) in [
            ("as said", Some("")),
            ("As said.", Some("")),
            ("as said, название Расходы", Some("название Расходы")),
            ("as saidов", None),
            ("таблица as said", None),
            ("таблица", None),
        ] {
            assert_eq!(said_and(topic), more, "{topic}");
        }
    }
}
