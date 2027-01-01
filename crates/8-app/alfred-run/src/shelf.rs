//! Полка рассказов: удачный рассказ лежит на диске, и тот же вопрос играет его без мозга.
//!
//! Слов вопроса на диске нет: имя файла это хеш ключа, внутри строки рассказа как есть. Всё
//! сомнительное на полку не идёт и с неё не берётся: спросить мозг дешевле, чем сыграть не то.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use alfred_turn::{ShowLine, ShowReader};

/// Столько рассказов держит полка.
const KEEP: usize = 40;
/// Дольше рассказ не живёт: мир меняется.
const AGE: Duration = Duration::from_hours(30 * 24);
/// Больший файл не рассказ.
const SIZE: u64 = 64 * 1024;
/// Меньше фраз это не рассказ, а короткий ответ или отговорка.
const PHRASES: usize = 4;
/// Столько после рассказа «ещё раз» говорят о нём, даже если картина ушла.
const AGAIN_FOR: Duration = Duration::from_mins(2);

/// Просьбы сыграть только что рассказанное.
const AGAIN: [&str; 7] = [
    "еще раз",
    "повтори",
    "покажи еще раз",
    "повтори рассказ",
    "расскажи еще раз",
    "покажи рассказ еще раз",
    "повтори еще раз",
];

/// Слова, с которых фраза начинается и которые на ответ не влияют. Только в начале: «витамин а» и
/// «Альфред Нобель» из середины выпадать не должны.
const LEAD: [&str; 7] = ["а", "и", "ну", "слушай", "эй", "альфред", "alfred"];
/// Просьбы рассказать тоже пустые: «объясни мне, почему» и «почему» это один вопрос.
const ASK: [&str; 4] = ["скажи", "расскажи", "объясни", "поясни"];
/// Просят рассказать не так, как в прошлый раз: с полки не берём, новый рассказ заменит старый.
const ANEW: [&str; 4] = ["заново", "иначе", "подробнее", "поподробнее"];

/// Ответ на эти слова зависит от времени, от хозяина или от прошлого разговора, поэтому такой
/// вопрос не кладётся и не ищется. Экран и компьютер уже отсеяла [`alfred_turn::may_explain`].
/// Слова целиком: хозяин и собеседник, отсылки к сказанному раньше, цены.
const BOUND: &str = "я мне меня мной мною мы нас нам нами ты тебя тебе тобой вы вас вам вами он она \
    оно они его ее их им ему ей ею нее него них ним ней нем ними мой моя мое мои моего моей моему \
    моим моими моих мою моем себя себе свой своя свое свои своего своей своих так там тогда туда \
    сюда оттуда отсюда тоже еще дальше цена цены цене цену ценой цен ценам год году года щас сча";
/// И начала слов: сегодняшнее, свежее, чужие деньги и «наше».
const BOUND_STARTS: &str = "сейчас сегодн вчера позавчера завтр послезавтр последн новост новейш \
    погод курс стои врем теперь недавн нынешн нынче текущ свеж актуальн скоро ближайш прошл наш \
    ваш твой твоя твое твои";

/// Слова, в которых нет предмета вопроса.
const HOLLOW: &str = "почему зачем отчего откуда как что кто чем не же ли бы вообще такое такой \
    такая такие расскажи объясни научи сравни нарисуй значит работает устроен устроена происходит \
    бывает";

/// Вопрос, для которого годится полка.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Question {
    key: String,
    /// Просят заново: старый рассказ не играть.
    pub(crate) anew: bool,
}

/// Слова в одном виде: нижний регистр, «ё» как «е», без знаков.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && *w != "пожалуйста")
        .map(str::to_owned)
        .collect()
}

/// Знак, без которого это другой вопрос: «C++», «-5», «1.5».
fn loses(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    chars.iter().enumerate().any(|(at, &c)| match c {
        '.' | ',' => at > 0 && digit(at - 1) && digit(at + 1),
        '-' => digit(at + 1) && (at == 0 || chars[at - 1].is_whitespace()),
        c => !(c.is_alphanumeric() || c.is_whitespace() || "!?:;\"'«»—–…()".contains(c)),
    })
}

/// Фраза начата как продолжение разговора.
pub(crate) fn follows_up(text: &str) -> bool {
    (words(text).first()).is_some_and(|w| ["а", "и", "но"].contains(&w.as_str()))
}

