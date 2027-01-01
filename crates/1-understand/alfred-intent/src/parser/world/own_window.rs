//! Свои окна Альфреда без мозга: «открой мои данные», «закрой покупки», «окно с таймером вправо».
//!
//! Какое окно собрать, каким ему быть и что сделать внутри него, решает мозг: таких просьб бесконечно
//! много, и слов для них здесь нет. Здесь только короткое о самом окне, понятое до последнего слова.

use alfred_domain::{Pane, PaneOp, Target};
use alfred_fuzzy::same_word;

use super::helpers::{is_in, split_words};
use crate::normalize::split_word;
use deeds::{begins, deeds_of, has};

mod deeds;

const SHOW: &[&str] = &[
    "открой",
    "откройте",
    "открыть",
    "покажи",
    "покажите",
    "показать",
    "верни",
    "вернуть",
];
/// Свои данные хозяин правит сам, в окне.
const EDIT: &[&str] = &[
    "измени",
    "изменить",
    "исправь",
    "исправить",
    "обнови",
    "обновить",
    "поменяй",
    "поменять",
    "запиши",
    "записать",
];
const CLOSE: &[&str] = &[
    "закрой",
    "закройте",
    "закрыть",
    "убери",
    "уберите",
    "убрать",
    "спрячь",
    "спрятать",
];
const WINDOW: &[&str] = &["окно", "окна", "окном", "окошко", "окошка"];
const WINDOWS: &[&str] = &["окна", "окошки"];
const DATA: &[&str] = &["данные", "данными", "данных"];
const HIS: &[&str] = &["мои", "моими", "моих", "свои", "своими", "своих"];
const MINE_BESIDE: &[&str] = &[
    "личные",
    "личными",
    "личных",
    "с",
    "со",
    "мне",
    "все",
    "всеми",
];
/// «Какие мои данные ты знаешь», «какие мои данные у тебя есть».
const WHICH: &[&str] = &["какие", "что"];
const KNOWN: &[&str] = &[
    "ты",
    "у",
    "тебя",
    "тебе",
    "есть",
    "из",
    "о",
    "обо",
    "знаешь",
    "помнишь",
    "хранишь",
    "записаны",
    "записал",
    "сохранены",
    "сохранил",
    "сейчас",
    "уже",
];
/// Окна самого Альфреда, а не программ: «своё», «твоё», «окно Альфреда».
const ITS: &[&str] = &["свое", "твое", "свои", "твои", "альфреда"];
/// Слова рядом с именем окна, которые о самом окне ничего не говорят.
const BESIDE: &[&str] = &[
    "с",
    "со",
    "мне",
    "это",
    "этот",
    "эту",
    "то",
    "тот",
    "ту",
    "мое",
    "мой",
    "мою",
    "мои",
    "мной",
    "свое",
    "свой",
    "свою",
    "свои",
    "твое",
    "обратно",
    "снова",
    "опять",
];
/// Чем окно называют, кроме самого имени: «список покупок», «таймер чая».
const KINDS: &[&str] = &[
    "окно",
    "окошко",
    "список",
    "листок",
    "лист",
    "заметку",
    "заметка",
    "доску",
    "доска",
    "таблицу",
    "таблица",
    "табличку",
    "табличка",
    "панель",
    "пульт",
    "шпаргалку",
    "шпаргалка",
    "карточку",
    "карточка",
    "таймер",
    "счетчик",
    "секундомер",
];

/// Чем ещё зовут окно в других падежах: «окно со списком», «размер окна».
const KIND_FORMS: &str = "окна окну окне окном окошка окошку окошком списком листком заметкой доской \
    таблицей табличкой панелью пультом шпаргалкой карточкой таймером счетчиком секундомером";
/// Одно своё окно: «своё», «твоё», «окно Альфреда».
const ITS_ONE: &str = "свое твое своего твоего своему твоему альфреда";

