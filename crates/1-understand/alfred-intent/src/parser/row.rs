//! Просьбы, сказанные подряд без связки: «открой блокнот, напиши привет», «открой ютуб найди
//! котов». Слух ставит между ними запятую, точку или ничего.
//!
//! Вторую просьбу выдаёт глагол в середине фразы. Но в тексте, запросе и названии файла глагол
//! бывает просто словом, поэтому делим, только если сказанное до него само целая просьба, и слов
//! хозяина в ней нет: программа, окно, сайт, громкость.

use alfred_domain::{
    ActionKind, FrontOp, ResultPick, SystemOp, Target, WaitOp, WaitPick, WebTabOp,
};

use super::front::window_place;
use super::waits::{Word, index, starts_deed};
use super::world::talk::{has_file_mark, is_about_open};
use super::{Parser, is_connector, own_words, parts};
use crate::Parsed;
use crate::compound::looks_imperative;
use crate::normalize::trim_edges;
use crate::spoken;

/// Сколько слов может быть в первой просьбе.
const MAX_FIRST: usize = 10;
/// Короче этого глагол, которого нет в словарях, не отличить от «или» и «при».
const MIN_VERB_CHARS: usize = 4;
/// Внутри них слова хозяина дословно.
pub(super) const QUOTES: [char; 6] = ['«', '»', '"', '„', '“', '”'];

/// Граница между двумя просьбами.
#[derive(Clone, Copy)]
struct Border {
    /// Дальше знакомый глагол просьбы, а не слово, которое на него похоже.
    sure: bool,
    /// Просьбы разделяет знак: «открой ворд, …».
    stop: bool,
}

impl Parser {
    /// Первая из просьб, сказанных подряд; остальные остаются её продолжением.
    pub(super) fn first_in_row<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let words = index(text);
        let mut asked = !words.is_empty() && (starts(&words, 0) || looks_imperative(words[0].said));
        for i in 1..words.len().min(MAX_FIRST + 1) {
            let Some(border) = border(text, &words, i) else {
                continue;
            };
            // По связке делит обычный разбор, а «не закрывай …» и «или открой …» не вторая просьба.
            let before = &words[i - 1];
            if is_connector(before.said) || ["не", "ни", "или"].contains(&before.folded.as_str())
            {
                return None;
            }
            // «Альфред, открой …», «хром закрой …»: это ещё глагол самой первой просьбы.
            if !asked && !border.stop {
                asked = true;
                continue;
            }
            match self.parse_joined(trim_edges(&text[..words[i].from])) {
                Some(first) => {
                    let rest = trim_edges(&text[words[i].from..]);
                    return self.goes_first(first, text, rest, border);
                }
                // Первую просьбу код не понял: порядок дел решит мозг.
                None if asked => return None,
                None => asked = true,
            }
        }
        None
    }

    /// «Выдели всё и скопируй»: за связкой слово, которое бывает и в названии. Просьб две, если код
    /// понимает обе половины.
    pub(super) fn joined_pair<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let words = index(text);
        for i in 1..words.len().min(MAX_FIRST + 1) {
            if !is_connector(words[i].said) || is_connector(words[i - 1].said) {
                continue;
            }
            let Some(next) = words[i..].iter().find(|w| !is_connector(w.said)) else {
                break;
            };
            let rest = trim_edges(&text[next.from..]);
            if self.parse_joined(rest).is_none() {
                continue;
            }
            // Первая половина разбирается последней: догадка об имени программы остаётся её.
            let Some(first) = self.parse_joined(trim_edges(&text[..words[i].from])) else {
                continue;
            };
            let border = Border {
                sure: true,
                stop: true,
            };
            return self.goes_first(first, text, rest, border);
        }
        None
    }

    /// Просьба целиком, если код взял в неё только своё: чужую вторую просьбу и порядок дел вокруг
    /// закрытия понимает мозг.
    pub(super) fn only_own<'a>(&mut self, whole: Parsed<'a>, text: &str) -> Option<Parsed<'a>> {
        let clear = own_words::are_plain(&whole.kind, text) && !swallowed(&whole.kind, text);
        let whole = clear.then_some(whole)?;
        let early = closes(&whole.kind)
            && whole
                .tail
                .is_some_and(|rest| !self.spares_closed(&whole.kind, rest));
        (!early).then_some(whole)
    }

    /// Можно ли закрыть названное в `kind`, не дожидаясь `rest`. «Закрой ворд и сохрани», «закрой
    /// телеграм и скажи, кто мне писал»: просят до закрытия, и чего код не понял, может быть о том же
    /// окне.
    fn spares_closed(&mut self, kind: &ActionKind, rest: &str) -> bool {
        // Разбор остального переписал бы догадку об имени программы из первой просьбы.
        let guess = self.guess.clone();
        // «… и калькулятор»: ещё одно название к тому же «закрой».
        let spares = self.same_for(kind, rest).is_some()
            || seeks_other(rest)
            || self.parse(rest).is_some_and(|p| elsewhere(&p.kind));
        self.guess = guess;
        spares
    }

    /// Первая просьба, если её можно делать, оставив остальное продолжением.
    fn goes_first<'a>(
        &mut self,
        first: Parsed<'a>,
        text: &'a str,
        rest: &'a str,
        border: Border,
    ) -> Option<Parsed<'a>> {
        // Разбор остального переписал бы догадку об имени программы из первой просьбы.
        let guess = self.guess.clone();
        let fits = match &first.kind {
            // «Закрой ворд, сохрани»: сохранить просят до закрытия. Другому окну порядок не важен.
            kind if closes(kind) => border.sure && self.spares_closed(kind, rest),
            ActionKind::OpenApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::OpenSite { .. }
            | ActionKind::WebTab {
                op: WebTabOp::New | WebTabOp::OpenIn { .. },
            }
            | ActionKind::FrontWindow { .. } => true,
            ActionKind::SetSetting(_) => border.sure,
            ActionKind::System { op } => border.sure && leaves_on(*op),
            ActionKind::WebScroll { .. } | ActionKind::Scroll { .. } | ActionKind::WebBack => {
                border.sure
            }
            // «Открой файл сделай сам»: без знака это имя, а не команда «открыть файл».
            ActionKind::AppCommand { cmd } => {
                border.sure
                    && cmd.arg.is_none()
                    && (border.stop || self.parse_joined(text).is_none())
            }
            // Слова хозяина кончаются только на знаке: «файл сделай сам» это одно имя.
            ActionKind::OpenFile { .. }
            | ActionKind::FindFile { .. }
            | ActionKind::CopyFile { .. }
            | ActionKind::MoveFile { .. }
            | ActionKind::RenameFile { .. }
            | ActionKind::CreateFolder { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::OpenResult { .. }
            | ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::ClickText { .. }
            | ActionKind::FindOnPage { .. }
            | ActionKind::Timer { .. } => border.sure && border.stop,
            _ => false,
        };
        self.guess = guess;
        // «Открой блокнот на втором экране, напиши …»: место окна тоже остаётся продолжением.
        let tail = match first.tail {
            None => rest,
            Some(place) if window_place(&first.kind, place).is_some_and(|p| p.tail.is_none()) => {
                from_here(text, place)
            }
            Some(_) => return None,
        };
        fits.then_some(Parsed {
            tail: Some(tail),
            ..first
        })
    }
}

