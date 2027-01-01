//! Тесты разбора и проверки заданий.

use super::*;

fn job(app: App, ops: &str) -> Result<Spec, OpsError> {
    parse_reply(app, &format!("{{\"name\":\"t\",\"ops\":[{ops}]}}"))
}

#[test]
fn nothing_outside_the_vocabulary_gets_through() {
    for bad in [
        r#"{"op":"save"}"#,
        r#"{"op":"close"}"#,
        r#"{"op":"run_macro","name":"x"}"#,
        r#"{"op":"shell","cmd":"calc"}"#,
        r#"{"op":"paragraph","text":"a","vba":"x"}"#,
    ] {
        assert!(job(App::Word, bad).is_err(), "{bad}");
    }
    for bad in [
        "=cmd|'/c calc'!A1",
        r#"=HYPERLINK(\"http://x\")"#,
        "=WEBSERVICE(A1)",
        "='[b.xlsx]S'!A1",
    ] {
        let op = format!(r#"{{"op":"range","at":"A1","values":[["{bad}"]]}}"#);
        assert!(job(App::Excel, &op).is_err(), "{bad}");
    }
    assert!(
        job(
            App::Excel,
            r#"{"op":"range","at":"A1","values":[["=ROUND(SUM(B2:B4)/3,1)"]]}"#
        )
        .is_ok()
    );
}

/// Лишняя запятая в ответе мозга не стоит всего дела, а запятые внутри слов остаются.
#[test]
fn a_loose_comma_does_not_lose_the_whole_job() {
    let reply = r#"{"name":"t","ops":[{"op":"range","at":"A1","values":[["а,]",1,],]},]}"#;
    let spec = parse_reply(App::Excel, reply).unwrap();
    let Op::Range { values, .. } = &spec.ops[0] else {
        panic!("{spec:?}");
    };
    assert!(matches!(&values[0][0], Cell::Text(t) if t == "а,]"));
}

#[test]
fn caps_and_order_are_enforced() {
    let slide = r#"{"op":"add_slide"}"#;
    let many = vec![slide; MAX_OPS + 1].join(",");
    assert!(job(App::PowerPoint, &many).is_err());
    let textbox = r#"{"op":"textbox","x":0,"y":0,"w":10,"h":10,"text":"a"}"#;
    assert!(job(App::PowerPoint, textbox).is_err(), "no slide yet");
    assert!(job(App::Word, slide).is_err(), "wrong program");
    let long = format!(r#"{{"op":"paragraph","text":"{}"}}"#, "а".repeat(4001));
    assert!(job(App::Word, &long).is_err());
}

#[test]
fn new_document_only_when_asked() {
    assert!(wants_new("новую презентацию про сон"));
    assert!(!wants_new("презентацию про сон и про всё новое"));
    // Часть открытого документа новым документом не бывает.
    for part in [
        "Добавь новый слайд с тремя пунктами про сроки",
        "add a new slide with three points",
        "добавь новый столбец «Сумма» в таблицу",
        "вставь новую красивую диаграмму",
        "Вставь новую таблицу на слайд 3",
        "впиши новый заказ: Сафина, цена шестьдесят",
        "новую таблицу на третий слайд",
        "добавь новую тему в презентацию",
        "новую тему в презентацию",
        "добавь заказы в новую таблицу на третьем слайде",
    ] {
        assert!(!wants_new(part), "{part}");
    }
    for whole in [
        "сделай новую таблицу со столбцами",
        "новую листовку",
        "новую презентацию на основе таблицы",
        "новый план",
        "впиши заказы в новую таблицу",
        "впиши это в новый документ",
        "добавь заказы в новую таблицу",
    ] {
        assert!(wants_new(whole), "{whole}");
    }
    assert!(wants_change("в этом документе шрифт Arial"));
    assert!(wants_change("поставь поля 2 см"));
    assert!(!wants_change("отчёт про сон шрифтом Arial"));
    assert!(App::Word.suits("отчёт о продажах"));
    assert!(!App::Word.suits("рыжего кота"));
    assert!(App::Word.suits("шапку прижми вправо") && App::Word.suits("перепиши повежливее"));
    assert!(wants_change("пронумеруй страницы") && !wants_change("полёт птицы"));
    for text in [
        "подпиши снизу Иван",
        "шапку по центру",
        "заголовок красным",
        "сделай текст крупнее",
        "напиши внизу дату",
        "поофициальнее",
        "какой срок указан",
        "о чём тут",
    ] {
        assert!(App::Word.suits(text), "{text}");
    }
    for picture in [
        "кота с текстом привет",
        "кота в шапке",
        "дом и дерево внизу",
        "солнце внизу",
        "герб какой-нибудь красивый",
        "какой-нибудь герб",
        "условный знак",
        "design",
        "sword",
        "планету",
    ] {
        assert!(!App::Word.suits(picture), "{picture}");
    }
    assert!(App::Word.suits("объяснительная директору школы о том, почему Петя опоздал на урок"));
    // Просьба к листу без слова «таблица» это не картинка.
    assert!(App::Excel.suits("добавь столбец Сумма = цена на количество"));
    assert!(App::Excel.suits("add column Sum = Price * Quantity"));
    assert!(!App::Excel.suits("рисунок рыжего кота"));
    assert!(!App::Excel.suits("cat"));
}

#[test]
fn prompt_examples_pass_validation() {
    for app in [App::PowerPoint, App::Word, App::Excel] {
        let example = alfred_plan::office_example(app.title());
        parse_reply(app, example).unwrap();
    }
}

#[test]
fn a_reply_in_pieces_gives_each_finished_op_once() {
    for app in [App::Excel, App::Word, App::PowerPoint] {
        let reply = format!(
            "Вот \"так\":\n```json\n{}\n```",
            alfred_plan::office_example(app.title())
        );
        let whole = parse_reply(app, &reply).unwrap().ops;
        let mut stream = Stream::new(app);
        let mut got = Vec::new();
        let mut early = 0;
        for piece in reply.chars() {
            got.extend(stream.push(&piece.to_string()).unwrap());
            early = early.max(got.len());
        }
        got.extend(stream.finish().unwrap());
        assert_eq!(got, whole, "{app:?}");
        // Всё выходит по одной операции (слайды по одному) ещё до конца ответа.
        assert_eq!(early, whole.len(), "{app:?}");
    }
}

#[test]
fn an_unfinished_or_refused_op_is_never_given_out() {
    let mut cut = Stream::new(App::Excel);
    let given = cut
        .push(
            r#"{"name":"t","ops":[{"op":"freeze","rows":1},{"op":"range","at":"A1","values":[["a}"#,
        )
        .unwrap();
    assert_eq!(given.len(), 1);
    assert!(cut.finish().is_err());

    // Негодная операция названа по номеру, следующие за ней годные выходят.
    let mut mixed = Stream::new(App::Excel);
    let given = mixed
        .push(r#"{"name":"t","ops":[{"op":"freeze","rows":1},{"op":"sort","by":"x"},{"op":"save"},{"op":"autofit"}]}"#)
        .unwrap();
    assert_eq!(given.len(), 2);
    let numbers: Vec<usize> = mixed.rejected().iter().map(|r| r.0).collect();
    assert_eq!(numbers, [1, 2]);
    assert_eq!(mixed.finish(), Ok(Vec::new()));
}

/// Слайд отдаётся, как только дописано его описание, в теме, названной раньше.
#[test]
fn a_slide_comes_out_as_soon_as_it_is_written() {
    let mut stream = crate::Stream::new(App::PowerPoint);
    let head = r#"{"name":"т","theme":"midnight","slides":[{"layout":"title","title":"а"}"#;
    let first = stream.push(head).unwrap();
    assert!(matches!(first.last(), Some(crate::Op::SlideDone {})));
    assert!(first.iter().any(|op| matches!(
        op,
        crate::Op::SetBackground { color: Some(c), .. } if c == "#0B1026"
    )));
    assert_eq!(
        stream.push(r#",{"layout":"quote","#).unwrap(),
        Vec::<crate::Op>::new()
    );
    let second = stream.push(r#""text":"б"}]}"#).unwrap();
    assert!(matches!(second.last(), Some(crate::Op::SlideDone {})));
    assert_eq!(stream.finish().unwrap(), Vec::<crate::Op>::new());
}

#[test]
fn mending_never_repeats_what_would_double() {
    let ops = super::parse_reply(
        super::App::Excel,
        r#"{"name":"t","ops":[{"op":"on_sheet"},{"op":"insert_rows","row":2},{"op":"chart","type":"pie","range":"A1:B3"}]}"#,
    )
    .unwrap()
    .ops;
    assert_eq!(super::mend(ops.clone(), "{}").len(), 2);
    assert_eq!(super::mend(ops, r#"{"op":"chart"}"#).len(), 1);
}

#[test]
fn quoted_words_are_allowed_in_formulas_but_nothing_reaches_outside() {
    for ok in [
        "=IF(B2>100,\"дорого\",\"норм\")",
        "=COUNTIF(B2:B9,\">5\")",
        "=A2&\" шт\"",
        "=PMT(B2/12,B3,-B1)",
        "=COUNTA(A2:A9)",
        "=INDEX({\"январь\",\"февраль\",\"март\",\"апрель\",\"май\",\"июнь\",\"июль\",\"август\",\"сентябрь\",\
         \"октябрь\",\"ноябрь\",\"декабрь\"},MONTH(D2))",
    ] {
        assert!(super::safe_formula(ok), "{ok}");
    }
    for bad in [
        "=HYPERLINK(\"http://a\")",
        "=INDIRECT(\"A1\")",
        "=cmd|' /C calc'!A0",
        "=Лист2!A1",
        "=\"a",
        "=WEBSERVICE(\"x\")",
        // В ячейке осталось бы одно первое имя.
        "=UNIQUE(A2:A9)",
    ] {
        assert!(!super::safe_formula(bad), "{bad}");
    }
}

#[test]
fn an_op_named_by_its_key_is_the_same_op() {
    let nested = r#"{"name":"т","ops":[{"edit":{"slide":2,"shape":3,"size":40}},{"move_slide":{"slide":3,"to":2}}]}"#;
    let plain = r#"{"name":"т","ops":[{"op":"edit","slide":2,"shape":3,"size":40},{"op":"move_slide","slide":3,"to":2}]}"#;
    let want = parse_reply(App::PowerPoint, plain).unwrap();
    assert_eq!(parse_reply(App::PowerPoint, nested).unwrap(), want);
    let mut stream = Stream::new(App::PowerPoint);
    assert_eq!(stream.push(nested).unwrap(), want.ops);
    // Обычное имя фигуры узнаётся, а об ошибке говорится по существу.
    let shape = |kind: &str| {
        let ops = format!(
            r#"{{"name":"т","ops":[{{"on_slide":{{"slide":1}}}},{{"shape":{{"kind":"{kind}","x":66,"y":128,"w":120,"h":6}}}}]}}"#
        );
        parse_reply(App::PowerPoint, &ops)
    };
    assert!(shape("rectangle").is_ok());
    let why = format!("{:?}", shape("blob").unwrap_err());
    assert!(why.contains("blob"), "{why}");
}

#[test]
fn deleting_needs_a_direct_request() {
    for asked in [
        "удали последний слайд",
        "убери поставщика",
        "не нужен третий слайд, удали его",
    ] {
        assert!(super::wants_delete(asked), "{asked}");
    }
    for not in [
        "ничего не удаляй, добавь строку",
        "презентация про удалённую работу",
        "слайд про стереотипы",
        "что удалось за год",
        "удалять не надо",
    ] {
        assert!(!super::wants_delete(not), "{not}");
    }
}

/// Правка и ответ в одном: ответ не обрывает поток, а пустая правка слайда не считается сделанной.
#[test]
fn a_reply_may_change_and_answer_but_an_edit_must_change_something() {
    let answer = r#""answer":"Теперь четыре""#;
    for (app, body) in [
        (
            App::Word,
            r#""ops":[{"op":"insert_paragraphs","after":3,"texts":["Амур"]}]"#,
        ),
        (App::Excel, r#""ops":[{"op":"on_sheet"},{"op":"filter"}]"#),
        (
            App::PowerPoint,
            r#""slides":[{"layout":"title","title":"Амур"}]"#,
        ),
    ] {
        let reply = format!(r#"{{"name":"т",{body},{answer}}}"#);
        let mut stream = Stream::new(app);
        let live = stream.push(&reply).unwrap();
        assert!(!live.is_empty() && stream.rejected().is_empty(), "{app:?}");
        assert_eq!(stream.finish(), Ok(Vec::new()), "{app:?}");
        assert_eq!(crate::answer_text(&reply).as_deref(), Some("Теперь четыре"));
    }
    let empty = r#"{"name":"т","ops":[{"op":"edit","slide":2,"shape":3}]}"#;
    let mut stream = Stream::new(App::PowerPoint);
    assert_eq!(stream.push(empty), Ok(Vec::new()));
    assert!(stream.rejected()[0].1.contains("changes nothing"));
}

/// Большие дела 25.12: мозг пишет евро с пометкой языка, вид отклоняли, и таблица оставалась без файла.
#[test]
fn money_and_colour_marks_are_part_of_a_number_format() {
    for (format, good) in [
        ("#,##0 [$€-x-euro2]", true),
        ("[$-FC19]dd mmmm yyyy", true),
        ("#,##0.00 [$₽-419];[Red]-#,##0.00 [$₽-419]", true),
        ("[$€-407", false),
        ("[Книга2.xlsx]Лист1!A1", false),
        ("[$a|b]0", false),
    ] {
        let ops = format!(r#"{{"op":"number_format","range":"B2:B4","format":"{format}"}}"#);
        assert_eq!(job(App::Excel, &ops).is_ok(), good, "{format}");
    }
}
