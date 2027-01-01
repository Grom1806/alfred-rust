//! Окно целиком: рука, новое описание, закрыли и открыли снова.

use serde_json::{Value, json};

use super::flow::Guess;
use super::*;
use crate::kit::{Dot, Hands, Mark, Scene};

/// Окно и рука над ним.
struct Stage {
    own: Own,
    hands: Hands,
    scene: Scene,
    now: f64,
    size: [f32; 2],
}

/// Папка данных на одну проверку: окна пишут сюда сами, и следующий запуск не должен их найти.
struct Home(std::path::PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let name = format!("alfred-{name}-{}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn store(&self) -> Store {
        Store::new(&self.0)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn plan(line: Value) -> Plan {
    serde_json::from_value(line).unwrap()
}

impl Stage {
    fn new(line: Value, store: &Store) -> Self {
        let own = Own::new(plan(line), Look::default(), store, || 10_800.0);
        Self {
            size: own.manner().size,
            own,
            hands: Hands::default(),
            scene: Scene::default(),
            now: 1.0,
        }
    }

    /// Нарисовать кадр. Ответ: через сколько нужен следующий.
    fn frame(&mut self) -> Option<f64> {
        self.now += 0.05;
        self.hands.room = self.size;
        self.hands.begin(self.now);
        let paint = self.own.paint();
        let mut letters = Guess;
        let mut ui = Ui::new(&mut self.scene, &mut self.hands, &paint, &mut letters);
        let [wide, high] = self.size;
        let body = Rect::new(0.0, 46.0, wide, high - 46.0);
        self.own.draw(&mut ui, body);
        self.hands.end()
    }

    /// Нажать на эти слова там, где они нарисованы.
    fn tap(&mut self, words: &str) {
        self.frame();
        let place = self.scene.under.iter().find_map(|mark| match mark {
            Mark::Words { text, place, .. } if **text == *words => Some(*place),
            _ => None,
        });
        let place = place.unwrap();
        self.hands.point(Some([place.x + 4.0, place.y + 6.0]));
        self.hands.press();
        self.hands.release();
        self.frame();
    }

    /// Строки списка; отмеченные с плюсом.
    fn list(&self) -> Vec<String> {
        let kept = serde_json::to_value(self.own.flow.kept(self.now)).unwrap();
        let rows = kept[0]["has"]["rows"].as_array().unwrap().iter();
        let row = |row: &Value| {
            let mark = if row["done"] == true { "+" } else { "" };
            format!("{mark}{}", row["text"].as_str().unwrap())
        };
        rows.map(row).collect()
    }
}

#[test]
fn marks_survive_a_new_description_and_a_closed_window() {
    let home = Home::new("own-marks");
    let store = home.store();
    let was = json!({"name": "Покупки", "blocks": [{"list": ["хлеб", "молоко"]}]});
    let mut stage = Stage::new(was, &store);
    stage.tap("молоко");
    assert_eq!(stage.list(), ["хлеб", "+молоко"]);
    // Альфред дописал сыр и заголовок.
    let news = json!({"name": "Покупки", "blocks": [
        {"head": "На неделю"}, {"list": ["хлеб", "молоко", "сыр"]}
    ]});
    // Новое окно записано сразу, а перемены в нём через полторы секунды.
    let saved = || {
        let files = std::fs::read_dir(home.0.join("panes"))
            .into_iter()
            .flatten();
        files
            .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
            .collect::<String>()
    };
    assert_eq!(saved(), "");
    let from = stage.now;
    stage.own.turn(from, &store);
    assert!(saved().contains("молоко"));
    stage.own.take(Order::Open(Open::Own(plan(news))));
    assert_eq!(stage.list(), ["хлеб", "+молоко", "сыр"]);
    let next = stage.own.next_turn(from).unwrap();
    assert!(next > from + 1.0 && next < from + 1.6);
    stage.own.turn(next - 0.1, &store);
    assert!(!saved().contains("сыр"));
    stage.own.turn(next, &store);
    assert!(saved().contains("сыр"));
    // Окно закрыли и открыли снова одним именем.
    stage.tap("сыр");
    stage.own.leave(stage.now, &store);
    let again = Stage::new(json!({"name": "покупки"}), &store);
    assert_eq!(again.list(), ["хлеб", "+молоко", "+сыр"]);
    // Запись испортилась: вместо окна с ошибкой открывается чистый лист.
    for file in std::fs::read_dir(home.0.join("panes")).unwrap() {
        std::fs::write(file.unwrap().path(), b"{\"name\":").unwrap();
    }
    let clean = Stage::new(json!({"name": "Покупки"}), &store);
    assert_eq!(clean.own.flow.main(), "note");
}

impl Stage {
    /// Каким окно знает мозг.
    fn seen(&mut self) -> Value {
        let mut says = self.own.says().into_iter().rev();
        let inside = says.find_map(|say| match say {
            Say::Inside { blocks, .. } => Some(blocks),
            _ => None,
        });
        inside.unwrap()
    }

    /// Дописать строку в список с клавиатуры.
    fn add(&mut self, text: &str) {
        text.chars().for_each(|letter| self.hands.write(letter));
        self.frame();
        self.hands.key(Key::Enter);
        self.frame();
    }
}

#[test]
fn the_brain_changes_only_what_it_saw() {
    let home = Home::new("own-seen");
    let store = home.store();
    let mut stage = Stage::new(
        json!({"name": "Покупки", "list": ["хлеб", "молоко"]}),
        &store,
    );
    stage.tap("молоко");
    stage.add("яйца");
    stage.own.turn(stage.now + 5.0, &store);
    let seen = stage.seen();
    assert_eq!(
        seen,
        json!([{"list": ["хлеб", {"name": "молоко", "done": true}, "яйца"]}])
    );
    // Пока мозг думал, хозяин дописал чай. «Убери яйца, добавь сыр»: чай остаётся.
    stage.add("чай");
    let edit = |list: Value| json!({"name": "Покупки", "blocks": [{"list": list}], "seen": seen});
    let news = edit(json!(["хлеб", "молоко", "сыр"]));
    stage.own.take(Order::Open(Open::Own(plan(news.clone()))));
    assert_eq!(stage.list(), ["хлеб", "+молоко", "сыр", "чай"]);
    stage.own.leave(stage.now, &store);
    // То же с закрытым окном: его правят по записи.
    let seen = stage.seen();
    let row = json!({"name": "хлеб", "done": true});
    let news = json!({"name": "Покупки", "blocks": [{"list": [row, "чай"]}], "seen": seen});
    assert_eq!(Stage::new(news, &store).list(), ["+хлеб", "чай"]);
}

/// Мозг переписывает окно целиком ради одной строки, и таймер в нём не его забота.
#[test]
fn a_rebuilt_window_never_stops_the_clocks_in_it() {
    let home = Home::new("own-clocks");
    let store = home.store();
    let clocks = json!([{"timer": 600, "go": true}, {"watch": {"name": "Бег", "go": true}}]);
    let mut stage = Stage::new(json!({"name": "Кухня", "blocks": clocks}), &store);
    stage.own.turn(1.0, &store);
    stage.now = 101.0;
    stage.own.turn(101.0, &store);
    stage.own.leave(101.0, &store);
    let seen = stage.seen();
    let clocks_at = |left: u32, passed: u32, on: bool| {
        json!([
            {"timer": {"secs": 600, "left": left, "on": on}},
            {"watch": {"name": "Бег", "passed": passed, "on": on}}
        ])
    };
    assert_eq!(seen, clocks_at(500, 100, true));
    // Мозг написал часы коротко, слово в слово или с другим временем: они идут дальше.
    let short = json!([{"timer": 600}, {"watch": "Бег"}, {"list": ["соль"]}]);
    let other = json!([{"timer": 300}, {"watch": "Бег"}]);
    for (blocks, left) in [(short, 499), (seen.clone(), 498), (other, 300)] {
        let news = json!({"name": "Кухня", "blocks": blocks, "seen": seen});
        stage.own.take(Order::Open(Open::Own(plan(news))));
        stage.now += 1.0;
        stage.own.turn(stage.now, &store);
        stage.own.leave(stage.now, &store);
        let now = stage.seen();
        assert_eq!(now[0]["timer"]["left"], left, "{blocks}");
        assert_eq!(
            (&now[0]["timer"]["on"], &now[1]["watch"]["on"]),
            (&json!(true), &json!(true))
        );
        assert_eq!(now[1]["watch"]["passed"], stage.now - 1.0, "{blocks}");
    }
    // В другое окно их переносят такими, какими видели.
    let moved = json!({"name": "Обед", "blocks": clocks_at(42, 7, false)});
    let mut moved = Stage::new(moved, &store);
    assert_eq!(moved.seen(), clocks_at(42, 7, false));
    assert!(moved.asked(json!({"of": "таймер", "go": true})).0);
}

#[test]
fn the_window_grows_with_its_list_until_the_owner_sets_its_size() {
    let home = Home::new("own-size");
    let store = home.store();
    let line = |rows: usize| {
        let rows: Vec<_> = (0..rows).map(|n| format!("вещь {n}")).collect();
        plan(json!({"name": "Сборы", "blocks": [{"list": rows}]}))
    };
    let mut stage = Stage::new(json!({"name": "сборы", "list": ["вещь 0"]}), &store);
    assert_eq!(stage.own.name(), "Сборы");
    let [_, small] = stage.own.manner().size;
    stage.frame();
    stage.own.take(Order::Open(Open::Own(line(9))));
    let [_, high] = stage.own.manner().size;
    assert!(high > small + 200.0);
    // Дописал сам хозяин: то же самое. Начатое слово новое описание не стирает.
    stage.size = stage.own.manner().size;
    "чай".chars().for_each(|letter| stage.hands.write(letter));
    stage.frame();
    stage.own.take(Order::Open(Open::Own(line(10))));
    stage.size = stage.own.manner().size;
    stage.frame();
    stage.hands.key(Key::Enter);
    stage.frame();
    assert_eq!(stage.list().last().map(String::as_str), Some("чай"));
    assert!(stage.own.turn(stage.now, &store));
    let high = high + 2.0 * 46.0;
    assert!((stage.own.manner().size[1] - high).abs() < 0.1);
    // Хозяин сжал окно: дальше оно прокручивается к новому и само не растёт.
    stage.size = [466.0, 300.0];
    stage.frame();
    assert!(stage.own.is_led());
    stage.own.take(Order::Open(Open::Own(line(12))));
    assert!((stage.own.manner().size[1] - high).abs() < 0.1);
    for _ in 0..30 {
        stage.frame();
    }
    let last = stage.scene.under.iter().find_map(|mark| match mark {
        Mark::Words { text, place, .. } if **text == *"вещь 11" => Some(*place),
        _ => None,
    });
    assert!(last.is_some_and(|place| place.y > 60.0 && place.bottom() < 300.0));
}

#[test]
fn the_window_grows_with_larger_letters() {
    let home = Home::new("own-letters");
    let store = home.store();
    let words = "Паспорт лежит в верхнем ящике, билеты в почте. ".repeat(9);
    let line = json!({"name": "Сборы", "blocks": [{"text": words}]});
    let mut stage = Stage::new(line, &store);
    let [_, was] = stage.own.manner().size;
    stage.frame();
    stage.own.wear(Look {
        text: Some(1.2),
        ..Look::default()
    });
    assert!(stage.own.turn(stage.now, &store));
    let [_, now] = stage.own.manner().size;
    assert!(now > was + 20.0, "{was} -> {now}");
}

#[test]
fn every_part_stands_in_the_narrowest_window() {
    let home = Home::new("own-parts");
    let store = home.store();
    let parts = json!({"name": "Всё", "blocks": [
        {"head": "Заголовок длиннее, чем помещается в одну строку узкого окна"}, {"text": "Абзац"},
        {"list": ["хлеб", ""]}, {"list": []}, {"timer": 1, "go": true}, {"watch": "Бег", "go": true},
        {"clock": true}, {"count": {"at": 7, "goal": 5}}, {"count": {"at": 73}},
        {"count": {"goal": 10_000}}, {"number": "около 8 432 шагов", "note": "из 10 000"},
        {"number": "готово"}, {"bars": [["Пн", -3], ["Вт", 0]]}, {"bars": [0]},
        {"table": {"head": ["Имя"], "rows": []}}, {"table": [["Имя", "Лет"], ["Анна", 30], ["Б"]]},
        {"row": [{"buttons": ["Раз", "Два"]}, {"slider": {"at": 40}}, {"choice": ["S", "M"]}]},
        {"row": []}, {"picture": ["#"]}, {"note": "Запись"}, {"graph": 1}
    ]});
    let mut stage = Stage::new(parts, &store);
    let skipped = Say::Skipped {
        name: "Всё".to_owned(),
        parts: vec!["graph".to_owned()],
    };
    assert_eq!(stage.own.says().first(), Some(&skipped));
    for size in [[300.0, 220.0], [470.0, 5_000.0], [1_900.0, 1_000.0]] {
        stage.size = size;
        for _ in 0..30 {
            stage.own.turn(stage.now, &store);
            stage.frame();
        }
        let whole = |dot: &Dot| dot.at[0].is_finite() && dot.at[1].is_finite() && dot.r.is_finite();
        assert!(stage.scene.dots.len() > 20 && stage.scene.dots.iter().all(whole));
    }
    // Время вышло само, и мозг узнаёт, каким окно стало.
    let said = stage.own.says();
    assert_eq!(said.first(), Some(&Say::Rang("Всё".to_owned())));
    assert!(matches!(&said[1..], [Say::Inside { .. }]), "{said:?}");
}

#[test]
fn a_ringing_window_says_once_that_its_owner_answered() {
    let home = Home::new("own-rings");
    let store = home.store();
    let rung = |line: Option<Value>| {
        let mut stage = Stage::new(json!({"name": "Яйца", "blocks": [{"timer": 1}]}), &store);
        stage.asked(json!({"go": true}));
        while !stage.own.flow.rings() {
            stage.frame();
            stage.own.turn(stage.now, &store);
        }
        assert!(stage.own.says().contains(&Say::Rang("Яйца".to_owned())));
        match line {
            Some(line) => {
                let deeds = serde_json::from_value(line).unwrap();
                stage.own.does(&deeds, stage.now);
            }
            None => stage.tap("Стоп"),
        }
        let says = stage.own.says();
        let heard = says.iter().filter(|say| **say == Say::Heard).count();
        (heard, stage.own.flow.rings())
    };
    assert_eq!(rung(None), (1, false));
    for line in [
        json!({"go": false}),
        json!({"press": "Стоп"}),
        json!({"by": 60}),
    ] {
        assert_eq!(rung(Some(line)), (1, false));
    }
    assert_eq!(rung(Some(json!({"tick": "соль"}))), (0, true));
}

#[test]
fn a_window_without_clocks_comes_to_rest() {
    let home = Home::new("own-rest");
    let store = home.store();
    let parts = json!({"name": "Дела", "blocks": [
        {"list": ["хлеб", "молоко"]}, {"count": {"goal": 5}}, {"number": "8 432"}, {"note": ""},
        {"bars": [["Пн", 3], ["Вт", 5]]}, {"table": [["Имя", "Лет"], ["Анна", 30]]},
        {"buttons": ["Раз"]}, {"slider": 40}, {"choice": ["S", "M"]}, {"picture": ["##", "#r"]},
        {"timer": 60}, {"watch": true}
    ]});
    let mut stage = Stage::new(parts, &store);
    stage.size = [500.0, 2_500.0];
    stage.tap("хлеб");
    stage.tap("Раз");
    assert!(stage.frame().is_some());
    let next = (0..40).map(|_| stage.frame()).last();
    assert_eq!(next, Some(None));
}

impl Stage {
    /// Попросить словами. Ответ: сменилось ли что-нибудь, чего здесь нет и какие фразы сказаны.
    fn asked(&mut self, line: Value) -> (bool, Vec<String>, Vec<String>) {
        let deeds = serde_json::from_value(line).unwrap();
        let outcome = self.own.does(&deeds, self.now);
        self.frame();
        let phrase = |say| match say {
            Say::Ask(phrase) => Some(phrase),
            _ => None,
        };
        let asks = self.own.says().into_iter().filter_map(phrase).collect();
        (outcome.changed, outcome.missed, asks)
    }
}

#[test]
fn words_do_in_a_list_what_a_hand_would() {
    let home = Home::new("own-words");
    let store = home.store();
    let list = json!({"list": ["хлеб", "молоко 2 л", "сыр"]});
    let blocks = json!({"name": "Покупки", "blocks": [list, {"note": "раз"}]});
    let mut stage = Stage::new(blocks, &store);
    let [_, small] = stage.own.manner().size;
    let nothing = Vec::<String>::new;
    let done = stage.asked(json!({"tick": "молоко", "add": ["чай", "кофе"]}));
    assert_eq!(done, (true, nothing(), nothing()));
    let whole = ["хлеб", "+молоко 2 л", "сыр", "чай", "кофе"];
    assert_eq!(stage.list(), whole);
    assert!(stage.own.manner().size[1] > small + 80.0);
    // Две строки убраны одной просьбой и возвращаются вместе, а в листе рядом возвращать нечего.
    stage.asked(json!({"remove": ["хлеб", "чай"]}));
    assert_eq!(stage.list(), ["+молоко 2 л", "сыр", "кофе"]);
    stage.asked(json!({"back": true}));
    assert_eq!(stage.list(), whole);
    // Так и было: ничего не сменилось, но ничего и не пропало. А чего нет, то названо.
    let same = stage.asked(json!({"tick": "молоко"}));
    assert_eq!(same, (false, nothing(), nothing()));
    let (is_new, missed, _) = stage.asked(json!({"tick": "кефир", "untick": "молоко", "go": true}));
    assert!(is_new && stage.list()[1] == "молоко 2 л");
    assert_eq!(missed, ["tick кефир", "go"]);
}

#[test]
fn words_turn_the_knobs_and_the_buttons_say_their_phrases() {
    let home = Home::new("own-knobs");
    let store = home.store();
    let parts = json!({"name": "Пульт", "blocks": [
        {"buttons": [{"name": "Выключи экран", "say": "выключи экран"}, "Дальше"]},
        {"count": {"name": "Подходы", "at": 2}}, {"note": {"name": "Мысли", "text": "раз"}},
        {"slider": {"name": "Громкость", "at": 40, "say": "громкость {}"}},
        {"choice": {"name": "Свет", "of": ["Тёплый", "Ночь"], "say": "свет {}"}}
    ]});
    let mut stage = Stage::new(parts, &store);
    for (line, phrase) in [
        (json!({"press": "экран"}), "выключи экран"),
        (json!({"of": "громкость", "set": "60%"}), "громкость 60"),
        (json!({"press": "ночь"}), "свет Ночь"),
    ] {
        let done = stage.asked(line);
        assert_eq!(done, (true, Vec::new(), vec![phrase.to_owned()]));
    }
    let done = stage.asked(json!({"of": "подходы", "by": 3, "add": "два"}));
    // Счётчик не дописывают, а лист назвать забыли: это не угадывается.
    assert_eq!(done, (true, vec!["add".to_owned()], Vec::new()));
    // Число здесь у двоих, и о ком речь, неясно.
    let (is_new, missed, _) = stage.asked(json!({"set": 5, "of": ""}));
    assert!(!is_new && missed.len() == 1, "{missed:?}");
    stage.asked(json!({"add": "два"}));
    let note = |stage: &Stage| stage.own.inside()[2]["note"].clone();
    assert_eq!(note(&stage), "раз\nдва");
    stage.asked(json!({"write": "новое"}));
    assert_eq!(note(&stage), "новое");
    stage.asked(json!({"back": true}));
    assert_eq!(note(&stage), "раз\nдва");
    // «Верни» обходит все стёртые записи и доходит до нынешней: ни одна не пропадает.
    stage.asked(json!({"write": "третье"}));
    for was in ["раз\nдва", "новое", "третье"] {
        stage.asked(json!({"back": true}));
        assert_eq!(note(&stage), was);
    }
    assert_eq!(stage.own.inside()[1]["count"]["at"], 5);
}

/// Счёт и вес просто хранятся: сменили их, и мозгу больше нечего делать.
#[test]
fn a_number_and_a_knob_without_a_phrase_only_remember() {
    let home = Home::new("own-number");
    let store = home.store();
    let parts = json!({"name": "Игра", "blocks": [
        {"number": {"name": "Счёт", "at": 250}}, {"slider": {"name": "Вес", "at": 40}},
        {"choice": {"name": "Размер", "of": ["S", "M"]}}
    ]});
    let mut stage = Stage::new(parts, &store);
    let done = (true, Vec::new(), Vec::new());
    // Число без имени достаётся ползунку, а названное тому, кого назвали.
    for line in [
        json!({"set": 60}),
        json!({"of": "счёт", "by": 120}),
        json!({"set": "M"}),
    ] {
        assert_eq!(stage.asked(line), done);
    }
    let now = stage.own.inside();
    assert_eq!(now[0]["number"]["at"], "370");
    assert_eq!(
        (&now[1]["slider"]["at"], &now[2]["choice"]["at"]),
        (&json!(60), &json!("M"))
    );
}

/// В «Журнале» слова хозяина: на диске они лежат только в памяти, где их достанет «забудь».
#[test]
fn a_passing_window_leaves_no_words_on_disk() {
    let home = Home::new("passing");
    let store = home.store();
    let blocks = json!([{"text": "закрой диспетчер задач"}]);
    let mut own = Stage::new(
        json!({"name": "Журнал", "passing": true, "blocks": blocks}),
        &store,
    );
    own.frame();
    own.own.save(2.0, &store);
    for file in std::fs::read_dir(home.0.join("panes")).unwrap() {
        let kept = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(
            kept.contains("Журнал") && !kept.contains("диспетчер"),
            "{kept}"
        );
    }
}
