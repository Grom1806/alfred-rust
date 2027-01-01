//! Слова хозяина, которые код не понимает, а только переносит: дело напоминания, текст для набора,
//! запрос, заметка. Берёт он их, когда видно, что другого в них нет; остальное понимает мозг.
//!
//! 25.12 на 800 новых просьбах код взял на себя 108 и 25 сорвал, почти все здесь: «будильник на восемь,
//! нет, лучше на девять» ставил восемь с делом «нет лучше на девять», «напиши капсом я уже выхожу»
//! печатал «капсом». Лишний вопрос мозгу стоит секунду, а такой срыв кончался словом «готово».

use alfred_domain::{ALARM, ActionKind};

use super::hands::names_secret;
use super::number_token;
use super::parts::{asks_what, links};
use super::row::{QUOTES, holds_verb};
use super::waits::{Word, any, index};
use super::world::{clock_time, duration, names_deed};
use crate::compound::split_with;
use crate::normalize::{fold, split_word, trim_edges};
use crate::spoken::{corrects, is_preposition, is_request_verb};

/// Столько слов понятны как есть. У более длинного текста, сказанного вслух, нет ни точек, ни
/// заглавных, а среди его слов бывает и просьба о них: «с новой строки», «заглавными».
const PLAIN: usize = 2;

/// Всё ли в словах хозяина сказано для дела `kind`. `said`: просьба, из которой они взяты.
pub(super) fn are_plain(kind: &ActionKind, said: &str) -> bool {
    // Свои слова хозяин отделил знаком сам.
    if said.contains(QUOTES) || said.contains(':') {
        return true;
    }
    let (own, clear) = match kind {
        ActionKind::Remind { text, .. } | ActionKind::RemindAt { text, .. } => {
            (text, is_deed(text.as_str(), said))
        }
        ActionKind::TypeText { text } => (text, is_ready(text.as_str()) || names_secret(said)),
        // «Запомни, где я остановился»: ответ на это виден только на экране.
        ActionKind::Remember { text } => {
            let first = text.as_str().split_whitespace().next();
            (text, !first.is_some_and(asks_what))
        }
        ActionKind::CreateFolder { name, .. } => (name, is_new_name(name.as_str())),
        ActionKind::RenameFile { new_name, .. } => (new_name, is_as_written(new_name.as_str())),
        // «Поищи в интернете, не в чате, тариф на воду»: место оговорено посреди запроса.
        ActionKind::WebSearch { query, .. } => {
            let mut words = query.as_str().split_whitespace();
            let not = words.next().is_some_and(|w| fold(w) == "не");
            (query, !(not && words.next().is_some_and(is_preposition)))
        }
        _ => return true,
    };
    clear && !corrects(own.as_str())
}

