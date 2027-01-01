//! Откуда берётся запрос мозгу: системный промпт и память хозяина собирает вызывающий.

use alfred_brains::{BrainRequest, ScreenText, Tier};

/// Источник запросов: на каждую фразу собирает [`BrainRequest`].
///
/// Системный промпт держите одним и тем же от хода к ходу: тёплый процесс Claude перезапускается
/// при любой его смене. Всё, что меняется (воспоминания), кладите в реплику `user`.
pub trait PromptSource: Send {
    /// Запрос для фразы хозяина.
    fn request(&mut self, text: &str) -> BrainRequest;

    /// Контекст экрана для ближайшего запроса: источник кладёт его в запрос один раз и забывает,
    /// чтобы старый экран не попал в следующий ход. По умолчанию экран не используется.
    fn set_screen(&mut self, screen: Option<ScreenText>) {
        let _ = screen;
    }

    /// Фраза хозяина отработана: источник с памятью берёт из неё то, что хозяин сказал о себе.
    /// `plan` есть, когда ход дошёл до конца. По умолчанию ничего не запоминается.
    fn note(&mut self, phrase: &str, plan: Option<&alfred_turn::PlanReply>) {
        let _ = (phrase, plan);
    }

    /// Просьбу исполнил код или навык, мозг её не слышал: источник с памятью помнит и её.
    fn done_without(&mut self, phrase: &str, events: &[alfred_domain::TurnEvent]) {
        let _ = (phrase, events);
    }

    /// Фраза начала беседу, а не дело: мозг её слышал, в память она не идёт.
    fn talked(&mut self) {}

    /// Что источник должен сказать хозяину после хода; говорится один раз.
    fn take_notice(&mut self) -> Option<&'static str> {
        None
    }

    /// Хозяин велел забыть: из источника уходит всё, что он успел запомнить о разговоре.
    fn forget_talk(&mut self) {}
}

/// Постоянный промпт без памяти.
#[derive(Debug, Clone)]
pub struct StaticPrompt {
    system: String,
    screen: Option<ScreenText>,
}

impl StaticPrompt {
    /// Источник с неизменным системным промптом.
    #[must_use]
    pub fn new(system: impl Into<String>) -> Self {
        Self {
            system: system.into(),
            screen: None,
        }
    }
}

impl PromptSource for StaticPrompt {
    fn request(&mut self, text: &str) -> BrainRequest {
        let mut req = BrainRequest::new(self.system.as_str(), text);
        req.tier = Tier::for_phrase(text);
        match self.screen.take() {
            Some(s) => req.with_screen(s),
            None => req,
        }
    }

    fn set_screen(&mut self, screen: Option<ScreenText>) {
        self.screen = screen;
    }
}

/// Контекст экрана движка хода в виде, который понимает запрос мозгу.
#[must_use]
pub fn screen_text(built: alfred_turn::ScreenBuilt) -> ScreenText {
    ScreenText {
        full: built.full,
        redacted: built.redacted,
        image: built.image,
    }
}
