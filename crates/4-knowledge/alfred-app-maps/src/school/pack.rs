//! Сборка пакета: быстрые записи без мозга, проверка ответов мозга и слияние.

use super::{
    AppMap, CHROME_BUTTONS, HashMap, HashSet, IMPERATIVES, MAX_COMMANDS, MAX_INSTANT,
    MAX_PACK_BYTES, MAX_PHRASES, MAX_STEPS, Reversibility, UiRole, Value, builtin, chord_ok,
    doubtful, file_menu, fold, json, key_of, normalize, path_text, public_nodes, split_key,
    steps_to,
};

/// Что вышло.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SchoolReport {
    /// Команд прямо из карты, без мозга.
    pub instant: usize,
    /// Сколько это заняло, мс (вместе с записью).
    pub instant_ms: u64,
    /// Запросов к мозгу.
    pub sections: usize,
    /// Время мозга по часам, мс.
    pub brain_ms: u64,
    /// Предложений прислал мозг.
    pub generated: usize,
    /// Целиком подтверждены картой.
    pub verified: usize,
    /// Приняты с клавишей, которой в карте нет: ждут живой пробы.
    pub unverified: usize,
    /// Отброшены.
    pub dropped: usize,
}

/// Команда будущего пакета.
pub(super) struct Entry {
    id: String,
    phrases: Vec<String>,
    steps: Vec<String>,
    menu: Option<String>,
    unverified: bool,
}

impl Entry {
    fn json(&self) -> Value {
        let mut v = json!({
            "id": self.id,
            "phrases": self.phrases,
            "steps": self.steps,
            "unverified": self.unverified,
        });
        if let Some(m) = &self.menu {
            v["menu"] = m.as_str().into();
        }
        v
    }
}

/// Команды прямо из карты: по одной на подпись (фраз может не остаться, если все заняты).
/// Второе значение — узел каждой команды.
pub(super) fn instant_entries(
    map: &AppMap,
    nodes: &[(usize, Vec<usize>)],
    taken: &mut HashSet<String>,
) -> (Vec<Entry>, HashMap<usize, usize>) {
    let parents: HashSet<usize> = nodes
        .iter()
        .flat_map(|(_, p)| p.iter().rev().skip(1).copied())
        .collect();
    let mut order: Vec<&(usize, Vec<usize>)> = nodes.iter().collect();
    // Одинаковые названия: короткое имя достаётся пункту с клавишей и тому, что ближе.
    order.sort_by_key(|(i, p)| (key_of(&map.nodes[*i]).is_none(), p.len()));
    let mut out: Vec<Entry> = Vec::new();
    let mut by_node = HashMap::new();
    let mut by_steps = HashSet::new();
    for (i, path) in order {
        let (i, node) = (*i, &map.nodes[*i]);
        let keyed = key_of(node).is_some();
        let listed = keyed || node.role != UiRole::ComboBox;
        let name = fold(split_key(&node.name).0);
        if !listed
            || out.len() >= MAX_INSTANT
            || name.chars().count() < 2
            || (path.len() == 1 && CHROME_BUTTONS.iter().any(|w| name.starts_with(w)))
        {
            continue;
        }
        let steps = steps_to(map, i, path);
        if !by_steps.insert(steps.clone()) {
            continue;
        }
        let want = if node.role == UiRole::Tab {
            vec![format!("открой вкладку {name}"), format!("вкладка {name}")]
        } else if node.role == UiRole::MenuItem && parents.contains(&i) && !keyed {
            vec![format!("открой меню {name}"), format!("меню {name}")]
        } else {
            let (first, rest) = name.split_once(' ').unwrap_or((&name, ""));
            let verb = IMPERATIVES
                .iter()
                .find(|(inf, _)| *inf == first)
                .map(|(_, imp)| format!("{imp} {rest}").trim_end().to_owned());
            std::iter::once(name.clone()).chain(verb).collect()
        };
        let mut phrases: Vec<String> = want.into_iter().filter(|p| free(p, taken)).collect();
        if phrases.is_empty() && path.len() > 1 {
            let full = fold(&path_text(map, path));
            phrases = Some(full).filter(|p| free(p, taken)).into_iter().collect();
        }
        taken.extend(phrases.iter().cloned());
        by_node.insert(i, out.len());
        out.push(Entry {
            id: format!("map_{i}"),
            phrases,
            steps,
            menu: keyed.then(|| node.name.to_string()),
            unverified: false,
        });
    }
    (out, by_node)
}

/// Годится ли фраза и не занята ли.
pub(super) fn free(p: &str, taken: &HashSet<String>) -> bool {
    !p.is_empty()
        && p.chars().count() <= 60
        && !["да", "нет", "отмена", "да да"].contains(&p)
        && !taken.contains(p)
        && builtin().resolve_phrase(p).is_none()
}