/// Имя ли это для новой папки: «проекты», «рисунки кота», «отчёт за май», «ножи и вилки». «С рисунками»,
/// «под названием уроки», «уроки в школе», «назови её уроки» хозяин именем не называл.
fn is_new_name(name: &str) -> bool {
    const PLACE: &[&str] = &["в", "во", "на", "по"];
    let words = index(name);
    let paired = |[_, link, _]: &[Word<'_>; 3]| links(link) && !any(link, PLACE);
    (words.len() <= PLAIN || words.as_array().is_some_and(paired))
        && !words.first().is_some_and(links)
        && !holds_verb(name)
}

/// Названо ли новое имя так, как оно пишется. «Переименуй отчёт в смету» просит назвать его «смета», а
/// падежей код не знает.
fn is_as_written(name: &str) -> bool {
    !index(name).iter().any(|w| w.folded.ends_with(['у', 'ю']))
}

/// Сказал ли хозяин подряд слова, которые код взял из просьбы `said`, переставив её. «В школе создай
/// папку уроки» просит не папку «уроки в школе», а «я завтра еду в Уфу, напомни в девять собрать вещи»
/// не дело «собрать вещи я еду в Уфу».
pub(super) fn in_one_piece(kind: &ActionKind, said: &str) -> bool {
    let own = match kind {
        ActionKind::Remind { text, .. } | ActionKind::RemindAt { text, .. } => {
            let text = text.as_str();
            text.strip_prefix(ALARM).unwrap_or(text)
        }
        ActionKind::CreateFolder { name, .. } => name.as_str(),
        ActionKind::RenameFile { new_name, .. } => new_name.as_str(),
        _ => return true,
    };
    let (own, said) = (index(own), index(said));
    let same = |part: &[Word<'_>]| part.iter().zip(&own).all(|(a, b)| a.folded == b.folded);
    own.is_empty() || said.windows(own.len()).any(same)
}

/// Продолжает ли `next` дела, которые хозяин назвал в `before`: «полить цветы и закрыть теплицу».
/// Новую просьбу начинает повелительная форма: «полить цветы и закрой вкладку».
pub(super) fn lists_on<'w>(before: impl IntoIterator<Item = &'w str>, next: &str) -> bool {
    const ENDS: &[&str] = &["ть", "ться", "чь", "йти", "нести", "ввести"];
    let next = fold(trim_edges(next));
    ENDS.iter().any(|end| next.ends_with(end))
        // «Ответь» кончается так же.
        && !is_request_verb(&next)
        && before.into_iter().any(names_deed)
}

/// [`split_with`] для слов после глагола просьбы: внутри перечня дел границы нет, и напоминание «полить
/// цветы, потом закрыть теплицу» остаётся одним.
pub(super) fn split_told<'a>(
    rest: &'a str,
    strong: bool,
    and_ok: &mut dyn FnMut(&str) -> bool,
) -> (&'a str, Option<&'a str>) {
    let offset = |part: &str| part.as_ptr() as usize - rest.as_ptr() as usize;
    let mut from = 0;
    while let (head, Some(tail)) = split_with(&rest[from..], strong, and_ok) {
        let at = offset(tail);
        if !lists_on(rest[..at].split_whitespace(), split_word(tail).0) {
            return (trim_edges(&rest[..offset(head) + head.len()]), Some(tail));
        }
        from = at;
    }
    (trim_edges(rest), None)
}

/// Названо ли в напоминании само дело: «позвонить маме», «про врача», «что врач в шесть». «До встречи в
/// шесть» и «перенеси попозже» не дело: срок понят не весь, или просили о другом.
fn is_deed(text: &str, said: &str) -> bool {
    let is_any = |w: &str, list: &[&str]| list.contains(&fold(trim_edges(w)).as_str());
    let about = text.strip_prefix(ALARM).unwrap_or(text);
    let words: Vec<&str> = about
        .trim_start_matches([':', ' '])
        .split_whitespace()
        .collect();
    let told = || {
        said.split_whitespace()
            .any(|w| is_any(w, &["что", "чтобы", "чтоб"]))
    };
    let named = |w: &&str| names_deed(w) || is_any(w, &["про", "о", "об", "обо"]);
    words.len() <= PLAIN || told() || words.first().is_some_and(named) && !has_time(&words)
}

/// Есть ли среди слов дела ещё один срок: «записаться на приём в десять».
fn has_time(words: &[&str]) -> bool {
    (1..words.len()).any(|i| {
        let rest = &words[i..];
        clock_time(rest).is_some_and(|c| c.cut.contains(&0))
            || duration(rest).is_some_and(|(_, from, _)| from == 0)
    })
}

/// Можно ли напечатать текст таким, каким он услышан: он короткий, в нём уже есть заглавные и знаки или
/// это код и номер. Их мозгу ещё и незачем знать.
fn is_ready(text: &str) -> bool {
    const DIGITS_SAID: usize = 3;
    let set = |c: char| c.is_uppercase() || !c.is_alphabetic() && !c.is_whitespace() && c != '-';
    let numbers = || {
        text.split_whitespace()
            .filter(|w| number_token(w).is_some())
    };
    text.split_whitespace().count() <= PLAIN
        || text.contains(set)
        || numbers().count() >= DIGITS_SAID
}
