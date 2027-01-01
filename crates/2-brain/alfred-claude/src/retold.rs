//! Ответ, который после обрыва связи пришёл второй раз.
//!
//! Поток оборвался посреди ответа, и CLI сам просит его заново: либо строка `system/api_retry` и
//! снова куски с первого слова, либо сразу весь ответ целиком. План исполняется построчно, поэтому
//! без этого фильтра сделанное исполнилось бы дважды: текст напечатан два раза (замер 23.12 на
//! поддельном сервере, CLI 2.1.304 и 2.1.357).

use crate::event::BrainEvent;

/// Пропускает из повторного ответа только то, чего ещё не отдавали.
#[derive(Default)]
pub(crate) struct Retold {
    /// Отданный текст идущего блока.
    given: String,
    /// Повторный ответ, пока он слово в слово прежний.
    again: Option<String>,
}

impl Retold {
    /// Событие потока; что из него нужно плану, дописывается в `out`.
    pub(crate) fn pass(&mut self, event: BrainEvent, out: &mut Vec<BrainEvent>) {
        match &event {
            BrainEvent::TextDelta(t) => {
                self.text(t, out);
                return;
            }
            BrainEvent::Retry if !self.given.is_empty() => self.again = Some(String::new()),
            BrainEvent::Text(full) if !self.given.is_empty() => {
                if self.again.is_none() && full.trim() != self.given.trim() {
                    self.again = Some(String::new());
                    self.text(full, out);
                }
                // Повторный ответ кончился раньше прежнего.
                if let Some(short) = self.again.take()
                    && short.trim() != self.given.trim()
                {
                    out.push(BrainEvent::Anew);
                    out.push(BrainEvent::TextDelta(short));
                }
                self.given.clear();
            }
            BrainEvent::Done(_) | BrainEvent::Closed => *self = Self::default(),
            _ => {}
        }
        out.push(event);
    }

    fn text(&mut self, t: &str, out: &mut Vec<BrainEvent>) {
        let Some(mut again) = self.again.take() else {
            self.given.push_str(t);
            out.push(BrainEvent::TextDelta(t.to_owned()));
            return;
        };
        again.push_str(t);
        if again.len() < self.given.len() && self.given.starts_with(&again) {
            self.again = Some(again);
            return;
        }
        if let Some(rest) = again.strip_prefix(&self.given) {
            if !rest.is_empty() {
                out.push(BrainEvent::TextDelta(rest.to_owned()));
            }
        } else {
            out.push(BrainEvent::Anew);
            out.push(BrainEvent::TextDelta(again.clone()));
        }
        self.given = again;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TurnStats;

    fn delta(t: &str) -> BrainEvent {
        BrainEvent::TextDelta(t.into())
    }

    /// Что дошло до плана: куски текста, `|` там, где ответ пошёл иначе.
    fn heard(events: Vec<BrainEvent>) -> String {
        let (mut retold, mut out) = (Retold::default(), Vec::new());
        for event in events {
            retold.pass(event, &mut out);
        }
        out.iter()
            .filter_map(|e| match e {
                BrainEvent::TextDelta(t) => Some(t.as_str()),
                BrainEvent::Anew => Some("|"),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_repeated_answer_goes_on_from_the_break() {
        let start = || vec![delta("type Привет\n"), delta("press От")];
        let whole = "type Привет\npress Отправить\ndone";
        let retried = |new: Vec<BrainEvent>| {
            let mut all = start();
            all.push(BrainEvent::Retry);
            all.extend(new);
            heard(all)
        };
        // Слово в слово, кусками и сразу целиком без объявления повтора.
        let pieces = vec![
            delta("type При"),
            delta("вет\npress Отпра"),
            delta("вить\ndone"),
            BrainEvent::Text(whole.into()),
        ];
        assert_eq!(retried(pieces), whole);
        let mut at_once = start();
        at_once.push(BrainEvent::Text(whole.into()));
        assert_eq!(heard(at_once), whole);
        // Иначе: план узнаёт, что это другой ответ, и получает его с начала.
        let other = vec![delta("focus Поле\n"), delta("type Привет\n")];
        assert_eq!(
            retried(other),
            "type Привет\npress От|focus Поле\ntype Привет\n"
        );
        let short = vec![delta("type Привет"), BrainEvent::Text("type Привет".into())];
        assert_eq!(retried(short), "type Привет\npress От|type Привет");
    }

    #[test]
    fn an_ordinary_answer_passes_untouched() {
        let done = || BrainEvent::Done(TurnStats::default());
        let turn = |t: &str| vec![delta(t), BrainEvent::Text(t.trim_end().into()), done()];
        // Повтор до первого слова ничего не меняет, а следующий ход начинается с чистого листа.
        let mut all = vec![BrainEvent::Retry];
        all.extend(turn("open notepad\ndone\n"));
        all.extend(turn("say Да"));
        assert_eq!(heard(all), "open notepad\ndone\nsay Да");
    }
}
