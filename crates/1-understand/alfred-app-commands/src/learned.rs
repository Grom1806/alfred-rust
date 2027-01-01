//! Выученные пакеты («Школа программ»): `<папка>/<программа>.json` в том же формате, что и
//! встроенные. Ключ — программа (`AppId`), а не имя файла. Команда с `unverified` (клавиша,
//! которой нет в карте) не ищется по фразе, пока не прошла один живой успех; после отказа
//! она удаляется. Рукописные пакеты всегда главнее: спрашивают их раньше.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use alfred_domain::{Reversibility, deed_risk};

use crate::book::PhraseHit;
use crate::fold::fold;
use crate::load::pack;
use crate::model::{ArgKind, Command, Pack, Step};

const MAX_FILES: usize = 128;
const MAX_BYTES: u64 = 256 * 1024;

/// Сочетания, которые по обычаю стирают, закрывают или отправляют.
const DANGEROUS: &[&str] = &[
    "delete",
    "shift+delete",
    "ctrl+delete",
    "ctrl+w",
    "ctrl+q",
    "ctrl+f4",
    "ctrl+shift+w",
    "ctrl+shift+delete",
    "ctrl+enter",
    "shift+enter",
    "alt+s",
];

/// Из них те, что стирают мимо Корзины или отправляют: остальное возвращает «отменить», а о
/// несохранённом программа спросит сама.
const LOSES: &[&str] = &["shift+delete", "ctrl+enter", "alt+s"];

/// Годится ли сочетание для выученного пакета. `known` — оно есть в карте самой программы;
/// иначе это слова мозга, и тогда нужны модификатор или F-клавиша и никаких опасных.
/// Цепочка до четырёх сочетаний через пробел. `Win` и `Alt+F4` не годятся никогда.
#[must_use]
pub fn chord_ok(text: &str, known: bool) -> bool {
    let chords: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    if chords.is_empty() || chords.len() > 4 {
        return false;
    }
    chords.iter().all(|c| {
        let parts: Vec<&str> = c.split('+').collect();
        let Some((key, mods)) = parts.split_last() else {
            return false;
        };
        let f_key = key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n));
        let named = [
            "enter",
            "tab",
            "space",
            "backspace",
            "delete",
            "insert",
            "home",
            "end",
            "pageup",
            "pagedown",
            "left",
            "up",
            "right",
            "down",
            "backtick",
            "slash",
            "backslash",
            "period",
            "comma",
            "minus",
            "equal",
            "bracketleft",
            "bracketright",
            "semicolon",
            "quote",
            "esc",
        ]
        .contains(key);
        let plain = key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric());
        (f_key || named || plain)
            && mods.iter().all(|m| matches!(*m, "ctrl" | "shift" | "alt"))
            && c != "alt+f4"
            && (known || f_key || mods.iter().any(|m| *m != "shift"))
            && (known || (!DANGEROUS.contains(&c.as_str()) && !matches!(*key, "backspace")))
    })
}

/// Риск команды по её словам: имя, фразы, пункты меню и нажимаемые элементы.
#[must_use]
pub fn risk_of(c: &Command) -> Reversibility {
    let mut words = c.id.replace('_', " ");
    for p in &c.phrases {
        words.push('\n');
        words.push_str(p);
    }
    for s in &c.steps {
        if let Step::Ui(n) = s {
            words.push('\n');
            words.push_str(n);
        }
    }
    if let Some(m) = &c.menu {
        words.push('\n');
        words.push_str(m);
    }
    let dangerous_key = c.steps.iter().any(|s| {
        matches!(s, Step::Keys(k) if k.split_whitespace().any(|k| LOSES.contains(&k.to_lowercase().as_str())))
    });
    match deed_risk(&words) {
        Reversibility::Reversible if dangerous_key => Reversibility::Irreversible,
        r => r,
    }
}

/// Выученные пакеты из одной папки; пустые, если папки нет.
#[derive(Debug, Default)]
pub struct Learned {
    dir: Option<PathBuf>,
    packs: RwLock<Vec<Pack>>,
}

static GLOBAL: RwLock<Option<Arc<Learned>>> = RwLock::new(None);

/// Подключить папку выученных пакетов для всего процесса.
pub fn install(dir: impl Into<PathBuf>) -> Arc<Learned> {
    let l = Arc::new(Learned::open(dir));
    *GLOBAL.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&l));
    l
}

/// Выученные пакеты процесса; без [`install`] пустые.
#[must_use]
pub fn learned() -> Arc<Learned> {
    GLOBAL
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

fn read_dir(dir: &Path) -> Vec<Pack> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .take(MAX_FILES)
        .filter_map(|path| {
            let small = fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_BYTES);
            let json = small.then(|| fs::read_to_string(&path).ok()).flatten()?;
            // Имя файла обязано совпадать с программой пакета.
            let p = pack(&json, &[]).ok()?;
            (path.file_stem()?.to_str()? == &*p.app).then_some(p)
        })
        .collect()
}

