//! Таблица по группам: сводка на новом листе и отдельный лист на каждое значение столбца.
//! Данные хозяина только читаются; новые листы записаны за заданием, «верни как было» их уберёт.

use super::excel::Sheet;
use super::excel_backup::{self, Step};
use super::excel_data::{Table, missing};
use super::excel_edit::{letters, refuse};
use super::excel_shape::shown_value;
use super::{Com, ComError, Res, Session, Val};

mod cross;
mod period;
mod summary;
pub(super) use summary::Wish;

/// Больше листов из одной таблицы не делаем.
const MAX_SHEETS: usize = 20;
/// Больше строк в сводке не пишем: каждая ячейка — обращение к Excel.
const MAX_GROUPS: usize = 200;
/// Больше кусков со всех листов вместе не удаляем: «стоп» внутри операции не слышен.
const MAX_CUTS: usize = 400;
/// Куда попадают строки без значения: молча терять их нельзя.
const NO_VALUE: &str = "Без значения";

/// Одно значение столбца: как написано впервые и какие строки (от нуля).
struct Group<O> {
    value: Val<O>,
    text: String,
    rows: Vec<usize>,
}

impl<O: Clone> Group<O> {
    /// Значение для ячейки сводки: слова остаются словами, числа и даты числами.
    fn written(&self) -> Val<O> {
        match &self.value {
            Val::Str(t) => exact(t),
            other => other.clone(),
        }
    }
}

impl<O> Group<O> {
    fn number(&self) -> Option<f64> {
        match &self.value {
            Val::Num(n) => Some(*n),
            Val::Int(n) => Some(f64::from(*n)),
            _ => None,
        }
    }
}

/// Апостроф всегда: без него «007» стало бы числом, а «1/2» датой.
fn exact<O>(text: &str) -> Val<O> {
    Val::Str(format!("'{text}"))
}

/// Одинаковые значения столбца по порядку. Пустые не в счёт, регистр не важен, как и в Excel.
fn groups<O>(values: &[Vec<Val<O>>]) -> Vec<Group<O>>
where
    Val<O>: Clone,
{
    let mut found: Vec<Group<O>> = Vec::new();
    for (i, value) in values.iter().enumerate() {
        let Some(value) = value.first() else { continue };
        let text = match value {
            Val::Bool(yes) => if *yes { "Да" } else { "Нет" }.to_owned(),
            other => shown_value(other),
        };
        if text.trim().is_empty() {
            continue;
        }
        let same = text.to_lowercase();
        match found.iter_mut().find(|g| g.text.to_lowercase() == same) {
            Some(group) => group.rows.push(i),
            None => found.push(Group {
                value: value.clone(),
                text,
                rows: vec![i],
            }),
        }
    }
    found
}

/// Строки, которых нет ни в одной группе: пусто или ошибка вместо значения.
fn without_value<O>(found: &[Group<O>], count: usize) -> Vec<usize> {
    (0..count)
        .filter(|i| !found.iter().any(|g| g.rows.contains(i)))
        .collect()
}

