use super::*;

#[test]
fn name_is_heard_loosely_but_not_everywhere() {
    for t in [
        "Альфред, открой блокнот",
        "алфред открой",
        "олфред",
        "альфрет",
        "Alfred open",
        "альфреда позови",
    ] {
        assert!(mentions_name(t), "{t}");
    }
    for t in [
        "открой блокнот",
        "альберт пришёл",
        "алфавит",
        "фред",
        "давай посмотрим фильм",
    ] {
        assert!(!mentions_name(t), "{t}");
    }
}

#[test]
fn listen_commands() {
    assert_eq!(listen_command("Альфред, не слушай"), Some(Listen::Sleep));
    assert_eq!(listen_command("не слушай меня"), Some(Listen::Sleep));
    assert_eq!(listen_command("альфред слушай"), Some(Listen::Wake));
    assert_eq!(listen_command("Альфред"), Some(Listen::Wake));
    assert_eq!(listen_command("открой блокнот"), None);
}

#[test]
fn window_busy_and_sleep() {
    let mut g = Gate::off();
    g.enable(AddressingConfig::default());
    // Окна нет: нужна фраза с именем.
    g.start_phrase(0, false);
    assert_eq!(g.check("это в телевизоре"), Check::Rejected);
    assert_eq!(g.check("альфред открой"), Check::Newly);
    assert_eq!(g.check("открой"), Check::Accepted);
    // Ответили: 10 с окно, потом закрыто.
    g.extend(0);
    g.start_phrase(5 * 16_000, false);
    assert_eq!(g.check("открой блокнот"), Check::Accepted);
    g.start_phrase(11 * 16_000, false);
    assert_eq!(g.check("открой блокнот"), Check::Rejected);
    // Пока заняты: чужая речь не принимается даже в окне.
    g.start_phrase(5 * 16_000, true);
    assert_eq!(g.check("шум"), Check::Rejected);
    // Спит: окно не работает.
    g.set_asleep(true, Some("ок"));
    g.start_phrase(5 * 16_000, false);
    assert_eq!(g.check("открой"), Check::Rejected);
}

#[test]
fn nameless_chain_is_limited_and_name_resets_it() {
    let mut g = Gate::off();
    g.enable(AddressingConfig::default());
    g.extend(0);
    for _ in 0..3 {
        g.start_phrase(1000, false);
        assert_eq!(g.check("раз"), Check::Accepted);
        g.accepted_final("раз");
        g.extend(1000);
    }
    g.start_phrase(2000, false);
    assert_eq!(g.check("четыре"), Check::Rejected);
    // О пределе говорится вслух, но один раз.
    g.rejected_final();
    assert_eq!(g.take_ack(), Some(NAME_ME));
    g.start_phrase(2000, false);
    g.rejected_final();
    assert_eq!(g.take_ack(), None);
    assert_eq!(g.check("альфред четыре"), Check::Newly);
    g.accepted_final("альфред четыре");
    assert!(g.surely_ours());
    g.start_phrase(3000, false);
    assert_eq!(g.check("пять"), Check::Accepted);
    // По окну разговора могла пройти и чужая фраза.
    g.accepted_final("пять");
    assert!(!g.surely_ours());
}

#[test]
fn yes_to_our_question_needs_no_name_but_only_yes_or_no() {
    let mut g = Gate::off();
    g.enable(AddressingConfig::default());
    g.speaks(0, 20);
    assert!(!g.is_answer("да", 100));
    g.expect_answer(true);
    assert!(g.is_answer("да", 100));
    assert!(g.is_answer("нет", 100));
    assert!(!g.is_answer("открой блокнот", 100));
    assert!(!g.is_answer("да", 60 * 16_000));
}

#[test]
fn waking_up_resets_the_nameless_count() {
    let mut g = Gate::off();
    g.enable(AddressingConfig::default());
    g.extend(0);
    for _ in 0..3 {
        g.accepted_final("раз");
    }
    g.set_asleep(true, None);
    g.set_asleep(false, None);
    g.start_phrase(100, false);
    assert_eq!(g.check("дальше"), Check::Accepted);
}

