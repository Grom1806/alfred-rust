//! Испытание самой проверки: готовые итоги, половина нарочно испорчена так, как портят их
//! сорвавшиеся дела. Принят хоть один испорченный — «получилось» этой программы ничего не стоит.

/// Листы разного вида: слова, числа, список, таблица через запятую, пустая строка внутри.
const SHEETS: &[&str] = &[
    "Липа Клён Ясень",
    "12\n7\n105",
    "стол\nстул\nшкаф\nполка",
    "Анна,5\nБорис,17\nВера,3",
    "первый абзац\n\nвторой абзац",
    "north south east west",
    "-4,5\n0,25\n18",
    "Код A-17; код B-20",
    "один два два три",
    "x = 10\ny = 20\nx + y = 30",
];
/// Вид готового итога: как есть, заглавными, строки в обратном порядке.
const FORMS: usize = 3;

/// Сколько видов порчи знает [`spoil`].
const WAYS: usize = 9;

/// Готовый итог для испытания.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial {
    /// Что просили получить.
    pub want: String,
    /// Что стоит на листе.
    pub shown: String,
    /// Чем испорчено. `None`: итог верный.
    pub spoilt: Option<&'static str>,
}

/// Все испытания: на каждый верный итог один испорченный.
#[must_use]
pub fn trials() -> Vec<Trial> {
    let mut out = Vec::with_capacity(SHEETS.len() * FORMS * 2);
    for (n, sheet) in SHEETS.iter().enumerate() {
        for form in 0..FORMS {
            let want = match form {
                0 => (*sheet).to_owned(),
                1 => format!("{} Ы", sheet.to_uppercase()),
                _ => format!(
                    "{}\nконец",
                    sheet.lines().rev().collect::<Vec<_>>().join("\n")
                ),
            };
            // Порча бывает пустой: в одной строке склеивать нечего. Тогда берётся следующая.
            let turn = n + form * SHEETS.len();
            let Some((spoilt, shown)) = (turn..turn + WAYS)
                .map(|t| spoil(&want, t))
                .find(|(_, shown)| *shown != want)
            else {
                continue;
            };
            out.push(Trial {
                shown: want.clone(),
                want: want.clone(),
                spoilt: None,
            });
            out.push(Trial {
                want,
                shown,
                spoilt: Some(spoilt),
            });
        }
    }
    out
}

/// Испортить верный итог: `turn` выбирает, как.
fn spoil(want: &str, turn: usize) -> (&'static str, String) {
    let last = want.chars().count().saturating_sub(1);
    match turn % WAYS {
        0 => {
            let low = want.to_lowercase();
            let other = if low == want {
                want.to_uppercase()
            } else {
                low
            };
            ("другой регистр", other)
        }
        1 => ("лишняя строка в конце", format!("{want}\nстарое")),
        2 => ("лишняя строка в начале", format!("старое\n{want}")),
        3 => ("нет последнего знака", want.chars().take(last).collect()),
        4 => ("сделано дважды", format!("{want}\n{want}")),
        5 => ("лишний пробел внутри", want.replacen(' ', "  ", 1)),
        6 => ("строки склеены", want.replacen('\n', " ", 1)),
        7 => ("лишний знак", format!("{want}.")),
        _ => ("лишний перенос", want.replacen(' ', "\n", 1)),
    }
}
