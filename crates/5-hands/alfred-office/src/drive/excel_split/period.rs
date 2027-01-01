//! Даты сводки по месяцам, кварталам и годам: строка сводки это начало срока.

use super::super::excel_edit::refuse;
use super::super::{Res, Val};
use super::Group;
use crate::calendar::{civil, serial};
use crate::ops::Period;

/// Столбец групп на листе хозяина и как в нём узнаётся группа.
pub(super) struct Key {
    pub(super) area: String,
    pub(super) period: Option<Period>,
}

impl Key {
    /// Условие для `SUMPRODUCT`: строка таблицы относится к группе из ячейки `cell`.
    pub(super) fn is(&self, cell: &str) -> String {
        let keys = &self.area;
        self.period.map_or_else(
            || format!("--({keys}={cell})"),
            |period| {
                let months = months(period);
                format!("({keys}>={cell})*({keys}<EDATE({cell},{months}))")
            },
        )
    }
}

const fn months(period: Period) -> i64 {
    match period {
        Period::Month => 1,
        Period::Quarter => 3,
        Period::Year => 12,
    }
}

/// Название столбца сводки.
pub(super) fn title(period: Option<Period>, header: &str) -> String {
    match period {
        None => header,
        Some(Period::Month) => "Месяц",
        Some(Period::Quarter) => "Квартал с",
        Some(Period::Year) => "Год",
    }
    .to_owned()
}

/// Вид начала срока: месяц словом, какой бы язык ни стоял у программы.
pub(super) const fn format(period: Period) -> &'static str {
    match period {
        Period::Month | Period::Quarter => "[$-419]mmmm yyyy",
        Period::Year => "yyyy",
    }
}

/// Даты столбца, заменённые началом их срока. Текст вместо даты в срок не попадёт: отказ.
pub(super) fn starts<O>(
    mut values: Vec<Vec<Val<O>>>,
    period: Option<Period>,
) -> Res<Vec<Vec<Val<O>>>> {
    let Some(period) = period else {
        return Ok(values);
    };
    for value in values.iter_mut().filter_map(|line| line.first_mut()) {
        let day = match value {
            Val::Num(n) => *n,
            Val::Int(n) => f64::from(*n),
            Val::Empty => continue,
            Val::Str(t) if t.trim().is_empty() => continue,
            _ => {
                return Err(refuse(
                    "в столбце дат есть текст: сначала clean этого столбца as date",
                ));
            }
        };
        let (year, month, _) = civil(day).ok_or_else(|| refuse("в этом столбце не даты"))?;
        let first = month - (month - 1) % months(period);
        *value = serial(year, first, 1).map_or(Val::Empty, Val::Num);
    }
    Ok(values)
}

/// Сроки по порядку времени, а не как встретились.
pub(super) fn in_time<O>(found: &mut [Group<O>]) {
    let day = |group: &Group<O>| group.number().unwrap_or(f64::MAX);
    found.sort_by(|a, b| day(a).total_cmp(&day(b)));
}
