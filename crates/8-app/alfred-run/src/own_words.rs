//! Слова, в которых мозг уже узнал умение самого Альфреда: во второй раз «ты тараторишь» исполняет
//! код, без секунды ожидания мозга.
//!
//! Слов хозяина на диске нет: строка файла это отпечаток фразы и имя умения. Сомнительное не
//! запоминается: спросить мозг дешевле, чем сделать не то.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use alfred_plan::OwnSkill;

use crate::shelf::{name, words};

/// Столько фраз помним, первыми уходят давние.
const KEEP: usize = 200;
/// Больший файл не наш.
const SIZE: u64 = 64 * 1024;

/// С этими словами смысл фразы держится на том, что было до неё: «верни как было», «ещё немного».
/// С «и», «потом» в ней бывает вторая просьба: её мозг мог пропустить, и пропуск стал бы навсегда.
const BOUND: &str = "это эта эту этот эти этого его ее их верни верните вернись обратно назад было \
    еще опять снова тоже также наоборот нет дальше другой другое то та ту те и потом затем";
/// Начала слов о дне, который завтра будет другим.
const DAYS: &str = "понедельник вторник сред четверг пятниц суббот воскресен";
/// Слова, в которых нет самой просьбы: из одних таких понятно только в разговоре.
const HOLLOW: &str = "я ты мне меня тебя тебе не ну а и да так уже надо нужно можно можешь давай \
    хватит хорошо ладно стоп убери убирай спрячь покажи сделай включи выключи";

/// Отпечаток фразы. `None`: в другой раз эти же слова могут значить другое.
pub(crate) fn key(text: &str) -> Option<String> {
    let listed = |list: &str, word: &str| list.split_whitespace().any(|l| l == word);
    let mut words = words(text);
    words.retain(|w| w != "альфред" && w != "alfred");
    let bound = words.iter().any(|w| {
        listed(BOUND, w)
            || w.chars().any(|c| c.is_ascii_digit())
            || DAYS.split_whitespace().any(|day| w.starts_with(day))
    });
    let says = words.iter().any(|w| !listed(HOLLOW, w));
    (says && !bound).then(|| name(&words.join(" ")))
}

/// Узнанные слова в файле `path`.
pub(crate) struct OwnWords {
    path: PathBuf,
    /// Отпечаток и умение, давние впереди.
    known: Vec<(String, &'static str)>,
    /// Фраза этого хода, пока мозг или код её исполняет.
    pub(crate) asked: Option<String>,
    /// Фраза, умение которой исполнено только что: к ней относится «нет, не так».
    pub(crate) last: Option<String>,
}

impl OwnWords {
    /// Файл мог пропасть или испортиться: читается то, что понятно.
    pub(crate) fn open(path: PathBuf) -> Self {
        let small = fs::metadata(&path).is_ok_and(|m| m.len() <= SIZE);
        let text = small.then(|| fs::read_to_string(&path).ok()).flatten();
        let read = |line: &str| {
            let (key, skill) = line.split_once(' ')?;
            let (skill, _) = OwnSkill::lasting().find(|(s, _)| *s == skill)?;
            Some((key.to_owned(), skill))
        };
        Self {
            known: text
                .iter()
                .flat_map(|t| t.lines())
                .filter_map(read)
                .collect(),
            path,
            asked: None,
            last: None,
        }
    }

    /// Готовая фраза умения, которое мозг узнал в этих словах раньше.
    pub(crate) fn find(&self, key: &str) -> Option<&'static str> {
        let (_, skill) = self.known.iter().find(|(k, _)| k == key)?;
        (OwnSkill::lasting().find(|(s, _)| s == skill)).map(|(_, phrase)| phrase)
    }

    /// Запомнить умение, исполненное фразой `phrase`. То, что зависит от экрана, не запоминается.
    pub(crate) fn keep(&mut self, key: String, phrase: &str) {
        let Some((skill, _)) = OwnSkill::lasting().find(|(_, p)| *p == phrase) else {
            return;
        };
        self.known.retain(|(k, _)| *k != key);
        self.known.push((key, skill));
        let extra = self.known.len().saturating_sub(KEEP);
        self.known.drain(..extra);
        self.save();
    }

    /// Слова значили другое.
    pub(crate) fn forget(&mut self, key: &str) {
        let before = self.known.len();
        self.known.retain(|(k, _)| k != key);
        if self.known.len() < before {
            self.save();
        }
    }

    /// Диск мог отказать: до конца работы слова помнятся и без него.
    fn save(&self) {
        let mut text = String::new();
        for (key, skill) in &self.known {
            text.extend([key.as_str(), " ", skill, "\n"]);
        }
        let part = self.path.with_extension("tmp");
        // Целиком и переименованием: обрывка под настоящим именем не бывает.
        let written = fs::File::create(&part)
            .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&part, &self.path));
        if written.is_err() {
            let _ = fs::remove_file(&part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KEEP, OwnWords, key};

    #[test]
    fn only_words_that_mean_the_same_tomorrow_have_a_key() {
        let same = key("ты тараторишь");
        assert!(same.is_some());
        assert_eq!(key("Альфред, ты тараторишь, пожалуйста!"), same);
        for text in [
            "верни как было",
            "ещё немного",
            "убери это",
            "убери",
            "что я делал в среду",
            "что было 23 декабря",
            "нет, ты тараторишь",
            "говори потише и открой ютуб",
        ] {
            assert_eq!(key(text), None, "{text}");
        }
    }

    #[test]
    fn only_lasting_skills_are_kept_and_the_oldest_words_leave() {
        let path = std::env::temp_dir().join(format!("alfred-own-words-{}", std::process::id()));
        let mut words = OwnWords::open(path.clone());
        for once in [
            "войди",
            "достань код из почты",
            "продолжи",
            "войди на гитхаб",
        ] {
            words.keep("вход".to_owned(), once);
            assert_eq!(words.find("вход"), None, "{once}");
        }
        for n in 0..=KEEP {
            words.keep(n.to_string(), "говори медленнее");
        }
        let words = OwnWords::open(path.clone());
        assert_eq!(words.find("0"), None);
        assert_eq!(words.find("1"), Some("говори медленнее"));
        let _ = std::fs::remove_file(path);
    }
}