/// Ключ вопроса. `None`: ответ на него один раз годится только сейчас.
/// `drawn`: картина на экране, и «а …» тогда говорят о ней.
pub(crate) fn question(text: &str, drawn: bool) -> Option<Question> {
    if !alfred_turn::may_explain(text, false)
        || alfred_memory::is_sensitive(text)
        || loses(text)
        || drawn && follows_up(text)
    {
        return None;
    }
    let mut words = words(text);
    let said = words.len();
    words.retain(|w| !ANEW.contains(&w.as_str()));
    while let Some(at) = (words.windows(2)).position(|p| p[0] == "по" && p[1] == "другому")
    {
        words.drain(at..at + 2);
    }
    let anew = words.len() < said;
    let mut from = 0;
    while let Some(word) = words.get(from).map(String::as_str) {
        if ASK.contains(&word) {
            from += 1;
            from += usize::from(words.get(from).is_some_and(|w| w == "мне" || w == "нам"));
        } else if LEAD.contains(&word) {
            from += 1;
        } else {
            break;
        }
    }
    let words = &words[from..];
    let listed = |list: &str, word: &str| list.split_whitespace().any(|l| l == word);
    let bound = words
        .iter()
        .any(|w| listed(BOUND, w) || BOUND_STARTS.split_whitespace().any(|s| w.starts_with(s)));
    // «Почему не тонет» без предмета понятно только из разговора.
    let named = words.iter().any(|w| w.starts_with("так") || w == "про");
    let things = words.iter().filter(|w| !listed(HOLLOW, w)).count();
    let enough = words.len() >= 2 && things >= if named { 1 } else { 2 };
    (enough && !bound).then(|| Question {
        key: words.join(" "),
        anew,
    })
}

/// FNV-1a на 128 бит: отпечаток должен быть тем же и после обновления программы.
pub(crate) fn name(key: &str) -> String {
    let hash = key
        .bytes()
        .fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128, |h, b| {
            (h ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        });
    format!("{hash:032x}")
}

/// Рассказ, который можно сыграть.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tale {
    /// Слова хозяина: по ним сторож решает, что можно показать.
    pub(crate) asked: Box<str>,
    /// Строки `say …` и строки картины.
    pub(crate) lines: Vec<Box<str>>,
    /// В нём нет чужого, и его слова можно отдать мозгу с руками.
    pub(crate) own: bool,
}

/// Фразы и картина, которых хватает на рассказ.
fn whole(lines: &[Box<str>]) -> bool {
    let says = lines.iter().filter(|l| l.starts_with("say ")).count();
    says >= PHRASES && lines.len() > says
}

fn now_secs() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_secs())
}

