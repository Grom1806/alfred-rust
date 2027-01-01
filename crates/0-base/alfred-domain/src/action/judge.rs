//! Что известно о действии по нему самому: программа, ранний старт, обратимость, изменения.

use super::{
    ActionKind, FrontOp, PdfOp, Reversibility, classify_name,
    risk::{drawn_risk, guards_of, part_goes, site_risk},
};
use crate::{AppId, Guard, SettingCmd, SystemOp, WebAppOp, WebTabOp};

impl ActionKind {
    /// Программа, над которой действие. У печати и у нажатия «в окне впереди» её нет.
    pub const fn app(&self) -> Option<&AppId> {
        match self {
            Self::OpenApp { app }
            | Self::CloseApp { app }
            | Self::MinimizeApp { app }
            | Self::MaximizeApp { app }
            | Self::FocusApp { app } => Some(app),
            Self::Press { app, .. }
            | Self::MenuSelect { app, .. }
            | Self::Toggle { app, .. }
            | Self::Select { app, .. }
            | Self::Expand { app, .. }
            | Self::SetValue { app, .. }
            | Self::ReadValue { app, .. }
            | Self::Scroll { app, .. }
            | Self::Drag { app, .. } => app.as_ref(),
            _ => None,
        }
    }

    /// Можно ли начинать действие по ещё не законченной фразе (ранний старт).
    ///
    /// Из настроек рано стартует только звук: «громкость 3» из «громкость 30» исправляется
    /// следующей фразой за секунду, а тема, курсор и обои ждут конца фразы.
    ///
    /// Закрытие нельзя: «закрой хром» в середине фразы может оказаться «закрой хромиум»,
    /// а закрытое окно без вопроса программы уже не вернуть. Нажатие, печать и меню тоже ждут
    /// конца фразы: «нажми отправить» из «нажми отправить позже» — другая кнопка.
    pub const fn allows_early_start(&self) -> bool {
        match self {
            Self::SetSetting(cmd) => cmd.is_volume(),
            Self::OpenApp { .. }
            | Self::MinimizeApp { .. }
            | Self::MaximizeApp { .. }
            | Self::FocusApp { .. } => true,
            // Сайт, поиск, файлы, память и дела берут цель из текста хозяина: «найди в гугле кот»
            // из «найди в гугле котов» уже ушло бы в другой поиск. Ждут конца фразы.
            _ => false,
        }
    }

