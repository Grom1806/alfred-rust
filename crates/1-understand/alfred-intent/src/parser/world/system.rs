//! Системные места и питание по смыслу слов: «открой корзину», «очисти корзину», «диспетчер
//! задач», «заблокируй компьютер», «выключи компьютер», «открой настройки Wi-Fi», «ярче».
//!
//! Слова вокруг знакомы или фраза не про систему: «выключи звук», «открой сайт банка»,
//! «заблокируй карту» сюда не попадают. На включение и выключение Wi-Fi, Bluetooth, режима
//! полёта и ночного света руки только открывают нужную страницу настроек: переключатель там
//! хозяин нажимает сам, и ответ говорит об этом прямо.

use alfred_domain::{SettingsPage, SystemOp};

use super::{is_in, split_words, trim_edges};

const OPEN: &[&str] = &[
    "открой",
    "откройте",
    "открыть",
    "покажи",
    "покажите",
    "зайди",
    "перейди",
    "запусти",
    "запустить",
    "включи",
    "включить",
    "выключи",
    "выключить",
    "отключи",
    "отключить",
    "настрой",
    "настроить",
    "поменяй",
    "поменять",
    "смени",
    "сменить",
    "измени",
    "изменить",
    "проверь",
    "проверить",
    "сделай",
    "хочу",
    "нужно",
    "нужны",
    "надо",
];
const EMPTY: &[&str] = &[
    "очисти",
    "очистить",
    "опустоши",
    "опустошить",
    "почисти",
    "почистить",
    "вычисти",
    "освободи",
];
const BIN: &[&str] = &["корзину", "корзина", "корзине", "корзины"];
const TASKMGR: &[&str] = &["диспетчер", "диспетчера"];
const TASKS: &[&str] = &["задач", "задачи"];
/// Компьютер как предмет питания.
pub(in crate::parser) const PC: &[&str] = &[
    "компьютер",
    "компьютера",
    "комп",
    "компа",
    "пк",
    "ноутбук",
    "ноут",
    "виндовс",
    "windows",
    "систему",
    "системы",
];
const SHUT: &[&str] = &["выключи", "выключить", "заверши", "завершить", "отключи"];
const RESTART: &[&str] = &[
    "перезагрузи",
    "перезагрузить",
    "перезапусти",
    "перезапустить",
    "перезагрузка",
];
const LOCK: &[&str] = &["заблокируй", "заблокировать", "блокируй", "блокировка"];
const SLEEP: &[&str] = &["усыпи", "усыпить"];
const SLEEPY: &[&str] = &["спящий", "сон", "сна"];
const ABORT: &[&str] = &["отмени", "отмените", "отмена", "отменить"];
const SHUTDOWN_NOUNS: &[&str] = &["выключение", "выключения", "перезагрузку", "перезагрузка"];
const OUT: &[&str] = &["выйди", "выйти", "выход"];
const ACCOUNT: &[&str] = &[
    "системы",
    "виндовс",
    "windows",
    "учётной",
    "учетной",
    "записи",
    "аккаунта",
    "пользователя",
];
const SETTINGS: &[&str] = &[
    "настройки",
    "настроек",
    "настройках",
    "параметры",
    "параметров",
];
const FILLER: &[&str] = &[
    "мне",
    "пожалуйста",
    "в",
    "на",
    "из",
    "у",
    "этот",
    "это",
    "мой",
    "мою",
    "моё",
    "режим",
    "режима",
    "экран",
    "экрана",
    "монитора",
    "работу",
    "работы",
    "сейчас",
    "весь",
    "всю",
    "переведи",
    "поставь",
    "отправь",
    "включи",
    "включить",
    "выключи",
    "выключить",
    "отключи",
    "отключить",
    "и",
    "мышь",
    "свет",
    "света",
    "побольше",
    "поменьше",
    "больше",
    "меньше",
    "не",
];

