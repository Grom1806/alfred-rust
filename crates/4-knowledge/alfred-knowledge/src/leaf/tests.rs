use std::sync::Arc;

use serde_json::{Value, json};

use super::{Deed, Kind, Leaves, Place, Places, Refusal, brief};
use crate::Bank;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// Записи опыта 24.12 (`alfred-audit/learn-3`): двадцать дел в десяти выдуманных программах и два
/// разбора, 203 цитаты.
fn saved() -> Value {
    serde_json::from_str(include_str!("tests/learn-3.json")).unwrap_or_default()
}

fn place(name: &str) -> Place {
    Place::app(name, name, "1")
}

/// Подписи и данные здесь берутся из текста; в жизни их различит вид элемента окна.
fn deed(v: &Value) -> Deed {
    let mut deed = Deed::new(text(&v["mark"]), text(&v["asked"]));
    let place = place(text(&v["prog"]));
    for step in list(&v["steps"]) {
        let (did, saw) = (text(&step[1]), text(&step[2]));
        if did.is_empty() {
            deed.screen(&place, saw);
        } else {
            deed.step(&place, did, saw);
        }
        if let Some((_, typed)) = did.strip_prefix("set ").and_then(|d| d.split_once("::")) {
            deed.own(typed);
        } else if let Some(row) = did.strip_prefix("row ") {
            deed.own(row);
        }
        for line in saw.lines() {
            if let Some(form) = line.strip_prefix("форма: ") {
                for field in form.split("», ") {
                    deed.label(field.split(" = ").next().unwrap_or_default());
                }
            } else if let Some((_, names)) = line.split_once("кнопки: ") {
                names.split(", ").for_each(|n| deed.label(n));
            } else if line.starts_with("список ") {
                deed.label(line);
            } else if let Some((_, said)) = line.split_once("внизу окна: ") {
                deed.label(said);
            }
        }
    }
    deed.prove();
    deed
}

/// Дела одной программы.
fn deeds(saved: &Value, prog: &Value) -> Vec<Deed> {
    let same = list(&saved["deeds"]).iter().filter(|d| d["prog"] == *prog);
    same.map(deed).collect()
}

/// Что вышло с одной строкой.
fn offer(saved: &Value, leaves: &Leaves, line: &Value) -> Vec<Refusal> {
    let deeds = deeds(saved, &line["prog"]);
    let reply = format!("Вот список:\n```json\n{}\n```", json!([line]));
    let report = leaves.learn(&deeds, &Places::default(), &reply);
    report.unwrap_or_default().refused
}

#[test]
fn proven_lines_are_kept_and_a_wrong_quote_or_a_name_is_not() {
    let saved = saved();
    let mut quotes = 0;
    for (reply, lines) in list(&saved["leaves"]).iter().zip([12, 39]) {
        let leaves = Leaves::new(Arc::default());
        for good in list(reply) {
            assert_eq!(offer(&saved, &leaves, good), [], "{good}");
            quotes += list(&good["seen"]).len();
            // Цитаты портятся по одной: любая губит свою строку.
            for at in 0..list(&good["seen"]).len() {
                let mut bad = good.clone();
                bad["seen"][at]["quote"] = format!("{}ъ", text(&good["seen"][at]["quote"])).into();
                assert_eq!(offer(&saved, &leaves, &bad), [Refusal::Quote]);
            }
        }
        let kept: usize = leaves.all().iter().map(|l| l.lines.len()).sum();
        assert_eq!(kept, lines);
    }
    assert_eq!(quotes, 203);

    let leaves = Leaves::new(Arc::default());
    let clients = list(&saved["leaves"][1]).iter();
    let mut bad = (clients.clone().find(|l| l["prog"] == "Картотека"))
        .cloned()
        .unwrap_or_default();
    for line in [
        "Телефон Марины вписывать слитно",
        "row марину, потом press Сохранить",
        "Марина: press Сохранить",
        "set Телефон :: 0151, press Сохранить",
        "Спросить у Виктора, потом press Сохранить",
        "Писать на shop@example.de, press Сохранить",
    ] {
        bad["line"] = line.into();
        assert_eq!(offer(&saved, &leaves, &bad), [Refusal::Personal], "{line}");
    }
    // Одних слов с экрана мало: нужен ответ на шаг Альфреда.
    bad["line"] = "press Все, потом row имя".into();
    bad["seen"] = json!([{"id": "З1.э1", "quote": "кнопки: "}]);
    assert_eq!(offer(&saved, &leaves, &bad), [Refusal::Quote]);
    assert_eq!(leaves.all(), []);
}