/// Имя листа из значения: без запрещённых знаков и не длиннее 31.
fn sheet_name(text: &str) -> Option<String> {
    let clean: String = text
        .chars()
        .map(|c| match c {
            '[' | ']' | ':' | '*' | '?' | '/' | '\\' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(31)
        .collect();
    let clean = clean.trim().trim_matches('\'').trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

/// Куски строк от `count` подряд, которых нет в `keep`: снизу вверх, номера выше не сдвигаются.
fn others(keep: &[usize], count: usize) -> Vec<(usize, usize)> {
    let rest: Vec<usize> = (0..count).filter(|i| !keep.contains(i)).collect();
    let mut runs: Vec<(usize, usize)> = rest
        .chunk_by(|a, b| a + 1 == *b)
        .filter_map(|run| Some((*run.first()?, *run.last()?)))
        .collect();
    runs.reverse();
    runs
}

/// Числа столбца, которые есть смысл складывать: не порядковые номера 1, 2, 3.
fn summable<O>(values: &[Vec<Val<O>>]) -> bool {
    let mut numbers = Vec::new();
    for value in values.iter().filter_map(|line| line.first()) {
        match value {
            Val::Num(n) => numbers.push(*n),
            Val::Int(i) => numbers.push(f64::from(*i)),
            Val::Empty => {}
            Val::Str(t) if t.trim().is_empty() => {}
            _ => return false,
        }
    }
    let counted = numbers.len() > 2 && numbers.windows(2).all(|w| (w[1] - w[0] - 1.0).abs() < 1e-9);
    !numbers.is_empty() && !counted
}

impl<O: Clone> Sheet<O> {
    /// Таблица со столбцом `by`, номер столбца и его значения по строкам данных.
    #[allow(clippy::type_complexity)]
    fn grouped<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        by: &str,
    ) -> Res<(Table, u32, Vec<Vec<Val<O>>>)> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let table = self.read_table(s, std::iter::once(by))?;
        let at = table
            .column(by)
            .ok_or_else(|| ComError::Failed(missing(by)))?;
        if table.last <= table.top {
            return Err(refuse("в таблице нет строк"));
        }
        let values = s.grid(&self.data(s, &table, at)?, "Value2")?;
        Ok((table, at, values))
    }

    /// Книга считает дни от 1900 года; в старых книгах с Mac счёт другой, и даты съехали бы.
    pub(super) fn usual_days<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<()> {
        let book = s.obj(&self.sheet, "Parent", &[])?;
        if matches!(s.call(&book, "Date1904", &[])?, Val::Bool(true)) {
            return Err(refuse("в книге счёт дат от 1904 года"));
        }
        Ok(())
    }

    /// Ячейки данных одного столбца.
    fn data<C: Com<Obj = O>>(&self, s: &Session<'_, C>, table: &Table, column: u32) -> Res<O> {
        let at = letters(column);
        self.range(s, &format!("{at}{}:{at}{}", table.top + 1, table.last))
    }

    /// По листу на каждое значение столбца: копия листа, где остались только его строки.
    pub(super) fn split_sheets<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        by: &str,
    ) -> Res<()> {
        // При отборе Excel удаляет только видимые строки: на листах осталось бы лишнее.
        if matches!(s.call(&self.sheet, "FilterMode", &[]), Ok(Val::Bool(true)))
            || s.list_filtered(&self.sheet)?
        {
            return Err(refuse("сначала снимите отбор строк"));
        }
        let (table, _, values) = self.grouped(s, by)?;
        let mut found = groups(&values);
        if found.is_empty() {
            return Err(refuse("в этом столбце нет значений"));
        }
        let rest = without_value(&found, values.len());
        if !rest.is_empty() {
            found.push(Group {
                value: Val::Empty,
                text: NO_VALUE.to_owned(),
                rows: rest,
            });
        }
        let cuts: Vec<Vec<(usize, usize)>> = found
            .iter()
            .map(|group| others(&group.rows, values.len()))
            .collect();
        if found.len() > MAX_SHEETS || cuts.iter().map(Vec::len).sum::<usize>() > MAX_CUTS {
            return Err(refuse("слишком много групп, листов вышло бы чересчур"));
        }
        // Копия встаёт сразу за листом: с конца, чтобы порядок листов был как в таблице.
        let done = found
            .iter()
            .zip(cuts)
            .rev()
            .try_for_each(|(group, cuts)| self.part(s, &table, group, cuts));
        // Лист хозяина возвращается вперёд и после сбоя.
        let back = s.call(&self.sheet, "Activate", &[]).map(|_| ());
        done.and(back)
    }

    /// Копия листа, где остались только строки одной группы.
    fn part<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        table: &Table,
        group: &Group<O>,
        cuts: Vec<(usize, usize)>,
    ) -> Res<()> {
        let copy = self.copied(s, None)?;
        if let Some(name) = sheet_name(&group.text) {
            self.name_sheet(s, &copy, &name);
        }
        let row = |i: usize| table.top + 1 + u32::try_from(i).unwrap_or(0);
        let done = cuts.into_iter().try_for_each(|(from, to)| {
            s.delete_own_lines(&copy, "Rows", &format!("{}:{}", row(from), row(to)))
        });
        // Метка снимается после наших правок: иначе лист сочли бы изменённым хозяином.
        self.remember_sheet(s, &copy)?;
        done
    }

    /// Имя нового листа. Занято — с цифрой, и хозяину об этом говорится.
    fn name_sheet<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, sheet: &O, name: &str) {
        let named = |name: &str| s.put(sheet, "Name", Val::Str(name.to_owned())).is_ok();
        if named(name) {
            return;
        }
        self.added.other_name = true;
        let short: String = name.chars().take(29).collect();
        let _ = (2..=9).any(|n| named(&format!("{short} {n}")));
    }

    /// Формат данных столбца; разный по строкам — обычный.
    fn format_of<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        table: &Table,
        column: u32,
    ) -> Res<String> {
        let format = s.text(&self.data(s, table, column)?, "NumberFormat");
        Ok(format
            .ok()
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "General".to_owned()))
    }

    /// Имя и отпечаток последнего своего листа: «верни как было» уберёт его, только если хозяин
    /// в нём ничего не менял.
    fn remember_sheet<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, sheet: &O) -> Res<()> {
        let now = (s.text(sheet, "Name")?, excel_backup::mark(s, sheet)?);
        if let Some(last) = self.added.copies.last_mut() {
            *last = now;
        }
        Ok(())
    }

    /// Новый пустой лист сразу за листом `after`, записанный за заданием.
    pub(super) fn fresh_sheet<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        after: O,
        name: &str,
    ) -> Res<O> {
        let book = s.obj(&self.sheet, "Parent", &[])?;
        let sheets = s.obj(&book, "Worksheets", &[])?;
        let sheet = s.obj(&sheets, "Add", &[Val::Missing, Val::Obj(after)])?;
        self.added.copies.push((s.text(&sheet, "Name")?, 0));
        self.name_sheet(s, &sheet, name);
        Ok(sheet)
    }

    /// Спрятать или вернуть столбец: данные остаются на месте.
    pub(super) fn hide_column<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        column: &str,
        show: bool,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let table = self.read_table(s, std::iter::once(column))?;
        let at = table
            .column(column)
            .ok_or_else(|| ComError::Failed(missing(column)))?;
        let span = format!("{0}:{0}", letters(at));
        let lines = s.obj(&self.sheet, "Columns", &[Val::Str(span.clone())])?;
        let was = matches!(s.call(&lines, "Hidden", &[])?, Val::Bool(true));
        if was != show {
            return Ok(());
        }
        s.put(&lines, "Hidden", Val::Bool(!show))?;
        self.added.steps.push(Step::Hidden(span, was));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(texts: &[&str]) -> Vec<Vec<Val<()>>> {
        texts
            .iter()
            .map(|t| {
                vec![match t.parse::<f64>() {
                    Ok(n) => Val::Num(n),
                    Err(_) if t.is_empty() => Val::Empty,
                    Err(_) => Val::Str((*t).to_owned()),
                }]
            })
            .collect()
    }

    #[test]
    fn rows_are_grouped_and_the_rest_is_cut_from_below() {
        let found = groups(&column(&["Тула", "Пермь", "", "тула", "Пермь"]));
        let names: Vec<_> = found
            .iter()
            .map(|g| (g.text.as_str(), g.rows.clone()))
            .collect();
        assert_eq!(names, [("Тула", vec![0, 3]), ("Пермь", vec![1, 4])]);
        // Пустые строки уходят со всех листов, последние — первыми.
        assert_eq!(others(&[0, 3], 5), [(4, 4), (1, 2)]);
        assert_eq!(others(&[0, 1], 2), []);
        assert_eq!(
            sheet_name("Q1/2026: 'план'").as_deref(),
            Some("Q1 2026  'план")
        );
        assert_eq!(sheet_name("//"), None);
        assert!(summable(&column(&["80", "", "1240"])));
        assert!(!summable(&column(&["1", "2", "3"])));
        assert!(!summable(&column(&["5", "нет"])));
    }
}
