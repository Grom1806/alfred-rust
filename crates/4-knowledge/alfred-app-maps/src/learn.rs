use std::collections::HashMap;
use std::time::Duration;

use alfred_app_commands::file_menu;
use alfred_desktop::{
    Explored, RawNode, SnapshotLimits, UiRole, UiSnapshot, Via, lists_documents, normalize,
};
use alfred_domain::{AppId, WindowRef};

use crate::MapError;
use crate::model::{AppMap, MAX_DEPTH, MAX_NODES, MapNode, SNAPSHOT_NODES};

/// Подпись длиннее — это уже не подпись, а текст.
const NAME_MAX_CHARS: usize = 120;

/// Прочитать окно один раз и построить карту. Только чтение: ничего не нажимается,
/// меню не раскрываются. `now` — секунды Unix.
pub fn learn(
    app: &AppId,
    version_hint: &str,
    window: WindowRef,
    hands: &impl UiSnapshot,
    budget: Duration,
    now: u64,
) -> Result<AppMap, MapError> {
    let raw = take_snapshot(window, hands, budget)?;
    Ok(AppMap {
        app: app.clone(),
        version_hint: version_hint.into(),
        nodes: build_nodes(&raw),
        built_at: now,
        sections: Vec::new(),
    })
}

pub(crate) fn take_snapshot(
    window: WindowRef,
    hands: &impl UiSnapshot,
    budget: Duration,
) -> Result<Vec<RawNode>, MapError> {
    let limits = SnapshotLimits {
        max_nodes: SNAPSHOT_NODES,
        max_depth: MAX_DEPTH,
    };
    Ok(hands.snapshot(window, limits, budget)?)
}

/// Подходит ли узел для карты. Списки, деревья, тексты и ссылки — это данные и содержимое страниц, а не
/// интерфейс программы; пустые подписи без клавиши бесполезны.
fn keep(n: &RawNode, name: &str) -> bool {
    // То, что показалось после раскрытия меню или выбора вкладки, — интерфейс: галереи стилей и
    // выпадающие списки состоят из элементов списка. Текст и документы остаются содержимым всегда.
    let revealed = n.via != Via::Direct;
    if matches!(n.role, UiRole::Text | UiRole::Document)
        || (!revealed
            && matches!(
                n.role,
                UiRole::ListItem | UiRole::Hyperlink | UiRole::TreeItem
            ))
    {
        return false;
    }
    // Недавние документы в меню «Файл»: их имена — не подписи программы, в карту не идут.
    if document_name(name) || n.help.as_deref().is_some_and(has_path) {
        return false;
    }
    !name.is_empty() || n.accelerator.is_some() || n.access_key.is_some()
}

/// Что узел значит для своих потомков: могут ли среди них быть документы хозяина.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Below {
    /// Подписи программы.
    Plain,
    /// Меню «Файл»: команды вперемешку с недавними документами.
    File,
    /// Список документов: в карту не идёт ничего.
    Documents,
}

impl Below {
    fn of(role: UiRole, name: &str, above: Self) -> Self {
        let opens = matches!(role, UiRole::MenuItem | UiRole::Button);
        if above == Self::Documents || (opens && lists_documents(name)) {
            Self::Documents
        } else if opens && file_menu(name) {
            Self::File
        } else {
            above
        }
    }

    /// Похож ли узел под этим предком на документ хозяина.
    fn hides(self, role: UiRole, name: &str) -> bool {
        match self {
            Self::Plain => false,
            // Недавние стоят списком или под номерами: «1 Дневник».
            Self::File => {
                matches!(
                    role,
                    UiRole::ListItem | UiRole::TreeItem | UiRole::Hyperlink
                ) || name.starts_with(|c: char| c.is_ascii_digit())
            }
            Self::Documents => true,
        }
    }
}

/// Убрать из карты, снятой до появления [`Below`], всё, что могло оказаться именем документа, и
/// забыть, что она изучена: раскрытое снимется заново один раз.
pub(crate) fn forget_documents(map: &mut AppMap) {
    map.sections.clear();
    let mut below = Vec::with_capacity(map.nodes.len());
    let mut moved: Vec<Option<u32>> = Vec::with_capacity(map.nodes.len());
    let mut nodes = Vec::with_capacity(map.nodes.len());
    for mut n in std::mem::take(&mut map.nodes) {
        let parent = n.parent.map(|p| p as usize);
        let above = parent
            .and_then(|p| below.get(p).copied())
            .unwrap_or(Below::Plain);
        below.push(Below::of(n.role, &n.name, above));
        let orphan = parent.is_some_and(|p| moved.get(p).copied().flatten().is_none());
        let keep = n.via == Via::Direct
            && !orphan
            && above == Below::Plain
            && !document_name(&n.name)
            && !n.help.as_deref().is_some_and(has_path);
        if !keep {
            moved.push(None);
            continue;
        }
        n.parent = parent.and_then(|p| moved[p]);
        moved.push(u32::try_from(nodes.len()).ok());
        nodes.push(n);
    }
    map.nodes = nodes;
}

