//! Замер на поддельных программах: цены каналов заданы, не измерены на ПК.

use super::*;

/// Какие каналы у какой программы по-настоящему работают.
struct Fake {
    works: Vec<(&'static str, Channel)>,
    extra_cost: u32,
    can_reset: bool,
}

impl Runner for Fake {
    fn offers(&self, _app: &str) -> Vec<Channel> {
        // Проверка видит все каналы, а работают не все: реестр знает объект, а он закрыт для чужих.
        vec![
            Channel::Object,
            Channel::File,
            Channel::Protocol,
            Channel::Window,
        ]
    }
    fn reset_sheet(&mut self, _app: &str) -> bool {
        self.can_reset
    }
    fn run(&mut self, app: &str, _skill: &str, c: Channel) -> (Done, u32) {
        let ok = self.works.iter().any(|(a, ch)| *a == app && *ch == c);
        // Неудача тоже стоит: вызов, ожидание ответа, закрытие.
        let ms = if ok {
            c.default_cost()
        } else {
            300 + self.extra_cost
        };
        (if ok { Done::Yes } else { Done::No }, ms)
    }
}

fn world() -> Fake {
    Fake {
        works: vec![
            ("office", Channel::Object),
            ("chat", Channel::Protocol),
            ("paint", Channel::Window),
            ("sheet", Channel::File),
        ],
        extra_cost: 0,
        can_reset: true,
    }
}

const APPS: [&str; 4] = ["office", "chat", "paint", "sheet"];

#[test]
fn memory_stops_paying_for_channels_that_fail_here() {
    let (mut with, mut without) = (Router::default(), 0_u32);
    let mut spent_with = 0_u32;
    let mut done = 0;
    for _round in 0..5 {
        for app in APPS {
            let r = with.run(&mut world(), app, "shape", true);
            spent_with += r.spent;
            done += u32::from(r.by.is_some());
            // Без памяти каждый раз заново по цене.
            without += Router::default()
                .run(&mut world(), app, "shape", true)
                .spent;
        }
    }
    eprintln!(
        "20 запусков: с памятью {spent_with} мс, без памяти {without} мс, все {done} из 20 вышли"
    );
    assert_eq!(done, 20);
    assert!(
        spent_with * 10 < without * 8,
        "память должна давать минус пятую часть и больше"
    );
}

#[test]
fn the_window_is_the_last_resort_and_writers_need_an_own_sheet() {
    let mut r = Router::default();
    let got = r.run(&mut world(), "paint", "shape", true);
    assert_eq!(got.by, Some(Channel::Window));
    // Чужой лист: ничего не пробуется, в том числе кнопки окна.
    let mut r = Router::default();
    let got = r.run(&mut world(), "office", "shape", false);
    assert_eq!((got.by, got.tried), (None, 0));
    // Лист не вернулся после неудачи: дальше не идём, чтобы не сделать дело дважды.
    let mut w = world();
    w.can_reset = false;
    let got = Router::default().run(&mut w, "paint", "shape", true);
    assert_eq!((got.by, got.tried), (None, 1));
}