/// Страницы по названию: слова, достаточные для выбора страницы.
const PAGES: &[(SettingsPage, &[&str])] = &[
    (
        SettingsPage::Wifi,
        &[
            "вайфай",
            "вайфая",
            "вай-фай",
            "wifi",
            "wi-fi",
            "вифи",
            "вай",
            "фай",
        ],
    ),
    (
        SettingsPage::Bluetooth,
        &["блютуз", "блютус", "блютуза", "bluetooth", "блютузе"],
    ),
    (
        SettingsPage::Airplane,
        &[
            "авиарежим",
            "авиарежима",
            "полёта",
            "полета",
            "самолёта",
            "самолета",
        ],
    ),
    (SettingsPage::NightLight, &["ночной", "ночного", "ночном"]),
    (
        SettingsPage::Display,
        &[
            "яркость",
            "яркости",
            "яркостью",
            "ярче",
            "поярче",
            "темнее",
            "потемнее",
            "дисплея",
            "разрешение",
        ],
    ),
    (
        SettingsPage::Notifications,
        &[
            "беспокоить",
            "уведомления",
            "уведомлений",
            "фокусировки",
            "фокусировка",
        ],
    ),
    (
        SettingsPage::Battery,
        &["экономии", "экономия", "экономию", "батареи", "заряда"],
    ),
    (
        SettingsPage::Personalization,
        &["обои", "обоев", "обоям", "фон", "фона"],
    ),
    (
        SettingsPage::Update,
        &["обновления", "обновлений", "обновление", "обновить"],
    ),
    (SettingsPage::Mouse, &["тачпада", "тачпад", "мыши"]),
    (SettingsPage::Storage, &["хранилища", "хранилище", "памяти"]),
    (SettingsPage::Sound, &["звука"]),
    (SettingsPage::Network, &["сети", "сеть", "интернета"]),
];

const HIDE: &[&str] = &["сверни", "свернуть", "спрячь", "убери"];
const SHOW: &[&str] = &["покажи", "показать"];
const BACK: &[&str] = &["верни", "вернуть", "разверни", "развернуть", "восстанови"];
const ALL: &[&str] = &["все", "всё"];
const WINDOWS_WORDS: &[&str] = &["окна", "программы", "приложения"];
/// Окна, кроме того, что впереди.
const OTHERS: &[&str] = &[
    "остальные",
    "остальное",
    "другие",
    "прочие",
    "лишние",
    "лишнее",
];
/// «Кроме этого окна», «кроме этой программы».
const BUT_THIS: &[&str] = &["кроме", "этого", "этой", "текущего", "текущей"];
const DESK: &[&str] = &["рабочий", "стол", "десктоп"];
const SNAP: &[&str] = &["сделай", "сделать", "сними", "снять", "сохрани"];
const SHOT: &[&str] = &["скриншот", "скрин"];
const AROUND: &[&str] = &[
    "мне",
    "пожалуйста",
    "обратно",
    "назад",
    "как",
    "было",
    "мои",
    "экрана",
    "экран",
    "всего",
];

/// Просят ли свернуть все окна: слова до «кроме хрома».
pub(in crate::parser) fn hides_all(w: &[&str]) -> bool {
    desk_of(w) == Some(SystemOp::ShowDesktop)
}

/// Все окна разом и снимок экрана. Каждое слово знакомо, иначе просьба другая: «сверни всё,
/// кроме отчёта», «сделай скриншот окна и вставь в ворд» решает мозг.
fn desk_of(w: &[&str]) -> Option<SystemOp> {
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    let only = |lists: &[&[&str]]| {
        w.iter()
            .all(|x| is_in(x, AROUND) || lists.iter().any(|l| is_in(x, l)))
    };
    let desk = has(&["рабочий"]) && has(&["стол"]) || has(&["десктоп"]);
    // «Убери всё» без слова «окна» может быть о чём угодно.
    let hide = has(&["сверни", "свернуть"]) || (has(HIDE) && has(WINDOWS_WORDS));
    if (hide && has(ALL) && only(&[HIDE, ALL, WINDOWS_WORDS]))
        || (has(SHOW) && desk && only(&[SHOW, DESK]))
    {
        return Some(SystemOp::ShowDesktop);
    }
    let but_this = has(ALL) && has(&["кроме"]) && has(&BUT_THIS[1..]);
    if hide && (has(OTHERS) || but_this) && only(&[HIDE, ALL, WINDOWS_WORDS, OTHERS, BUT_THIS]) {
        return Some(SystemOp::OnlyFront);
    }
    // «Верни всё» без слова «окна» — это отмена правки, а не окна.
    let whole = has(ALL) && (has(WINDOWS_WORDS) || has(&["разверни", "развернуть"]));
    if has(BACK) && whole && only(&[BACK, ALL, WINDOWS_WORDS]) {
        return Some(SystemOp::RestoreWindows);
    }
    let shot = has(SHOT) || (has(&["снимок"]) && has(&["экрана"]));
    (shot && has(SNAP) && only(&[SNAP, SHOT, &["снимок"]])).then_some(SystemOp::Screenshot)
}

