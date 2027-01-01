//! Разбор русской фразы в запрос.

use super::{FileQuery, Sort, TimeFilter, is_file_word, is_folder_word, is_stop};
use crate::kind::Kind;
use crate::known::KnownFolder;
use alfred_fuzzy::Lexicon;
use std::fmt;

/// Названия месяцев в трёх падежах: номер месяца на единицу больше позиции.
const MONTHS: [&[&str]; 12] = [
    &["январь", "января", "январе"],
    &["февраль", "февраля", "феврале"],
    &["март", "марта", "марте"],
    &["апрель", "апреля", "апреле"],
    &["май", "мая", "мае"],
    &["июнь", "июня", "июне"],
    &["июль", "июля", "июле"],
    &["август", "августа", "августе"],
    &["сентябрь", "сентября", "сентябре"],
    &["октябрь", "октября", "октябре"],
    &["ноябрь", "ноября", "ноябре"],
    &["декабрь", "декабря", "декабре"],
];
/// Словарь классов и времени строже общего: «март» не должен слышаться как «ворд».
const MAIN_THRESHOLD: f32 = 0.86;

#[derive(Debug, Clone, Copy)]
enum Tag {
    Kind(Kind),
    /// «Документ»: чаще текст, но не обязательно.
    Paper,
    Time(TimeFilter),
    Sort(Sort),
    Folder(KnownFolder),
}

/// «последние три дня», «за 2 недели»: (суток, слов).
fn last_days(words: &[&str], i: usize) -> Option<(u32, usize)> {
    let skip = usize::from(matches!(words.get(i)?, &("за" | "последние" | "последних")));
    let skip = if skip == 1 && matches!(words.get(i + 1), Some(&"последние" | &"последних"))
    {
        2
    } else {
        skip
    };
    if skip == 0 {
        return None;
    }
    let n = words.get(i + skip)?;
    let count: u32 = n.parse().ok().or_else(|| {
        let table = [
            "один",
            "два",
            "три",
            "четыре",
            "пять",
            "шесть",
            "семь",
            "восемь",
            "девять",
            "десять",
        ];
        let n = n.replace("две", "два");
        table
            .iter()
            .position(|t| *t == n)
            .and_then(|p| u32::try_from(p + 1).ok())
    })?;
    let unit = words.get(i + skip + 1)?;
    let per = match *unit {
        "день" | "дня" | "дней" | "суток" => 1,
        "неделю" | "недели" | "недель" => 7,
        "месяц" | "месяца" | "месяцев" => 30,
        _ => return None,
    };
    (1..=365)
        .contains(&count)
        .then_some((count * per, skip + 2))
}

/// Разбор русской фразы в запрос. Держит словари, поэтому создаётся один раз.
pub struct QueryParser {
    main: Lexicon<Tag>,
    folders: Lexicon<KnownFolder>,
}

impl fmt::Debug for QueryParser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("QueryParser")
    }
}

/// Разобранная фраза: запрос и названная известная папка (путь подставляет вызывающий).
#[derive(Debug, Clone)]
pub struct Parsed {
    /// Запрос без папки.
    pub query: FileQuery,
    /// Названная известная папка.
    pub folder: Option<KnownFolder>,
}

