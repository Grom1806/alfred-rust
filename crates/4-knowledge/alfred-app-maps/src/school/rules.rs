//! Правила школы: какие программы и названия нельзя учить, подсказки мозгу, имена.

use alfred_domain::Guard;

use super::{AppId, UiRole};

/// Подстроки имён программ, чьи подписи — данные хозяина или опасны для клавиш.
pub(super) const PRIVATE_APPS: &[&str] = &[
    "chrome",
    "edge",
    "firefox",
    "brave",
    "opera",
    "vivaldi",
    "yandex",
    "chromium",
    "browser",
    "telegram",
    // Клиенты Telegram и Discord под своими именами.
    "ayugram",
    "64gram",
    "kotatogram",
    "unigram",
    "forkgram",
    "nekogram",
    "instagram",
    "vesktop",
    "webcord",
    "armcord",
    // «Связь с телефоном»: сообщения телефона.
    "yourphone",
    "phonelink",
    "phoneexperience",
    "telefon",
    "pochta",
    // Прочие браузеры: в них почта и банки.
    "librewolf",
    "waterfox",
    "floorp",
    "thorium",
    "iexplore",
    "safari",
    "seamonkey",
    "palemoon",
    "maxthon",
    "supermium",
    "catsxp",
    "mercury",
    "slimjet",
    // Удалённый доступ к чужим экранам.
    "mstsc",
    "msrdc",
    "anydesk",
    "teamviewer",
    "rustdesk",
    "whatsapp",
    "discord",
    "slack",
    "teams",
    "skype",
    "viber",
    "zoom",
    "messenger",
    "outlook",
    "thunderbird",
    "mail",
    "explorer",
    "commander",
    "terminal",
    "cmd",
    "powershell",
    "putty",
    "console",
    // Почта и переписка под своими именами процессов (новый Outlook — `olk`).
    "thebat",
    "emclient",
    "wechat",
    "threema",
    "mattermost",
    "lync",
    // Почта, пароли и сеть одной фирмы.
    "proton",
    "onenote",
    "obsidian",
    "notion",
    // Чаты с ИИ и переписка под своими именами.
    "chatgpt",
    "claude",
    "copilot",
    "perplexity",
    "franz",
    "ferdium",
    "rambox",
    "pidgin",
    "facebook",
    "alfred",
    "unknown",
];

/// То же, но целым словом имени: внутри других слов они значат другое («Programm», «Headphone»,
/// «Photoshop Elements»).
const PRIVATE_APP_WORDS: &[&str] = &["gram", "phone", "signal", "element"];

/// Подстроки имён, за которыми деньги хозяина.
pub(super) const MONEY_APPS: &[&str] = &[
    "bank",
    "банк",
    "сбер",
    "sparkasse",
    "sfirm",
    "starmoney",
    "moneyplex",
    "hibiscus",
    "quicken",
    "paypal",
    "elster",
    "wiso",
    "госуслуг",
    "wallet",
    "кошел",
    "exodus",
    "electrum",
    "coinbase",
    "bitcoin",
    "trezor",
    "ledger live",
];

/// Подстроки имён, за которыми пароли и ключи хозяина.
pub(super) const SECRET_APPS: &[&str] = &[
    "password",
    "парол",
    "safeincloud",
    "keeweb",
    "keepass",
    "bitwarden",
    "1password",
    "lastpass",
    "enpass",
    "nordpass",
    "roboform",
    "dashlane",
    "keeper",
    "authenticator",
    "authy",
    "winauth",
    "kleopatra",
];

/// Короткие имена, которые сверяются только целиком: подстрокой они есть в чужих словах.
pub(super) const PRIVATE_NAMES: &[&str] = &[
    "wt", "arc", "zen", "olk", "vk", "max", "tor", "whale", "cent", "icq",
];

/// Личная программа по имени строчными: любой браузер, по подстроке или по имени целиком.
#[must_use]
pub fn private_app(name: &str) -> bool {
    alfred_domain::is_browser(name)
        || secret_app(name)
        || PRIVATE_NAMES.contains(&name)
        || PRIVATE_APPS.iter().any(|p| name.contains(p))
        || private_app_word(name)
}

