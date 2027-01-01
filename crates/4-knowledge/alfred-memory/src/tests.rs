//! Тесты памяти: слияние, забывание, уплотнение, основы слов, поиск, бюджет, приватность, сбои.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assertions_on_constants
)]
#![allow(clippy::assert_is_empty)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::*;

static N: AtomicU32 = AtomicU32::new(0);

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "alfred-mem-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&d);
    d
}

const T0: u64 = 1_800_000_000;

fn open(dir: &PathBuf) -> (Memory, ManualClock) {
    let c = ManualClock::new(T0);
    (
        Memory::open_with(dir, Options::default(), Box::new(c.clone())).unwrap(),
        c,
    )
}

#[test]
fn russian_stemming() {
    for (w, s) in [
        ("книгами", "книг"),
        ("Машей", "маш"),
        ("города", "город"),
        ("дом", "дом"),
        ("дома", "дом"),
        ("кота", "кот"),
        ("ёлками", "елк"),
        ("кофе", "коф"),
        ("чаю", "чаю"),
        ("друзьями", "друзь"),
        ("сыном", "сын"),
        ("chrome", "chrome"),
    ] {
        assert_eq!(stem(w), s, "{w}");
    }
    assert_eq!(tokens("Мой кот и Ёлка"), vec!["кот", "елк"]);
}

#[test]
fn dedupe_merges_similar() {
    let (mut m, c) = open(&tmp());
    let a = m
        .remember("Хозяин любит кофе по утрам", Subject::Preference)
        .unwrap();
    c.advance(100);
    let b = m
        .remember("хозяин любит кофе по утрам!", Subject::Preference)
        .unwrap();
    assert_eq!(a.outcome, Outcome::Created);
    assert_eq!(
        b,
        Remembered {
            id: a.id,
            outcome: Outcome::Merged
        }
    );
    assert_eq!(m.list(None).len(), 1);
    assert_eq!(m.list(None)[0].updated, T0 + 100);
    // Другая тема - отдельный факт, и непохожее - тоже.
    assert_eq!(
        m.remember("Хозяин любит кофе по утрам", Subject::Routine)
            .unwrap()
            .outcome,
        Outcome::Created
    );
    assert_eq!(
        m.remember("Хозяин живёт в Казани", Subject::Preference)
            .unwrap()
            .outcome,
        Outcome::Created
    );
}

#[test]
fn another_fact_never_wipes_a_known_one() {
    let (mut m, c) = open(&tmp());
    let mut say = |text: &str| {
        c.advance(1);
        m.remember(text, Subject::Owner).unwrap().outcome
    };
    for text in [
        "день рождения Кати 5 мая",
        "день рождения Лены 5 мая",
        "у Алины аллергия на орехи",
        "у Алёны аллергия на орехи",
        "телефон сервиса 4915112345678",
        "телефон сервиса 4915112345679",
        "Маша старше Пети",
        "Петя старше Маши",
        "люблю чай с лимоном",
        "не люблю чай",
    ] {
        assert_eq!(say(text), Outcome::Created, "{text}");
    }
    assert_eq!(say("не люблю чай с лимоном"), Outcome::Updated);
    assert_eq!(say("Маша старше Пети на год"), Outcome::Updated);
    assert_eq!(say("Маша старше Пети"), Outcome::Merged);
    // Два номера: первым назван сказанный позже.
    assert!(m.recall("телефон сервиса", 400)[0].text.ends_with('9'));
    let known: Vec<&str> = m.list(None).iter().map(|f| &*f.text).collect();
    assert_eq!(known.len(), 10, "{known:?}");
    assert!(
        known.contains(&"не люблю чай с лимоном") && known.contains(&"Маша старше Пети на год")
    );
}

#[test]
fn propose_does_not_override_owner() {
    let (mut m, _) = open(&tmp());
    let a = m
        .remember("Хозяин любит чай с лимоном", Subject::Preference)
        .unwrap();
    let mut nf = NewFact::owner_said(Subject::Preference, "Хозяин любит чай с лимоном всегда");
    nf.confidence = 0.99;
    let b = m.propose(nf).unwrap();
    assert_eq!(b.id, a.id);
    let f = m.list(None)[0].clone();
    assert_eq!(f.text, "Хозяин любит чай с лимоном");
    assert_eq!(f.source, Source::OwnerSaid);
}

