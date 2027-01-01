//! Знакомство с программой по её файлу: команды и клавиши известны раньше первого нажатия.
//!
//! Делается один раз на версию, когда программа впервые оказалась впереди. Ничего не запускается:
//! читается только файл программы (`alfred-resources`), а если в нём команд нет — файлы установки
//! рядом (меню Electron, `.ui`, таблицы клавиш в справке, переводы меню `.ini`), а имена объектов
//! программы из её библиотеки типов приносит вызывающий. Подписи в них чужие, поэтому они годятся
//! лишь для поиска того, что назвал хозяин или мозг, а необратимые команды сюда не берутся: их
//! нажимает только кнопка со всеми её проверками.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use alfred_desktop::normalize;
use alfred_domain::{AppId, Reversibility, command_risk};
use serde::{Deserialize, Serialize};

use crate::MapStore;
use crate::school::teachable;

/// Команд одной программы, не больше.
const MAX_COMMANDS: usize = 2000;
/// Подпись длиннее этого не команда.
const MAX_LABEL: usize = 80;
/// Имён объектов, не больше.
const MAX_OBJECTS: usize = 12_000;
/// Файл знакомства больше этого не наш.
const MAX_BYTES: u64 = 1024 * 1024;

/// Команда, известная из файла программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCommand {
    /// Путь в меню: «Файл > Создать».
    pub path: Box<str>,
    /// Её клавиша: `ctrl+n`.
    pub chord: Box<str>,
}

/// Откуда умеем читать: растёт, когда появляется новый источник, и пустое знакомство повторяется.
const SOURCES: u8 = 4;

/// Что известно о программе из её файла.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCommands {
    /// Версия программы, у которой это прочитано.
    pub version: Box<str>,
    /// Команды с клавишами. Пусто: программа держит меню не в файле.
    pub commands: Vec<FileCommand>,
    /// Подписи меню без клавиш (из переводов).
    #[serde(default)]
    pub labels: Vec<Box<str>>,
    /// Методы и константы объектов программы: словарь, а не кнопки.
    #[serde(default)]
    pub objects: Vec<Box<str>>,
    /// Сколько источников было, когда читали.
    #[serde(default)]
    sources: u8,
}

impl FileCommands {
    /// Команды из прочитанных ресурсов. Пункт с двумя разными клавишами и клавиша с двумя разными
    /// пунктами не берутся: таблицы принадлежат разным окнам, и угадывать нельзя. Клавиша
    /// считается занятой и тогда, когда вторая её команда опасна или не имеет подписи.
    fn from_raw(version: &str, raw: &alfred_resources::Raw) -> Self {
        let mut owners: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
        for a in &raw.accels {
            owners.entry(a.chord.as_str()).or_default().insert(a.id);
        }
        let mut by_label: BTreeMap<String, Option<FileCommand>> = BTreeMap::new();
        for c in alfred_resources::join(raw) {
            let label = last(&c.path);
            let [chord] = c.chords.as_slice() else {
                continue;
            };
            if label.is_empty()
                || c.path.chars().count() > MAX_LABEL
                || c.path.chars().any(char::is_control)
                || command_risk(&c.path) != Reversibility::Reversible
                || owners.get(chord.as_str()).is_none_or(|ids| ids.len() > 1)
            {
                continue;
            }
            let new = FileCommand {
                path: c.path.as_str().into(),
                chord: chord.as_str().into(),
            };
            by_label
                .entry(normalize(label))
                .and_modify(|old| {
                    if old.as_ref().is_some_and(|o| o.chord != new.chord) {
                        *old = None;
                    }
                })
                .or_insert(Some(new));
        }
        let mut found: Vec<FileCommand> = by_label.into_values().flatten().collect();
        let mut labels: BTreeMap<Box<str>, usize> = BTreeMap::new();
        for c in &found {
            *labels.entry(c.chord.clone()).or_default() += 1;
        }
        found.retain(|c| labels.get(&c.chord) == Some(&1));
        found.truncate(MAX_COMMANDS);
        Self {
            version: version.into(),
            commands: found,
            labels: Vec::new(),
            objects: Vec::new(),
            sources: SOURCES,
        }
    }

    /// В файлах программы ничего нет: знать её можно только по окну.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.labels.is_empty() && self.objects.is_empty()
    }

    /// Клавиша команды `label`: только точное имя.
    #[must_use]
    pub fn chord(&self, label: &str) -> Option<&str> {
        let want = normalize(last(label));
        self.commands
            .iter()
            .find(|c| normalize(last(&c.path)) == want)
            .map(|c| &*c.chord)
    }

    /// Имена команд, у которых есть слово из просьбы `wish`: подсказка мозгу, не длиннее `max`.
    #[must_use]
    pub fn hint(&self, wish: &str, max: usize) -> String {
        let wish = normalize(wish);
        // Общее начало слова: «архив» находит «Архивировать», «архивы».
        let stems: Vec<String> = wish
            .split_whitespace()
            .filter(|w| w.chars().count() >= 4)
            .map(|w| w.chars().take(5).collect())
            .collect();
        let mut out = String::new();
        let known = self.commands.iter().map(|c| &*c.path);
        for path in known.chain(self.labels.iter().map(|l| &**l)) {
            let label = normalize(path);
            let fits = label
                .split_whitespace()
                .any(|w| stems.iter().any(|s| w.starts_with(s.as_str())));
            if fits && out.chars().count() + path.chars().count() + 2 <= max {
                if !out.is_empty() {
                    out.push_str("; ");
                }
                out.push_str(last(path));
            }
        }
        out
    }
}