    /// Обратимо ли действие. Решает защита и ранний старт.
    pub fn reversibility(&self) -> Reversibility {
        match self {
            // Забытое не вернуть: спрашивает «да» на Normal и Careful, как отправка. Что сделает
            // чужая программа, не знает никто.
            Self::Forget { .. }
            | Self::RunFile { .. }
            | Self::InstallPackage { .. }
            | Self::RemovePackage { .. } => Reversibility::Irreversible,
            // Закрытие обратимо в смысле защиты: программа сама спрашивает перед потерей данных.
            Self::OpenApp { .. }
            | Self::CloseApp { .. }
            | Self::MinimizeApp { .. }
            | Self::MaximizeApp { .. }
            | Self::FrontWindow { .. }
            | Self::FocusApp { .. }
            | Self::TypeText { .. }
            | Self::EditText { .. }
            // Настройку запоминаем и возвращаем («верни как было»), данных хозяина она не трогает.
            | Self::SetSetting(_)
            | Self::UndoLast
            // Мазок и новая фигура снимаются «отменить» самой программы.
            | Self::Drag { .. }
            // Клавиши правки. Опасный `Enter` исполнитель не нажимает.
            | Self::Key { .. }
            // Запись значения и чтение не нажимают ничего «необратимого»; чтение и прокрутка вовсе безвредны.
            | Self::SetValue { .. }
            | Self::ReadValue { .. }
            | Self::Scroll { .. }
            // Сайты, чтение, файлы (удаление только в Корзину, перенос и копия откатываются),
            // запоминание и дела можно вернуть или они ничего не ломают.
            | Self::OpenSite { .. }
            | Self::WebSearch { .. }
            | Self::OpenResult { .. }
            | Self::ReadPage
            | Self::WebBack
            | Self::WebScroll { .. }
            // Выбор браузера, вкладки и поиск по странице ничего не ломают; закрытая вкладка
            // открывается заново из истории.
            | Self::UseBrowser { .. }
            | Self::WebTab { .. }
            // Черновик на сайте стирается самим сайтом; публикации и оплаты здесь нет.
            | Self::WebApp { .. }
            | Self::FindOnPage { .. }
            | Self::FindFile { .. }
            | Self::FindPackage { .. }
            | Self::FindInstalled { .. }
            | Self::AskFolder { .. }
            | Self::OpenFile { .. }
            | Self::CopyFile { .. }
            | Self::MoveFile { .. }
            | Self::RenameFile { .. }
            | Self::DeleteFile { .. }
            | Self::RestoreFile { .. }
            | Self::CreateFolder { .. }
            | Self::SortFiles { .. }
            | Self::EachFile { .. }
            | Self::WriteFile { .. }
            | Self::Pdf { .. }
            | Self::Remember { .. }
            | Self::Recall { .. }
            | Self::Remind { .. }
            | Self::RemindAt { .. }
            | Self::Timer { .. }
            // Снятые таймеры и напоминания возвращает «верни как было».
            | Self::Timers { .. }
            // Само дело пройдёт защиту в свой срок; снятое ожидание ставится заново.
            | Self::Wait { .. }
            // Рисунок в новом окне Paint или слои в векторной программе: откатывается «отменить».
            | Self::Draw { .. }
            // Точка по снимку: имя элемента известно только при нажатии, там его проверяют
            // `vet` и `found_risk`, а опасное не нажимается вовсе, поэтому здесь обратимое.
            | Self::ClickPoint { .. }
            | Self::ClickNumber { .. }
            // Своё окно с записями: ничего не меняет и закрывается так же легко.
            | Self::OwnPlayer { .. }
            | Self::OwnWindow { .. }
            | Self::LookImage => Reversibility::Reversible,
            // Команда пакета: горячая клавиша или палитра, откатывается «отменить» самой программы.
            // В встроенных пакетах нет отправки, оплаты и запуска экспорта (проверяет тест пакета);
            // у выученных команд риск посчитан по их словам.
            Self::AppCommand { cmd } => cmd.risk,
            // Выключение, перезагрузка, выход и очистка Корзины обрывают работу или стирают: «да».
            Self::System { op } => {
                if op.destructive() {
                    Reversibility::Irreversible
                } else {
                    Reversibility::Reversible
                }
            }
            // Ссылка на странице — та же кнопка: «Оплатить» и «Отправить» оцениваются по имени.
            Self::ClickText { text } => site_risk(text.as_str()),
            // Нажатие и путь по меню оцениваются по имени: «Оплатить», «Удалить» — не обычные кнопки.
            Self::Press { target, .. }
            | Self::Toggle { target, .. }
            | Self::Select { target, .. }
            | Self::Expand { target, .. } => classify_name(target.as_str()),
            // Имени у места нет, и судит его мозг своими словами; подпись рядом сверят руки.
            Self::Mouse { act } if act.act.only_looks() => Reversibility::Reversible,
            Self::Mouse { act } => drawn_risk(act.what.as_str()),
            // Каждый пункт сам по себе: перед нажатием настоящая подпись сверяется так же.
            Self::MenuSelect { path, .. } => path
                .as_str()
                .split(['>', ','])
                .map(classify_name)
                .max()
                .unwrap_or_default(),
        }
    }

    /// Удаляет ли нажатие часть документа («Удалить строку»). В программе её вернёт «отменить», на
    /// сайте уже нет: там это удаление навсегда.
    #[must_use]
    pub fn deletes_part(&self) -> bool {
        match self {
            Self::Press { target, .. }
            | Self::Toggle { target, .. }
            | Self::Select { target, .. }
            | Self::Expand { target, .. } => part_goes(target.as_str()),
            Self::MenuSelect { path, .. } => path.as_str().split(['>', ',']).any(part_goes),
            Self::Mouse { act } => part_goes(act.what.as_str()),
            Self::AppCommand { cmd } => part_goes(&cmd.command.replace('_', " ")),
            _ => false,
        }
    }

