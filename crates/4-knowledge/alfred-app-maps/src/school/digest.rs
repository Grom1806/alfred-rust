//! Выжимка карты для мозга: команды, подписи, пути и разделы.

use super::*;

/// Путь `Вкладка > Кнопка` подписями карты. `None`, если хоть одна часть не команда этой
/// программы: так в память не попадёт ни слово хозяина, ни название документа.
#[must_use]
pub fn command_path(map: &AppMap, path: &str) -> Option<String> {
    if !teachable(&map.app) {
        return None;
    }
    let nodes = public_nodes(map);
    let parts: Option<Vec<&str>> = path
        .split(" > ")
        .map(|part| {
            let want = alfred_desktop::normalize(part);
            nodes
                .iter()
                .map(|(i, _)| &*map.nodes[*i].name)
                .find(|n| alfred_desktop::normalize(n) == want)
        })
        .collect();
    Some(parts?.join(" > "))
}

/// Подписи команд программы, без личного; у личной программы пусто.
#[must_use]
pub fn command_labels(map: &AppMap) -> Vec<&str> {
    if !teachable(&map.app) {
        return Vec::new();
    }
    public_nodes(map)
        .iter()
        .map(|(i, _)| &*map.nodes[*i].name)
        .collect()
}

/// Узлы карты, чьи подписи можно показать, и путь подписей до каждого (от последнего
/// видимого сразу предка): то же самое видит мозг и тем же проверяется его ответ.
pub(crate) fn public_nodes(map: &AppMap) -> Vec<(usize, Vec<usize>)> {
    // Вкладка — подпись интерфейса, только если под ней раскрылись элементы управления: у вкладки
    // документа под ней содержимое, которое в карту не попадает.
    let mut under = vec![0u32; map.nodes.len()];
    for n in &map.nodes {
        if listed(n.role)
            && !["close", "закрыть", "schließen"]
                .iter()
                .any(|w| n.name.to_lowercase().starts_with(w))
            && let Some(p) = n.parent
            && let Some(u) = under.get_mut(p as usize)
        {
            *u += 1;
        }
    }
    let ok = |i: usize| {
        let n = &map.nodes[i];
        listed(n.role) && safe_name(&n.name) && (n.role != UiRole::Tab || under[i] >= 2)
    };
    (0..map.nodes.len())
        .filter(|&i| ok(i))
        .filter_map(|i| {
            let trail = map.trail(i);
            if trail.iter().any(|&a| private_branch(&map.nodes[a].name)) {
                return None;
            }
            let mut path: Vec<usize> = Vec::new();
            for &a in trail.iter().filter(|&&a| ok(a)) {
                if map.nodes[a].via == Via::Direct {
                    path.clear();
                }
                path.push(a);
            }
            Some((i, path))
        })
        .collect()
}

/// Узлы карты, которые мозгу не показываются: пункты меню «Файл», про которые не доказано, что
/// это команда. Недавний документ стоит там без единого признака, а у команды есть клавиша,
/// подменю или кнопка с тем же именем вне меню.
pub(crate) fn doubtful(map: &AppMap) -> HashSet<usize> {
    let inside = |i: usize| {
        let trail = map.trail(i);
        trail
            .iter()
            .any(|&a| a != i && file_menu(&map.nodes[a].name))
    };
    let (file, rest): (Vec<usize>, Vec<usize>) = (0..map.nodes.len()).partition(|&i| inside(i));
    let buttons: HashSet<String> = rest
        .iter()
        .map(|&i| &map.nodes[i])
        .filter(|n| n.role == UiRole::Button)
        .map(|n| alfred_desktop::normalize(&n.name))
        .collect();
    let menus: HashSet<usize> = map
        .nodes
        .iter()
        .filter_map(|n| n.parent.map(|p| p as usize))
        .collect();
    file.into_iter()
        .filter(|&i| {
            let n = &map.nodes[i];
            key_of(n).is_none()
                && !menus.contains(&i)
                && !buttons.contains(&alfred_desktop::normalize(&n.name))
        })
        .collect()
}

pub(crate) fn path_text(map: &AppMap, path: &[usize]) -> String {
    let names: Vec<&str> = path.iter().map(|&a| &*map.nodes[a].name).collect();
    names.join(" > ")
}