/// Чем просят показать журнал, кроме [`SHOW`].
const LOOK: &[&str] = &[
    "посмотреть",
    "посмотри",
    "глянуть",
    "дай",
    "выведи",
    "загляни",
];
/// Обращение и вежливые слова перед просьбой.
const BEFORE: &[&str] = &[
    "альфред",
    "можешь",
    "можно",
    "хочу",
    "давай",
    "ну",
    "а",
    "и",
];
const DIARY: &[&str] = &["журнал", "журнала", "журнале"];
/// Слова рядом с журналом, с которыми он всё ещё журнал Альфреда. «Журнал событий» и «журнал
/// посещаемости» это чужие вещи.
const DIARY_BESIDE: &[&str] = &[
    "мне",
    "в",
    "что",
    "там",
    "у",
    "тебя",
    "дел",
    "просьб",
    "действий",
    "работы",
    "весь",
    "сейчас",
    "пожалуйста",
];

/// «Покажи журнал», «что у тебя в журнале»: хозяин хочет увидеть, что он просил и чем это кончилось.
#[must_use]
pub fn asks_diary(phrase: &str) -> bool {
    let low = phrase.to_lowercase().replace('ё', "е");
    let mut words = words(&low).filter(|word| !is_in(word, BEFORE));
    let Some(verb) = words.next() else {
        return false;
    };
    let mut named = false;
    let known = words.all(|word| {
        let is_it = is_in(word, DIARY);
        named |= is_it;
        is_it
            || [DIARY_BESIDE, ITS, WINDOW, SHOW]
                .iter()
                .any(|list| is_in(word, list))
            || ["свой", "твой", "своем", "твоем"].contains(&word)
    });
    known && named && (verb == "что" || is_in(verb, SHOW) || is_in(verb, LOOK))
}

/// Просьба к своим окнам, в которой имени окна нет.
pub(super) fn own_window_of(phrase: &str) -> Option<PaneOp> {
    if let Some((words, n)) = split_words::<10>(phrase) {
        let is_its = |word: &str| has(ITS_ONE, word);
        let is_window = |word: &str| is_in(word, WINDOW) || has(KIND_FORMS, word);
        let words = &words[..n];
        if words.iter().any(|word| is_its(word)) && words.iter().any(|word| is_window(word)) {
            let deeds = deeds_of(words, |word| is_its(word) || is_window(word));
            if let Some(deeds) = deeds {
                return Some(PaneOp::Do(Pane::Last, deeds));
            }
        }
    }
    let (verb, rest) = split_word(phrase.trim());
    let (words, n) = split_words::<8>(rest)?;
    let words = &words[..n];
    let mine = || Some(PaneOp::Show(Pane::Mine));
    let all = |known: &[&[&str]]| {
        words
            .iter()
            .all(|word| known.iter().any(|list| is_in(word, list)))
    };
    let says = |list: &[&str]| words.iter().any(|word| is_in(word, list));
    if says(DATA) {
        // Без глагола это «мои данные»: первое слово тогда уже «мои».
        let bare = is_in(verb, HIS) && n == 1;
        let named = bare || says(HIS) && all(&[DATA, HIS, MINE_BESIDE, WINDOW]);
        return match verb {
            _ if bare => mine(),
            v if named && (is_in(v, SHOW) || is_in(v, EDIT)) => mine(),
            v if named && is_in(v, CLOSE) && !is_in(v, &["убери", "уберите", "убрать"]) => {
                Some(PaneOp::Close(Some(Pane::Mine)))
            }
            v if is_in(v, WHICH) && says(HIS) && all(&[DATA, HIS, MINE_BESIDE, KNOWN]) => mine(),
            _ => None,
        };
    }
    if !is_in(verb, CLOSE) || !says(ITS) || !all(&[ITS, WINDOW, WINDOWS, &["все", "это"]]) {
        return None;
    }
    if says(WINDOWS) {
        return Some(PaneOp::Close(None));
    }
    says(WINDOW).then_some(PaneOp::Close(Some(Pane::Last)))
}

