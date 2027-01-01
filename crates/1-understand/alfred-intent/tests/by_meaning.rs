//! Обычные фразы хозяина по смыслу слов: файлы, будильник, сайты, окна не путаются с файлами.

use alfred_domain::{ActionKind, AppId, Target, WebEngine, WebTabOp};
use alfred_intent::Parser;

fn kind(text: &str) -> Option<ActionKind> {
    Parser::default().parse(text).map(|p| p.kind)
}

#[test]
fn files_by_words_anywhere_in_phrase() {
    for t in [
        "найди мой файл за март",
        "найди последний скачанный файл",
        "покажи мои скачанные файлы",
        "где мой файл с паспортом",
        "найди презентацию которую я делал на прошлой неделе",
    ] {
        assert!(matches!(kind(t), Some(ActionKind::FindFile { .. })), "{t}");
    }
    assert!(matches!(
        kind("открой последний скачанный файл"),
        Some(ActionKind::OpenFile { folder: false, .. })
    ));
    assert!(matches!(
        kind("удали последний скачанный файл"),
        Some(ActionKind::DeleteFile { .. })
    ));
    // Без названия файла «верни удалённый» - откат последнего удаления.
    assert_eq!(kind("верни удалённый файл"), None);
    // Место поиска названо: это сеть, а не файлы.
    assert!(matches!(
        kind("найди мои фото в гугле"),
        Some(ActionKind::WebSearch {
            engine: WebEngine::Google,
            ..
        })
    ));
}

#[test]
fn window_is_never_a_file() {
    for t in ["перенеси окно на второй экран", "удали окно"] {
        assert!(
            !matches!(
                kind(t),
                Some(ActionKind::MoveFile { .. } | ActionKind::DeleteFile { .. })
            ),
            "{t}"
        );
    }
}

#[test]
fn alarm_and_stopwatch() {
    assert!(matches!(
        kind("поставь будильник на семь утра"),
        Some(ActionKind::RemindAt { minute: 420, .. })
    ));
    assert!(matches!(
        kind("будильник на семь тридцать"),
        Some(ActionKind::RemindAt { minute: 450, .. })
    ));
    assert_eq!(
        kind("засеки пять минут"),
        Some(ActionKind::Timer { secs: 300 })
    );
    assert!(matches!(
        kind("разбуди меня через час"),
        Some(ActionKind::Remind {
            after_secs: 3600,
            ..
        })
    ));
}

#[test]
fn sites_and_google_verb() {
    for t in [
        "загугли курс доллара",
        "зайди на сайт сбербанка",
        "открой вацап веб",
        "открой карты",
        "открой вайлдберриз",
    ] {
        assert!(
            matches!(
                kind(t),
                Some(ActionKind::OpenSite { .. } | ActionKind::WebSearch { .. })
            ),
            "{t}"
        );
    }
}

#[test]
fn unrelated_word_is_not_a_program() {
    // «Погода» не должна слышаться как «блокнот» (разная длина звуковых ключей).
    assert!(!matches!(
        kind("открой погоду"),
        Some(ActionKind::OpenApp { .. })
    ));
    // «Файл» - не начало названия сайта.
    assert!(matches!(
        kind("открой файл отчёт"),
        Some(ActionKind::OpenFile { folder: false, .. })
    ));
}

#[test]
fn front_window_only_when_it_is_the_front_one() {
    use alfred_domain::FrontOp;
    let op = |t: &str| match kind(t) {
        Some(ActionKind::FrontWindow { op }) => Some(op),
        _ => None,
    };
    assert_eq!(op("закрой это окно"), Some(FrontOp::Close));
    assert_eq!(op("сверни окно"), Some(FrontOp::Minimize));
    assert_eq!(
        op("перенеси окно на другой экран"),
        Some(FrontOp::OtherScreen)
    );
    // Экран назван прямо: окно, которое уже там, никуда не едет.
    assert_eq!(
        op("перенеси окно на второй экран"),
        Some(FrontOp::SecondScreen)
    );
    assert_eq!(
        op("перенеси окно на основной экран"),
        Some(FrontOp::MainScreen)
    );
    // Другое, второе, все: это не окно впереди; закрытие «это» без слова об окне тоже.
    for t in [
        "закрой другое окно",
        "закрой второе окно",
        "сверни второе окно",
        "закрой окна",
        "закрой это",
        "верни это",
    ] {
        assert_eq!(op(t), None, "{t}");
    }
}