/// Стоит ли в имени (строчными) отдельным словом название переписки.
#[must_use]
pub fn private_app_word(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|w| PRIVATE_APP_WORDS.contains(&w))
}

/// Деньги или пароли хозяина за этим именем (строчными).
#[must_use]
pub fn secret_guard(name: &str) -> Option<Guard> {
    let has = |list: &[&str]| list.iter().any(|p| name.contains(p));
    if has(SECRET_APPS) {
        Some(Guard::Secrets)
    } else {
        has(MONEY_APPS).then_some(Guard::Bank)
    }
}

/// За этим именем (строчными) деньги, пароли или ключи хозяина.
#[must_use]
pub fn secret_app(name: &str) -> bool {
    secret_guard(name).is_some()
}

/// Длиннее этого подпись ярлыка уже не имя, а чужой текст.
const MAX_NAME: usize = 60;

/// Можно ли сказать мозгу, что эта программа здесь стоит. Личные (переписка, почта, браузеры)
/// только в ответ на то же слово (`asked`), деньги и пароли никогда.
#[must_use]
pub fn may_name(app: &AppId, shown: &str, asked: bool) -> bool {
    let plain = shown.chars().count() <= MAX_NAME && !shown.chars().any(char::is_control);
    plain
        && [app.as_str(), shown].iter().all(|name| {
            let low = name.to_lowercase();
            !secret_app(&low) && (asked || !private_app(&low))
        })
}

/// Под такими подписями лежат имена файлов, окон и страниц.
pub(super) const PRIVATE_BRANCHES: &[&str] = &[
    "favorite",
    "избранн",
    "window",
    "окно",
    "окна",
    "account",
    "учетн",
    "учётн",
    "профил",
    "profile",
];

/// То же по-немецки, по началу слова.
pub(super) const PRIVATE_STARTS: &[&str] = &[
    "favorit", "fenster", "konto", "konten", "profil", "benutzer",
];

pub(super) const SYSTEM: &str = "Ты дополняешь команды одной программы для голосового помощника. Команды на \
каждый пункт под его названием уже есть. Дан раздел интерфейса: «путь меню [клавиша]». Дай только \
(а) до 12 других коротких русских фраз, которыми человек зовёт важные пункты, и (б) до 6 полезных \
цепочек из нескольких шагов. Отвечай ТОЛЬКО строками JSON, по одному объекту в строке, без \
пояснений: {\"m\":\"Файл > Экспорт\",\"p\":[\"фраза\"]} или {\"id\":\"латиницей_snake\",\"p\":[\"фраза\"],\
\"s\":[\"menu:Файл > Экспорт\",\"key:ctrl+shift+e\",\"wait:200\"]}. Пути бери дословно из списка. \
Клавиши — из списка; клавишу не из списка пиши, только если точно знаешь, что она есть. Ничего не \
выдумывай, не набирай текст, не включай то, что отправляет, платит или публикует.";

/// Просьба только для первого раздела.
pub(super) const ASK_ALIASES: &str =
    "Первой строкой дай {\"a\":[\"как хозяин называет программу\"]}.\n";

/// Глагол названия пункта и повелительная форма.
pub(super) const IMPERATIVES: &[(&str, &str)] = &[
    ("сохранить", "сохрани"),
    ("открыть", "открой"),
    ("создать", "создай"),
    ("копировать", "скопируй"),
    ("вставить", "вставь"),
    ("вырезать", "вырежи"),
    ("выделить", "выдели"),
    ("отменить", "отмени"),
    ("повторить", "повтори"),
    ("найти", "найди"),
    ("заменить", "замени"),
    ("повернуть", "поверни"),
    ("отразить", "отрази"),
    ("показать", "покажи"),
    ("скрыть", "скрой"),
    ("добавить", "добавь"),
    ("изменить", "измени"),
    ("удалить", "удали"),
    ("очистить", "очисти"),
    ("выбрать", "выбери"),
    ("включить", "включи"),
    ("перейти", "перейди"),
    ("увеличить", "увеличь"),
    ("уменьшить", "уменьши"),
    ("обрезать", "обрежь"),
    ("экспортировать", "экспортируй"),
    ("импортировать", "импортируй"),
    ("напечатать", "напечатай"),
];

