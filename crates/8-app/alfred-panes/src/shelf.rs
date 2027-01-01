//! Записи хозяина: его папки «Нашиды», «Коран», «Лекции» и файлы, которые он добавил сам.
//!
//! Файлы остаются там, где лежат: полка помнит только, где они, и ничего не копирует и не стирает.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Что умеет играть Windows.
pub(crate) const KNOWN: [&str; 13] = [
    "mp3", "m4a", "m4b", "aac", "wav", "flac", "ogg", "opus", "wma", "mp4", "m4v", "webm", "mka",
];
/// Глубже этого папки не читаются: чья-то ссылка на саму себя не должна крутить нас вечно.
const DEEP: usize = 6;
/// Больше записей в список не берём.
const MOST: usize = 20_000;

/// Раздел полки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    /// Нашиды.
    Nasheeds,
    /// Коран.
    Quran,
    /// Лекции.
    Lectures,
    /// Файлы, которые хозяин добавил сам.
    Mine,
}

impl Section {
    /// Все разделы по порядку.
    pub const ALL: [Self; 4] = [Self::Nasheeds, Self::Quran, Self::Lectures, Self::Mine];

    /// Как называется раздел; так же называется и его папка.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nasheeds => "Нашиды",
            Self::Quran => "Коран",
            Self::Lectures => "Лекции",
            Self::Mine => "Мои файлы",
        }
    }

    /// Раздел по слову: «нашиды», «Коран», «мои файлы».
    pub fn named(word: &str) -> Option<Self> {
        let word = plain(word);
        Self::ALL
            .into_iter()
            .find(|section| alike(&plain(section.name()), &word))
    }
}

/// Запись. Копия дешёвая: сам текст один на всех.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Где лежит файл.
    pub path: Arc<Path>,
    /// Из какого раздела.
    pub section: Section,
    /// Название.
    pub title: Arc<str>,
    /// Кто читает или говорит; пусто, если неизвестно.
    pub author: Arc<str>,
    /// Сколько длится; ноль, пока не измерено.
    pub secs: f32,
    /// В избранном.
    pub star: bool,
}

/// Что рассказал о себе сам файл.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    /// Название.
    pub title: String,
    /// Кто читает.
    pub author: String,
    /// Длина в секундах.
    pub secs: f32,
}

/// Какие записи показать.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    /// Все.
    #[default]
    All,
    /// Один раздел.
    #[serde(untagged)]
    Only(Section),
    /// Избранное.
    #[serde(untagged)]
    Starred(Starred),
}

/// Слово «избранное» в записи о показанном.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Starred {
    /// Избранное.
    Starred,
}

impl Shown {
    /// Всё, что можно показать, по порядку закладок.
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Only(Section::Nasheeds),
        Self::Only(Section::Quran),
        Self::Only(Section::Lectures),
        Self::Only(Section::Mine),
        Self::Starred(Starred::Starred),
    ];

    /// Название закладки.
    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "Все",
            Self::Only(section) => section.name(),
            Self::Starred(_) => "Избранное",
        }
    }

    /// Закладка по слову.
    pub fn named(word: &str) -> Option<Self> {
        let asked = plain(word);
        Self::ALL
            .into_iter()
            .find(|shown| alike(&plain(shown.name()), &asked))
    }

    fn has(self, track: &Track) -> bool {
        match self {
            Self::All => true,
            Self::Only(section) => track.section == section,
            Self::Starred(_) => track.star,
        }
    }
}

/// Полка.
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    /// Папка, в которой лежат разделы.
    home: PathBuf,
    tracks: Vec<Track>,
    /// Добавленные хозяином файлы, новые сверху.
    mine: Vec<PathBuf>,
    stars: Vec<PathBuf>,
}

impl Shelf {
    /// Прочитать папки разделов внутри `home` и добавленные файлы.
    pub fn open(home: &Path, mine: Vec<PathBuf>, stars: Vec<PathBuf>) -> Self {
        let mut shelf = Self {
            home: home.to_owned(),
            tracks: Vec::new(),
            mine,
            stars,
        };
        shelf.refresh();
        shelf
    }

