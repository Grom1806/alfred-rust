//! Нулевой круг на поддельных картах с разным строением и языком.

#![allow(clippy::assert_is_empty, clippy::unwrap_used)]

use alfred_app_maps::{AppMap, MapNode};
use alfred_desktop::{UiRole, Via};
use alfred_domain::AppId;

use super::*;
use crate::book::Key;
use crate::practice::{Learned, Trial};
use crate::skill::SKILLS;

type Spec<'a> = (&'a str, UiRole, Option<u32>, Via);

fn map(app: &str, spec: &[Spec]) -> AppMap {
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

use UiRole::{Button, CheckBox, Edit, MenuItem, Other, Tab};
use Via::{Direct as D, Expand as E};

/// Лента: вкладки, разделы с их именами, галереи, поля, английский.
fn ribbon() -> AppMap {
    map(
        "ribbon",
        &[
            ("Home", Tab, None, D),
            ("Insert", Tab, None, D),
            ("Home", Other, None, D),
            ("Bold", CheckBox, Some(2), D),
            ("Insert", Other, None, D),
            ("Shapes", Button, Some(4), D),
            ("Rectangle", Button, Some(5), E),
            ("Rounded Rectangle", Button, Some(5), E),
            ("Shape Fill", Button, Some(4), D),
            ("Red", Button, Some(8), E),
            ("Width", Edit, None, D),
            ("Height", Edit, None, D),
            ("Horizontal Position", Edit, None, D),
            ("Vertical Position", Edit, None, D),
            ("Pencil", Button, Some(2), D),
            ("New Layer", Button, Some(2), D),
        ],
    )
}

/// Меню по-русски.
fn menus() -> AppMap {
    map(
        "menus",
        &[
            ("Вставка", MenuItem, None, D),
            ("Фигуры", MenuItem, Some(0), E),
            ("Прямоугольник", MenuItem, Some(1), E),
            ("Карандаш", Button, None, D),
        ],
    )
}

/// Панель по-немецки с горячими клавишами.
fn toolbar() -> AppMap {
    map(
        "toolbar",
        &[
            ("Rechteck", Button, None, D),
            ("Fett", CheckBox, None, D),
            ("Pinsel", Button, None, D),
            ("Breite", Edit, None, D),
            ("Höhe", Edit, None, D),
            ("Horizontal", Edit, None, D),
            ("Vertikal", Edit, None, D),
            ("Neue Ebene", Button, None, D),
        ],
    )
}

/// Чужие слова: понятий из словаря нет.
fn odd(app: &str) -> AppMap {
    map(app, &[("Draw", Tab, None, D), ("Box", Button, Some(0), D)])
}

fn skill(id: &str) -> &'static Skill {
    SKILLS.iter().find(|s| s.id == id).unwrap()
}

const NONE: [&str; 0] = [];

/// Способы без протяжки: здесь важно, какие подписи нашлись.
fn ways(id: &str, m: &AppMap, book: &Book, lex: &Lexicon) -> Vec<String> {
    let mut all = zero_round(skill(id), m, book, lex);
    all.retain(|w| !w.contains("drag 30,30"));
    all
}

#[test]
fn a_shape_is_tried_with_a_drag_first() {
    let all = zero_round(
        skill("shape"),
        &toolbar(),
        &Book::default(),
        &Lexicon::default(),
    );
    assert_eq!(
        all,
        ["press Rechteck\ndrag 30,30 > 55,45", "press Rechteck"]
    );
}

#[test]
fn shape_is_found_by_concept_in_any_layout_and_language() {
    let (book, lex) = (Book::default(), Lexicon::default());
    assert_eq!(
        ways("shape", &ribbon(), &book, &lex),
        ["press Insert > Shapes\npress Rectangle"]
    );
    assert_eq!(
        ways("shape", &menus(), &book, &lex),
        ["menu Вставка > Фигуры > Прямоугольник"]
    );
    assert_eq!(ways("shape", &toolbar(), &book, &lex), ["press Rechteck"]);
    assert_eq!(ways("shape", &odd("odd"), &book, &lex), NONE);
}

#[test]
fn rounded_rectangle_and_rotate_are_other_things() {
    let lex = Lexicon::default();
    assert!(!lex.is("rectangle", "Rounded Rectangle"));
    assert!(!lex.is("red", "Rotate"));
    assert!(lex.is("red", "Rot"));
    assert!(!lex.is("insert", "Insert Table"));
    assert!(lex.is("insert_table", "Insert Table"));
    assert!(lex.is("column_width", "Table Column Width"));
    assert!(lex.is("columns", "Number of columns"));
    assert!(lex.is("ok", "OK") && lex.is("heading1", "Heading 1"));
    assert!(lex.is("recommended_charts", "Recommended Charts"));
}

#[test]
fn composite_skills_use_fields_and_toggles() {
    let (book, lex) = (Book::default(), Lexicon::default());
    let place = ways("place", &toolbar(), &book, &lex);
    assert_eq!(place.len(), 1);
    assert!(place[0].contains("set Breite = 20") && place[0].contains("set Vertikal = 6"));
    // Цвет: раскрытие кнопки заливки, затем красный.
    let fill = ways("fill", &ribbon(), &book, &lex);
    assert!(
        fill[0].ends_with("press Insert > Shape Fill\npress Red"),
        "{fill:?}"
    );
    // Полужирный: кнопкой или сочетанием, второе работает и без карты.
    let text = ways("text", &odd("odd"), &book, &lex);
    assert_eq!(text, ["type Alfred 123\nkey ctrl+a\nkey ctrl+b"]);
    assert_eq!(ways("text", &toolbar(), &book, &lex).len(), 2);
    // В таблице набор сперва заканчивают: до этого оформление выключено.
    let cells = map("cells", &[("Formula Bar", Button, None, E)]);
    assert_eq!(
        ways("text", &cells, &book, &lex),
        ["type Alfred 123\nkey enter\nkey up\nkey ctrl+b"]
    );
    // Ввод начинается с первой ячейки, где бы ни остался курсор.
    let cell = ways("cell", &odd("odd"), &book, &lex);
    assert!(
        cell.len() == 1 && cell[0].starts_with("key ctrl+home\ntype 2"),
        "{cell:?}"
    );
}