/// «Какие программы грузят компьютер», «что жрёт память», «почему тормозит ноутбук». Место на
/// диске — другой вопрос; любое незнакомое слово тоже.
fn load_of(w: &[&str]) -> Option<SystemOp> {
    const ASKS: &[&str] = &[
        "что",
        "кто",
        "чем",
        "какая",
        "какие",
        "какой",
        "почему",
        "отчего",
    ];
    const LOADS: &[&str] = &[
        "грузит",
        "грузят",
        "нагружает",
        "нагружают",
        "загружен",
        "загружена",
        "занят",
        "занята",
        "тормозит",
        "тормозят",
        "виснет",
        "лагает",
        "ест",
        "едят",
        "жрет",
        "жрут",
        "съедает",
        "съедают",
        "занимает",
        "занимают",
    ];
    const PARTS: &[&str] = &[
        "процессор",
        "память",
        "памяти",
        "оперативку",
        "оперативная",
        "оперативную",
        "оперативной",
    ];
    const AROUND: &[&str] = &[
        "программа",
        "программы",
        "процесс",
        "процессы",
        "приложение",
        "приложения",
        "больше",
        "всего",
        "всех",
        "сильнее",
        "так",
        "сильно",
        "меня",
        "мне",
        "скажи",
        "покажи",
        "посмотри",
        "альфред",
    ];
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    let known = |x: &&str| {
        [ASKS, LOADS, PARTS, AROUND, PC, FILLER]
            .iter()
            .any(|list| is_in(x, list))
    };
    (has(ASKS) && has(LOADS) && (has(PC) || has(PARTS)) && w.iter().all(known))
        .then_some(SystemOp::Load)
}

/// Запуск самого Альфреда вместе с Windows. «Запускайся» говорят ему, «автозапуск» без чужого
/// имени тоже его; любое незнакомое слово («автозапуск хрома») значит другую просьбу.
fn own_start_of(w: &[&str]) -> Option<SystemOp> {
    const RISE: &[&str] = &["запускайся", "включайся", "стартуй", "загружайся"];
    const AUTO: &[&str] = &[
        "автозапуск",
        "автозапуска",
        "автозапуске",
        "автозагрузку",
        "автозагрузки",
        "автозагрузке",
    ];
    const ON: &[&str] = &["включи", "включить", "добавь", "добавься", "поставь"];
    const OFF: &[&str] = &[
        "выключи",
        "выключить",
        "отключи",
        "убери",
        "уберись",
        "удали",
    ];
    const WINDOWS: &[&str] = &[
        "windows",
        "компьютером",
        "виндой",
        "винды",
        "виндовс",
        "виндоус",
        "система",
        "системой",
        "системы",
    ];
    const WITH: &[&str] = &["вместе", "с", "со", "при", "после"];
    const AROUND: &[&str] = &[
        "себя",
        "свой",
        "сам",
        "сама",
        "альфред",
        "альфреда",
        "всегда",
        "автоматически",
        "в",
        "из",
        "включении",
        "включения",
        "запуске",
        "запуска",
        "старте",
        "старта",
        "входе",
        "входа",
        "загрузке",
        "загрузки",
        "больше",
        "теперь",
        "пожалуйста",
        "не",
    ];
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    let known = |x: &&str| {
        [RISE, AUTO, ON, OFF, WINDOWS, WITH, AROUND, PC]
            .iter()
            .any(|list| is_in(x, list))
    };
    if !w.iter().all(known) {
        return None;
    }
    let not = has(&["не"]);
    let on = if has(AUTO) {
        match (has(ON), has(OFF)) {
            (true, false) if !not => true,
            (false, true) if !not => false,
            _ => return None,
        }
    } else if has(WITH) && (has(WINDOWS) || has(PC)) && has(RISE) && !has(ON) && !has(OFF) {
        !not
    } else {
        return None;
    };
    Some(SystemOp::Autostart(on))
}

