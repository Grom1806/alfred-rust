//! Новые листы в книге хозяина: куда идёт операция, ссылки между листами, сверка и отделка.

use super::super::excel_backup::{self, named_sheet};
use super::super::{Com, ComError, Report, Res, Session, Val, literal};
use super::Sheet;
use crate::ops::{Cell, OPEN_SHEET, Op, on_sheets, safe_across_sheets, sheets_named};

/// Текст ячейки: формула с проверенными листами остаётся формулой, прочее похожее на неё словами.
pub(in crate::drive) fn written(text: &str) -> String {
    if !sheets_named(text).is_empty() && safe_across_sheets(text) {
        text.to_owned()
    } else {
        literal(text)
    }
}

/// Формула в диапазон. Через `Formula` Excel режет массивы внутри неё знаком `@`: `SMALL(IF(…))`
/// видит одну строку вместо столбца. Где он это сделал, формула пишется как набранная руками.
pub(in crate::drive) fn put_formula<C: Com>(
    s: &Session<'_, C>,
    range: &C::Obj,
    formula: &str,
) -> Res<()> {
    let text = written(formula);
    s.put(range, "Formula", Val::Str(text.clone()))?;
    if !text.starts_with('=') || !text.contains(':') {
        return Ok(());
    }
    // У старого Excel `Formula2` нет, там остаётся прежняя запись.
    let Ok(first) = s.item(range, "Cells", 1) else {
        return Ok(());
    };
    let cut = |t: &str| t.matches('@').count();
    if !s
        .text(&first, "Formula2")
        .is_ok_and(|now| cut(&now) > cut(&text))
    {
        return Ok(());
    }
    let whole = s.put(range, "Formula2", Val::Str(text.clone())).is_ok();
    // Ответ в несколько ячеек занял бы соседние, а упёршись в них, стал бы ошибкой.
    let single = matches!(s.call(range, "HasSpill", &[]), Ok(Val::Bool(false)))
        && !matches!(s.call(&first, "Value2", &[]), Ok(Val::Empty) | Err(_));
    if whole && single {
        return Ok(());
    }
    s.put(range, "Formula", Val::Str(text))
}

/// Номера операций, предназначенных не листу хозяина, даже если новый лист не вышел.
pub(in crate::drive) fn on_new_sheets(ops: &[Op]) -> Vec<usize> {
    let mut elsewhere = false;
    let mut found = Vec::new();
    for (at, op) in ops.iter().enumerate() {
        match op {
            Op::OnSheet {} => elsewhere = false,
            Op::NewSheet { .. } => elsewhere = true,
            _ if elsewhere && op.fits_own_sheet() => found.push(at),
            _ => {}
        }
    }
    found
}

/// Писало ли дело что-то на самом листе хозяина, а не только на новых.
pub(in crate::drive) fn wrote_here(ops: &[Op]) -> bool {
    if !ops.iter().any(|op| matches!(op, Op::NewSheet { .. })) {
        return true;
    }
    let elsewhere = on_new_sheets(ops);
    ops.iter().enumerate().any(|(at, op)| {
        let reads = matches!(
            op,
            Op::OnSheet {}
                | Op::NewSheet { .. }
                | Op::Summary { .. }
                | Op::SplitSheets { .. }
                | Op::CopySheet { .. }
        );
        !reads && !elsewhere.contains(&at)
    })
}

