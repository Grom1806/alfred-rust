//! Нулевой круг урока: способы без мозга, готовыми строками в том же виде, что ответ мозга.
//!
//! Источники по порядку:
//! 1. способы, освоенные в других программах, если все их подписи нашлись в карте этой программы
//!    прямо или как то же понятие ([`adapt`]);
//! 2. рецепт умения из понятий: путь по карте до нужного узла ([`recipes`]).
//!
//! Всё проходит через [`parse_ways`]: те же запреты, что у способов мозга. Оценку листа и защиту
//! урока эти способы не обходят, они лишь избавляют от запроса, пока нулевой круг не провалился.

use alfred_app_maps::AppMap;
use alfred_desktop::UiRole;

use crate::book::Book;
use crate::concept::{Concept, Lexicon, find};
use crate::kin::{Known, transfer_round};
use crate::lesson::parse_ways;
use crate::skill::Skill;

/// Часть рецепта.
#[derive(Clone, Copy)]
enum Part {
    /// Добраться до узла понятия и нажать или переключить его.
    Go(Concept),
    /// Поле понятия и значение для него.
    Field(Concept, &'static str),
    /// Готовая строка способа.
    Raw(&'static str),
}

use Part::{Field, Go, Raw};

/// Куда пишется значение.
pub(crate) const FIELDS: &[UiRole] = &[UiRole::Edit, UiRole::ComboBox];

/// Что выдаёт таблицу из ячеек. Просто «ячейка» и «формула» есть и в меню текстовых редакторов.
const CELL_SIGNS: &[&str] = &[
    "строка формул",
    "formula bar",
    "bearbeitungsleiste",
    "поле имени",
    "name box",
    "namenfeld",
];

/// Рецепты умения: чем раньше, тем надёжнее. Умения без рецепта (составные) остаются мозгу.
/// `cells`: программа из ячеек, набор там надо закончить, прежде чем оформлять.
fn recipes(skill: &str, cells: bool) -> Vec<Vec<Part>> {
    // Закончить набор и вернуться в ту же ячейку: выделять её текст не нужно.
    let written = [Raw("type Alfred 123"), Raw("key enter"), Raw("key up")];
    match skill {
        "text" if cells => vec![
            [&written[..], &[Go("bold")]].concat(),
            [&written[..], &[Raw("key ctrl+b")]].concat(),
        ],
        // Пробное слово, выделить, полужирный кнопкой; запасной путь сочетанием клавиш.
        "text" => vec![
            vec![Raw("type Alfred 123"), Raw("key ctrl+a"), Go("bold")],
            vec![Raw("type Alfred 123"), Raw("key ctrl+a"), Raw("key ctrl+b")],
        ],
        "shape" => drawn(&[]),
        "place" => drawn(&[
            Field("width", "20"),
            Field("height", "12"),
            Field("left", "4"),
            Field("top", "6"),
        ]),
        "fill" => drawn(&[Go("fill"), Go("red")]),
        "cell" => vec![vec![
            // Формула ссылается на A1: курсор мог остаться там, где кончился прошлый способ.
            Raw("key ctrl+home"),
            Raw("type 2"),
            Raw("key tab"),
            Raw("type 3"),
            Raw("key tab"),
            Raw("type =A1+B1"),
            Raw("key enter"),
            // Пересчёт и доказывает, что это формула.
            Raw("key ctrl+home"),
            Raw("type 8"),
            Raw("key enter"),
        ]],
        "layer" => vec![vec![Go("new_layer")]],
        "stroke" => vec![vec![Go("brush"), Raw("drag 10,50 > 90,50")]],
        _ => Vec::new(),
    }
}

/// Фигура, затем `then`: после кнопки одни программы ждут протяжку по листу, другие ставят фигуру
/// сами.
fn drawn(then: &[Part]) -> Vec<Vec<Part>> {
    let with = |start: &[Part]| start.iter().chain(then).copied().collect();
    vec![
        with(&[Go("rectangle"), Raw("drag 30,30 > 55,45")]),
        with(&[Go("rectangle")]),
    ]
}

/// Способы нулевого круга: из книги (чужие программы) и из рецептов, без повторов. Не больше трёх.
#[must_use]
pub fn zero_round(skill: &Skill, map: &AppMap, book: &Book, lex: &Lexicon) -> Vec<String> {
    zero_round_with(skill, map, book, lex, |_| None)
}

/// То же, но с картами программ-источников (`map_of`): способы чужих программ идут по родству, а
/// не только по оценке. Перенос один, в [`crate::kin`]: путь строится заново по этой карте.
#[must_use]
pub fn zero_round_with(
    skill: &Skill,
    map: &AppMap,
    book: &Book,
    lex: &Lexicon,
    map_of: impl Fn(&str) -> Option<AppMap>,
) -> Vec<String> {
    let known: Vec<Known> = book
        .elsewhere_scored(skill.id, map.app.as_str())
        .into_iter()
        .map(|(app, way, score)| Known {
            app: app.to_owned(),
            way: way.to_owned(),
            score,
        })
        .collect();
    let mut found = transfer_round(map, &known, map_of, lex);
    let cells = map.nodes.iter().any(|n| {
        let name = alfred_desktop::normalize(&n.name);
        CELL_SIGNS.contains(&name.as_str())
    });
    found.extend(
        recipes(skill.id, cells)
            .iter()
            .filter_map(|recipe| build(recipe, map, lex)),
    );
    parse_ways(&found.join("\n---\n")).0
}

/// Рецепт строками способа; `None`: нужного узла в карте нет.
fn build(recipe: &[Part], map: &AppMap, lex: &Lexicon) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    for part in recipe {
        match *part {
            Raw(line) => lines.push(line.to_owned()),
            Go(concept) => {
                let at = find(map, lex, concept, &[])?;
                if !map.trail(at).iter().all(|&i| plain(&map.nodes[i].name)) {
                    return None;
                }
                lines.extend(steps_to(map, at));
            }
            Field(concept, value) => {
                let at = find(map, lex, concept, FIELDS)?;
                if !plain(&map.nodes[at].name) {
                    return None;
                }
                lines.push(format!("set {} = {value}", map.nodes[at].name));
            }
        }
    }
    Some(lines.join("\n"))
}

/// Подпись можно поставить в строку способа: разделители строки и самого языка сменили бы шаг.
pub(crate) fn plain(name: &str) -> bool {
    !name.contains(['\n', '\r']) && !name.contains(" > ") && !name.contains(" = ")
}

/// Нужно ли раскрыть узел, чтобы появился следующий на пути.
fn opens(map: &AppMap, next: usize) -> bool {
    map.nodes[next].via == alfred_desktop::Via::Expand
}

/// Строки способа до узла `at`: вкладка и кнопка одним шагом, меню целиком, остальное раскрытием.
pub(crate) fn steps_to(map: &AppMap, at: usize) -> Vec<String> {
    let trail = map.trail(at);
    let name = |i: usize| -> &str { &map.nodes[i].name };
    let last = trail.last().copied().unwrap_or(at);
    let verb = if map.nodes[last].role == UiRole::CheckBox {
        "toggle"
    } else {
        "press"
    };
    // Вкладка, чьё имя носит и раздел ленты: команды лежат под разделом, а не под самой вкладкой.
    let tab = trail.iter().position(|&i| i != at && tabbed(map, i));
    if let Some(t) = tab {
        let rest = &trail[t + 1..];
        // Контейнеры, которые надо раскрыть, чтобы появился следующий узел пути.
        let mut boxes: Vec<usize> = rest
            .windows(2)
            .filter(|w| opens(map, w[1]))
            .map(|w| w[0])
            .collect();
        let head = boxes.first().copied().unwrap_or(last);
        let mut out = vec![format!("press {} > {}", name(trail[t]), name(head))];
        if !boxes.is_empty() {
            boxes.remove(0);
            out.extend(boxes.iter().map(|&i| format!("expand {}", name(i))));
            out.push(format!("{verb} {}", name(last)));
        }
        return out;
    }
    let in_menu = trail[..trail.len() - 1]
        .iter()
        .any(|&i| map.nodes[i].role == UiRole::MenuItem);
    if in_menu {
        let names: Vec<&str> = trail.iter().map(|&i| name(i)).collect();
        return vec![format!("menu {}", names.join(" > "))];
    }
    let mut out: Vec<String> = Vec::new();
    for (p, &i) in trail.iter().enumerate() {
        if i != last && trail.get(p + 1).is_some_and(|&n| opens(map, n)) {
            out.push(format!("expand {}", name(i)));
        }
    }
    out.push(format!("{verb} {}", name(last)));
    out
}

/// Вкладка ленты: сама вкладка или раздел, названный как вкладка.
fn tabbed(map: &AppMap, i: usize) -> bool {
    let n = &map.nodes[i];
    n.role == UiRole::Tab
        || map.nodes.iter().any(|t| {
            t.role == UiRole::Tab
                && alfred_desktop::normalize(&t.name) == alfred_desktop::normalize(&n.name)
        })
}

/// Цепочка `A > B` в этой карте: у меню каждый следующий внутри прежнего, у вкладки первое это
/// вкладка или раздел с её именем.
pub(crate) fn chain_ok(map: &AppMap, verb: &str, ids: &[usize]) -> bool {
    if ids.len() < 2 {
        return true;
    }
    if verb == "menu" {
        return ids.windows(2).all(|w| map.trail(w[1]).contains(&w[0]));
    }
    tabbed(map, ids[0])
}

/// После «освоено» записать подписи способа синонимами понятий. Только когда число нажатий в способе
/// совпало с числом узлов рецепта: иначе непонятно, какая подпись какому понятию соответствует.
///
/// # Errors
/// Файл словаря не записался.
pub fn remember(lex: &mut Lexicon, skill: &Skill, map: &AppMap, way: &str) -> std::io::Result<()> {
    let mut acts: Vec<&str> = Vec::new();
    let mut sets: Vec<&str> = Vec::new();
    for line in way.lines() {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "press" | "menu" | "toggle" => acts.extend(rest.rsplit(" > ").next()),
            "set" => sets.extend(rest.split_once(" = ").map(|(f, _)| f)),
            _ => {}
        }
    }
    for recipe in recipes(skill.id, false) {
        let go: Vec<Concept> = recipe
            .iter()
            .filter_map(|p| if let Go(c) = p { Some(*c) } else { None })
            .collect();
        let fields: Vec<Concept> = recipe
            .iter()
            .filter_map(|p| if let Field(c, _) = p { Some(*c) } else { None })
            .collect();
        if go.is_empty() || go.len() != acts.len() || fields.len() != sets.len() {
            continue;
        }
        let pairs = || go.iter().zip(&acts).chain(fields.iter().zip(&sets));
        // Подпись уже известна как другое понятие: шаги способа идут не в порядке рецепта, и
        // остальные пары тоже неверны.
        if pairs().any(|(c, label)| !lex.is(c, label) && lex.concept_of(label).is_some()) {
            continue;
        }
        let known = |label: &str| map.nodes.iter().any(|n| &*n.name == label);
        for (c, label) in pairs() {
            if known(label) {
                lex.learn(c, label)?;
            }
        }
        break;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
