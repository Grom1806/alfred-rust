use super::{Miss, Refuse, learn};
use crate::table::{Column, Kind, Table};

fn table(left: u32, head: u32, rows: u32, columns: &[(&str, Kind)]) -> Table {
    Table {
        head,
        first: head + 1,
        last: head + rows,
        end: head + rows,
        columns: (left..)
            .zip(columns)
            .map(|(index, (name, kind))| Column {
                index,
                name: (*name).to_owned(),
                kind: *kind,
            })
            .collect(),
    }
}

fn goods() -> Table {
    use Kind::{Number, Text};
    table(
        1,
        1,
        5,
        &[("Товар", Text), ("Цена", Number), ("Количество", Number)],
    )
}

fn sales() -> Table {
    use Kind::{Number, Text};
    let columns = [
        ("Штук", Number),
        ("Регион", Text),
        ("Менеджер", Text),
        ("Выручка, руб", Number),
    ];
    table(2, 3, 7, &columns)
}

fn reply(ops: &str) -> String {
    format!(r#"{{"name":"x","ops":[{{"op":"on_sheet"}},{ops}]}}"#)
}

const SUM: &str = r#"{"op":"range","at":"D1","values":[["Сумма"]]},{"op":"fill","range":"D2:D6","formula":"=B2*C2"}"#;

#[test]
fn a_new_column_moves_to_another_table_with_its_own_name() {
    let m = learn(
        "добавь столбец сумма: цена на количество",
        &goods(),
        &reply(SUM),
    )
    .unwrap();
    let made = m
        .bind(
            "Добавь, пожалуйста, столбец оборот: выручка на штук",
            &sales(),
        )
        .unwrap();
    assert!(
        made.contains(r#""at":"F3""#) && made.contains("Оборот"),
        "{made}"
    );
    assert!(made.contains("F4:F10") && made.contains("=E4*B4"), "{made}");
    // Слова вместо чисел, третье дело в просьбе и неизвестный столбец: решает мозг.
    for (other, miss) in [
        ("добавь столбец оборот: регион на штук", Miss::Kind),
        (
            "добавь столбец оборот: выручка на штук и закрепи шапку",
            Miss::Request,
        ),
        (
            "добавь столбец оборот и отсортируй: выручка на штук",
            Miss::Request,
        ),
        ("добавь столбец оборот: выручка на вес", Miss::Request),
        ("добавь столбец регион: выручка на штук", Miss::Ambiguous),
    ] {
        assert_eq!(m.bind(other, &sales()), Err(miss), "{other}");
    }
    assert!(m.asks("добавь столбец оборот: выручка на штук"));
    assert!(!m.asks("удали столбец оборот: выручка на штук"));
}

#[test]
fn a_percent_of_the_request_is_carried_into_the_formula() {
    let ops = r#"{"op":"change","range":"B2:B6","formula":"=ROUND(B2*1.1,2)"}"#;
    let m = learn("подними цены на 10 процентов", &goods(), &reply(ops)).unwrap();
    let made = m.bind("подними выручку на 7,5%", &sales()).unwrap();
    assert!(made.contains("=ROUND(E4*1.075,2)"), "{made}");
    assert_eq!(m.bind("опусти выручку на 5%", &sales()), Err(Miss::Request));
}

#[test]
fn every_number_column_is_a_rule_and_not_a_list() {
    let ops = r#"{"op":"total","column":"Цена","func":"sum"},{"op":"total","column":"Количество","func":"sum"}"#;
    let m = learn("посчитай итоги внизу", &goods(), &reply(ops)).unwrap();
    let made = m.bind("посчитай итоги внизу", &sales()).unwrap();
    assert!(
        made.contains("Штук") && made.contains("Выручка, руб"),
        "{made}"
    );
    assert_eq!(made.matches("\"total\"").count(), 2);
}

/// Значение, которое ниоткуда не следует, могло прийти из самих данных: приёма нет.
#[test]
fn what_cannot_be_explained_is_not_learned() {
    use Refuse::{Ambiguous, Operation, Unexplained, Unused};
    for (request, ops, why) in [
        // Порог взят из данных, а не из просьбы.
        (
            "выдели дорогие цены",
            r#"{"op":"conditional","range":"B2:B6","rule":"greater","value":80}"#,
            Unexplained,
        ),
        // Столбец мозг выбрал сам.
        ("отсортируй", r#"{"op":"sort","by":"Цена"}"#, Unexplained),
        // Строка с Пеналом сегодня четвёртая, завтра нет.
        (
            "поставь пеналу цену 20",
            r#"{"op":"range","at":"B4","values":[["20"]],"replace":true}"#,
            Unexplained,
        ),
        // Кусок данных.
        (
            "выдели цены",
            r##"{"op":"cell_style","range":"B2:B4","fill":"#FFFF00"}"##,
            Unexplained,
        ),
        (
            "удали цену",
            r#"{"op":"delete_columns","column":"Цена"}"#,
            Operation,
        ),
        // Число просьбы ни на что не повлияло.
        (
            "отсортируй по цене 5",
            r#"{"op":"sort","by":"Цена"}"#,
            Unused,
        ),
        // Двойка это и число просьбы, и знаки после запятой.
        (
            "умножь цены на 2",
            r#"{"op":"change","range":"B2:B6","formula":"=ROUND(B2*2,2)"}"#,
            Ambiguous,
        ),
    ] {
        assert_eq!(learn(request, &goods(), &reply(ops)), Err(why), "{request}");
    }
}

#[test]
fn a_table_with_totals_takes_nothing_below_it() {
    let ops = r#"{"op":"range","at":"B7","values":[["=SUM(B2:B6)"]]}"#;
    let m = learn("сложи цены внизу", &goods(), &reply(ops)).unwrap();
    assert!(
        m.bind("сложи выручку внизу", &sales())
            .unwrap()
            .contains("=SUM(E4:E10)")
    );
    let mut summed = sales();
    summed.end += 1;
    assert_eq!(m.bind("сложи выручку внизу", &summed), Err(Miss::Table));
}

#[test]
fn a_saved_method_works_the_same() {
    let m = learn(
        "добавь столбец сумма: цена на количество",
        &goods(),
        &reply(SUM),
    )
    .unwrap();
    let text = serde_json::to_string(&m).unwrap();
    let again: super::Method = serde_json::from_str(&text).unwrap();
    assert_eq!(m, again);
    // В памяти только слова-образцы: ни названий столбцов, ни своих слов хозяина.
    for own in ["Цена", "цена", "умма", "оличество"] {
        assert!(!text.contains(own), "{text}");
    }
}

/// Шесть тихих неверных повторов, найденных ревизором: сомнение значит к мозгу.
#[test]
fn a_similar_request_or_table_is_not_the_same() {
    use Kind::{Date, Number, Text};
    let plan = table(
        1,
        1,
        5,
        &[("Статья", Text), ("План", Number), ("Факт", Number)],
    );
    let taught = |ask: &str, ops: &str| learn(ask, &plan, &reply(ops));

    // Знаки.
    let above = r#"{"op":"conditional","range":"C2:C6","rule":"greater","value":100}"#;
    let m = taught("выдели факт > 100", above).unwrap();
    assert!(m.bind("выдели план > 50", &plan).is_ok());
    for other in ["выдели факт < 100", "выдели факт >= 100", "выдели факт 100"]
    {
        assert!(m.bind(other, &plan).is_err(), "{other}");
    }
    let below = m.bind("выдели факт > -100", &plan).unwrap();
    assert!(below.contains("-100"), "{below}");
    let minus = r#"{"op":"range","at":"D1","values":[["Разница"]]},{"op":"fill","range":"D2:D6","formula":"=B2-C2"}"#;
    let m = taught("добавь столбец разница = план - факт", minus).unwrap();
    for sign in ["+", "*", "/"] {
        let other = format!("добавь столбец разница = план {sign} факт");
        assert!(m.bind(&other, &plan).is_err(), "{other}");
    }

    let equal = r#"{"op":"conditional","range":"C2:C6","rule":"equal","value":5}"#;
    let m = taught("выдели факт = 5", equal).unwrap();
    assert!(m.bind("выдели план = 7!", &plan).is_ok());
    for other in ["выдели факт != 5", "выдели факт ≠ 5"] {
        assert!(m.bind(other, &plan).is_err(), "{other}");
    }

    // Даты и годы не складываются.
    let totals = r#"{"op":"total","column":"План","func":"sum"},{"op":"total","column":"Факт","func":"sum"}"#;
    let m = taught("посчитай итоги", totals).unwrap();
    let dated = |second| {
        let columns = [("Клиент", Text), second, ("Сумма", Number)];
        table(1, 1, 5, &columns)
    };
    assert!(m.bind("посчитай итоги", &dated(("Вес", Number))).is_ok());
    for second in [("Оплачено", Date), ("Год", Number), ("№ заказа", Number)] {
        assert_eq!(m.bind("посчитай итоги", &dated(second)), Err(Miss::Kind));
    }
    assert_eq!(Number.formatted("dd.mm.yyyy"), Date);
    assert_eq!(Number.formatted("[$-419]#,##0.00 \"дн\""), Number);

    // Валюта первой таблицы.
    let rubles = r##"{"op":"format_column","column":"План","format":"#,##0 ₽"}"##;
    assert_eq!(
        taught("покажи план в деньгах", rubles),
        Err(Refuse::Unexplained)
    );
    let m = taught("покажи план в рублях", rubles).unwrap();
    let dollars = table(1, 1, 5, &[("Статья", Text), ("Цена, $", Number)]);
    assert_eq!(m.bind("покажи цену в рублях", &dollars), Err(Miss::Table));
    assert_eq!(
        m.bind("покажи цену в долларах", &dollars),
        Err(Miss::Request)
    );

    // Названы оба края таблицы: это они или вся таблица.
    let small = table(1, 1, 5, &[("Статья", Text), ("Сумма", Number)]);
    let chart = r#"{"op":"chart","type":"column","range":"A1:B6","title":"Сумма: Статья"}"#;
    assert!(learn("построй диаграмму статья сумма", &small, &reply(chart)).is_err());

    // Похожая шапка.
    let m = taught("отсортируй по плану", r#"{"op":"sort","by":"План"}"#).unwrap();
    let pay = table(1, 1, 5, &[("Клиент", Text), ("Плата", Number)]);
    assert!(m.bind("отсортируй по плану", &pay).is_err());

    // Отрицание и лишнее слово в названии.
    let only = r#"{"op":"filter","column":"Статья","value":"Еда"}"#;
    let m = taught("покажи только Еда в статье", only).unwrap();
    assert!(m.bind("покажи только Дом в статье", &plan).is_ok());
    assert!(m.bind("покажи только не Еда в статье", &plan).is_err());
    let m = taught("добавь столбец разница: план минус факт", minus).unwrap();
    for name in ["не надо", "остаток справа"] {
        let other = format!("добавь столбец {name}: план минус факт");
        assert!(m.bind(&other, &plan).is_err(), "{other}");
    }

    // Чужое имя в памяти не остаётся, шапка-формула в ячейку не попадает.
    let hide = r#"{"op":"hide_column","column":"План"}"#;
    assert_eq!(taught("скрой план для Петрова", hide), Err(Refuse::Word));
    assert_eq!(taught("скрой план для Белова", hide), Err(Refuse::Word));
    let m = taught("скрой план", hide).unwrap();
    let odd = table(1, 1, 5, &[("Статья", Text), ("=Цена", Number)]);
    assert_eq!(m.bind("скрой цену", &odd), Err(Miss::Value));
}

/// Три задания урока Excel, которые прежде всегда ждали мозг.
#[test]
fn a_chart_an_exception_and_a_summary_are_learned_from_one_showing() {
    use Kind::{Number, Text};
    let chart = |range: &str| {
        reply(&format!(
            r##"{{"op":"chart","type":"column","range":"{range}","title":"Цены","colors":["#1E3A8A"]}}"##
        ))
    };
    // Подписи рядом и врозь: на другой таблице диапазон пишется по её месту.
    let near = learn(
        "построй диаграмму по столбцу цена",
        &goods(),
        &chart("A1:B6"),
    )
    .unwrap();
    let apart = learn(
        "построй диаграмму по столбцу количество",
        &goods(),
        &chart("A1:A6,C1:C6"),
    )
    .unwrap();
    let staff = [("Имя", Text), ("Часы", Number), ("Ставка", Number)];
    let staff = table(2, 3, 7, &staff);
    for m in [&near, &apart] {
        for (said, range) in [("часы", "B3:C10"), ("ставка", "B3:B10,D3:D10")] {
            let made = m.bind(&format!("построй диаграмму по столбцу {said}"), &staff);
            assert!(made.unwrap().contains(range), "{said}");
        }
        // Первый столбец числовой или назван сам, в столбце слова: решает мозг.
        for (said, sheet) in [("выручка", &sales()), ("имя", &staff)] {
            let made = m.bind(&format!("построй диаграмму по столбцу {said}"), sheet);
            assert_eq!(made, Err(Miss::Kind), "{said}");
        }
    }
    // Лишний столбец в диапазоне мозг добавил сам.
    let wide = chart("A1:C6");
    let m = learn("построй диаграмму по столбцу цена", &goods(), &wide);
    assert!(m.is_err());

    let rest = r#"{"op":"filter","column":"Цена","rule":"at_most","value":50}"#;
    let said = "покажи все строки, кроме тех, где цена больше 50";
    let m = learn(said, &goods(), &reply(rest)).unwrap();
    let made = m.bind("покажи все строки, кроме тех, где часы больше 8", &staff);
    assert!(made.unwrap().contains(r#""value":8"#));
    assert!(
        m.bind("покажи все строки, где часы больше 8", &staff)
            .is_err()
    );

    let by = r#"{"op":"summary","by":"Товар","columns":["Цена"],"func":"sum","name":"Итоги"}"#;
    let said = "сделай сводку по товарам с суммой столбца цена на новом листе Итоги";
    let m = learn(said, &goods(), &reply(by)).unwrap();
    let made = m
        .bind(
            "сделай сводку по регионам с суммой столбца выручка на новом листе Регионы",
            &sales(),
        )
        .unwrap();
    assert!(
        made.contains(r#""by":"Регион""#) && made.contains("Регионы"),
        "{made}"
    );
    // Окончание «ом» пропускает «новом», но не фамилии.
    let hide = reply(r#"{"op":"hide_column","column":"Цена"}"#);
    for name in ["Беловым", "Черновом", "Новиковом"] {
        let said = format!("скрой цену с {name}");
        assert_eq!(learn(&said, &goods(), &hide), Err(Refuse::Word), "{name}");
    }
}
