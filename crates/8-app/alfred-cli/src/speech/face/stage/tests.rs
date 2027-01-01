#![allow(clippy::unwrap_used)]
use super::super::deed::{Carried, Programs};
use super::*;

/// Прогнать срок показанного.
fn wait(s: &mut Stage) -> Instant {
    let at = s.until().unwrap();
    s.tick(at, None);
    at
}

fn doing(id: u64) -> Cue {
    Cue::Do(ActionId::new(id), Deed::default())
}

fn done(id: u64, ok: Option<bool>) -> Cue {
    Cue::Result {
        id: ActionId::new(id),
        ok,
        deed: None,
    }
}

/// Новые строки, по которым видно, что на экране.
fn told(s: &mut Stage) -> Vec<String> {
    let state = |line: &String| {
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Some(sign) = line["sign"].as_str() {
            return format!("под сценой {sign}");
        }
        let text = line["text"].as_str().unwrap_or_default();
        let busy = if line["busy"] == true { "…" } else { "" };
        format!("{} {text}{busy}", line["state"].as_str().unwrap())
            .trim()
            .to_owned()
    };
    s.take().iter().map(state).collect()
}

#[test]
fn a_turn_is_shown_from_the_first_word_to_the_result() {
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    s.cue(&Cue::Heard, now);
    assert!(s.has_wave());
    s.cue(&Cue::Hushed, now);
    s.cue(&Cue::Busy { long: false }, now);
    assert_eq!(told(&mut s), ["think"]);
    s.cue(&doing(1), now);
    // Дело идёт: «думает» его не закрывает.
    s.cue(&Cue::Busy { long: true }, now);
    assert_eq!(told(&mut s), ["do"]);
    assert!(told(&mut s).is_empty());
    // Говорит, не отрываясь от дела: лист пропускает нажатия к программе под ним.
    s.cue(&Cue::Say("Открываю.".into()), now);
    assert_eq!(told(&mut s), ["say Открываю.…"]);
    // Итог виден сразу, а не когда он договорит.
    s.cue(&done(1, Some(true)), now);
    assert_eq!(told(&mut s), ["done", "say Открываю."]);
    s.cue(&Cue::SayStart, now);
    s.cue(&Cue::Say("Открыл \"Блокнот\".".into()), now);
    s.cue(&Cue::NewLine, now);
    s.cue(&Cue::TurnDone, now);
    assert_eq!(told(&mut s), ["say Открыл \"Блокнот\"."]);
    s.cue(&Cue::Say("- Пусто.".into()), now);
    s.cue(&Cue::Say("Пишите.".into()), now);
    assert_eq!(told(&mut s), ["say Открыл \"Блокнот\".\n- Пусто. Пишите."]);
    // Голос звучит дольше расчёта: лист не уходит. Дослушали: стоит ровно сколько надо, а не
    // сколько осталось по расчёту.
    let at = s.until().unwrap();
    s.tick(at, Some(true));
    assert!(s.has_wave());
    s.tick(at, Some(false));
    assert_eq!(s.until(), Some(at + Scene::after_speech(s.scene)));
    // Итог уже сказан словами: галочка после них мелькнула бы лишний раз.
    wait(&mut s);
    assert_eq!(told(&mut s), ["rest"]);
    assert_eq!(s.until(), None);
}

#[test]
fn what_he_asked_not_to_show_is_gone_at_once_and_does_not_come_back() {
    let now = Instant::now();
    let hidden = Hidden::default();
    let mut s = Stage::new(hidden.clone());
    let gone = r#"{"state":"rest","now":true}"#;
    s.cue(&doing(1), now);
    s.cue(&done(1, Some(true)), now);
    s.take();
    s.look(false, now);
    s.cue(&Cue::Heard, now);
    s.take();
    // «Это»: последняя сцена, а не волна, которая идёт, пока он говорит.
    s.look(false, now);
    s.cue(&Cue::Looks(Looks::Hide(None)), now);
    assert_eq!(s.take()[0], gone);
    assert!(hidden.hides_deed("") && !hidden.hides(Part::Wave));
    s.cue(&doing(2), now);
    assert_eq!(told(&mut s), ["think"]);
    s.cue(&done(2, Some(true)), now);
    s.cue(&Cue::TurnDone, now);
    wait(&mut s);
    assert_eq!(told(&mut s), ["rest"]);
    s.cue(&Cue::Looks(Looks::Hide(Some(Part::All))), now);
    for cue in [Cue::Heard, Cue::Busy { long: true }, Cue::Say("Да.".into())] {
        s.cue(&cue, now);
        assert!(!s.has_wave() && told(&mut s).iter().all(|line| line == "rest"));
    }
    // Вопрос виден всегда, а слова, когда их нечем произнести.
    s.cue(&Cue::Ask, now);
    assert_eq!(told(&mut s), ["ask Да."]);
    s.cue(&Cue::Hush, now);
    s.cue(&Cue::Mute(true), now);
    s.cue(&Cue::Say("Готово.".into()), now);
    assert_eq!(told(&mut s), ["say Готово."]);
    s.cue(&Cue::Looks(Looks::Back(None)), now);
    s.cue(&Cue::Heard, now);
    assert_eq!(told(&mut s), ["listen"]);
}