/// Кнопки заголовка окна: их зовут общими словами, а не командой программы.
pub(super) const CHROME_BUTTONS: &[&str] = &[
    "закрыть",
    "свернуть",
    "развернуть",
    "восстановить",
    "close",
    "minimize",
    "maximize",
    "restore",
    "schließen",
    "minimieren",
    "maximieren",
    "verkleinern",
    "wiederherstellen",
];

/// Годится ли программа для школы.
#[must_use]
pub fn teachable(app: &AppId) -> bool {
    !private_app(app.as_str())
}

/// Можно ли снять окно этой программы для самопроверки (имя программы или путь к exe).
/// Банки, пароли, почта, переписка, браузеры не снимаются никогда. Заметки снимаются: в них пишут
/// уроки и конспекты; учить имена их страниц по-прежнему нельзя ([`teachable`]).
#[must_use]
pub fn may_capture(name: &str) -> bool {
    let low = name.to_lowercase();
    let stem = exe_stem(&low);
    !stem.is_empty() && (NOTES.contains(&stem) || !private_app(stem))
}

/// Папки и консоли. Личными они считаются для школы и для клавиши `Enter`, а посмотреть на них мозгу
/// можно. Сверка целиком: внутри чужого имени те же буквы значат другое (`iexplore` это браузер).
const WORKPLACES: &[&str] = &[
    "explorer",
    "totalcmd",
    "totalcmd64",
    "doublecmd",
    "freecommander",
    "unrealcommander",
    "terminal",
    "windowsterminal",
    "wt",
    "cmd",
    "powershell",
    "powershell_ise",
    "console",
    "openconsole",
    "putty",
];

/// Проводник, файловый менеджер или консоль (имя программы или путь к exe).
#[must_use]
pub fn workplace(name: &str) -> bool {
    WORKPLACES.contains(&exe_stem(&name.to_lowercase()))
}

/// Имя программы без пути и расширения.
pub(super) fn exe_stem(low: &str) -> &str {
    let stem = low.rsplit(['\\', '/']).next().unwrap_or_default();
    stem.strip_suffix(".exe").unwrap_or(stem)
}

/// Заметки: имена страниц личные, а `Enter` в них только новая строка. Сверка целиком: «Notion Mail» сюда не
/// подходит.
pub(super) const NOTES: &[&str] = &["onenote", "onenotem", "onenoteim", "notion", "obsidian"];

/// Отправляет или запускает ли `Enter` в этой программе (имя или путь к exe): переписка, почта,
/// браузер, Проводник, консоль. Без имени считается, что да.
#[must_use]
pub fn enter_sends(name: &str) -> bool {
    !may_capture(name)
}

/// Программы, где `F5` и `Shift+F5` начинают показ слайдов. В редакторах кода та же клавиша
/// запускает программу, в браузере стирает набранное, поэтому других здесь нет.
#[must_use]
pub fn f5_shows_slides(name: &str) -> bool {
    matches!(exe_stem(&name.to_lowercase()), "powerpoint" | "powerpnt")
}

