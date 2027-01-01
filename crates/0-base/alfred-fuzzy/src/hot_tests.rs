#![allow(clippy::unwrap_used)]
use super::*;
use crate::spoken;
use std::time::Instant;

fn lex() -> Hotwords {
    let mut h = Hotwords::new();
    h.add(HotKind::App, &["блокнот", "notepad", "блок нот"]);
    h.add(HotKind::App, &["калькулятор", "calculator"]);
    h.add(HotKind::App, &["телеграм", "telegram"]);
    h.add(HotKind::App, &["хром", "гугл хром", "chrome"]);
    h.add(HotKind::Site, &["ютуб", "youtube"]);
    for v in ["открой", "закрой", "сверни"] {
        h.keep(v);
    }
    h.add(HotKind::Name, &["маша"]);
    h.add(HotKind::Name, &["Мария Ивановна"]);
    h
}

#[test]
fn pulls_misheard_word_to_lexicon() {
    let mut h = lex();
    let c = h.correct("закрой блакнот");
    assert!(c.changed);
    assert_eq!(c.text, "закрой блокнот");
    assert!(c.ambiguity.is_none());
}

#[test]
fn a_verb_is_never_swapped_for_another_one() {
    let mut h = lex();
    let mut l = Learned::new();
    for heard in ["сохрани", "скрой", "покрой", "сохраните"] {
        let phrase = format!("{heard} блокнот");
        assert_eq!(h.correct(&phrase).text, phrase);
        assert!(!l.insert(&Learned::key_of(&[heard]), "закрой"));
    }
}

#[test]
fn exact_words_and_unrelated_text_are_untouched() {
    let mut h = lex();
    for t in ["открой блокнот", "какая сегодня погода", "напиши привет"]
    {
        let c = h.correct(t);
        assert!(!c.changed, "{t}");
        assert_eq!(c.text, t);
    }
}

#[test]
fn a_name_does_not_swallow_the_words_around_it() {
    let mut h = lex();
    for t in ["открой блокнот и напиши привет", "напиши в телеграм Маше"]
    {
        assert_eq!(h.correct(t).text, t);
    }
    for heard in ["блокно", "блакнот"] {
        let c = h.correct(&format!("открой {heard} и напиши привет"));
        assert_eq!(c.text, "открой блокнот и напиши привет");
    }
    // А недослышанное имя из двух слов чинится и рядом с верно сказанным.
    h.add_one(HotKind::App, "телеграм десктоп");
    assert_eq!(
        h.correct("открой телеграм дисктоп").text,
        "открой телеграм десктоп"
    );
}

#[test]
fn multiword_window_is_corrected_as_one() {
    let mut h = lex();
    let c = h.correct("позвони мария иванова");
    assert_eq!(c.text, "позвони мария ивановна");
}

#[test]
fn short_keys_are_not_rewritten() {
    let mut h = Hotwords::new();
    h.add_one(HotKind::App, "тг");
    h.add_one(HotKind::App, "вк");
    assert!(!h.correct("тк вг").changed);
}

#[test]
fn near_tie_is_ambiguity_not_replacement() {
    let mut h = Hotwords::new();
    h.add_one(HotKind::App, "блокнот");
    h.add_one(HotKind::Site, "блокнок");
    let c = h.correct("закрой блокнос");
    assert!(!c.changed);
    let a = c.ambiguity.unwrap();
    assert_eq!(&*a.heard, "блокнос");
    let mut both = [a.first.to_string(), a.second.to_string()];
    both.sort();
    assert_eq!(both, ["блокнок".to_owned(), "блокнот".to_owned()]);
}

#[test]
fn aliases_of_one_group_do_not_compete() {
    let mut h = lex();
    // «нотпад» близок и к «notepad», и к «блокнот», но это один и тот же предмет.
    let c = h.correct("открой нотпад");
    assert!(c.ambiguity.is_none(), "{c:?}");
}

#[test]
fn contains_and_kind() {
    let h = lex();
    assert!(h.contains("Блокнот"));
    assert!(h.contains("мария ивановна"));
    assert!(!h.contains("блакнот"));
    assert_eq!(h.kind_of("маша"), Some(HotKind::Name));
}

#[test]
fn clear_and_duplicates() {
    let mut h = lex();
    let n = h.len();
    h.add_one(HotKind::App, "блокнот");
    assert_eq!(h.len(), n);
    h.clear();
    assert!(h.is_empty());
}

/// Псевдослово: детерминированно, без внешних источников случайности.
fn word(mut n: u32) -> String {
    const S: &[&str] = &["ба", "ко", "ли", "му", "не", "ро", "ся", "ту", "вы", "жа"];
    let mut w = String::new();
    for _ in 0..4 {
        w.push_str(S[(n % 10) as usize]);
        n /= 10;
    }
    w
}

#[test]
fn typical_phrase_is_corrected_within_a_millisecond() {
    let mut h = lex();
    for i in 0..1500 {
        h.add_one(HotKind::Skill, &word(i * 7 + 3));
    }
    let phrase = "откой блакнот и закрой тилиграм потом найди видео";
    // Прогрев и замер: берём лучший из серии, чтобы шум планировщика не врал.
    let mut best = u128::MAX;
    for _ in 0..30 {
        let t = Instant::now();
        let c = h.correct(phrase);
        best = best.min(t.elapsed().as_micros());
        assert!(c.changed);
    }
    let limit = if cfg!(debug_assertions) {
        25_000
    } else {
        1_000
    };
    assert!(best <= limit, "{best} мкс при пределе {limit} мкс");
}

#[test]
fn learned_maps_phonetic_keys_not_text() {
    let mut l = Learned::new();
    let key = Learned::key_of(&["блакнод"]);
    assert!(l.insert(&key, "блокнот"));
    assert!(!l.insert(&key, "блокнот"));
    // Другое написание того же звучания тоже исправляется.
    assert_eq!(l.apply("открой Блакнот").as_deref(), Some("открой блокнот"));
    assert_eq!(l.apply("открой хром"), None);
    l.remove(&key);
    assert!(l.is_empty());
}

#[test]
fn learned_prefers_longest_window() {
    let mut l = Learned::new();
    l.insert(&Learned::key_of(&["гуглхром"]), "хром");
    l.insert(&Learned::key_of(&["гугл"]), "поиск");
    assert_eq!(l.apply("открой гугл хром").as_deref(), Some("открой хром"));
}

#[test]
fn a_part_of_a_name_is_not_the_name() {
    let mut h = Hotwords::new();
    let full = "Adobe After Effects 2026";
    let read: Vec<_> = spoken(full).into_iter().map(|s| (full, s)).collect();
    h.add_spoken(HotKind::App, &["after effects", full], &read);
    assert!(!h.correct("открой after effects").changed);
    assert_eq!(
        h.correct("открой афтер эфектс").text,
        "открой after effects"
    );
}
