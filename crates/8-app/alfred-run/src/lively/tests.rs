use std::time::Duration;

use super::check::{fault, misshapen, varies};
use super::{Entry, FIRST_DAY, Lively, SHAPES, VARIANTS, asked};

fn empty(name: &str) -> (Lively, std::path::PathBuf) {
    let file = std::env::temp_dir().join(format!("alfred-lively-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    (Lively::kept_in(file.clone()), file)
}

/// Варианты звучат по кругу с тем же именем, сочинителю имя не уходит, запас переживает перезапуск.
#[test]
fn a_worn_phrase_is_said_in_other_words_and_its_name_stays_here() {
    let (lively, file) = empty("circle");
    let same = "Создал папку Тайный проект.";
    for _ in 0..2 {
        assert_eq!(lively.say(same).as_deref(), Some(same), "запаса нет");
    }
    assert!(
        lively.ask(Duration::from_mins(5)).is_none(),
        "только что говорил"
    );
    let ask = lively.ask(Duration::ZERO).unwrap();
    assert_eq!(ask.text, "1| Создал папку {1}.\n");
    let reply =
        "1| Готово, создал папку {1}.\n1| Не создал папку {1}.\n1| Создал.\n7| Чужое.\nпояснение";
    assert_eq!(lively.learn(&ask, reply), (1, 3));
    assert!(lively.ask(Duration::ZERO).is_none(), "ещё не износились");
    for lively in [lively, Lively::kept_in(file.clone())] {
        let said: Vec<_> = (0..4).map(|_| lively.say("Создал папку Отчёты.")).collect();
        let other = Some("Готово, создал папку Отчёты.".to_owned());
        assert_eq!(said.iter().filter(|s| **s == other).count(), 2);
        assert_eq!(
            said.iter()
                .flatten()
                .filter(|s| *s == "Создал папку Отчёты.")
                .count(),
            2
        );
        let two: Vec<_> = (0..2)
            .filter_map(|_| lively.say("Создал папку Отчёты. Идёт дождь."))
            .collect();
        assert!(two.contains(&"Готово, создал папку Отчёты. Идёт дождь.".to_owned()));
        lively.keep_same(true);
        assert_eq!(
            (
                lively.say("Создал папку Отчёты."),
                lively.say("Создал папку Отчёты.")
            ),
            (None, None)
        );
        lively.keep_same(false);
    }
    let _ = std::fs::remove_file(file);
}

/// Вопросы, деньги, удаление и отказы не меняются и сочинителю не уходят.
#[test]
fn careful_phrases_always_sound_the_same() {
    let (lively, file) = empty("careful");
    for text in [
        "Блокнот не запущен. Открыть?",
        "Нажал «Отправить».",
        "Нажал «Удалить всё».",
        "Забыл.",
        "Очистил Корзину.",
        "Выключаю через десять секунд.",
        "Enter не нажал: здесь он может отправить или запустить.",
        "Здесь вводят пароль, такую страницу я не читаю.",
        "Мама звонила вчера вечером.",
    ] {
        for _ in 0..3 {
            assert_eq!(lively.say(text), None, "{text}");
        }
    }
    assert!(lively.ask(Duration::ZERO).is_none());
    let _ = std::fs::remove_file(file);
}

#[test]
fn a_variant_must_mean_the_same() {
    for (shape, good) in [
        ("Готово.", "Всё сделано."),
        ("Открыл {name}.", "Всё, {name} перед вами."),
        ("Нажал «{target}».", "Кнопку «{target}» нажал, готово."),
        ("Громкость {n}.", "Теперь громкость {n}."),
        ("Не вижу «{target}».", "Искал, но не вижу «{target}»."),
        ("Напомню через {1}.", "Хорошо, напомню через {1}."),
        ("{name} уже открыт.", "Окно {name} уже открыто."),
        ("Wi-Fi включён.", "Готово, Wi-Fi включён."),
    ] {
        assert_eq!(fault(shape, good), None, "{good}");
    }
    for (shape, bad) in [
        ("Готово.", "Сейчас сделаю."),
        ("Готово.", "Готово?"),
        ("Готово.", "Я не справился."),
        ("Звук выключен.", "Звук включён."),
        ("Громкость {n}.", "Сделал на {n}."),
        (
            "Громкость {n}.",
            "Громкость теперь такая, как вы и просили, ровно {n}.",
        ),
        ("Не удалось запустить {name}.", "Запустить {name} удалось."),
        ("Включаю {1}.", "Включаю музыку {1}."),
        ("Включаю {1}.", "Включаю тебе {1}."),
        ("Поставил на паузу.", "Поставил на паузу 5 минут."),
        ("Вернул.", "Вернул всё."),
        ("Открыл {name}.", "Открыл бы {name}."),
        ("Закрыл {name}.", "{name} на экране."),
        ("Не нашёл такой папки.", "Не успел найти такой папки."),
        (
            "Не удалось открыть {name}.",
            "Не удалось, но открыл {name}.",
        ),
    ] {
        assert!(fault(shape, bad).is_some(), "{bad}");
    }
}

#[test]
fn the_owner_turns_it_off_and_on_by_word() {
    for (text, same) in [
        ("Альфред, отвечай коротко и одинаково", Some(true)),
        ("отвечай по-разному", Some(false)),
        ("говори разными словами", Some(false)),
        ("отвечай коротко", None),
        ("отвечай маме одинаково", None),
    ] {
        assert_eq!(asked(text), same, "{text}");
    }
}

/// Запас первого дня годен весь, а сочинённое по ходу жизни его вытесняет.
#[test]
fn the_first_day_stock_is_sound() {
    let (mut shown, mut faults) = ("", Vec::new());
    for line in FIRST_DAY.lines() {
        if let Some(phrase) = line.strip_prefix("= ") {
            shown = phrase;
            if !SHAPES.iter().any(|s| s.shown == shown) || !varies(shown) {
                faults.push(format!("{shown}: такой фразы нет"));
            }
        } else if let Some(why) = misshapen(shown, line) {
            faults.push(format!("{shown} -> {line}: {why}"));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    let mut entry = Entry::default();
    assert!(entry.others("Открыл {name}.").len() >= 6);
    entry.variants = (0..VARIANTS).map(|n| n.to_string().into()).collect();
    assert_eq!(
        entry.others("Открыл {name}."),
        ["0", "1", "2", "3", "4", "5", "6", "7"]
    );
}