/// Слова целиком, которые делают заголовок личным где бы они ни стояли: банк, пароли, почта,
/// переписка, вход. Сверка по целым словам: «Datenbank», «почти» и «печать» не подходят.
pub(super) const TITLE_WORDS: &[(Guard, &[&str])] = &[
    (
        Guard::Bank,
        &[
            "bank",
            "banking",
            "банк",
            "банка",
            "банки",
            "банку",
            "банком",
            "банке",
            "банковский",
            "банковская",
            "банковское",
            "tinkoff",
            "тинькофф",
            "сбер",
            "paypal",
            "wallet",
            "кошелек",
            "кошелёк",
            "кошельки",
            "iban",
            "kontoübersicht",
            "kontostand",
            "kontoauszug",
            "umsätze",
        ],
    ),
    (
        Guard::Secrets,
        &[
            "password",
            "passwords",
            "passwort",
            "passwörter",
            "пароль",
            "пароли",
            "пароля",
            "паролей",
            "passkey",
            "keepass",
            "bitwarden",
            "1password",
            "lastpass",
            "login",
            "anmelden",
            "anmeldung",
            "авторизация",
            "авторизуйтесь",
            "аутентификация",
            "2fa",
        ],
    ),
    // Почта, а заодно медицина: чужому глазу не место, но по просьбе хозяина читается.
    (
        Guard::Chats,
        &[
            "почта",
            "почты",
            "почту",
            "почте",
            "почтой",
            "inbox",
            "posteingang",
            "входящие",
            "входящих",
            "анализы",
            "анализов",
            "befund",
            "befunde",
            "laborbefund",
            "laborbefunde",
        ],
    ),
];

/// Почта и переписка по имени: личные, когда имя стоит в заголовке само («Входящие - Gmail»,
/// `WhatsApp Web`), а не в названии статьи или документа («Как сделать бота для Discord»).
pub(super) const SERVICES: &[&str] = &[
    "gmail", "outlook", "telegram", "whatsapp", "viber", "discord", "slack", "skype",
];

/// Стоит ли в одном из отрезков заголовка имя службы почти без других слов.
fn names_service(low: &str) -> bool {
    ["–", "—", "|", "•"]
        .iter()
        .fold(low.to_owned(), |s, sep| s.replace(sep, " - "))
        .split(" - ")
        .any(|part| {
            let words = title_tokens(part);
            // «(3)» и «Web K»: счётчик и одиночная буква не слова.
            let long = |w: &&String| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
            words.iter().filter(long).count() <= 2
                && words.iter().any(|w| SERVICES.contains(&w.as_str()))
        })
}

/// Слова с продолжением (начало слова): «Sparkasse», «Sparkassen», «Сбербанк».
pub(super) const TITLE_PREFIXES: &[(Guard, &str)] = &[
    (Guard::Secrets, "passwort"),
    (Guard::Secrets, "kennwort"),
    (Guard::Secrets, "парол"),
    (Guard::Secrets, "авториз"),
    (Guard::Bank, "sparkasse"),
    (Guard::Bank, "сбербанк"),
];

/// Пары соседних слов.
pub(super) const TITLE_PAIRS: &[(&str, &str)] = &[
    ("sign", "in"),
    ("log", "in"),
    ("вход", "в"),
    ("card", "number"),
];

/// Слова, личные только в имени программы или сайта (последний отрезок заголовка), но не в
/// названии документа: «Chat protocol - Word» и «Печать» личными не считаются.
pub(super) const PROGRAM_WORDS: &[&str] = &[
    "chat",
    "chats",
    "чат",
    "чаты",
    "чата",
    "чате",
    "чатом",
    "message",
    "messages",
    "messenger",
    "сообщение",
    "сообщения",
    "сообщений",
    "signal",
    "mail",
    "email",
];

/// Слова заголовка строчными: всё, что не буква и не цифра, разделяет.
pub(super) fn title_tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Личный ли заголовок окна (банк, пароли, почта, переписка, вход). Слова сверяются целиком
/// или по началу слова, не по подстроке; «чат», «почта», `mail` — только в имени программы
/// или сайта, то есть в последнем отрезке заголовка («Документ - Word», «Страница - Сайт»).
#[must_use]
pub fn private_title(title: &str) -> bool {
    !title_guards(title).is_empty()
}

/// Что личного в заголовке, по пунктам таблицы защиты. Пусто: заголовок обычный. Строгая проверка:
/// для того, что запоминают, произносят вслух или открывают без просьбы.
#[must_use]
pub fn title_guards(title: &str) -> Vec<Guard> {
    guards_in(title, false)
}

