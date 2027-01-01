//! Учебные задания Excel: просьба и выдуманная таблица к ней, а верный итог считает код из
//! исходных данных, не тот мозг, который делает дело.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Expect, Record};
use crate::ops::Op;

/// Дело по карте листа: ответ мозга или выученный приём. `None` — ответа нет.
pub type Solve = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Круг проверки сделанного, как в работе хозяина: лист до и сейчас.
#[derive(Debug, Clone, Copy)]
pub struct Round<'a> {
    /// Карта листа до дела.
    pub before: &'a str,
    /// Первый ответ мозга.
    pub first: &'a str,
    /// Карта листа сейчас.
    pub now: &'a str,
    /// Сколько операций первого ответа не вышло.
    pub failed: usize,
    /// Номер круга с нуля.
    pub number: usize,
}

/// Что мозг сказал о готовом листе.
#[derive(Debug, Clone)]
pub enum Seen {
    /// Всё, как просили.
    Fine,
    /// Дослал исправления.
    Fix(Vec<Op>),
    /// Не проверил: причина. Это не «всё, как просили».
    Unknown(String),
}

/// Взгляд мозга на готовый лист.
pub type Again = Arc<dyn Fn(Round<'_>) -> Seen + Send + Sync>;

/// Одно задание.
#[derive(Debug, Clone)]
pub struct Task {
    /// Слова просьбы.
    pub request: String,
    record: Record,
}

impl Task {
    /// Имя вида задания для отчёта.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.record.name
    }
}

/// Задания экзамена из файла `{"tasks":[{"name","request","rows","formats"}]}`: просьба и таблица к
/// ней. Верный итог в файле не пишется, готовую таблицу сверяют отдельно по копии.
///
/// # Errors
/// Что не так в файле.
pub fn exam(json: &str) -> Result<Vec<Task>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Given {
        name: String,
        request: String,
        rows: Vec<Vec<Value>>,
        #[serde(default)]
        formats: BTreeMap<String, String>,
        /// Просьба прямо велит удалять.
        #[serde(default)]
        may_delete: bool,
    }
    #[derive(Deserialize)]
    struct File {
        tasks: Vec<Given>,
    }
    let file: File = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let tasks = file.tasks.into_iter().map(|given| Task {
        request: given.request,
        record: Record {
            name: given.name,
            rows: given.rows,
            formats: given.formats,
            reply: Value::Null,
            skip: None,
            may_delete: given.may_delete,
            expect: Expect::default(),
        },
    });
    Ok(tasks.collect())
}

/// Задание и тот, кто его делает.
#[derive(Clone)]
pub struct Lesson {
    pub(super) record: Record,
    pub(super) solve: Solve,
    /// Экзамен: сделанное сверяется кругами, а таблица остаётся копией.
    pub(super) again: Option<Again>,
    /// Сколько заняли сами операции, мс.
    pub(super) spent: Arc<AtomicU64>,
}

impl std::fmt::Debug for Lesson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lesson")
            .field("name", &self.record.name)
            .finish_non_exhaustive()
    }
}

impl Lesson {
    /// Задание с решающим.
    #[must_use]
    pub fn new(task: Task, solve: Solve) -> Self {
        Self {
            record: task.record,
            solve,
            again: None,
            spent: Arc::default(),
        }
    }

    /// Трудное задание: после первого ответа круги исправлений, срок больше, таблица копией.
    #[must_use]
    pub fn with_rounds(mut self, again: Again) -> Self {
        self.again = Some(again);
        self
    }

    /// Время самих операций после прогона, без ответа и запуска программы.
    #[must_use]
    pub fn spent(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.spent)
    }
}

/// Сколько видов заданий.
pub const KINDS: u64 = 13;

const ITEMS: [&str; 12] = [
    "Стол",
    "Стул",
    "Шкаф",
    "Лампа",
    "Ковёр",
    "Полка",
    "Диван",
    "Кресло",
    "Тумба",
    "Зеркало",
    "Вешалка",
    "Комод",
];
const GROUPS: [&str; 3] = ["Склад", "Офис", "Сад"];
const PRICES: [&str; 3] = ["Цена", "Стоимость", "Тариф"];
const COUNTS: [&str; 3] = ["Кол-во", "Штук", "Заказано"];

