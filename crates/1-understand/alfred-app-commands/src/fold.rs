/// Свёртка слов хозяина для сравнения: нижний регистр, «ё» → «е», всё кроме букв, цифр, `+` и `#`
/// становится пробелом, пробелы схлопнуты («Notepad++» остаётся отличным от «Notepad»).
#[must_use]
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = if c == 'ё' { 'е' } else { c };
        if c.is_alphanumeric() || c == '+' || c == '#' {
            out.push(c);
            gap = false;
        } else if !gap {
            out.push(' ');
            gap = true;
        }
    }
    out.truncate(out.trim_end().len());
    out
}