#[test]
fn forget_and_correct() {
    let dir = tmp();
    let (mut m, _) = open(&dir);
    m.remember("Мама живёт в Тбилиси", Subject::Person("Мама".into()))
        .unwrap();
    m.remember("Хозяин любит чай", Subject::Preference).unwrap();
    let id = m.correct("мама Тбилиси", "Мама живёт в Батуми").unwrap();
    assert!(
        m.list(None)
            .iter()
            .any(|f| f.id == id && f.text.contains("Батуми"))
    );
    assert!(matches!(
        m.correct("самолёт", "x"),
        Err(MemoryError::NotFound)
    ));
    let gone = m.forget("чай").unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(m.list(None).len(), 1);
    assert!(m.forget("").unwrap().is_empty());
    drop(m);
    // Переживает перезапуск; журнал забывания без текста.
    let (m2, _) = open(&dir);
    assert_eq!(m2.list(None).len(), 1);
    let log = fs::read_to_string(dir.join("forgotten.jsonl")).unwrap();
    assert!(log.contains("preference") && !log.contains("чай"));
}

#[test]
fn compaction_when_garbage_over_30_percent() {
    let dir = tmp();
    let (mut m, _) = open(&dir);
    for i in 0..30 {
        m.remember(&format!("уникальный{i} факт номер{i}"), Subject::Project)
            .unwrap();
    }
    assert_eq!(m.fact_file_lines(), 30);
    for i in 0..12 {
        m.forget(&format!("уникальный{i}")).unwrap();
    }
    // 30 put + удаления: мусор пересёк 30 % и файл уплотнён.
    assert!(m.fact_file_lines() < 30, "строк {}", m.fact_file_lines());
    assert_eq!(m.list(None).len(), 18);
    drop(m);
    let lines = fs::read_to_string(dir.join("facts.jsonl"))
        .unwrap()
        .lines()
        .count();
    let (m2, _) = open(&dir);
    assert_eq!(m2.list(None).len(), 18);
    assert!(lines <= 30);
    assert!(!dir.join("facts.jsonl.tmp").exists() && !dir.join("facts.jsonl.jsonl.tmp").exists());
}

#[test]
fn ids_not_reused_after_forget() {
    let dir = tmp();
    let (mut m, _) = open(&dir);
    let a = m.remember("раз два три", Subject::Place).unwrap().id;
    m.forget("раз").unwrap();
    drop(m);
    // «Забыл» это и на диске.
    let left = fs::read_to_string(dir.join("facts.jsonl")).unwrap();
    assert!(!left.contains("раз два"), "{left}");
    let (mut m, _) = open(&dir);
    let b = m.remember("четыре пять шесть", Subject::Place).unwrap().id;
    assert!(b > a);
}

#[test]
fn torn_last_line_is_ignored_and_repaired() {
    let dir = tmp();
    let (mut m, _) = open(&dir);
    m.remember("Хозяин любит чай", Subject::Preference).unwrap();
    drop(m);
    let p = dir.join("facts.jsonl");
    let mut data = fs::read(&p).unwrap();
    data.extend_from_slice(b"{\"op\":\"put\",\"fact\":{\"id\":9,\"subj\xD0");
    fs::write(&p, data).unwrap();
    let (mut m, _) = open(&dir);
    assert_eq!(m.list(None).len(), 1);
    m.remember("Хозяин живёт в Казани", Subject::Place).unwrap();
    drop(m);
    let (m, _) = open(&dir);
    assert_eq!(
        m.list(None).len(),
        2,
        "новая запись не склеилась с обрывком"
    );
}

#[test]
fn expired_facts_vanish() {
    let dir = tmp();
    let (mut m, c) = open(&dir);
    let mut nf = NewFact::owner_said(Subject::Routine, "купить хлеб сегодня");
    nf.expires = Some(T0 + 60);
    m.remember_with(nf).unwrap();
    assert_eq!(m.recall("хлеб", 100).len(), 1);
    c.advance(120);
    assert!(m.recall("хлеб", 100).is_empty());
    assert!(m.list(None).is_empty());
}

