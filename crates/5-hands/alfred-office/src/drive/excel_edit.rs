//! Правки того, что уже лежит на листе хозяина: значения на месте, отбор, перестановка и
//! удаление столбцов и строк, имя листа. Копия снята до них ([`super::excel_backup`]).

use super::excel::{Sheet, put_formula};
use super::excel_backup::{self, Step};
use super::excel_data::{Table, missing};
use super::{Com, ComError, Res, Session, Val, literal};
use crate::ops::{FilterRule, address, cell_ref};

mod condition;
mod delete;
mod view;
pub(super) use condition::Shown;
use condition::Wanted;

pub(super) fn refuse(why: &str) -> ComError {
    ComError::Failed(why.to_owned())
}

pub(super) fn letters(column: u32) -> String {
    address(column, 1).trim_end_matches('1').to_owned()
}

impl<O: Clone> Sheet<O> {
    /// Таблица хозяина, в которой есть столбец `name`, и номер этого столбца.
    fn located<C: Com<Obj = O>>(&self, s: &Session<'_, C>, name: &str) -> Res<(Table, u32)> {
        let table = self.read_table(s, std::iter::once(name))?;
        let column = table
            .column(name)
            .ok_or_else(|| ComError::Failed(missing(name)))?;
        Ok((table, column))
    }