    /// К каким пунктам таблицы защиты относится действие. Пусто: таблица о нём ничего не говорит.
    #[must_use]
    pub fn guards(&self) -> Vec<Guard> {
        let named = match self {
            Self::RunFile { .. } | Self::InstallPackage { .. } => return vec![Guard::Run],
            Self::Forget { .. }
            | Self::RemovePackage { .. }
            | Self::System {
                op: SystemOp::EmptyRecycleBin,
            } => return vec![Guard::Delete],
            Self::System { op } if op.destructive() => return vec![Guard::Lose],
            Self::Wait { op } if op.powers_off() => return vec![Guard::Lose],
            _ if self.reversibility() == Reversibility::Reversible => return Vec::new(),
            Self::AppCommand { cmd } => guards_of(&cmd.command.replace('_', " "), false),
            Self::ClickText { text } => guards_of(text.as_str(), true),
            Self::Press { target, .. }
            | Self::Toggle { target, .. }
            | Self::Select { target, .. }
            | Self::Expand { target, .. } => guards_of(target.as_str(), false),
            Self::MenuSelect { path, .. } => guards_of(path.as_str(), false),
            Self::Mouse { act } => guards_of(act.what.as_str(), false),
            _ => Vec::new(),
        };
        // Опасно, а чем именно, по словам не видно: считается всё, что не вернуть.
        let unknown = match self.reversibility() {
            Reversibility::SpendsMoney if !named.contains(&Guard::Pay) => vec![Guard::Pay],
            Reversibility::Irreversible if named.is_empty() => {
                vec![Guard::Delete, Guard::Lose, Guard::Send]
            }
            _ => Vec::new(),
        };
        [named, unknown].concat()
    }

    /// Спрашивает ли «да» на любом уровне защиты, даже на «Свободном»: выключение, перезагрузка
    /// (назначенные на срок тоже, один раз при постановке), выход, очистка Корзины, запуск
    /// скачанной программы.
    #[must_use]
    pub fn always_asks(&self) -> bool {
        match self {
            Self::Wait { op } => op.powers_off(),
            Self::System { op } => op.destructive(),
            Self::RunFile { .. } | Self::InstallPackage { .. } | Self::RemovePackage { .. } => true,
            // Много файлов разом: сперва счёт и имена, потом одно «да».
            Self::EachFile { rule } => rule.binning().is_some(),
            _ => false,
        }
    }

    /// Отрезает ли действие компьютер от телефона хозяина. За самим компьютером Wi-Fi включают
    /// обратно, а издалека уже нет, поэтому оттуда такое спрашивает «да».
    #[must_use]
    pub const fn cuts_off(&self) -> bool {
        matches!(self, Self::SetSetting(SettingCmd::Wifi(false)))
    }

    /// Меняет ли действие данные или настройки хозяина. Открыть окно — не меняет.
    ///
    /// Уровень Careful спрашивает «да» только на то, что меняет.
    pub const fn changes_data(&self) -> bool {
        match self {
            Self::OpenApp { .. }
            | Self::CloseApp { .. }
            | Self::MinimizeApp { .. }
            | Self::MaximizeApp { .. }
            | Self::FrontWindow { .. }
            | Self::FocusApp { .. }
            | Self::SetSetting(_)
            | Self::UndoLast
            | Self::OpenSite { .. }
            | Self::WebSearch { .. }
            | Self::OpenResult { .. }
            | Self::ReadPage
            | Self::WebBack
            | Self::WebScroll { .. }
            | Self::UseBrowser { .. }
            | Self::WebTab { .. }
            | Self::FindOnPage { .. }
            | Self::FindFile { .. }
            | Self::FindPackage { .. }
            | Self::FindInstalled { .. }
            | Self::AskFolder { .. }
            | Self::OpenFile { .. }
            | Self::Recall { .. }
            // Напоминание и таймер только звонят позже, данных хозяина не меняют.
            | Self::Remind { .. }
            | Self::RemindAt { .. }
            | Self::Timer { .. }
            | Self::Wait { .. }
            // Чтение, раскрытие и прокрутка ничего не меняют в данных хозяина.
            | Self::ReadValue { .. }
            | Self::LookImage
            | Self::OwnPlayer { .. }
            | Self::OwnWindow { .. }
            | Self::Expand { .. }
            | Self::Scroll { .. } => false,
            // Прочитать можно, а новый файл это уже правка.
            Self::Pdf { op } => !matches!(**op, PdfOp::Read { .. }),
            Self::WebApp { op } => matches!(
                **op,
                WebAppOp::Form { .. }
                    | WebAppOp::Attach { .. }
                    | WebAppOp::Learn { practice: true }
            ),
            Self::Press { .. }
            | Self::Toggle { .. }
            | Self::Select { .. }
            | Self::SetValue { .. }
            | Self::Drag { .. }
            | Self::Key { .. }
            | Self::TypeText { .. }
            | Self::EditText { .. }
            | Self::MenuSelect { .. }
            | Self::ClickText { .. }
            | Self::ClickPoint { .. }
            | Self::ClickNumber { .. }
            | Self::CopyFile { .. }
            | Self::MoveFile { .. }
            | Self::RenameFile { .. }
            | Self::DeleteFile { .. }
            | Self::RunFile { .. }
            | Self::InstallPackage { .. }
            | Self::RemovePackage { .. }
            | Self::RestoreFile { .. }
            | Self::CreateFolder { .. }
            | Self::SortFiles { .. }
            | Self::WriteFile { .. }
            | Self::Remember { .. }
            | Self::Forget { .. }
            | Self::Draw { .. }
            | Self::AppCommand { .. } => true,
            // Счёт для Корзины ничего не трогает.
            Self::EachFile { rule } => !rule.counts_only(),
            Self::Mouse { act } => !act.act.only_looks(),
            // Остаток и список читают; отмена стирает поставленное.
            Self::Timers { op } => op.cancels(),
            Self::System { op } => op.destructive(),
        }
    }

