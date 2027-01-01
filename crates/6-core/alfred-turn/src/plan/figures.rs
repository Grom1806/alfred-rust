//! Числа в словах мозга о документе, который ещё только сделан. Строку `say` он пишет тем же ответом,
//! что и `draw`, то есть до самого документа. Однажды таблица вышла верная, а вслух прозвучало «по 29 с
//! каждого из четверых», хотя платили трое (большие дела b032, 25.12). Поэтому число звучит, только если
//! оно стоит в документе, на экране дела или в просьбе.

use alfred_exec::{Clock, ForeignText, IntentLog};

use alfred_desktop::Desktop;

use super::Run;
use super::spoken::sentences;
use crate::TurnEngine;

/// Что мозгу сказать вместо угаданного.
const UNSEEN: &str = "not said to the owner: you wrote it before the document was made, and some of its \
     numbers are neither in it nor on the screen. Its text is above: say it again with the numbers from \
     there";
/// До стольких мозг считает сам: «подорожали две услуги, 2 из 5».
const COUNTS: f64 = 10.0;

/// Документ, сделанный в этом круге: мозг его ещё не видел.
#[derive(Debug)]
pub(super) struct Fresh {
    /// Круг, в котором он сделан.
    pub(super) round: u32,
    /// Что в нём стало.
    pub(super) text: ForeignText,
    /// Ответ хозяину, который считал сам документ. Он прозвучит и без мозга.
    pub(super) answer: Option<ForeignText>,
}

/// Число и сколько в нём знаков после запятой.
type Figure = (f64, i32);

/// Числа текста: «1 234,5» это одно, «15:30» два. Знак не в счёт: долг в таблице стоит с минусом.
fn figures(text: &str) -> Vec<Figure> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    let run = |from: usize| (from..chars.len()).take_while(|at| digit(*at)).count();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !digit(at) {
            at += 1;
            continue;
        }
        let first = run(at);
        let mut whole: String = chars[at..at + first].iter().collect();
        at += first;
        while whole.len() <= 12
            && first <= 3
            && matches!(chars.get(at), Some(' ' | '\u{a0}' | '\u{202f}'))
            && run(at + 1) == 3
        {
            whole.extend(&chars[at + 1..at + 4]);
            at += 4;
        }
        let mut places = 0;
        if matches!(chars.get(at), Some('.' | ',')) && digit(at + 1) {
            places = run(at + 1);
            whole.push('.');
            whole.extend(&chars[at + 1..=at + places]);
            at += 1 + places;
        }
        if let (Ok(value), Ok(places)) = (whole.parse(), i32::try_from(places)) {
            found.push((value, places));
        }
    }
    found
}

/// Стоит ли число среди `known`: таким же, точнее («33,3» это 33,33) или долей («33 %» это 0,33).
fn stands(&(said, places): &Figure, known: &[Figure]) -> bool {
    let unit = 10_f64.powi(places.min(9));
    let same = |value: f64| ((value * unit).round() / unit - said).abs() < 1e-6;
    known
        .iter()
        .any(|&(value, _)| same(value) || same(value * 100.0))
}

/// Что из `text` прозвучит. `known`: числа, которые мозг мог видеть или увидит в документе; `answer`: числа
/// ответа, который прозвучит и без него. Второе значение: угадано ли хоть одно число.
fn heard(text: &str, known: &[Figure], answer: &[Figure]) -> (String, bool) {
    let guessed = figures(text)
        .iter()
        .any(|n| n.0 > COUNTS && !stands(n, known));
    let stays = |part: &&str| {
        let own = figures(part);
        // Угадано одно число, и остальные в той же фразе не лучше: «Мадина получит 7 от Тимура».
        own.is_empty() || !guessed && !own.iter().all(|n| stands(n, answer))
    };
    let kept: Vec<&str> = sentences(text).filter(stays).collect();
    (kept.join(" "), guessed)
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Что из слов мозга `text` о только что сделанном документе прозвучит. `None`: ничего, и если
    /// документ хозяину ещё не ответил, мозг скажет заново, уже по нему. `line`: строка целиком.
    pub(super) fn true_figures(
        &self,
        text: Box<str>,
        line: &str,
        run: &mut Run<'_>,
    ) -> Option<Box<str>> {
        let made = run.rounds.as_deref().and_then(|r| {
            let fresh = r.answers.fresh.as_ref()?;
            (fresh.round == r.number()).then_some((r, fresh))
        });
        let Some((r, fresh)) = made else {
            return Some(text);
        };
        let now = fresh.text.expose();
        // Показано не всё: есть ли там это число, неизвестно.
        if now.contains('…') {
            return Some(text);
        }
        let answer = fresh.answer.as_ref().map_or("", ForeignText::expose);
        let sources = [now, answer, self.smart.seen(), self.his_words(), &run.text];
        let known: Vec<Figure> = sources.into_iter().flat_map(figures).collect();
        let (kept, guessed) = heard(&text, &known, &figures(answer));
        let again = guessed && answer.is_empty() && !r.is_last();
        if again && self.may_return(run) {
            if let Some(r) = run.rounds.as_mut() {
                r.note(line, UNSEEN);
                r.answers.guessed = true;
            }
            return None;
        }
        (!kept.is_empty()).then(|| kept.into())
    }
}

#[cfg(test)]
mod tests {
    use super::{figures, heard};

    #[test]
    fn a_number_nobody_saw_is_not_said() {
        let sheet =
            "Итого | 120 |\nМадина | 36 | 40 | -4\nТимур | 14 | 40 | -26\nдиагностика | 33.33";
        let known = figures(sheet);
        let guess = "Готово. Всего 116 евро, по 29 с каждого. Мадина получит 7 от Тимура.";
        assert_eq!(heard(guess, &known, &[]), ("Готово.".to_owned(), true));
        let fine = "По 40 евро: Тимур должен 26, Мадина 4, диагностика дороже на 33,3 %.";
        assert_eq!(heard(fine, &known, &[]), (fine.to_owned(), false));
        // Ответ документа уже звучит: то же самое второй раз не нужно, а новое нужно.
        let answer = figures("Всего 120 евро, по 40 на каждого. Тимур должен 26, Мадина 4.");
        let more = "Поровну по 40 евро. Больше всех заплатил Юсуф. Мадина дала 36.";
        let left = "Больше всех заплатил Юсуф. Мадина дала 36.";
        assert_eq!(heard(more, &known, &answer), (left.to_owned(), false));
        assert_eq!(
            figures("1 234,5 и 15:30, 24.12"),
            [(1234.5, 1), (15.0, 0), (30.0, 0), (24.12, 2)]
        );
    }
}
