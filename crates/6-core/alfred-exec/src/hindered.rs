//! Отказ, который кончает дело, и отказ, после которого мозг ищет другой путь.
//!
//! «Элемент не переключается», «окно сменилось», «такого листа нет» говорят об этой минуте и об этом
//! пути: мозг читает причину, смотрит на новый экран и делает иначе. Каждый его следующий шаг судит
//! та же защита, поэтому незнакомый отказ возвращается ему. Дело кончают только слова из списка
//! ниже: защита, пароль, рука хозяина и то, что может решить он один.

use crate::hands::{GAME, SENT_BEFORE};

/// Так начинается отказ рук: `DesktopError::Refused`.
const BY_SYSTEM: &str = "система отказала: ";

/// Дальше только хозяин.
const BANS: &[&str] = &[
    alfred_domain::RISKY_FOUND,
    alfred_desktop::ELEVATED,
    GAME,
    // Повтор отправил бы то же второй раз.
    SENT_BEFORE,
    "«Печать» уже нажата, вторую копию не печатаю",
    "отправил, но ответа сайта не вижу: проверьте, прежде чем повторять",
    "заполнил, но сайт не подтвердил сохранение",
    // Кому уйдёт, неясно: чат сменил хозяин или его не видно.
    "не смог узнать, чей чат открыт, поэтому не отправил. Нажмите сами",
    "пока стояла красная строка, окно сменилось, поэтому не сделал",
    "пока стояла красная строка, в окне открылось другое, поэтому не сделал",
    // Рука хозяина.
    "вы печатаете, дальше не продолжаю",
    "не вижу, печатаете ли вы, поэтому не печатаю",
    alfred_desktop::MOUSE_TAKEN,
    "хозяин вернулся, ничего не нажимаю",
    "страница спрашивает, уйти ли с неё, ответьте ей сами",
    "остановлено",
    "остановился, форму не трогал",
    "остановился, не сохранял, но часть полей уже заполнена",
    "печать в поле оборвалась, проверить его должен хозяин",
    // Делает только он.
    "кнопку «Печать» нажмите сами",
    "нужен вход: войдите на сайт сами",
    "ролик открыл, но сайт просит войти: войдите сами",
    "банк, пароли и переписка: туда файл прикладывает только хозяин",
    "это частное окно, файл туда прикладывает только хозяин",
    "у страницы нет https: файл на ней виден посторонним",
    "идёт проверка, во время неё не помогаю",
    "судя по имени, там пароли, такой файл не прикладываю",
    "эта кнопка отправляет, её нажимает хозяин",
    "файл выбрал, но на странице его не вижу: посмотрите сами",
    "программу запускает только хозяин",
    "программы ставит только хозяин",
    crate::OWNER_REMOVES,
    "кнопка опасная: скажите «нажми» и её название",
    "опасная команда без подтверждения",
    // Закрытое.
    "окно самого Альфреда",
    "окно личное или его заголовок не читается",
    "страница личная, вслух её не читаю",
    "судя по имени, там пароли, а их я не читаю",
    "он скачан оттуда, что по вашим настройкам защиты мне читать нельзя",
    "личный сайт (банк, почта, переписка) не изучаю",
    "секретное не запоминаю",
    "файл своей защиты я не правлю",
    "в консоль не печатаю",
    "адрес отклонён защитой",
    "сайт не разрешён для чтения",
    "издатель неизвестен",
    "не помещается в Корзину или её на этом диске нет, а насовсем я не удаляю",
    "похоже на папку проекта, без файлов на местах он сломается",
    "книга под защитой",
    // Самих папок хозяина и дисков не трогаем ни отсюда, ни через Проводник.
    "это корень диска",
    "саму папку трогать нельзя",
    // Уже удалено насовсем: об этом хозяин слышит сразу, а второго удаления не нужно.
    "Windows удалила его мимо Корзины, вернуть не смогу",
    // Закрыв браузер иначе, мозг стёр бы набранное.
    crate::tab_many::TYPED,
    "страница не дала закрыть вкладку",
    // Окно администратора: помощник сказал последнее слово.
    alfred_desktop::ADMIN_GUARD,
    alfred_desktop::ADMIN_WORKING,
    alfred_desktop::ADMIN_SILENT,
];

/// Так кончаются отказы, где программа уже спросила хозяина.
const BAN_TAIL: &str = "Ответьте ей сами";

/// Так начинаются отказы удалить: другим путём удаляли бы то же самое.
const BAN_HEADS: &[&str] = &["не удаляю", "это системный путь", "это программа"];

/// Можно ли после такого отказа искать другой путь.
#[must_use]
pub fn another_way(detail: &str) -> bool {
    let heads = [BY_SYSTEM, alfred_desktop::PART_DONE];
    let why = heads.iter().find_map(|h| detail.strip_prefix(h));
    let why = why.unwrap_or(detail);
    !BANS.contains(&why)
        && !alfred_domain::KEPT.contains(&why)
        && !BAN_HEADS.iter().any(|head| why.starts_with(head))
        && !why.trim_end_matches('.').ends_with(BAN_TAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_desktop::DesktopError;

    /// Весь код рук одним текстом.
    fn code(dir: &std::path::Path, into: &mut String) {
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = file.path();
            if path.is_dir() {
                code(&path, into);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("hindered.rs")
            {
                into.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }

    /// Слова отказа меняются в одном месте, а список живёт в другом: запрет, который разошёлся со
    /// списком, стал бы советом поискать другой путь.
    #[test]
    fn every_listed_ban_still_exists_in_the_code() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut all = String::new();
        for part in [
            "0-base",
            "5-hands",
            "6-core/alfred-exec",
            "8-app/alfred-cli/src",
        ] {
            code(&crates.join(part), &mut all);
        }
        for ban in BANS {
            assert!(all.contains(&format!("\"{ban}\"")), "{ban}");
        }
        for head in BAN_HEADS {
            assert!(all.contains(&format!("\"{head}")), "{head}");
        }
    }

    #[test]
    fn a_hindrance_is_not_a_ban() {
        for e in [
            DesktopError::WindowGone,
            DesktopError::ElementGone,
            DesktopError::UiUnsupported,
            DesktopError::UiBusy,
            DesktopError::Refused(alfred_desktop::SWITCHED_OFF),
            DesktopError::Refused("окно не впереди"),
            DesktopError::Refused("незнакомый отказ"),
            DesktopError::Refused("окно закрыто другим или не впереди"),
        ] {
            assert!(another_way(&e.to_string()), "{e}");
        }
        for ban in [
            DesktopError::Refused(alfred_desktop::ELEVATED).to_string(),
            DesktopError::Refused(alfred_desktop::MOUSE_TAKEN).to_string(),
            DesktopError::Broken(alfred_desktop::MOUSE_TAKEN).to_string(),
            DesktopError::Refused("окно самого Альфреда").to_string(),
            alfred_domain::RISKY_FOUND.to_owned(),
            GAME.to_owned(),
            SENT_BEFORE.to_owned(),
            "не удаляю шапку таблицы".to_owned(),
            crate::tab_many::ASKS.to_owned(),
        ] {
            assert!(!another_way(&ban), "{ban}");
        }
    }
}