/// Без сверки и без разрешения хозяина не учится ничего; старая строка идёт с оговоркой, а
/// подведшая уходит.
#[test]
fn a_leaf_needs_leave_and_grows_old() {
    let saved = saved();
    let mut deeds = deeds(&saved, &saved["leaves"][1][0]["prog"]);
    let all = Places::default();
    let reply = json!([saved["leaves"][1][0], saved["leaves"][1][2]]).to_string();
    let leaves = Leaves::new(Arc::<Bank>::default());
    let nowhere = Places::parse("нигде");
    assert!(brief(&deeds, &nowhere, &leaves).is_none());
    let report = leaves.learn(&deeds, &nowhere, &reply).unwrap_or_default();
    assert_eq!(report.refused, [Refusal::Place; 2]);
    deeds[0].proven = false;
    assert!(brief(&deeds, &all, &leaves).is_none());
    assert_eq!(
        leaves.learn(&deeds, &all, &reply).unwrap_or_default().kept,
        0
    );
    deeds[0].prove();
    assert_eq!(
        leaves.learn(&deeds, &all, &reply).unwrap_or_default().kept,
        2
    );

    let shop = |version| Place::app("Касса Лайт", "Касса Лайт", version);
    let leaf = |version| leaves.get(&shop(version)).unwrap_or_default();
    let (order, trap) = (leaf("1").lines[0].id, leaf("1").lines[1].id);
    let asked = brief(&deeds, &all, &leaves).unwrap_or_default();
    assert!(asked.contains(&format!("{trap}. ловушка: ")), "{asked}");
    assert!(!leaf("1").show("1").contains("до обновления"));
    assert!(leaf("2").show("2").contains("до обновления"));
    assert!(leaves.helped(&shop("2"), &[order]).is_ok());
    let shown = leaf("2").show("2");
    let (now, before) = shown.split_once("до обновления").unwrap_or_default();
    assert!(
        now.contains("порядок") && before.contains("ловушка"),
        "{shown}"
    );

    assert!(leaves.failed(&shop("2"), &[trap]).is_ok());
    assert_eq!(leaf("2").lines.len(), 2);
    assert!(leaves.failed(&shop("2"), &[trap]).is_ok());
    assert!(leaf("2").lines.iter().all(|l| l.kind == Kind::Order));
    assert!(leaves.corrected(&shop("2"), &[order]).is_ok());
    assert!(leaves.get(&shop("2")).is_none());
}