/// Объекты ответа мозга: строки JSON или один объект с `commands`.
pub(super) fn items(reply: &str) -> Vec<Value> {
    let object = |t: &str| {
        t.find('{')
            .zip(t.rfind('}'))
            .filter(|(a, b)| a < b)
            .and_then(|(a, b)| serde_json::from_str::<Value>(&t[a..=b]).ok())
    };
    if let Some(mut whole) = object(reply)
        && let Some(Value::Array(mut all)) = whole.get_mut("commands").map(Value::take)
    {
        if let Some(a) = whole.get_mut("aliases") {
            all.push(json!({ "a": a.take() }));
        }
        return all;
    }
    reply.lines().filter_map(object).collect()
}

pub(super) fn strings<'v>(v: &'v Value, short: &str, long: &str) -> impl Iterator<Item = &'v str> {
    v.get(short)
        .or_else(|| v.get(long))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(super) struct Checker<'a> {
    map: &'a AppMap,
    nodes: Vec<(usize, Vec<usize>)>,
    ids: HashSet<String>,
    phrases: HashSet<String>,
}

impl Checker<'_> {
    /// Узел по пути меню от мозга: путь совпадает с хвостом настоящего пути.
    fn menu(&self, text: &str) -> Option<&(usize, Vec<usize>)> {
        let want: Vec<String> = text.split('>').map(normalize).collect();
        self.nodes.iter().find(|(_, path)| {
            path.len() >= want.len()
                && path[path.len() - want.len()..]
                    .iter()
                    .zip(&want)
                    .all(|(&a, w)| normalize(&self.map.nodes[a].name) == *w)
        })
    }

    /// Проверить цепочку мозга; `None` — отбросить. Фразы занимает вызывающий.
    fn command(&mut self, c: &Value) -> Option<Entry> {
        let id = c.get("id")?.as_str()?.to_owned();
        let id_ok = !id.is_empty()
            && id.len() <= 40
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !id_ok || self.ids.contains(&id) {
            return None;
        }
        let mut phrases: Vec<String> = strings(c, "p", "phrases")
            .map(fold)
            .filter(|p| free(p, &self.phrases))
            .take(6)
            .collect();
        phrases.dedup();
        let raw: Vec<&str> = strings(c, "s", "steps").collect();
        if phrases.is_empty() || raw.is_empty() || raw.len() > MAX_STEPS {
            return None;
        }
        let mut steps: Vec<String> = Vec::new();
        let mut unverified = false;
        let mut menu_name = None;
        for s in raw {
            let (kind, body) = s.split_once(':')?;
            let body = body.trim();
            match kind {
                "wait" => steps.push(format!("wait:{}", body.parse::<u16>().ok()?.min(1000))),
                "menu" => {
                    let (i, path) = self.menu(body)?;
                    if key_of(&self.map.nodes[*i]).is_some() {
                        menu_name = Some(self.map.nodes[*i].name.to_string());
                    }
                    steps.extend(steps_to(self.map, *i, path));
                }
                "key" => {
                    let chord = body.to_lowercase();
                    let want = chord.replace(' ', "");
                    // Клавиша из карты: имя пункта с ней идёт в оценку риска.
                    let named: Vec<&str> = self
                        .map
                        .nodes
                        .iter()
                        .filter(|n| key_of(n).is_some_and(|k| k == want))
                        .map(|n| &*n.name)
                        .collect();
                    let known = !named.is_empty();
                    if !chord_ok(&chord, known) {
                        return None;
                    }
                    if known {
                        // Самое рискованное имя: по нему и решит защита.
                        let worst = named
                            .iter()
                            .copied()
                            .find(|n| alfred_domain::command_risk(n) != Reversibility::Reversible);
                        menu_name = worst.map(str::to_owned).or(menu_name);
                    }
                    unverified |= !known;
                    steps.push(format!("key:{chord}"));
                }
                _ => return None,
            }
        }
        // Непроверенная клавиша не должна ничего стирать, отправлять и тратить.
        if unverified {
            let words = format!("{} {}", id.replace('_', " "), phrases.join("\n"));
            if alfred_domain::command_risk(&words) != Reversibility::Reversible {
                return None;
            }
        }
        Some(Entry {
            id,
            phrases,
            steps,
            menu: menu_name,
            unverified,
        })
    }
}

