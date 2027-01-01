//! Десять фраз первого запуска: хозяин читает их вслух, а Альфред меряет, сколько понял.
//! Записи лежат только на этом ПК, никуда не отправляются и на дообучение не идут.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Что прочитать вслух: обычные просьбы, ничего личного.
pub const FIRST_PHRASES: [&str; 10] = [
    "Альфред, открой калькулятор",
    "Найди в интернете погоду на завтра",
    "Сверни все окна",
    "Поставь таймер на десять минут",
    "Открой Ютуб",
    "Сделай звук потише",
    "Закрой эту вкладку",
    "Объясни простыми словами, что такое проценты",
    "Открой загрузки и покажи последний файл",
    "Напомни вечером полить цветы",
];

/// Сколько запусков подряд предлагать, если хозяин молчит.
const MAX_OFFERS: u8 = 2;

/// Чем кончилось чтение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Прочитано всё; сколько фраз понято.
    Done(usize),
    /// Хозяин сказал «пропустить».
    Skipped,
    /// Хозяин молчал или звук не шёл: предложить в другой запуск.
    Later,
}

/// Папка записей и отметка, что фразы уже читали.
#[derive(Debug, Clone)]
pub struct FirstPhrases {
    dir: PathBuf,
    mark: PathBuf,
}

impl FirstPhrases {
    /// `hearing` это папка слуха.
    #[must_use]
    pub fn new(hearing: &Path) -> Self {
        Self {
            dir: hearing.join("first-phrases"),
            mark: hearing.join("first-phrases.txt"),
        }
    }

    /// Папка записей.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Пора ли предложить чтение.
    #[must_use]
    pub fn is_due(&self) -> bool {
        match fs::read_to_string(&self.mark) {
            Ok(text) => offers(&text).is_some_and(|n| n < MAX_OFFERS),
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        }
    }

    /// Начать с чистого листа: остатки оборванного чтения не смешиваются с новым.
    pub fn begin(&self) -> io::Result<()> {
        self.erase()?;
        fs::create_dir_all(&self.dir)
    }

    /// Записать фразу номер `n` (с нуля): звук и строку с тем, что услышано.
    pub fn save(&self, n: usize, pcm: &[i16], heard: &str, understood: bool) -> io::Result<()> {
        let mut wav = fs::File::create(self.dir.join(format!("{:02}.wav", n + 1)))?;
        crate::write_wav(&mut wav, pcm)?;
        let mut list = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("heard.tsv"))?;
        let asked = FIRST_PHRASES.get(n).copied().unwrap_or_default();
        let heard = heard.split_whitespace().collect::<Vec<_>>().join(" ");
        let verdict = if understood {
            "понял"
        } else {
            "не понял"
        };
        writeln!(list, "{}\t{verdict}\t{asked}\t{heard}", n + 1)
    }

    /// Записать итог: больше не предлагать или предложить ещё раз.
    pub fn finish(&self, outcome: Outcome) -> io::Result<()> {
        let text = match outcome {
            Outcome::Done(n) => format!("понял {n} из {}\n", FIRST_PHRASES.len()),
            Outcome::Skipped => "пропущено\n".to_owned(),
            Outcome::Later => {
                let before = fs::read_to_string(&self.mark).ok();
                let n = before.as_deref().and_then(offers).unwrap_or(0);
                format!("{LATER}{}\n", n.saturating_add(1))
            }
        };
        if let Some(parent) = self.mark.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&self.mark, text)
    }

    /// Сколько записей лежит.
    #[must_use]
    pub fn count(&self) -> usize {
        fs::read_dir(&self.dir).map_or(0, |files| {
            files
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|e| e == "wav"))
                .count()
        })
    }

    /// Стереть записи и услышанный текст. Отметка остаётся: снова сам Альфред не попросит.
    pub fn erase(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

const LATER: &str = "позже ";

/// Сколько раз уже предлагали; `None`: вопрос закрыт.
fn offers(mark: &str) -> Option<u8> {
    mark.trim_end().strip_prefix(LATER)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::tmp;

    #[test]
    fn records_stay_until_erased_and_the_offer_is_not_repeated_forever() {
        let home = tmp("first");
        let f = FirstPhrases::new(&home);
        assert!(f.is_due());
        f.finish(Outcome::Later).unwrap();
        assert!(f.is_due());
        f.finish(Outcome::Later).unwrap();
        assert!(!f.is_due());

        f.begin().unwrap();
        f.save(0, &[7; 1600], "альфред\tоткрой\nкалькулятор", true)
            .unwrap();
        let list = fs::read_to_string(f.dir().join("heard.tsv")).unwrap();
        assert_eq!(
            list,
            "1\tпонял\tАльфред, открой калькулятор\tальфред открой калькулятор\n"
        );
        f.finish(Outcome::Done(9)).unwrap();
        assert_eq!((f.count(), f.is_due()), (1, false));
        f.erase().unwrap();
        f.erase().unwrap();
        assert_eq!((f.count(), f.is_due()), (0, false));
        fs::remove_dir_all(&home).unwrap();
    }
}
