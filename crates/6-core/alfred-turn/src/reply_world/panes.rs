//! Ответы об окнах самого Альфреда: плеер, «Мои данные» и те, что он собрал сам.

use alfred_domain::{ActionOutcome, FailReason, Pane, PaneOp, PlayerOp, PlayerTurn, Shelf};
use alfred_exec::{Built, Detail, InWindow, NoSound};

use super::{common, plural};

/// Ответ о своём плеере. Найденное по словам называем: хозяин слышит, то ли нашлось.
pub(super) fn own_player(
    outcome: &ActionOutcome,
    op: &PlayerOp,
    detail: Option<&Detail>,
) -> String {
    if let Some(said) = common(outcome, "послушался ли плеер") {
        return said;
    }
    let shelf = |shelf: Shelf| match shelf {
        Shelf::Nasheeds => "нашиды",
        Shelf::Quran => "Коран",
        Shelf::Lectures => "лекции",
        Shelf::Starred => "избранное",
        Shelf::Mine => "ваши записи",
    };
    match (outcome, op) {
        (ActionOutcome::AlreadyDone { .. }, _) => "Плеер и так закрыт.".to_owned(),
        (ActionOutcome::Failed(FailReason::NotFound), PlayerOp::Find(_)) => {
            "Такой записи в плеере нет.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::NotFound), PlayerOp::Turn(_)) => {
            "Сейчас ничего не играет.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::LaunchFailed { .. }), PlayerOp::Turn(_)) => {
            "Плеер сейчас закрыт.".to_owned()
        }
        (ActionOutcome::Failed(_), PlayerOp::Turn(_)) => "Плеер не послушался.".to_owned(),
        (ActionOutcome::Failed(FailReason::NotFound), _) => {
            "Здесь пока пусто. Перетащите записи в окно плеера.".to_owned()
        }
        (ActionOutcome::Failed(_), PlayerOp::Close) => "Плеер не закрылся.".to_owned(),
        (ActionOutcome::Failed(_), _) if let Some(Detail::NoSound(why)) = detail => match why {
            NoSound::File => "Файл этой записи не открылся.".to_owned(),
            NoSound::Speakers => "Не нашёл ни колонок, ни наушников.".to_owned(),
        },
        (ActionOutcome::Failed(_), _) => "Плеер не открылся.".to_owned(),
        (_, PlayerOp::Turn(turn)) => turned(*turn),
        (_, PlayerOp::Open(_)) => "Открыл плеер.".to_owned(),
        (_, PlayerOp::Close) => "Закрыл плеер.".to_owned(),
        (_, PlayerOp::Play(Some(named))) => format!("Включаю {}.", shelf(*named)),
        (_, PlayerOp::Play(None)) => "Включаю.".to_owned(),
        (_, PlayerOp::Find(_)) => match detail {
            Some(Detail::Played(title)) => format!("Включаю «{title}»."),
            _ => "Включаю.".to_owned(),
        },
    }
}

fn turned(turn: PlayerTurn) -> String {
    match turn {
        PlayerTurn::Star(true) => "Добавил в избранное.".to_owned(),
        PlayerTurn::Star(false) => "Убрал из избранного.".to_owned(),
        PlayerTurn::Speed(100) => "Скорость обычная.".to_owned(),
        PlayerTurn::Speed(percent) => {
            let speed = (f32::from(percent) / 100.0).to_string().replace('.', ",");
            format!("Скорость {speed}.")
        }
        PlayerTurn::Volume(percent) => {
            let parts = plural(percent.into(), "процент", "процента", "процентов");
            format!("Громкость плеера {percent} {parts}.")
        }
        PlayerTurn::Sleep(1) => "Остановлю через минуту.".to_owned(),
        PlayerTurn::Sleep(minutes) => {
            let word = plural(minutes.into(), "минуту", "минуты", "минут");
            format!("Остановлю через {minutes} {word}.")
        }
        PlayerTurn::SleepAtEnd => "Остановлю, когда кончится запись.".to_owned(),
        PlayerTurn::StayAwake => "Больше не остановлю сам.".to_owned(),
    }
}

/// Ответ о своём окне. Имя ему дал хозяин или мозг, и вслух оно годится как есть.
pub(super) fn own_window(outcome: &ActionOutcome, op: &PaneOp, detail: Option<&Detail>) -> String {
    if let Some(said) = common(outcome, "послушалось ли окно") {
        return said;
    }
    let built = match detail {
        Some(Detail::Window(built)) => Some(built),
        _ => None,
    };
    // Имя из ответа окна: «последнее» хозяин так и не назвал.
    let named = |pane: &Pane| match (pane, built) {
        (Pane::Player, _) => "плеер".to_owned(),
        (Pane::Mine, _) => "ваши данные".to_owned(),
        (Pane::Own(name), _) => format!("«{}»", name.as_str()),
        (Pane::Last, Some(built)) if !built.name.is_empty() => format!("«{}»", built.name),
        (Pane::Last, _) => "окно".to_owned(),
    };
    match (outcome, op) {
        // Окно собрано и тогда, когда мозгу ещё есть что в нём поправить.
        (_, PaneOp::Build(_)) => built.map_or_else(|| "Окно не собралось.".to_owned(), assembled),
        (ActionOutcome::Failed(FailReason::NotFound), op) => match op {
            PaneOp::Show(Pane::Last)
            | PaneOp::Close(None | Some(Pane::Last))
            | PaneOp::Dress(Pane::Last, _)
            | PaneOp::Do(Pane::Last, _) => "Сейчас не открыто ни одного моего окна.".to_owned(),
            _ => "Такого окна у меня нет.".to_owned(),
        },
        (ActionOutcome::AlreadyDone { .. }, PaneOp::Close(None)) => {
            "Мои окна и так закрыты.".to_owned()
        }
        (outcome, PaneOp::Do(..)) => match detail {
            Some(Detail::InWindow(found)) => in_window(found),
            _ => match outcome {
                ActionOutcome::AlreadyDone { .. } => "Так и было.".to_owned(),
                ActionOutcome::Failed(_) => "В этом окне так не вышло.".to_owned(),
                _ => "Готово.".to_owned(),
            },
        },
        (ActionOutcome::AlreadyDone { .. }, _) => "Оно и так закрыто.".to_owned(),
        (ActionOutcome::Failed(_), PaneOp::Show(_)) => "Окно не открылось.".to_owned(),
        (ActionOutcome::Failed(_), PaneOp::Close(_)) => "Окно не закрылось.".to_owned(),
        (ActionOutcome::Failed(_), PaneOp::Dress(..)) => "Вид не сменился.".to_owned(),
        (_, PaneOp::Show(pane)) => format!("Открыл {}.", named(pane)),
        (_, PaneOp::Close(None)) => "Закрыл свои окна.".to_owned(),
        (_, PaneOp::Close(Some(pane))) => format!("Закрыл {}.", named(pane)),
        (_, PaneOp::Dress(_, None)) => "Вернул обычный вид.".to_owned(),
        (_, PaneOp::Dress(_, Some(_))) => "Готово.".to_owned(),
    }
}

