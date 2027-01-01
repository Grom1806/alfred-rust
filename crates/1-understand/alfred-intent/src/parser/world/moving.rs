//! «Скопируй», «перенеси», «переименуй»: когда речь точно о файле.
//!
//! Переносят и напоминание на час, и встречу на пятницу, и строку в конец, и задачу в готовые.
//! Перечислить всё, что файлом не бывает, нельзя, поэтому наоборот: код берёт просьбу, только если
//! о файлах говорит она сама, а место в ней папка. Остальное целиком понимает мозг.

use super::paper::into_paper;
use super::{
    ActionKind, FILE_MARKS, FOLDER_MARKS, MAX_TEXT_CHARS, Target, Verb, eq_fold_words, is_in, join,
    split_words, strip_lead, talk, trim_edges,
};

/// Сюда кладут только файлы, и что переносят, понятно без слова «файл».
const FILE_PLACES: &[&str] = &["загрузки", "документы", "мои документы", "рабочий стол"];
/// Тоже папки Windows, но «перенеси звук в видео» и «вставь в картинки» бывает и не о них.
const MEDIA_PLACES: &[&str] = &["картинки", "изображения", "фотографии", "фото", "видео"];
/// С этих слов названо не имя, а место или содержание: «файл с рабочего стола», «файл из папки».
const NOT_A_NAME: &[&str] = &["с", "со", "из", "от", "в", "во", "на", "к", "для", "по"];

/// «Скопируй/перенеси … в …», «переименуй … в …»: имя и место делит последний предлог.
pub(super) fn file_move(verb: Verb, body: &str) -> Option<ActionKind> {
    let seps: &[&str] = if verb == Verb::Rename {
        &["в", "на", "как"]
    } else {
        &["в", "во", "на"]
    };
    let (words, n) = split_words::<{ MAX_TEXT_CHARS / 2 }>(body)?;
    let words = &words[..n];
    // «Перенеси окно на второй экран» — это окно, а не файл с именем «окно».
    if talk::is_window_talk(body) {
        return None;
    }
    let at = words.iter().rposition(|w| is_in(w, seps))?;
    if at == 0 || at + 1 >= n {
        return None;
    }
    let (thing, place) = (&words[..at], &words[at + 1..]);
    let said = files_said(thing)?;
    let sure = match verb {
        // У нового имени места нет: о файле говорит только само названное.
        Verb::Rename => said == Said::Marked,
        // «Скопируй цену в блокнот», «перенеси список в файл покупки»: файл кладут в папку, а в
        // документ кладут написанное.
        _ => (!into_paper(body) || into_folder(body)) && is_folder(place, said, thing),
    };
    if !sure {
        return None;
    }
    let what = strip_lead(&join(thing), FILE_MARKS).to_owned();
    let what = strip_lead(&what, FOLDER_MARKS).to_owned();
    let to = join(place);
    let to = strip_lead(&to, FOLDER_MARKS);
    // «Файл с рабочего стола», «файл из загрузок»: какой, не сказано.
    let nameless = what
        .split_whitespace()
        .next()
        .is_none_or(|w| is_in(w, NOT_A_NAME));
    if nameless || to.is_empty() {
        return None;
    }
    let (what, to) = (Target::new(&what), Target::new(to));
    Some(match verb {
        Verb::Copy => ActionKind::CopyFile {
            query: what,
            dest: to,
        },
        Verb::Move => ActionKind::MoveFile {
            query: what,
            dest: to,
        },
        _ => ActionKind::RenameFile {
            query: what,
            new_name: to,
        },
    })
}

/// Насколько ясно, что названный предмет файл.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    /// Словом «файл» или «папка», расширением: «отчёт.docx».
    Marked,
    /// Видом: «скриншот», «презентацию», «архив».
    Kind,
    /// Просто имя: «отчёт», а может, и «Олега».
    Name,
}

/// Чем назван предмет. `None`: точно не один файл, а часть текста, несколько файлов сразу или место.
fn files_said(thing: &[&str]) -> Option<Said> {
    let marked = |w: &&str| is_in(w, FILE_MARKS) || is_in(w, FOLDER_MARKS);
    let mark = thing.iter().position(marked);
    // После «файл» идёт имя, и слова в нём ничего не значат: «файл первая строка».
    let before = &thing[..mark.unwrap_or(thing.len())];
    let named = &thing[..mark.map_or(thing.len(), |m| m + 1)];
    if talk::is_part_of_text(before) || talk::is_many(named) {
        return None;
    }
    // «Файл отчёт в папку работа на рабочий стол»: мест два, и какое из них чьё, решит мозг.
    let places = |i: usize| {
        is_in(thing[i], &["в", "во", "на"])
            && thing
                .get(i + 1)
                .is_some_and(|w| is_in(w, FOLDER_MARKS) || is_place(&thing[i + 1..], FILE_PLACES))
    };
    if (0..thing.len()).any(places) {
        return None;
    }
    Some(
        if mark.is_some() || thing.iter().any(|w| has_extension(w)) {
            Said::Marked
        } else if thing.iter().any(|w| is_in(w, talk::CLASS_WORDS)) {
            Said::Kind
        } else {
            Said::Name
        },
    )
}

/// Папка ли место, если сам предмет назван как `said`. Папки есть и у почты, и у Телеграма, поэтому
/// «перенеси Олега в папку работа» без слова о файле это ещё не файл.
fn is_folder(place: &[&str], said: Said, thing: &[&str]) -> bool {
    let named = is_in(place[0], FOLDER_MARKS);
    let place = &place[usize::from(named)..];
    let sure = said != Said::Name;
    is_place(place, FILE_PLACES) && (sure || !talk::is_written(thing))
        || sure && (is_place(place, MEDIA_PLACES) || named && !place.is_empty())
        || sure && is_path(place)
}

fn is_place(words: &[&str], places: &[&str]) -> bool {
    let said = join(words);
    places.iter().any(|p| eq_fold_words(&said, p))
}

/// «Отчёт.docx»: у слова расширение файла.
fn has_extension(word: &str) -> bool {
    trim_edges(word)
        .rsplit_once('.')
        .is_some_and(|(name, ext)| {
            !name.is_empty()
                && (2..=5).contains(&ext.len())
                && ext.bytes().all(|b| b.is_ascii_alphanumeric())
                && ext.bytes().any(|b| b.is_ascii_alphabetic())
        })
}

/// Место написано путём: «D:\архив».
fn is_path(place: &[&str]) -> bool {
    place.first().is_some_and(|w| {
        let mut letters = w.chars();
        letters.next().is_some_and(|c| c.is_ascii_alphabetic())
            && letters.next() == Some(':')
            && letters.next() == Some('\\')
    })
}

/// Кладут в папку или на рабочий стол, а не внутрь документа.
fn into_folder(body: &str) -> bool {
    body.split_whitespace()
        .map(trim_edges)
        .any(|w| is_in(w, FOLDER_MARKS) || is_in(w, &["рабочий"]))
}