#[test]
fn every_deed_of_a_long_turn_begins_and_ends_on_the_screen() {
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    s.cue(&Cue::Busy { long: true }, now);
    s.cue(&Cue::Say("Сейчас перенесу.".into()), now);
    told(&mut s);
    // Дело быстрее, чем лицо успело проснуться: видны и начало, и итог, и слова под ними.
    s.cue(&doing(1), now);
    s.cue(&done(1, Some(true)), now);
    assert_eq!(told(&mut s), ["do", "done", "say Сейчас перенесу."]);
    // Второе началось раньше, чем кончилось первое: итог чужого дела свою сцену не кончает.
    s.cue(&doing(2), now);
    s.cue(&doing(3), now);
    s.cue(&done(2, Some(true)), now);
    assert_eq!(told(&mut s), ["do", "do", "say Сейчас перенесу.…"]);
    wait(&mut s);
    assert_eq!(told(&mut s), ["do"]);
    s.cue(&done(3, Some(false)), now);
    assert_eq!(told(&mut s), ["fail"]);
    // Мозг думает дальше, а сцену ещё досматривают.
    s.cue(&Cue::Busy { long: true }, now);
    assert!(told(&mut s).is_empty());
    assert_eq!(wait(&mut s), now + SCENE);
    assert_eq!(told(&mut s), ["под сценой think"]);
    assert_eq!(wait(&mut s), now + SCENE + MUSES);
    assert_eq!(told(&mut s), ["think"]);
    // «Материя» упала и поднялась.
    s.cue(&doing(4), now);
    told(&mut s);
    s.repeat();
    assert_eq!(told(&mut s), ["do"]);
}

/// Окно Альфреда собирают сами точки: картина в углу показывала бы то же второй раз.
#[test]
fn alfreds_own_window_needs_no_second_picture() {
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    let programs = Programs {
        name: |_| None,
        icon: |_| None,
    };
    let op = alfred_domain::PlayerOp::Open(None);
    let own = Deed::of(&alfred_domain::ActionKind::OwnPlayer { op }, programs);
    s.cue(&Cue::Do(ActionId::new(1), own), now);
    assert_eq!(told(&mut s), ["think"]);
    s.cue(&done(1, Some(true)), now);
    s.cue(&Cue::TurnDone, now);
    wait(&mut s);
    assert_eq!(told(&mut s), ["rest"]);
}

/// Под сценой слова стоят меньше, чем на листе, и раздумье перед ответом её не уводит.
#[test]
fn words_under_a_scene_go_sooner_than_a_sheet() {
    let now = Instant::now();
    let stands = |words: &str, thinks: bool| {
        let mut s = Stage::new(Hidden::default());
        s.cue(&Cue::Busy { long: true }, now);
        s.cue(&doing(1), now);
        s.cue(&done(1, Some(true)), now);
        s.take();
        if thinks {
            wait(&mut s);
            assert_eq!(told(&mut s), ["под сценой think"]);
        }
        s.cue(&Cue::Say(words.into()), now);
        let spoken = PER_CHAR * u32::try_from(words.chars().count()).unwrap();
        s.until().unwrap().duration_since(now + spoken)
    };
    let brief = "Нашёл письмо.";
    assert_eq!(stands(brief, false), Duration::from_secs(2));
    assert_eq!(stands(brief, true), Duration::from_secs(2));
    assert_eq!(stands(&brief.repeat(14), false), Duration::from_secs(4));
}

