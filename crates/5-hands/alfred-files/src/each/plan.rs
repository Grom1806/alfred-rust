//! Все новые имена и порядок шагов до первого переноса.
//!
//! Одинаковые и занятые имена получают «(2)». Когда новое имя одного файла это прежнее имя другого,
//! первым идёт тот, кто его освобождает; круг (`a` в `b`, `b` в `a`) разрывается временным именем.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::EachJob;
use super::pattern::{Facts, Pattern, When};
use super::pick::{Item, natural};
use crate::error::FilesError;
use crate::pathutil::{check_name, fs_path};

const BAD_NAME: FilesError =
    FilesError::Rule("по этому образцу выходит недопустимое имя, ничего не тронул");
const LONG: FilesError =
    FilesError::Rule("по этому образцу имена выходят слишком длинными, ничего не тронул");
const ALIKE: FilesError =
    FilesError::Rule("по этому образцу все файлы получили бы одно имя, добавьте {name} или {n}");
const COUNTED: FilesError =
    FilesError::Rule("в образце папки номер {n} не нужен: каждый файл лёг бы в свою папку");
/// Глубже этого папки по образцу не вкладываются.
const MAX_DEPTH: usize = 4;
/// Длиннее путь многие программы Windows не открывают.
const MAX_PATH: usize = 259;
const MAX_NAME: usize = 255;
/// Имена устройств: файл с таким именем Windows не создаст или не откроет.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Один перенос. Копия кладётся так же, но прежний файл остаётся.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) from: PathBuf,
    pub(super) to: PathBuf,
    /// Временное имя: сделанным не считается.
    pub(super) hop: bool,
}

/// Что предстоит.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    /// Папки, которых ещё нет, внешние раньше вложенных.
    pub(super) dirs: Vec<PathBuf>,
    pub(super) steps: Vec<Step>,
    pub(super) ready: usize,
    pub(super) undated: usize,
    pub(super) twins: usize,
}

/// Одно и то же место на Windows: регистр не различается.
fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Имя, которое Windows примет.
fn windows_name(name: &str) -> Result<(), FilesError> {
    check_name(name).map_err(|_| BAD_NAME)?;
    let first = name.split('.').next().unwrap_or(name).trim();
    let low = first.to_lowercase();
    let port = |s: &str| {
        let digit = low.strip_prefix(s);
        digit.is_some_and(|d| matches!(d.as_bytes(), [b'0'..=b'9']))
    };
    // «.jpg» без имени это пустой образец, а не имя.
    if first.is_empty() || DEVICES.contains(&low.as_str()) || port("com") || port("lpt") {
        return Err(BAD_NAME);
    }
    if name.encode_utf16().count() > MAX_NAME {
        return Err(LONG);
    }
    Ok(())
}

/// Папки, которые уже есть, и занятые в них имена: диск смотрится один раз.
#[derive(Default)]
struct Shelves(HashMap<String, HashSet<String>>);

impl Shelves {
    fn busy(&mut self, dir: &Path) -> &mut HashSet<String> {
        self.0.entry(key(dir)).or_insert_with(|| {
            let files = fs::read_dir(fs_path(dir)).into_iter().flatten().flatten();
            let name = |e: fs::DirEntry| e.file_name().to_string_lossy().to_lowercase();
            files.map(name).collect()
        })
    }
}

/// Куда лечь файлу: папка и имя без «(2)».
struct Aim<'a> {
    item: &'a Item,
    dir: PathBuf,
    stem: String,
}

fn full(stem: &str, ext: Option<&str>) -> String {
    ext.map_or_else(|| stem.to_owned(), |ext| format!("{stem}.{ext}"))
}

impl Plan {
    /// Составить план для файлов папки. `base`: откуда считаются папки образца.
    pub(super) fn new(
        items: &[Item],
        job: EachJob,
        pattern: &Pattern,
        base: &Path,
    ) -> Result<Self, FilesError> {
        let rename = job == EachJob::Rename;
        if rename && !pattern.varies() && items.len() > 1 {
            return Err(ALIKE);
        }
        let (folders, name) = match job {
            EachJob::Rename => (None, Some(pattern.clone())),
            // Перенос на месте это не новое имя (для имён есть `rename`), а своя папка каждому.
            EachJob::Move if items.iter().all(|i| i.path.parent() == Some(base)) => {
                match pattern.parted() {
                    (None, _) => (Some(pattern.clone()), None),
                    parts => parts,
                }
            }
            EachJob::Move | EachJob::Copy => pattern.parted(),
        };
        if folders.as_ref().is_some_and(Pattern::counts) {
            return Err(COUNTED);
        }
        let beside = job == EachJob::Copy && name.is_some();
        let named = name.is_some();
        let mut plan = Self::default();
        let aims = plan.aims(items, (folders, name), pattern.date(), base)?;
        plan.dirs = new_dirs(base, &aims);
        let mut shelves = Shelves::default();
        let mut going = Vec::new();
        for aim in aims {
            let ext = aim.item.ext.as_deref();
            let to = aim.dir.join(full(&aim.stem, ext));
            // Копия под тем же именем встаёт рядом с «(2)».
            if to == aim.item.path && !beside {
                plan.ready += 1;
            } else {
                going.push(aim);
            }
        }
        // Уезжающие освобождают свои имена, остальные держат.
        if job != EachJob::Copy {
            for aim in &going {
                let name = aim.item.path.file_name().unwrap_or_default();
                let dir = aim.item.path.parent().unwrap_or(base);
                shelves
                    .busy(dir)
                    .remove(&name.to_string_lossy().to_lowercase());
            }
        }
        let mut moves = Vec::with_capacity(going.len());
        for aim in &going {
            let busy = shelves.busy(&aim.dir);
            let ext = aim.item.ext.as_deref();
            let mut name = full(&aim.stem, ext);
            for n in 2.. {
                if busy.insert(name.to_lowercase()) {
                    break;
                }
                plan.twins += usize::from(n == 2);
                name = full(&format!("{} ({n})", aim.stem), ext);
            }
            if named {
                windows_name(&name)?;
            }
            let to = aim.dir.join(name);
            if to.as_os_str().to_string_lossy().encode_utf16().count() > MAX_PATH {
                return Err(LONG);
            }
            // «(2)» могло вернуть файлу его же имя.
            if to == aim.item.path {
                plan.ready += 1;
            } else {
                moves.push((aim.item.path.clone(), to));
            }
        }
        plan.steps = if job == EachJob::Copy {
            let step = |(from, to)| Step {
                from,
                to,
                hop: false,
            };
            moves.into_iter().map(step).collect()
        } else {
            ordered(&moves)
        };
        Ok(plan)
    }

