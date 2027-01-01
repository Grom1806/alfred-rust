//! Первое предложение ответа звучит, пока мозг пишет остальные.
//!
//! Движок произносит строку `say`, когда она дописана. Ответ в три предложения мозг пишет до секунды с
//! лишним, и всё это время хозяин слушал бы тишину. Здесь из строки, которая ещё пишется, берутся
//! законченные куски, те же, на какие её всё равно нарезал бы голос, а остаток движок отдаёт, как обычно.
//!
//! Только первая строка первого ответа: до неё ничего не сделано, и движок говорит её слово в слово.

use alfred_turn::CUT;
use alfred_voice::SentenceChunker;

/// Начала слов, которых Альфред сам не произносит: те же, что в `plan/spoken.rs` движка. Решает о них
/// он, поэтому предложение с таким словом ждёт его.
const NEVER: [&str; 3] = ["музык", "песн", "песен"];

/// Строка `say`, которая ещё пишется.
#[derive(Default)]
pub(crate) struct Ahead {
    /// Начало ответа. `None`: вперёд говорить нечего или уже поздно.
    line: Option<String>,
    cutter: SentenceChunker,
    /// Сколько байт её слов уже у нарезчика.
    read: usize,
    /// Что уже отдано голосу: начало её слов.
    said: String,
}

impl Ahead {
    /// `on`: слова первой строки хозяин услышит как есть.
    pub(crate) fn new(on: bool) -> Self {
        Self {
            line: on.then(String::new),
            ..Self::default()
        }
    }

    /// Начало строки уже звучит.
    pub(crate) const fn is_begun(&self) -> bool {
        !self.said.is_empty()
    }

    /// Мозг написал ещё кусок. Возвращает слова, которые можно произнести сейчас.
    pub(crate) fn hear(&mut self, chunk: &str) -> Option<String> {
        let mut line = self.line.take()?;
        line.push_str(chunk);
        let answer = line.trim_start();
        // Дописанную строку скажет движок, оборванную не скажет никто.
        if answer.contains('\n') || answer.contains(CUT) {
            return None;
        }
        let Some((word, text)) = answer.split_once(char::is_whitespace) else {
            if "say".starts_with(&answer.to_ascii_lowercase()) {
                self.line = Some(line);
            }
            return None;
        };
        if !word.eq_ignore_ascii_case("say") {
            return None;
        }
        let mut cut = Vec::new();
        self.cutter.push(&text[self.read..], &mut cut);
        self.read = text.len();
        // Вместе с пробелом за куском: по нему голос и видит, что предложение кончилось.
        let left = text[text.len() - self.cutter.held()..].trim_start();
        let ready = text[self.said.len()..text.len() - left.len()].to_owned();
        if !cut.is_empty() {
            if ready.split(|c: char| !c.is_alphabetic()).any(is_never) {
                return None;
            }
            self.said.push_str(&ready);
        }
        self.line = Some(line);
        (!cut.is_empty()).then_some(ready)
    }

    /// Чего из слов движка `text` голос ещё не говорил. `None`: он не начинал или начал не то, тогда
    /// звучат все.
    pub(crate) fn rest<'t>(&mut self, text: &'t str) -> Option<&'t str> {
        self.line = None;
        let said = std::mem::take(&mut self.said);
        let mut left = text.chars();
        for letter in said.chars().filter(|c| !c.is_whitespace()) {
            left.find(|c| !c.is_whitespace()).filter(|c| *c == letter)?;
        }
        (!said.is_empty()).then(|| left.as_str().trim_start())
    }
}

fn is_never(word: &str) -> bool {
    let word = word.to_lowercase();
    NEVER.iter().any(|start| word.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Что прозвучало до конца строки, если мозг пишет по букве, и остаток.
    fn told(answer: &str) -> (Vec<String>, Option<String>) {
        let mut ahead = Ahead::new(true);
        let letters = answer.chars().map(String::from);
        let early = letters.filter_map(|c| ahead.hear(&c)).collect();
        let line = answer.trim_start().lines().next().unwrap();
        let text = line.split_once(' ').map_or("", |(_, text)| text.trim());
        (early, ahead.rest(text).map(str::to_owned))
    }

    #[test]
    fn whole_sentences_sound_before_the_line_ends() {
        let (early, rest) =
            told("\nSay Плюс три, облачно. К вечеру 2.5 мм дождя. Возьмите зонт.\ndone\n");
        assert_eq!(early, ["Плюс три, облачно. ", "К вечеру 2.5 мм дождя. "]);
        assert_eq!(rest.as_deref(), Some("Возьмите зонт."));
        // Длинное первое предложение начинает звучать с запятой, как и всегда.
        let (early, rest) =
            told("say Это столица Казахстана, город на реке Ишим, новый и ветреный.\n");
        assert_eq!(early, ["Это столица Казахстана, город на реке Ишим, "]);
        assert_eq!(rest.as_deref(), Some("новый и ветреный."));
    }

    #[test]
    fn everything_else_waits_for_the_engine() {
        for answer in [
            "say Готово.\ndone\n",
            "open notepad\nsay Открыл. Что дальше? Скажите.\n",
            "type Привет. Как дела? Хорошо.\n",
            "sayonara Раз. Два. Три.\n",
        ] {
            assert_eq!(told(answer), (Vec::new(), None), "{answer}");
        }
        let mut off = Ahead::new(false);
        assert_eq!(off.hear("say Раз. Два."), None);
        // Строка пришла сразу целиком: движок скажет её сейчас же.
        let mut whole = Ahead::new(true);
        assert_eq!(whole.hear("say Раз. Два.\ndone\n"), None);
        assert_eq!(whole.rest("Раз. Два."), None);
    }

    #[test]
    fn words_the_engine_drops_or_changes_are_left_to_it() {
        let (early, rest) = told("say Я рядом. Могу включить музыку. Или помолчим вместе.\n");
        assert_eq!(early, ["Я рядом. "]);
        assert!(rest.is_some());
        let mut ahead = Ahead::new(true);
        assert_eq!(ahead.hear("say Раз. Два"), Some("Раз. ".to_owned()));
        // Связь оборвалась, и мозг ответил заново другими словами.
        assert_eq!(ahead.hear(CUT), None);
        assert_eq!(ahead.hear("say Три. Четыре. Пять"), None);
        assert_eq!(ahead.rest("Три. Четыре. Пять."), None);
    }
}