/// Имена из чужих файлов: короткие, без управляющих знаков и без необратимого.
fn safe(names: Vec<String>, max: usize) -> Vec<Box<str>> {
    names
        .into_iter()
        .filter(|n| {
            n.chars().count() <= MAX_LABEL
                && !n.chars().any(char::is_control)
                && command_risk(n) == Reversibility::Reversible
        })
        .take(max)
        .map(String::into_boxed_str)
        .collect()
}

fn last(path: &str) -> &str {
    path.rsplit(" > ").next().unwrap_or(path).trim()
}

impl MapStore {
    fn commands_file(&self, app: &AppId) -> PathBuf {
        self.dir().join(format!("{app}.keys"))
    }

    /// Что известно из файла программы; `None`: ещё не знакомились или запись не читается.
    #[must_use]
    pub fn file_commands(&self, app: &AppId) -> Option<FileCommands> {
        let path = self.commands_file(app);
        if fs::metadata(&path).ok()?.len() > MAX_BYTES {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Познакомиться с программой по файлу `exe`, если этой версии ещё не знаем. Пустой итог тоже
    /// записывается: второй раз большой файл не читается. `objects` читает библиотеку типов и
    /// зовётся только при самом знакомстве. Возвращает число команд и подписей меню (ноль: в файлах
    /// этого нет, нужен обход окна), `None`: читать было незачем или нельзя.
    ///
    /// # Errors
    /// Итог не записался.
    pub fn meet(
        &self,
        app: &AppId,
        version: &str,
        exe: &Path,
        objects: impl FnOnce() -> Vec<String>,
    ) -> io::Result<Option<usize>> {
        if !teachable(app)
            || version.is_empty()
            || self
                .file_commands(app)
                .is_some_and(|k| *k.version == *version && k.sources >= SOURCES)
        {
            return Ok(None);
        }
        let raw = alfred_resources::read(exe).unwrap_or_default();
        let mut known = FileCommands::from_raw(version, &raw);
        if known.commands.is_empty() {
            known = FileCommands::from_raw(version, &alfred_resources::read_install(exe));
        }
        known.labels = safe(alfred_resources::read_labels(exe), MAX_COMMANDS);
        known.objects = safe(objects(), MAX_OBJECTS);
        let json = serde_json::to_vec(&known)?;
        fs::create_dir_all(self.dir())?;
        alfred_app_commands::write_atomic(&self.commands_file(app), &json)?;
        Ok(Some(known.commands.len() + known.labels.len()))
    }
}

#[cfg(test)]
mod tests {
    use alfred_resources::{Accel, Leaf, Raw};

    use super::*;

    #[test]
    fn only_unambiguous_reversible_commands_are_known_from_the_file() {
        let leaf = |id, path: &str| Leaf {
            path: path.into(),
            id,
            shown: None,
        };
        let key = |id, chord: &str| Accel {
            id,
            chord: chord.into(),
        };
        let raw = Raw {
            menus: vec![
                leaf(1, "Команды > Проверить архивы"),
                leaf(2, "Файл > Удалить файлы"),
                leaf(3, "Вид > Крупнее"),
                leaf(4, "Правка > Крупнее"),
                leaf(5, "Файл > Без клавиши"),
                leaf(6, "Вид > Обновить"),
                leaf(7, "Вид > Панель"),
            ],
            accels: vec![
                key(1, "alt+t"),
                key(2, "delete"),
                key(3, "ctrl+1"),
                key(4, "ctrl+2"),
                // Та же клавиша в другом окне: удаление и команда без подписи.
                key(6, "delete"),
                key(7, "f9"),
                key(99, "f9"),
            ],
        };
        let known = FileCommands::from_raw("7", &raw);
        assert_eq!(known.chord("Проверить архивы"), Some("alt+t"));
        for no in [
            "Удалить файлы",
            "Крупнее",
            "Без клавиши",
            "Проверить",
            "Обновить",
            "Панель",
        ] {
            assert_eq!(known.chord(no), None, "{no}");
        }
        assert_eq!(known.hint("проверь архив целиком", 100), "Проверить архивы");
        assert_eq!(known.hint("открой блокнот", 100), "");
    }
}
