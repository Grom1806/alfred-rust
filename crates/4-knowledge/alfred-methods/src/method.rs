//! Приём: операции, где вместо адресов, заголовков и чисел стоят роли.

mod bind;
mod learn;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) use bind::Roles;
pub use learn::learn;

use crate::phrase::Spot;
use crate::table::Kind;

/// Почему из удачного дела приём не вышел.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refuse {
    /// Хозяин забраковал ровно этот приём.
    Rejected,
    /// Ответ не разобрался, операций нет или их слишком много.
    Reply,
    /// Операция, которую вслепую не повторяют.
    Operation,
    /// Таблица из одной строки, с дырами или разобрана неверно: роли строк не различить.
    Table,
    /// Поле, которого приём не знает.
    Field,
    /// Значение ниоткуда не следует: возможно, пришло из самих данных.
    Unexplained,
    /// Значение объясняется двояко.
    Ambiguous,
    /// Число из просьбы ни на что не повлияло: приём повторил бы его неверно.
    Unused,
    /// В просьбе есть слово не о таблице: чьё-то имя или условие, которого нет в операциях.
    Word,
}

/// Почему приём не лёг на другую просьбу или таблицу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    /// Просьба другая.
    Request,
    /// Просьбу можно понять по-разному.
    Ambiguous,
    /// Столбец другого вида: числа там, где были слова.
    Kind,
    /// Под таблицей уже есть итоги или строки идут не так.
    Table,
    /// Подставленное значение не годится.
    Value,
}

/// Столбец по роли.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Col {
    /// Назван в просьбе; номер роли.
    Said(usize),
    /// Первый столбец таблицы.
    First,
    /// Последний столбец таблицы.
    Last,
    /// Столько столбцов правее таблицы.
    Next(u32),
    /// Очередной столбец повтора ([`Step::each`]).
    Each,
}

/// Строка по роли.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Row {
    Head,
    First,
    Last,
    /// Столько строк ниже таблицы.
    Below(u32),
}

/// Что сделать с числом просьбы, чтобы вышло число операции.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Turn {
    Same,
    /// 20 → 0.2.
    Share,
    /// 20 → 1.2.
    More,
    /// 20 → 0.8.
    Less,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct At {
    col: Col,
    row: Row,
    #[serde(default)]
    fixed_col: bool,
    #[serde(default)]
    fixed_row: bool,
}

/// Кусок строки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Piece {
    Raw(String),
    Cell(At),
    /// Шапка столбца как она есть в таблице.
    Title(Col),

    Number(usize, Turn),
    /// Свои слова хозяина; `true`: с большой буквы.
    Own(usize, bool),
}

/// Значение операции.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Node {
    Keep(Value),
    Text(Vec<Piece>),
    /// Число (не строка) из просьбы.
    Number(usize, Turn),
    /// Номер строки.
    Row(Row),
    List(Vec<Node>),
    /// Заголовки всех числовых столбцов.
    Numbers,
    /// Место правее таблицы, в пунктах.
    Beside,
    /// Диапазон диаграммы: подписи из первого столбца и столбец с этой ролью, с шапкой.
    Plot(usize),
}

/// Одна операция; `each`: повторить для каждого числового столбца.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Step {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    each: bool,
    fields: Vec<(String, Node)>,
}

impl Step {
    /// Важно ли этой операции, числа или слова в столбце с этой ролью. Спрятать, переставить и
    /// упорядочить можно любой.
    fn minds(&self, role: usize) -> bool {
        const ANY: [&str; 3] = ["hide_column", "move_column", "sort"];
        fn names(node: &Node, role: usize) -> bool {
            match node {
                Node::Text(pieces) => pieces.iter().any(|p| match p {
                    Piece::Title(c) => *c == Col::Said(role),
                    Piece::Cell(at) => at.col == Col::Said(role),
                    _ => false,
                }),
                Node::List(list) => list.iter().any(|n| names(n, role)),
                Node::Plot(n) => *n == role,
                _ => false,
            }
        }
        let any = self.fields.iter().any(|(name, node)| {
            name == "op"
                && matches!(node, Node::Keep(v) if v.as_str().is_some_and(|op| ANY.contains(&op)))
        });
        !any && self.fields.iter().any(|(_, node)| names(node, role))
    }
}

/// Приём, выведенный из одного удачного дела.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Method {
    pub(crate) spots: Vec<Spot>,
    /// Вид названных столбцов; `None`: приёму всё равно, что в столбце лежит.
    kinds: Vec<Option<Kind>>,
    steps: Vec<Step>,
    /// Валюта, которую приём ставит: в столбец с другой валютой он не идёт.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    money: Option<String>,
}

impl Method {
    /// Приём из чужого файла: те же запреты, что и при выводе своего.
    pub(crate) fn replayable(&self) -> bool {
        let op = |step: &Step| {
            step.fields.iter().find_map(|(name, node)| match node {
                Node::Keep(v) if name == "op" => v.as_str().map(str::to_owned),
                _ => None,
            })
        };
        let ops: Vec<Option<String>> = self.steps.iter().map(op).collect();
        ops.first()
            .is_some_and(|op| op.as_deref() == Some("on_sheet"))
            && ops
                .iter()
                .all(|op| op.as_deref().is_some_and(learn::allowed))
    }
}

#[cfg(test)]
mod tests;