/// Повторимый разброс: одно зерно даёт одно задание.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (x ^ (x >> 31)) % below.max(1)
    }

    /// Разные числа: у сортировки и порогов один верный ответ.
    fn distinct(&mut self, n: usize, from: u64, span: u64) -> Vec<u64> {
        let mut found = Vec::with_capacity(n);
        while found.len() < n {
            let x = from + self.next(span);
            if !found.contains(&x) {
                found.push(x);
            }
        }
        found
    }
}

fn letter(column: usize) -> char {
    char::from(b'A' + u8::try_from(column).unwrap_or(0))
}

/// Задание вида `kind` (по кругу из [`KINDS`]) с таблицей по зерну `seed`: названия, порядок
/// столбцов и число строк у разных зёрен разные.
#[must_use]
pub fn task(kind: u64, seed: u64) -> Task {
    let mut dice = Dice(seed.wrapping_mul(KINDS).wrapping_add(kind % KINDS));
    let price = PRICES[usize::try_from(dice.next(3)).unwrap_or(0)];
    let count = COUNTS[usize::try_from(dice.next(3)).unwrap_or(0)];
    let rows = 5 + usize::try_from(dice.next(5)).unwrap_or(0);
    let skip = usize::try_from(dice.next(12)).unwrap_or(0);
    let names: Vec<&str> = (0..rows).map(|i| ITEMS[(skip + i) % ITEMS.len()]).collect();
    let prices = dice.distinct(rows, 100, 900);
    let counts = dice.distinct(rows, 2, 40);
    let price_first = dice.next(2) == 0;
    let (b, c) = if price_first {
        ((price, &prices), (count, &counts))
    } else {
        ((count, &counts), (price, &prices))
    };
    let price_at = if price_first { 1 } else { 2 };
    let dated = kind % KINDS == 6;
    let days = dice.distinct(rows, 1, 300);
    let mut formats = BTreeMap::new();
    let mut table = vec![vec![json!("Товар"), json!(b.0), json!(c.0)]];
    for i in 0..rows {
        table.push(vec![json!(names[i]), json!(b.1[i]), json!(c.1[i])]);
    }
    if dated {
        // Даты вместо первого числового столбца: число дня года, а не слова.
        table[0][1] = json!("Дата");
        for (i, row) in table.iter_mut().skip(1).enumerate() {
            row[1] = json!(format!("=DATE(2026,1,{})", days[i]));
        }
        formats.insert(format!("B2:B{}", rows + 1), "dd.mm.yyyy".to_owned());
    }
    let grouped = kind % KINDS == 10;
    let groups: Vec<&str> = (0..rows)
        .map(|i| GROUPS[(skip + i) % GROUPS.len()])
        .collect();
    if grouped {
        // Вместо второго числового столбца — отдел.
        let at = 3 - price_at;
        table[0][at] = json!("Отдел");
        for (i, row) in table.iter_mut().skip(1).enumerate() {
            row[at] = json!(groups[i]);
        }
    }
    let mut expect = Expect::default();
    let mut put = |at: String, value: Value| {
        expect.cells.insert(at, value);
    };
    let (name, request) = match kind % KINDS {
        down @ (0 | 1) => {
            let mut order: Vec<usize> = (0..rows).collect();
            order.sort_by_key(|&i| prices[i]);
            if down == 0 {
                order.reverse();
            }
            for (row, &i) in order.iter().enumerate() {
                put(format!("A{}", row + 2), json!(names[i]));
                put(format!("{}{}", letter(price_at), row + 2), json!(prices[i]));
            }
            let way = if down == 0 {
                "убыванию"
            } else {
                "возрастанию"
            };
            (
                "сортировка",
                format!("Отсортируй по столбцу {price} по {way}"),
            )
        }
        2 => {
            put("D1".to_owned(), json!("Сумма"));
            for i in 0..rows {
                put(format!("D{}", i + 2), json!(prices[i] * counts[i]));
            }
            (
                "столбец суммы",
                format!("Добавь столбец Сумма: {price} на {count}"),
            )
        }
        3 => {
            let at = format!("{}{}", letter(price_at), rows + 2);
            put(at, json!(prices.iter().sum::<u64>()));
            ("итог", format!("Добавь внизу итог по столбцу {price}"))
        }
        6 => {
            let mut order: Vec<usize> = (0..rows).collect();
            order.sort_by_key(|&i| days[i]);
            for (row, &i) in order.iter().enumerate() {
                put(format!("A{}", row + 2), json!(names[i]));
            }
            (
                "даты",
                "Отсортируй по столбцу Дата по возрастанию".to_owned(),
            )
        }
        8 => {
            let mut order: Vec<usize> = (0..rows).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(prices[i]));
            for (row, &i) in order.iter().enumerate() {
                put(format!("A{}", row + 2), json!(names[i]));
            }
            (
                "другие слова",
                format!("Расставь по {price} от большего к меньшему"),
            )
        }
        9 => {
            expect.charts = Some(1);
            let column = letter(price_at);
            expect.series = Some(format!("${column}$2:${column}${}", rows + 1));
            ("диаграмма", format!("Построй диаграмму по столбцу {price}"))
        }
        10 => {
            let mut wanted = Vec::new();
            for group in GROUPS {
                let sum: u64 = (0..rows)
                    .filter(|&i| groups[i] == group)
                    .map(|i| prices[i])
                    .sum();
                wanted.extend([json!(group), json!(sum)]);
            }
            expect.contains.insert("Итоги".to_owned(), wanted);
            (
                "сводка",
                format!("Сделай сводку по отделам с суммой столбца {price} на новом листе Итоги"),
            )
        }
        11 => {
            let mut sorted = prices.clone();
            sorted.sort_unstable();
            let limit = sorted[rows / 2];
            for (i, price) in prices.iter().enumerate() {
                let at = format!("{}{}", letter(price_at), i + 2);
                expect.painted.insert(at, *price > limit);
            }
            (
                "цвет по условию",
                format!("Залей красным ячейки столбца {price}, где больше {limit}"),
            )
        }
        12 => {
            let mut order: Vec<usize> = (0..rows).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(prices[i]));
            put("D1".to_owned(), json!("Сумма"));
            for (row, &i) in order.iter().enumerate() {
                put(format!("A{}", row + 2), json!(names[i]));
                put(format!("D{}", row + 2), json!(prices[i] * counts[i]));
            }
            (
                "два дела",
                format!(
                    "Отсортируй по столбцу {price} по убыванию и добавь столбец Сумма: {price} на {count}"
                ),
            )
        }
        filter => {
            let mut sorted = prices.clone();
            sorted.sort_unstable();
            let limit = sorted[rows / 2];
            // Что прячется: при «меньше» всё не меньше порога, при «кроме» всё больше него.
            let hides = |price: u64| match filter {
                5 => price >= limit,
                7 => price > limit,
                _ => price <= limit,
            };
            expect.hidden = (0..rows)
                .filter(|&i| hides(prices[i]))
                .filter_map(|i| u32::try_from(i + 2).ok())
                .collect();
            match filter {
                5 => (
                    "отбор меньше",
                    format!("Покажи только строки, где {price} меньше {limit}"),
                ),
                7 => (
                    "кроме",
                    format!("Покажи все строки, кроме тех, где {price} больше {limit}"),
                ),
                _ => (
                    "отбор",
                    format!("Покажи только строки, где {price} больше {limit}"),
                ),
            }
        }
    };
    Task {
        request,
        record: Record {
            name: name.to_owned(),
            rows: table,
            formats,
            reply: Value::Null,
            skip: None,
            may_delete: false,
            expect,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_gives_one_task_and_another_seed_another_table() {
        for kind in 0..KINDS {
            assert_eq!(task(kind, 7).record.rows, task(kind, 7).record.rows);
            assert_ne!(task(kind, 7).record.rows, task(kind, 8).record.rows);
            let expect = task(kind, 7).record.expect;
            assert!(
                !expect.cells.is_empty()
                    || !expect.hidden.is_empty()
                    || !expect.contains.is_empty()
                    || !expect.painted.is_empty()
                    || expect.charts.is_some()
            );
        }
    }
}