/// Просьба к своему окну по имени.
#[derive(Debug, PartialEq, Eq)]
pub struct NamedWindow {
    /// Что с ним сделать.
    pub op: PaneOp,
    /// Имя сказано целиком. Иначе та же фраза может быть и о программе: «закрой хром», когда открыто
    /// своё окно «Вкладки хрома».
    pub is_whole: bool,
}

/// «Закрой покупки», «открой окно с покупками», «покажи мой список покупок».
///
/// `names` это свои окна хозяина, открытые первыми; `true`: окно на экране. Показать его просят,
/// только назвав окном или своим: «покажи погоду» хочет новую погоду, а не вчерашний листок о ней.
#[must_use]
pub fn own_window_named(phrase: &str, names: &[(&str, bool)]) -> Option<NamedWindow> {
    if names.is_empty() {
        return None;
    }
    if let Some(found) = deeds_by_name(phrase, names) {
        return Some(found);
    }
    let (verb, rest) = split_word(phrase.trim());
    let closes = is_in(verb, CLOSE);
    if !closes && !is_in(verb, SHOW) {
        return None;
    }
    let low = rest.to_lowercase().replace('ё', "е");
    let said: Vec<&str> = words(&low).collect();
    let kind = said.iter().any(|word| is_in(word, KINDS));
    let own = |word: &&str| word.starts_with("мо") || word.starts_with("сво");
    if said.is_empty() || !closes && !kind && !said.iter().any(own) {
        return None;
    }
    let beside = |word: &str| is_in(word, BESIDE) || is_in(word, KINDS);
    let called: Vec<&str> = said.into_iter().filter(|word| !beside(word)).collect();
    let mut found: Option<NamedWindow> = None;
    for (name, is_open) in names {
        if closes && !is_open {
            continue;
        }
        let low = name.to_lowercase().replace('ё', "е");
        let mut own: Vec<&str> = words(&low).filter(|word| !beside(word)).collect();
        // Окно «Список» зовут одним этим словом.
        let is_kind = own.is_empty();
        if is_kind {
            own = words(&low).collect();
        }
        let has = |word: &&str| own.iter().any(|part| is_name_word(word, part));
        let is_named = if is_kind {
            called.is_empty() && words(rest).any(|word| has(&&*word.to_lowercase()))
        } else {
            !called.is_empty() && called.iter().all(has)
        };
        if !is_named {
            continue;
        }
        let said = |part: &&str| called.iter().any(|word| is_name_word(word, part));
        let is_whole = is_kind || own.iter().all(said);
        let pane = Pane::Own(Target::new(name));
        let op = if closes {
            PaneOp::Close(Some(pane))
        } else {
            PaneOp::Show(pane)
        };
        if is_whole {
            return Some(NamedWindow { op, is_whole });
        }
        found = found.or(Some(NamedWindow { op, is_whole }));
    }
    found
}

fn is_beside(word: &str) -> bool {
    is_in(word, BESIDE) || is_in(word, KINDS) || has(KIND_FORMS, word)
}

/// «Окно с покупками побольше», «сверни таймер чая»: дело с самим окном, которое назвали по имени.
/// Закрытое окно не двигают: его, может быть, просят сперва открыть.
fn deeds_by_name(phrase: &str, names: &[(&str, bool)]) -> Option<NamedWindow> {
    let low = phrase.to_lowercase().replace('ё', "е");
    let said: Vec<&str> = words(&low).collect();
    // Без слова «окно» так могли назвать и программу: «сверни хром».
    let is_kind = |word: &&str| is_in(word, KINDS) || has(KIND_FORMS, word);
    let mut found: Option<NamedWindow> = None;
    for (name, _) in names.iter().filter(|(_, is_open)| *is_open) {
        let low = name.to_lowercase().replace('ё', "е");
        let mut own: Vec<&str> = words(&low).filter(|word| !is_beside(word)).collect();
        if own.is_empty() {
            own = words(&low).collect();
        }
        let is_name = |word: &str| own.iter().any(|part| is_name_word(word, part));
        if !said.iter().any(|word| is_name(word)) {
            continue;
        }
        let Some(deeds) = deeds_of(&said, |word| is_name(word) || is_beside(word)) else {
            continue;
        };
        let is_said = |part: &&str| said.iter().any(|word| is_name_word(word, part));
        let is_whole = said.iter().any(is_kind) && own.iter().all(is_said);
        let op = PaneOp::Do(Pane::Own(Target::new(name)), deeds);
        if is_whole {
            return Some(NamedWindow { op, is_whole });
        }
        found = found.or(Some(NamedWindow { op, is_whole }));
    }
    found
}

