//! Обратимое дело словами для вопроса: «Поставить громкость 28», «Закрыть последнюю вкладку». Мозг мог
//! взять его из прочитанного, поэтому хозяин слышит и то, что именно в нём назвал мозг.

use alfred_domain::{
    ActionKind, FrontOp, PdfOp, SettingCmd, SoundOut, SystemOp, TabPlace, TabSide, WebTabOp,
};
use alfred_intent::AppCatalog;

use super::display_name;
use crate::reply_wait::said_day;
use crate::reply_world::{file_of, page_name, span};

/// `None`: о таком деле спрашивают другими словами или не спрашивают вовсе.
pub(super) fn deed(kind: &ActionKind, names: &AppCatalog) -> Option<String> {
    Some(match kind {
        ActionKind::SetSetting(cmd) => return setting(cmd),
        ActionKind::FrontWindow { op } => window(*op).to_owned(),
        ActionKind::WebTab { op } => return tab(op),
        ActionKind::System { op } => return system(*op),
        ActionKind::Remind { after_secs, text } => {
            let after = span(*after_secs);
            format!("Напомнить через {after}: {}", quoted(text.as_str()))
        }
        ActionKind::RemindAt {
            minute, day, text, ..
        } => format!(
            "Напомнить{} в {}:{:02}: {}",
            said_day(*day),
            minute / 60,
            minute % 60,
            quoted(text.as_str())
        ),
        ActionKind::Timer { secs } => format!("Поставить таймер на {}", span(*secs)),
        ActionKind::WriteFile { file } if file.on_top() => {
            let name = quoted(file_of(file.name.as_str()));
            format!("Дописать в начало файла {name}")
        }
        ActionKind::WriteFile { file } if file.appends() => {
            format!("Дописать в файл {}", quoted(file_of(file.name.as_str())))
        }
        ActionKind::WriteFile { file } => {
            format!("Записать новый файл {}", quoted(file.name.as_str()))
        }
        ActionKind::CreateFolder { name, .. } => {
            format!("Создать папку {}", quoted(name.as_str()))
        }
        ActionKind::CopyFile { query, dest } => {
            let (file, to) = (file_of(query.as_str()), dest.as_str());
            format!("Скопировать файл {} в {}", quoted(file), quoted(to))
        }
        ActionKind::MoveFile { query, dest } => {
            let (file, to) = (file_of(query.as_str()), dest.as_str());
            format!("Перенести файл {} в {}", quoted(file), quoted(to))
        }
        ActionKind::RenameFile { query, new_name } => {
            let (file, to) = (file_of(query.as_str()), new_name.as_str());
            format!("Переименовать файл {} в {}", quoted(file), quoted(to))
        }
        ActionKind::TypeText { text } => format!("Напечатать {}", quoted(text.as_str())),
        ActionKind::EditText { edit } if edit.adds() => {
            format!("Дописать в открытый текст {}", quoted(edit.with.as_str()))
        }
        ActionKind::EditText { edit } => {
            let what = if edit.line {
                "строку, где "
            } else {
                ""
            };
            let find = quoted(edit.find.as_str());
            match edit.with.as_str() {
                "" => format!("Убрать из открытого текста {what}{find}"),
                with => format!(
                    "Заменить в открытом тексте {what}{find} на {}",
                    quoted(with)
                ),
            }
        }
        ActionKind::Draw { app, topic, .. } => {
            let topic = quoted(topic.as_str());
            match app {
                Some(app) => format!("Сделать в программе {}: {topic}", display_name(app, names)),
                None => format!("Нарисовать {topic}"),
            }
        }
        ActionKind::DeleteFile { query } => {
            format!("Удалить в Корзину {}", quoted(file_of(query.as_str())))
        }
        ActionKind::OpenFile { query, .. } => {
            format!("Открыть {}", quoted(file_of(query.as_str())))
        }
        ActionKind::Pdf { op } => match &**op {
            PdfOp::Read { file } if PdfOp::here(file) => "Прочитать открытый файл".to_owned(),
            PdfOp::Read { file } => {
                format!("Прочитать файл {}", quoted(file_of(file.as_str())))
            }
            _ => return None,
        },
        ActionKind::FindPackage { name } => {
            format!(
                "Поискать программу {}, чтобы поставить",
                quoted(name.as_str())
            )
        }
        ActionKind::FindInstalled { name } => {
            format!(
                "Поискать программу {}, чтобы удалить",
                quoted(name.as_str())
            )
        }
        _ => return None,
    })
}

/// Слова, которые назвал мозг. Длинное звучит началом.
pub(crate) fn quoted(text: &str) -> String {
    const CHARS: usize = 80;
    let mut said: String = text.chars().take(CHARS).collect();
    if said.len() < text.len() {
        said.push('…');
    }
    format!("«{said}»")
}