    /// Прочитать папки заново: туда могли положить новое.
    pub fn refresh(&mut self) {
        let was = std::mem::take(&mut self.tracks);
        for section in Section::ALL {
            let mut files = Vec::new();
            if section == Section::Mine {
                files.clone_from(&self.mine);
            } else {
                gather(&self.home.join(section.name()), DEEP, &mut files);
                files.sort_by(|a, b| in_order(&a.to_string_lossy(), &b.to_string_lossy()));
            }
            for path in files {
                // Уже знакомая запись остаётся с названием и длиной, которые рассказал её файл.
                let known = was.iter().find(|t| *t.path == *path).cloned();
                let track = known.unwrap_or_else(|| Track::of(&path, section));
                self.tracks.push(Track {
                    star: self.stars.contains(&path),
                    ..track
                });
            }
        }
    }

    /// Папка раздела.
    pub fn folder(&self, section: Section) -> Option<PathBuf> {
        (section != Section::Mine).then(|| self.home.join(section.name()))
    }

    /// Завести папки разделов: пустой плеер называет их хозяину, и они должны быть на месте.
    pub fn lay_out(&self) {
        for folder in Section::ALL.into_iter().filter_map(|s| self.folder(s)) {
            if let Err(why) = std::fs::create_dir_all(&folder) {
                eprintln!("Плеер: папка {} не завелась: {why}", folder.display());
            }
        }
    }

    /// Записи закладки, в которых есть эти слова.
    pub fn list(&self, shown: Shown, words: &str) -> Vec<Track> {
        let words: Vec<String> = plain(words).split_whitespace().map(str::to_owned).collect();
        self.tracks
            .iter()
            .filter(|track| shown.has(track) && words.iter().all(|word| track.has(word)))
            .cloned()
            .collect()
    }

    /// Лучшая запись по словам хозяина: в ней больше всего названного. Окончания не мешают.
    pub fn best(&self, shown: Shown, words: &str) -> Option<Track> {
        let words = plain(words);
        let mut words: Vec<&str> = words.split_whitespace().collect();
        // Предлоги есть в любом названии и ничего не выбирают.
        if words.iter().any(|word| word.chars().count() > 2) {
            words.retain(|word| word.chars().count() > 2);
        }
        let score = |track: &Track| words.iter().filter(|word| track.has(word)).count();
        self.tracks
            .iter()
            .filter(|track| shown.has(track))
            .map(|track| (score(track), track))
            .filter(|(score, _)| *score > 0 && *score * 2 >= words.len())
            // Из равных ближе та, в названии которой меньше лишнего.
            .max_by_key(|(score, track)| (*score, usize::MAX - track.title.chars().count()))
            .map(|(_, track)| track.clone())
    }

    /// Запись с этим файлом.
    pub fn get(&self, path: &Path) -> Option<&Track> {
        self.tracks.iter().find(|track| *track.path == *path)
    }

    /// Есть ли на полке хоть что-нибудь.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Добавить файлы хозяина, папки вместе со всем внутри. Отвечает, какие оказались записями.
    pub fn add(&mut self, files: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for file in files {
            if file.is_dir() {
                let from = found.len();
                gather(&file, DEEP, &mut found);
                if let Some(new) = found.get_mut(from..) {
                    new.sort_by(|a, b| in_order(&a.to_string_lossy(), &b.to_string_lossy()));
                }
            } else if is_sound(&file) {
                found.push(file);
            }
        }
        // То, что уже лежит в своём разделе, второй раз в «Мои файлы» не попадает.
        let new: Vec<PathBuf> = found
            .iter()
            .filter(|path| self.get(path).is_none())
            .cloned()
            .collect();
        self.mine.splice(0..0, new);
        self.mine.truncate(MOST);
        self.refresh();
        found
    }

    /// Убрать файл из «Моих файлов». Сам файл остаётся на диске.
    pub fn forget(&mut self, path: &Path) {
        self.mine.retain(|own| own != path);
        self.refresh();
    }

    /// Добавить в избранное или убрать оттуда; отвечает, там ли она теперь.
    pub fn star(&mut self, path: &Path) -> bool {
        let on = !self.stars.iter().any(|s| s == path);
        if on {
            self.stars.push(path.to_owned());
        } else {
            self.stars.retain(|s| s != path);
        }
        if let Some(track) = self.tracks.iter_mut().find(|t| *t.path == *path) {
            track.star = on;
        }
        on
    }

    /// Файл рассказал о себе.
    pub fn learn(&mut self, path: &Path, tags: &Tags) {
        if let Some(track) = self.tracks.iter_mut().find(|t| *t.path == *path) {
            track.learn(tags);
        }
    }

