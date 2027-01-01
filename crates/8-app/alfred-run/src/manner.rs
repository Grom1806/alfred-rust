//! «Говори медленнее», «говори тише», «повтори помедленнее»: просьбы о самом голосе Альфреда.

use alfred_voice::MannerStep;

/// Просьба о голосе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) step: MannerStep,
    /// Последний ответ повторить уже новым голосом.
    pub(crate) again: bool,
}

/// Речь идёт о речи: без этих слов «быстрее» и «потише» говорят о деле и о громкости Windows.
const SPEAK: [&str; 8] = [
    "говори",
    "говорить",
    "говоришь",
    "разговаривай",
    "отвечай",
    "рассказывай",
    "объясняй",
    "читай",
];
const AGAIN: [&str; 3] = ["повтори", "повторить", "скажи"];
/// Слова, которые просьбу не меняют.
const AROUND: [&str; 18] = [
    "альфред",
    "alfred",
    "пожалуйста",
    "а",
    "ну",
    "ты",
    "чуть",
    "немного",
    "еще",
    "раз",
    "так",
    "мне",
    "можешь",
    "можно",
    "намного",
    "очень",
    "давай",
    "голосом",
];

/// О чём из этого просят. `None`: фраза о другом.
pub(crate) fn asked(text: &str) -> Option<Asked> {
    use MannerStep::{Faster, Louder, Slower, Softer, Usual};
    let text = text.to_lowercase().replace('ё', "е");
    let (mut found, mut speaks, mut again, mut less) = (None, false, false, false);
    let words = text.split(|c: char| !c.is_alphanumeric());
    for word in words.filter(|w| !w.is_empty() && !AROUND.contains(w)) {
        // «Говори тихо» просят, «говоришь слишком тихо» жалуются: шаг в другую сторону.
        let step = match word {
            "медленнее" | "помедленнее" | "медленней" | "помедленней" => {
                (Slower, Slower)
            }
            "быстрее" | "побыстрее" | "быстрей" | "побыстрей" => {
                (Faster, Faster)
            }
            "тише" | "потише" => (Softer, Softer),
            "громче" | "погромче" => (Louder, Louder),
            "медленно" => (Slower, Faster),
            "быстро" => (Faster, Slower),
            "тихо" => (Softer, Louder),
            "громко" => (Louder, Softer),
            "нормально" | "обычно" | "раньше" => (Usual, Usual),
            "не" | "слишком" => {
                less = true;
                continue;
            }
            "как" => continue,
            w if SPEAK.contains(&w) => {
                speaks = true;
                less |= w == "говоришь";
                continue;
            }
            w if AGAIN.contains(&w) => {
                again = true;
                continue;
            }
            _ => return None,
        };
        if found.replace(step).is_some() {
            return None;
        }
    }
    let (wish, complaint) = found?;
    (speaks || again).then_some(Asked {
        step: if less { complaint } else { wish },
        again,
    })
}

/// Что ответить: `moved` ли голос.
pub(crate) const fn answer(step: MannerStep, moved: bool) -> &'static str {
    match (step, moved) {
        (MannerStep::Slower, true) => "Говорю медленнее.",
        (MannerStep::Slower, false) => "Медленнее уже не могу.",
        (MannerStep::Faster, true) => "Говорю быстрее.",
        (MannerStep::Faster, false) => "Быстрее уже не могу.",
        (MannerStep::Softer, true) => "Говорю тише.",
        (MannerStep::Softer, false) => "Тише уже не могу.",
        (MannerStep::Louder, true) => "Говорю громче.",
        (MannerStep::Louder, false) => "Громче уже не могу.",
        (MannerStep::Usual, _) => "Говорю как обычно.",
    }
}

#[cfg(test)]
mod tests {
    use alfred_voice::MannerStep::{Faster, Louder, Slower, Softer, Usual};

    use super::asked;

    #[test]
    fn a_wish_about_the_voice_is_told_from_a_wish_about_the_deed() {
        for (text, step, again) in [
            ("Говори помедленнее, пожалуйста", Slower, false),
            ("Альфред, ты слишком быстро говоришь", Slower, false),
            ("не говори так быстро", Slower, false),
            ("говори чуть быстрее", Faster, false),
            ("говори тихо", Softer, false),
            ("ты тихо говоришь", Louder, false),
            ("повтори помедленнее", Slower, true),
            ("скажи ещё раз громче", Louder, true),
            ("говори как обычно", Usual, false),
        ] {
            let found = asked(text).map(|a| (a.step, a.again));
            assert_eq!(found, Some((step, again)), "{text}");
        }
        for other in [
            "потише",
            "сделай быстрее",
            "говори по-русски",
            "скажи маме что я еду быстро",
            "читай дальше",
            "повтори",
        ] {
            assert_eq!(asked(other), None, "{other}");
        }
    }
}
