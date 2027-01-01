//! Книга запомненных страниц: один файл, пишется целиком или никак.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::address::keepable;
use crate::words::{key, secret};

const FILE: &str = "pages.json";
/// Больше страниц не держим: уходит та, что записана раньше всех.
const KEEP: usize = 300;
/// Столько раз страница хозяина может не найтись по своему адресу. Найденная мозгом уходит сразу.
const MISSES: u8 = 2;

/// Откуда взялся адрес.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Хозяин показал сам.
    Owner,
    /// Мозг дошёл по открытому сайту.
    Found,
}

/// Одна запомненная страница.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Слова хозяина.
    pub name: String,
    /// Адрес, прошедший [`keepable`].
    pub url: String,
    /// Откуда.
    pub from: Source,
    /// Сколько раз подряд по адресу оказалось другое.
    #[serde(default)]
    pub missed: u8,
}

/// В отладочную печать, а с ней и в журнал, ни слова, ни адрес не попадают.
impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("from", &self.from)
            .field("missed", &self.missed)
            .finish_non_exhaustive()
    }
}

/// Книга страниц. Без папки живёт в памяти.
#[derive(Debug, Default)]
pub struct PageBook {
    path: Option<PathBuf>,
    pages: Vec<Page>,
}

impl PageBook {
    /// Только в памяти.
    #[must_use]
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Книга в папке.
    ///
    /// # Errors
    /// Папка не создалась или файл не прочитался.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(FILE);
        let pages = read(&path)?;
        Ok(Self {
            path: Some(path),
            pages,
        })
    }

    /// Все страницы, новые последними.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// Страница с этим названием. Похожее не угадывается.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Page> {
        let wanted = key(name);
        self.pages.iter().find(|p| key(&p.name) == wanted)
    }

    /// Запомнить. `true`: под этим названием была другая страница, теперь эта.
    ///
    /// # Errors
    /// Адрес не проходит [`keepable`], в названии пароль или файл не записался: ничего не изменилось.
    pub fn keep(&mut self, name: &str, url: &str, from: Source) -> io::Result<bool> {
        let url = keepable(url).ok_or(io::ErrorKind::InvalidInput)?;
        if secret(name) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let wanted = key(name);
        let mut replaced = false;
        self.change(|pages| {
            pages.retain(|p| {
                let same = key(&p.name) == wanted;
                replaced |= same && p.url != url;
                !same
            });
            if pages.len() >= KEEP {
                pages.remove(0);
            }
            pages.push(Page {
                name: name.to_owned(),
                url,
                from,
                missed: 0,
            });
        })?;
        Ok(replaced)
    }

    /// Забыть одну. `false`: такой не было.
    ///
    /// # Errors
    /// Файл не записался: страница осталась.
    pub fn forget(&mut self, name: &str) -> io::Result<bool> {
        let wanted = key(name);
        let mut gone = false;
        self.change(|pages| {
            pages.retain(|p| {
                let hit = key(&p.name) == wanted;
                gone |= hit;
                !hit
            });
        })?;
        Ok(gone)
    }

    /// Забыть все; сколько их было.
    ///
    /// # Errors
    /// Файл не записался: страницы остались.
    pub fn forget_all(&mut self) -> io::Result<usize> {
        let mut count = 0;
        self.change(|pages| count = std::mem::take(pages).len())?;
        Ok(count)
    }

    /// Чем кончилось открытие: `there` значит, что страница на месте. `true`: пора было забыть.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn opened(&mut self, name: &str, there: bool) -> io::Result<bool> {
        let wanted = key(name);
        if there && self.find(name).is_none_or(|p| p.missed == 0) {
            return Ok(false);
        }
        let mut gone = false;
        self.change(|pages| {
            pages.retain_mut(|p| {
                if key(&p.name) != wanted {
                    return true;
                }
                p.missed = if there { 0 } else { p.missed.saturating_add(1) };
                gone = p.missed >= MISSES || (!there && p.from == Source::Found);
                !gone
            });
        })?;
        Ok(gone)
    }

    /// Изменить свежую копию файла: рядом может писать другой процесс.
    fn change(&mut self, edit: impl FnOnce(&mut Vec<Page>)) -> io::Result<()> {
        let Some(path) = &self.path else {
            edit(&mut self.pages);
            return Ok(());
        };
        let mut open = OpenOptions::new();
        let lock = open.create(true).truncate(false).write(true);
        let lock = lock.open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut pages = read(path)?;
        edit(&mut pages);
        let draft = path.with_extension("tmp");
        let mut file = File::create(&draft)?;
        file.write_all(&serde_json::to_vec_pretty(&pages)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&draft, path)?;
        self.pages = pages;
        Ok(())
    }
}

/// Файл могли изменить снаружи: адрес, который запомнить нельзя, из него и не читается.
fn read(path: &Path) -> io::Result<Vec<Page>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut pages: Vec<Page> = serde_json::from_slice(&bytes)?;
    pages.retain(|p| keepable(&p.url).as_deref() == Some(p.url.as_str()));
    Ok(pages)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{PageBook, Source};

    #[test]
    fn a_page_survives_a_restart_is_forgotten_after_misses_and_a_spoiled_file_opens_nothing() {
        let dir = std::env::temp_dir().join(format!("alfred-pages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut book = PageBook::open(&dir).unwrap();
        book.keep("дроби", "https://school.example/drobi", Source::Owner)
            .unwrap();
        assert!(
            book.keep("ключ", "https://school.example/r/Ab3x", Source::Owner)
                .is_err()
        );
        let mut again = PageBook::open(&dir).unwrap();
        assert_eq!(again.pages().len(), 1);
        assert!(!format!("{again:?}").contains("drobi"));
        assert!(!again.opened("дроби", false).unwrap());
        assert!(!again.opened("дроби", true).unwrap());
        assert!(!again.opened("дроби", false).unwrap());
        assert!(again.opened("дроби", false).unwrap());
        assert_eq!(again.pages(), []);
        std::fs::write(
            dir.join("pages.json"),
            r#"[{"name":"дроби","url":"file:///C:/x.exe","from":"owner"}]"#,
        )
        .unwrap();
        assert!(PageBook::open(&dir).unwrap().find("дроби").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