    fn aims<'a>(
        &mut self,
        items: &'a [Item],
        (folders, name): (Option<Pattern>, Option<Pattern>),
        date: Option<When>,
        base: &Path,
    ) -> Result<Vec<Aim<'a>>, FilesError> {
        let at = |i: &Item| match date {
            Some(When::Taken) => i.taken,
            Some(When::Modified) => i.modified,
            None => None,
        };
        // Номера идут по дате, если образец о ней, иначе по имени.
        let mut order: Vec<&Item> = items.iter().collect();
        order.sort_by_cached_key(|i| (at(i), natural(&i.path)));
        let mut aims = Vec::with_capacity(items.len());
        for item in order {
            let facts = Facts {
                stem: &item.stem,
                number: aims.len() + 1,
                taken: item.taken,
                modified: item.modified,
            };
            let fill = |p: &Pattern| p.fill(&facts);
            let place = folders.as_ref().map_or_else(|| Some(String::new()), fill);
            let stem = name.as_ref().map_or_else(|| Some(item.stem.clone()), fill);
            let (Some(place), Some(stem)) = (place, stem) else {
                self.undated += 1;
                continue;
            };
            if name.is_some() {
                windows_name(&full(&stem, item.ext.as_deref()))?;
                if stem.is_empty() || stem.contains(['/', '\\']) {
                    return Err(BAD_NAME);
                }
            }
            let dir = if folders.is_some() {
                folder(base, &place)?
            } else {
                base.to_path_buf()
            };
            aims.push(Aim { item, dir, stem });
        }
        Ok(aims)
    }
}

/// Папка по образцу: `2026/07` это две, наверх и на другой диск образец не ведёт.
fn folder(base: &Path, text: &str) -> Result<PathBuf, FilesError> {
    let mut dir = base.to_path_buf();
    let parts = text.split(['/', '\\']).map(str::trim);
    let parts: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.len() > MAX_DEPTH {
        return Err(BAD_NAME);
    }
    for part in parts {
        windows_name(part)?;
        dir.push(part);
    }
    Ok(dir)
}

fn new_dirs(base: &Path, aims: &[Aim<'_>]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut dirs = Vec::new();
    for aim in aims {
        let mut chain: Vec<&Path> = aim.dir.ancestors().take_while(|d| *d != base).collect();
        chain.reverse();
        for dir in chain {
            if seen.insert(key(dir)) && fs::symlink_metadata(fs_path(dir)).is_err() {
                dirs.push(dir.to_path_buf());
            }
        }
    }
    dirs
}

/// Порядок без столкновений: каждый идёт на место, которое уже свободно.
pub(super) fn ordered(moves: &[(PathBuf, PathBuf)]) -> Vec<Step> {
    let at: HashMap<String, usize> = moves
        .iter()
        .enumerate()
        .map(|(i, (from, _))| (key(from), i))
        .collect();
    let mut gone = vec![false; moves.len()];
    let mut steps = Vec::with_capacity(moves.len());
    let step = |i: usize| Step {
        from: moves[i].0.clone(),
        to: moves[i].1.clone(),
        hop: false,
    };
    for start in 0..moves.len() {
        if gone[start] {
            continue;
        }
        let mut chain = vec![start];
        gone[start] = true;
        let mut last = start;
        // Новые имена не повторяются, поэтому цепочка либо кончается, либо приходит к началу.
        let round = loop {
            match at.get(&key(&moves[last].1)) {
                Some(&next) if next == start && last != start => break true,
                Some(&next) if !gone[next] => {
                    gone[next] = true;
                    chain.push(next);
                    last = next;
                }
                _ => break false,
            }
        };
        if !round {
            steps.extend(chain.into_iter().rev().map(step));
            continue;
        }
        let (from, to) = moves[start].clone();
        let hop = from.with_file_name(format!("~alfred-{start}.tmp"));
        steps.push(Step {
            from,
            to: hop.clone(),
            hop: true,
        });
        steps.extend(chain[1..].iter().rev().map(|&i| step(i)));
        steps.push(Step {
            from: hop,
            to,
            hop: false,
        });
    }
    steps
}