impl<O: Clone> Sheet<O> {
    /// Одна операция: на лист хозяина или на новый лист, который сейчас открыт.
    pub(in crate::drive) fn apply<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        op: &Op,
    ) -> Res<()> {
        // Вторая часть того же дела снова начинается с листа хозяина.
        if matches!(op, Op::OnSheet {}) {
            self.onto = None;
            self.lost = false;
        }
        // Новый лист не вышел: то, что ему предназначалось, на лист хозяина не ложится.
        if self.lost && op.fits_own_sheet() {
            return Err(ComError::Failed("новый лист не вышел".to_owned()));
        }
        let linked = self.linked(s, op)?;
        let op = linked.as_ref().unwrap_or(op);
        let Some((_, own)) = self
            .onto
            .filter(|_| op.fits_own_sheet())
            .and_then(|i| self.own.get_mut(i))
        else {
            return self.apply_here(s, op);
        };
        // Закрепление и правило по формуле программа ставит только на переднем листе.
        if matches!(op, Op::Freeze { .. } | Op::Conditional { .. }) {
            s.call(&own.sheet, "Activate", &[])?;
        }
        let done = own.apply_here(s, op);
        own.landed = own.landed.max(Some(done.is_ok()));
        done
    }

    /// Операция, где имена листов в формулах настоящие. Лист, которого в книге нет, это отказ:
    /// программа спросила бы о нём окном.
    fn linked<C: Com<Obj = O>>(&self, s: &Session<'_, C>, op: &Op) -> Res<Option<Op>> {
        let mut op = op.clone();
        let formulas: Vec<&mut String> = match &mut op {
            Op::Fill { formula, .. } => vec![formula],
            Op::Range { values, .. } => values
                .iter_mut()
                .flatten()
                .filter_map(|cell| match cell {
                    Cell::Text(t) if t.starts_with('=') => Some(t),
                    _ => None,
                })
                .collect(),
            _ => return Ok(None),
        };
        let mut found = false;
        for formula in formulas {
            let mut real = Vec::new();
            for name in sheets_named(formula) {
                let sheet = self.sheet_called(s, &name)?;
                real.push((name, sheet));
            }
            if real.is_empty() {
                continue;
            }
            found = true;
            let name = |asked: &str| {
                let known = real.iter().find(|(name, _)| name == asked);
                known.map(|(_, name)| name.clone())
            };
            *formula = on_sheets(formula, name)
                .ok_or_else(|| ComError::Failed("формула не разобрана".to_owned()))?;
        }
        Ok(found.then_some(op))
    }

    /// Настоящее имя листа, названного в формуле.
    fn sheet_called<C: Com<Obj = O>>(&self, s: &Session<'_, C>, name: &str) -> Res<String> {
        let same = |a: &str| a.to_lowercase() == name.to_lowercase();
        if same(OPEN_SHEET) {
            return s.text(&self.sheet, "Name");
        }
        // Имя было занято, и новый лист назван иначе: формула всё равно про него.
        if let Some((_, own)) = self.own.iter().find(|(asked, _)| same(asked)) {
            return s.text(&own.sheet, "Name");
        }
        let book = s.obj(&self.sheet, "Parent", &[])?;
        named_sheet(s, &book, name)
            .and_then(|sheet| s.text(&sheet, "Name"))
            .map_err(|_| ComError::Failed(format!("в книге нет листа «{name}»")))
    }

    /// Открыть новый лист для следующих операций; уже начатый этим делом продолжается.
    pub(super) fn new_sheet<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, name: &str) -> Res<()> {
        self.lost = true;
        self.start_sheet(s, name)?;
        self.lost = false;
        Ok(())
    }

    fn start_sheet<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, name: &str) -> Res<()> {
        if self.table.is_none() {
            return Err(ComError::Failed("нет открытой таблицы".to_owned()));
        }
        let same = |a: &str| a.trim().to_lowercase() == name.trim().to_lowercase();
        if let Some(known) = self.own.iter().position(|(asked, _)| same(asked)) {
            self.onto = Some(known);
            return Ok(());
        }
        self.onto = None;
        // Лист прошлого захода того же дела дописывается, пока хозяин его не менял.
        let book = s.obj(&self.sheet, "Parent", &[])?;
        let made = excel_backup::made_sheets()
            .into_iter()
            .filter(|_| self.backup.is_none())
            .find(|(known, _)| same(known));
        let again = made.and_then(|(known, mark)| {
            let sheet = named_sheet(s, &book, &known).ok()?;
            (excel_backup::mark(s, &sheet).ok()? == mark).then_some((known, sheet))
        });
        let sheet = if let Some((known, sheet)) = again {
            self.added.copies.push((known, 0));
            sheet
        } else {
            let after = self
                .own
                .last()
                .map_or(&self.sheet, |(_, own)| &own.sheet)
                .clone();
            let sheet = self.fresh_sheet(s, after, name)?;
            // Лист назван уже после записи за делом, а отпечаток у пустого взять не с чего.
            let named = s.text(&sheet, "Name")?;
            if let Some(last) = self.added.copies.last_mut() {
                last.0 = named;
            }
            sheet
        };
        self.own.push((
            name.to_owned(),
            Self {
                app: self.app.clone(),
                sheet,
                table: None,
                backup: None,
                added: excel_backup::Added::default(),
                locked: None,
                blank: false,
                own: Vec::new(),
                onto: None,
                lost: false,
                landed: None,
            },
        ));
        self.onto = Some(self.own.len() - 1);
        Ok(())
    }

    /// Какие операции достались каждому новому листу.
    fn parts(&self, ops: &[Op]) -> Vec<(usize, Vec<usize>)> {
        let mut found: Vec<(usize, Vec<usize>)> =
            (0..self.own.len()).map(|i| (i, Vec::new())).collect();
        let mut onto = None;
        for (at, op) in ops.iter().enumerate() {
            match op {
                Op::OnSheet {} => onto = None,
                Op::NewSheet { name } => {
                    onto = self.own.iter().position(|(asked, _)| {
                        asked.trim().to_lowercase() == name.trim().to_lowercase()
                    });
                }
                _ if op.fits_own_sheet() => {
                    if let Some((_, list)) = onto.and_then(|i| found.get_mut(i)) {
                        list.push(at);
                    }
                }
                _ => {}
            }
        }
        found
    }

    /// Сверить и отделать новые листы: они целиком свои.
    pub(in crate::drive) fn finish_own<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        ops: &[Op],
        report: &mut Report,
    ) {
        let parts = self.parts(ops);
        for ((name, own), (_, at)) in self.own.iter_mut().zip(parts) {
            let list: Vec<Op> = at.iter().filter_map(|i| ops.get(*i).cloned()).collect();
            let mut seen = Report::default();
            own.verify(s, &list, &mut seen);
            for (n, why) in seen.failed {
                let Some(at) = at.get(n).copied() else {
                    continue;
                };
                if !report.failed.iter().any(|(known, _)| *known == at) {
                    report.failed.push((at, format!("лист «{name}»: {why}")));
                }
            }
            // Закрепляется шапка переднего листа.
            if s.call(&own.sheet, "Activate", &[]).is_ok() {
                own.polish(s, &list);
            }
        }
    }

    /// Дело кончено или оборвано: метки новых листов для «верни», лист хозяина снова впереди.
    pub(in crate::drive) fn leave_own<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        stopped: bool,
    ) {
        for (_, own) in &self.own {
            // На лист ничего не легло, хотя было что: он убирается сразу. Просили один пустой лист,
            // значит, он и остаётся.
            let blank = own.landed.map_or(stopped, |landed| !landed)
                && s.obj(&own.sheet, "UsedRange", &[])
                    .and_then(|used| s.grid(&used, "Formula"))
                    .is_ok_and(|cells| {
                        let empty = |v: &Val<O>| {
                            matches!(v, Val::Empty) || matches!(v, Val::Str(t) if t.is_empty())
                        };
                        cells.iter().flatten().all(empty)
                    });
            if blank
                && let Ok(name) = s.text(&own.sheet, "Name")
                && self.added.copies.iter().any(|(n, _)| *n == name)
                && s.delete_own_sheet(&self.app, &own.sheet).is_ok()
            {
                self.added.copies.retain(|(n, _)| *n != name);
                continue;
            }
            let mark = s
                .text(&own.sheet, "Name")
                .and_then(|name| Ok((name, excel_backup::mark(s, &own.sheet)?)));
            if let Ok((name, mark)) = mark
                && let Some(known) = self.added.copies.iter_mut().find(|(n, _)| *n == name)
            {
                known.1 = mark;
            }
        }
        if !self.own.is_empty() {
            let _ = s.call(&self.sheet, "Activate", &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{put_formula, written};
    use crate::com::{Com, ComError, Val};
    use crate::drive::Session;

    /// Ячейка нового Excel: `Formula` ставит `@` перед каждым диапазоном внутри `IF`.
    struct Spilling {
        spills: bool,
        now: RefCell<(String, String)>,
    }

    impl Com for Spilling {
        type Obj = ();

        fn attach(&self, _: &str) -> Result<(), ComError> {
            Ok(())
        }

        fn create(&self, _: &str) -> Result<(), ComError> {
            Ok(())
        }

        fn call(&self, (): &(), name: &str, _: &[Val<()>]) -> Result<Val<()>, ComError> {
            let (by, text) = self.now.borrow().clone();
            Ok(match name {
                "Formula2" if by == "Formula" => Val::Str(text.replace("IF(A", "IF(@A")),
                "Formula2" => Val::Str(text),
                "HasSpill" => Val::Bool(self.spills),
                "Value2" => Val::Num(1.0),
                _ => Val::Obj(()),
            })
        }

        fn put(&self, (): &(), name: &str, _: &[Val<()>], value: Val<()>) -> Result<(), ComError> {
            if let Val::Str(text) = value {
                self.now.replace((name.to_owned(), text));
            }
            Ok(())
        }
    }

    /// Массив внутри формулы считается целиком, но разлиться на соседей ответ не может.
    #[test]
    fn arrays_inside_a_formula_are_not_cut_to_one_cell() {
        let written_by = |formula: &str, spills| {
            let com = Spilling {
                spills,
                now: RefCell::default(),
            };
            put_formula(&Session { com: &com }, &(), formula).unwrap();
            com.now.into_inner().0
        };
        let list = "=SMALL(IF(A1:A9=2,ROW(A1:A9)),1)";
        assert_eq!(written_by(list, false), "Formula2");
        assert_eq!(written_by(list, true), "Formula");
        assert_eq!(written_by("=SUM(A1:A9)", false), "Formula");
    }

    /// Ссылка на свой лист остаётся формулой, чужая книга и запуск программ нет.
    #[test]
    fn only_sheets_of_the_same_book_stay_formulas() {
        assert_eq!(written("='Мой лист'!A1*2"), "='Мой лист'!A1*2");
        for bad in [
            "='C:\\[a.xlsx]Л'!A1",
            "=cmd|' /C calc'!A0",
            "=HYPERLINK(\"http://a\",Л!A1)",
        ] {
            assert!(written(bad).starts_with('\''), "{bad}");
        }
    }
}
