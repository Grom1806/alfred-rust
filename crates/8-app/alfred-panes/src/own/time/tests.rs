use super::super::piece::desk;
use super::*;

#[test]
fn a_timer_counts_down_rings_once_and_tells_who_rang() {
    let mut desk = desk("Кухня");
    let mut timer = Timer::new(0, String::new(), 3.0, true);
    assert!(timer.turn(10.0, &mut desk));
    assert_eq!(timer.text(10.0), "0:03");
    // Просыпается ровно тогда, когда меняется цифра.
    let next = timer.next_turn(10.0).unwrap();
    assert!((next - 11.0).abs() < 0.05, "{next}");
    assert_eq!(timer.text(next), "0:02");
    assert_eq!(timer.next_turn(12.5), Some(13.0));
    assert!(timer.turn(13.0, &mut desk) && !timer.turn(14.0, &mut desk));
    assert_eq!(desk.says, [Say::Rang("Кухня".to_owned())]);
    // «Стоп» гасит звонок и не пускает таймер снова, а второе нажатие пускает.
    timer.act(0, 15.0);
    assert_eq!(timer.run, Run::Over);
    timer.act(0, 16.0);
    assert_eq!(timer.run, Run::Going(19.0));
    // Плюс минута после звонка: время идёт дальше.
    assert!(timer.turn(19.0, &mut desk) && timer.rings());
    timer.act(2, 20.0);
    assert_eq!(timer.text(20.0), "1:00");
}

#[test]
fn a_ring_nobody_hushed_calms_down_by_itself() {
    let mut timer = Timer::new(0, String::new(), 3.0, false);
    timer.run = Run::Rings(10.0);
    let end = timer.next_turn(10.0).unwrap();
    assert!(timer.turn(end, &mut desk("Кухня")) && timer.run == Run::Over);
    assert_eq!(timer.next_turn(end), None);
}

#[test]
fn a_timer_remembers_its_rest_and_goes_on_only_in_an_open_window() {
    let mut timer = Timer::new(0, String::new(), 600.0, false);
    timer.act(0, 100.0);
    let kept = timer.kept(160.0);
    let recalled = |now, secs, go| {
        let mut timer = Timer::new(0, String::new(), secs, go);
        timer.recall(&kept, now);
        timer.run
    };
    assert_eq!(recalled(Some(160.0), 600.0, false), Run::Going(700.0));
    assert_eq!(recalled(None, 600.0, false), Run::Still(540.0));
    // Просят пустить закрытый: таймер начинается заново.
    assert_eq!(recalled(None, 600.0, true), Run::Soon(600.0));
    // Время сменили на ходу: он идёт дальше, хотя «пустить» мозг не написал.
    assert_eq!(recalled(Some(160.0), 300.0, false), Run::Soon(300.0));
    assert_eq!(recalled(None, 300.0, false), Run::Still(300.0));
    // Окно пересобрали раньше, чем таймер успел пойти.
    let kept = Timer::new(0, String::new(), 600.0, true).kept(5.0);
    let mut timer = Timer::new(0, String::new(), 600.0, false);
    timer.recall(&kept, Some(5.0));
    assert_eq!(timer.run, Run::Going(605.0));
}

#[test]
fn a_timer_does_by_words_what_the_hand_would_do() {
    let mut desk = desk("Кухня");
    let mut timer = Timer::new(0, String::new(), 600.0, false);
    let mut does = |deed: Deed, now: f64| {
        let did = timer.does(&deed, now, &mut desk);
        (did, timer.text(now))
    };
    let text = |text: &str| text.to_owned();
    assert_eq!(does(Deed::Go(false), 0.0), (Did::Same, text("10:00")));
    assert_eq!(does(Deed::Go(true), 0.0), (Did::Done, text("10:00")));
    assert_eq!(does(Deed::Go(true), 60.0), (Did::Same, text("9:00")));
    let less = Deed::By(Value::from("-2 мин"));
    assert_eq!(does(less, 60.0), (Did::Done, text("7:00")));
    assert_eq!(does(Deed::Go(false), 120.0), (Did::Done, text("6:00")));
    let other = Deed::Set(Value::from("5 мин"));
    assert_eq!(does(other, 200.0), (Did::Done, text("5:00")));
    assert_eq!(does(Deed::Reset, 200.0), (Did::Same, text("5:00")));
    // Окно только что открыли, и таймер ещё не пошёл: прибавка его не останавливает.
    let mut timer = Timer::new(0, String::new(), 600.0, true);
    timer.does(&Deed::By(Value::from("1 мин")), 0.0, &mut desk);
    assert_eq!(timer.run, Run::Soon(660.0));
}