/// Есть ли в подписи путь к файлу.
fn has_path(text: &str) -> bool {
    text.contains(":\\") || text.contains("\\\\")
}

/// Похожа ли подпись на имя файла: путь или слово с расширением, которое начинается с буквы.
fn document_name(name: &str) -> bool {
    has_path(name)
        || name.split_whitespace().any(|word| {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            word.rsplit_once('.').is_some_and(|(stem, ext)| {
                stem.chars().count() > 1
                    && (2..=5).contains(&ext.chars().count())
                    && ext.starts_with(char::is_alphabetic)
                    && ext.chars().all(char::is_alphanumeric)
            })
        })
}

/// Есть ли в окне меню или кнопки работы с документом. Без них урок сам программу не
/// открывает: в ней нет своего листа, а Ctrl+N может значить что угодно.
#[must_use]
pub fn has_documents(map: &AppMap) -> bool {
    const SIGNS: &[&str] = &[
        "файл",
        "file",
        "datei",
        "создать",
        "new",
        "neu",
        "сохранить",
        "save",
        "speichern",
    ];
    map.nodes
        .iter()
        .any(|n| SIGNS.contains(&&*normalize(&n.name)))
}

fn clean_name(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(NAME_MAX_CHARS)
        .collect()
}

/// Узлы карты из сырого снимка: пути по индексам среди братьев (считая и отброшенных),
/// глубина не больше [`MAX_DEPTH`], узлов не больше [`MAX_NODES`]. Значение поля не копируется.
pub(crate) fn build_nodes(raw: &[RawNode]) -> Vec<MapNode> {
    let mut paths: Vec<Option<Box<[u16]>>> = Vec::with_capacity(raw.len());
    // Ближайший сохранённый узел: сам или предок (индекс в `out`).
    let mut kept: Vec<Option<u32>> = Vec::with_capacity(raw.len());
    let mut below: Vec<Below> = Vec::with_capacity(raw.len());
    let mut siblings: Vec<u32> = vec![0; raw.len()];
    let mut root_children = 0_u32;
    let mut out: Vec<MapNode> = Vec::new();
    for (i, n) in raw.iter().enumerate() {
        let parent = n.parent.map(|p| p as usize);
        // Родитель обязан идти раньше; иначе снимок кривой, и узел пропускаем.
        let parent_ok = parent.is_none_or(|p| p < i);
        let counter = match parent {
            Some(p) if p < i => &mut siblings[p],
            _ => &mut root_children,
        };
        let idx = *counter;
        *counter += 1;
        let path = parent_ok
            .then(|| {
                let mut v: Vec<u16> = match parent {
                    Some(p) => paths[p].as_deref()?.to_vec(),
                    None => Vec::new(),
                };
                v.push(u16::try_from(idx).ok()?);
                (v.len() <= MAX_DEPTH).then(|| v.into_boxed_slice())
            })
            .flatten();
        let near = parent.filter(|p| *p < i).and_then(|p| kept[p]);
        let name = clean_name(&n.name);
        let above = parent.filter(|p| *p < i).map_or(Below::Plain, |p| below[p]);
        below.push(Below::of(n.role, &n.name, above));
        let shown = keep(n, &name) && !above.hides(n.role, &name);
        match path {
            Some(p) if out.len() < MAX_NODES && shown => {
                kept.push(u32::try_from(out.len()).ok());
                out.push(MapNode {
                    name: name.into_boxed_str(),
                    role: n.role,
                    path: p.clone(),
                    shortcut: shortcut_of(n),
                    parent: near,
                    auto_id: auto_id_of(n),
                    help: help_of(n),
                    via: n.via,
                });
                paths.push(Some(p));
            }
            other => {
                kept.push(near);
                paths.push(other);
            }
        }
    }
    out
}

/// Подходящий `AutomationId`: не пустой и не мусор (бывают сотни символов или генерируемые числа).
fn auto_id_of(n: &RawNode) -> Option<Box<str>> {
    n.automation_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= NAME_MAX_CHARS)
        .map(Into::into)
}

