//! Связь с программой: вызовы объектной модели и защита от запрещённых членов.

use super::{FORBIDDEN, Obj, Res};
use crate::com::{Com, ComError, Val};
use crate::ops::App;

/// Связь с программой и защита от запрещённых членов.
pub(crate) struct Session<'a, C: Com> {
    pub(crate) com: &'a C,
}

impl<C: Com> Session<'_, C> {
    fn guard(name: &str) -> Res<()> {
        if FORBIDDEN.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            return Err(ComError::Failed(format!("запрещено: {name}")));
        }
        Ok(())
    }

    pub(crate) fn call(&self, obj: &Obj<C>, name: &str, args: &[Val<Obj<C>>]) -> Res<Val<Obj<C>>> {
        Self::guard(name)?;
        self.com.call(obj, name, args)
    }

    /// Член, который обязан вернуть объект.
    pub(crate) fn obj(&self, obj: &Obj<C>, name: &str, args: &[Val<Obj<C>>]) -> Res<Obj<C>> {
        match self.call(obj, name, args)? {
            Val::Obj(o) => Ok(o),
            _ => Err(ComError::Failed(format!("{name}: не объект"))),
        }
    }

    /// Элемент коллекции-свойства: `Rows.Item(1)`. Без `Item` программа отвергает вызов.
    pub(crate) fn item(&self, obj: &Obj<C>, collection: &str, index: i32) -> Res<Obj<C>> {
        let all = self.obj(obj, collection, &[])?;
        self.obj(&all, "Item", &[Val::Int(index)])
    }

    /// Цепочка свойств-объектов.
    pub(crate) fn path(&self, obj: &Obj<C>, names: &[&str]) -> Res<Obj<C>> {
        names
            .iter()
            .try_fold(obj.clone(), |o, name| self.obj(&o, name, &[]))
    }

    pub(crate) fn number(&self, obj: &Obj<C>, name: &str) -> Res<f64> {
        match self.call(obj, name, &[])? {
            Val::Int(i) => Ok(f64::from(i)),
            Val::Num(n) => Ok(n),
            _ => Err(ComError::Failed(format!("{name}: не число"))),
        }
    }

    pub(crate) fn text(&self, obj: &Obj<C>, name: &str) -> Res<String> {
        match self.call(obj, name, &[])? {
            Val::Str(s) => Ok(s),
            _ => Err(ComError::Failed(format!("{name}: не строка"))),
        }
    }

    /// Свойство целого диапазона одним вызовом. Одна ячейка приходит не массивом.
    pub(crate) fn grid(&self, range: &Obj<C>, name: &str) -> Res<Vec<Vec<Val<Obj<C>>>>> {
        Ok(match self.call(range, name, &[])? {
            Val::Grid(rows) => rows,
            one => vec![vec![one]],
        })
    }

    pub(crate) fn put(&self, obj: &Obj<C>, name: &str, value: Val<Obj<C>>) -> Res<()> {
        Self::guard(name)?;
        self.com.put(obj, name, &[], value)
    }

    /// Параметрическое свойство: `Adjustments.Item(1) = …`.
    pub(crate) fn put_at(
        &self,
        obj: &Obj<C>,
        name: &str,
        args: &[Val<Obj<C>>],
        value: Val<Obj<C>>,
    ) -> Res<()> {
        Self::guard(name)?;
        self.com.put(obj, name, args, value)
    }

    /// Свойство по цепочке: `put_path(shape, &["Fill", "ForeColor"], "RGB", …)`.
    pub(crate) fn set(
        &self,
        obj: &Obj<C>,
        path: &[&str],
        name: &str,
        value: Val<Obj<C>>,
    ) -> Res<()> {
        let target = self.path(obj, path)?;
        self.put(&target, name, value)
    }

    /// Закрыть лист данных диаграммы (не документ хозяина): иначе его окно остаётся поверх.
    pub(crate) fn close_chart_data(&self, book: &Obj<C>) {
        let _ = self.com.call(book, "Close", &[]);
    }

    /// Копия книги в свою папку перед правками таблицы: файл хозяина не сохраняется.
    pub(crate) fn save_copy(&self, book: &Obj<C>, path: &str) -> Res<()> {
        self.com
            .call(book, "SaveCopyAs", &[Val::Str(path.to_owned())])
            .map(|_| ())
    }

    /// Сохранить сам документ: только по прямой просьбе хозяина и только с готовым именем.
    pub(crate) fn save_itself(&self, document: &Obj<C>) -> Res<()> {
        self.com.call(document, "Save", &[]).map(|_| ())
    }

    /// Копия презентации в свою папку в названном формате.
    pub(crate) fn save_deck_copy(&self, deck: &Obj<C>, path: &str, format: i32) -> Res<()> {
        self.com
            .call(
                deck,
                "SaveCopyAs",
                &[Val::Str(path.to_owned()), Val::Int(format)],
            )
            .map(|_| ())
    }

    /// Открыть только свою копию, для чтения и без обновления ссылок.
    pub(crate) fn open_copy(&self, books: &Obj<C>, path: &str) -> Res<Obj<C>> {
        let args = [Val::Str(path.to_owned()), Val::Int(0), Val::Bool(true)];
        match self.com.call(books, "Open", &args)? {
            Val::Obj(o) => Ok(o),
            _ => Err(ComError::Failed("копия не открылась".to_owned())),
        }
    }

    /// Закрыть открытую выше копию без сохранения.
    pub(crate) fn close_copy(&self, copy: &Obj<C>) {
        let _ = self.com.call(copy, "Close", &[Val::Bool(false)]);
    }

    /// Убрать с листа диаграмму, которую добавило само задание.
    pub(crate) fn delete_own_chart(&self, sheet: &Obj<C>, name: &str) {
        let shape = self
            .obj(sheet, "Shapes", &[])
            .and_then(|all| self.obj(&all, "Item", &[Val::Str(name.to_owned())]));
        if let Ok(shape) = shape {
            let _ = self.com.call(&shape, "Delete", &[]);
        }
    }

    /// Снять правила цвета с области, где до задания их не было.
    pub(crate) fn delete_own_conditions(&self, range: &Obj<C>) -> Res<()> {
        let rules = self.obj(range, "FormatConditions", &[])?;
        self.com.call(&rules, "Delete", &[]).map(|_| ())
    }

    /// Показать все строки: снять отбор листа и таблиц Excel на нём.
    pub(crate) fn show_all(&self, sheet: &Obj<C>) -> Res<()> {
        if matches!(self.call(sheet, "AutoFilterMode", &[])?, Val::Bool(true)) {
            self.put(sheet, "AutoFilterMode", Val::Bool(false))?;
        }
        let lists = self.obj(sheet, "ListObjects", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = self.number(&lists, "Count")? as i32;
        for i in 1..=count.min(50) {
            let list = self.obj(&lists, "Item", &[Val::Int(i)])?;
            // У таблицы без отбора `ShowAllData` отвечает ошибкой.
            if let Ok(filter) = self.obj(&list, "AutoFilter", &[]) {
                let _ = self.call(&filter, "ShowAllData", &[]);
            }
        }
        Ok(())
    }

    /// Убрать копию листа, которую само задание и сделало: без вопроса программы.
    pub(crate) fn delete_own_sheet(&self, app: &Obj<C>, sheet: &Obj<C>) -> Res<()> {
        let alerts = self.com.call(app, "DisplayAlerts", &[]);
        self.put(app, "DisplayAlerts", Val::Bool(false))?;
        let done = self.com.call(sheet, "Delete", &[]);
        if let Ok(alerts) = alerts {
            let _ = self.put(app, "DisplayAlerts", alerts);
        }
        done.map(|_| ())
    }

    /// Отобраны ли строки хотя бы в одной таблице Excel листа.
    pub(crate) fn list_filtered(&self, sheet: &Obj<C>) -> Res<bool> {
        let lists = self.obj(sheet, "ListObjects", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = self.number(&lists, "Count")? as i32;
        Ok((1..=count.min(50)).any(|i| {
            self.obj(&lists, "Item", &[Val::Int(i)])
                .and_then(|list| self.obj(&list, "AutoFilter", &[]))
                .and_then(|filter| self.call(&filter, "FilterMode", &[]))
                .is_ok_and(|v| matches!(v, Val::Bool(true)))
        }))
    }

    /// Переставить кусок столбца (строки `rows`) из `from` перед `to`.
    pub(crate) fn shift_column(
        &self,
        sheet: &Obj<C>,
        rows: (u32, u32),
        from: u32,
        to: u32,
    ) -> Res<()> {
        let part = |c: u32| {
            let span = format!(
                "{}:{}",
                crate::ops::address(c, rows.0),
                crate::ops::address(c, rows.1)
            );
            self.obj(sheet, "Range", &[Val::Str(span)])
        };
        self.call(&part(from)?, "Cut", &[])?;
        // xlShiftToRight = -4161.
        self.call(&part(to)?, "Insert", &[Val::Int(-4161)])
            .map(|_| ())
    }

    /// Удалить строки или столбцы листа хозяина: по его просьбе, копия уже снята.
    pub(crate) fn delete_lines(&self, sheet: &Obj<C>, collection: &str, span: &str) -> Res<()> {
        self.delete_own_lines(sheet, collection, span)
    }

    /// Убрать строки или столбцы, вставленные самим заданием.
    pub(crate) fn delete_own_lines(&self, sheet: &Obj<C>, collection: &str, span: &str) -> Res<()> {
        let lines = self.obj(sheet, collection, &[Val::Str(span.to_owned())])?;
        self.com.call(&lines, "Delete", &[]).map(|_| ())
    }

    /// Удалить слайд, который добавило само задание (возврат «верни как было»).
    pub(crate) fn delete_own_slide(&self, slide: &Obj<C>) -> Res<()> {
        self.com.call(slide, "Delete", &[]).map(|_| ())
    }

    /// Правило проверки ввода на своём листе.
    pub(crate) fn delete_validation(&self, check: &Obj<C>) -> Res<()> {
        self.com.call(check, "Delete", &[]).map(|_| ())
    }

    /// Слайд или фигура хозяина: только по прямой просьбе и когда копия уже снята.
    pub(crate) fn delete_asked(&self, obj: &Obj<C>) -> Res<()> {
        self.com.call(obj, "Delete", &[]).map(|_| ())
    }

    /// Убрать фигуру, которую само задание добавило на готовый слайд.
    pub(crate) fn delete_own_shape(&self, shape: &Obj<C>) -> Res<()> {
        self.com.call(shape, "Delete", &[]).map(|_| ())
    }

    /// Закрыть без сохранения документ, созданный этим же заданием.
    pub(super) fn discard(&self, app: App, document: &Obj<C>) -> Res<()> {
        let args: &[Val<Obj<C>>] = match app {
            // PowerPoint: Close без аргументов и без вопросов.
            App::PowerPoint => &[],
            // wdDoNotSaveChanges.
            App::Word => &[Val::Int(0)],
            App::Excel => &[Val::Bool(false)],
        };
        self.com.call(document, "Close", args).map(|_| ())
    }
}
