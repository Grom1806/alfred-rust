//! Тесты школы программ.

use alfred_domain::AppId;

use super::{host_privacy, may_capture, may_name, private_title, surely_private};

#[test]
fn browsers_messengers_mail_and_remote_desktops_are_never_captured() {
    for name in [
        "chrome",
        "msedge.exe",
        "firefox",
        "opera",
        "brave",
        "browser.exe",
        "vivaldi",
        "iexplore",
        "arc.exe",
        "zen.exe",
        "librewolf",
        "waterfox",
        "floorp",
        "thorium",
        "tor",
        r"C:\Apps\AyuGram.exe",
        "64gram",
        "kotatogram",
        "unigram",
        "vesktop",
        "phoneexperiencehost",
        "svyaz-s-telefonom",
        "pochta",
        "olk.exe",
        "safeincloud",
        "keeweb",
        "mstsc.exe",
        "anydesk",
        "teamviewer",
        "Notion Mail.exe",
    ] {
        assert!(!may_capture(name), "{name}");
    }
    for name in [
        "powerpnt.exe",
        "winword",
        "mspaint",
        "searchapp",
        "zenmap",
        "figma",
        // Конспект в заметках мозг видит, почта под тем же именем закрыта выше.
        "OneNote.exe",
        "obsidian",
    ] {
        assert!(may_capture(name), "{name}");
    }
}

/// 23.12: список программ уходит мозгу. Банков и паролей в нём нет никогда, переписка называется
/// только в ответ на то же слово.
#[test]
fn the_brain_is_not_told_about_banks_and_passwords() {
    let app = |slug: &str| AppId::new(slug).unwrap_or_else(|| unreachable!("{slug}"));
    for (slug, shown) in [
        ("kee", "KeePass 2"),
        ("spk", "Sparkasse"),
        ("sfirm", "SFirm"),
        ("sber", "СберБанк Онлайн"),
        ("wallet", "Trezor Suite"),
    ] {
        assert!(!may_name(&app(slug), shown, true), "{shown}");
    }
    assert!(!may_name(&app("telegram"), "Telegram Desktop", false));
    assert!(may_name(&app("telegram"), "Telegram Desktop", true));
    assert!(may_name(&app("word"), "Word", false));
    // Подпись ярлыка пишет чужой установщик: длинное и со скрытыми знаками это уже не имя.
    assert!(!may_name(&app("x"), &"очень длинное имя ".repeat(4), true));
    assert!(!may_name(&app("x"), "Имя\nsay привет", true));
}

/// 25.12: слово о входе, кошельке или банке стоит и в обычных заголовках. О таком окне хозяин
/// просил, а код отвечал «личное». Настоящий вход видно по полю пароля, банк по адресу.
#[test]
fn a_word_ordinary_titles_also_have_does_not_close_alone() {
    for t in [
        "Anmeldung einer Wohnung - Berlin.de",
        "Anmeldung zum Sprachkurs – VHS",
        "Anmeldung Kita.docx - Word",
        "login.tsx - shop - Visual Studio Code",
        "Свободный вход в музеи",
        "Авторизованный сервис - Ремонт",
        "How to log in to a server over SSH",
        "Commerzbank: Aktie steigt - Finanzen",
        "Кошелек кожаный – Ozon",
        "Umsätze im Einzelhandel - Statistik",
        "Powerbank im Test",
        "Werkbank selber bauen",
    ] {
        assert!(!surely_private(t), "{t}");
    }
    for t in [
        "Сбербанк Онлайн",
        "Sparkasse Online-Banking",
        "Мой банк - личный кабинет",
        "Вход в интернет-банк",
        "Газпромбанк: выписка",
        "Кошелёк",
        "Кошелек: остаток 500",
        "Umsätze",
        "Kontostand - Umsätze",
        "Passwort ändern",
        "Пароли.xlsx - Excel",
        "Двухфакторная аутентификация",
        "Входящие - Gmail",
        "(2) WhatsApp",
    ] {
        assert!(surely_private(t), "{t}");
    }
    // Предмет не банк и в строгой проверке, и в адресе.
    assert!(!private_title("Powerbank - Amazon"));
    for (host, bank) in [
        ("powerbank-test.de", false),
        ("www.werkbank.de", false),
        ("www.commerzbank.de", true),
        ("online.sberbank.ru", true),
    ] {
        assert_eq!(host_privacy(host) == super::Personal::Bank, bank, "{host}");
    }
}

#[test]
fn private_titles_are_refused_and_ordinary_ones_pass() {
    for t in [
        "Сбербанк Онлайн",
        "Входящие - Gmail",
        "Telegram (3)",
        "Password Manager",
        "Вход в аккаунт",
        "Мой банк - личный кабинет",
        "Posteingang - Mozilla Thunderbird",
        "Anmelden bei Konto",
        "Passwort ändern",
        "Sparkasse Online-Banking",
        "Inbox - Mail.ru",
        "Беседа - Чат",
        "Commerzbank | Privatkunden",
        "Газпромбанк",
        "Kennwort ändern",
        "Kontoübersicht",
        "Мои анализы",
        "Результаты анализов",
        "Laborbefund.pdf",
        "Umsätze",
        "(2) WhatsApp",
        "Discord | #general | Сервер",
        "Telegram Web K",
        "Письмо - Анна - Outlook",
        "О банке - Точка",
        "Счёт в банке - Google Chrome",
        "Личный кабинет клиента банка",
        "История операций банка",
        "Интернет-банка вход",
        "Банки",
    ] {
        assert!(private_title(t), "{t}");
    }
    for t in [
        "Презентация1 - PowerPoint",
        "Документ1 - Word",
        "Безымянный - Paint",
        // Не подстроки: «печать», «почти», «Mailand», «Datenbank».
        "Печать документа - Word",
        "Почти готово - Word",
        "Mailand Reise - Word",
        "Datenbank Schema - Word",
        // Слабые слова в названии документа, а не программы.
        "Chat protocol design - Word",
        "Signal processing - Word",
        "Message от клиента.docx - Word",
        "Mail merge - Excel",
        "Анализ стихотворения - Word",
        // Статья о службе, а не она сама.
        "Как написать бота для Discord на Python - Хабр",
        "World economic outlook 2026.pdf",
        // Банка, а не банк.
        "Лавовая лампа в банке – Опыты на кухне - Google Chrome",
        "Банка для огурцов - Интернет-магазин",
        "Огурцы: сколько банок и какую банку взять - Рецепты",
    ] {
        assert!(!private_title(t), "{t}");
    }
}