#[test]
fn conversation_retention_30_days() {
    let dir = tmp();
    let (mut m, c) = open(&dir);
    m.add_turn("открой блокнот", "Открываю", &["open_app"])
        .unwrap();
    m.set_summary(T0 / DAY, "Хозяин работал с блокнотом")
        .unwrap();
    c.advance(31 * DAY);
    m.add_turn("закрой блокнот", "Закрыто", &["close_app"])
        .unwrap();
    drop(m);
    let (m, _) = {
        let c2 = ManualClock::new(T0 + 31 * DAY);
        (
            Memory::open_with(&dir, Options::default(), Box::new(c2.clone())).unwrap(),
            c2,
        )
    };
    let turns: Vec<_> = m.turns().collect();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].owner, "закрой блокнот");
    assert!(m.summary(T0 / DAY).is_some(), "сводки живут дольше реплик");
}

#[test]
fn recall_ranks_relevant_first_with_inflections() {
    let (mut m, _) = open(&tmp());
    m.remember("У Маши день рождения в мае", Subject::Person("Маша".into()))
        .unwrap();
    m.remember("Хозяин любит кофе по утрам", Subject::Preference)
        .unwrap();
    m.remember("Проект Альфред пишется на Rust", Subject::Project)
        .unwrap();
    let r = m.recall("когда у Маши праздник, день рождения?", 500);
    assert!(r[0].text.contains("Маши"), "{r:?}");
    let r = m.recall("кофе", 500);
    assert_eq!(r.len(), 1);
    assert!(m.recall("совсем ничего подходящего xyz", 500).is_empty());
}

#[test]
fn boosts_pinned_and_owner_said() {
    let (mut m, _) = open(&tmp());
    m.remember_with(NewFact {
        source: Source::Inferred,
        confidence: 0.5,
        ..NewFact::owner_said(Subject::Place, "офис находится на Тверской")
    })
    .unwrap();
    let id = m
        .remember("дача находится на Тверской", Subject::Place)
        .unwrap()
        .id;
    let r = m.recall("находится Тверской", 500);
    assert_eq!(
        r[0].kind,
        RecalledKind::Fact(id),
        "слова хозяина выше предположений"
    );
    m.pin(id, true).unwrap();
    let pinned = m.recall("", 500);
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].kind, RecalledKind::Fact(id));
}

#[test]
fn recalls_conversation_and_summary() {
    let (mut m, _) = open(&tmp());
    m.add_turn("поставь таймер на пиццу", "Таймер на 12 минут", &["timer"])
        .unwrap();
    m.set_summary(1, "Вечером заказывали пиццу и ставили таймер")
        .unwrap();
    let r = m.recall("пицца", 500);
    assert_eq!(r.len(), 2);
    assert!(r.iter().any(|x| matches!(x.kind, RecalledKind::Turn(_))));
    assert!(r.iter().any(|x| matches!(x.kind, RecalledKind::Summary(1))));
}

#[test]
fn budget_packing() {
    let (mut m, _) = open(&tmp());
    for w in [
        "антоновка",
        "боровинка",
        "мелба",
        "налив",
        "ранет",
        "джонатан",
        "симиренко",
        "гольден",
        "пепин",
        "услада",
    ] {
        m.remember(&format!("яблоки {w}"), Subject::Project)
            .unwrap();
    }
    let all = m.recall("яблоки", 10_000);
    assert_eq!(all.len(), 10);
    let tight = m.recall("яблоки", 70);
    assert!(all.iter().all(|r| r.text.chars().count() < 40));
    let used: usize = tight.iter().map(|r| r.text.chars().count()).sum();
    assert!(
        used <= 70 && !tight.is_empty() && tight.len() < 10,
        "{used}"
    );
    // Лучшее не влезает - обрезок, а не пустота.
    let tiny = m.recall("яблоки", 10);
    assert_eq!(tiny.len(), 1);
    assert_eq!(tiny[0].text.chars().count(), 10);
    assert!(m.recall("яблоки", 0).is_empty());
}