#[test]
fn other_window_to_other_screen_is_not_the_front_one() {
    assert!(!matches!(
        kind("перенеси второе окно на другой экран"),
        Some(ActionKind::FrontWindow { .. })
    ));
}

#[test]
fn timers_cancel_and_ask_by_meaning() {
    use alfred_domain::TimersOp::{CancelAll, CancelNext, CancelTimers, List, Remaining, Watch};
    let op = |t: &str| match kind(t) {
        Some(ActionKind::Timers { op }) => Some(op),
        _ => None,
    };
    assert_eq!(op("отмени таймер"), Some(CancelNext));
    assert_eq!(op("останови таймер"), Some(CancelNext));
    assert_eq!(op("отмени все напоминания"), Some(CancelAll));
    // Напоминание о таблетках не таймер.
    assert_eq!(op("сними все таймеры"), Some(CancelTimers));
    let off = |t: &str| match kind(t) {
        Some(ActionKind::Wait { op }) => match *op {
            alfred_domain::WaitOp::Cancel(alfred_domain::WaitPick::Reminder(about)) => {
                Some(about.as_str().to_owned())
            }
            _ => None,
        },
        _ => None,
    };
    for (said, about) in [
        ("удали напоминание", Some("")),
        ("отмени напоминание про таблетки", Some("таблетки")),
        ("хватит напоминать мне о враче", Some("враче")),
        ("больше не напоминай про таблетки", Some("таблетки")),
        ("отмени будильник на 9 утра", Some("на 9 утра")),
        ("отмени напоминание про врача и открой блокнот", None),
        ("отмени про цветы", Some("цветы")),
        ("отмени про цветы и открой блокнот", None),
        ("отмени таймер", None),
    ] {
        assert_eq!(off(said).as_deref(), about, "{said}");
    }
    assert_eq!(op("сколько осталось на таймере"), Some(Remaining));
    assert_eq!(op("сколько осталось"), Some(Remaining));
    assert_eq!(
        op("останови секундомер"),
        Some(Watch(alfred_domain::WatchOp::Stop))
    );
    assert_eq!(op("сколько у меня напоминаний"), Some(List));
    // Напоминания он ставил словами, ими их и называют.
    let agenda = Some(ActionKind::Wait {
        op: Box::new(alfred_domain::WaitOp::Agenda),
    });
    assert_eq!(kind("какие у меня напоминания"), agenda);
    assert_eq!(op("покажи таймеры"), Some(List));
    // Чужое слово: другая просьба.
    for t in [
        "отмени подписку",
        "сколько осталось места на диске",
        "покажи файлы",
        "выключи звук",
        "останови музыку",
    ] {
        assert_eq!(op(t), None, "{t}");
    }
    assert!(!ActionKind::Timers { op: Remaining }.changes_data());
}

#[test]
fn system_places_and_power_by_meaning() {
    use alfred_domain::SettingsPage::{Bluetooth, Display, NightLight, Wifi};
    use alfred_domain::SystemOp::{
        EmptyRecycleBin, Load, Lock, RecycleBin, Restart, Settings, Shutdown, SignOut, Sleep,
        TaskManager,
    };
    let op = |t: &str| match kind(t) {
        Some(ActionKind::System { op }) => Some(op),
        _ => None,
    };
    assert_eq!(op("открой корзину"), Some(RecycleBin));
    assert_eq!(op("очисти корзину"), Some(EmptyRecycleBin));
    assert_eq!(op("открой диспетчер задач"), Some(TaskManager));
    assert_eq!(op("заблокируй компьютер"), Some(Lock));
    assert_eq!(op("выключи компьютер"), Some(Shutdown));
    for (say, on) in [
        ("запускайся вместе с Windows", true),
        ("Альфред, включайся при запуске компьютера", true),
        ("добавь себя в автозагрузку", true),
        ("не запускайся вместе с виндой", false),
        ("выключи автозапуск", false),
        ("больше не запускайся с компьютером", false),
    ] {
        assert_eq!(
            op(say),
            Some(alfred_domain::SystemOp::Autostart(on)),
            "{say}"
        );
    }
    assert_eq!(op("убери хром из автозагрузки"), None);
    assert_eq!(op("перезагрузи компьютер"), Some(Restart));
    assert_eq!(op("выйди из системы"), Some(SignOut));
    assert_eq!(op("переведи компьютер в спящий режим"), Some(Sleep));
    assert_eq!(op("открой настройки блютуз"), Some(Settings(Bluetooth)));
    assert_eq!(op("открой настройки вайфай"), Some(Settings(Wifi)));
    assert_eq!(op("включи ночной свет"), Some(Settings(NightLight)));
    assert_eq!(op("открой настройки яркости"), Some(Settings(Display)));
    assert_eq!(
        op("какие программы сейчас больше всего грузят компьютер"),
        Some(Load)
    );
    assert_eq!(op("что жрёт память"), Some(Load));
    assert_eq!(op("что занимает место на компьютере"), None);
    assert_eq!(op("закрой то, что грузит компьютер"), None);
    // Не система: звук, карта, сайт, файл.
    for t in [
        "выключи звук",
        "заблокируй карту",
        "открой сайт банка",
        "удали файл из корзины",
        "выключи",
    ] {
        assert_eq!(op(t), None, "{t}");
    }
    // Выключение, перезагрузка, выход и очистка Корзины спрашивают «да».
    for o in [Shutdown, Restart, SignOut, EmptyRecycleBin] {
        let k = ActionKind::System { op: o };
        assert_eq!(
            k.reversibility(),
            alfred_domain::Reversibility::Irreversible
        );
    }
    assert_eq!(
        ActionKind::System { op: Lock }.reversibility(),
        alfred_domain::Reversibility::Reversible
    );
}