/// Главное из карты для плана мозга: вкладки с их командами и списки-поля, не длиннее `max`
/// знаков. Только подписи интерфейса (тот же отбор, что в школе); у личных программ ничего.
#[must_use]
pub fn essentials(map: &AppMap, max: usize) -> Option<String> {
    if !teachable(&map.app) {
        return None;
    }
    // Команды вкладки лежат не под самой вкладкой, а под одноимённым разделом ленты.
    let names: HashSet<&str> = map
        .nodes
        .iter()
        .filter(|n| n.role == UiRole::Tab && safe_name(&n.name))
        .map(|n| &*n.name)
        .collect();
    let mut tabs: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut fields: Vec<&str> = Vec::new();
    let doubtful = doubtful(map);
    for (i, _) in public_nodes(map) {
        let n = &map.nodes[i];
        if n.role == UiRole::Tab || doubtful.contains(&i) {
            continue;
        }
        if n.role == UiRole::ComboBox && !fields.contains(&&*n.name) {
            fields.push(&n.name);
        }
        let section = map.trail(i).into_iter().find(|&a| {
            a != i && map.nodes[a].role != UiRole::Tab && names.contains(&*map.nodes[a].name)
        });
        let Some(tab) = section.map(|a| &*map.nodes[a].name) else {
            continue;
        };
        match tabs.iter_mut().find(|(t, _)| *t == tab) {
            Some((_, under)) if under.contains(&&*n.name) => {}
            Some((_, under)) => under.push(&n.name),
            None => tabs.push((tab, vec![&n.name])),
        }
    }
    if tabs.is_empty() {
        return None;
    }
    // Место делится поровну: каждая вкладка называется хотя бы несколькими командами.
    let share = max / (tabs.len() + 1);
    let mut out =
        String::from("карта программы (сначала `select <вкладка>`, потом `press`/`set`):\n");
    let mut all: Vec<&str> = names.into_iter().collect();
    all.sort_unstable();
    let _ = writeln!(out, "вкладки: {}", all.join("; "));
    for (tab, under) in &tabs {
        let mut line = format!("{tab}: ");
        for (n, name) in under.iter().enumerate() {
            if line.chars().count() + name.chars().count() + 2 > share {
                // Мозг не должен решить, что других команд на вкладке нет.
                let _ = write!(line, "ещё {}", under.len() - n);
                break;
            }
            line.push_str(name);
            line.push_str("; ");
        }
        let _ = writeln!(out, "{}", line.trim_end_matches("; "));
    }
    if !fields.is_empty() {
        let _ = write!(out, "поля: {}", fields.join("; "));
    }
    Some(
        out.chars()
            .take(max)
            .collect::<String>()
            .trim_end()
            .to_owned(),
    )
}

/// Подписи для урока: у программы с лентой её вкладки, у остальных пути меню и кнопки, и у всех
/// поля ввода. `None`: показать нечего или программа личная.
#[must_use]
pub fn lesson_labels(map: &AppMap, max: usize) -> Option<String> {
    if !teachable(&map.app) {
        return None;
    }
    // Полям хватает малой доли: их в программе немного.
    let share = max / 5;
    let mut fields = String::new();
    let mut seen = HashSet::new();
    for (i, n) in map.nodes.iter().enumerate() {
        if n.role != UiRole::Edit
            || !safe_name(&n.name)
            || map
                .trail(i)
                .iter()
                .any(|&a| private_branch(&map.nodes[a].name))
            || !seen.insert(&*n.name)
        {
            continue;
        }
        if fields.chars().count() + n.name.chars().count() + 2 > share {
            break;
        }
        if !fields.is_empty() {
            fields.push_str("; ");
        }
        fields.push_str(&n.name);
    }
    let room = max.saturating_sub(share + 20);
    let mut out = essentials(map, room).unwrap_or_else(|| paths(map, room));
    if !fields.is_empty() {
        let _ = write!(out, "\nполя ввода: {fields}");
    }
    (!out.is_empty()).then_some(out)
}