/// Строки файла. `None`: нечитаемый, слишком большой или старый.
fn read(path: &Path) -> Option<Vec<Box<str>>> {
    if fs::metadata(path).ok()?.len() > SIZE {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let at: u64 = lines.next()?.strip_prefix("at ")?.parse().ok()?;
    if now_secs().saturating_sub(at) > AGE.as_secs() {
        return None;
    }
    let lines: Vec<Box<str>> = lines.map(Into::into).collect();
    // Обрывок без конца строки или чужой файл рассказом не считается.
    (text.ends_with('\n') && whole(&lines)).then_some(lines)
}

/// Полка в папке `dir` и последний рассказ в памяти.
pub(crate) struct Shelf {
    dir: PathBuf,
    last: Option<(Tale, Instant)>,
    /// После него хозяин ничего другого не говорил.
    fresh: bool,
}

impl Shelf {
    pub(crate) const fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            last: None,
            fresh: false,
        }
    }

    /// Рассказ на этот вопрос. Негодный файл по дороге удаляется.
    pub(crate) fn find(&self, asked: &str, question: &Question) -> Option<Tale> {
        if question.anew {
            return None;
        }
        let path = self.dir.join(name(&question.key));
        if !path.exists() {
            return None;
        }
        let lines = read(&path);
        // Сторож паролей мог стать строже: рассказ, в котором не осталось слов, не играется.
        let mut reader = ShowReader::new(asked);
        let speaks = lines.as_ref().is_some_and(|lines| {
            (lines.iter()).any(|l| matches!(reader.line(l), Some(ShowLine::Say(_))))
        });
        if !speaks {
            let _ = fs::remove_file(&path);
            return None;
        }
        lines.map(|lines| Tale {
            asked: asked.into(),
            lines,
            own: true,
        })
    }

    /// Рассказ сыгран с полки: он уходит последним.
    pub(crate) fn touch(&self, question: &Question) {
        let path = self.dir.join(name(&question.key));
        if let Ok(file) = fs::File::options().write(true).open(path) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    /// Положить рассказ. Диск мог отказать: без полки всё работает как раньше.
    pub(crate) fn put(&self, question: &Question, lines: &[Box<str>]) {
        if !whole(lines) {
            return;
        }
        let mut text = format!("at {}\n", now_secs());
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        if text.len() as u64 > SIZE || fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let path = self.dir.join(name(&question.key));
        let part = path.with_extension("tmp");
        // Целиком и переименованием: обрывка под настоящим именем не бывает.
        let written = fs::File::create(&part)
            .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&part, &path));
        if written.is_err() {
            let _ = fs::remove_file(&part);
        }
        self.prune();
    }

    /// Убрать негодное и лишнее: первыми уходят давно не игранные.
    fn prune(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut kept = Vec::new();
        for path in entries.flatten().map(|e| e.path()) {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            // Чужое в папке не трогаем.
            if stem.len() != 32 || !stem.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            if path.extension().is_some() || read(&path).is_none() {
                let _ = fs::remove_file(&path);
            } else if let Ok(shown) = fs::metadata(&path).and_then(|m| m.modified()) {
                kept.push((shown, path));
            }
        }
        kept.sort();
        let extra = kept.len().saturating_sub(KEEP);
        for (_, path) in &kept[..extra] {
            let _ = fs::remove_file(path);
        }
    }

    /// Запомнить только что сыгранное.
    pub(crate) fn remember(&mut self, tale: Tale, now: Instant) {
        self.last = Some((tale, now));
        self.fresh = true;
    }

    /// Рассказ, который просит сыграть `text`, если он о нём.
    pub(crate) fn asked_again(&self, text: &str, drawn: bool, now: Instant) -> Option<&Tale> {
        let mut words = words(text);
        let lead = words
            .iter()
            .take_while(|w| LEAD.contains(&w.as_str()))
            .count();
        words.drain(..lead);
        let asks = AGAIN.contains(&words.join(" ").as_str());
        let (tale, at) = self.last.as_ref()?;
        (asks && self.fresh && (drawn || now.duration_since(*at) < AGAIN_FOR)).then_some(tale)
    }

    /// То же, когда фраза договорена: любая другая уводит разговор от рассказа.
    pub(crate) fn again(&mut self, text: &str, drawn: bool, now: Instant) -> Option<Tale> {
        let tale = self.asked_again(text, drawn, now).cloned();
        self.fresh = tale.is_some();
        tale
    }
}

#[cfg(test)]
mod tests {
    use super::{KEEP, Shelf, question};

    fn key(text: &str) -> Option<String> {
        question(text, false).map(|q| q.key)
    }

    #[test]
    fn one_question_said_differently_has_one_key() {
        let plain = key("почему небо голубое");
        assert!(plain.is_some());
        for same in [
            "Альфред, а почему небо голубое?",
            "ну объясни мне, пожалуйста, почему небо голубое",
            "объясни заново почему небо голубое",
        ] {
            assert_eq!(key(same), plain, "{same}");
        }
        assert_ne!(key("почему голубое небо"), plain);
        assert_ne!(key("что такое витамин а"), key("что такое витамин д"));
    }

    #[test]
    fn what_depends_on_the_hour_the_owner_or_the_talk_is_never_shelved() {
        for text in [
            "почему сегодня такая погода",
            "расскажи последние новости космоса",
            "объясни почему растёт курс доллара",
            "объясни почему я плохо сплю",
            "почему у нас холодные батареи",
            "объясни как работает мой телефон",
            "объясни что это значит",
            "а почему он голубой",
            "почему не тонет",
            "расскажи подробнее",
            "что такое C++",
            "открой ютуб",
        ] {
            assert_eq!(key(text), None, "{text}");
        }
        assert!(question("а почему лёд не тонет", true).is_none());
    }

    #[test]
    fn the_shelf_keeps_the_latest_and_drops_what_is_broken() {
        let dir = std::env::temp_dir().join(format!("alfred-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shelf = Shelf::new(dir.clone());
        let lines: Vec<Box<str>> = ["say а.", "draw fox", "say б.", "say в.", "say г."]
            .map(Into::into)
            .into();
        let ask = |n: usize| question(&format!("почему горит звезда {n}"), false).unwrap();
        for n in 0..KEEP + 3 {
            shelf.put(&ask(n), &lines);
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP);
        let last = ask(KEEP + 2);
        assert!(shelf.find("почему", &last).is_some());
        // Старый рассказ и обрывок пропадают при первом же чтении.
        let file = dir.join(super::name(&last.key));
        for broken in ["at 5\nsay а.\ndraw fox\nsay б.\nsay в.\nsay г.\n", "at "] {
            std::fs::write(&file, broken).unwrap();
            assert!(shelf.find("почему", &last).is_none());
            assert!(!file.exists());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
