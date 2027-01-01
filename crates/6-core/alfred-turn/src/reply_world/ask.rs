//! Вопросы о согласии перед действиями в мир.

use alfred_domain::{
    ActionKind, EachWork, PackSource, Package, Reversibility, SettingCmd, SystemOp, TimersOp,
    WebAppOp,
};

/// Вопрос о согласии для действия «в мир». `None` — действие не из них.
///
/// Спрашивает защита: на Careful всё, что меняет данные, на Normal необратимое («забудь»),
/// на любом уровне трата денег на странице.
pub(crate) fn ask(kind: &ActionKind) -> Option<String> {
    Some(match kind {
        ActionKind::ClickText { text } => {
            let money = if kind.reversibility() == Reversibility::SpendsMoney {
                " Это трата денег."
            } else {
                ""
            };
            format!(
                "Нажать «{}» на странице?{money} Скажите «да».",
                text.as_str()
            )
        }
        ActionKind::WebApp { op } => match &**op {
            WebAppOp::Learn { practice: true } => {
                "Потренироваться на учебной площадке? Скажите «да».".to_owned()
            }
            WebAppOp::Learn { .. } => "Изучить сайт? Скажите «да».".to_owned(),
            WebAppOp::Walk(_) => "Открыть сайт? Скажите «да».".to_owned(),
            WebAppOp::Lookup(_) => "Поискать ответ в интернете? Скажите «да».".to_owned(),
            WebAppOp::Table(_) => "Работать с таблицей? Скажите «да».".to_owned(),
            WebAppOp::Form { save: true, .. } => {
                "Заполнить форму на сайте и сохранить? Скажите «да».".to_owned()
            }
            WebAppOp::Attach { .. } => "Приложить файл к форме? Скажите «да».".to_owned(),
            WebAppOp::Form { .. } => "Заполнить форму на сайте? Скажите «да».".to_owned(),
        },
        ActionKind::RunFile { path } => format!(
            "Запустить программу {}? Делайте это, только если сами её скачали и верите сайту. Скажите «да».",
            super::files::file_of(path.as_str())
        ),
        ActionKind::InstallPackage { pack, .. } | ActionKind::RemovePackage { pack } => about(pack),
        ActionKind::RestoreFile { .. } => "Вернуть файл из Корзины? Скажите «да».".to_owned(),
        ActionKind::SortFiles { .. } => "Разложить файлы по папкам? Скажите «да».".to_owned(),
        ActionKind::EachFile { rule } => match rule.work {
            EachWork::Recycle(Some(set)) => return Some(super::each::to_bin(set)),
            EachWork::Move(_) => "Разложить файлы папки? Скажите «да».",
            EachWork::Copy(_) => "Скопировать файлы папки? Скажите «да».",
            EachWork::Rename(_) => "Переименовать файлы папки? Скажите «да».",
            EachWork::Table { .. } => "Собрать таблицу из документов папки? Скажите «да».",
            EachWork::Recycle(None) => "Посчитать, что убрать в Корзину? Скажите «да».",
        }
        .to_owned(),
        ActionKind::Pdf { .. } => "Собрать новый PDF? Исходные файлы не меняются. Скажите «да».".to_owned(),
        ActionKind::Remember { .. } => "Запомнить это? Скажите «да».".to_owned(),
        ActionKind::Forget { .. } => "Забыть это? Скажите «да».".to_owned(),
        // Спрашивается, только когда в адрес или запрос могло попасть увиденное.
        ActionKind::OpenSite { site } => format!(
            "Открыть сайт {}? В адрес вписано то, чего вы не говорили: сайт это увидит. Скажите «да».",
            alfred_intent::bare_host(site.as_str())
        ),
        ActionKind::WebSearch { query, .. } => format!(
            "Искать «{}»? Это слова с экрана, поиск их увидит. Скажите «да».",
            query.as_str()
        ),
        // Остальное защита не спрашивает: открыть, найти, прочитать.
        ActionKind::OpenResult { .. }
        | ActionKind::ReadPage
        | ActionKind::WebBack
        | ActionKind::WebScroll { .. }
        | ActionKind::UseBrowser { .. }
        | ActionKind::FindOnPage { .. }
        | ActionKind::FindFile { .. }
        | ActionKind::OpenFile { .. }
        | ActionKind::FindPackage { .. }
        | ActionKind::FindInstalled { .. }
        | ActionKind::AskFolder { .. }
        | ActionKind::Recall { .. } => String::new(),
        ActionKind::Wait { op } => crate::reply_wait::ask(op),
        ActionKind::Timers { op } => match op {
            TimersOp::CancelTimers => "Отменить все таймеры? Скажите «да».".to_owned(),
            TimersOp::CancelAll => "Отменить все напоминания и таймеры? Скажите «да».".to_owned(),
            _ => "Отменить ближайший таймер? Скажите «да».".to_owned(),
        },
        ActionKind::SetSetting(SettingCmd::Wifi(false)) => {
            "Выключить Wi-Fi? Если компьютер в интернете по Wi-Fi, он перестанет отвечать, пока Wi-Fi не включат на нём самом. Скажите «да»."
                .to_owned()
        }
        ActionKind::System { op } => match op {
            SystemOp::EmptyRecycleBin => "Очистить Корзину насовсем? Скажите «да».".to_owned(),
            SystemOp::Shutdown => "Выключить компьютер? Скажите «да».".to_owned(),
            SystemOp::Restart => "Перезагрузить компьютер? Скажите «да».".to_owned(),
            SystemOp::SignOut => "Выйти из учётной записи? Скажите «да».".to_owned(),
            _ => String::new(),
        },
        _ => return None,
    })
}

/// Вопрос о найденной программе: поставить из каталога или удалить стоящую.
pub(super) fn about(pack: &Package) -> String {
    let from = match pack.source {
        PackSource::Winget => "каталог winget",
        PackSource::Store => "Магазин Microsoft",
        PackSource::Listed | PackSource::Packaged => return remove(pack),
    };
    format!(
        "Установить {}? Издатель: {}. Источник: {from}, пакет {}. С лицензией программы соглашусь за вас. Скажите «да».",
        pack.name.as_str(),
        pack.publisher.as_str(),
        pack.id.as_str()
    )
}

/// Вопрос об удалении: что, чьё и чего потом не вернуть.
fn remove(pack: &Package) -> String {
    let by = match pack.publisher.as_str() {
        "" => "неизвестен",
        name => name,
    };
    let data = if pack.source == PackSource::Packaged {
        " Вместе с ней сотрётся всё, что она хранит на этом компьютере."
    } else {
        " Её настройки и сохранения могут стереться."
    };
    let missed = pack.missed_by().map(|m| format!(" {m}"));
    let missed = missed.unwrap_or_default();
    format!(
        "Удалить программу {}? Издатель: {by}. Вернуть её можно только новой установкой.{data}{missed} Скажите «да».",
        pack.name.as_str()
    )
}