/// Пути меню и кнопки целыми строками, сначала короткие: разделы видны все, даже если глубина
/// не влезла. Меню «Файл» уроку на листе не нужно, а в нём бывают имена недавних документов без
/// единого признака, что это документ.
pub(super) fn paths(map: &AppMap, max: usize) -> String {
    let in_file = |i: usize| {
        let trail = map.trail(i);
        trail.iter().any(|&a| file_menu(&map.nodes[a].name))
    };
    let mut lines: Vec<(usize, String)> = public_nodes(map)
        .iter()
        .filter(|(i, _)| !in_file(*i))
        .map(|(_, path)| (path.len(), path_text(map, path)))
        .collect();
    lines.sort_by_key(|l| l.0);
    let mut seen = HashSet::new();
    let (mut out, mut used) = (String::new(), 0);
    for (_, line) in &lines {
        let size = line.chars().count() + 1;
        if used + size > max {
            break;
        }
        if seen.insert(line) {
            used += size;
            out.push_str(line);
            out.push('\n');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Клавиша узла, если это одно понятное сочетание.
pub(super) fn shortcut_text(s: Option<&str>) -> Option<String> {
    let s: String = s?.chars().filter(|c| !c.is_whitespace()).collect();
    (s.len() <= 24 && chord_ok(&s, true)).then(|| s.to_lowercase())
}

/// Подпись без клавиши в скобках или после табуляции («Копировать (Ctrl+C)») и сама клавиша.
pub(super) fn split_key(name: &str) -> (&str, Option<String>) {
    let found = name.split_once('\t').or_else(|| {
        let (head, tail) = name.trim_end().rsplit_once(" (")?;
        Some((head, tail.strip_suffix(')')?))
    });
    if let Some((head, key)) = found {
        let key = shortcut_text(Some(key));
        // Из имени берём только явное сочетание, а не букву в скобках.
        if let Some(k) = key.filter(|k| k.contains('+') || (k.len() > 1 && k.starts_with('f'))) {
            return (head.trim(), Some(k));
        }
    }
    (name, None)
}

/// Клавиша узла: из свойств карты или из его подписи.
pub(super) fn key_of(n: &MapNode) -> Option<String> {
    shortcut_text(n.shortcut.as_deref()).or_else(|| split_key(&n.name).1)
}

/// Шаги до узла: его клавиша или раскрытие пути.
pub(super) fn steps_to(map: &AppMap, i: usize, path: &[usize]) -> Vec<String> {
    if let Some(k) = key_of(&map.nodes[i]) {
        return vec![format!("key:{k}")];
    }
    let mut steps = Vec::new();
    for (n, &a) in path.iter().enumerate() {
        if n > 0 {
            steps.push(format!("wait:{MENU_WAIT_MS}"));
        }
        steps.push(format!("ui:{}", map.nodes[a].name));
    }
    steps
}

/// Списки «путь [клавиша]» для запросов к мозгу: по разделам (верхний пункт меню или вкладка),
/// сперва отбираются пункты с клавишами, всего не больше [`DIGEST_MAX_BYTES`].
pub(super) fn sections(map: &AppMap) -> Vec<String> {
    let doubtful = doubtful(map);
    let mut lines: Vec<(bool, usize, String)> = public_nodes(map)
        .into_iter()
        .filter(|(i, _)| !doubtful.contains(i))
        .map(|(i, path)| {
            let mut line = path_text(map, &path);
            let key = key_of(&map.nodes[i]);
            if let Some(k) = &key {
                let _ = write!(line, " [{k}]");
            }
            // Одиночные пункты верхнего уровня — один общий раздел.
            let top = if path.len() > 1 { path[0] } else { usize::MAX };
            (key.is_none(), top, line)
        })
        .collect();
    lines.sort_by_key(|l| l.0);
    let mut seen = HashSet::new();
    let mut total = 0;
    lines.retain(|(_, _, l)| {
        let fits = total + l.len() < DIGEST_MAX_BYTES && seen.insert(l.clone());
        if fits {
            total += l.len() + 1;
        }
        fits
    });
    lines.sort_by_key(|l| l.1);
    let mut out: Vec<String> = Vec::new();
    let mut last = None;
    for (_, top, l) in lines {
        let room = out.last().is_some_and(|c| {
            let full = c.len() + l.len() + 1;
            // Новый раздел не начинаем в почти полном запросе.
            full <= CHUNK_BYTES && (last == Some(top) || c.len() < CHUNK_BYTES * 2 / 3)
        });
        if !room {
            out.push(String::new());
        }
        if let Some(c) = out.last_mut() {
            c.push_str(&l);
            c.push('\n');
        }
        last = Some(top);
    }
    out
}

/// Всё, что из карты видит мозг.
#[must_use]
pub fn digest(map: &AppMap) -> String {
    sections(map).concat()
}