/// Как называют букву диска вслух и как её пишет слух.
const DRIVES: &[(char, &[&str])] = &[
    ('C', &["c", "с", "ц", "цэ", "це", "си"]),
    ('D', &["d", "д", "дэ", "де", "ди"]),
    ('E', &["e", "е"]),
    ('F', &["f", "ф", "эф"]),
    ('G', &["g", "г", "джи", "жэ"]),
];
/// Глаголы, которыми место открывают: «отключи диск» сюда не относится.
const ENTER: &[&str] = &[
    "открой",
    "откройте",
    "открыть",
    "покажи",
    "покажите",
    "зайди",
    "перейди",
];

/// «Открой диск D», «зайди на диск цэ».
fn drive_of(w: &[&str]) -> Option<SystemOp> {
    let (disk, letter) = match w {
        [verb, disk, letter] if is_in(verb, ENTER) => (disk, letter),
        [verb, to, disk, letter] if is_in(verb, ENTER) && is_in(to, &["на", "мне"]) => {
            (disk, letter)
        }
        _ => return None,
    };
    DRIVES
        .iter()
        .find(|(_, names)| is_in(disk, &["диск"]) && is_in(letter.trim_end_matches(':'), names))
        .map(|&(letter, _)| SystemOp::Drive(letter))
}

/// Что просят у системы; `None` — фраза не об этом.
pub(super) fn system_of(phrase: &str) -> Option<SystemOp> {
    let (words, n) = split_words::<10>(phrase)?;
    let w = &words[..n];
    if let Some(op) = desk_of(w)
        .or_else(|| load_of(w))
        .or_else(|| own_start_of(w))
        .or_else(|| drive_of(w))
    {
        return Some(op);
    }
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    // Любое слово вне знакомых означает другую просьбу.
    let mut found = PAGES
        .iter()
        .filter(|(_, names)| has(names))
        .map(|(p, _)| *p);
    let page = found.next();
    // Две страницы в одной просьбе («вайфай и блютуз»): решает мозг.
    if found.next().is_some() {
        return None;
    }
    let known = |x: &&str| {
        is_in(x, OPEN)
            || is_in(x, EMPTY)
            || is_in(x, BIN)
            || is_in(x, TASKMGR)
            || is_in(x, TASKS)
            || is_in(x, PC)
            || is_in(x, SHUT)
            || is_in(x, RESTART)
            || is_in(x, LOCK)
            || is_in(x, SLEEP)
            || is_in(x, SLEEPY)
            || is_in(x, ABORT)
            || is_in(x, SHUTDOWN_NOUNS)
            || is_in(x, OUT)
            || is_in(x, ACCOUNT)
            || is_in(x, SETTINGS)
            || is_in(x, FILLER)
            || PAGES.iter().any(|(_, names)| is_in(x, names))
    };
    if !w.iter().all(known) {
        return None;
    }
    // «Не беспокоить» - страница уведомлений; любое другое «не» отменяет просьбу.
    if has(&["не"]) && page != Some(SettingsPage::Notifications) {
        return None;
    }
    if has(BIN) {
        return match (has(EMPTY), has(OPEN)) {
            (true, false) => Some(SystemOp::EmptyRecycleBin),
            (false, _) if w.len() <= 3 => Some(SystemOp::RecycleBin),
            _ => None,
        };
    }
    if has(ABORT) && has(SHUTDOWN_NOUNS) {
        return Some(SystemOp::AbortShutdown);
    }
    if has(TASKMGR) {
        return Some(SystemOp::TaskManager);
    }
    if has(OUT) && has(ACCOUNT) {
        return Some(SystemOp::SignOut);
    }
    // «Выключи уведомления windows»: речь о них, а не о самом компьютере.
    let whole = page.is_none() && has(PC);
    if has(RESTART) && whole {
        return Some(SystemOp::Restart);
    }
    if has(LOCK) {
        return Some(SystemOp::Lock);
    }
    if (has(SLEEP) && whole) || has(SLEEPY) {
        return Some(SystemOp::Sleep);
    }
    // «Выключи компьютер»: предмет питания обязателен, «выключи» одно и «выключи звук» не сюда.
    if has(SHUT) && whole && !has(&["экран", "экрана"]) {
        return Some(SystemOp::Shutdown);
    }
    // Страница настроек: слово «настройки» или глагол открытия. «Сделай текст темнее» и «свет ярче»
    // не о ней: яркость экрана меняет [`toggle_of`], остальное понимает мозг.
    let open = has(OPEN) || has(SETTINGS);
    // «Открой настройки» бывает и о программе впереди, а «параметры» и «настройки Windows» нет.
    let home = has(SETTINGS) && has(ENTER) && (has(PC) || has(&["параметры"]));
    // «Экран» есть и в других просьбах («не выключай экран»), страницей его делают «настройки».
    let display = has(SETTINGS) && has(&["экран", "экрана", "монитора"]);
    page.filter(|_| open)
        .or_else(|| display.then_some(SettingsPage::Display))
        .or_else(|| home.then_some(SettingsPage::Home))
        .map(SystemOp::Settings)
}

