//! Что из «запиши» и «запомни» не память: работа в документе, запись экрана, заметка в другом месте.

use super::{POINTING, is_in, split_word, strip_lead, trim_edges};

/// Просят не запомнить: «запиши рецепт в файл», «запиши экран» это работа, «запиши на листок …» и
/// «запиши меня к врачу» запись в другом месте, а что такое «этот сайт», код не видит.
pub(super) fn not_a_fact(writes: bool, body: &str) -> bool {
    const PLACE: &[&str] = &[
        "в",
        "во",
        "на",
        "к",
        "ко",
        "под",
        "за",
        "сюда",
        "туда",
        "тут",
        "здесь",
        "меня",
        "нас",
    ];
    let (head, rest) = split_word(strip_lead(body, &["мне", "что"]));
    let (next, more) = split_word(rest);
    // «Это моя сестра Маша» уже рассказ, а «это место» и «этот сайт» только видно на экране.
    let tells = is_in(head, &["это"]) && !more.is_empty();
    let shown = is_in(trim_edges(head), POINTING) && !head.ends_with(':') && !tells;
    let to_memory = is_in(next, &["память"]);
    shown || writes && (into_paper(body) || on_tape(body) || is_in(head, PLACE) && !to_memory)
}

/// Просят снять на запись: «экран», «звук», «видео с экрана», «наш разговор». «Запиши звонок маме в
/// три» это заметка, поэтому разговор и урок только одним словом.
pub(super) fn on_tape(body: &str) -> bool {
    const TAPE: &[&str] = &["экран", "видео", "аудио", "звук", "голос"];
    const TALK: &[&str] = &["разговор", "созвон", "звонок", "урок", "лекцию", "встречу"];
    let whose = |w: &&str| is_in(w, &["мне", "мой", "весь", "этот", "эту", "наш"]);
    let mut words = body.split_whitespace().map(trim_edges).skip_while(whose);
    let what = words.next().unwrap_or_default();
    is_in(what, TAPE) || is_in(what, TALK) && words.next().is_none()
}

/// Просят записать в документ: «… в файл», «… в блокнот», «… на рабочий стол».
pub(super) fn into_paper(body: &str) -> bool {
    const PAPER: &[&str] = &[
        "файл",
        "файле",
        "блокнот",
        "блокноте",
        "документ",
        "документе",
        "таблицу",
        "таблице",
        "презентацию",
        "папку",
        "рабочий",
    ];
    // «В новый файл», «в этот мой документ»: перед самим словом бывает, какой он.
    const NEAR: usize = 3;
    let words: Vec<&str> = body.split_whitespace().map(trim_edges).collect();
    words.iter().enumerate().any(|(i, w)| {
        let mut next = words[i + 1..].iter().take(NEAR);
        is_in(w, &["в", "во", "на"]) && next.any(|w| is_in(w, PAPER))
    })
}
