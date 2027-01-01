//! Диаграмма: лист данных и оформление.

use super::{Obj, Res, Session, literal, rgb};
use crate::com::{Com, Val};

/// Заполнить лист данных диаграммы и привязать к нему диаграмму, затем оформить.
pub(crate) fn fill_chart<C: Com>(
    s: &Session<'_, C>,
    chart: &Obj<C>,
    spec: &crate::ops::Chart,
) -> Res<()> {
    let data = s.obj(chart, "ChartData", &[])?;
    s.call(&data, "Activate", &[])?;
    let book = s.obj(&data, "Workbook", &[])?;
    let filled = fill_data(s, chart, &book, spec);
    s.close_chart_data(&book);
    filled?;
    style_chart(s, chart, spec, spec.series.len())
}

fn fill_data<C: Com>(
    s: &Session<'_, C>,
    chart: &Obj<C>,
    book: &Obj<C>,
    spec: &crate::ops::Chart,
) -> Res<()> {
    let sheet = s.item(book, "Worksheets", 1)?;
    let area = s.obj(&sheet, "Range", &[Val::Str("A1:Z100".to_owned())])?;
    s.call(&area, "ClearContents", &[])?;
    let set = |column: u32, row: u32, value: Val<Obj<C>>| -> Res<()> {
        let at = Val::Str(crate::ops::address(column, row));
        let cell = s.obj(&sheet, "Range", &[at])?;
        s.put(&cell, "Value2", value)
    };
    for (row, category) in (2..).zip(&spec.categories) {
        set(1, row, Val::Str(literal(category)))?;
    }
    for (column, series) in (2..).zip(&spec.series) {
        set(column, 1, Val::Str(literal(&series.name)))?;
        for (row, value) in (2..).zip(&series.values) {
            set(column, row, Val::Num(*value))?;
        }
    }
    let columns = u32::try_from(spec.series.len()).unwrap_or(1) + 1;
    let rows = u32::try_from(spec.categories.len()).unwrap_or(1) + 1;
    let name = s.text(&sheet, "Name")?.replace('\'', "''");
    let end = crate::ops::address(columns, rows);
    // xlColumns = 2: ряды по столбцам.
    s.call(
        chart,
        "SetSourceData",
        &[Val::Str(format!("='{name}'!$A$1:{end}")), Val::Int(2)],
    )?;
    Ok(())
}

/// Тип диаграммы Office.
pub(crate) const fn chart_type(kind: crate::ops::ChartKind) -> i32 {
    use crate::ops::ChartKind;
    match kind {
        ChartKind::Column => 51,
        ChartKind::Bar => 57,
        ChartKind::Line => 4,
        ChartKind::Pie => 5,
        ChartKind::Doughnut => -4120,
    }
}

/// Название, легенда, подписи и цвета.
pub(crate) fn style_chart<C: Com>(
    s: &Session<'_, C>,
    chart: &Obj<C>,
    spec: &crate::ops::Chart,
    series: usize,
) -> Res<()> {
    use crate::ops::ChartKind;
    s.put(chart, "HasTitle", Val::Bool(spec.title.is_some()))?;
    if let Some(title) = &spec.title {
        s.set(chart, &["ChartTitle"], "Text", Val::Str(title.clone()))?;
    }
    let round = matches!(spec.kind, ChartKind::Pie | ChartKind::Doughnut);
    s.put(chart, "HasLegend", Val::Bool(round || series > 1))?;
    for i in 1..=series {
        let index = Val::Int(i32::try_from(i).unwrap_or(1));
        let one = s.obj(chart, "SeriesCollection", &[index])?;
        if spec.labels {
            s.put(&one, "HasDataLabels", Val::Bool(true))?;
        }
        if round {
            for (p, color) in (1..).zip(spec.colors.iter().take(spec.categories.len())) {
                let point = s.obj(&one, "Points", &[Val::Int(p)])?;
                s.set(
                    &point,
                    &["Format", "Fill", "ForeColor"],
                    "RGB",
                    Val::Int(rgb(color)),
                )?;
            }
        } else if let Some(color) = spec.colors.get((i - 1) % spec.colors.len().max(1)) {
            let part = if spec.kind == ChartKind::Line {
                "Line"
            } else {
                "Fill"
            };
            s.set(
                &one,
                &["Format", part, "ForeColor"],
                "RGB",
                Val::Int(rgb(color)),
            )?;
        }
    }
    Ok(())
}