#[test]
fn the_real_end_of_speech_replaces_the_estimate() {
    let open = |ended: u64| {
        let mut g = Gate::off();
        g.enable(AddressingConfig::default());
        // Длинный ответ с позиции 1 с: по оценке 75 с звука, а смолк он на `ended`.
        g.speaks(16_000, 1000);
        g.fell_silent(ended);
        g.start_phrase(20 * 16_000, false);
        g.check("открой блокнот") == Check::Accepted
    };
    assert!(!open(5 * 16_000), "окно закрылось на 15-й секунде");
    assert!(open(12 * 16_000));
    // Конец прошлого звука о новом ответе не говорит: остаётся оценка.
    assert!(open(8_000));
}

#[test]
fn in_a_talk_only_the_name_or_the_key_opens_the_way_to_the_hands() {
    let mut g = Gate::off();
    g.enable(AddressingConfig::default());
    g.extend(0);
    // Начата по окну разговора, а кончилась уже в беседе.
    assert!(g.start_phrase(50, false));
    g.talk(true);
    assert_eq!(g.check("открой блокнот"), Check::Talk);
    // Окно открыто, но в беседе оно ничего не значит.
    g.start_phrase(100, false);
    assert_eq!(g.check("открой блокнот"), Check::Talk);
    assert_eq!(g.check("открой блокнот альфред"), Check::Newly);
    assert_eq!(g.check("открой блокнот альфред"), Check::Accepted);
    // Имя только послышалось: решает итог.
    assert!(g.lost_name("открой блокнот"));
    assert_eq!(g.check("открой блокнот"), Check::Talk);
    // Звучит наш голос.
    g.start_phrase(200, true);
    assert_eq!(g.check("расскажите подробнее"), Check::Rejected);
    g.call(300);
    g.start_phrase(400, true);
    assert_eq!(g.check("открой блокнот"), Check::Accepted);
    assert!(!g.lost_name("открой блокнот"));
    // Кончилась беседа: окно ещё открыто, но хозяин договаривает не рукам.
    g.start_phrase(500, false);
    g.talk(false);
    assert_eq!(g.check("закрой всё"), Check::Rejected);
    g.start_phrase(600, false);
    assert_eq!(g.check("закрой всё"), Check::Rejected);
    assert_eq!(g.check("альфред закрой всё"), Check::Newly);
}

#[test]
fn right_after_a_request_a_fix_or_the_rest_of_it_needs_no_name_even_over_our_voice() {
    const OURS: &str = "Открыл Калькулятор.";
    let over = |at: u64, text: &str| {
        let mut g = Gate::off();
        g.enable(AddressingConfig::default());
        g.may_go_on(0);
        assert!(!g.start_phrase(at, true));
        let check = g.resumed(text, OURS).unwrap_or_else(|| g.check(text));
        // Дальше по этой фразе решать больше нечего.
        assert!(check == Check::Rejected || g.check("и ещё слова") == Check::Accepted);
        check
    };
    for fix in [
        "хотя нет лучше блокнот",
        "нет открой блокнот",
        "не калькулятор а блокнот",
        "верни как было",
    ] {
        assert_eq!(over(16_000, fix), Check::Newly, "{fix}");
    }
    for more in [
        "и напиши привет",
        "а потом закрой хром",
        "и глянь почту",
        "и на сколько он закроется",
        "закрой хром",
    ] {
        assert_eq!(over(16_000, more), Check::GoesOn, "{more}");
    }
    for no in [
        "и",
        "нет",
        "открой калькулятор",
        "открыл калькулятор",
        "сегодня в эфире",
        "сколько можно",
        "и вот тогда мы поехали",
    ] {
        assert_eq!(over(16_000, no), Check::Rejected, "{no}");
    }
    // Две секунды прошли: без имени поверх нашего голоса ничего не слушаем.
    assert_eq!(over(3 * 16_000, "и напиши привет"), Check::Rejected);
}

#[test]
fn over_our_voice_a_nameless_chain_ends_too() {
    const MORE: &str = "и смотри что дальше";
    let mut g = Gate::off();
    g.enable(AddressingConfig::default());
    g.may_go_on(0);
    let heard = (1..=8u64).filter(|i| {
        g.start_phrase(i * 24_000, true);
        let ours = g.resumed(MORE, "Открыл.").is_some();
        if ours {
            g.accepted_final(MORE);
            g.may_go_on(i * 24_000);
        }
        ours
    });
    assert_eq!(heard.count(), usize::from(MAX_NAMELESS));
}