impl NamedWindow {
    /// «Готово в своём окне», «хлеб в окне с покупками»: что названо и в каком из окон `names`.
    /// Просто «в окне» так не говорит: оно могло быть и чужим.
    #[must_use]
    pub fn within<'a>(target: &'a str, names: &[(&str, bool)]) -> Option<(&'a str, Pane)> {
        let (thing, place) = target.rsplit_once(" в ")?;
        let low = place.to_lowercase().replace('ё', "е");
        let is_its = |word: &str| has(ITS_ONE, word) || has("своем твоем", word);
        let is_window = |word: &str| is_in(word, WINDOW) || has(KIND_FORMS, word);
        if words(&low).any(is_its) && words(&low).all(|word| is_its(word) || is_window(word)) {
            return Some((thing, Pane::Last));
        }
        let near = |word: &str| is_its(word) || is_beside(word);
        let pane = names
            .iter()
            .filter(|(_, is_open)| *is_open)
            .find(|(name, _)| {
                let low_name = name.to_lowercase().replace('ё', "е");
                let own: Vec<&str> = words(&low_name).filter(|word| !is_beside(word)).collect();
                let is_name = |word: &str| own.iter().any(|part| is_name_word(word, part));
                words(&low).any(is_name) && words(&low).all(|word| is_name(word) || near(word))
            });
        pane.map(|(name, _)| (thing, Pane::Own(Target::new(name))))
    }

    /// Просьба о самом окне, в которой его никак не назвали: «сделай побольше», «перенеси на второй
    /// экран», «закрой». Окно здесь последнее, а о нём ли речь, решает тот, кто знает, с чем было
    /// последнее дело.
    #[must_use]
    pub fn unnamed(phrase: &str) -> Option<PaneOp> {
        let low = phrase.to_lowercase().replace('ё', "е");
        let said: Vec<&str> = words(&low).collect();
        let is_window = |word: &str| is_in(word, WINDOW) || has(KIND_FORMS, word);
        let is_it = |word: &str| is_window(word) || has("это его ее эту этот", word);
        let (verb, rest) = said.split_first()?;
        if is_in(verb, CLOSE) && rest.iter().all(|word| is_it(word)) {
            let is_plain = verb.starts_with("закр") || rest.iter().any(|word| is_window(word));
            return is_plain.then_some(PaneOp::Close(Some(Pane::Last)));
        }
        let is_asked = said.iter().any(|word| is_window(word) || begins(word));
        let deeds = is_asked.then(|| deeds_of(&said, is_it))??;
        Some(PaneOp::Do(Pane::Last, deeds))
    }
}