    /// Добавленные файлы, чтобы их запомнить.
    pub fn mine(&self) -> &[PathBuf] {
        &self.mine
    }

    /// Избранное, чтобы его запомнить.
    pub fn stars(&self) -> &[PathBuf] {
        &self.stars
    }
}

impl Track {
    /// Запись по имени файла.
    pub fn of(path: &Path, section: Section) -> Self {
        let name = path
            .file_stem()
            .map(|name| name.to_string_lossy().replace('_', " "));
        let name = name.unwrap_or_default();
        let name = without_mark(name.trim());
        let (author, title) = match name.split_once(" - ") {
            Some((author, title)) if !author.trim().is_empty() && !title.trim().is_empty() => {
                (author.trim(), title.trim())
            }
            _ => ("", name),
        };
        Self {
            path: Arc::from(path),
            section,
            title: Arc::from(title),
            author: Arc::from(author),
            secs: 0.0,
            star: false,
        }
    }

    /// Файл рассказал о себе.
    pub fn learn(&mut self, tags: &Tags) {
        if let Some(title) = legible(&tags.title) {
            self.title = Arc::from(title);
        }
        if let Some(author) = legible(&tags.author) {
            self.author = Arc::from(author);
        }
        if tags.secs > 0.0 {
            self.secs = tags.secs;
        }
    }

    /// Есть ли в записи это слово: в названии, у автора или в имени файла.
    fn has(&self, word: &str) -> bool {
        let name = self.path.file_name().map(|name| name.to_string_lossy());
        [&*self.title, &*self.author, &*name.unwrap_or_default()]
            .into_iter()
            .any(|text| {
                plain(text)
                    .split_whitespace()
                    .any(|known| alike(known, word))
            })
    }
}

/// Играется ли этот файл, судя по окончанию.
pub fn is_sound(path: &Path) -> bool {
    path.extension().is_some_and(|end| {
        let end = end.to_string_lossy().to_lowercase();
        KNOWN.contains(&end.as_str())
    })
}

fn gather(folder: &Path, deep: usize, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if into.len() >= MOST {
            return;
        }
        let path = entry.path();
        // Ссылка на папку может вести по кругу, поэтому идём только в настоящие.
        let real_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if real_folder {
            if deep > 0 {
                gather(&path, deep - 1, into);
            }
        } else if is_sound(&path) {
            into.push(path);
        }
    }
}

/// Подпись файла так, как её писали. Старые русские подписи помечены латинскими, и нерусская Windows
/// читает «Сура» как «Ñóðà». `None`: пусто или от букв остались знаки вопроса, имя файла скажет больше.
fn legible(text: &str) -> Option<String> {
    let text = text.trim();
    if text.contains('\u{FFFD}') || !text.contains(char::is_alphanumeric) {
        return None;
    }
    let is_ours = |c: char| matches!(c, 'À'..='ÿ' | '¨' | '¸');
    // Ни в одном живом языке нет слова из трёх таких букв подряд без единой простой.
    let is_russian = text
        .split(|c: char| !is_ours(c) && !c.is_alphabetic())
        .any(|word| word.chars().count() > 2 && word.chars().all(is_ours));
    if !is_russian {
        return Some(text.to_owned());
    }
    let back = |c: char| match c {
        'À'..='ÿ' => char::from_u32(u32::from('А') + u32::from(c) - u32::from('À')).unwrap_or(c),
        '¨' => 'Ё',
        '¸' => 'ё',
        '¹' => '№',
        c => c,
    };
    Some(text.chars().map(back).collect())
}

/// Имя без хвоста, который ставят программы для скачивания: «Название [dQw4w9WgXcQ]».
fn without_mark(name: &str) -> &str {
    let Some((left, mark)) = name
        .strip_suffix(']')
        .and_then(|rest| rest.rsplit_once('['))
    else {
        return name;
    };
    let is_mark = mark.len() == 11
        && mark
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if is_mark && !left.trim().is_empty() {
        left.trim()
    } else {
        name
    }
}

/// Слова без знаков и больших букв, «ё» как «е»: так их произносят и пишут.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'ё' => 'е',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Одно ли это слово: начало совпало, а окончание может быть любым («нашид», «нашиды», «нашидов»).
fn alike(known: &str, asked: &str) -> bool {
    if known.contains(asked) {
        return true;
    }
    let long = asked.chars().count();
    let root = match long {
        0..=3 => return false,
        4..=5 => long - 1,
        6 => long - 2,
        _ => long - 3,
    };
    let root = asked
        .char_indices()
        .nth(root)
        .map_or(asked, |(at, _)| &asked[..at]);
    known.starts_with(root)
}

