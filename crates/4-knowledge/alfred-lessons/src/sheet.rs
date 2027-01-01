//! Чей это лист. Программы возвращают прошлые документы, а Windows прячет расширения файлов,
//! поэтому заголовку самому по себе верить нельзя. Свой лист доказывается одним из двух:
//!
//! - по порядку: на два «создать» программа ответила «Документ1» и «Документ2». Имя с
//!   следующим номером могло появиться только в ответ;
//! - пустотой: лист назван безымянным и вызывающий прочитал, что в нём ничего нет.

use alfred_desktop::{Content, ContentKind, UiElement, UiRect, UiRole};

use crate::lesson::PROBE_TEXT;

/// Слова, которыми программы зовут новый, ещё не сохранённый лист.
const UNTITLED: &[&str] = &[
    "безымянн",
    "без имени",
    "без названия",
    "untitled",
    "unbenannt",
    "ohne titel",
    "sans titre",
];

/// Сколько нажатий даём себе, чтобы вернуться к листу после изучения.
pub const BACK_TRIES: usize = 6;
/// Отказ: вернуться к своему листу не вышло.
pub const NOT_BACK: &str = "после изучения впереди не свой лист: дальше не иду";
const OTHER_PROGRAM: &str = "после изучения впереди чужая программа: дальше не иду";
const ASKED: &str = "после изучения программа что-то спрашивает: дальше не иду";

/// Шаг обратно к своему листу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    /// Свой лист впереди.
    Here,
    /// Закрыть в своём окне то, что осталось открытым после обхода: меню, начальную страницу.
    Escape,
    /// Вывести вперёд своё окно.
    Focus,
    /// Отказ с причиной.
    GiveUp(&'static str),
}

/// `front` — окно впереди и своей ли оно программы, `asks` — оно ждёт ответа на вопрос,
/// `proven` — свой лист впереди и вопросов нет.
///
/// «Escape» идёт только своему окну. Процесса мало: у многих программ документы хозяина открыты в
/// том же процессе, и «Escape» стёр бы то, что он набирает в ячейке. Диалоги своего окна система
/// и так отдаёт как само окно, а на вопрос за хозяина не отвечаем. Первое «Escape» (`escaped` ещё
/// ложь) шлётся всегда: начальная страница не меняет заголовка, а на самом листе оно ничего не
/// делает. Чужая программа впереди после обхода — обычно система отдала ей фокус, когда закрылось
/// последнее меню: своё окно выводится вперёд, ей самой ничего не посылается. Вернулся ли хозяин,
/// вызывающий проверяет перед каждым шагом.
#[must_use]
pub fn way_back<W: Copy + PartialEq>(
    front: Option<(W, bool)>,
    own: W,
    asks: bool,
    proven: bool,
    escaped: bool,
    tried: usize,
) -> Back {
    match front {
        Some((_, false)) if tried >= BACK_TRIES => Back::GiveUp(OTHER_PROGRAM),
        Some((_, false)) => Back::Focus,
        _ if asks => Back::GiveUp(ASKED),
        Some((w, _)) if w == own && !escaped => Back::Escape,
        _ if proven => Back::Here,
        _ if tried >= BACK_TRIES => Back::GiveUp(NOT_BACK),
        Some((w, _)) if w == own => Back::Escape,
        _ => Back::Focus,
    }
}

/// Имя своего листа в заголовке окна, строчными буквами.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetName(String);

impl SheetName {
    /// По заголовкам после первого и второго «создать».
    #[must_use]
    pub fn by_count(first: &str, second: &str) -> Option<Self> {
        if names_file(first) || names_file(second) {
            return None;
        }
        let (first, second) = (first.to_lowercase(), second.to_lowercase());
        let (old, new): (Vec<&str>, Vec<&str>) =
            (words(&first).collect(), words(&second).collect());
        if old.len() != new.len() {
            return None;
        }
        let mut differ = old
            .iter()
            .zip(&new)
            .enumerate()
            .filter(|(_, (was, now))| was != now);
        let (Some((at, (was, now))), None) = (differ.next(), differ.next()) else {
            return None;
        };
        let ((stem, number), (next_stem, next)) = (numbered(was)?, numbered(now)?);
        if stem != next_stem || number.checked_add(1) != Some(next) {
            return None;
        }
        // Голый номер узнаётся только вместе со словом перед ним: «Untitled 2».
        if stem.is_empty() {
            let before = new.get(at.checked_sub(1)?)?;
            return Some(Self(format!("{before} {now}")));
        }
        Some(Self((*now).to_owned()))
    }

