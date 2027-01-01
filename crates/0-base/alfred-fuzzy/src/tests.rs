use super::*;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum App {
    Notepad,
    Telegram,
    Chrome,
    Calc,
    Explorer,
}

fn apps() -> Lexicon<App> {
    let mut l = Lexicon::new();
    l.add_all(&["блокнот", "нотпад", "notepad"], App::Notepad);
    l.add_all(&["телеграм", "телега", "тг", "telegram"], App::Telegram);
    l.add_all(&["хром", "гугл хром", "браузер", "chrome"], App::Chrome);
    l.add_all(&["калькулятор", "калик", "calculator"], App::Calc);
    l.add_all(&["проводник", "мой компьютер", "explorer"], App::Explorer);
    l
}

fn find(l: &mut Lexicon<App>, phrase: &str) -> Option<Match<App>> {
    let words: Vec<&str> = phrase.split_whitespace().collect();
    l.best(&words)
}

fn key(w: &str) -> String {
    let mut s = String::new();
    phonetic_key(w, &mut s);
    s
}

#[test]
fn key_folds_sounds() {
    assert_eq!(key("закрой"), key("зокрой"));
    assert_eq!(key("закрой"), key("закрои"));
    assert_eq!(key("проводник"), key("праводник"));
    assert_eq!(key("Ёлка"), key("елка"));
    assert_eq!(key("ааа"), key("а"));
    assert_eq!(key("хром"), key("chrome"));
    assert_eq!(key("телеграм"), key("telegram"));
}

#[test]
fn key_appends_without_clearing() {
    let mut s = String::from("x");
    phonetic_key("да", &mut s);
    assert!(s.starts_with('x') && s.len() > 1);
}

#[test]
fn similarity_basics() {
    let mut m = Matcher::new();
    assert!((m.similarity("абв", "абв") - 1.0).abs() < 1e-6);
    assert!(
        m.similarity("абвг", "абгв") >= 0.75,
        "перестановка = 1 правка"
    );
    assert!(m.similarity(&key("блок"), &key("блокнот")) >= 0.75);
    assert!(m.similarity("ааа", "ббб") < 0.1);
}

#[test]
fn misspellings_map_to_apps() {
    let mut l = apps();
    let cases = [
        ("блакнот", App::Notepad),
        ("блок нот", App::Notepad),
        ("блок", App::Notepad),
        ("тилиграм", App::Telegram),
        ("телега", App::Telegram),
        ("хром", App::Chrome),
        ("кром", App::Chrome),
        ("хроме", App::Chrome),
        ("гугл хром", App::Chrome),
        ("гуглхром", App::Chrome),
        ("калкулятор", App::Calc),
        ("праводник", App::Explorer),
        ("notepad", App::Notepad),
        ("Chrome", App::Chrome),
        ("Telegram", App::Telegram),
        ("Explorer", App::Explorer),
        ("эксплорер", App::Explorer),
    ];
    for (phrase, want) in cases {
        let got = find(&mut l, phrase).map(|m| m.value);
        assert_eq!(got, Some(want), "{phrase}");
    }
}

#[test]
fn window_reports_words_used() {
    let mut l = apps();
    let m = find(&mut l, "открой блок нот пожалуйста").unwrap_or_else(|| unreachable!());
    assert_eq!((m.value, m.words_used, m.start), (App::Notepad, 2, 1));
    let m = find(&mut l, "гугл хром").unwrap_or_else(|| unreachable!());
    assert_eq!(m.words_used, 2);
}

#[test]
fn negatives_do_not_match() {
    let mut l = apps();
    for w in [
        "блоха",
        "хромой",
        "телевизор",
        "кот",
        "погода",
        "завтра",
        "мама",
    ] {
        let got = find(&mut l, w);
        assert!(got.is_none(), "{w} -> {got:?}");
    }
}