/// По порядку для человека: «2» раньше «10», большие буквы ничего не значат.
fn in_order(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let same = number(&mut a).cmp(&number(&mut b));
                if same.is_ne() {
                    return same;
                }
            }
            (Some(x), Some(y)) => {
                let same = x.to_lowercase().cmp(y.to_lowercase());
                if same.is_ne() {
                    return same;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn number(from: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u64 {
    let mut made: u64 = 0;
    while let Some(digit) = from.peek().and_then(|c| c.to_digit(10)) {
        made = made.saturating_mul(10).saturating_add(u64::from(digit));
        from.next();
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(name: &str, files: &[&str]) -> (PathBuf, Shelf) {
        let home = std::env::temp_dir().join(format!("alfred-shelf-{}-{name}", std::process::id()));
        for file in files {
            let path = home.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        let shelf = Shelf::open(&home, Vec::new(), Vec::new());
        (home, shelf)
    }

    fn titles(tracks: &[Track]) -> Vec<String> {
        tracks.iter().map(|t| t.title.to_string()).collect()
    }

    #[test]
    fn records_are_found_by_the_words_a_person_says() {
        let (home, shelf) = shelf(
            "find",
            &[
                "Нашиды/10. Рассвет.mp3",
                "Нашиды/2. Тёплый ветер.mp3",
                "Нашиды/обложка.jpg",
                "Лекции/Умар - О терпении [dQw4w9WgXcQ].m4a",
                "Коран/Сура 36.flac",
            ],
        );
        let nasheeds = shelf.list(Shown::Only(Section::Nasheeds), "");
        assert_eq!(titles(&nasheeds), ["2. Тёплый ветер", "10. Рассвет"]);
        let best = |words| shelf.best(Shown::All, words).map(|t| t.title.to_string());
        assert_eq!(best("о терпение").as_deref(), Some("О терпении"));
        assert_eq!(best("теплого ветра").as_deref(), Some("2. Тёплый ветер"));
        assert_eq!(best("умара").as_deref(), Some("О терпении"));
        assert_eq!(best("погода завтра"), None);
        assert_eq!(Section::named("нашидов"), Some(Section::Nasheeds));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn old_russian_words_in_a_file_are_read_as_they_were_written() {
        for (heard, title) in [
            ("Ñóðà Àëü-Êàõô", "Сура Аль-Кахф"),
            ("Quran, ÷òåíèå ¹18", "Quran, чтение №18"),
            ("Сура «Йа Син»", "Сура «Йа Син»"),
            ("Für Elise, été à Zürich", "Für Elise, été à Zürich"),
            ("  Lecture 3 ", "Lecture 3"),
            ("???? ??? - ????", "имя файла"),
            ("\u{FFFD}\u{FFFD}\u{FFFD} 3", "имя файла"),
            ("", "имя файла"),
        ] {
            let mut track = Track::of(Path::new("имя файла.mp3"), Section::Mine);
            track.learn(&Tags {
                title: heard.to_owned(),
                ..Tags::default()
            });
            assert_eq!(&*track.title, title, "{heard}");
        }
    }

    #[test]
    fn own_files_stay_where_they_are_and_leave_only_the_list() {
        let (home, mut shelf) = shelf(
            "own",
            &["Нашиды/Утро.mp3", "другое/вечер.ogg", "другое/a.txt"],
        );
        let added = shelf.add(vec![home.join("другое"), home.join("Нашиды/Утро.mp3")]);
        assert_eq!(added.len(), 2);
        // Нашид уже лежит в своём разделе и второй раз не появился.
        let mine = shelf.list(Shown::Only(Section::Mine), "");
        assert_eq!(titles(&mine), ["вечер"]);
        assert!(shelf.star(&mine[0].path));
        assert_eq!(shelf.list(Shown::ALL[5], "").len(), 1);
        shelf.forget(&mine[0].path);
        assert_eq!(shelf.list(Shown::Only(Section::Mine), "").len(), 0);
        assert!(mine[0].path.exists());
        std::fs::remove_dir_all(home).unwrap();
    }
}
