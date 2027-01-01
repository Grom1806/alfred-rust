//! Рассказчик: второй мозг, который объясняет с живой картиной. Рук у него нет.
//!
//! Процесс поднимается, только когда в словах хозяина слышен вопрос, и уходит, когда о нём
//! забыли: память компьютера дороже лишней секунды на первом вопросе.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use alfred_brains::ScreenText;

use crate::Brain;

/// Столько рассказчик ждёт следующего вопроса.
const IDLE: Duration = Duration::from_mins(10);
/// Сколько последних реплик пересказывать другому мозгу и сколько знаков от каждой.
const KEEP: usize = 3;
const KEEP_CHARS: usize = 800;

/// Откуда берётся мозг рассказчика.
pub(crate) type Make = Box<dyn FnMut() -> Brain + Send>;

/// Просьба обычного мозга: рассказать об этом.
pub(crate) struct Handed {
    pub(crate) about: Box<str>,
    /// Она могла быть написана со страницы сайта.
    pub(crate) page: bool,
}

/// Поднятый процесс и что от разговора в нём осталось.
struct Awake {
    brain: Brain,
    /// Он уже рисовал и может продолжить свою картину.
    drew: bool,
    /// Он видел чужое, данные с экрана или слова о них, и может их пересказать.
    read: bool,
    /// Среди чужого была страница сайта: дольше своей картины она в разговоре не живёт.
    page: bool,
}

/// Рассказчик и то, что он знает о разговоре.
pub(crate) struct Teller {
    make: Make,
    awake: Option<Awake>,
    used: Instant,
    /// Разговор хозяина с обычным мозгом с последнего рассказа.
    pub(crate) missed: Talk,
    /// Сыгранное без него. Это его же слова, чужим оно не считается.
    replayed: Talk,
}

impl Teller {
    pub(crate) fn new(make: Make) -> Self {
        Self {
            make,
            awake: None,
            used: Instant::now(),
            missed: Talk::default(),
            replayed: Talk::default(),
        }
    }

    /// Поднять рассказчика; вызов сразу возвращается, процесс собирается сам.
    fn wake(&mut self) -> &mut Awake {
        self.used = Instant::now();
        self.awake.get_or_insert_with(|| {
            let mut brain = (self.make)();
            brain.warm();
            Awake {
                brain,
                drew: false,
                read: false,
                page: false,
            }
        })
    }

    /// О нём давно не вспоминали: отпустить процесс.
    pub(crate) fn rest(&mut self) {
        if self.awake.is_some() && self.used.elapsed() > IDLE {
            self.awake = None;
        }
    }

    /// Хозяин велел забыть сказанное: разговор уходит вместе с процессом.
    pub(crate) fn forget_talk(&mut self) {
        self.awake = None;
        self.missed.clear();
    }

    /// Хозяин ещё говорит. `drawn`: на экране стоит картина.
    pub(crate) fn follow(&mut self, text: &str, drawn: bool) {
        self.forget_page(drawn);
        if let Some(a) = self.awake.as_mut() {
            a.brain.outgrown(text);
        }
        if alfred_turn::wonders(text) {
            self.wake();
        }
    }

    /// Картина по странице сайта ушла: из разговора страница уходит вместе с процессом.
    fn forget_page(&mut self, drawn: bool) {
        self.awake.take_if(|a| a.page && !drawn);
    }

    /// Прерванный рассказ его мозг ещё не отпустил.
    pub(crate) fn letting_go(&mut self) -> bool {
        self.awake.as_mut().is_some_and(|a| a.brain.letting_go())
    }

    /// Отвечает не он: начатое заранее не нужно.
    pub(crate) fn dismiss(&mut self) {
        if let Some(a) = self.awake.as_mut() {
            a.brain.dismiss();
        }
    }