#[test]
fn all_windows_and_a_screenshot_by_meaning() {
    use alfred_domain::SystemOp::{OnlyFront, RestoreWindows, Screenshot, ShowDesktop};
    let op = |t: &str| match kind(t) {
        Some(ActionKind::System { op }) => Some(op),
        _ => None,
    };
    for (t, want) in [
        ("сверни всё", Some(ShowDesktop)),
        ("сверни все окна", Some(ShowDesktop)),
        ("покажи рабочий стол", Some(ShowDesktop)),
        ("верни все окна обратно", Some(RestoreWindows)),
        ("сделай скриншот экрана", Some(Screenshot)),
        ("сделай снимок экрана", Some(Screenshot)),
        ("верни всё", None),
        ("верни всё как было", None),
        ("убери всё", None),
        ("сверни всё, кроме хрома", Some(ShowDesktop)),
        ("сверни всё кроме этого окна", Some(OnlyFront)),
        ("сверни остальные окна", Some(OnlyFront)),
        ("сверни всё кроме отчёта", None),
        ("закрой всё кроме хрома", None),
        ("открой последний скриншот", None),
        ("сохрани всё", None),
    ] {
        assert_eq!(op(t), want, "{t}");
    }
}

#[test]
fn negation_never_powers_off() {
    for t in [
        "не выключай компьютер",
        "не заблокируй компьютер",
        "не очищай корзину",
    ] {
        // «Не выключай» снимает назначенное выключение, это безопасная сторона.
        assert!(
            matches!(
                kind(t),
                None | Some(ActionKind::System {
                    op: alfred_domain::SystemOp::AbortShutdown
                })
            ),
            "{t}"
        );
    }
}

#[test]
fn power_words_need_a_computer_and_abort_is_understood() {
    use alfred_domain::SystemOp;
    let op = |t: &str| match kind(t) {
        Some(ActionKind::System { op }) => Some(op),
        _ => None,
    };
    for t in [
        "выключи все уведомления",
        "выключи всё",
        "выключи все",
        "выключи уведомления windows",
        "отключи обновления виндовс",
        "перезагрузи обновления windows",
    ] {
        let power = matches!(op(t), Some(SystemOp::Shutdown | SystemOp::Restart));
        assert!(!power, "{t}");
    }
    assert_eq!(op("выключи windows"), Some(SystemOp::Shutdown));
    assert_eq!(op("отмени выключение"), Some(SystemOp::AbortShutdown));
    assert_eq!(op("отмени перезагрузку"), Some(SystemOp::AbortShutdown));
}

