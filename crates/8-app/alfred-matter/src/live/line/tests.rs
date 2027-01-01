use super::*;
use crate::shape::Relief;

fn heard(lines: &str) -> (Arc<Inbox>, usize) {
    let inbox = Inbox::default();
    let mut input = lines.as_bytes();
    let mut rings = 0;
    while let Some(line) = next_line(&mut input) {
        rings += usize::from(inbox.hear(&line));
    }
    (Arc::new(inbox), rings)
}

#[test]
fn the_newest_wish_wins_and_nonsense_is_skipped() {
    let cases = [
        (r#"{"state":"listen"}"#, Some(Wish::Listen)),
        (
            r#"{"state":"do","what":"count"}"#,
            Some(Wish::Do(Deed::Count)),
        ),
        (
            r#"{"state":"do","what":"танец"}"#,
            Some(Wish::Do(Deed::Other)),
        ),
        (r#"{"state":"do"}"#, Some(Wish::Do(Deed::Other))),
        (
            r#"{"state":"ask","text":"Удалить?"}"#,
            Some(Wish::Ask("Удалить?".into())),
        ),
        (r#"{"state":"say"}"#, Some(Wish::Say("".into()))),
        (
            r#"{"state":"think","talk":true}"#,
            Some(Wish::Talk(Turn::Think, "".into())),
        ),
        (
            r#"{"state":"ask","text":"А потом?","talk":true}"#,
            Some(Wish::Talk(Turn::Say, "А потом?".into())),
        ),
        // Дело прерывает и беседу.
        (
            r#"{"state":"do","what":"find","talk":true}"#,
            Some(Wish::Do(Deed::Find)),
        ),
        (r#"{"state":"летать"}"#, None),
        (r#"{"state":"rest","нога":1}"#, None),
        (r#"{"level":0.5}"#, None),
        ("привет", None),
        ("", None),
    ];
    for (line, wish) in cases {
        assert_eq!(heard(line).0.take(), wish, "{line}");
    }
    let (inbox, rings) =
        heard("{\"state\":\"think\"}\r\nчушь\n{\"state\":\"done\"}\n{\"level\":1}\n");
    assert_eq!(
        (inbox.take(), inbox.take(), rings),
        (Some(Wish::Done), None, 2)
    );
    assert!(inbox.level() > 0.9 && inbox.quiet() < 1.0);
}

#[test]
fn a_show_keeps_its_order_until_something_else_is_asked() {
    let show = "{\"draw\":\"use sea\"}\n\
                {\"state\":\"say\",\"text\":\"Море\",\"show\":true,\"seconds\":2}\n\
                {\"draw\":\"use sea\"}\n\
                {\"state\":\"say\",\"text\":\"и облако\",\"show\":true}\n\
                {\"draw\":\"use cloud\"}\n{\"draw\":\"end\"}\n";
    let (inbox, rings) = heard(show);
    assert_eq!((inbox.take(), rings), (Some(Wish::Show(1)), 5));
    let cues: Vec<Cue> = std::iter::from_fn(|| inbox.cue(1, true)).collect();
    let phrase = |text: &str, seconds| Cue::Phrase {
        text: text.into(),
        seconds,
    };
    let line = |line: &str| Cue::Line(line.into());
    let right = [
        phrase("Море", Some(2.0)),
        line("use sea"),
        phrase("и облако", None),
        line("use cloud"),
        Cue::End,
    ];
    assert_eq!(cues, right);

    let (inbox, _) = heard(&format!(
        "{show}{{\"state\":\"listen\"}}\n{{\"draw\":\"end\"}}\n"
    ));
    assert_eq!(
        (inbox.take(), inbox.cue(1, true)),
        (Some(Wish::Listen), None)
    );
    let (inbox, _) = heard(&format!("{show}{{\"state\":\"rest\"}}\n{show}"));
    assert_eq!(
        (inbox.take(), inbox.cue(1, true)),
        (Some(Wish::Show(2)), None)
    );
    assert!(inbox.cue(2, true).is_some());
}

#[test]
fn a_deed_plays_its_scene_and_the_answer_goes_under_it() {
    let deed = r#"{"state":"do","what":"copy","names":["a.docx","Архив"]}"#;
    let (inbox, _) = heard(deed);
    assert_eq!(inbox.take(), Some(Wish::Work(1)));
    let cues = |inbox: &Inbox| std::iter::from_fn(|| inbox.cue(1, true)).collect::<Vec<Cue>>();
    let has = |cues: &[Cue], text: &str| {
        let is_in = |cue: &Cue| matches!(cue, Cue::Line(line) if line.contains(text));
        cues.iter().any(is_in)
    };
    let shown = cues(&inbox);
    assert!(has(&shown, "a.docx") && has(&shown, "Архив") && !shown.contains(&Cue::End));

    // Итог доигрывает ту же сцену настоящим именем, и только раз. Чужому итогу и концу всей работы
    // она не подчиняется, а галочка поверх неё не встаёт.
    let done = r#"{"state":"done","what":"copy","names":["a (2).docx","Архив"]}"#.as_bytes();
    assert!(!inbox.hear(deed.as_bytes()));
    assert!(!inbox.hear(br#"{"state":"done","what":"move"}"#));
    assert!(inbox.hear(done) && !inbox.hear(done) && !inbox.hear(br#"{"state":"done"}"#));
    let shown = cues(&inbox);
    assert!(has(&shown, "a (2).docx") && shown.last() == Some(&Cue::End));
    // Сказанное приходит целиком, а под сценой каждый раз видно только новое.
    let say = |text: &str| format!("{{\"state\":\"say\",\"text\":\"{text}\"}}");
    let phrase = |text: &str| Cue::Phrase {
        text: text.into(),
        seconds: None,
    };
    inbox.hear(say("Скопировал.").as_bytes());
    inbox.hear(say("Скопировал. Что ещё?").as_bytes());
    assert_eq!(cues(&inbox), [phrase("Скопировал."), phrase("Что ещё?")]);
    assert_eq!(inbox.take(), None);
    // Длинному ответу нужен лист.
    let long = "слово ".repeat(BRIEF / 5);
    inbox.hear(say(&long).as_bytes());
    assert_eq!(inbox.take(), Some(Wish::Say(long.into())));

    // Другое дело начинает сцену заново, а слова хозяин видит один раз.
    let press = |state: &str, name: &str| {
        format!(r#"{{"state":"{state}","what":"press","names":["{name}"]}}"#)
    };
    let (said, first) = (say("Сейчас."), press("do", "Да"));
    let (inbox, _) = heard(deed);
    assert!(has(&cues(&inbox), "a.docx"));
    for line in [&said, &first, &said] {
        inbox.hear(line.as_bytes());
    }
    let shown = cues(&inbox);
    assert_eq!(shown.first(), Some(&phrase("Сейчас.")));
    let same = shown.iter().filter(|cue| **cue == phrase("Сейчас."));
    assert!(same.count() == 1 && shown[1] == Cue::Anew);
    assert!(has(&shown, "use button") && !has(&shown, "a.docx"));
    // То же дело подряд её продолжает. Руки быстрее картинки: лишних движений нет, подпись есть.
    inbox.hear(press("done", "Да").as_bytes());
    assert!(has(&cues(&inbox), "go button"));
    inbox.hear(press("do", "Дальше").as_bytes());
    let shown = cues(&inbox);
    assert!(has(&shown, "Дальше") && !has(&shown, "go ") && !shown.contains(&Cue::Anew));
    // Неудачу видно и тогда. А пробуют после неё заново: вещи снова должны стоять ровно.
    inbox.hear(press("fail", "Дальше").as_bytes());
    assert!(has(&cues(&inbox), "go hand"));
    inbox.hear(press("do", "Ещё").as_bytes());
    assert_eq!(cues(&inbox).first(), Some(&Cue::Anew));
}

/// Руки быстрее глаз: следующая сцена ждёт, пока рассмотрят стоящую. Из многих ждущих видны первая и
/// самая новая, а из одинаковых подряд последняя. Слова же слышно сейчас, и они идут под той, что
/// стоит.
#[test]
fn the_next_scene_waits_until_the_standing_one_is_seen() {
    let deed = |what: &str, name: &str| {
        format!("{{\"state\":\"do\",\"what\":\"{what}\",\"names\":[\"{name}\"]}}\n")
    };
    let (inbox, _) = heard(&deed("copy", "a.docx"));
    let hear = |what: &str, name: &str| inbox.hear(deed(what, name).trim_end().as_bytes());
    // Сколько отдаст показ, пока стоящую сцену не рассмотрели, и что придёт ей на смену.
    let stands = || std::iter::from_fn(|| inbox.cue(1, false)).collect::<Vec<Cue>>();
    let next = || {
        assert_eq!(inbox.cue(1, true), Some(Cue::Anew));
        stands()
    };
    let has = |cues: &[Cue], text: &str| {
        let is_in = |cue: &Cue| matches!(cue, Cue::Line(line) if line.contains(text));
        cues.iter().any(is_in)
    };
    assert!(has(&next(), "a.docx") && !inbox.has_next(1));
    // Итог стоящей виден, даже если следующее дело началось в тот же миг.
    inbox.hear(r#"{"state":"done","what":"copy","names":["a (2).docx"]}"#.as_bytes());
    for (what, name) in [("press", "Да"), ("look", "прайс"), ("look", "отчёт")] {
        hear(what, name);
    }
    inbox.hear(r#"{"state":"say","text":"Ищу отчёт.","busy":true}"#.as_bytes());
    let said = Cue::Phrase {
        text: "Ищу отчёт.".into(),
        seconds: None,
    };
    let still = stands();
    assert!(has(&still, "a (2).docx") && still.last() == Some(&said));
    assert!(inbox.has_next(1) && has(&next(), "Да") && inbox.has_next(1));
    let look = next();
    assert!(has(&look, "отчёт") && !has(&look, "прайс") && !inbox.has_next(1));
    // Дел больше, чем успеть показать: первое и последнее.
    for (what, name) in [("press", "Да"), ("look", "прайс"), ("tab", "Почта")] {
        hear(what, name);
    }
    assert!(has(&next(), "Да") && has(&next(), "Почта") && !inbox.has_next(1));
}

/// Страница на сайтах одна: другое дело на ней продолжает стоящую картину, а не начинает её
/// глобусом. Лишнее от прошлого дела уходит, а делу о файлах нужна своя картина.
#[test]
fn deeds_on_a_page_go_on_with_it() {
    let (inbox, _) = heard(r#"{"state":"do","what":"search","names":["лекция"]}"#);
    let hear = |state: &str, what: &str, name: &str| {
        let line = format!(r#"{{"state":"{state}","what":"{what}","names":["{name}"]}}"#);
        assert!(inbox.hear(line.as_bytes()));
        let line = |cue| match cue {
            Cue::Line(line) => Some(line.into_string()),
            Cue::Anew => Some("новая картина".to_owned()),
            _ => None,
        };
        let cues = std::iter::from_fn(|| inbox.cue(1, true));
        cues.filter_map(line).collect::<Vec<String>>().join("\n")
    };
    assert!(hear("done", "search", "лекция").contains("label page лекция"));
    let read = hear("do", "read", "");
    assert!(read.contains("drop a\ndrop b\nlabel page") && read.contains("use glasses"));
    assert!(!read.contains("новая картина") && !read.contains("drop page"));
    hear("done", "read", "");
    assert!(hear("do", "copy", "a.docx").contains("новая картина"));
}

#[test]
fn a_window_is_carried_only_by_the_deed_itself() {
    let window = r#""window":{"id":7,"from":[0,0,800,600],"to":[1920,0,2720,600]}"#;
    let deed = format!(r#"{{"state":"do","what":"screen",{window}}}"#);
    let carried = Carried {
        id: 7,
        from: [0, 0, 800, 600],
        to: [1920, 0, 2720, 600],
    };
    // Окно на месте: галочка поверх него не встаёт, а неудача и слова видны как всегда.
    let done = r#"{"state":"done","what":"screen"}"#;
    let (inbox, rings) = heard(&format!("{deed}\n{done}\n{{\"state\":\"done\"}}\n"));
    assert_eq!((inbox.take(), rings), (Some(Wish::Carry(carried)), 1));
    assert!(inbox.hear(br#"{"state":"fail"}"#) && inbox.hear(br#"{"state":"done"}"#));
    assert_eq!(inbox.take(), Some(Wish::Done));
    // Он говорит и везёт сразу: слова ждут своей очереди, а не отменяют окно.
    let (inbox, _) = heard(&format!(
        "{deed}\n{{\"state\":\"say\",\"text\":\"Переношу\",\"busy\":true}}\n"
    ));
    let wishes = [inbox.take(), inbox.take(), inbox.take()];
    let said = Some(Wish::Say("Переношу".into()));
    assert_eq!(wishes, [Some(Wish::Carry(carried)), said, None]);

    // Строка картины приходит от мозга, и окна она назвать не может.
    let drawn = deed.replace('"', "\\\"");
    let show = r#"{"state":"say","text":"Смотрите","show":true}"#;
    let (inbox, _) = heard(&format!("{show}\n{{\"draw\":\"{drawn}\"}}\n"));
    assert_eq!(inbox.take(), Some(Wish::Show(1)));
    let cues: Vec<Cue> = std::iter::from_fn(|| inbox.cue(1, true)).collect();
    assert!(matches!(&cues[..], [Cue::Phrase { .. }, Cue::Line(line)] if **line == deed));
}

#[test]
fn busy_hands_are_told_with_every_wish() {
    let say = r#"{"state":"say","text":"Рисую","busy":true}"#;
    assert!(heard(say).0.is_busy());
    let (inbox, _) = heard(&format!(
        "{say}\n{{\"state\":\"say\",\"text\":\"Рисую\"}}\n"
    ));
    assert!(!inbox.is_busy());
}

#[test]
fn a_line_without_end_does_not_fill_the_memory() {
    let mut long = format!(r#"{{"state":"say","text":"{}"}}"#, "я".repeat(LONGEST));
    long.push_str("\n{\"state\":\"rest\"}");
    assert_eq!(heard(&long).0.take(), Some(Wish::Rest));
}

#[test]
fn the_end_of_input_is_heard() {
    let (tell, wait) = std::sync::mpsc::channel();
    let inbox = Inbox::listen(&b"{\"state\":\"think\"}\n"[..], move || {
        let _ = tell.send(());
    });
    assert!(wait.recv().is_ok() && wait.recv().is_ok());
    assert_eq!(inbox.take(), Some(Wish::Think));
    assert!(inbox.is_closed() && inbox.level() < 0.01);
}

#[test]
fn an_alarm_waits_beside_the_wishes_and_never_replaces_them() {
    let (inbox, rings) = heard(concat!(
        "{\"open\":true}\n{\"open\":true}\n",
        "{\"state\":\"listen\"}\n",
        "{\"warn\":{\"id\":7,\"text\":\"Отправлю Ивану\",\"ms\":3000}}\n",
        "{\"warn\":{\"id\":7}}\n",
        "{\"red\":{\"id\":8,\"title\":\"Полный доступ\",\"yes\":\"Включить\"}}\n",
        "{\"red\":{\"title\":\"без номера\"}}\n",
    ));
    assert_eq!(rings, 5);
    assert!(inbox.is_open());
    let alarms: Vec<_> = std::iter::from_fn(|| inbox.alarm()).collect();
    let [Alarm::Warn(burns), Alarm::Warn(leaves), Alarm::Red(red)] = &alarms[..] else {
        panic!("{alarms:?}");
    };
    assert_eq!(
        (burns.id, burns.ms, &*burns.text),
        (7, 3000, "Отправлю Ивану")
    );
    assert!(leaves.id == 7 && leaves.text.is_empty());
    assert!(red.id == 8 && !red.is_empty());
    assert_eq!(inbox.take(), Some(Wish::Listen));
}

/// Значок стоит со сценой до самого конца, хотя итог о нём не говорит. А если его нет, строка с
/// адресом значит ровно то же, что и без него.
#[test]
fn an_icon_stays_with_its_scene_and_its_absence_changes_nothing() {
    let scene = |inbox: &Inbox, icon: &str| {
        let begins = format!(r#"{{"state":"do","what":"less","names":["Блокнот"]{icon}}}"#);
        assert!(inbox.hear(begins.as_bytes()));
        assert!(
            !inbox.hear(begins.as_bytes()),
            "то же дело второй раз не начинается"
        );
        assert!(inbox.hear(r#"{"state":"done","what":"less","names":["Блокнот"]}"#.as_bytes()));
        std::iter::from_fn(|| inbox.cue(1, true)).collect::<Vec<_>>()
    };
    let address = r#","icon":"C:\\Блокнот.lnk""#;
    let missing = Inbox {
        icons: Icons::new(|_| None),
        ..Inbox::default()
    };
    let plain = scene(&missing, address);
    assert_eq!(plain, scene(&Inbox::default(), ""));
    let found = Inbox {
        icons: Icons::new(|_| Relief::new([8, 8], &[[200, 40, 30, 255]; 64])),
        ..Inbox::default()
    };
    let own = scene(&found, address);
    assert!(matches!(own[..], [Cue::Anew, Cue::Hang(_), ..]));
    let says = |start: &str| {
        let is_it = |cue: &&Cue| matches!(cue, Cue::Line(line) if line.starts_with(start));
        own.iter().filter(is_it).count()
    };
    assert_eq!((says("use icon as mark "), says("go mark ")), (1, 1));
    assert_eq!(own.len(), plain.len() + 5);
}

#[test]
fn a_sign_lies_over_the_picture_until_something_else_is_said() {
    let show = "{\"state\":\"say\",\"text\":\"Вот.\",\"show\":true}\n";
    let (inbox, _) = heard(&format!("{show}{{\"sign\":\"listen\"}}\n"));
    // Картина та же: новой просьбы знак не приносит.
    assert_eq!(inbox.take(), Some(Wish::Show(1)));
    assert_eq!(inbox.sign(), Some(Sign::Listen));
    assert!(inbox.cue(1, true).is_some());
    for next in [
        show,
        "{\"state\":\"do\",\"what\":\"find\"}\n",
        "{\"sign\":\"off\"}\n",
    ] {
        let (inbox, _) = heard(&format!("{show}{{\"sign\":\"think\"}}\n{next}"));
        assert_eq!(inbox.sign(), None, "{next}");
    }
}

/// «Убери это» и новое раздумье приходят одной пачкой: убрать всё равно надо сразу.
#[test]
fn a_wish_to_clear_the_screen_outlives_the_next_one() {
    let inbox = Inbox::default();
    inbox.hear(br#"{"state":"rest","now":true}"#);
    inbox.hear(br#"{"state":"think"}"#);
    assert_eq!(inbox.take(), Some(Wish::Think));
    assert!(inbox.takes_haste() && !inbox.takes_haste());
}