/// Просят ли переключить («включи ночной свет»), а не показать страницу («открой настройки звука»).
#[must_use]
pub fn asks_to_switch(text: &str) -> bool {
    let switches = |w: &str| is_in(w, ON_VERBS) || is_in(w, OFF_VERBS);
    text.split_whitespace().any(|w| switches(trim_edges(w)))
}

const ON_VERBS: &[&str] = &["включи", "включить", "подключи", "подключить"];
const OFF_VERBS: &[&str] = &["выключи", "выключить", "отключи", "отключить"];
const WIFI: &[&str] = &[
    "вайфай",
    "вайфая",
    "вай-фай",
    "wifi",
    "wi-fi",
    "вифи",
    "вай",
    "фай",
];
const BLUETOOTH: &[&str] = &["блютуз", "блютус", "блютуза", "bluetooth"];
const BRIGHT: &[&str] = &["яркость", "яркости", "яркостью"];
const UP: &[&str] = &[
    "ярче",
    "поярче",
    "светлее",
    "посветлее",
    "побольше",
    "больше",
];
const DOWN: &[&str] = &["темнее", "потемнее", "приглуши", "поменьше", "меньше"];
/// «Прибавь яркость», «убавь яркость»: без слова «яркость» это может быть и громкость.
const RAISE: &[&str] = &[
    "прибавь",
    "прибавить",
    "увеличь",
    "увеличить",
    "повысь",
    "подними",
];
const LOWER: &[&str] = &[
    "убавь",
    "убавить",
    "уменьши",
    "уменьшить",
    "снизь",
    "понизь",
];
const TOGGLE_FILLER: &[&str] = &[
    "мне",
    "пожалуйста",
    "на",
    "в",
    "и",
    "сделай",
    "поставь",
    "установи",
    "экране",
    "экран",
    "экрана",
    "монитора",
    "до",
    "немного",
    "чуть",
    "процентов",
];