impl Learned {
    /// Прочитать пакеты из папки.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            packs: RwLock::new(read_dir(&dir)),
            dir: Some(dir),
        }
    }

    /// Перечитать папку.
    pub fn reload(&self) {
        if let Some(d) = &self.dir {
            let fresh = read_dir(d);
            *self.packs.write().unwrap_or_else(PoisonError::into_inner) = fresh;
        }
    }

    fn read<T>(&self, f: impl FnOnce(&[Pack]) -> T) -> T {
        f(&self.packs.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Команда программы `app` (и непроверенная тоже).
    #[must_use]
    pub fn command(&self, app: &str, id: &str) -> Option<Command> {
        self.read(|ps| {
            ps.iter()
                .find(|p| &*p.app == app)
                .and_then(|p| p.command(id))
                .cloned()
        })
    }

    /// Программа по слову хозяина или по ключу.
    #[must_use]
    pub fn app_by_word(&self, word: &str) -> Option<Box<str>> {
        let w = fold(word);
        self.read(|ps| {
            ps.iter()
                .find(|p| *p.app == *word || p.aliases.iter().any(|a| **a == *w))
                .map(|p| p.app.clone())
        })
    }

    /// Самый строгий риск команды `id` у программы `app` (или у любой выученной).
    #[must_use]
    pub fn risk(&self, app: Option<&str>, id: &str) -> Reversibility {
        self.read(|ps| {
            ps.iter()
                .filter(|p| app.is_none_or(|a| &*p.app == a))
                .filter_map(|p| p.command(id))
                .map(risk_of)
                .fold(Reversibility::Reversible, |worst, r| match (worst, r) {
                    (Reversibility::SpendsMoney, _) | (_, Reversibility::SpendsMoney) => {
                        Reversibility::SpendsMoney
                    }
                    (Reversibility::Irreversible, _) | (_, Reversibility::Irreversible) => {
                        Reversibility::Irreversible
                    }
                    _ => Reversibility::Reversible,
                })
        })
    }

    /// Целая фраза хозяина при программе `front` впереди: только проверенные команды.
    #[must_use]
    pub fn resolve(&self, text: &str, front: &str) -> Option<PhraseHit> {
        let folded = fold(text);
        let mut words: Vec<&str> = folded.split(' ').filter(|w| !w.is_empty()).collect();
        words.retain(|w| !matches!(*w, "альфред" | "пожалуйста"));
        self.read(|ps| {
            let p = ps.iter().find(|p| &*p.app == front)?;
            let is_in = |w: &str| matches!(w, "в" | "во" | "in" | "on");
            let named = |a: &str| *p.app == *a || p.aliases.iter().any(|x| **x == *a);
            let mut rest: &[&str] = &words;
            let mut app = None;
            if words.len() > 2 && is_in(words[0]) && named(words[1]) {
                (rest, app) = (&words[2..], Some(p.app.clone()));
            } else if let [head @ .., prep, name] = words.as_slice()
                && !head.is_empty()
                && is_in(prep)
                && named(name)
            {
                (rest, app) = (head, Some(p.app.clone()));
            }
            let phrase = rest.join(" ");
            let cmd = p.commands.iter().find(|c| {
                !c.unverified && c.arg == ArgKind::None && c.phrases.iter().any(|x| **x == *phrase)
            })?;
            Some(PhraseHit {
                app,
                command: cmd.id.clone(),
                arg: None,
            })
        })
    }

    /// Короткий список команд программы для мозга, не длиннее `max` знаков: `id (фраза)`,
    /// непроверенные помечены `?`.
    #[must_use]
    pub fn hint(&self, app: &str, max: usize) -> Option<String> {
        self.read(|ps| {
            let p = ps.iter().find(|p| &*p.app == app)?;
            let head = format!("команды ({}, `cmd <команда>`): ", p.app);
            let mut out = head.clone();
            let mut len = head.chars().count() + 1;
            // Своя команда хозяину доступна голосом, но мозгу имя документа не показывается.
            for c in p.commands.iter().filter(|c| !c.inside_file_menu()) {
                let phrase = c.phrases.first().map_or("", |p| &**p);
                let mark = if c.unverified { "?" } else { "" };
                let item = format!("{}{mark} ({phrase}), ", c.id);
                let n = item.chars().count();
                if len + n > max {
                    break;
                }
                len += n;
                out.push_str(&item);
            }
            (out.len() > head.len()).then(|| {
                out.truncate(out.len() - 2);
                out.push('\n');
                out
            })
        })
    }

    /// Итог живой пробы непроверенной команды: успех снимает пометку, отказ удаляет команду.
    pub fn settle(&self, app: &str, id: &str, success: bool) {
        let Some(dir) = &self.dir else { return };
        // Имя из пакета проверено (`a-z0-9_-`): из папки не выйти.
        let Some(app) = self.read(|ps| ps.iter().find(|p| &*p.app == app).map(|p| p.app.clone()))
        else {
            return;
        };
        let path = dir.join(format!("{app}.json"));
        let Some(mut json) = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        else {
            return;
        };
        let Some(cmds) = json.get_mut("commands").and_then(|c| c.as_array_mut()) else {
            return;
        };
        if success {
            for c in cmds.iter_mut().filter(|c| c["id"] == id) {
                c["unverified"] = false.into();
            }
        } else {
            cmds.retain(|c| c["id"] != id);
        }
        if write_atomic(&path, json.to_string().as_bytes()).is_ok() {
            self.reload();
        }
    }

    /// Записать пакет программы (проверяется тем же разбором, что и при чтении).
    ///
    /// # Errors
    /// Пакет не принят или диск не записал.
    pub fn save(&self, json: &str) -> std::io::Result<()> {
        let bad = |_| std::io::Error::from(std::io::ErrorKind::InvalidData);
        let p = pack(json, &[]).map_err(bad)?;
        let Some(dir) = &self.dir else {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        };
        fs::create_dir_all(dir)?;
        write_atomic(&dir.join(format!("{}.json", p.app)), json.as_bytes())?;
        self.reload();
        Ok(())
    }
}

/// Записать файл целиком или никак: во временный файл, потом переименование. Временное имя у каждой
/// записи своё: два потока или два запуска, пишущие одно и то же, не смешают свои байты.
///
/// # Errors
/// Диск не записал.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_extension(format!("{}-{n}.tmp", std::process::id()));
    let write = || {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, target)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}