/// Место окна кончается там, где начинается новая просьба: «на втором экране, напиши привет».
pub(super) fn split_place(said: &str) -> (&str, Option<&str>) {
    let words = index(said);
    let next = (1..words.len()).find(|&i| border(said, &words, i).is_some());
    next.map_or((said, None), |i| {
        let at = words[i].from;
        (trim_edges(&said[..at]), Some(trim_edges(&said[at..])))
    })
}

/// Фраза от начала её куска `part` до конца.
pub(super) fn from_here<'a>(text: &'a str, part: &str) -> &'a str {
    trim_edges(&text[part.as_ptr() as usize - text.as_ptr() as usize..])
}

/// Что стоит между словом `i` и прошлым.
pub(super) fn gap<'a>(text: &'a str, words: &[Word<'_>], i: usize) -> &'a str {
    let before = &words[i - 1];
    &text[before.from + before.said.len()..words[i].from]
}

/// Знак, который ставят между просьбами.
pub(super) fn stops(gap: &str) -> bool {
    gap.contains([',', '.', ';', '!', '?'])
}

fn border(text: &str, words: &[Word<'_>], i: usize) -> Option<Border> {
    let word = &words[i];
    // Открытые и ещё не закрытые кавычки: это слова хозяина, а не просьба.
    if text[..word.from].matches(QUOTES).count() % 2 == 1 {
        return None;
    }
    let stop = stops(gap(text, words, i));
    // «Word Press», «Quick Start»: английский глагол без знака перед ним чаще часть названия.
    let sure = starts(words, i) && (stop || !word.said.is_ascii());
    let like = stop
        && i + 1 < words.len()
        && word.said.chars().count() >= MIN_VERB_CHARS
        && looks_imperative(word.said);
    (sure || like).then_some(Border { sure, stop })
}

/// Есть ли в тексте вторая просьба: «привет, сохрани».
#[must_use]
pub fn holds_request(text: &str) -> bool {
    let words = index(text);
    (1..words.len()).any(|i| border(text, &words, i).is_some_and(|b| b.sure && b.stop))
}

/// Файл, названный словами хозяина: они тянутся до конца фразы и забирают вопрос о нём.
pub(super) const fn names_file(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenFile { .. } | ActionKind::FindFile { .. }
    )
}

/// Попала ли в слова хозяина ещё одна просьба: «открой ворд, документ про отпуск», «поставь галочку
/// согласен, а рассылку убери», «напомни завтра про врача, а сегодняшнее напоминание сними». Код сделал
/// бы половину и сказал «готово», поэтому такую фразу целиком понимает мозг.
fn swallowed(kind: &ActionKind, said: &str) -> bool {
    if said.contains(QUOTES) {
        return false;
    }
    match kind {
        ActionKind::OpenFile { query: name, .. }
        | ActionKind::FindFile { query: name }
        | ActionKind::CreateFolder { name, .. } => not_a_name(name),
        ActionKind::DeleteFile { query } => may_ask_more(query),
        ActionKind::CopyFile { query, dest: other }
        | ActionKind::MoveFile { query, dest: other }
        | ActionKind::RenameFile {
            query,
            new_name: other,
        } => may_ask_more(query) || may_ask_more(other),
        ActionKind::WebSearch { query, .. } | ActionKind::FindOnPage { text: query } => {
            asks_more(query.as_str(), &index(query.as_str()))
        }
        // В имени кнопки бывает и «Сохранить и закрыть».
        ActionKind::Press { target, .. }
        | ActionKind::Toggle { target, .. }
        | ActionKind::Select { target, .. }
        | ActionKind::Expand { target, .. }
        | ActionKind::ClickText { text: target } => {
            let words = index(target.as_str());
            turns(&words).is_some() || goes_on(&words)
        }
        // «Переключись на вкладку с почтой и обнови её»: вкладку искали по всем словам.
        ActionKind::WebTab {
            op: WebTabOp::Switch(name),
        } => may_ask_more(name),
        ActionKind::Forget { query: about }
        | ActionKind::OpenResult {
            pick: ResultPick::Visited(about),
        } => holds_more(about.as_str()),
        ActionKind::Wait { op } => {
            matches!(&**op, WaitOp::Cancel(WaitPick::Reminder(about)) if holds_more(about.as_str()))
        }
        // «Напиши: …» это диктовка, просьб внутри неё нет.
        ActionKind::TypeText { text } => !said.contains(':') && tells_more(text, Told::Typed),
        ActionKind::SetValue { spec, .. } => {
            let text = spec.text.as_str();
            text.contains(':') || !said.contains(':') && holds_more(text)
        }
        ActionKind::Remember { text } => tells_more(text, Told::Fact),
        ActionKind::Remind { text, .. } | ActionKind::RemindAt { text, .. } => {
            tells_more(text, Told::Reminder)
        }
        _ => false,
    }
}

/// Имя файла или папки, в котором есть ещё что-то: «отчёт, но назови его черновик», «отчёт только не
/// новый». Знаков внутри имени вслух не называют.
fn not_a_name(name: &Target) -> bool {
    let name = name.as_str();
    let words = index(name);
    (1..words.len()).any(|i| {
        stops(gap(name, &words, i)) || ["кроме", "только"].contains(&words[i].folded.as_str())
    }) || holds_more(name)
        || picks_unknown(&words)
}

/// «Самый старый файл», «самую большую папку»: рука выбирает только по дате и по весу файла, а
/// остальное искала бы в именах. «Самый большой файл в Полке», «последний отчёт из Полки» она искала бы
/// по всему компьютеру: папок хозяина, кроме известных самой Windows, разбор не знает (25.12).
fn picks_unknown(words: &[Word<'_>]) -> bool {
    const BY_DATE: &[&str] = &["последн", "свеж", "недавн"];
    const BY_SIZE: &[&str] = &["больш", "тяжел", "маленьк", "легк"];
    // Начала слов о местах, которые рука знает сама.
    const PLACES: &[&str] = &[
        "загруз",
        "скачан",
        "докум",
        "рабоч",
        "стол",
        "картин",
        "фото",
        "изображ",
        "видео",
        "комп",
        "ноут",
        "диск",
        "интернет",
        "моих",
        "всех",
    ];
    let starts = |w: &Word<'_>, list: &[&str]| list.iter().any(|s| w.folded.starts_with(s));
    let folder = words.iter().any(|w| starts(w, &["папк", "каталог"]));
    let picks = |w: &Word<'_>| starts(w, BY_DATE) || starts(w, BY_SIZE);
    let strange = words.windows(2).any(|p| {
        ["в", "во", "из"].contains(&p[0].folded.as_str())
            && !(starts(&p[1], PLACES) || picks(&p[1]))
    });
    strange && words.iter().any(picks)
        || words.windows(2).any(|p| {
            starts(&p[0], &["самый", "самую", "самое", "самая", "самые"])
                && !starts(&p[1], BY_DATE)
                && (folder || !starts(&p[1], BY_SIZE))
        })
}

/// То же для имени, с которым что-то сделают: «черновик и почисти корзину», «архив и папку с ним».
/// Похожее на просьбу тоже к мозгу, хотя «книги и статьи» бывает и именем: ошибка здесь дороже.
fn may_ask_more(name: &Target) -> bool {
    let words = index(name.as_str());
    let another = |w: &Word<'_>| orders(w) || has_file_mark(w.said);
    not_a_name(name)
        || words
            .windows(2)
            .any(|p| is_connector(p[0].said) && another(&p[1]))
}

/// Где в словах «а» или «но»: дальше уже другая мысль. В имени так не бывает, а «вариант а» и «раздел
/// а» на этом кончаются.
fn turns(words: &[Word<'_>]) -> Option<usize> {
    let last = words.len().saturating_sub(1);
    (0..last).find(|&i| ["а", "но", "зато"].contains(&words[i].folded.as_str()))
}

/// «… в стоимость и отсортируй по ней», «… про врача, закрой хром», «… и дальше говори потише»: за
/// связкой или знаком новая просьба.
fn asks_more(text: &str, words: &[Word<'_>]) -> bool {
    (1..words.len())
        .filter(|&i| is_connector(words[i - 1].said) || stops(gap(text, words, i)))
        .any(|i| (i..words.len().min(i + 2)).any(|i| begs(words, i) && !lists(words, i)))
}

/// Стоит ли слово `i` в перечне дел: «… полить цветы и закрыть теплицу».
fn lists(words: &[Word<'_>], i: usize) -> bool {
    own_words::lists_on(words[..i].iter().map(|w| w.said), words[i].said)
}

/// «… духовку и глянь почту»: за связкой слово, похожее на просьбу, и о чём она. Списком глаголов всех
/// не назвать. «Ключи и очки» этим не кончаются, а ошибка стоит только вопроса мозгу.
fn goes_on(words: &[Word<'_>]) -> bool {
    (2..words.len())
        .any(|i| is_connector(words[i - 2].said) && orders(&words[i - 1]) && !lists(words, i - 1))
}

/// Есть ли в названном что-то сверх него: «про хлеб, а про молоко оставь».
fn holds_more(name: &str) -> bool {
    let words = index(name);
    turns(&words).is_some() || asks_more(name, &words) || goes_on(&words)
}

/// Зачем хозяин продиктовал текст.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    Typed,
    Fact,
    Reminder,
}

/// Есть ли в продиктованном тексте ещё одна просьба. «Запомни, что ключи у соседа, а паспорт в столе»
/// это один рассказ, а «напомни: купи хлеб и отправь фото» одно напоминание.
fn tells_more(text: &Target, told: Told) -> bool {
    let text = text.as_str();
    let words = index(text);
    let Some(first) = words.first() else {
        return false;
    };
    // В напоминании после «а» обычно второе дело: «…, а маме позвонить вечером». Остальной текст
    // уходит мозгу, только если в нём точно просьба.
    let deed = |i: usize| begs(&words, i) || told == Told::Reminder && like_verb(&words[i]);
    let after = turns(&words).map_or(words.len(), |i| i + 1);
    (after..words.len()).any(deed)
        || (told == Told::Typed || !orders(first)) && asks_more(text, &words)
        || match told {
            Told::Typed => false,
            Told::Fact => goes_on(&words) || asks_later(&words),
            Told::Reminder => !orders(first) && (goes_on(&words) || asks_later(&words)),
        }
}

/// Просят ли о чём-то не сразу за связкой: «… взять луковицы и прямо сейчас закрой вкладку», «… полить
/// цветы закрой вкладку». Знаков в деле напоминания уже нет.
fn asks_later(words: &[Word<'_>]) -> bool {
    (1..words.len()).any(|i| parts::asks(words[i].said) && !lists(words, i))
}

/// Просят ли словом `i` о деле.
pub(super) fn begs(words: &[Word<'_>], i: usize) -> bool {
    /// Своей руки под них у кода нет, но в словах хозяина это тоже просьба: «…, а про молоко оставь».
    const MORE: &[&str] = &[
        "оставь",
        "сними",
        "сбрось",
        "почисти",
        "очисти",
        "сожми",
        "сложи",
        "разложи",
        "разбери",
        "распечатай",
        "увеличь",
        "уменьши",
        "продолжи",
        "повтори",
        "подпиши",
        "скинь",
        "закинь",
        "говори",
        "пусть",
        "пускай",
    ];
    starts_deed(words, i) || parts::asks(words[i].said) || MORE.contains(&words[i].folded.as_str())
}

/// Есть ли среди слов глагол просьбы: «на девять отмени».
pub(super) fn holds_verb(text: &str) -> bool {
    let words = index(text);
    (0..words.len()).any(|i| begs(&words, i))
}

/// Похоже ли слово на глагол: «почисти», «почистить».
fn like_verb(word: &Word<'_>) -> bool {
    word.said.chars().count() >= MIN_VERB_CHARS && looks_imperative(word.said)
}

/// Похоже ли слово на просьбу, а не на название дела: «почисти», а не «почистить».
pub(super) fn orders(word: &Word<'_>) -> bool {
    let names_deed = ["ть", "ться", "чь"]
        .iter()
        .any(|end| word.folded.ends_with(end));
    like_verb(word) && (!names_deed || parts::asks(word.said))
}

/// Ищут или открывают что-то своё: «… и найди погоду», «… и открой чат гпт».
fn seeks_other(rest: &str) -> bool {
    const SEEK: &[&str] = &[
        "найди",
        "поищи",
        "загугли",
        "погугли",
        "открой",
        "запусти",
        "включи",
    ];
    index(rest)
        .first()
        .is_some_and(|w| SEEK.contains(&w.folded.as_str()))
        && !is_about_open(rest)
}

/// Что закрывают, а сказано не всё: «закрой хром, а вкладки запомни», «закрой ворд и сохрани».
/// Закрытое не вернуть, поэтому вперёд оно идёт, только если остальное его не касается.
const fn closes(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::CloseApp { .. }
            | ActionKind::FrontWindow {
                op: FrontOp::Close,
                ..
            }
            | ActionKind::WebTab {
                op: WebTabOp::Close | WebTabOp::CloseSite(_),
            }
    )
}

/// С этого слова начинают просьбу.
fn starts(words: &[Word<'_>], i: usize) -> bool {
    starts_deed(words, i) || spoken::is_request_verb(words[i].said)
}

/// После этого дела Windows можно просить дальше: она не выключилась и не заблокировалась.
const fn leaves_on(op: SystemOp) -> bool {
    matches!(
        op,
        SystemOp::Settings(_)
            | SystemOp::RecycleBin
            | SystemOp::Drive(_)
            | SystemOp::TaskManager
            | SystemOp::ShowDesktop
            | SystemOp::OnlyFront
            | SystemOp::RestoreWindows
            | SystemOp::Screenshot
    )
}

/// Дело в другом окне или вовсе без окна, а не в том, которое закрывают.
const fn elsewhere(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::CloseApp { .. }
            | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::OpenSite { .. }
            | ActionKind::OpenFile { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::SetSetting(_)
            | ActionKind::System { .. }
            | ActionKind::Remind { .. }
            | ActionKind::RemindAt { .. }
            | ActionKind::Timer { .. }
            | ActionKind::Timers { .. }
            | ActionKind::Wait { .. }
            | ActionKind::Remember { .. }
            | ActionKind::Forget { .. }
            | ActionKind::Recall { .. }
            | ActionKind::OwnPlayer { .. }
            | ActionKind::OwnWindow { .. }
            | ActionKind::FindFile { .. }
            | ActionKind::DeleteFile { .. }
            | ActionKind::CopyFile { .. }
            | ActionKind::MoveFile { .. }
            | ActionKind::RenameFile { .. }
            | ActionKind::CreateFolder { .. }
            | ActionKind::AskFolder { .. }
            | ActionKind::FindPackage { .. }
            | ActionKind::FindInstalled { .. }
            | ActionKind::UseBrowser { .. }
            | ActionKind::Draw { .. }
            | ActionKind::WebTab {
                op: WebTabOp::New | WebTabOp::OpenIn { .. },
            }
    )
}