/// Число из слов подряд: «семьдесят пять», «сто», «двадцать». Слагаемые по разрядам: сотни,
/// десятки, единицы, каждый разряд один раз и по убыванию. Сумма больше 100 или путаница - `None`.
fn spoken_number(w: &[&str]) -> Option<u32> {
    let mut sum = 0;
    let mut last_class = 3;
    let mut any = false;
    for x in w {
        let Some(v) = super::number_token(x) else {
            continue;
        };
        let class = match v {
            100.. => 2,
            20..=99 if v % 10 == 0 => 1,
            _ => 0,
        };
        if class >= last_class {
            return None;
        }
        // Цифрами число одно, слагаемых у него нет.
        if x.bytes().all(|b| b.is_ascii_digit()) && any {
            return None;
        }
        last_class = class;
        sum += v;
        any = true;
    }
    (any && sum <= 100).then_some(sum)
}

/// Настоящие переключатели по официальным способам: Wi-Fi и Bluetooth (радиомодули Windows),
/// яркость внешнего монитора (DDC/CI). Слова вокруг знакомы, иначе фраза не об этом; отказ
/// системы (нет модуля, экран ноутбука) объясняет ответ.
pub(super) fn toggle_of(phrase: &str) -> Option<alfred_domain::SettingCmd> {
    use alfred_domain::{BRIGHTNESS_STEP, SettingCmd};
    let (words, n) = split_words::<8>(phrase)?;
    let w = &words[..n];
    let has = |list: &[&str]| w.iter().any(|x| is_in(x, list));
    if has(&["не"]) || has(SETTINGS) {
        return None;
    }
    let on = has(ON_VERBS);
    let off = has(OFF_VERBS);
    let radio = |list: &[&str]| {
        w.iter().all(|x| {
            is_in(x, list) || is_in(x, ON_VERBS) || is_in(x, OFF_VERBS) || is_in(x, TOGGLE_FILLER)
        }) && has(list)
            && (on != off)
    };
    // Оба модуля в одной просьбе: раздельные действия, решает мозг.
    if has(WIFI) && has(BLUETOOTH) {
        return None;
    }
    if radio(WIFI) {
        return Some(SettingCmd::Wifi(on));
    }
    if radio(BLUETOOTH) {
        return Some(SettingCmd::Bluetooth(on));
    }
    // Яркость: «ярче», «сделай яркость поменьше», «яркость на семьдесят».
    let bright_words = w.iter().all(|x| {
        is_in(x, BRIGHT)
            || is_in(x, UP)
            || is_in(x, DOWN)
            || is_in(x, RAISE)
            || is_in(x, LOWER)
            || is_in(x, TOGGLE_FILLER)
            || super::number_token(x).is_some()
    });
    if !bright_words {
        return None;
    }
    // Голое «ярче» и «темнее» (без слова «яркость»): только чёткие слова.
    let clear = |list: &[&str]| {
        w.iter()
            .any(|x| is_in(x, list) && !is_in(x, &["побольше", "больше", "поменьше", "меньше"]))
    };
    let (raise, lower) = (has(RAISE), has(LOWER));
    let (up, down) = if has(BRIGHT) {
        (has(UP) || raise, has(DOWN) || lower)
    } else {
        (clear(UP), clear(DOWN))
    };
    let num = spoken_number(w);
    if num.is_none() && w.iter().any(|x| super::number_token(x).is_some()) {
        return None;
    }
    match (num, up, down) {
        (Some(v), false, false) if v <= 100 && has(BRIGHT) => {
            Some(SettingCmd::Brightness(u8::try_from(v).ok()?))
        }
        // «Убавь яркость до сорока» — сколько будет, «ярче на двадцать» — на сколько.
        (Some(v), _, _) if v <= 100 && up != down && (raise != lower || has(&["на", "до"])) => {
            let v = i8::try_from(v).ok()?;
            Some(if has(&["до"]) {
                SettingCmd::Brightness(v.unsigned_abs())
            } else {
                SettingCmd::BrightnessStep(if up { v } else { -v })
            })
        }
        (None, true, false) => Some(SettingCmd::BrightnessStep(BRIGHTNESS_STEP)),
        (None, false, true) => Some(SettingCmd::BrightnessStep(-BRIGHTNESS_STEP)),
        _ => None,
    }
}