/// То же для окна, о котором просит хозяин. Слово, которое стоит и в обычных заголовках, само окно
/// не закрывает: «Anmeldung zum Sprachkurs», `login.tsx`, «Commerzbank: акции за неделю», «Кошелёк
/// кожаный». Настоящий вход выдаёт поле пароля, банк и вход выдаёт ещё и адрес: их спрашивают рядом.
#[must_use]
pub fn sure_guards(title: &str) -> Vec<Guard> {
    guards_in(title, true)
}

/// Закрывает ли окно уже один заголовок, см. [`sure_guards`].
#[must_use]
pub fn surely_private(title: &str) -> bool {
    !sure_guards(title).is_empty()
}

fn guards_in(title: &str, sure: bool) -> Vec<Guard> {
    let low = title.to_lowercase();
    let words = title_tokens(&low);
    let any = |check: &dyn Fn(&str) -> bool| words.iter().any(|w| check(w));
    let money = about_a_bank(&low, &words);
    // Слово есть в списке, но в этом заголовке ничего не доказывает.
    let idle = |w: &str| {
        !money && JARS.contains(&w)
            || sure && (ENTRY.iter().any(|e| w.starts_with(e)) || !money && PURSES.contains(&w))
    };
    let mut found: Vec<Guard> = TITLE_WORDS
        .iter()
        .filter(|(_, list)| any(&|w| list.contains(&w) && !idle(w)))
        .map(|(g, _)| *g)
        .collect();
    let starts = TITLE_PREFIXES
        .iter()
        .filter(|(_, p)| any(&|w| w.starts_with(p) && !idle(w)));
    found.extend(starts.map(|(g, _)| *g));
    if (money || !sure) && any(&bank_name) {
        found.push(Guard::Bank);
    }
    if words.windows(2).any(|p| {
        let pair = (p[0].as_str(), p[1].as_str());
        TITLE_PAIRS.contains(&pair) && !(sure && ENTRY_PAIRS.contains(&pair))
    }) {
        found.push(Guard::Secrets);
    }
    let cut = [" - ", " – ", " — ", " | "]
        .iter()
        .filter_map(|sep| low.rfind(sep).map(|i| i + sep.len()))
        .max()
        .unwrap_or(0);
    let program = title_tokens(&low[cut..]);
    if names_service(&low) || program.iter().any(|w| PROGRAM_WORDS.contains(&w.as_str())) {
        found.push(Guard::Chats);
    }
    found
}

/// Формы, в которых банк и стеклянная банка пишутся одинаково: «Лавовая лампа в банке».
const JARS: &[&str] = &["банка", "банки", "банку", "банке"];

/// Начала слов о входе: запись на курс по-немецки тоже `Anmeldung`, а дилер бывает авторизованным.
const ENTRY: &[&str] = &["login", "anmelden", "anmeldung", "авториз"];

/// То же парой слов: «Свободный вход в музеи», `How to sign in German`.
const ENTRY_PAIRS: &[(&str, &str)] = &[("sign", "in"), ("log", "in"), ("вход", "в")];

/// Как [`JARS`]: кошелёк бывает кожаным, а `Umsätze` есть у всякой торговли.
const PURSES: &[&str] = &["wallet", "кошелек", "кошелёк", "кошельки", "umsätze"];

/// Начала слов, рядом с которыми «банка» и «банке» это всё-таки банк.
const MONEY: &[&str] = &[
    "аккаунт",
    "альфа",
    "баланс",
    "валют",
    "вклад",
    "втб",
    "выписк",
    "газпром",
    "главн",
    "денег",
    "деньг",
    "долг",
    "задолж",
    "заем",
    "займ",
    "инвест",
    "интернет",
    "ипотек",
    "кабинет",
    "касс",
    "кешбэк",
    "клиент",
    "кредит",
    "кэшбэк",
    "лимит",
    "личн",
    "мобильн",
    "накопит",
    "накоплен",
    "онлайн",
    "операци",
    "оплат",
    "остат",
    "отделен",
    "офис",
    "перевест",
    "перевод",
    "платеж",
    "поддержк",
    "подтвержд",
    "приложен",
    "профил",
    "процент",
    "райф",
    "реквизит",
    "сайт",
    "сбер",
    "ставк",
    "счет",
    "тариф",
    "тинькоф",
    "транзакц",
    "услуг",
    "финанс",
];