/// Отчёты о шагах длинного дела не копятся: под сценой стоит сказанное о нынешнем шаге, а длинный
/// ответ начинает лист с первого своего слова.
#[test]
fn reports_of_past_steps_do_not_grow_into_a_sheet() {
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    let last = |s: &mut Stage| told(s).pop().unwrap();
    s.cue(&Cue::Busy { long: true }, now);
    let report = "Сделал в таблице, но один элемент не вышел: формула в третьей строке.";
    for id in 1..6 {
        s.cue(&doing(id), now);
        s.cue(&done(id, Some(true)), now);
        s.cue(&Cue::Say(report.into()), now);
        assert_eq!(last(&mut s), format!("say {report}"));
        assert!(Scene::is_under(s.scene));
    }
    s.cue(&doing(6), now);
    s.cue(&done(6, Some(true)), now);
    let answer = ["Билеты 120 евро, жильё 340."; 8].join(" ");
    s.cue(&Cue::Say(answer.clone().into()), now);
    assert_eq!(last(&mut s), format!("say {answer}"));
    // Лист ещё читают вслух: следующее дело его не стирает.
    s.tick(s.until().unwrap(), Some(true));
    s.cue(&doing(7), now);
    s.cue(&Cue::Say("Сохранил.".into()), now);
    assert_eq!(last(&mut s), format!("say {answer} Сохранил.…"));
    for sounds in [true, false] {
        s.tick(s.until().unwrap(), Some(sounds));
    }
    s.cue(&doing(8), now);
    s.cue(&Cue::Say("Закрыл.".into()), now);
    assert_eq!(last(&mut s), "say Закрыл.…");
    // Без голоса хозяин читает всё сам, и терять слова нельзя.
    s.cue(&Cue::Mute(true), now);
    s.cue(&doing(9), now);
    s.cue(&Cue::Say("Готово.".into()), now);
    assert_eq!(last(&mut s), "say Закрыл. Готово.…");
}

#[test]
fn a_window_that_rides_is_named_while_its_deed_goes_on() {
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    let window = Carried {
        id: 7,
        from: [0, 0, 800, 600],
        to: [1920, 0, 2720, 600],
    };
    let rides = |id| Cue::Carries(ActionId::new(id), window);
    let named = |s: &mut Stage| {
        let lines = s.take();
        lines.iter().filter(|line| line.contains("window")).count()
    };
    s.cue(&doing(1), now);
    s.cue(&rides(1), now);
    assert_eq!(named(&mut s), 1);
    // «Материю» подняли заново, а окно уже уехало.
    s.repeat();
    assert_eq!(named(&mut s), 0);
    s.cue(&done(1, Some(true)), now);
    s.cue(&rides(1), now);
    assert_eq!(named(&mut s), 0);
}

/// Значок, на котором «Материя» упала, второй раз её не уронит.
#[test]
fn a_fall_with_an_icon_leaves_the_scenes_without_icons() {
    use alfred_domain::{ActionKind, AppId};
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    let open = |id| {
        let app = AppId::new("notepad").unwrap();
        let programs = Programs {
            name: |_| None,
            icon: |_| Some(r"C:\a.lnk".into()),
        };
        let deed = Deed::of(&ActionKind::OpenApp { app }, programs);
        Cue::Do(ActionId::new(id), deed)
    };
    let icons = |s: &mut Stage| {
        let lines = s.take();
        let with = lines.iter().filter(|line| line.contains("icon"));
        (lines.len(), with.count())
    };
    s.cue(&open(1), now);
    assert_eq!(icons(&mut s), (1, 1));
    s.fell();
    s.repeat();
    assert_eq!(icons(&mut s), (1, 0));
    s.cue(&open(2), now);
    assert_eq!(icons(&mut s), (1, 0));
}

#[test]
fn a_question_waits_and_noise_or_stop_clears_the_screen() {
    let now = Instant::now();
    let mut s = Stage::new(Hidden::default());
    s.cue(&Cue::Busy { long: false }, now);
    s.cue(&Cue::SayStart, now);
    s.cue(&Cue::Say("Выключить компьютер?".into()), now);
    s.cue(&Cue::Ask, now);
    s.cue(&Cue::TurnDone, now);
    assert_eq!(told(&mut s), ["ask Выключить компьютер?"]);
    assert!(s.until().unwrap() >= now + QUESTION);
    s.cue(&Cue::Heard, now);
    s.cue(&Cue::Hushed, now);
    wait(&mut s);
    assert_eq!(told(&mut s), ["rest"]);
    // «Стоп» посреди дела: ни «делаю», ни «сделано» после него нет.
    s.cue(&doing(1), now);
    s.cue(&Cue::Cut, now);
    s.cue(&done(1, Some(true)), now);
    assert_eq!(told(&mut s), ["do", "rest"]);
    assert_eq!(s.until(), None);
}