#[test]
fn privacy_filter() {
    let (mut m, _) = open(&tmp());
    m.remember("Паспорт хозяина лежит в сейфе", Subject::Owner)
        .unwrap();
    m.remember("Проект Альфред хранит данные в JSONL", Subject::Project)
        .unwrap();
    m.add_turn("где паспорт", "В сейфе", &[]).unwrap();
    assert_eq!(m.list(Some(&Subject::Owner))[0].scope, MemoryScope::Local);
    assert_eq!(
        m.recall_for("паспорт сейфе", 500, ModelTrust::OnDevice)
            .len(),
        2
    );
    assert_eq!(
        m.recall_for("паспорт сейфе", 500, ModelTrust::TrustedCloud)
            .len(),
        2
    );
    assert!(
        m.recall_for("паспорт сейфе", 500, ModelTrust::UntrustedCloud)
            .is_empty()
    );
    assert_eq!(
        m.recall_for("проект данные", 500, ModelTrust::UntrustedCloud)
            .len(),
        1
    );
    // Слияние с Local не ослабляет приватность.
    let mut nf = NewFact::owner_said(Subject::Project, "Проект Альфред хранит данные в JSONL");
    nf.scope = Some(MemoryScope::Local);
    m.remember_with(nf).unwrap();
    assert!(
        m.recall_for("проект данные", 500, ModelTrust::UntrustedCloud)
            .is_empty()
    );
}

#[test]
fn debug_hides_text() {
    let (mut m, _) = open(&tmp());
    m.remember("секретный номер 1234", Subject::Owner).unwrap();
    m.add_turn("мой пин 1234", "ок", &["x"]).unwrap();
    let s = format!("{:?} {:?}", m.list(None)[0], m.turns().next().unwrap());
    assert!(!s.contains("1234") && s.contains("owner"), "{s}");
}

#[test]
fn pattern_extraction() {
    let f = extract("Альфред, запомни, что завтра у меня встреча в 10.");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].text, "завтра у меня встреча в 10");
    assert!(f[0].pinned);

    let f = extract("Меня зовут Артём. Я люблю зелёный чай! Я не люблю дождь");
    let t: Vec<&str> = f.iter().map(|x| x.text.as_str()).collect();
    assert_eq!(
        t,
        [
            "Хозяина зовут Артём",
            "Хозяин любит зелёный чай",
            "Хозяин не любит дождь"
        ]
    );
    assert_eq!(f[1].subject, Subject::Preference);

    let f = extract("Мой день рождения — 5 марта");
    assert_eq!(f[0].text, "День рождения хозяина: 5 марта");

    let f = extract("запомни я люблю джаз");
    assert_eq!(f[0].subject, Subject::Preference);
    assert!(f[0].pinned);

    assert!(extract("открой блокнот").is_empty());
    assert!(extract("запомни").is_empty());
}

#[test]
fn learn_stores_and_dedupes() {
    let (mut m, _) = open(&tmp());
    assert_eq!(m.learn("Меня зовут Артём").unwrap().len(), 1);
    let again = m.learn("меня зовут артём").unwrap();
    assert_eq!(again[0].outcome, Outcome::Merged);
    assert_eq!(m.list(None).len(), 1);
}

#[test]
fn empty_text_rejected() {
    let (mut m, _) = open(&tmp());
    assert!(matches!(
        m.remember("  ", Subject::Owner),
        Err(MemoryError::Empty)
    ));
}

#[test]
fn subject_roundtrip() {
    for s in [
        "owner",
        "person:Маша",
        "place",
        "preference",
        "project",
        "routine",
    ] {
        assert_eq!(Subject::parse(s).unwrap().label(), s);
    }
    assert!(Subject::parse("person:").is_none() && Subject::parse("вздор").is_none());
}

#[test]
#[ignore = "замер времени: cargo test --release -- --ignored"]
fn recall_5000_facts_under_5ms() {
    let (mut m, _) = open(&tmp());
    let words = [
        "кофе",
        "чай",
        "проект",
        "машина",
        "дача",
        "работа",
        "Казань",
        "музыка",
        "книга",
        "спорт",
        "врач",
        "отпуск",
    ];
    for i in 0..5000usize {
        let t = format!(
            "{} {} {} ид{i} код{i}",
            words[i % 12],
            words[(i / 12) % 12],
            words[(i / 7) % 12]
        );
        m.remember_with(NewFact {
            scope: Some(MemoryScope::CloudAllowed),
            ..NewFact::owner_said(Subject::Project, t)
        })
        .unwrap();
    }
    assert!(m.list(None).len() > 1000);
    let _ = m.recall("кофе в Казани", 400);
    let start = std::time::Instant::now();
    for _ in 0..20 {
        let _ = m.recall("где мой кофе в Казани", 400);
    }
    let per = start.elapsed() / 20;
    eprintln!("recall по {} фактам: {per:?}", m.list(None).len());
    assert!(per.as_millis() < 5, "{per:?}");
}