/// Подсказка элемента: только если отличается от имени и короткая.
fn help_of(n: &RawNode) -> Option<Box<str>> {
    let help = clean_name(n.help.as_deref()?);
    (!help.is_empty() && normalize(&help) != normalize(&n.name)).then(|| help.into_boxed_str())
}

fn shortcut_of(n: &RawNode) -> Option<Box<str>> {
    // Клавиша доступа пункта, раскрытого из меню, работает только внутри открытого меню («e»,
    // «Alt+F, E»): как самостоятельная она нажала бы не то. Берём только горячую клавишу.
    let access = if n.via == Via::Direct {
        n.access_key.as_deref()
    } else {
        None
    };
    [n.accelerator.as_deref(), access]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(Into::into)
}

/// Дописать в карту то, что увидели позже (раскрытое меню, диалог): новые узлы добавляются,
/// известные не дублируются, а недостающая горячая клавиша дописывается.
pub fn observe_merge(map: &mut AppMap, snapshot: &[RawNode]) {
    let fresh = build_nodes(snapshot);
    let mut index: HashMap<(Box<str>, UiRole, Option<u32>), usize> = HashMap::new();
    for (i, n) in map.nodes.iter().enumerate() {
        index.insert((normalize(&n.name).into(), n.role, n.parent), i);
    }
    // Куда в карте попал каждый новый узел (для пересчёта родителей).
    let mut placed: Vec<Option<u32>> = Vec::with_capacity(fresh.len());
    for n in fresh {
        let parent = n
            .parent
            .and_then(|p| placed.get(p as usize).copied().flatten());
        let key = (normalize(&n.name).into_boxed_str(), n.role, parent);
        if let Some(&i) = index.get(&key) {
            if map.nodes[i].shortcut.is_none() {
                map.nodes[i].shortcut = n.shortcut;
            }
            if map.nodes[i].auto_id.is_none() {
                map.nodes[i].auto_id = n.auto_id;
            }
            if map.nodes[i].help.is_none() {
                map.nodes[i].help = n.help;
            }
            placed.push(u32::try_from(i).ok());
        } else if map.nodes.len() < MAX_NODES {
            let i = map.nodes.len();
            index.insert(key, i);
            map.nodes.push(MapNode { parent, ..n });
            placed.push(u32::try_from(i).ok());
        } else {
            placed.push(None);
        }
    }
}

/// Карта по итогам изучения. Видимое сразу и раскрытое в изученных разделах берётся из
/// `explored`; раскрытое в прошлый раз в разделах, не менявшихся с тех пор, переносится из `old`.
/// Узлы, которых не оказалось в новом дереве (программа перестроилась), не переносятся.
pub fn merge_explored(
    old: Option<AppMap>,
    explored: &Explored,
    app: &AppId,
    version_hint: &str,
    now: u64,
) -> AppMap {
    let mut map = AppMap {
        app: app.clone(),
        version_hint: version_hint.into(),
        nodes: build_nodes(&explored.nodes),
        built_at: now,
        sections: explored.done.clone(),
    };
    let Some(old) = old.filter(|o| *o.version_hint == *version_hint) else {
        return map;
    };
    map.keep_marks(&old);
    // Разделы, которые пропущены как не менявшиеся: их раскрытое переносим.
    let same: Vec<u32> = old
        .sections
        .iter()
        .filter(|s| explored.done.contains(s))
        .map(|s| s.0)
        .collect();
    let by_path: HashMap<Box<[u16]>, u32> = map
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.via == Via::Direct)
        .filter_map(|(i, n)| Some((n.path.clone(), u32::try_from(i).ok()?)))
        .collect();
    let mut moved: Vec<Option<u32>> = vec![None; old.nodes.len()];
    for (i, n) in old.nodes.iter().enumerate() {
        let Some(key) = old.section_of(i) else {
            continue;
        };
        if map.nodes.len() >= MAX_NODES {
            break;
        }
        if n.via == Via::Direct || !same.contains(&key) {
            // Видимые сразу узлы пришли свежие: их позиции нужны только как родители.
            if n.via == Via::Direct {
                moved[i] = by_path.get(&n.path).copied();
            }
            continue;
        }
        let Some(parent) = n
            .parent
            .and_then(|p| moved.get(p as usize).copied().flatten())
        else {
            continue;
        };
        let Ok(me) = u32::try_from(map.nodes.len()) else {
            break;
        };
        moved[i] = Some(me);
        map.nodes.push(MapNode {
            parent: Some(parent),
            ..n.clone()
        });
    }
    map
}