fn setting(cmd: &SettingCmd) -> Option<String> {
    let said = match cmd {
        SettingCmd::Volume(n) => return Some(format!("Поставить громкость {n}")),
        SettingCmd::Brightness(n) => return Some(format!("Поставить яркость {n}")),
        SettingCmd::TextScale(n) => return Some(format!("Поставить размер текста {n}")),
        SettingCmd::CursorSize(n) => return Some(format!("Поставить размер курсора {n}")),
        SettingCmd::MouseSpeed(n) => return Some(format!("Поставить скорость мыши {n}")),
        SettingCmd::VolumeStep(d) if *d > 0 => "Сделать громче",
        SettingCmd::VolumeStep(_) => "Сделать тише",
        SettingCmd::Mute(true) => "Выключить звук",
        SettingCmd::Mute(false) => "Включить звук",
        SettingCmd::BrightnessStep(d) if *d > 0 => "Сделать экран ярче",
        SettingCmd::BrightnessStep(_) => "Сделать экран темнее",
        SettingCmd::DarkMode(true) => "Включить тёмную тему",
        SettingCmd::DarkMode(false) => "Включить светлую тему",
        SettingCmd::TextStep(d) if *d > 0 => "Сделать текст крупнее",
        SettingCmd::TextStep(_) => "Сделать текст мельче",
        SettingCmd::CursorStep(d) if *d > 0 => "Сделать курсор больше",
        SettingCmd::CursorStep(_) => "Сделать курсор меньше",
        SettingCmd::MouseStep(d) if *d > 0 => "Сделать мышь быстрее",
        SettingCmd::MouseStep(_) => "Сделать мышь медленнее",
        SettingCmd::Playing(true) => "Продолжить то, что играло",
        SettingCmd::Playing(false) => "Поставить на паузу",
        SettingCmd::Track(true) => "Включить следующее",
        SettingCmd::Track(false) => "Включить предыдущее",
        SettingCmd::Seek(_) => "Перемотать то, что играет",
        SettingCmd::Output(SoundOut::Headphones) => "Переключить звук на наушники",
        SettingCmd::Output(SoundOut::Speakers) => "Переключить звук на колонки",
        SettingCmd::Mic(true) => "Включить микрофон",
        SettingCmd::Mic(false) => "Выключить микрофон",
        SettingCmd::Wifi(true) => "Включить Wi-Fi",
        SettingCmd::Bluetooth(true) => "Включить Bluetooth",
        SettingCmd::Bluetooth(false) => "Выключить Bluetooth",
        // О Wi-Fi хозяина ещё и предупреждают.
        SettingCmd::Wifi(false) | SettingCmd::Wallpaper(_) => return None,
    };
    Some(said.to_owned())
}

const fn window(op: FrontOp) -> &'static str {
    match op {
        FrontOp::Minimize => "Свернуть окно",
        FrontOp::Maximize => "Развернуть окно",
        FrontOp::Restore => "Вернуть окну обычный размер",
        FrontOp::Close => "Закрыть окно",
        FrontOp::Left => "Поставить окно слева",
        FrontOp::Right => "Поставить окно справа",
        FrontOp::OtherScreen => "Перенести окно на другой экран",
        FrontOp::MainScreen => "Перенести окно на основной экран",
        FrontOp::SecondScreen => "Перенести окно на второй экран",
        FrontOp::Smaller => "Сделать окно меньше",
        FrontOp::Larger => "Сделать окно больше",
        FrontOp::Beside => "Поставить рядом два последних окна",
    }
}

fn tab(op: &WebTabOp) -> Option<String> {
    let said = match op {
        WebTabOp::Switch(to) => return Some(format!("Переключиться на {}", which(to.as_str()))),
        // Имена одного сайта идут через запятую: «ютуб,youtube».
        WebTabOp::CloseSite(site) => {
            let site = site.as_str().split(',').next().unwrap_or_default();
            return Some(format!("Закрыть {}", which(site)));
        }
        WebTabOp::CloseAll(names) => {
            let name = names.as_str().split(',').next().unwrap_or_default();
            return Some(format!("Закрыть все вкладки {}", quoted(name)));
        }
        WebTabOp::Close => "Закрыть эту вкладку",
        WebTabOp::CloseMany(TabSide::Others) => "Закрыть все вкладки, кроме этой",
        WebTabOp::CloseMany(TabSide::Left) => "Закрыть вкладки левее этой",
        WebTabOp::CloseMany(TabSide::Right) => "Закрыть вкладки правее этой",
        WebTabOp::Reopen => "Вернуть закрытую вкладку",
        WebTabOp::Swap => "Закрыть эту вкладку и вернуть прошлую",
        WebTabOp::New => "Открыть новую вкладку",
        WebTabOp::List => "Назвать открытые вкладки",
        WebTabOp::OpenIn { .. } => return None,
    };
    Some(said.to_owned())
}

/// Вкладка по месту или по своим словам.
fn which(tab: &str) -> String {
    match TabPlace::of(tab) {
        Some(TabPlace::At(n)) => format!("вкладку {n}"),
        Some(TabPlace::Last) => "последнюю вкладку".to_owned(),
        Some(TabPlace::Next) => "следующую вкладку".to_owned(),
        Some(TabPlace::Previous) => "предыдущую вкладку".to_owned(),
        None => format!("вкладку {}", quoted(tab)),
    }
}

fn system(op: SystemOp) -> Option<String> {
    let said = match op {
        SystemOp::Settings(page) => return Some(format!("Открыть настройки {}", page_name(page))),
        SystemOp::Drive(letter) => return Some(format!("Открыть диск {letter}")),
        SystemOp::TaskManager => "Открыть диспетчер задач",
        SystemOp::ShowDesktop => "Свернуть все окна",
        SystemOp::OnlyFront => "Свернуть все окна, кроме этого",
        SystemOp::RestoreWindows => "Вернуть свёрнутые окна",
        SystemOp::Screenshot => "Сделать снимок экрана",
        SystemOp::Lock => "Заблокировать компьютер",
        SystemOp::Sleep => "Перевести компьютер в спящий режим",
        _ => return None,
    };
    Some(said.to_owned())
}