    /// Безымянный лист: годится, только если вызывающий доказал, что он пуст.
    #[must_use]
    pub fn untitled(title: &str) -> Option<Self> {
        let low = title.to_lowercase();
        if names_file(title) {
            return None;
        }
        UNTITLED
            .iter()
            .find(|w| low.contains(**w))
            .map(|w| Self((*w).to_owned()))
    }

    /// Всё ещё этот лист: его имя в заголовке. Некоторые редакторы зовут безымянный лист первой
    /// строкой текста, поэтому узнаётся и пробный текст.
    #[must_use]
    pub fn still(&self, title: &str) -> bool {
        let low = title.to_lowercase();
        if names_file(title) {
            return false;
        }
        if low.contains(&PROBE_TEXT.to_lowercase()) {
            return true;
        }
        if numbered(&self.0).is_none() {
            return low.contains(&self.0);
        }
        // Целыми словами: «Документ1» не должен узнаваться в «Документ12».
        let own: Vec<&str> = self.0.split(' ').collect();
        let all: Vec<&str> = words(&low).collect();
        all.windows(own.len()).any(|w| w == own.as_slice())
    }

    /// Похоже ли имя листа на недоотменённую пробу: «отменить» снимает набранное по словам, и лист,
    /// названный первой строкой, на время зовётся «Alfred». Так может зваться и чужой документ,
    /// поэтому вызывающий обязан сверить и текст: [`probe_part`].
    #[must_use]
    pub fn maybe_probe(title: &str) -> bool {
        let name = title.split(['-', '–', '—']).next().unwrap_or_default();
        !names_file(title) && probe_part(name.trim_matches(|c: char| !c.is_alphanumeric()))
    }

    /// Лист, который программа назвала началом набранного на нём текста. `typed` — только то, что
    /// в этом уроке напечатал сам Альфред.
    #[must_use]
    pub fn by_text(title: &str, typed: &[String]) -> Option<Self> {
        let low = title.to_lowercase();
        // Программа дописывает себя в конец заголовка, а знак несохранённого ставит в начало.
        let at = [" - ", " – ", " — "]
            .iter()
            .filter_map(|d| low.rfind(d))
            .max()?;
        let name = low[..at].trim_matches(|c: char| !c.is_alphanumeric());
        let ours = |t: &String| {
            let rest = t.trim().to_lowercase();
            rest.trim_start_matches(|c: char| !c.is_alphanumeric())
                .starts_with(name)
        };
        (!names_file(title) && name.chars().count() > 1 && typed.iter().any(ours))
            .then(|| Self(name.to_owned()))
    }

    /// Имя для поиска в вопросе программы.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Окна, через которые Альфред прошёл, пока просил новый лист. Программа может сама открыть рядом
/// прошлый документ хозяина: такого окна здесь нет, и закрывать его нельзя.
#[derive(Debug)]
pub struct Passed<W>(Vec<(W, String)>);

impl<W> Default for Passed<W> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<W: PartialEq> Passed<W> {
    /// Запомнить окно с его заголовком; для закрытия считается последний.
    pub fn note(&mut self, window: W, title: &str) {
        self.0.push((window, title.to_owned()));
    }

    /// Проходил ли Альфред через это окно.
    #[must_use]
    pub fn knows(&self, window: &W) -> bool {
        self.0.iter().any(|(w, _)| w == window)
    }

    /// Можно ли просить окно закрыться: оно своё, и документ в нём с тех пор не сменился.
    #[must_use]
    pub fn may_close(&self, window: &W, title: &str) -> bool {
        let last = self.0.iter().rev().find(|(w, _)| w == window);
        last.is_some_and(|(_, was)| was == title)
    }