/// То же словами целиком: «картина» и «входит» про деньги ничего не говорят.
const MONEY_WHOLE: &[&str] = &[
    "вход",
    "карт",
    "карта",
    "карте",
    "картой",
    "карту",
    "карты",
    "точка",
];

/// О банке ли заголовок, где он назван словом из [`JARS`]: рядом деньги, либо слово стоит в своём
/// отрезке одно («О банке - Точка»). Иначе это банка: 25.12 страница об опыте с банкой закрылась
/// от просьбы хозяина выписать, что для него нужно. Адрес страницы проверяется отдельно.
fn about_a_bank(low: &str, words: &[String]) -> bool {
    let money = words.iter().enumerate().any(|(at, w)| {
        let w = w.replace('ё', "е");
        // В интернет-магазине банки продают.
        let shop = words.get(at + 1).is_some_and(|w| w.starts_with("магазин"));
        !(w == "интернет" && shop)
            && (MONEY.iter().any(|m| w.starts_with(m)) || MONEY_WHOLE.contains(&w.as_str()))
    });
    money
        || low.split(['-', '–', '—', '|', '•', ':']).any(|part| {
            let words = title_tokens(part);
            let mut long = words.iter().filter(|w| w.chars().count() > 2);
            let named = |w: &str| JARS.contains(&w) || PURSES.contains(&w);
            long.next().is_some_and(|w| named(w)) && long.next().is_none()
        })
}

/// Предметы, собрания и места, а не банки.
const NOT_BANKS: &[&str] = &[
    "datenbank",
    "databank",
    "powerbank",
    "повербанк",
    "павербанк",
    "пауэрбанк",
    "werkbank",
    "drehbank",
    "gartenbank",
    "sitzbank",
    "parkbank",
    "eckbank",
    "hantelbank",
    "blutbank",
    "samenbank",
    "фотобанк",
    "видеобанк",
    "биобанк",
    "riverbank",
    "foodbank",
];

/// Слитное название банка: Commerzbank, Газпромбанк.
pub(super) fn bank_name(word: &str) -> bool {
    (word.ends_with("bank") || word.ends_with("банк"))
        && !NOT_BANKS.iter().any(|n| word.ends_with(n))
}

pub(super) fn listed(role: UiRole) -> bool {
    matches!(
        role,
        UiRole::MenuItem | UiRole::Button | UiRole::Tab | UiRole::CheckBox | UiRole::ComboBox
    )
}

/// Похожа ли подпись на команду интерфейса, а не на имя документа, человека или адрес.
pub(crate) fn safe_name(name: &str) -> bool {
    // «Ширина:» — подпись поля.
    let name = name.trim_end_matches(['.', '…', ':']);
    let chars: Vec<char> = name.chars().collect();
    let digits_run = chars.split(|c| !c.is_ascii_digit()).any(|d| d.len() >= 4);
    // Точка внутри слова — расширение или адрес («a.txt», «site.ru»).
    let dotted = chars
        .windows(2)
        .any(|w| w[0] == '.' && w[1].is_alphanumeric());
    !chars.is_empty()
        && chars.len() <= 48
        && name.split_whitespace().count() <= 6
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !chars.iter().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\\' | '/' | '@' | ':' | '«' | '»' | '"' | '“' | '”' | '_' | '|' | '~' | '>'
                )
        })
        && !digits_run
        && !dotted
}

pub(crate) fn private_branch(name: &str) -> bool {
    let low = name.to_lowercase();
    alfred_desktop::past_name(name)
        || PRIVATE_BRANCHES.iter().any(|w| low.contains(w))
        || low
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| PRIVATE_STARTS.iter().any(|s| word.starts_with(s)))
}
