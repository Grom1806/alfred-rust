use super::*;

fn table() -> Table {
    let columns = [
        ("Товар", Kind::Text),
        ("Цена", Kind::Number),
        ("Вес", Kind::Number),
    ];
    Table {
        head: 1,
        first: 2,
        last: 6,
        end: 6,
        columns: (1..)
            .zip(columns)
            .map(|(index, (name, kind))| Column {
                index,
                name: name.to_owned(),
                kind,
            })
            .collect(),
    }
}

/// Каждый приём показан отдельно.
fn book() -> Book {
    let mut book = Book::default();
    for (ask, ops) in [
        (
            "добавь столбец сумма: цена на вес",
            r#"{"op":"range","at":"D1","values":[["Сумма"]]},{"op":"fill","range":"D2:D6","formula":"=B2*C2"}"#,
        ),
        (
            "отсортируй по цене по убыванию",
            r#"{"op":"sort","by":"Цена","desc":true}"#,
        ),
        ("закрепи шапку", r#"{"op":"freeze","rows":1}"#),
        (
            "сделай шапку жирной и залей синим",
            r##"{"op":"cell_style","range":"A1:C1","bold":true,"fill":"#1F4E79"}"##,
        ),
        (
            "выдели красным цены больше 100",
            r##"{"op":"conditional","range":"B2:B6","rule":"greater","value":100,"color":"#C00000"}"##,
        ),
        (
            "посчитай сумму по цене внизу",
            r#"{"op":"total","column":"Цена","func":"sum"}"#,
        ),
    ] {
        let reply = format!(r#"{{"name":"x","ops":[{{"op":"on_sheet"}},{ops}]}}"#);
        book.learn(ask, &table(), &reply).unwrap();
    }
    book
}

fn parts(plan: Option<Plan>) -> Option<Vec<(String, bool)>> {
    Some(
        plan?
            .parts
            .into_iter()
            .map(|p| (p.request, p.known))
            .collect(),
    )
}

#[test]
fn a_new_deed_is_put_together_from_learned_ones() {
    let book = book();
    let plan = |ask: &str| parts(book.plan(ask, &table()));
    let known = |list: &[&str]| Some(list.iter().map(|p| ((*p).to_owned(), true)).collect());
    // Столбец появляется в первой части, а нужен в следующих.
    assert_eq!(
        plan(
            "добавь столбец итого: цена на вес, отсортируй по нему по убыванию, а ещё закрепи шапку"
        ),
        known(&[
            "добавь столбец итого: цена на вес",
            "отсортируй по Итого по убыванию",
            "закрепи шапку",
        ])
    );
    // «И» внутри приёма не режет.
    assert_eq!(
        plan("сделай шапку жирной и залей синим и закрепи шапку"),
        known(&["сделай шапку жирной и залей синим", "закрепи шапку"])
    );
    assert_eq!(plan("сделай шапку жирной и залей синим"), None);
    // Незнакомая часть одна идёт к мозгу; две вразброс дешевле отдать сразу все.
    let one = plan("закрепи шапку, построй график и удали дубли").unwrap();
    assert_eq!(one.len(), 2);
    assert_eq!(one[1], ("построй график, удали дубли".to_owned(), false));
    assert_eq!(plan("построй график, закрепи шапку и удали дубли"), None);
    assert!(book.asks_parts("закрепи шапку и построй график"));
    assert!(!book.asks_parts("закрепи шапку"));
}

#[test]
fn a_word_that_may_reach_another_part_keeps_the_request_whole() {
    let book = book();
    for ask in [
        "закрепи шапку, но сначала отсортируй по цене по убыванию",
        "отсортируй по весу по убыванию и закрепи шапку, хотя нет, закрепи не надо",
        "отсортируй по весу по убыванию, точнее отсортируй по цене по убыванию",
        "закрепи шапку и отсортируй по весу по убыванию на втором листе",
        "на втором листе закрепи шапку и отсортируй по весу по убыванию",
        "закрепи шапку и сделай всё это на копии",
        "закрепи шапку и выдели красным вес больше 5, только если там есть итог",
        "посчитай сумму по цене внизу и по весу тоже",
        "закрепи шапку или отсортируй по весу по убыванию",
        "надо закрепить шапку и отсортировать по весу",
        "закрепи шапку и отсортируй по весу по убыванию, когда добавишь итог",
    ] {
        assert_eq!(book.plan(ask, &table()), None, "{ask}");
    }
}

#[test]
fn one_short_question_covers_all_unknown_parts() {
    let book = book();
    let ask = "расставь строки по весу от большего, подсвети красным больше 7 и закрепи шапку";
    let question = book.parts_question(ask, &table()).unwrap();
    assert!(question.contains("a. расставь") && question.contains("b. подсвети"));
    assert!(!question.contains("\nc. "));
    let number = |deed: &str| {
        let line = question.lines().find(|l| l.contains(deed)).unwrap();
        line.split('.').next().unwrap().to_owned()
    };
    let (sort, mark) = (number(". отсортируй"), number(". выдели красным"));
    let answer = |a: &str, b: &str| {
        let reply = format!("a: {sort} | {a}\nb: {mark} | {b}");
        parts(book.parts_answered(ask, &reply, &table())).unwrap()
    };
    // Во второй части столбец пропущен: это столбец дела перед ней, и никакой другой.
    let all = answer("Вес", "Вес | 7");
    assert!(all.iter().all(|p| p.1), "{all:?}");
    assert_eq!(all[1].0, "выдели красным Вес больше 7");
    for (a, b) in [("Вес", "Цена | 7"), ("Вес", "Вес | 8"), ("Цена", "Вес | 7")]
    {
        let some = answer(a, b);
        assert!(some.iter().any(|p| !p.1), "{some:?}");
    }
}

#[test]
fn nothing_goes_on_until_the_part_is_checked() {
    let mut book = book();
    let ask = "закрепи шапку, построй график, отсортируй по весу по убыванию";
    let mut walk = Walk::new(book.plan(ask, &table()).unwrap());
    let sheet = table();
    let first = walk.next(&book, Some(&sheet));
    assert!(matches!(first, Some(Step::Replay { .. })));
    assert_eq!(walk.next(&book, Some(&sheet)), None);
    walk.checked(true);
    let Some(Step::Brain { request, ask }) = walk.next(&book, Some(&sheet)) else {
        panic!("незнакомое идёт к мозгу")
    };
    assert_eq!(request, "построй график");
    assert!(ask.contains("Уже сделано: закрепи шапку. Сделают после: отсортируй"));
    walk.checked(true);
    // Пока шла просьба, приём забыли: часть уходит мозгу, а не повторяется.
    book.failed("отсортируй по весу по убыванию", &sheet);
    let last = walk.next(&book, Some(&sheet));
    assert!(matches!(last, Some(Step::Brain { .. })));
    walk.checked(false);
    let left = vec!["отсортируй по весу по убыванию".to_owned()];
    assert_eq!(walk.next(&book, Some(&sheet)), Some(Step::Stopped { left }));
}

#[test]
fn a_total_that_reads_as_data_stops_the_rest() {
    let book = book();
    let ask = "закрепи шапку и отсортируй по весу по убыванию";
    let mut walk = Walk::new(book.plan(ask, &table()).unwrap());
    let mut sheet = table();
    let _ = walk.next(&book, Some(&sheet));
    walk.checked(true);
    sheet.last += 1;
    sheet.end = sheet.end.max(sheet.last);
    let next = walk.next(&book, Some(&sheet));
    assert!(matches!(next, Some(Step::Stopped { .. })), "{next:?}");
}

#[test]
fn deeds_split_by_the_answer_lose_nothing() {
    let book = book();
    let ask = "расставь строки по весу от большего, а вес больше 7 пусть будет красным";
    let question = book.parts_question(ask, &table()).unwrap();
    let number = |deed: &str| {
        let line = question.lines().find(|l| l.contains(deed)).unwrap();
        line.split('.').next().unwrap().to_owned()
    };
    let (sort, mark) = (number(". отсортируй"), number(". выдели красным"));
    let made = |reply: String| parts(book.parts_answered(ask, &reply, &table()));
    let all = made(format!("a: {sort} | Вес\na: {mark} | Вес | 7")).unwrap();
    assert!(all.len() == 2 && all.iter().all(|p| p.1), "{all:?}");
    for reply in [
        // Одно дело потеряно, одного приём не знает, число не то, столбец не назван.
        format!("a: {sort} | Вес"),
        format!("a: {sort} | Вес\na: none"),
        format!("a: {sort} | Вес\na: {mark} | Вес | 8"),
        format!("a: {sort} | Цена\na: {mark} | Вес | 7"),
    ] {
        assert_eq!(made(reply.clone()), None, "{reply}");
    }
}

#[test]
fn a_name_does_not_swallow_the_next_deed() {
    let mut book = book();
    let reply = r#"{"name":"x","ops":[{"op":"on_sheet"},{"op":"range","at":"D1","values":[["Чистая прибыль года"]]},{"op":"fill","range":"D2:D6","formula":"=B2*C2"}]}"#;
    let ask = "добавь столбец цена на вес с названием чистая прибыль года";
    book.learn(ask, &table(), reply).unwrap();
    let ask = "добавь столбец цена на вес с названием";
    assert!(
        book.recall(&format!("{ask} доход за месяц"), &table())
            .is_some()
    );
    for rest in [
        "итог, закрепи шапку",
        "итог. Закрепи шапку",
        "итог закрепи шапку",
    ] {
        assert_eq!(
            book.recall(&format!("{ask} {rest}"), &table()),
            None,
            "{rest}"
        );
    }
    let both = parts(book.plan(&format!("{ask} итог, закрепи шапку"), &table())).unwrap();
    assert!(both.len() == 2 && both.iter().all(|p| p.1), "{both:?}");
}
