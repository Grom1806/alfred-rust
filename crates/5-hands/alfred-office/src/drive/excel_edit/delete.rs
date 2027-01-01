//! Удаление столбцов и строк с листа хозяина.

use super::super::excel::Sheet;
use super::super::excel_backup::{self, Step};
use super::super::excel_shape::blocks;
use super::super::sheet_map::read_cells;
use super::super::{Com, Res, Session, Val};
use super::{Shown, Wanted, has_text, letters, refuse};
use crate::ops::FilterRule;

impl<O: Clone> Sheet<O> {
    /// Удалить можно только то, что возврат поставит на место целиком: на листе одна таблица,
    /// нет чужих диаграмм, и другие листы и имена на него не ссылаются.
    pub(in crate::drive) fn removable<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let area = excel_backup::area(s, &self.sheet)?;
        if blocks(&read_cells(s, &self.sheet, area)?).len() > 1 {
            return Err(refuse("не удаляю: на листе несколько таблиц"));
        }
        // Таблица Excel хозяина: ссылки вида `Таблица1[Цена]` имени листа не называют.
        #[allow(clippy::cast_precision_loss)]
        let ours = |n: usize| n as f64;
        let lists = s.obj(&self.sheet, "ListObjects", &[])?;
        if s.number(&lists, "Count")? > ours(self.added.lists.len()) {
            return Err(refuse(
                "не удаляю: на листе таблица Excel, ссылки на неё вернуть было бы нечем",
            ));
        }
        // Диаграммы, картинки и фигуры.
        let shapes = s.obj(&self.sheet, "Shapes", &[])?;
        if s.number(&shapes, "Count")? > ours(self.added.charts.len()) {
            return Err(refuse(
                "не удаляю: на листе диаграммы или картинки, вернуть их было бы нечем",
            ));
        }
        let name = s.text(&self.sheet, "Name")?;
        let quoted = name.replace('\'', "''");
        let marks = [format!("{name}!"), format!("{quoted}'!")];
        let refers = |text: &str| marks.iter().any(|m| text.contains(m.as_str()));
        let tied = || refuse("не удаляю: на этот лист ссылаются другие листы или имена");
        let book = s.obj(&self.sheet, "Parent", &[])?;
        let charts = s.obj(&book, "Charts", &[])?;
        if s.number(&charts, "Count")? > 0.0 {
            return Err(tied());
        }
        let names = s.obj(&book, "Names", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&names, "Count")? as i32;
        // Больше не просмотрим: значит, не знаем.
        if count > 200 {
            return Err(tied());
        }
        for i in 1..=count {
            let one = s.obj(&names, "Item", &[Val::Int(i)])?;
            if refers(&s.text(&one, "RefersTo")?) {
                return Err(tied());
            }
        }
        let sheets = s.obj(&book, "Worksheets", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&sheets, "Count")? as i32;
        for i in 1..=count {
            let other = s.obj(&sheets, "Item", &[Val::Int(i)])?;
            if s.text(&other, "Name")? == name {
                continue;
            }
            // Диаграмма другого листа может брать данные отсюда.
            let drawn = s.obj(&other, "ChartObjects", &[])?;
            let used = s.obj(&other, "UsedRange", &[])?;
            let found = s.number(&drawn, "Count")? > 0.0
                || s.grid(&used, "Formula")?
                    .iter()
                    .flatten()
                    .any(|v| matches!(v, Val::Str(f) if f.starts_with('=') && refers(f)));
            if found {
                return Err(tied());
            }
        }
        Ok(())
    }

    fn delete<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        collection: &'static str,
        span: String,
    ) -> Res<()> {
        s.delete_lines(&self.sheet, collection, &span)?;
        self.added.steps.push(Step::Deleted(collection, span));
        self.reread(s);
        Ok(())
    }

    pub(in crate::drive) fn delete_column<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        column: &str,
    ) -> Res<()> {
        self.removable(s)?;
        let (_, at) = self.located(s, column)?;
        let at = letters(at);
        self.delete(s, "Columns", format!("{at}:{at}"))
    }

    pub(in crate::drive) fn delete_rows<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        row: u32,
        count: u32,
    ) -> Res<()> {
        self.removable(s)?;
        let table = self.read_table(s, std::iter::empty())?;
        if row <= table.top {
            return Err(refuse("не удаляю шапку таблицы"));
        }
        self.delete(s, "Rows", format!("{row}:{}", row + count - 1))
    }

    /// Удалить все строки таблицы, где столбец подходит под условие: строки находит код.
    pub(in crate::drive) fn delete_where<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        column: &str,
        rule: FilterRule,
        value: Option<&str>,
    ) -> Res<()> {
        self.removable(s)?;
        let (table, at) = self.located(s, column)?;
        if table.last <= table.top {
            return Err(refuse("подходящих строк нет"));
        }
        let wanted = Wanted::new(rule, value)?;
        let letters = letters(at);
        let address = format!("{letters}{}:{letters}{}", table.top + 1, table.last);
        let data = self.range(s, &address)?;
        // Один формат на весь столбец — одна проверка; разные читаются по ячейкам.
        let shared = match s.call(&data, "NumberFormat", &[])? {
            Val::Str(format) => Some(Shown::of(&format)),
            _ => None,
        };
        // Ошибки (#Н/Д) приходят пустыми значениями: пуста только ячейка и без формулы.
        let written = if rule == FilterRule::Empty {
            s.grid(&data, "Formula")?
        } else {
            Vec::new()
        };
        let mut rows = Vec::new();
        for (i, (row, line)) in (table.top + 1..).zip(s.grid(&data, "Value2")?).enumerate() {
            let cell = line.first();
            let formula = written.get(i).and_then(|line| line.first());
            let blank = matches!(formula, Some(Val::Empty | Val::Str(_))) && !has_text(formula);
            if rule == FilterRule::Empty && !blank {
                continue;
            }
            let shown = match (shared, cell) {
                (Some(shown), _) => shown,
                (None, Some(Val::Num(_) | Val::Int(_))) => {
                    let one = self.range(s, &format!("{letters}{row}"))?;
                    Shown::of(&s.text(&one, "NumberFormat")?)
                }
                _ => Shown::Plain,
            };
            if wanted.matches(cell, shown)? {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            return Err(refuse("подходящих строк нет"));
        }
        self.delete_these(s, &rows)
    }

    /// Удалить строки листа с этими номерами по возрастанию.
    pub(in crate::drive) fn delete_these<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        rows: &[u32],
    ) -> Res<()> {
        // Подряд идущие уходят одним куском, куски снизу вверх: номера выше не сдвигаются.
        let runs: Vec<(u32, u32)> = rows
            .chunk_by(|a, b| a + 1 == *b)
            .filter_map(|run| Some((*run.first()?, *run.last()?)))
            .collect();
        // «Стоп» внутри одной операции не слышен: долгую не начинаем.
        if runs.len() > MAX_RUNS {
            return Err(refuse(
                "не удаляю: нужные строки слишком разбросаны, сначала отсортируйте таблицу",
            ));
        }
        let done = runs.into_iter().rev().try_for_each(|(from, to)| {
            let span = format!("{from}:{to}");
            s.delete_lines(&self.sheet, "Rows", &span)?;
            self.added.steps.push(Step::Deleted("Rows", span));
            Ok(())
        });
        self.reread(s);
        done
    }
}

/// Больше кусков за одно удаление не берём.
const MAX_RUNS: usize = 300;