/// Дополнить команды из карты ответами мозга; вернуть слова, которыми зовут программу.
pub(super) fn merge(
    replies: &[String],
    checker: &mut Checker<'_>,
    entries: &mut Vec<Entry>,
    by_node: &HashMap<usize, usize>,
    report: &mut SchoolReport,
) -> Vec<String> {
    let mut by_steps: HashMap<Vec<String>, usize> = entries
        .iter()
        .enumerate()
        .map(|(n, e)| (e.steps.clone(), n))
        .collect();
    let instant = entries.len();
    let mut aliases: Vec<String> = Vec::new();
    for c in replies.iter().flat_map(|r| items(r)) {
        if c.get("a").is_some() {
            for a in strings(&c, "a", "aliases").map(fold) {
                if !a.is_empty()
                    && a.chars().count() <= 30
                    && builtin().by_alias(&a).is_none()
                    && !aliases.contains(&a)
                    && aliases.len() < 3
                {
                    aliases.push(a);
                }
            }
            continue;
        }
        report.generated += 1;
        // Синонимы пункта или цепочка, повторяющая уже известные шаги, дополняют команду.
        let (target, extra, chain) = if let Some(m) = c.get("m").and_then(Value::as_str) {
            let target = checker.menu(m).and_then(|(i, _)| by_node.get(i)).copied();
            let extra = strings(&c, "p", "phrases").map(fold).collect();
            (target, extra, None)
        } else {
            match checker.command(&c) {
                Some(e) => match by_steps.get(&e.steps) {
                    Some(&n) => (Some(n), e.phrases, None),
                    None => (None, Vec::new(), Some(e)),
                },
                None => (None, Vec::new(), None),
            }
        };
        if let Some(e) = target.and_then(|n| entries.get_mut(n)) {
            let before = e.phrases.len();
            for p in extra {
                if e.phrases.len() < MAX_PHRASES && free(&p, &checker.phrases) {
                    checker.phrases.insert(p.clone());
                    e.phrases.push(p);
                }
            }
            if e.phrases.len() > before {
                report.verified += 1;
            } else {
                report.dropped += 1;
            }
        } else if let Some(e) = chain.filter(|_| entries.len() - instant < MAX_COMMANDS) {
            if e.unverified {
                report.unverified += 1;
            } else {
                report.verified += 1;
            }
            checker.phrases.extend(e.phrases.iter().cloned());
            checker.ids.insert(e.id.clone());
            by_steps.insert(e.steps.clone(), entries.len());
            entries.push(e);
        } else {
            report.dropped += 1;
        }
    }
    aliases
}

/// Собрать пакет (JSON формата `alfred-app-commands`): команды из самой карты плюс проверенные по ней
/// синонимы и цепочки из ответов мозга (повторы между разделами сливаются). Без ответов —
/// мгновенный проход. `None` — ни одной команды.
#[must_use]
pub fn build_pack(map: &AppMap, replies: &[String]) -> (Option<String>, SchoolReport) {
    let mut report = SchoolReport::default();
    let app = map.app.as_str();
    let book = builtin();
    // Рукописные пакеты главнее: их имена команд и слова не занимаем.
    let hand = book
        .by_exe(&format!("{app}.exe"))
        .or_else(|| book.by_app(app))
        .or_else(|| book.by_alias(app));
    let doubtful = doubtful(map);
    let mut checker = Checker {
        map,
        // Пункт «Файла», увиденный уже раскрытым, пути не помнит: в пакете его не отличить.
        nodes: public_nodes(map)
            .into_iter()
            .filter(|(i, path)| {
                !doubtful.contains(i) || path.iter().any(|&a| file_menu(&map.nodes[a].name))
            })
            .collect(),
        ids: hand
            .into_iter()
            .chain(book.generic())
            .flat_map(|p| p.commands.iter().map(|c| c.id.to_string()))
            .collect(),
        phrases: HashSet::new(),
    };
    let (mut entries, by_node) = instant_entries(map, &checker.nodes, &mut checker.phrases);
    checker.ids.extend(entries.iter().map(|e| e.id.clone()));
    let instant = entries.len();
    let aliases = merge(replies, &mut checker, &mut entries, &by_node, &mut report);
    // Цепочки вперёд: мозгу в подсказке видно начало списка.
    entries.rotate_left(instant);
    let mut size = 0;
    let commands: Vec<Value> = entries
        .iter()
        .filter(|e| !e.phrases.is_empty())
        .map(Entry::json)
        .take_while(|v| {
            size += v.to_string().len() + 1;
            size <= MAX_PACK_BYTES
        })
        .collect();
    report.instant = commands
        .iter()
        .filter(|c| c["id"].as_str().is_some_and(|i| i.starts_with("map_")))
        .count();
    if commands.is_empty() {
        return (None, report);
    }
    let pack = json!({
        "app": app,
        "aliases": aliases,
        "source": format!("школа программ, версия {}", map.version_hint),
        "commands": commands,
    });
    (Some(pack.to_string()), report)
}
