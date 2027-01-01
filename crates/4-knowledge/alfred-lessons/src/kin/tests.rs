//! Перенос между программами разного строения и языка.

#![allow(clippy::assert_is_empty, clippy::unwrap_used)]

use alfred_app_maps::{AppMap, MapNode};
use alfred_desktop::{UiRole, Via};
use alfred_domain::AppId;

use super::*;

fn map(app: &str, spec: &[(&str, UiRole, Option<u32>, Via)]) -> AppMap {
    let nodes = spec
        .iter()
        .enumerate()
        .map(|(i, (name, role, parent, via))| {
            let mut n = MapNode::new(name, *role, &[u16::try_from(i).unwrap_or(0)]);
            n.parent = *parent;
            n.via = *via;
            n
        })
        .collect();
    AppMap {
        app: AppId::new(app).unwrap(),
        version_hint: "1".into(),
        nodes,
        built_at: 0,
        sections: Vec::new(),
    }
}

use UiRole::{Button, Edit, MenuItem, Other, Tab};
use Via::{Direct as D, Expand as E};

fn ribbon() -> AppMap {
    map(
        "ribbon",
        &[
            ("Insert", Tab, None, D),
            ("Insert", Other, None, D),
            ("Shapes", Button, Some(1), D),
            ("Rectangle", Button, Some(2), E),
            ("Width", Edit, None, D),
            ("Pencil", Button, None, D),
        ],
    )
}

fn menus() -> AppMap {
    map(
        "menus",
        &[
            ("Вставка", MenuItem, None, D),
            ("Фигуры", MenuItem, Some(0), E),
            ("Прямоугольник", MenuItem, Some(1), E),
            ("Ширина", Edit, None, D),
            ("Карандаш", Button, None, D),
        ],
    )
}

fn player() -> AppMap {
    map(
        "player",
        &[("Play", Button, None, D), ("Volume", Button, None, D)],
    )
}

fn known(app: &str, way: &str, score: f32) -> Known {
    Known {
        app: app.to_owned(),
        way: way.to_owned(),
        score,
    }
}

#[test]
fn a_way_of_a_ribbon_becomes_a_menu_path_in_another_language() {
    let lex = Lexicon::default();
    let ways = [known(
        "ribbon",
        "press Insert > Shapes\npress Rectangle",
        99.0,
    )];
    let got = transfer_round(&menus(), &ways, |_| Some(ribbon()), &lex);
    assert_eq!(got, ["menu Вставка > Фигуры > Прямоугольник"]);
    // И в обратную сторону: у ленты вкладка и кнопка.
    let back = [known(
        "menus",
        "menu Вставка > Фигуры > Прямоугольник",
        99.0,
    )];
    let got = transfer_round(&ribbon(), &back, |_| Some(menus()), &lex);
    assert_eq!(got, ["press Insert > Shapes\npress Rectangle"]);
}

#[test]
fn closer_relative_goes_first_and_fields_follow_concepts() {
    let lex = Lexicon::default();
    // Две программы освоили «поставить ширину»: похожая и совсем другая.
    let far = known("player", "set Volume = 5", 99.0);
    let near = known("menus", "set Ширина = 200", 90.0);
    let maps = |app: &str| match app {
        "player" => Some(player()),
        "menus" => Some(menus()),
        _ => None,
    };
    let got = transfer_round(&ribbon(), &[far, near], maps, &lex);
    // Громкость не понятие, чужое поле в ленте не находится: остаётся лишь родственный способ.
    assert_eq!(got, ["set Width = 200"]);
}

#[test]
fn a_press_that_exists_nowhere_here_is_not_invented() {
    let lex = Lexicon::default();
    let ways = [known("player", "press Play", 99.0)];
    assert!(transfer_round(&menus(), &ways, |_| Some(player()), &lex).is_empty());
}

#[test]
fn kinship_is_higher_for_alike_programs() {
    let lex = Lexicon::default();
    assert!(kinship(&ribbon(), &menus(), &lex) > kinship(&ribbon(), &player(), &lex));
}

#[test]
fn nothing_is_invented_dropped_or_turned_around() {
    let lex = Lexicon::default();
    let go = |way: &str, src: AppMap, here: &AppMap| {
        transfer_round(
            here,
            &[known("src", way, 99.0)],
            |_| Some(src.clone()),
            &lex,
        )
    };
    // 1. Выдуманная цепочка: ни «Ghost», ни «Wobble» в карте нет.
    assert!(go("press Ghost > Wobble", ribbon(), &menus()).is_empty());
    assert!(go("menu Ghost > Wobble", ribbon(), &menus()).is_empty());
    // 4. Значение переключателя не теряется: на кнопку без переключения оно не переносится.
    let bold = map("bold", &[("Bold", UiRole::CheckBox, None, D)]);
    assert_eq!(
        go("toggle Bold = off", bold.clone(), &bold),
        ["toggle Bold = off"]
    );
    assert!(go("toggle Bold = off", bold, &ribbon()).is_empty());
    // 5. «Mystery» не лежит на пути к «Rectangle» в источнике: молча выпадать нельзя.
    assert!(go("press Mystery\npress Rectangle", ribbon(), &menus()).is_empty());
    // Хвост без переключателя: подписи «Wobble = Ghost» в карте нет, и Wobble не флажок.
    let plain_buttons = map(
        "pb",
        &[("Wobble", Button, None, D), ("Fizz", Button, None, D)],
    );
    for way in [
        "press Wobble = Ghost",
        "menu Wobble = Ghost",
        "toggle Wobble = off",
    ] {
        assert!(
            go(way, plain_buttons.clone(), &plain_buttons).is_empty(),
            "{way}"
        );
    }
    // 6. Выбор из списка не превращается в нажатие.
    assert!(go("select Pencil", ribbon(), &ribbon()).is_empty());
}

#[test]
fn without_the_source_map_the_path_is_not_doubled() {
    let lex = Lexicon::default();
    let way = [known("src", "press Insert > Shapes\npress Rectangle", 99.0)];
    // Здесь «Shapes» лежит на пути к «Rectangle»: переход строится один раз.
    assert_eq!(
        transfer_round(&ribbon(), &way, |_| None, &lex),
        ["press Insert > Shapes\npress Rectangle"]
    );
    // Там, где такого перехода нет и подтвердить нечем, отказ, а не выдуманная строка.
    assert!(transfer_round(&menus(), &way, |_| None, &lex).is_empty());
}