    /// Носило ли окно этот заголовок, пока Альфред просил новый лист: такую вкладку он уже видел
    /// пустой.
    #[must_use]
    pub fn was(&self, window: &W, title: &str) -> bool {
        self.0.iter().any(|(w, was)| w == window && was == title)
    }
}

/// Сколько в окне вкладок с документами. Вкладка — её имя, верх и низ на экране.
///
/// Вкладки документов узнаются по открытой: её имя стоит в заголовке окна, а имени раздела ленты
/// там нет. Остальные документы — вкладки в одном ряду с ней.
#[must_use]
pub fn document_tabs(title: &str, tabs: &[(&str, i32, i32)]) -> usize {
    let title = title.to_lowercase();
    let parts: Vec<Vec<&str>> = title
        .split(['-', '–', '—'])
        .map(|part| words(part).collect())
        .filter(|part: &Vec<&str>| !part.is_empty())
        .collect();
    // К имени на вкладке программа может дописать состояние: «Дневник. Изменено».
    let open = tabs.iter().filter(|(name, ..)| {
        let low = name.to_lowercase();
        let name: Vec<&str> = words(&low).collect();
        parts.iter().any(|part| name.starts_with(part)) || stands_whole(&title, &low)
    });
    open.map(|(_, top, bottom)| {
        let middle = top.midpoint(*bottom);
        let row = |(_, top, bottom): &&(&str, i32, i32)| (*top..*bottom).contains(&middle);
        tabs.iter().filter(row).count()
    })
    .max()
    .unwrap_or(0)
}

/// Стоит ли имя в заголовке целиком: в нём самом бывает чёрточка, «Untitled-1».
fn stands_whole(title: &str, name: &str) -> bool {
    let name = name.trim_matches(|c: char| !c.is_alphanumeric());
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    !name.is_empty()
        && title.match_indices(name).any(|(at, _)| {
            edge(title[..at].chars().next_back()) && edge(title[at + name.len()..].chars().next())
        })
}

/// Кнопка сообщения, которое ничего не спрашивает.
const ACKNOWLEDGE: &[&str] = &["ok", "ок"];
/// Крестик в заголовке окна: ответом он не считается.
const CROSS: &[&str] = &["закрыть", "close", "schließen"];

/// Единственная ли это кнопка «ОК»: рядом с любой другой («Отмена», «Да») окно уже спрашивает, и
/// отвечать на него не нам. `names` — нормализованные имена кнопок; отдаёт номер «ОК».
#[must_use]
pub fn only_ok(names: &[Box<str>]) -> Option<usize> {
    let mut real = (0..names.len()).filter(|i| !CROSS.contains(&&*names[*i]));
    match (real.next(), real.next()) {
        (Some(at), None) if ACKNOWLEDGE.contains(&&*names[at]) => Some(at),
        _ => None,
    }
}

/// Непустое начало пробного текста и ничего кроме него.
#[must_use]
pub fn probe_part(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && PROBE_TEXT.starts_with(text)
}

/// Поле `focus` и есть весь документ окна `window`: занимает больше половины, таблиц в окне нет и
/// других полей тоже. Строка формул или поиск сюда не проходят: пустые они и рядом с чужой работой.
/// Прочитано не всё: не доказано.
#[must_use]
pub fn whole_document(
    focus: UiRect,
    window: UiRect,
    controls: &[UiElement],
    content: &Content,
) -> bool {
    let area = |r: UiRect| {
        let side = |a: i32, b: i32| i64::from(b.saturating_sub(a).max(0));
        side(r.left, r.right) * side(r.top, r.bottom)
    };
    let other =
        |e: &UiElement| matches!(e.role, UiRole::Edit | UiRole::Document) && e.rect != Some(focus);
    let table = |k| matches!(k, ContentKind::Table | ContentKind::Cell);
    area(focus) * 2 > area(window)
        && !controls.iter().any(other)
        && content.cut.is_none()
        && !content.items.iter().any(|i| table(i.kind))
}

/// Осталось ли на листе только напечатанное Альфредом: каждая строка целиком из `typed` или остаток
/// пробы. Одна чужая строка, и лист уже не только его.
#[must_use]
pub fn only_typed(text: &str, typed: &[String]) -> bool {
    let known = |line: &str| {
        let mut all = typed.iter().flat_map(|t| t.lines());
        all.any(|t| t.trim() == line) || probe_part(line)
    };
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.all(known)
}

fn words(title: &str) -> impl Iterator<Item = &str> {
    title
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
}

/// Слово с номером на конце: «документ» и 2. Голый номер годится: «Untitled 2».
fn numbered(word: &str) -> Option<(&str, u32)> {
    let stem = word.trim_end_matches(|c: char| c.is_ascii_digit());
    word[stem.len()..].parse().ok().map(|n| (stem, n))
}

/// Есть ли в заголовке имя файла: слово с расширением из букв и цифр, которое начинается с буквы.
#[must_use]
pub fn names_file(title: &str) -> bool {
    title.split_whitespace().any(|word| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        word.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && (1..=5).contains(&ext.chars().count())
                && ext.starts_with(|c: char| c.is_alphabetic())
                && ext.chars().all(char::is_alphanumeric)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_number_proves_the_sheet_is_ours() {
        let ours = |a, b| SheetName::by_count(a, b);
        let name = ours("Презентация1 - PowerPoint", "Презентация2 - PowerPoint");
        assert_eq!(name.as_ref().map(SheetName::as_str), Some("презентация2"));
        for (a, b) in [
            // «Создать» не сработало: документ хозяина остался на месте.
            ("Дневник – Блокнот", "Дневник – Блокнот"),
            // Программа ещё загружалась и вернула прошлый документ.
            ("Блокнот", "Дневник – Блокнот"),
            ("План 2025 - Таблицы", "Смета 2026 - Таблицы"),
            ("отчёт1.docx - Word", "отчёт2.docx - Word"),
        ] {
            assert_eq!(ours(a, b), None, "{b}");
        }
    }

    #[test]
    fn a_small_field_or_a_table_never_stands_for_the_document() {
        let rect = |bottom| UiRect {
            left: 0,
            top: 0,
            right: 100,
            bottom,
        };
        let (window, editor, bar) = (rect(100), rect(80), rect(5));
        let field = |r| {
            let mut e = UiElement::new([1].into(), "", UiRole::Edit, true);
            e.rect = Some(r);
            e
        };
        let mut content = Content::default();
        assert!(whole_document(editor, window, &[field(editor)], &content));
        assert!(!whole_document(bar, window, &[field(bar)], &content));
        let two = [field(editor), field(bar)];
        assert!(!whole_document(editor, window, &two, &content));
        content.items.push(alfred_desktop::ContentItem {
            rect: editor,
            kind: ContentKind::Table,
            name: "".into(),
            selected: false,
            focused: false,
        });
        assert!(!whole_document(editor, window, &[], &content));
    }

    #[test]
    fn one_line_of_the_owner_makes_the_sheet_his() {
        let typed = ["яблоко\nгруша".to_owned()];
        assert!(only_typed("груша\r\nяблоко\r\n", &typed) && only_typed("", &typed));
        assert!(!only_typed("груша\nпозвонить маме", &typed) && !only_typed("гру", &typed));
    }

    #[test]
    fn a_sheet_named_by_its_first_line_is_known_only_by_text_alfred_typed() {
        let typed = ["Список покупок на май".to_owned()];
        let known = |title| SheetName::by_text(title, &typed).is_some();
        assert!(known("*Список покупок – Блокнот") && known("Список покупок на май - Notes"));
        for foreign in [
            "Дневник – Блокнот",
            "Список покупок.txt – Блокнот",
            "Список дел – Блокнот",
            "Блокнот",
        ] {
            assert!(!known(foreign), "{foreign}");
        }
    }

    #[test]
    fn only_windows_alfred_passed_through_may_be_closed() {
        let mut passed = Passed::default();
        passed.note(1, "PowerPoint");
        passed.note(1, "Презентация1 - PowerPoint");
        assert!(passed.may_close(&1, "Презентация1 - PowerPoint"));
        // В том же окне открылся другой документ, рядом само появилось другое окно.
        assert!(!passed.may_close(&1, "Диплом - PowerPoint"));
        assert!(!passed.knows(&2) && !passed.may_close(&2, "Презентация1 - PowerPoint"));
    }

    #[test]
    fn only_a_message_without_a_choice_is_acknowledged() {
        let at = |names: &[&str]| only_ok(&names.iter().map(|n| (*n).into()).collect::<Vec<_>>());
        assert_eq!(at(&["close", "ok"]), Some(1));
        assert_eq!(at(&["ok", "cancel"]), None);
        assert_eq!(at(&["ок", "удалить"]), None);
        // Безымянная кнопка может быть чем угодно.
        assert_eq!(at(&["ok", ""]), None);
        assert_eq!(at(&["close"]), None);
    }

    #[test]
    fn document_tabs_are_not_ribbon_tabs() {
        let tabs = [
            ("Дневник. Изменено", 5, 35),
            ("Смета", 5, 35),
            ("Вид", 40, 70),
        ];
        assert_eq!(document_tabs("*Дневник – Блокнот", &tabs), 2);
        // Чёрточка в самом имени не прячет соседние документы.
        let dashed = [("Untitled-1", 5, 35), ("смета.txt", 5, 35)];
        assert_eq!(document_tabs("Untitled-1 - Visual Studio Code", &dashed), 2);
        let ribbon = [("Главная", 40, 70), ("Вставка", 40, 70)];
        assert_eq!(document_tabs("Презентация1 - PowerPoint", &ribbon), 0);
    }

    #[test]
    fn a_foreign_document_in_the_same_window_is_noticed() {
        let name = SheetName::by_count("Документ1 - Word", "Документ2 - Word");
        assert!(name.is_some_and(|n| {
            n.still("*Документ2 - Word")
                && !n.still("Документ12 - Word")
                && !n.still("Дневник - Word")
                && !n.still("Дневник.docx - Word")
        }));
        let name = SheetName::untitled("Безымянный – Paint");
        assert!(name.is_some_and(|n| n.still("Безымянный – Paint") && !n.still("Отпуск – Paint")));
        assert_eq!(SheetName::untitled("Дневник – Блокнот"), None);
        assert!(SheetName::maybe_probe("*Alfred – Блокнот"));
        assert!(!SheetName::maybe_probe("Alfred план – Блокнот"));
        assert!(!SheetName::maybe_probe("Alfred.txt – Блокнот"));
    }

    #[test]
    fn after_the_map_only_the_own_window_gets_keys() {
        let (own, second, other) = ((1, true), (2, true), (3, false));
        let back = |front, asks, proven, tried| way_back(front, 1, asks, proven, tried > 0, tried);
        // Начальная страница в своём окне: заголовок тот же, но «Escape» всё равно нужен.
        assert_eq!(back(Some(own), false, true, 0), Back::Escape);
        assert_eq!(back(Some(own), false, true, 1), Back::Here);
        // Второе окно того же процесса может быть документом хозяина: клавиш ему нет.
        for tried in 0..BACK_TRIES {
            assert_eq!(back(Some(second), false, false, tried), Back::Focus);
        }
        assert_eq!(back(None, false, false, 0), Back::Focus);
        let refused = |why| Back::GiveUp(why);
        assert_eq!(back(Some(own), true, false, 0), refused(ASKED));
        // Чужой программе клавиш нет: только своё окно вперёд, и «Escape» после этого ещё нужен.
        assert_eq!(back(Some(other), false, false, 0), Back::Focus);
        assert_eq!(way_back(Some(own), 1, false, true, false, 1), Back::Escape);
        assert_eq!(
            back(Some(other), false, false, BACK_TRIES),
            refused(OTHER_PROGRAM)
        );
        assert_eq!(back(Some(own), false, false, BACK_TRIES), refused(NOT_BACK));
    }
}