#[test]
fn ambiguity_is_reported() {
    let mut l: Lexicon<u8> = Lexicon::new();
    l.add("блокнот", 1);
    l.add("блокнод", 2);
    assert_eq!(l.lookup(&["блокнот"]), Lookup::Ambiguous);
    assert_eq!(l.lookup(&["блокнот"]), Lookup::Ambiguous);
    assert!(l.best(&["блокнот"]).is_none());
}

#[test]
fn verbs_with_inflections_and_errors() {
    let mut v = Verbs::new();
    let id = |v: &mut Verbs, w: &str| v.verb(w).map(|r| r.0);
    for w in [
        "открой",
        "откройте",
        "откройка",
        "откой",
        "откро",
        "запусти",
        "включи",
    ] {
        assert_eq!(id(&mut v, w), Some(VerbId::OPEN), "{w}");
    }
    for w in ["закрой", "закрои", "зокрой", "закрыть", "выключи", "убери"]
    {
        assert_eq!(id(&mut v, w), Some(VerbId::CLOSE), "{w}");
    }
    assert_eq!(id(&mut v, "сверни"), Some(VerbId::MINIMIZE));
    assert_eq!(id(&mut v, "разверни"), Some(VerbId::MAXIMIZE));
    assert_eq!(id(&mut v, "переключись"), Some(VerbId::SWITCH));
    assert_eq!(id(&mut v, "покажи"), Some(VerbId::SWITCH));
    assert_eq!(id(&mut v, "перейди"), Some(VerbId::SWITCH));
    for w in ["стоп", "хватит", "стой"] {
        assert_eq!(id(&mut v, w), Some(VerbId::STOP), "{w}");
    }
}

#[test]
fn verbs_negatives() {
    let mut v = Verbs::new();
    for w in ["закат", "блокнот", "погода", "да", "завтра"] {
        assert!(v.verb(w).is_none(), "{w}");
    }
}

fn bench_lexicon() -> Lexicon<usize> {
    let mut l = Lexicon::new();
    for i in 0..10 {
        let g = l.add(&format!("программа{i}"), i);
        for a in ["блокнот", "телеграм", "калькулятор", "проводник"]
        {
            l.add_alias(g, &format!("{a}{i}"));
        }
    }
    l
}

fn timed(iters: u32) -> f64 {
    let mut l = bench_lexicon();
    let words = ["открой", "пожалуйста", "блакнот", "и", "тилиграм", "быстро"];
    let _ = l.lookup(&words);
    let t = Instant::now();
    for _ in 0..iters {
        std::hint::black_box(l.lookup(std::hint::black_box(&words)));
    }
    t.elapsed().as_secs_f64() * 1e6 / f64::from(iters)
}

#[test]
fn six_words_fifty_aliases_fast_enough_in_debug() {
    let us = timed(20);
    assert!(us < 2000.0, "{us} мкс");
}

#[test]
#[ignore = "замер в release: cargo test -p alfred-fuzzy --release -- --ignored --nocapture"]
fn six_words_fifty_aliases_under_50us() {
    let us = timed(2000);
    // Результат нужен человеку, а не журналу.
    #[allow(clippy::print_stdout)]
    {
        println!("lookup 6 слов x 50 алиасов: {us:.1} мкс");
    }
    assert!(us < 50.0, "{us} мкс");
}

#[test]
fn strict_similarity_has_no_prefix_bonus() {
    let mut m = Matcher::new();
    // Для мягкого сравнения «блок» - начало «блокнот»; для строгого нет.
    assert!(m.similarity("блок", "блокнот") >= 0.75);
    assert!(m.similarity_at_least("блок", "блокнот", 0.5) < 0.75);
    assert!((m.similarity_at_least("откой блакнот", "откой блакнот", 0.9) - 1.0).abs() < 1e-6);
    // Ниже порога - ровно 0, а не приблизительная оценка.
    assert!(
        m.similarity_at_least("закрой хром", "открой блокнот", 0.9)
            .abs()
            < 1e-6
    );
}