#[test]
fn secrets_are_never_remembered() {
    let d = tmp();
    let (mut m, _) = open(&d);
    for t in [
        "мой пароль от почты qwerty",
        "пин-код карты 1234",
        "PIN is 4321",
        "cvv 123",
        "API token abc",
        "токен бота лежит здесь",
        "Password: hunter2",
    ] {
        assert!(
            matches!(m.remember(t, Subject::Owner), Err(MemoryError::Sensitive)),
            "{t}"
        );
    }
    assert!(m.list(None).is_empty());
    // Обычное остаётся: слова с похожим началом не считаются секретом.
    assert!(
        m.remember("люблю пинг-понг и shipping", Subject::Owner)
            .is_ok()
    );
    assert!(!is_sensitive("spinning wheel"));
    // Фраза с секретом не мешает запомнить остальное и ничего секретного не пишет.
    let _ = m.learn("запомни, мой пароль 123");
    assert!(m.list(None).iter().all(|f| !is_sensitive(&f.text)));
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn spoken_secrets_are_not_written_to_the_conversation_log() {
    let d = tmp();
    let (mut m, _) = open(&d);
    m.add_turn("мой пин 1234", "ок", &["x"]).unwrap();
    m.add_turn("мой Passwort ist 99", "Geheimzahl", &[])
        .unwrap();
    m.add_turn("открой блокнот", "открыл", &[]).unwrap();
    let mut all = String::new();
    for e in fs::read_dir(&d).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            all.push_str(&fs::read_to_string(&p).unwrap_or_default());
        }
    }
    assert!(
        !all.contains("1234") && !all.contains("Passwort") && !all.contains("Geheimzahl"),
        "{all}"
    );
    assert!(all.contains("открой блокнот"));
    assert!(matches!(
        m.set_summary(1, "пароль 5"),
        Err(MemoryError::Sensitive)
    ));
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn yesterday_is_recalled_by_time_and_topic_and_nothing_is_made_up() {
    let d = tmp();
    let (mut m, c) = open(&d);
    m.add_turn("сделай таблицу расходов на ремонт", "", &[])
        .unwrap();
    m.add_turn("найди билеты в Казань", "", &[]).unwrap();
    c.advance(24 * 60 * 60);
    m.add_turn("открой почту", "", &[]).unwrap();
    let asked = |phrase: &str| m.recall_talk(phrase, 500);

    let all = asked("сделай как мы вчера говорили").unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.iter().all(|l| l.starts_with("вчера в ")));
    let one = asked("продолжи ту таблицу ремонта, о которой мы вчера говорили").unwrap();
    assert!(one.len() == 1 && one[0].contains("расходов"), "{one:?}");
    // Об отпуске разговора не было, и чужая просьба за него не выдаётся.
    assert_eq!(asked("мы раньше говорили про отпуск"), Some(Vec::new()));
    for other in [
        "что я скачал вчера",
        "открой вчерашний файл",
        "как называется файл, который я скачал вчера",
        "напиши начальнику, что буду завтра",
        "громче",
    ] {
        assert_eq!(asked(other), None, "{other}");
    }
}

