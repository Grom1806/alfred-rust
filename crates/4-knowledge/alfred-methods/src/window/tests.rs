use super::*;

fn scene(groups: &[&[&str]]) -> Scene {
    let labels = groups.iter().zip(0..).flat_map(|(names, group)| {
        names.iter().map(move |n| Label {
            name: (*n).to_owned(),
            group,
            toggles: *n == "Жирный",
        })
    });
    Scene {
        labels: labels.collect(),
    }
}

fn program() -> Scene {
    scene(&[
        &["Главная", "Вставка", "Вид"],
        &["Цвет текста", "Заливка"],
        &["Красный", "Синий", "Темно-красный"],
        &["Ширина", "Высота"],
        &["Слева", "Справа"],
        &["Удалить", "Слева"],
        &["Жирный", "Зачеркнутый"],
    ])
}

fn lines(request: &str, way: &Way) -> Option<Vec<String>> {
    way.bind(request, &program()).map(|d| d.lines)
}

#[test]
fn a_neighbour_of_the_shown_item_needs_no_brain() {
    let shown = ["press Главная", "expand Цвет текста", "press Красный"];
    let way = Way::learn("сделай текст красным", &program(), &shown, None).unwrap();
    assert_eq!(
        lines("сделай текст синим", &way).unwrap(),
        ["press Главная", "expand Цвет текста", "press Синий"]
    );
    // Часть подписи, подпись из другого места, лишнее слово.
    for other in [
        "сделай текст темным",
        "сделай текст заливкой",
        "сделай текст синим и жирным",
        "не сделай текст синим",
    ] {
        assert_eq!(lines(other, &way), None, "{other}");
    }
    // Программа обновилась, пути больше нет.
    let new = scene(&[&["Красный", "Синий"]]);
    assert_eq!(way.bind("сделай текст синим", &new), None);
}

#[test]
fn numbers_and_quotes_go_where_they_were_said() {
    let shown = ["set Ширина = 10", "type Итог"];
    let ask = "поставь ширину 10 и напиши «Итог»";
    let way = Way::learn(ask, &program(), &shown, Some("text = Итог")).unwrap();
    let done = way
        .bind("поставь высоту 25 и напиши «План»", &program())
        .unwrap();
    assert_eq!(done.lines, ["set Высота = 25", "type План"]);
    assert_eq!(done.check.as_deref(), Some("text = План"));
    assert_eq!(lines("поставь высоту 25 и напиши «a = b»", &way), None);
}

#[test]
fn what_the_owner_did_not_say_is_not_learned() {
    let learn = |ask, line| Way::learn(ask, &program(), &[line], None).unwrap_err();
    assert_eq!(learn("сделай шире", "set Ширина = 24"), Unfit::Unsaid);
    assert_eq!(learn("нажми 3 раза", "key tab tab tab"), Unfit::Unused);
    assert_eq!(learn("масштаб 150", "press 150%"), Unfit::Unsaid);
    assert_eq!(learn("открой вкладку", "press Вид"), Unfit::Fixed);
    assert_eq!(learn("запусти 3", "open notepad"), Unfit::Line);
    // Подпись есть в двух местах окна: которое нажмётся, неизвестно.
    assert_eq!(learn("поставь слева", "press Слева"), Unfit::Fixed);
    // Имя с экрана и имя в просьбе.
    assert_eq!(learn("ширина 10", "press Петров Иван"), Unfit::Unsaid);
    for ask in ["ширина 10 для Петрова", "ширина 10 для Белова"] {
        assert_eq!(learn(ask, "set Ширина = 10"), Unfit::Word, "{ask}");
    }
    // Включено ли уже, строка не говорит.
    assert_eq!(learn("сделай жирным", "toggle Жирный"), Unfit::Line);
    assert_eq!(learn("сделай жирным", "press Жирный"), Unfit::Line);
    // Дробь меняет вид только вместе с показом.
    assert_eq!(learn("ширина 1,5", "set Ширина = 1.5"), Unfit::Unsaid);
    let whole = Way::learn("ширина 10", &program(), &["set Ширина = 10"], None).unwrap();
    assert_eq!(lines("ширина 1,5", &whole), None);
    let part = Way::learn("ширина 1,5", &program(), &["set Ширина = 1,5"], None).unwrap();
    assert_eq!(lines("высота 2,25", &part).unwrap(), ["set Высота = 2,25"]);
    let strike = Way::learn(
        "сделай зачеркнутым",
        &program(),
        &["press Зачеркнутый"],
        None,
    );
    assert_eq!(lines("сделай жирным", &strike.unwrap()), None);
}