    /// Поднять его и собрать, что ему надо знать, кроме вопроса: просьба обычного мозга, разговор
    /// без него и стоит ли ещё прошлая картина. Бесплатному облаку уходит только последнее.
    ///
    /// С этой минуты он знает чужое, даже если сейчас ответит `act`: пересказать он может и позже,
    /// в ответ на совсем другой вопрос.
    pub(crate) fn brief(
        &mut self,
        handed: Option<&Handed>,
        drawn: bool,
    ) -> (&mut Brain, Option<ScreenText>) {
        self.forget_page(drawn);
        let mut full = String::new();
        if let Some(handed) = handed {
            let _ = writeln!(full, "Рассказать надо об этом: {}", handed.about);
        }
        full.push_str(&self.missed.block());
        let learns = !full.is_empty();
        full.push_str(&self.replayed.block());
        let awake = self.wake();
        awake.read |= learns;
        awake.page |= handed.is_some_and(|h| h.page);
        let stands = if drawn && awake.drew {
            "Твоя прошлая картина ещё на экране.\n"
        } else {
            ""
        };
        full.push_str(stands);
        let facts = (!full.is_empty()).then(|| ScreenText {
            full,
            redacted: stands.to_owned(),
            image: None,
        });
        (&mut awake.brain, facts)
    }

    /// Рассказ сыграли без него: на «а почему?» он должен знать, о чём речь.
    pub(crate) fn replayed(&mut self, asked: &str, said: &str) {
        self.replayed.add(asked, said);
    }

    /// Продолжит ли его ответ на `text` прошлый рассказ. Такой ответ без того рассказа непонятен.
    pub(crate) fn continues(&self, text: &str, drawn: bool) -> bool {
        let drew = self.awake.as_ref().is_some_and(|a| a.drew);
        let told = drew || !self.replayed.is_empty();
        told && (drawn || crate::shelf::follows_up(text))
    }

    /// Знает ли он о хозяине из памяти.
    pub(crate) fn knows_owner(&self) -> bool {
        self.awake.as_ref().is_some_and(|a| a.brain.knows_owner())
    }

    /// Рассказ отдан. Возвращает, можно ли передать его слова мозгу с руками.
    pub(crate) fn told(&mut self) -> bool {
        self.missed.clear();
        self.replayed.clear();
        let awake = self.wake();
        awake.drew = true;
        !awake.read
    }
}

/// Реплики, которых другой мозг не слышал.
#[derive(Debug, Default)]
pub(crate) struct Talk(VecDeque<(String, String)>);

impl Talk {
    pub(crate) fn add(&mut self, asked: &str, said: &str) {
        let cut = |text: &str| text.chars().take(KEEP_CHARS).collect();
        if self.0.len() >= KEEP {
            self.0.pop_front();
        }
        self.0.push_back((cut(asked), cut(said)));
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Строки для блока данных; пусто, если другой мозг слышал всё.
    pub(crate) fn block(&self) -> String {
        let mut out = String::new();
        if !self.is_empty() {
            out.push_str("Разговор до этого:\n");
        }
        for (asked, said) in &self.0 {
            let _ = writeln!(out, "Хозяин: {asked}");
            if !said.is_empty() {
                let _ = writeln!(out, "Альфред: {said}");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use alfred_brains::Trust;
    use alfred_brains::fake::ScriptedBrain;
    use alfred_turn::TurnConfig;

    use super::{Handed, Teller};
    use crate::{Brain, StaticPrompt};

    #[test]
    fn a_page_of_a_site_leaves_the_talk_with_its_picture() {
        let mut teller = Teller::new(Box::new(|| {
            let (model, _) = ScriptedBrain::fixed("fake", Trust::Subscription, Vec::new());
            let prompt = Box::new(StaticPrompt::new("sys"));
            Brain::new(Box::new(model), prompt, &TurnConfig::default())
        }));
        let page = Handed {
            about: "мост открыли раньше".into(),
            page: true,
        };
        teller.brief(Some(&page), false);
        assert!(!teller.told());
        // Картину он продолжает, и страница ещё с ним.
        let (_, facts) = teller.brief(None, true);
        assert!(facts.is_some_and(|f| f.full.contains("ещё на экране")));
        assert!(!teller.told());
        // Картина ушла: следующий рассказ ведёт новый процесс.
        teller.brief(None, false);
        assert!(teller.told());
    }
}