/// Управление тем, что уже играет, и куда идёт звук; похожие просьбы о другом решает мозг.
#[test]
fn the_owner_s_player_and_headphones() {
    use alfred_domain::{Seek, SettingCmd as S, SoundOut};
    let by = |secs| S::Seek(Seek::By(secs));
    let to = |secs| S::Seek(Seek::To(secs));
    let set = |t: &str| match kind(t) {
        Some(ActionKind::SetSetting(cmd)) => Some(cmd),
        _ => None,
    };
    for (said, want) in [
        ("Альфред, поставь на паузу", S::Playing(false)),
        ("поставь видео на паузу", S::Playing(false)),
        ("останови видео", S::Playing(false)),
        ("сними с паузы", S::Playing(true)),
        ("продолжи видео", S::Playing(true)),
        ("следующее видео", S::Track(true)),
        ("включи предыдущий ролик", S::Track(false)),
        ("переключи на наушники", S::Output(SoundOut::Headphones)),
        ("переключи звук на колонки", S::Output(SoundOut::Speakers)),
        ("звук в наушники", S::Output(SoundOut::Headphones)),
        ("громче", S::VolumeStep(10)),
        ("убавь немного", S::VolumeStep(-10)),
        ("звук на минимум", S::Volume(5)),
        ("выключи звук микрофона", S::Mic(false)),
        ("перемотай на середину", S::Seek(Seek::Share(50))),
        ("перемотай на минуту вперёд", by(60)),
        ("отмотай на десять секунд назад", by(-10)),
        ("назад на десять секунд", by(-10)),
        ("отмотай немного", by(-10)),
        ("перемотай на 5 минут", by(300)),
        ("перемотай на 5 минуту", to(300)),
        ("перемотай на двадцать пятую минуту", to(1500)),
        ("включи видео сначала", to(0)),
    ] {
        assert_eq!(set(said), Some(want), "{said}");
    }
    for other in [
        "прибавь два к пяти",
        "добавь",
        "микрофон",
        "дальше",
        "продолжай",
        "включи видео про котов",
        "следующий слайд",
        "останови запись",
        "подключи наушники",
        "сделай паузу в презентации",
        "найди наушники",
        "перемотай через минуту",
        "перемотай рекламу",
        "десять минут назад",
        "прокрути в начало",
    ] {
        assert_eq!(set(other), None, "{other}");
    }
}

/// Просьбы, которые раньше исполнялись не так или зря уходили мозгу.
#[test]
fn everyday_words_are_taken_as_said() {
    use alfred_domain::{SettingsPage, SystemOp, WebScroll};
    let app = |name: &str| AppId::new(name).unwrap_or_else(|| unreachable!());
    let folder = |name: &str| ActionKind::OpenFile {
        query: Target::new(name),
        folder: true,
    };
    for (said, want) in [
        // Своя программа ближе её сайта в любой форме глагола.
        (
            "открывай телеграм",
            ActionKind::OpenApp {
                app: app("telegram"),
            },
        ),
        (
            "включай телеграм",
            ActionKind::OpenApp {
                app: app("telegram"),
            },
        ),
        ("открой мои документы", folder("документы")),
        ("покажи загрузки", folder("загрузки")),
        (
            "открой диск дэ",
            ActionKind::System {
                op: SystemOp::Drive('D'),
            },
        ),
        (
            "открой настройки виндовс",
            ActionKind::System {
                op: SystemOp::Settings(SettingsPage::Home),
            },
        ),
        (
            "в самый верх",
            ActionKind::WebScroll {
                dir: WebScroll::Top,
            },
        ),
        ("листай вверх", ActionKind::WebScroll { dir: WebScroll::Up }),
        (
            "закрой программу",
            ActionKind::FrontWindow {
                op: alfred_domain::FrontOp::Close,
            },
        ),
    ] {
        assert_eq!(kind(said), Some(want), "{said}");
    }
    let site = |t: &str| match kind(t) {
        Some(ActionKind::OpenSite { site }) => site.as_str().to_owned(),
        other => panic!("{t}: {other:?}"),
    };
    assert_eq!(site("включи ютуб"), "https://www.youtube.com/");
    // Слух разбил одно имя на части.
    assert_eq!(site("открой чат джи пи ти"), "https://chatgpt.com/");
    // Что такое «это» и «его», видит мозг: имени файла и слов для памяти здесь нет.
    for said in [
        "удали эту папку",
        "открой этот файл",
        "переименуй его в отчёт",
        "запомни его",
        "напомни об этом через час",
    ] {
        assert_eq!(kind(said), None, "{said}");
    }
}

