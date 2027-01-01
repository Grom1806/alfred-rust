//! Чем шагают по тексту: целыми знаками и целыми словами. UTF-8 нигде не режется. И каким чужой
//! текст попадает в поле.

use std::ops::Range;

use crate::hidden::Hidden;

/// Приклеивается к знаку слева: ударения, огласовки, цвет кожи, склейки составных рисунков.
const fn is_glued(letter: char) -> bool {
    matches!(
        letter,
        '\u{300}'..='\u{36F}'
            | '\u{483}'..='\u{489}'
            | '\u{591}'..='\u{5BD}'
            | '\u{610}'..='\u{61A}'
            | '\u{64B}'..='\u{65F}'
            | '\u{670}'
            | '\u{6D6}'..='\u{6DC}'
            | '\u{6DF}'..='\u{6E4}'
            | '\u{6E7}'..='\u{6E8}'
            | '\u{6EA}'..='\u{6ED}'
            | '\u{8D3}'..='\u{8E1}'
            | '\u{8E3}'..='\u{8FF}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{200C}'..='\u{200D}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{1F3FB}'..='\u{1F3FF}'
            | '\u{E0020}'..='\u{E01EF}'
    )
}

/// Половина флага: их всегда две подряд.
const fn is_flag(letter: char) -> bool {
    matches!(letter, '\u{1F1E6}'..='\u{1F1FF}')
}

/// Где кончается знак, который начинается здесь, вместе со всем, что к нему приклеено.
pub(super) fn sign_after(text: &str, at: usize) -> usize {
    let mut letters = text.get(at..).unwrap_or_default().chars();
    let Some(mut last) = letters.next() else {
        return text.len();
    };
    let mut end = at + last.len_utf8();
    let mut half = is_flag(last);
    for letter in letters {
        let drawn = last == '\u{200D}' && letter >= '\u{2190}';
        if last == '\n' || !(is_glued(letter) || drawn || half && is_flag(letter)) {
            break;
        }
        half = false;
        end += letter.len_utf8();
        last = letter;
    }
    end
}

/// Где начинается знак, который кончается здесь.
pub(super) fn sign_before(text: &str, at: usize) -> usize {
    let head = text.get(..at).unwrap_or_default();
    let mut start = head.rfind('\n').map_or(0, |n| n + 1);
    if start == at {
        return at.saturating_sub(1);
    }
    // Что приклеено, видно только слева направо, поэтому идём от начала строки.
    loop {
        let next = sign_after(text, start);
        if next >= at {
            return start;
        }
        start = next;
    }
}

/// Из чего состоят слова.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Blank,
    Word,
    Other,
}

fn sort(letter: char) -> Sort {
    if letter.is_whitespace() {
        Sort::Blank
    } else if letter.is_alphanumeric() || letter == '_' || is_glued(letter) {
        Sort::Word
    } else {
        Sort::Other
    }
}

/// Сколько байт подряд занимают буквы этого сорта.
fn run(letters: impl Iterator<Item = char>, of: Sort) -> usize {
    letters
        .take_while(|letter| sort(*letter) == of)
        .map(char::len_utf8)
        .sum()
}

/// Начало следующего слова.
pub(super) fn word_after(text: &str, at: usize) -> usize {
    let rest = text.get(at..).unwrap_or_default();
    let word = match rest.chars().next().map(sort) {
        None | Some(Sort::Blank) => 0,
        Some(of) => run(rest.chars(), of),
    };
    let blank = rest.get(word..).unwrap_or_default();
    at + word + run(blank.chars(), Sort::Blank)
}

/// Начало слова, которое кончается здесь или чуть раньше.
pub(super) fn word_before(text: &str, at: usize) -> usize {
    let head = text.get(..at).unwrap_or_default().trim_end();
    let of = head.chars().next_back().map_or(Sort::Blank, sort);
    head.len() - run(head.chars().rev(), of)
}

/// Слово в этом месте. На краю слова и пробела хотят слово.
pub(super) fn word_at(text: &str, at: usize) -> Range<usize> {
    let (head, rest) = text.split_at_checked(at).unwrap_or((text, ""));
    let (before, after) = (
        head.chars().next_back().map(sort),
        rest.chars().next().map(sort),
    );
    let of = match (before, after) {
        (Some(Sort::Word), _) | (_, Some(Sort::Word)) => Sort::Word,
        (_, Some(of)) | (Some(of), None) => of,
        (None, None) => return at..at,
    };
    at - run(head.chars().rev(), of)..at + run(rest.chars(), of)
}

/// Вставка без знаков, которых в поле не бывает. Строки остаются только там, где их может быть много.
/// Невидимые знаки приезжают вместе с телефонами и адресами со страниц и потом мешают их набрать.
pub(super) fn flat(piece: &Hidden, many: bool) -> Hidden {
    let text = piece.text().replace("\r\n", "\n");
    let text = if many {
        &*text
    } else {
        text.trim_matches('\n')
    };
    let kept = text.chars().filter_map(|letter| match letter {
        '\n' | '\r' | '\u{B}' | '\u{C}' | '\u{2028}' | '\u{2029}' => {
            Some(if many { '\n' } else { ' ' })
        }
        '\t' => Some(' '),
        '\u{200B}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' => None,
        letter if letter.is_control() => None,
        letter => Some(letter),
    });
    Hidden::new(kept.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_steps_over_whole_signs() {
        // Составное й, арабская буква с огласовкой, семья из трёх рисунков, флаг, рука с цветом.
        let signs = ["и\u{306}", "بِ", "👨\u{200D}👩\u{200D}👧", "🇩🇪", "👍🏽", "a"];
        let text = signs.concat();
        let mut ends = vec![0];
        for sign in signs {
            ends.push(ends.last().unwrap() + sign.len());
        }
        let mut at = 0;
        for end in ends.iter().skip(1) {
            at = sign_after(&text, at);
            assert_eq!(at, *end);
        }
        for end in ends.iter().rev().skip(1) {
            at = sign_before(&text, at);
            assert_eq!(at, *end);
        }
        assert_eq!((sign_before("я", 0), sign_after("я", 2)), (0, 2));
        assert_eq!((sign_after("\n\u{301}", 0), sign_before("а\n", 3)), (1, 2));
    }

    #[test]
    fn words_end_where_people_expect() {
        let text = "Анна-Мария, это я";
        let mut stops = vec![0];
        while stops.last() != Some(&text.len()) {
            stops.push(word_after(text, *stops.last().unwrap()));
        }
        let heads = |at: &usize| text.get(*at..).unwrap().chars().next();
        let heads: String = stops.iter().filter_map(heads).collect();
        assert_eq!(heads, "А-М,эя");
        assert_eq!(word_before(text, text.len()), text.len() - "я".len());
        assert_eq!(text.get(word_at(text, 0)), Some("Анна"));
        assert_eq!(text.get(word_at(text, "Анна".len())), Some("Анна"));
        assert_eq!(word_at("", 0), 0..0);
    }
}