impl Default for QueryParser {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryParser {
    /// Словари слов запроса.
    #[must_use]
    #[allow(clippy::too_many_lines)] // таблица слов, а не логика
    pub fn new() -> Self {
        let mut m = Lexicon::new().with_threshold(MAIN_THRESHOLD);
        m.add_all(
            &["pdf", "пдф", "пдфка", "пдфку", "пэдэф"],
            Tag::Kind(Kind::Pdf),
        );
        m.add_all(&["документ", "документы", "документа"], Tag::Paper);
        m.add_all(
            &["ворд", "ворде", "word", "текстовый", "текстовые"],
            Tag::Kind(Kind::Doc),
        );
        m.add_all(
            &[
                "таблица",
                "таблицу",
                "таблицы",
                "табличка",
                "табличку",
                "эксель",
                "экселе",
                "excel",
            ],
            Tag::Kind(Kind::Sheet),
        );
        m.add_all(
            &[
                "презентация",
                "презентацию",
                "презентации",
                "слайды",
                "повер поинт",
                "павер поинт",
                "поверпоинт",
                "powerpoint",
            ],
            Tag::Kind(Kind::Slides),
        );
        m.add_all(
            &[
                "картинка",
                "картинку",
                "картинки",
                "изображение",
                "изображения",
                "фото",
                "фотографию",
                "фотография",
                "фотографии",
                "фотка",
                "фотку",
                "фотки",
                "скриншот",
                "скриншоты",
            ],
            Tag::Kind(Kind::Image),
        );
        m.add_all(
            &["видео", "ролик", "ролики", "фильм", "фильмы", "видос"],
            Tag::Kind(Kind::Video),
        );
        m.add_all(
            &[
                "песня",
                "песню",
                "песни",
                "трек",
                "треки",
                "аудио",
                "нашид",
                "нашиды",
            ],
            Tag::Kind(Kind::Audio),
        );
        m.add_all(&["архив", "зип", "zip"], Tag::Kind(Kind::Archive));
        m.add_all(&["скрипт", "исходник"], Tag::Kind(Kind::Code));
        m.add_all(
            &["программа", "программу", "установщик", "инсталлятор"],
            Tag::Kind(Kind::Exe),
        );
        m.add_all(
            &["вчерашний", "вчерашнюю", "вчерашнее", "вчерашние", "вчера"],
            Tag::Time(TimeFilter::Yesterday),
        );
        m.add_all(
            &["позавчера", "позавчерашний", "позавчерашние"],
            Tag::Time(TimeFilter::DayBeforeYesterday),
        );
        for (number, forms) in MONTHS.iter().enumerate() {
            let number = u8::try_from(number + 1).unwrap_or(1);
            m.add_all(forms, Tag::Time(TimeFilter::Month(number)));
        }
        m.add_all(
            &["сегодняшний", "сегодняшнюю", "сегодняшнее", "сегодня"],
            Tag::Time(TimeFilter::Today),
        );
        m.add_all(
            &[
                "последний",
                "последнюю",
                "последнее",
                "свежий",
                "свежую",
                "недавний",
                "недавнюю",
            ],
            Tag::Time(TimeFilter::Latest),
        );
        m.add_all(
            &["неделю", "недели", "неделя", "неделе"],
            Tag::Time(TimeFilter::LastDays(7)),
        );
        m.add_all(&["месяц", "месяца"], Tag::Time(TimeFilter::LastDays(30)));
        m.add_all(&["сутки", "день"], Tag::Time(TimeFilter::LastDays(1)));
        m.add_all(
            &["большой", "большую", "тяжёлый", "тяжёлую"],
            Tag::Sort(Sort::Largest),
        );
        m.add_all(
            &["маленький", "маленькую", "лёгкий"],
            Tag::Sort(Sort::Smallest),
        );
        m.add_all(
            &[
                "скачанный",
                "скачанную",
                "скачанное",
                "скачанные",
                "скачал",
                "скачала",
                "скачали",
                "загруженный",
                "загрузки",
            ],
            Tag::Folder(KnownFolder::Downloads),
        );
        m.add_all(
            &["рабочий стол", "десктоп"],
            Tag::Folder(KnownFolder::Desktop),
        );
        Self {
            main: m,
            folders: crate::known::names_lexicon(),
        }
    }