    /// Только узнаёт и рассказывает: дела, которое можно сделать ещё раз, за ним нет.
    #[must_use]
    pub fn only_tells(&self) -> bool {
        match self {
            Self::Recall { .. }
            | Self::AskFolder { .. }
            | Self::ReadPage
            | Self::ReadValue { .. }
            | Self::LookImage
            | Self::System { op: SystemOp::Load } => true,
            Self::Pdf { op } => matches!(**op, PdfOp::Read { .. }),
            Self::Timers { op } => !op.cancels(),
            _ => false,
        }
    }

    /// Можно ли сделать это, пока хозяин ещё договаривает: открыть, переключить, найти, прочитать,
    /// прокрутить, сделать громче. Лишнее закрывается так же легко. Закрыть, нажать, напечатать,
    /// записать, отправить ждут конца фразы.
    #[must_use]
    pub fn only_shows(&self) -> bool {
        match self {
            Self::OpenApp { .. }
            | Self::FocusApp { .. }
            | Self::MinimizeApp { .. }
            | Self::MaximizeApp { .. }
            | Self::OpenSite { .. }
            | Self::WebSearch { .. }
            | Self::OpenResult { .. }
            | Self::WebScroll { .. }
            | Self::FindOnPage { .. }
            | Self::FindFile { .. }
            | Self::OpenFile { .. }
            | Self::Scroll { .. } => true,
            Self::FrontWindow { op } => !matches!(op, FrontOp::Close),
            Self::SetSetting(cmd) => cmd.is_volume(),
            Self::WebTab { op } => matches!(
                op,
                WebTabOp::Switch(_) | WebTabOp::New | WebTabOp::OpenIn { .. } | WebTabOp::List
            ),
            Self::WebApp { op } => matches!(**op, WebAppOp::Lookup(_) | WebAppOp::Walk(_)),
            other => other.only_tells(),
        }
    }

    /// Показывает ли это сайт в браузере хозяина: окно открывает Windows, его надо дождаться.
    #[must_use]
    pub const fn shows_site(&self) -> bool {
        matches!(
            self,
            Self::OpenSite { .. }
                | Self::WebSearch { .. }
                | Self::OpenResult { .. }
                | Self::WebTab {
                    op: crate::WebTabOp::OpenIn { .. }
                }
        )
    }

    /// Нельзя ли делать это сейчас, если хозяин просил сделать позже. Прочитать, найти, открыть,
    /// запомнить и напомнить можно: ничего не пропадёт.
    pub const fn too_early(&self) -> bool {
        match self {
            Self::CloseApp { .. }
            | Self::FrontWindow { .. }
            | Self::System { .. }
            | Self::SetSetting(_)
            | Self::WebTab {
                op:
                    crate::WebTabOp::Close
                    | crate::WebTabOp::CloseSite(_)
                    | crate::WebTabOp::CloseAll(_)
                    | crate::WebTabOp::CloseMany(_)
                    | crate::WebTabOp::Swap,
            }
            // «Поставь завтра»: искать и спрашивать сейчас рано.
            | Self::FindPackage { .. }
            | Self::FindInstalled { .. }
            | Self::EachFile { .. } => true,
            Self::Remember { .. } | Self::Draw { .. } => false,
            other => other.changes_data(),
        }
    }
}