    /// Лист перестроен: всё ниже и правее уехало, таблицу разбираем заново.
    fn reread<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>) {
        self.table = Some(
            self.read_table(s, std::iter::empty())
                .map_err(|e| e.to_string()),
        );
    }

    /// Свободный пустой столбец правее всего занятого.
    fn spare<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<u32> {
        let used = excel_backup::area(s, &self.sheet)?;
        // Через столбец: соседнюю запись таблица Excel втянула бы в себя.
        Ok(used.left + used.cols + 1)
    }

    /// Формулу на языке Excel хозяина: условное форматирование понимает только такую.
    pub(super) fn localized<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        formula: &str,
    ) -> Res<String> {
        let spare = self.range(s, &address(self.spare(s)?, 1))?;
        s.put(&spare, "Formula", Val::Str(literal(formula)))?;
        let local = s.text(&spare, "FormulaLocal");
        s.call(&spare, "Clear", &[])?;
        local
    }

    /// «=10.5» на языке хозяина; целое от языка не зависит.
    pub(super) fn number_text<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        value: f64,
    ) -> Res<String> {
        let formula = format!("={value}");
        if value.fract() == 0.0 {
            return Ok(formula);
        }
        self.localized(s, &formula)
    }

    /// Новые значения считает сам Excel в свободном месте, затем они встают на место старых.
    pub(super) fn change<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        range: &str,
        formula: &str,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let (a, b) = range.split_once(':').unwrap_or((range, range));
        let at = |x: &str| cell_ref(x).ok_or_else(|| refuse("адрес"));
        let ((left, top), (right, bottom)) = (at(a)?, at(b)?);
        let target = self.range(s, range)?;
        let formulas = s.grid(&target, "Formula")?;
        // Молча пропустить их значило бы сказать «сделал», ничего не исправив.
        let counted = |v: &Val<O>| matches!(v, Val::Str(f) if f.starts_with('='));
        if !reads(formula, a) && formulas.iter().flatten().any(counted) {
            return Err(refuse(
                "здесь формулы: исправить их можно только fill с replace:true",
            ));
        }
        let old = s.grid(&target, "Value2")?;
        let spare = self.spare(s)?;
        let helper = self.range(
            s,
            &format!(
                "{}:{}",
                address(spare, top),
                address(spare + right.saturating_sub(left), bottom)
            ),
        )?;
        put_formula(s, &helper, formula)?;
        let new = s.grid(&helper, "Value2");
        s.call(&helper, "Clear", &[])?;
        let new = new?;
        let mut writes = Vec::new();
        let mut found = false;
        for (r, row) in (top..).zip(&old) {
            let i = (r - top) as usize;
            for (c, was) in (left..).zip(row) {
                let j = (c - left) as usize;
                let own = formulas.get(i).and_then(|l| l.get(j));
                let blank = matches!(was, Val::Empty) || matches!(was, Val::Str(t) if t.is_empty());
                // Формулы хозяина и пустые ячейки не трогаются.
                if blank || matches!(own, Some(Val::Str(f)) if f.starts_with('=')) {
                    continue;
                }
                let value = match new.get(i).and_then(|l| l.get(j)) {
                    Some(Val::Num(n)) => Val::Num(*n),
                    Some(Val::Int(n)) => Val::Int(*n),
                    Some(Val::Str(t)) => Val::Str(literal(t)),
                    // Подпись или шапка внутри диапазона остаётся как есть.
                    _ if matches!(was, Val::Str(_)) => continue,
                    _ => return Err(refuse("формула не посчиталась, значения не тронуты")),
                };
                found = true;
                // Неизменившееся не переписывается, а похожее на число остаётся текстом:
                // код «00123» не должен стать числом 123.
                let value = match (value, was) {
                    (Val::Str(new), Val::Str(old)) if new == *old => continue,
                    (Val::Num(new), Val::Num(old)) if new.to_bits() == old.to_bits() => continue,
                    (Val::Str(new), _) if new.trim().replace(',', ".").parse::<f64>().is_ok() => {
                        Val::Str(format!("'{new}"))
                    }
                    (value, _) => value,
                };
                writes.push((address(c, r), value));
            }
        }
        if !found {
            return Err(refuse("в этих ячейках нечего менять"));
        }
        for (at, value) in writes {
            let cell = self.range(s, &at)?;
            s.put(&cell, "Value2", value)?;
        }
        Ok(())
    }

    pub(super) fn filter<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        by: Option<(&str, &str)>,
        rule: FilterRule,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let on = |name: &str| matches!(s.call(&self.sheet, name, &[]), Ok(Val::Bool(true)));
        let theirs = !self.added.filtered
            && (on("AutoFilterMode") || on("FilterMode") || s.list_filtered(&self.sheet)?);
        let Some((column, value)) = by else {
            // Снять отбор просили прямо; что он был не наш, «верни как было» скажет честно.
            self.added.unfiltered |= theirs;
            return s.show_all(&self.sheet);
        };
        let (table, at) = self.located(s, column)?;
        // Отбор хозяина не заменяется: вернуть его условия было бы нечем.
        if theirs {
            return Err(refuse("на листе уже стоит ваш отбор"));
        }
        // Условие отбора Excel через автоматизацию читает по-американски: с запятой «746,5»
        // становится 7465. Дробная часть всегда после точки.
        let number = value.trim().replace(',', ".");
        let value = match number.parse::<f64>() {
            Ok(_) => number,
            // Подстановочные знаки в словах — это просто буквы.
            Err(_) => value
                .replace('~', "~~")
                .replace('*', "~*")
                .replace('?', "~?"),
        };
        let criteria = match rule {
            FilterRule::Equals => format!("={value}"),
            FilterRule::Greater => format!(">{value}"),
            FilterRule::Less => format!("<{value}"),
            FilterRule::AtLeast => format!(">={value}"),
            FilterRule::AtMost => format!("<={value}"),
            FilterRule::Contains => format!("=*{value}*"),
            FilterRule::Empty => "=".to_owned(),
        };
        let data = self.range(
            s,
            &format!(
                "{}:{}",
                address(table.left, table.top),
                address(table.right(), table.last)
            ),
        )?;
        let field = Val::Int(i32::try_from(at - table.left + 1).unwrap_or(1));
        // Отмечаем до вызова: сорвётся на полпути, а стрелки уже стоят.
        self.added.filtered = true;
        s.call(&data, "AutoFilter", &[field, Val::Str(criteria)])
            .map(|_| ())
    }

    pub(super) fn move_column<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        column: &str,
        before: Option<&str>,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let (table, from) = self.located(s, column)?;
        let to = match before {
            Some(name) => table
                .column(name)
                .ok_or_else(|| ComError::Failed(missing(name)))?,
            None => table.right() + 1,
        };
        if to == from || to == from + 1 {
            return Ok(());
        }
        let rows = (table.top, table.total.unwrap_or(table.last));
        s.shift_column(&self.sheet, rows, from, to)?;
        self.added.steps.push(Step::Moved {
            top: rows.0,
            bottom: rows.1,
            from,
            to,
        });
        self.reread(s);
        Ok(())
    }
}

/// Есть ли в формуле ссылка на саму ячейку `at`.
fn reads(formula: &str, at: &str) -> bool {
    let plain = formula.replace('$', "").to_uppercase();
    let at = at.to_uppercase();
    plain.match_indices(&at).any(|(i, _)| {
        let part = |c: char| c.is_ascii_alphanumeric();
        !plain[..i].ends_with(part) && !plain[i + at.len()..].starts_with(part)
    })
}

fn has_text<O>(cell: Option<&Val<O>>) -> bool {
    matches!(cell, Some(Val::Str(text)) if !text.trim().is_empty())
}