#[test]
fn real_switches_wifi_bluetooth_brightness() {
    use alfred_domain::SettingCmd as S;
    let set = |t: &str| match kind(t) {
        Some(ActionKind::SetSetting(c)) => Some(c),
        _ => None,
    };
    assert_eq!(set("включи вайфай"), Some(S::Wifi(true)));
    assert_eq!(set("выключи вай фай"), Some(S::Wifi(false)));
    assert_eq!(set("выключи блютуз"), Some(S::Bluetooth(false)));
    assert_eq!(set("сделай ярче"), Some(S::BrightnessStep(10)));
    assert_eq!(set("сделай яркость поменьше"), Some(S::BrightnessStep(-10)));
    assert_eq!(set("яркость на семьдесят"), Some(S::Brightness(70)));
    assert_eq!(set("убавь яркость экрана"), Some(S::BrightnessStep(-10)));
    assert_eq!(
        set("прибавь яркость на двадцать"),
        Some(S::BrightnessStep(20))
    );
    assert_eq!(set("уменьши яркость до 40"), Some(S::Brightness(40)));
    // Без названия это громкость.
    assert_eq!(set("убавь на двадцать"), Some(S::VolumeStep(-20)));
    for t in [
        "не выключай вайфай",
        "выключи звук",
        "открой настройки блютуз",
    ] {
        assert!(!matches!(set(t), Some(S::Wifi(_) | S::Bluetooth(_))), "{t}");
    }
}

#[test]
fn compose_requests_go_to_the_brain_but_dictation_stays() {
    for t in [
        "напиши стих о море",
        "напиши про кота",
        "напиши письмо",
        "напиши красиво поздравление",
        "напиши как дела у проекта",
    ] {
        assert!(!matches!(kind(t), Some(ActionKind::TypeText { .. })), "{t}");
    }
    assert!(matches!(
        kind("напечатай привет мир"),
        Some(ActionKind::TypeText { .. })
    ));
}

#[test]
fn brightness_numbers_are_summed_and_bounded() {
    use alfred_domain::SettingCmd as S;
    let set = |t: &str| match kind(t) {
        Some(ActionKind::SetSetting(c)) => Some(c),
        _ => None,
    };
    assert_eq!(set("яркость на семьдесят пять"), Some(S::Brightness(75)));
    assert_eq!(set("яркость на двадцать пять"), Some(S::Brightness(25)));
    assert_eq!(set("яркость на сто"), Some(S::Brightness(100)));
    assert_eq!(set("яркость на сто пятьдесят"), None);
    assert_eq!(set("яркость на 150"), None);
    // Оба модуля сразу: решает мозг.
    assert_eq!(set("выключи вайфай и блютуз"), None);
    assert!(!matches!(
        kind("выключи вайфай и блютуз"),
        Some(ActionKind::System { .. })
    ));
}

