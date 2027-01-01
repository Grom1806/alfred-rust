//! Беседа на лице: Альфред сидит за столом, слушает, думает и говорит. Вопросу, который ждёт «да»,
//! и делу он уступает экран, а возвращается, когда на них досмотрели: садиться ради одного «да» и
//! тут же вставать незачем.

/// Где он сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Talk {
    /// Беседы нет.
    Off,
    /// За столом.
    Here,
    /// Уступил экран вопросу.
    Asks,
    /// Уступил экран делу.
    Works,
    /// Беседа кончена, он договаривает прощание.
    Leaving,
}

impl Talk {
    /// Сидит ли он за столом: с этой отметкой идут строки состояний.
    pub(super) const fn sits(self) -> bool {
        matches!(self, Self::Here | Self::Leaving)
    }

    /// Показывать больше нечего: идущая беседа возвращает его за стол, оконченная отпускает.
    pub(super) const fn idle(self) -> Self {
        match self {
            Self::Here | Self::Asks | Self::Works => Self::Here,
            Self::Off | Self::Leaving => Self::Off,
        }
    }

    /// Экран занимает вопрос или дело, `to`. Прощание они обрывают.
    pub(super) const fn yields(self, to: Self) -> Self {
        match self {
            Self::Here | Self::Asks | Self::Works => to,
            Self::Off | Self::Leaving => Self::Off,
        }
    }

    /// Хозяин заговорил; `works`: дело ещё идёт. Чем кончится сказанное после вопроса, не ясно.
    pub(super) const fn heard(self, works: bool) -> Self {
        match self {
            Self::Asks => Self::Asks,
            Self::Works if works => Self::Works,
            _ => self.idle(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::time::Instant;

    use super::super::stage::Stage;
    use super::super::{ActionId, Cue, Deed, Hidden};

    struct Face(Stage, Instant);

    impl Face {
        /// Что нового на экране после этих событий; `+`: он за столом.
        fn after(&mut self, cues: &[Cue]) -> Vec<String> {
            for cue in cues {
                self.0.cue(cue, self.1);
            }
            let seen = |line: &String| {
                let line: serde_json::Value = serde_json::from_str(line).unwrap();
                let sits = if line["talk"] == true { "+" } else { "" };
                let text = line["text"].as_str().unwrap_or_default();
                format!("{}{sits} {text}", line["state"].as_str().unwrap())
                    .trim()
                    .to_owned()
            };
            self.0.take().iter().map(seen).collect()
        }

        /// То же, когда подошёл срок показанного.
        fn later(&mut self) -> Vec<String> {
            self.1 = self.0.until().unwrap();
            self.0.tick(self.1, None);
            self.after(&[])
        }

        fn sitting() -> Self {
            let mut face = Self(Stage::new(Hidden::default()), Instant::now());
            assert_eq!(face.after(&[Cue::Talk(true)]), ["listen+"]);
            face
        }
    }

    fn say(text: &str) -> Cue {
        Cue::Say(text.into())
    }

    #[test]
    fn he_sits_until_the_farewell_is_said() {
        let mut f = Face(Stage::new(Hidden::default()), Instant::now());
        f.after(&[Cue::Heard, Cue::Busy { long: true }, Cue::SayStart]);
        let warm = [say("Я вас слушаю."), Cue::Talk(true), Cue::TurnDone];
        assert_eq!(f.after(&warm), ["say+ Я вас слушаю."]);
        assert_eq!(f.later(), ["listen+"]);
        // Дальше он сидит сам, и шум его не поднимает.
        assert!(f.0.until().is_none() && f.0.has_wave());
        assert!(f.after(&[Cue::Heard, Cue::Hushed]).is_empty());
        assert!(f.later().is_empty());
        let asked = [Cue::Heard, Cue::Hushed, Cue::Busy { long: true }];
        assert_eq!(f.after(&asked), ["think+"]);
        let answer = [Cue::SayStart, say("Это больно."), Cue::TurnDone];
        assert_eq!(f.after(&answer), ["say+ Это больно."]);
        assert_eq!(f.later(), ["listen+"]);
        // Промолчал и слушает дальше.
        assert_eq!(f.after(&asked), ["think+"]);
        assert!(f.after(&[Cue::TurnDone]).is_empty());
        assert_eq!(f.later(), ["listen+"]);

        // Конец беседы и слова прощания идут к лицу разными путями.
        let bye = || [Cue::SayStart, say("До встречи.")];
        assert!(f.after(&[Cue::Talk(false)]).is_empty());
        assert_eq!(f.after(&bye()), ["say+ До встречи."]);
        assert_eq!(f.later(), ["rest"]);
        let mut f = Face::sitting();
        assert_eq!(f.after(&bye()), ["say+ До встречи."]);
        assert!(f.after(&[Cue::Talk(false)]).is_empty());
        assert_eq!(f.later(), ["rest"]);
        // «Не слушай»: он ещё скажет «Молчу». А после «стоп» говорить нечего.
        let mut f = Face::sitting();
        assert!(f.after(&[Cue::Talk(false), Cue::Rest]).is_empty());
        assert_eq!(f.later(), ["rest"]);
        let mut f = Face::sitting();
        assert_eq!(f.after(&[Cue::Talk(false), Cue::Stopped]), ["rest"]);
    }

    #[test]
    fn a_question_and_a_deed_take_the_screen_and_give_it_back() {
        let id = ActionId::new(1);
        let code = || Cue::Busy { long: false };
        let question = || say("Удалить файл?");
        let mut f = Face::sitting();
        assert_eq!(f.after(&[Cue::Heard, code()]), ["think+"]);
        let asks = [Cue::SayStart, question(), Cue::Ask, Cue::TurnDone];
        assert_eq!(f.after(&asks), ["ask Удалить файл?"]);
        // Ради одного «да» он за стол не садится.
        assert_eq!(f.after(&[Cue::Heard]), ["listen"]);
        assert_eq!(f.after(&[Cue::Hushed, code()]), ["think"]);
        assert_eq!(f.after(&[Cue::Do(id, Deed::default())]), ["do"]);
        let (ok, deed) = (Some(true), None);
        let done = [Cue::Result { id, ok, deed }, Cue::SayStart, say("Удалил.")];
        assert_eq!(f.after(&done), ["done", "say Удалил."]);
        f.after(&[Cue::TurnDone]);
        assert_eq!(f.later(), ["listen+"]);

        // Рассказ с картиной идёт поверх, и когда её закроют, строку повторят.
        assert_eq!(f.after(&[Cue::Heard, code(), Cue::Telling]), ["think+"]);
        f.after(&[Cue::TurnDone]);
        assert_eq!(f.later(), ["listen+"]);
        f.0.repeat();
        assert_eq!(f.after(&[]), ["listen+"]);

        // Вопрос объявлен раньше своих слов, а в ответ хозяин продолжает беседу.
        f.after(&[Cue::Heard, code()]);
        let asks = [Cue::Ask, Cue::SayStart, question(), Cue::TurnDone];
        assert_eq!(f.after(&asks), ["ask Удалить файл?"]);
        assert_eq!(f.after(&[Cue::Heard, Cue::Hushed]), ["listen"]);
        assert_eq!(f.after(&[Cue::Busy { long: true }]), ["think+"]);
        // Беседу кончили, пока на экране вопрос: прощаться садиться незачем.
        f.after(&asks);
        let bye = [Cue::Talk(false), Cue::SayStart, say("До встречи.")];
        assert_eq!(f.after(&bye), ["say До встречи."]);
        assert_eq!(f.later(), ["rest"]);
    }
}