#[test]
fn dangerous_path_is_dropped_by_the_same_filter_as_brain_ways() {
    let m = map(
        "filey",
        &[
            ("File", MenuItem, None, D),
            ("Rectangle", MenuItem, Some(0), E),
        ],
    );
    assert_eq!(
        ways("shape", &m, &Book::default(), &Lexicon::default()),
        NONE
    );
}

fn mastered(book: &mut Book, app: &str, id: &str, way: &str) {
    let trial = Trial {
        score: 99.0,
        cost: 1,
    };
    let key = Key {
        app: app.to_owned(),
        skill: id.to_owned(),
    };
    book.learn(key, "1", &[way.to_owned()], Learned::Best { way: 0, trial })
        .unwrap();
}

#[test]
fn what_was_learned_in_one_program_works_in_the_next_without_the_brain() {
    let (mut book, mut lex) = (Book::default(), Lexicon::default());
    // Первая программа с чужими словами: нулевой круг пуст, способ придумал мозг и он освоен.
    let first = odd("first");
    assert_eq!(ways("shape", &first, &book, &lex), NONE);
    mastered(&mut book, "first", "shape", "press Draw > Box");
    remember(&mut lex, skill("shape"), &first, "press Draw > Box").unwrap();
    // Вторая с теми же словами: способ из книги, и словарь знает «Box» как прямоугольник.
    let second = map(
        "second",
        &[("Draw", Tab, None, D), ("Box", Button, Some(0), D)],
    );
    assert_eq!(ways("shape", &second, &book, &lex), ["press Draw > Box"]);
    // Вкладка названа иначе: чужая цепочка не подходит, но слово «Box» уже понятие.
    let other = map(
        "other",
        &[("Pens", Tab, None, D), ("Box", Button, Some(0), D)],
    );
    assert_eq!(ways("shape", &other, &book, &lex), ["press Pens > Box"]);
    // Третья пишет «Box» иначе строением: чужая цепочка меню не подходит, рецепт находит узел.
    let third = map("third", &[("Box", Button, None, D)]);
    assert_eq!(ways("shape", &third, &book, &lex), ["press Box"]);
    // Без выученного слова рецепт её не нашёл бы.
    assert_eq!(
        ways("shape", &third, &Book::default(), &Lexicon::default()),
        NONE
    );
}

#[test]
fn foreign_menu_chain_is_not_forced_on_a_ribbon() {
    let mut book = Book::default();
    mastered(
        &mut book,
        "menus",
        "shape",
        "menu Вставка > Фигуры > Прямоугольник",
    );
    let got = ways("shape", &ribbon(), &book, &Lexicon::default());
    // Только рецепт: цепочка меню не подходит, лента устроена иначе.
    assert_eq!(got, ["press Insert > Shapes\npress Rectangle"]);
}

#[test]
fn lexicon_survives_restart_and_rejects_unknown_ids() {
    let dir = std::env::temp_dir().join(format!("alfred-lex-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lexicon.jsonl");
    let mut lex = Lexicon::open(&file).unwrap();
    lex.learn("rectangle", "Box").unwrap();
    lex.learn("no_such", "Foo").unwrap();
    let again = Lexicon::open(&file).unwrap();
    assert!(again.is("rectangle", "box") && !again.is("no_such", "Foo"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn coverage_without_the_brain_on_fake_programs() {
    let (book, lex) = (Book::default(), Lexicon::default());
    let maps = [ribbon(), menus(), toolbar(), odd("odd")];
    let asked: Vec<&str> = ["text", "shape", "place", "fill", "cell", "layer", "stroke"].to_vec();
    let mut covered = 0;
    for m in &maps {
        for id in &asked {
            covered += usize::from(!ways(id, m, &book, &lex).is_empty());
        }
    }
    let total = maps.len() * asked.len();
    eprintln!("нулевой круг даёт способ в {covered} из {total} пар (программа, умение)");
    assert!(covered * 2 >= total);
}

/// Шаги чужого способа идут в другом порядке: «Shapes» не прямоугольник, «Rectangle» не заливка.
#[test]
fn labels_out_of_recipe_order_do_not_spoil_the_lexicon() {
    let mut lex = Lexicon::default();
    let way = "press Shapes\npress Rectangle\npress Red";
    remember(&mut lex, skill("fill"), &ribbon(), way).unwrap();
    assert!(!lex.is("rectangle", "Shapes") && !lex.is("fill", "Rectangle"));
    assert_eq!(lex.concept_of("Column width"), Some("column_width"));
    assert_eq!(lex.concept_of("Heading 10"), None);
}

/// Подпись с переводом строки добавила бы в способ чужой шаг.
#[test]
fn a_label_cannot_add_a_step() {
    let m = map("odd", &[("Rectangle\nkey enter", Button, None, D)]);
    assert!(ways("shape", &m, &Book::default(), &Lexicon::default()).is_empty());
}