/// «Лена» с экрана не подпись, хоть и похожа на «Лента».
#[test]
fn a_name_like_a_label_is_still_a_name() {
    let chat = Place::app("чат", "Чат", "1");
    let mut deed = Deed::new("1.", "напиши лене");
    deed.read_foreign();
    deed.screen(&chat, "Лена Орлова");
    deed.step(&chat, "press Найти", "внизу окна: открыт поиск");
    deed.label("Лента");
    deed.label("Найти");
    deed.prove();
    let deeds = [deed];
    for (line, refused) in [
        ("press Найти, row Лена", vec![Refusal::Personal]),
        ("press Найти, row Лену", vec![Refusal::Personal]),
        ("press Найти, row лена", vec![Refusal::Personal]),
        ("press Найти, row ivan_petrov", vec![Refusal::Personal]),
        ("press Найти, vk.com/orlova", vec![Refusal::Personal]),
        ("press Найти, потом Лента", vec![]),
    ] {
        let seen = json!([{"id": "1.1", "quote": "открыт поиск"}]);
        let reply = json!([{"prog": "Чат", "kind": "порядок", "line": line, "seen": seen}]);
        let leaves = Leaves::new(Arc::<Bank>::default());
        let report = leaves.learn(&deeds, &Places::default(), &reply.to_string());
        assert_eq!(report.unwrap_or_default().refused, refused, "{line}");
    }
    // Чужой текст мог уговорить мозг, а цитат у такой строки нет.
    for (place, refused) in [
        (Place::app("excel", "Excel", "1"), vec![]),
        (Place::app("olk", "Outlook", "1"), vec![Refusal::Foreign]),
        (
            Place::site("https://shop.example/cart"),
            vec![Refusal::Foreign],
        ),
    ] {
        let mut deed = Deed::new("1.", "найди");
        deed.step(&place, "press Найти", "внизу окна: открыт поиск");
        deed.label("Найти");
        deed.prove();
        let line = json!([{"prog": place.name, "kind": "не пробовали", "line": "press Найти"}]);
        let leaves = Leaves::new(Arc::<Bank>::default());
        let report = leaves.learn(&[deed], &Places::default(), &line.to_string());
        assert_eq!(
            report.unwrap_or_default().refused,
            refused,
            "{}",
            place.key()
        );
    }
}

/// Выбор хозяина: везде, кроме банков и паролей; их не открывает и настройка.
#[test]
fn leaves_live_everywhere_but_banks_and_passwords() {
    let app = |name: &str| Place::app(name, name, "");
    let chosen = Places::default();
    for open in [
        app("excel"),
        app("outlook"),
        app("teams"),
        app("telegram"),
        app("chrome").titled("Новости - Google Chrome"),
        Place::site("https://mail.google.com/mail/u/0/"),
        Place::site("https://shop.example/how-to-login-faster"),
        Place::site("https://www.youtube.com/watch?v=1"),
    ] {
        assert!(chosen.allow(&open), "{}", open.key());
    }
    let named = Places::parse("excel\nkeepass\npaypal.com");
    for closed in [
        app("keepass"),
        app("bitwarden"),
        app("sparkasse"),
        app(""),
        Place::site("https://www.paypal.com/home"),
        Place::site("https://accounts.google.com/signin"),
        Place::site(""),
        Place::site("https://my-portal.example").titled("Online-Banking"),
        app("chrome"),
        app("chrome").titled("Новости - Google Chrome").shut(true),
        Place::site("https://shop.example/login?to=cart"),
        Place::site("shop.example/checkout/payment"),
        Place::site("https://shop.example/account/sign-in.php"),
    ] {
        assert!(!chosen.allow(&closed), "{}", closed.key());
        assert!(!named.allow(&closed), "{}", closed.key());
    }
    assert!(named.allow(&app("excel")) && !named.allow(&app("word")));
    let but = Places::parse("# мой выбор\n- Discord");
    assert!(but.allow(&app("word")) && !but.allow(&app("discord")));
}

/// Одна программа, два экрана: открытая страница и банк. Банк не прячется за первым местом.
#[test]
fn a_bank_seen_later_in_the_same_program_stays_closed() {
    let bank = |open_first: bool| {
        let mut deed = Deed::new("a", "сделай");
        let open = Place::app("chrome", "Chrome", "").titled("Новости");
        let shut = open.clone().titled("Sparkasse - Online-Banking");
        let mut both = [(&open, "Кнопка нажата"), (&shut, "Остаток на счёте")];
        if !open_first {
            both.reverse();
        }
        for (place, saw) in both {
            deed.step(place, "press", saw);
        }
        deed.prove();
        deed
    };
    for open_first in [true, false] {
        let deeds = [bank(open_first)];
        let leaves = Leaves::new(Arc::default());
        let ask = brief(&deeds, &Places::default(), &leaves).unwrap_or_default();
        assert!(ask.contains("Кнопка нажата"), "{open_first}: {ask}");
        assert!(!ask.contains("Остаток"), "{open_first}: {ask}");
    }
}
