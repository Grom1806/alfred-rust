use super::*;

const MS: u64 = PER_MS;
const SECOND: u64 = 1000 * MS;

/// Целая фраза без имени, договорённая в `at`.
fn phrase(talk: &mut Talk, text: &str, at: u64) {
    talk.speech_started();
    talk.speech_ended(at);
    talk.hear(BESIDE, text, at);
}

#[test]
fn noise_nearby_does_not_keep_the_talk_alive() {
    let mut talk = Talk::new(0);
    for second in (10..180).step_by(10) {
        phrase(&mut talk, "и о погоде", second * SECOND);
        // Собеседнику слово дают, а он каждый раз молчит: это не ему.
        talk.take();
        assert!(!talk.over(second * SECOND));
    }
    assert!(talk.over(180 * SECOND));
    // Имя, его собственные слова и «слушаю дальше» отодвигают конец.
    talk.listen(TalkHeard::Called { at: 100 * SECOND });
    assert!(!talk.over(279 * SECOND));
    talk.answered(200 * SECOND);
    assert!(!talk.over(379 * SECOND));
    assert!(talk.over(380 * SECOND));
    assert!(!talk.not_mine() && !talk.not_mine());
    talk.answered(200 * SECOND);
    assert!(!talk.not_mine() && !talk.not_mine() && talk.not_mine());
}

#[test]
fn the_answer_waits_for_the_owner_to_finish() {
    let mut talk = Talk::new(0);
    phrase(&mut talk, "я сегодня устал", SECOND);
    assert!(!talk.due(SECOND + 899 * MS));
    // Заговорил снова до срока: ждём конца новой фразы, даже если слов в ней не разобрать.
    talk.speech_started();
    assert!(!talk.due(10 * SECOND));
    talk.speech_ended(10 * SECOND);
    assert!(!talk.due(10 * SECOND + 899 * MS));
    assert!(talk.due(10 * SECOND + 900 * MS));
    phrase(&mut talk, "Почему так?", 11 * SECOND);
    assert!(talk.due(11 * SECOND));
    talk.take();
    assert!(!talk.due(20 * SECOND), "отвечать не на что");
    // После долгого молчания пауза обычная, а вот минуту рассказа без пауз он уже не ждёт.
    phrase(&mut talk, "знаете что", 90 * SECOND);
    assert!(!talk.due(90 * SECOND));
    phrase(&mut talk, "и вот он приходит", 150 * SECOND);
    assert!(talk.due(150 * SECOND));
}

#[test]
fn words_put_back_are_not_lost_and_not_put_off_forever() {
    let mut talk = Talk::new(0);
    talk.hear(BESIDE, "Мама\nзвонила.", 0);
    talk.hear(CALLED, "Альфред, слышишь", 0);
    let words = talk.take();
    assert_eq!(words, "рядом: Мама звонила.\nпо имени: Альфред, слышишь");
    // Заговорил поверх раздумья; новые слова могли прийти и раньше, чем вернулись старые.
    assert!(talk.yields());
    phrase(&mut talk, "Мы поссорились.", SECOND);
    talk.put_back(&words);
    assert!(talk.due(SECOND + PAUSE));
    let words = talk.take();
    assert_eq!(
        words,
        "рядом: Мама звонила.\nпо имени: Альфред, слышишь\nрядом: Мы поссорились."
    );
    assert!(talk.yields());
    talk.put_back(&words);
    assert!(!talk.yields(), "третий раз подряд он уже отвечает");
    assert_eq!(talk.take(), words);
    talk.answered(2 * SECOND);
    assert!(talk.yields());
    // Старое уходит с начала и целыми репликами.
    for n in 0..200 {
        talk.hear(BESIDE, &format!("это уже {n} реплика про одно и то же"), 0);
    }
    let long = talk.take();
    assert!(long.chars().count() < MAX_CHARS);
    assert!(long.ends_with("199 реплика про одно и то же"));
    assert!(long.lines().all(|l| l.starts_with("рядом: это уже ")));
    talk.hear(BESIDE, &"слово ".repeat(2000), 0);
    assert!(talk.take().chars().count() <= MAX_CHARS + 8);
}

#[test]
fn a_farewell_is_the_whole_phrase() {
    for text in [
        "Пока!",
        "Ну всё, пока-пока.",
        "До свидания, Альфред",
        "Спасибо большое, до свидания",
        "ладно, спокойной ночи",
    ] {
        assert_eq!(farewell(text), Some(Farewell::Aloud), "{text}");
    }
    for text in [
        "хватит",
        "Давай закончим.",
        "Всё, спасибо!",
        "На сегодня всё",
        "ладно, хватит на сегодня",
        "давайте заканчивать разговор",
    ] {
        assert_eq!(farewell(text), Some(Farewell::Silent), "{text}");
    }
    for text in [
        "пока не знаю",
        "пока хорошо",
        "пока всё",
        "всё хорошо, спасибо",
        "я сказал ему хватит",
        "денег хватит",
        "Хватит?",
        "мы закончили разговор",
        "спасибо",
        "всё",
        "Альфред",
    ] {
        assert_eq!(farewell(text), None, "{text}");
    }
}
