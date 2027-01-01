//! `alfred --sheet-probe ПРОГРАММА`: читается ли лист этой программы. Без учёбы: свой лист, пробные
//! слова, прочитать обратно, затем испытание обоих судей ([`examine`]): готовые итоги, половина
//! испорчена. Экран и тишина по тем же правилам, что у урока.

use std::process::ExitCode;
use std::time::Duration;

use alfred_desktop::{Desktop, UiHands};
use alfred_domain::AppId;
use alfred_lessons::lesson::PROBE_TEXT;

use super::live::exam::examine;
use super::live::{allowed, print, referee};
use crate::lessons::own_sheet::{self, OwnSheet};

/// Сколько ждём, пока набранное появится в поле.
const TYPED_WAIT: Duration = Duration::from_millis(500);

fn probe(app: &str, main_day: Option<&str>) -> Result<(), &'static str> {
    let app = AppId::new(app.trim()).ok_or("имя программы: строчные латинские буквы, цифры, -")?;
    if !alfred_app_maps::teachable(&app) {
        return Err("в этой программе личные данные: не трогаю");
    }
    if crate::lessons::working::forbidden() {
        return Err("хозяин сказал больше не учиться");
    }
    let desktop = crate::setup::apps::draw_desktop();
    // Без списка программ окно не найти.
    let _apps = crate::setup::apps::start(&desktop);
    if !crate::setup::apps::wait_for(&app) {
        return Err("такой программы в «Пуске» нет");
    }
    let main = allowed(main_day)?;
    let _watch = alfred_windows::watch_owner();
    let own = OwnSheet::open(
        &desktop,
        &app,
        &crate::lessons::working::stopped,
        main.as_ref(),
        &print,
    )?;
    print("лист открыт, доказан и пуст");
    // По этому виду Альфред потом узнаёт пустой лист, чтобы повторить выученное без мозга.
    let role = desktop.focused_element().ok().flatten().map(|f| f.role);
    print(&format!("вид листа: {role:?}"));
    if alfred_windows::owner_came() || !own.in_front(&desktop) || own_sheet::asks(&desktop) {
        return Err("свой лист не впереди: не печатаю");
    }
    own.will_type(PROBE_TEXT);
    let typed = desktop.type_text(PROBE_TEXT).is_ok();
    std::thread::sleep(TYPED_WAIT);
    let read = own.in_front(&desktop).then(|| desktop.focused_value());
    let seen = match &read {
        None => "лист уже не впереди".to_owned(),
        Some(Ok(Some(text))) => format!("прочитано знаков {}", text.chars().count()),
        Some(Ok(None)) => "у поля нет читаемого текста".to_owned(),
        Some(Err(_)) => "чтение отказало".to_owned(),
    };
    let sent = if typed {
        "набрано"
    } else {
        "не набралось"
    };
    print(&format!("{sent}, {seen}"));
    let same = matches!(read, Some(Ok(Some(text))) if text.trim() == PROBE_TEXT);
    let tried = if typed && same {
        examine(&own, &desktop, Some(&referee::ask)).map(drop)
    } else {
        Ok(())
    };
    own.close(&desktop);
    let left = desktop.find_app(&app).map_or(0, |w| w.len());
    print(&format!("лист закрыт, окон программы осталось {left}"));
    if typed && same {
        print("набранное прочитано обратно слово в слово");
        tried
    } else {
        Err("набранное не прочитать: заданий этой программе не давать")
    }
}

/// `alfred --sheet-probe ПРОГРАММА [--main-screen ДЕНЬ]`.
pub(crate) fn run(app: &str, main_day: Option<&str>) -> ExitCode {
    match probe(app, main_day) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            print(&format!("sheet-probe: {why}"));
            ExitCode::FAILURE
        }
    }
}