/// То же слово, каким его зовут в просьбе: «покупки» и «покупок», «заметка» и «заметок». Беглую
/// гласную [`same_word`] не знает, а спутать здесь почти не с чем: имён у хозяина несколько.
#[must_use]
pub fn is_name_word(said: &str, written: &str) -> bool {
    const BASE: usize = 4;
    const REST: usize = 3;
    let pairs = said.chars().zip(written.chars());
    let common = pairs.take_while(|(a, b)| a == b).count();
    // «Окно с покупками», а названо оно «Список покупок».
    let rest = |word: &str| {
        let with = usize::from(word.ends_with("ками"));
        word.chars().count().saturating_sub(common + with)
    };
    let is_near = |word: &str| rest(word) <= REST;
    same_word(said, written) || common >= BASE && is_near(said) && is_near(written)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    words.filter(|word| !word.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn his_own_data_and_the_own_windows_are_asked_in_plain_words() {
        let mine = Some(PaneOp::Show(Pane::Mine));
        let close = |pane| Some(PaneOp::Close(pane));
        let deeds = |said: &str| Some(PaneOp::Do(Pane::Last, Target::new(said)));
        for (phrase, want) in [
            ("открой мои данные", mine.clone()),
            ("Покажи окно с моими данными", mine.clone()),
            ("какие мои данные ты знаешь", mine.clone()),
            ("какие мои личные данные у тебя есть", mine.clone()),
            ("измени мои данные", mine.clone()),
            ("мои данные", mine),
            ("закрой мои данные", close(Some(Pane::Mine))),
            ("закрой своё окно", close(Some(Pane::Last))),
            ("убери окно Альфреда", close(Some(Pane::Last))),
            ("закрой все свои окна", close(None)),
            ("сверни своё окно", deeds(r#"{"low":true}"#)),
            ("передвинь своё окно вправо", deeds(r#"{"move":"right"}"#)),
            ("своё окно на весь экран", deeds(r#"{"size":"full"}"#)),
            (
                "перенеси твоё окно на второй экран",
                deeds(r#"{"move":"second screen"}"#),
            ),
            (
                "верни своему окну обычный размер",
                deeds(r#"{"size":"usual"}"#),
            ),
            // Что внутри и какого оно вида, понимает мозг.
            ("сделай своё окно тёмным", None),
            ("нажми готово в своём окне", None),
            ("сделай своё окно со списком дел", None),
            ("сделай свои окна побольше", None),
            // Это другие просьбы.
            ("убери мои данные", None),
            ("заполни форму моими данными", None),
            // Вписать их просят в форму на экране: это решает мозг.
            ("впиши мои данные", None),
            ("открой мои данные в экселе", None),
            ("открой папку данные", None),
            ("открой мои документы", None),
            ("закрой окно", None),
            ("закрой все окна", None),
            ("закрой", None),
        ] {
            assert_eq!(own_window_of(phrase), want, "{phrase}");
        }
    }

    #[test]
    fn his_diary_is_not_a_journal_of_something_else() {
        for (phrase, is_his) in [
            ("Покажи журнал", true),
            ("Альфред, открой свой журнал", true),
            ("что у тебя в журнале?", true),
            ("можешь посмотреть журнал", true),
            ("открой журнал событий", false),
            ("открой журнал посещаемости", false),
            ("покажи журналы", false),
            ("что ты делаешь", false),
            ("закрой журнал", false),
        ] {
            assert_eq!(asks_diary(phrase), is_his, "{phrase}");
        }
    }

    #[test]
    fn an_own_window_is_called_by_its_name_in_any_case() {
        let names = [
            ("Список покупок", true),
            ("Вкладки хрома", true),
            ("Таймер", true),
            ("Погода", false),
        ];
        let own = |name: &str| Pane::Own(Target::new(name));
        let close = |name: &str| PaneOp::Close(Some(own(name)));
        let does = |name: &str, deeds: &str| PaneOp::Do(own(name), Target::new(deeds));
        for (phrase, want) in [
            ("закрой покупки", Some((close("Список покупок"), true))),
            (
                "убери список покупок",
                Some((close("Список покупок"), true)),
            ),
            ("закрой хром", Some((close("Вкладки хрома"), false))),
            ("закрой таймер", Some((close("Таймер"), true))),
            (
                "открой окно погода",
                Some((PaneOp::Show(own("Погода")), true)),
            ),
            (
                "покажи мой список покупок",
                Some((PaneOp::Show(own("Список покупок")), true)),
            ),
            // Закрывать нечего, а погоду хотят свежую.
            ("закрой погоду", None),
            ("покажи погоду", None),
            ("закрой окно", None),
            ("закрой телеграм", None),
            ("закрой покупки в экселе", None),
            (
                "окно с покупками побольше",
                Some((does("Список покупок", r#"{"size":"more"}"#), true)),
            ),
            (
                "убери окно со списком покупок в правый верхний угол",
                Some((does("Список покупок", r#"{"move":"right top"}"#), true)),
            ),
            (
                "держи окно с таймером поверх остальных",
                Some((does("Таймер", r#"{"pin":true}"#), true)),
            ),
            // Так могли назвать и программу.
            (
                "сверни хром",
                Some((does("Вкладки хрома", r#"{"low":true}"#), false)),
            ),
            ("сверни окно погода", None),
            ("сделай окно с таймером на пять минут", None),
            ("добавь в список покупок сыр", None),
            ("окно с покупками больше не нужно", None),
            ("открой список", None),
        ] {
            let found = own_window_named(phrase, &names);
            let found = found.map(|found| (found.op, found.is_whole));
            assert_eq!(found, want, "{phrase}");
        }
        assert_eq!(own_window_named("закрой покупки", &[]), None);
    }

    /// Так говорят и о программе впереди: о каком окне речь, решает вызывающий, а слова понятны все.
    #[test]
    fn a_window_that_was_not_named_is_the_last_one() {
        let deeds = |said: &str| Some(PaneOp::Do(Pane::Last, Target::new(said)));
        let close = Some(PaneOp::Close(Some(Pane::Last)));
        for (phrase, want) in [
            ("сделай побольше", deeds(r#"{"size":"more"}"#)),
            ("сверни", deeds(r#"{"low":true}"#)),
            (
                "перенеси его на другой экран",
                deeds(r#"{"move":"other screen"}"#),
            ),
            ("подвинь окно чуть вправо", deeds(r#"{"move":"right"}"#)),
            (
                "сделай поменьше и поставь слева",
                deeds(r#"{"size":"less","move":"left"}"#),
            ),
            ("закрой", close.clone()),
            ("закрой это окно", close),
            // Ни слова о том, что двигать.
            ("вправо", None),
            ("больше", None),
            // Куда, не сказано или сказано дважды.
            ("перенеси", None),
            ("поставь слева справа", None),
            ("поставь на правый экран", None),
            ("убери это", None),
            ("закрой вкладку", None),
            ("сделай погромче", None),
            ("сверни хром", None),
        ] {
            assert_eq!(NamedWindow::unnamed(phrase), want, "{phrase}");
        }
        let names = [("Список покупок", true)];
        let within = |said| NamedWindow::within(said, &names);
        assert_eq!(within("готово в своём окне"), Some(("готово", Pane::Last)));
        let shopping = Pane::Own(Target::new("Список покупок"));
        assert_eq!(within("хлеб в окне с покупками"), Some(("хлеб", shopping)));
        assert_eq!(within("войти в почту"), None);
        assert_eq!(within("готово в окне"), None);
        let count = |phrase| NamedWindow::count(phrase).map(|ask| (ask.kind, ask.deeds));
        let timer = Some("timer");
        for (phrase, want) in [
            ("останови таймер", Some((timer, r#""go":false"#))),
            ("поставь таймер на паузу", Some((timer, r#""go":false"#))),
            (
                "запусти секундомер заново",
                Some((Some("watch"), r#""reset":true,"go":true"#)),
            ),
            ("останови", Some((None, r#""go":false"#))),
            ("сбрось его", Some((None, r#""reset":true"#))),
            ("выключи", None),
            ("поставь таймер", None),
            ("поставь таймер на пять минут", None),
            ("останови запись", None),
        ] {
            assert_eq!(count(phrase), want, "{phrase}");
        }
    }
}