#[test]
fn drawing_is_decided_by_meaning_not_by_one_noun_list() {
    let draws = |t: &str| matches!(kind(t), Some(ActionKind::Draw { .. }));
    // Любой падеж и число: основа слова, а не точная форма из списка.
    assert!(draws("сделай мне иконки для сайта"));
    assert!(draws("сделай обложкой альбома"));
    // Зависит от того, что уже на экране, или это не картина: решает мозг.
    assert!(!draws("нарисуй стрелку на скриншоте"));
    assert!(!draws("нарисуй рамку вокруг этой кнопки"));
    assert!(!draws("нарисуй таблицу"));
    // Слово обращения не попадает в тему рисунка.
    match kind("нарисуй мне ёжика") {
        Some(ActionKind::Draw { topic, .. }) => assert_eq!(topic.as_str(), "ёжика"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn drawing_stems_do_not_catch_other_words() {
    for t in [
        "сделай картинг на выходные",
        "сделай так чтобы он не плакать",
    ] {
        assert!(!matches!(kind(t), Some(ActionKind::Draw { .. })), "{t}");
    }
}

#[test]
fn live_speech_means_the_same_as_the_plain_command() {
    for (said, plain) in [
        ("калькулятор запусти", "запусти калькулятор"),
        ("ну запусти это самое калькулятор", "запусти калькулятор"),
        ("ты можешь свернуть калькулятор", "сверни калькулятор"),
        ("громкость сорок, ой, двадцать", "громкость двадцать"),
        ("запусти блокнот, нет, калькулятор", "запусти калькулятор"),
        ("открой в браузере ютуб", "открой ютуб"),
    ] {
        assert!(kind(plain).is_some(), "{plain}");
        assert_eq!(kind(said), kind(plain), "{said}");
    }
    // Две просьбы: первая без хвоста второй.
    let mut p = Parser::default();
    let two = p.parse("открой ютуб и сделай погромче");
    assert!(two.is_some_and(
        |p| matches!(p.kind, ActionKind::OpenSite { .. }) && p.tail == Some("сделай погромче")
    ));
    // Запрет, отзыв и вопрос командой не становятся.
    for t in [
        "не запускай калькулятор",
        "запусти калькулятор, нет, не надо",
        "как запустить калькулятор",
    ] {
        assert_eq!(kind(t), None, "{t}");
    }
}

#[test]
fn a_question_about_ability_does_only_harmless_things() {
    assert!(kind("можешь открыть калькулятор").is_some());
    for t in [
        "можно удалить файл отчёт",
        "ты можешь удалить файл отчёт",
        "можешь закрыть калькулятор",
        "можно выключить компьютер",
        "удалить файл отчёт нельзя",
    ] {
        assert_eq!(kind(t), None, "{t}");
    }
    assert!(matches!(
        kind("напомни в 5 что нет 2 билетов"),
        Some(ActionKind::RemindAt { minute, text, .. })
            if minute % 720 == 300 && text.as_str().contains("билетов")
    ));
}

/// Просьбы, сказанные подряд: слух ставит между ними запятую или ничего.
#[test]
fn requests_in_a_row_are_cut_without_a_connective() {
    // Слова хозяина в отладочной печати скрыты, поэтому имя берётся отдельно.
    let cut = |t: &str| {
        let mut parser = Parser::default();
        let p = parser.parse(t)?;
        let first = match &p.kind {
            ActionKind::CreateFolder { name, .. } => name.as_str().to_owned(),
            ActionKind::OpenFile { query, .. } | ActionKind::FindFile { query } => {
                query.as_str().to_owned()
            }
            ActionKind::TypeText { text } => text.as_str().to_owned(),
            other => format!("{other:?}"),
        };
        Some((first, p.tail.map(str::to_owned)))
    };
    for (said, first, tail) in [
        ("открой блокнот, напиши привет", "notepad", "напиши привет"),
        ("открой ютуб найди котов", "OpenSite", "найди котов"),
        ("закрой хром, открой телеграм", "chrome", "открой телеграм"),
        ("создай папку проект, открой её", "проект", "открой её"),
        ("выдели всё и скопируй", "select_all", "скопируй"),
        ("громче, открой хром", "VolumeStep", "открой хром"),
        ("открой файл «отчёт», открой хром", "отчёт", "открой хром"),
        // Вопрос о самом файле: имя кончилось перед ним.
        ("где файл смета и что в нём", "смета", "что в нём"),
        (
            "открой файл смета и кратко перескажи",
            "смета",
            "кратко перескажи",
        ),
    ] {
        let (kind, rest) = cut(said).unwrap_or_default();
        assert!(kind.contains(first), "{said}: {kind}");
        assert_eq!(rest.as_deref(), Some(tail), "{said}");
    }
    // Одна просьба: диктовка, имя файла, благодарность в конце.
    for (said, whole) in [
        ("напиши «привет, открой хром»", "привет, открой хром"),
        ("напиши: привет, открой хром", "привет, открой хром"),
        ("открой файл сделай сам", "сделай сам"),
        ("открой файл «отчёт, открой потом»", "отчёт, открой потом"),
        (
            "найди файл кто виноват и что делать",
            "кто виноват и что делать",
        ),
        ("найди файл «смета и что в нём»", "смета и что в нём"),
        ("открой телеграм, спасибо", "telegram"),
    ] {
        let (kind, rest) = cut(said).unwrap_or_default();
        assert!(kind.contains(whole), "{said}: {kind}");
        assert_eq!(rest, None, "{said}");
    }
    // Порядок, условие и слова не из названия понимает мозг.
    for said in [
        "закрой ворд, сохрани",
        "закрой хром, но не сейчас",
        "если придёт письмо, открой телеграм",
        "создай папку проект, а в ней ещё одну",
        "удали файл отчёт, он не нужен",
    ] {
        assert_eq!(cut(said), None, "{said}");
    }
}

/// Имя программы, угаданное в первой просьбе, остаётся догадкой, что бы ни шло дальше.
#[test]
fn a_guessed_name_stays_a_guess_before_another_request() {
    let mut p = Parser::default();
    let guess = |p: &mut Parser, t: &str| {
        let kind = p.parse(t).map(|p| p.kind);
        kind.is_some_and(|k| p.guessed(&k))
    };
    for name in ["блокнот", "блакнот", "калькулятар"] {
        let alone = guess(&mut p, &format!("открой {name}"));
        for rest in ["и закрой хром", "открой хром", ", закрой телеграм"]
        {
            assert_eq!(
                guess(&mut p, &format!("открой {name} {rest}")),
                alone,
                "{name} {rest}"
            );
        }
    }
}

/// Программы в ряд: каждая называется точно, глагол у них один, место окна остаётся продолжением.
#[test]
fn several_programs_and_their_places_in_one_phrase() {
    let mut p = Parser::default();
    let app = |n: &str| AppId::new(n).unwrap_or_else(|| unreachable!());
    let open = |n: &str| ActionKind::OpenApp { app: app(n) };
    let close = |n: &str| ActionKind::CloseApp { app: app(n) };
    for (said, want, tail) in [
        (
            "открой телеграм, калькулятор и хром",
            open("telegram"),
            "калькулятор и хром",
        ),
        (
            "закрой блокнот и калькулятор",
            close("notepad"),
            "калькулятор",
        ),
        (
            "перенеси хром на второй экран",
            open("chrome"),
            "на второй экран",
        ),
        (
            "поставь телеграм слева, а хром справа",
            open("telegram"),
            "слева, а хром справа",
        ),
        (
            "телеграм слева хром справа",
            open("telegram"),
            "слева хром справа",
        ),
        (
            "открой хром в режиме инкогнито",
            open("chrome"),
            "в режиме инкогнито",
        ),
        ("открой новое окно хрома", open("chrome"), "новое окно"),
        (
            "сверни всё, кроме хрома и телеграма",
            ActionKind::System {
                op: alfred_domain::SystemOp::ShowDesktop,
            },
            "хрома и телеграма",
        ),
    ] {
        let got = p.parse(said).unwrap_or_else(|| panic!("{said}"));
        assert_eq!((got.kind, got.tail), (want, Some(tail)), "{said}");
    }
    let next = |p: &mut Parser, before: &ActionKind, rest: &str| {
        p.same_for(before, rest)
            .map(|n| (n.kind, n.tail.map(str::to_owned)))
    };
    assert_eq!(
        next(&mut p, &close("notepad"), "калькулятор и хром"),
        Some((close("calculator"), Some("хром".to_owned())))
    );
    // Открыть можно и сайт, закрыть его как программу нельзя.
    for (said, first) in [
        ("открой хром и ютуб", "chrome"),
        ("открой блокнот и ютуб", "notepad"),
    ] {
        let found = p.parse(said).map(|n| (n.kind, n.tail));
        assert_eq!(found, Some((open(first), Some("ютуб"))), "{said}");
    }
    let tube = ActionKind::OpenSite {
        site: Target::new("https://www.youtube.com/"),
    };
    assert_eq!(
        next(&mut p, &open("chrome"), "ютуб и телеграм"),
        Some((tube.clone(), Some("телеграм".to_owned())))
    );
    assert_eq!(
        next(&mut p, &tube, "телеграм"),
        Some((open("telegram"), None))
    );
    assert_eq!(next(&mut p, &close("notepad"), "ютуб"), None);
    // Незнакомое слово в ряду: это другая просьба.
    assert_eq!(next(&mut p, &open("telegram"), "войну и мир"), None);
    assert_eq!(p.parse("закрой блокнот и отчёт").map(|n| n.kind), None);
    let place = alfred_intent::window_place(&open("telegram"), "слева, а хром справа");
    assert_eq!(place.and_then(|n| n.tail), Some("а хром справа"));
    // Окно инкогнито это не вкладка с таким названием, а «закрой» о другом.
    for (said, command) in [
        ("в режиме инкогнито", Some("incognito")),
        ("открой вкладку инкогнито", Some("incognito")),
        ("открой новое окно", Some("new_window")),
        ("закрой окно инкогнито", None),
    ] {
        let found = p.parse(said).and_then(|n| match n.kind {
            ActionKind::AppCommand { cmd } => Some(cmd.command),
            _ => None,
        });
        assert_eq!(found.as_deref(), command, "{said}");
    }
}

#[test]
fn a_site_opens_in_its_own_window() {
    let mut p = Parser::default();
    for (said, site, private) in [
        (
            "открой ютуб в новом окне",
            "https://www.youtube.com/",
            false,
        ),
        ("открой в новом окне сайт хабр", "https://habr.com/", false),
        (
            "открой ютуб в режиме инкогнито",
            "https://www.youtube.com/",
            true,
        ),
        (
            "открой example.com в приватном окне",
            "https://example.com",
            true,
        ),
    ] {
        let op = WebTabOp::OpenIn {
            site: Target::new(site),
            private,
        };
        let found = p.parse(said).map(|n| (n.kind, n.tail));
        assert_eq!(found, Some((ActionKind::WebTab { op }, None)), "{said}");
    }
    for other in [
        "закрой ютуб в новом окне",
        "открой ютуб рецепты в новом окне",
    ] {
        let found = p.parse(other).map(|n| n.kind);
        let window = matches!(
            found,
            Some(ActionKind::WebTab {
                op: WebTabOp::OpenIn { .. }
            })
        );
        assert!(!window, "{other}: {found:?}");
    }
    assert_eq!(
        p.parse("открой почту").map(|n| n.kind),
        Some(ActionKind::OpenSite {
            site: Target::new("https://mail.google.com/")
        })
    );
}

/// Клавиша, названная вслух, это клавиша, а не кнопка с таким именем.
#[test]
fn a_key_said_aloud_is_a_key() {
    for (said, key) in [
        ("нажми пробел", "space"),
        ("нажми клавишу энтер", "enter"),
        ("нажми стрелку вниз", "down"),
        ("нажми эф пять", "f5"),
        ("нажми F11", "f11"),
    ] {
        let want = alfred_domain::PlanKey::new(key).map(|key| ActionKind::Key { key });
        assert_eq!(kind(said), want, "{said}");
    }
    for said in ["нажми файл 5", "нажми сохранить", "нажми пробел в хроме"]
    {
        assert!(
            matches!(kind(said), Some(ActionKind::Press { .. })),
            "{said}"
        );
    }
    for said in [
        "нажми альт таб",
        "вернись к предыдущему окну",
        "переключи окно",
    ] {
        assert!(alfred_intent::asks_previous_window(said), "{said}");
    }
    for said in ["верни окно", "открой другую программу", "переключи вкладку"]
    {
        assert!(!alfred_intent::asks_previous_window(said), "{said}");
    }
}

/// Размер окна и окна рядом; «побольше» о курсоре остаётся настройкой, а о таблице уходит мозгу.
#[test]
fn a_window_gets_a_size_and_a_neighbour() {
    use alfred_domain::FrontOp;
    let front = |t: &str| match kind(t) {
        Some(ActionKind::FrontWindow { op }) => Some(op),
        _ => None,
    };
    for (said, want) in [
        ("поставь окна рядом", FrontOp::Beside),
        ("сделай окно чуть поменьше", FrontOp::Smaller),
        ("сделай окно побольше", FrontOp::Larger),
        ("увеличь окно", FrontOp::Maximize),
    ] {
        assert_eq!(front(said), Some(want), "{said}");
    }
    for other in [
        "сделай курсор побольше",
        "сделай окна поменьше",
        "сделай таблицу побольше",
        "сделай рядом",
        "поменьше",
    ] {
        assert_eq!(front(other), None, "{other}");
    }
}

/// Час без «утра» и «вечера»: будильник и подъём в названный день это утро, остальное ближайшее время.
#[test]
fn a_bare_hour_of_an_alarm_is_in_the_morning() {
    for (said, at, nearest) in [
        ("разбуди меня завтра в шесть", 360, false),
        ("разбуди меня в субботу в 6", 360, false),
        ("поставь будильник на шесть", 360, false),
        ("поставь будильник на субботу на полседьмого", 390, false),
        ("поставь будильник на шесть вечера", 1080, false),
        ("поставь будильник на два", 120, true),
        ("разбуди меня в шесть", 360, true),
        ("напомни в шесть забрать посылку", 360, true),
        ("напомни завтра в шесть забрать посылку", 1080, false),
    ] {
        let Some(ActionKind::RemindAt {
            minute,
            either_half,
            ..
        }) = kind(said)
        else {
            panic!("{said}");
        };
        assert_eq!((minute, either_half), (at, nearest), "{said}");
    }
}
