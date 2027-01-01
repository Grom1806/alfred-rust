//! Свёртка текста для сравнения. Здесь собраны одинаковые свёртки, которые раньше были
//! переписаны в нескольких крейтах; у каждой своё правило, поэтому имён три, а не одно.

/// Слово для сравнения: знаки по краям убраны, нижний регистр, `ё` → `е`.
#[must_use]
pub fn edge_fold(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}

/// Слово без обрезки краёв: только нижний регистр и `ё` → `е`.
#[must_use]
pub fn lower_yo(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}

/// Фраза для сравнения: нижний регистр, пробелы схлопнуты, хвостовая пунктуация убрана
/// (`ё` остаётся как есть).
#[must_use]
pub fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().flat_map(char::to_lowercase));
    }
    out.truncate(
        out.trim_end_matches(|c: char| c.is_ascii_punctuation() || "…«»—".contains(c))
            .len(),
    );
    out
}

/// Окончания, которыми отличаются падежи, числа и роды одного слова.
const ENDINGS: &str = "\
а я о е ы и у ю ь й ом ем ой ей ою ею ам ям ами ями ах ях ов ев ий ый ая яя ое ее ые ие ого его ому \
ему ым им ых их ыми ими ую юю ью ия ию ии ием ией иям иях иями s es";

/// То же слово в другом падеже, числе или роде: общая основа не короче трёх букв, а дальше только
/// окончания. «План» и «плата», «март» и «марка» разные слова. Слова уже свёрнуты.
#[must_use]
pub fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let ending = |rest: &str| rest.is_empty() || ENDINGS.split_whitespace().any(|e| e == rest);
    a.char_indices()
        .zip(b.char_indices())
        .take_while(|((_, x), (_, y))| x == y)
        .map(|((at, x), _)| at + x.len_utf8())
        .skip(2)
        .any(|at| ending(&a[at..]) && ending(&b[at..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_endings_may_differ() {
        for (a, b) in [
            ("расход", "расходам"),
            ("красный", "красным"),
            ("цена", "цен"),
        ] {
            assert!(same_word(a, b), "{a} {b}");
        }
        for (a, b) in [
            ("план", "плата"),
            ("март", "марка"),
            ("не", "на"),
            ("год", "города"),
        ] {
            assert!(!same_word(a, b), "{a} {b}");
        }
    }

    #[test]
    fn tidy_ignores_case_spaces_and_trailing_punctuation() {
        assert_eq!(tidy("  Привет,   Мир. "), "привет, мир");
        assert_eq!(tidy("а б в?!"), "а б в");
    }

    #[test]
    fn edge_fold_trims_edges_and_folds_yo() {
        assert_eq!(edge_fold("«Ёлка»,"), "елка");
        assert_eq!(lower_yo("«Ёлка»"), "«елка»");
    }
}