/// День рассказывают главными делами, а остановились на деле, а не на ютубе после него. Ночью
/// «сегодня» ещё не кончилось.
#[test]
fn a_day_is_told_by_its_main_deeds() {
    let d = tmp();
    let (mut m, c) = open(&d);
    let hour = 60 * 60;
    // Восемь утра следующего дня.
    c.advance(DAY - m.clock.now() % DAY + 8 * hour);
    for (said, end) in [
        ("открой хром", ""),
        ("собери таблицу расходов за ноябрь", "не вышло"),
        ("Собери таблицу расходов за ноябрь", ""),
        ("найди билеты в Казань на выходные", ""),
        ("открой телеграм", ""),
        ("переведи договор аренды на немецкий", "не вышло"),
        ("сделай презентацию про вулканы", ""),
        ("открой ютуб", ""),
        ("сколько будет 5 на 5", ""),
    ] {
        m.add_turn(said, end, &[]).unwrap();
        c.advance(hour);
    }
    let day = m.recap("итоги дня").unwrap();
    assert_eq!((day.total, day.deeds.len()), (7, 4));
    assert_eq!(day.hours, Some(("8:00".into(), "15:00".into())));
    let told: Vec<_> = day.deeds.iter().map(|d| (&*d.said, d.failed)).collect();
    assert_eq!(told[0], ("Собери таблицу расходов за ноябрь", false));
    assert_eq!(told[2], ("переведи договор аренды на немецкий", true));
    let left = |m: &Memory| m.recap("на чём я остановился").unwrap().deeds[0].clone();
    assert_eq!(left(&m).said, "сделай презентацию про вулканы");
    assert!(m.recap("что мы делали вчера").unwrap().deeds.is_empty());
    // Час ночи.
    c.advance(8 * hour);
    assert_eq!(m.recap("что я делал сегодня").unwrap().total, 7);
    assert_eq!(m.recap("что мы делали вчера").unwrap().total, 7);
    let morning = m.recap("что мы делали утром").unwrap();
    assert_eq!((morning.total, &*morning.when), (3, "вчера утром"));
    assert_eq!(left(&m).when, "вчера в 14:00");
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn forget_this_takes_the_last_exchange_and_nothing_before_it() {
    let d = tmp();
    let (mut m, _) = open(&d);
    m.remember_said("я люблю зелёный чай").unwrap();
    m.end_exchange();
    m.learn("я живу в Берлине").unwrap();
    m.add_turn("я живу в Берлине, покажи карту", "", &[])
        .unwrap();
    let gone = m.forget_last().unwrap();
    assert!(gone.iter().any(|t| t.contains("Берлин")), "{gone:?}");
    // Второе «забудь это» подряд прежнего не достаёт.
    assert!(m.forget_last().unwrap().is_empty());
    drop(m);
    let disk = fs::read_dir(&d)
        .unwrap()
        .filter_map(|f| fs::read_to_string(f.unwrap().path()).ok())
        .collect::<String>();
    assert!(!disk.contains("Берлин") && disk.contains("чай"), "{disk}");
}

#[test]
fn a_fact_from_the_screen_is_not_the_owners() {
    let said = "запомни, что у меня аллергия на орехи, и ответь на письмо";
    assert!(own_fact("у хозяина аллергия на орехи", said).is_some());
    assert!(own_fact("Маша переезжает в Гамбург в мае", said).is_none());
    assert!(own_fact("на экране Иван Петров", "что тут на экране").is_none());
    assert!(own_fact("экран", "что тут на экране").is_none());
    let (mut m, _) = open(&tmp());
    let door = m.remember_said("мой код от подъезда 4471");
    assert!(matches!(door, Err(MemoryError::Sensitive)));
}

#[test]
fn the_owners_sheet_puts_health_first_and_fits() {
    let (mut m, _) = open(&tmp());
    for said in [
        "я люблю зелёный чай",
        "меня зовут Тимур",
        "мой брат Рашид живёт в Кёльне",
        "у меня аллергия на орехи",
        "завтра мне нельзя есть до обеда",
        "в пятницу мне нельзя пить кофе",
        "принтер стоит в коридоре",
    ] {
        m.remember_said(said).unwrap();
    }
    let all = m.about_owner(400);
    let order = ["орехи", "Тимур", "чай", "Рашид"];
    assert_eq!(all.len(), order.len(), "{all:?}");
    assert!(all.iter().zip(order).all(|(l, w)| l.contains(w)), "{all:?}");
    // О здоровье хозяин слышит один раз, на первом факте.
    assert!(m.take_health_news() && !m.take_health_news());
    m.remember_said("мне нельзя аспирин").unwrap();
    assert!(!m.take_health_news());
    m.forget("аспирин").unwrap();
    m.keep_in_mind(false);
    assert_eq!(m.about_owner(400), Vec::<String>::new());
    m.keep_in_mind(true);
    // В тесный листок здоровье входит первым.
    assert_eq!(m.about_owner(30), ["у меня аллергия на орехи"]);
    m.forget("орехи").unwrap();
    assert!(!m.about_owner(400).concat().contains("орехи"));
}
