//! Из потока гипотез — события без повторов и с пометкой «устойчиво».

use crate::numbers::whole_numbers;

/// Событие слуха.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EarEvent {
    /// Речь началась. Во время нашей собственной речи это барж-ин: вызывающий глушит синтез.
    SpeechStarted,
    /// Частичный текст.
    ///
    /// `stable == false`: вся текущая гипотеза, она ещё может измениться.
    /// `stable == true`: общий для двух подряд гипотез кусок по словам (если гипотеза
    /// повторилась дословно — вся фраза: это «одна и та же частичная фраза дважды»
    /// из `handle_partial`). Каждый устойчивый кусок приходит один раз.
    Partial {
        /// Текст.
        text: Box<str>,
        /// Подтверждён ли он двумя гипотезами подряд.
        stable: bool,
    },
    /// Тишина дольше предела: речь закончилась.
    SpeechEnded,
    /// Финальная фраза от распознавателя.
    Final {
        /// Текст.
        text: Box<str>,
    },
}

/// Превращает гипотезы распознавателя в [`EarEvent`], не повторяя одно и то же.
#[derive(Debug, Default)]
pub struct Stabilizer {
    speaking: bool,
    prev: String,
    last_stable: String,
}

impl Stabilizer {
    /// Пустой стабилизатор.
    pub fn new() -> Self {
        Self::default()
    }

    /// Речь началась. Повтор без конца между ними игнорируется.
    pub fn speech_started(&mut self, out: &mut Vec<EarEvent>) {
        if !self.speaking {
            self.speaking = true;
            out.push(EarEvent::SpeechStarted);
        }
    }

    /// Речь кончилась.
    pub fn speech_ended(&mut self, out: &mut Vec<EarEvent>) {
        if self.speaking {
            self.speaking = false;
            out.push(EarEvent::SpeechEnded);
        }
    }

    /// Новая гипотеза. Пустая и не изменившаяся не рождают событий.
    pub fn update(&mut self, partial: &str, out: &mut Vec<EarEvent>) {
        let text = whole_numbers(partial.trim());
        let text = text.as_ref();
        if text.is_empty() {
            return;
        }
        let prefix_end = common_word_prefix(text, &self.prev);
        if text != self.prev {
            out.push(EarEvent::Partial {
                text: text.into(),
                stable: false,
            });
            self.prev.clear();
            self.prev.push_str(text);
        }
        let stable = &text[..prefix_end];
        if !stable.is_empty() && stable != self.last_stable {
            out.push(EarEvent::Partial {
                text: stable.into(),
                stable: true,
            });
            self.last_stable.clear();
            self.last_stable.push_str(stable);
        }
    }

    /// Финал. `None` или пусто — берём последнюю гипотезу, чтобы фраза не потерялась.
    pub fn finish(&mut self, final_text: Option<&str>, out: &mut Vec<EarEvent>) {
        let text = final_text
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(self.prev.as_str());
        if !text.is_empty() {
            out.push(EarEvent::Final {
                text: whole_numbers(text).into(),
            });
        }
        self.prev.clear();
        self.last_stable.clear();
    }

    /// Сбросить всё без событий.
    pub fn reset(&mut self) {
        self.speaking = false;
        self.prev.clear();
        self.last_stable.clear();
    }
}

/// Длина (в байтах `a`) общего начала из целых слов.
fn common_word_prefix(a: &str, b: &str) -> usize {
    let mut end = 0;
    for (wa, wb) in a.split_whitespace().zip(b.split_whitespace()) {
        if wa != wb {
            break;
        }
        end = wa.as_ptr() as usize - a.as_ptr() as usize + wa.len();
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(s: &mut Stabilizer, partials: &[&str]) -> Vec<EarEvent> {
        let mut out = Vec::new();
        for p in partials {
            s.update(p, &mut out);
        }
        out
    }

    fn p(text: &str, stable: bool) -> EarEvent {
        EarEvent::Partial {
            text: text.into(),
            stable,
        }
    }

    #[test]
    fn scripted_partials() {
        let mut s = Stabilizer::new();
        let out = feed(
            &mut s,
            &[
                "откр",
                "открой",
                "открой блок",
                "открой блокнот",
                "открой блокнот",
                "открой блокнот",
            ],
        );
        assert_eq!(
            out,
            vec![
                p("откр", false),
                p("открой", false),
                p("открой блок", false),
                p("открой", true),
                p("открой блокнот", false),
                p("открой блокнот", true),
            ]
        );
    }

    #[test]
    fn no_duplicates_for_repeats_and_blanks() {
        let mut s = Stabilizer::new();
        let out = feed(
            &mut s,
            &["", "  ", "привет", "привет", "привет", " привет "],
        );
        assert_eq!(out, vec![p("привет", false), p("привет", true)]);
    }

    #[test]
    fn partial_word_is_not_stable() {
        let mut s = Stabilizer::new();
        let out = feed(&mut s, &["открой блок", "открой блокнот"]);
        assert!(out.contains(&p("открой", true)));
        assert!(!out.contains(&p("открой блок", true)));
    }

    #[test]
    fn final_after_end_uses_recognizer_text() {
        let mut s = Stabilizer::new();
        let mut out = Vec::new();
        s.speech_started(&mut out);
        s.speech_started(&mut out);
        s.update("открой", &mut out);
        s.speech_ended(&mut out);
        s.speech_ended(&mut out);
        s.finish(Some("Открой блокнот"), &mut out);
        assert_eq!(
            out,
            vec![
                EarEvent::SpeechStarted,
                p("открой", false),
                EarEvent::SpeechEnded,
                EarEvent::Final {
                    text: "Открой блокнот".into()
                },
            ]
        );
    }

    #[test]
    fn final_falls_back_to_last_partial() {
        let mut s = Stabilizer::new();
        let mut out = Vec::new();
        s.update("стоп", &mut out);
        out.clear();
        s.finish(None, &mut out);
        assert_eq!(
            out,
            vec![EarEvent::Final {
                text: "стоп".into()
            }]
        );
    }

    #[test]
    fn next_phrase_starts_clean() {
        let mut s = Stabilizer::new();
        let mut out = Vec::new();
        s.update("открой блокнот", &mut out);
        s.update("открой блокнот", &mut out);
        s.finish(None, &mut out);
        out.clear();
        s.update("открой блокнот", &mut out);
        assert_eq!(out, vec![p("открой блокнот", false)]);
    }

    #[test]
    fn reset_drops_state() {
        let mut s = Stabilizer::new();
        let mut out = Vec::new();
        s.speech_started(&mut out);
        s.update("раз", &mut out);
        s.reset();
        out.clear();
        s.finish(None, &mut out);
        assert!(out.is_empty());
        s.speech_started(&mut out);
        assert_eq!(out, vec![EarEvent::SpeechStarted]);
    }
}
