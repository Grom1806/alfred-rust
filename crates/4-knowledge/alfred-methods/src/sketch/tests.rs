use super::*;

const FOREST: &str = "\
light left
thing ель 100 200 120 200 main=#104010 shade=#082008 trunk=#603010
rect 450 800 100 200 trunk
poly main 500,0 1000,850 0,850
curve shade 30 500,0 900,850
line shade 1 500,500 505,505
end
again ель 300 220 80 140 main=#204020";

fn any(_: &str) -> bool {
    true
}

fn taught() -> Sketches {
    let mut book = Sketches::default();
    assert_eq!(book.learn(FOREST, "ель").unwrap(), "ель");
    book
}

#[test]
fn a_learned_thing_goes_into_another_picture() {
    let mut book = taught();
    let scene = "light right\nthing дерево 600 100 60 90 main=#802020 use=ель\nagain дерево 700 100 60 90\nthing луна 10 10 50 50 main=#ffffff\noval 500 500 500 500 main\nend";
    // До суда зрителя на новом рисунке хозяину такое не рисуется.
    let early = book.expand(scene, false, &any);
    assert_eq!((early.missing.len(), early.used.len()), (1, 0));
    assert!(!early.scene.contains("дерево") && early.scene.contains("луна"));
    assert_eq!(book.titles(false, 9), Vec::<String>::new());

    let done = book.expand(scene, true, &any);
    assert_eq!(done.used, ["ель"]);
    // Свет справа: вещь отражена. Тень пошла за главным цветом, ствол остался своим, точка в
    // мелкой рамке не видна и пропала.
    let block = "thing дерево 600 100 60 90 main=#802020 shade=#401010 trunk=#603010\n\
                 rect 450 800 100 200 trunk\n\
                 poly main 500,0 0,850 1000,850\n\
                 curve shade 30 500,0 100,850\nend\nagain дерево";
    assert!(done.scene.contains(block), "{}", done.scene);
    assert!(done.scene.ends_with("oval 500 500 500 500 main\nend\n"));

    book.judged("ель", true);
    assert_eq!(book.titles(false, 9), ["ель 10:17 main shade trunk"]);
    let text = serde_json::to_string(&book).unwrap();
    assert_eq!(serde_json::from_str::<Sketches>(&text).unwrap(), book);
    book.judged("ель", false);
    assert!(book.is_empty());
}

#[test]
fn a_method_takes_one_line_of_the_scene() {
    let book = taught();
    // Земля после приёма стоит на листе, а не внутри вещи; лишние части пропадают вместе с `end`.
    let scene = |title: &str| {
        format!(
            "light left\nthing ель 0 0 60 100, main=#0f0 use={title}\nlayer земля\nrect 0 300 1000 260 #305030\nthing ель 0 0 60 100 use={title}\nrect 0 0 9 9 main\nend\nrect 1 1 5 5 #fff"
        )
    };
    let done = book.expand(&scene("ель"), true, &any).scene;
    assert!(done.contains("main=#00ff00"), "{done}");
    assert!(done.contains("end\nlayer земля\nrect 0 300"), "{done}");
    assert!(
        done.ends_with("end\nrect 1 1 5 5 #fff\n") && !done.contains("9 9"),
        "{done}"
    );
    let none = book.expand(&scene("дуб"), true, &any);
    let rest = "light left\nlayer земля\nrect 0 300 1000 260 #305030\nrect 1 1 5 5 #fff\n";
    assert_eq!((none.scene.as_str(), none.missing.len()), (rest, 2));
}

#[test]
fn doubt_leaves_the_thing_to_the_brain() {
    let book = taught();
    for (scene, why) in [
        (
            "light left\nthing ель 0 0 400 100 use=ель",
            "рамка другой формы",
        ),
        ("light top\nthing ель 0 0 60 100 use=ель", "другой свет"),
        ("light left\nthing ель 0 0 60 100 use=дуб", "нет приёма"),
        (
            "light left\nthing ель 0 0 60 100 flip use=ель",
            "тень уехала бы",
        ),
    ] {
        assert_eq!(book.expand(scene, true, &any).missing, ["ель"], "{why}");
    }
}

#[test]
fn only_roles_are_learned() {
    let thing = |parts: &str| format!("thing дом 0 0 100 100 main=#aa0000\n{parts}\nend");
    let learn = |scene: &str| Sketches::default().learn(scene, "дом").unwrap_err();
    assert_eq!(learn(&thing("rect 0 0 1000 1000 #ff0000")), Flaw::Colour);
    assert_eq!(learn(&thing("rect 0 0 1000 1000 roof")), Flaw::Colour);
    assert_eq!(learn(&thing("rect 3000 0 1000 1000 main")), Flaw::Outside);
    assert_eq!(learn(&thing("rect 0 0 main")), Flaw::Parts);
    assert_eq!(learn(&thing("")), Flaw::Parts);
    assert_eq!(learn(FOREST), Flaw::Absent);
    // Готовая фигура есть не в каждой программе.
    let mut book = Sketches::default();
    let star = thing("ready \"Звезда\" 0 0 1000 1000 main");
    book.learn(&star, "дом").unwrap();
    let again = "thing дом 5 5 50 50 use=дом";
    assert_eq!(book.expand(again, true, &any).used, ["дом"]);
    assert_eq!(book.expand(again, true, &|_| false).missing, ["дом"]);
}