/// Что вышло в окне по его словам. Вслух из окна только имя: остальное он видит сам, а рядом могут
/// быть люди.
fn in_window(found: &InWindow) -> String {
    // Фраза нажатой кнопки идёт дальше сама, и ответит то дело, о котором она просит.
    if (found.handed || !found.asks.is_empty()) && found.missed.is_empty() {
        return String::new();
    }
    let place = match &found.name {
        Some(name) => format!("окне «{name}»"),
        None => "плеере".to_owned(),
    };
    let is_all = |why: &str| found.missed.iter().all(|one| one.contains(why));
    match (found.missed.is_empty(), found.changed) {
        (true, true) => "Готово.".to_owned(),
        (true, false) => "Так и было.".to_owned(),
        _ if is_all("only one screen") => "Второго экрана сейчас нет.".to_owned(),
        _ if is_all("several parts") => format!("В {place} таких несколько. Назовите, какой."),
        (false, true) => format!("Сделал не всё: остального в {place} нет."),
        (false, false) => format!("В {place} этого нет."),
    }
}

fn assembled(built: &Built) -> String {
    let did = if built.is_new {
        "Собрал"
    } else {
        "Поменял"
    };
    let short = match built.skipped.len() {
        0 => "",
        1 => " Одну часть показать не умею.",
        _ => " Часть из просьбы показать не умею.",
    };
    format!("{did} окно «{}».{short}", built.name)
}

#[cfg(test)]
mod tests {
    use alfred_domain::{AppId, Evidence, Target};

    use super::*;

    #[test]
    fn he_hears_which_window_was_built_and_what_it_lacks() {
        let window = AppId::new("window").unwrap_or_else(|| unreachable!("имя в тесте верное"));
        let evidence = Evidence::absent(window);
        let done = ActionOutcome::Done { evidence };
        let short = ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: "without \"map\"".to_owned(),
        });
        let built = |skipped: &[&str]| {
            Detail::Window(Built {
                name: "Покупки".into(),
                is_new: skipped.is_empty(),
                skipped: skipped.iter().map(|part| Box::from(*part)).collect(),
            })
        };
        let make = PaneOp::Build(Target::new("{}"));
        let last = PaneOp::Show(Pane::Last);
        for (outcome, op, detail, want) in [
            (&done, &make, Some(built(&[])), "Собрал окно «Покупки»."),
            (
                &short,
                &make,
                Some(built(&["map"])),
                "Поменял окно «Покупки». Одну часть показать не умею.",
            ),
            (&short, &make, None, "Окно не собралось."),
            (&done, &last, Some(built(&[])), "Открыл «Покупки»."),
        ] {
            assert_eq!(own_window(outcome, op, detail.as_ref()), want);
        }
        let mine = PaneOp::Close(Some(Pane::Mine));
        assert_eq!(own_window(&done, &mine, None), "Закрыл ваши данные.");
        let press = PaneOp::Do(Pane::Last, Target::new(r#"{"press":"готово"}"#));
        for (name, changed, missed, asks, want) in [
            (Some("Чай"), true, "", "", "Готово."),
            (Some("Чай"), false, "", "", "Так и было."),
            (
                Some("Чай"),
                false,
                "press готово",
                "",
                "В окне «Чай» этого нет.",
            ),
            (None, false, "press готово", "", "В плеере этого нет."),
            (
                Some("Чай"),
                true,
                "press готово",
                "",
                "Сделал не всё: остального в окне «Чай» нет.",
            ),
            (
                Some("Чай"),
                false,
                "move: there is only one screen",
                "",
                "Второго экрана сейчас нет.",
            ),
            // О деле кнопки скажет само дело.
            (Some("Пульт"), true, "", "сделай потише", ""),
        ] {
            let one = |said: &str| {
                let said = (!said.is_empty()).then(|| Box::from(said));
                said.into_iter().collect()
            };
            let found = Detail::InWindow(Box::new(InWindow {
                name: name.map(Box::from),
                changed,
                missed: one(missed),
                handed: !asks.is_empty(),
                asks: Vec::new(),
                now: "".into(),
            }));
            assert_eq!(own_window(&done, &press, Some(&found)), want);
        }
        let gone = ActionOutcome::Failed(FailReason::NotFound);
        let old = PaneOp::Show(Pane::Own(Target::new("Старое")));
        assert_eq!(own_window(&gone, &old, None), "Такого окна у меня нет.");
    }
}