    /// Разбирает фразу: «последний скачанный pdf», «отчёт за март», «вчерашний документ».
    pub fn parse(&mut self, text: &str) -> Parsed {
        let mut lower = text.to_lowercase();
        // «отчёт.docx в загрузках»: расширение это часть имени, а не ещё одно его слово.
        let ext = lower
            .split_whitespace()
            .find_map(super::find::split_ext)
            .map(|(_, ext)| ext.to_owned());
        if let Some(ext) = &ext {
            lower = lower.replacen(&format!(".{ext}"), "", 1);
        }
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let mut q = FileQuery::default();
        let mut folder = None;
        let mut rest: Vec<&str> = Vec::new();
        let mut said: Vec<&str> = Vec::new();
        let mut month: Option<(u8, &str)> = None;
        let mut i = 0;
        while i < words.len() {
            let w = words[i];
            // «в загрузках», «из документов»: после предлога слово - папка, а не класс файла.
            if (matches!(w, "в" | "из" | "на" | "с" | "со") || is_folder_word(w))
                && let Some(found) = self.folder_at(&words, i + 1)
            {
                folder = Some(found.0);
                i += 1 + found.1;
                continue;
            }
            // «На прошлой неделе»: два слова разом, словарь путал их с «неделе» (оба совпадают точно).
            if matches!(w, "прошлой" | "прошлую" | "прошлая")
                && words
                    .get(i + 1)
                    .is_some_and(|n| matches!(*n, "неделе" | "неделю" | "неделя" | "недели"))
            {
                q.time = TimeFilter::LastWeek;
                said.extend(&words[i..i + 2]);
                i += 2;
                continue;
            }
            // «за последние три дня», «за 2 недели»: окно в сутках.
            if let Some((days, used)) = last_days(&words, i) {
                q.time = TimeFilter::LastDays(days);
                said.extend(&words[i..i + used]);
                i += used;
                continue;
            }
            if let Some((tag, used)) = self.tag_at(&words, i) {
                if !matches!(tag, Tag::Folder(_)) {
                    said.extend(&words[i..i + used]);
                }
                match tag {
                    // Месяц сам по себе - время изменения; рядом с именем он часть имени
                    // («отчёт за март» - файл «Отчёт март»), это решается после разбора.
                    Tag::Time(TimeFilter::Month(m)) => month = Some((m, w)),
                    Tag::Kind(k) => q.kind = Some(k),
                    Tag::Paper => (q.kind, q.any_paper) = (Some(Kind::Doc), true),
                    Tag::Time(t) => q.time = t,
                    Tag::Sort(s) => q.sort = s,
                    Tag::Folder(f) => folder = Some(f),
                }
                i += used;
                continue;
            }
            rest.push(w);
            said.push(w);
            i += 1;
        }
        // «Последняя скачанная папка»: без этого слова последним бывает только файл.
        if q.time == TimeFilter::Latest && rest.iter().any(|w| is_folder_word(w)) {
            q.kind = q.kind.or(Some(Kind::Folder));
        }
        rest.retain(|w| !is_stop(w));
        said.retain(|w| !is_stop(w));
        if let Some((m, word)) = month {
            if rest.is_empty() {
                q.time = TimeFilter::Month(m);
            } else {
                rest.push(word);
            }
        }
        if q.time == TimeFilter::Latest && folder == Some(KnownFolder::Downloads) {
            q.sort = Sort::Came;
        }
        (q.name, q.said) = (rest.join(" "), said.join(" "));
        if folder.is_some() {
            let marked = words.len() > 1 && (is_file_word(words[0]) || is_folder_word(words[0]));
            q.whole = words[usize::from(marked)..].join(" ");
        }
        for name in [&mut q.name, &mut q.said, &mut q.whole] {
            if let Some(ext) = ext.as_ref().filter(|_| !name.is_empty()) {
                *name = format!("{name}.{ext}");
            }
        }
        Parsed { query: q, folder }
    }

    fn folder_at(&mut self, words: &[&str], i: usize) -> Option<(KnownFolder, usize)> {
        for used in [2, 1] {
            let Some(slice) = words.get(i..i + used) else {
                continue;
            };
            if let Some(m) = self.folders.best(slice)
                && m.start == 0
                && m.words_used == used
            {
                return Some((m.value, used));
            }
        }
        None
    }

    fn tag_at(&mut self, words: &[&str], i: usize) -> Option<(Tag, usize)> {
        if let Some(slice) = words.get(i..i + 2)
            && let Some(m) = self.main.best(slice)
            && m.start == 0
            && m.words_used == 2
        {
            return Some((m.value, 2));
        }
        let m = self.main.best(words.get(i..=i)?)?;
        (m.start == 0).then_some((m.value, 1))
    }
}
