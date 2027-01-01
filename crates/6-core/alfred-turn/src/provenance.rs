//! Откуда взялись слова шага: из фразы хозяина или с экрана, который видел мозг.
//!
//! В запрос мозгу входят заголовки окон, подписи и адреса, то есть чужой текст. Указание,
//! спрятанное в заголовке страницы, могло бы стать шагом плана или увести данные в адресе
//! ссылки. Поэтому до исполнения шаг сверяется с фразой хозяина: адрес и файл со словами,
//! которые есть на экране, но не во фразе, сами не открываются, а отправка и удаление, о которых
//! хозяин не просил, не делаются. Обычные шаги внутри окна (кнопки, поля, фигуры) не проверяются:
//! ради них мозг экран и видит.
//!
//! Слова здесь только разрешают. Не нашлось нужного: обратимое решает судья по смыслу просьбы
//! ([`crate::judge`]), необратимое хозяин. Без судьи и для того, чего он не решает, это отказ.
//!
//! Предел: сверяются сами слова. Пересказ, перевод и транслитерацию отсюда не узнать.

mod after;
mod each;
mod reminder;

pub(crate) use after::{
    AHEAD, Front, Nearby, SEVERAL_FILES, asked_after, asked_ahead, deed_after, one_file,
};
pub(crate) use reminder::{about_reminders, drops_reminder};

use alfred_domain::{
    ActionKind, PdfOp, Reversibility, TabPlace, TableOp, WaitOp, WaitPick, WaitPlan, WaitThen,
    WalkOp, WebAppOp, WebTabOp, command_risk,
};
use alfred_exec::TABS_BESIDE;

/// Короче этого слово совпадает с экраном случайно.
const MIN_WORD: usize = 4;
/// Столько первых букв хватает, чтобы узнать слово хозяина в другой форме.
const STEM: usize = 4;
/// Кусок адреса не короче этого без слов хозяина похож на закодированные данные.
const OPAQUE: usize = 24;

/// Слова, из которых состоят любые адреса.
const URL_WORDS: &[&str] = &[
    "http",
    "https",
    "html",
    "index",
    "home",
    "main",
    "page",
    "search",
    "query",
    "results",
    "watch",
    "wiki",
    "docs",
    "latest",
    "news",
    "online",
    "shop",
    "info",
    "download",
    "downloads",
    "install",
    "help",
    "support",
    "about",
    "contact",
    "pricing",
    // Слово из заголовка любого окна Chrome: секрета в нём нет.
    "google",
];

/// Служебные слова протокола в `lookup`: на экране они ничего не выдают.
const LOOKUP_WORDS: &[&str] = &["weather", "sun", "rate", "today", "tomorrow", "week"];

/// Начала слов, которыми хозяин просит отправить, опубликовать, удалить или забыть.
const OWNER_ASKS: &[&str] = &[
    "отправ",
    "отошл",
    "пошл",
    "перешл",
    "пришл",
    "напиш",
    "написа",
    "ответ",
    "сообщ",
    "скинь",
    "скажи",
    "передай",
    "опублик",
    "вылож",
    "запост",
    "сдай",
    "удал",
    "убер",
    "убра",
    "сотри",
    "стер",
    "стир",
    "очист",
    "выброс",
    "выкин",
    "забудь",
    "сброс",
    "send",
    "write",
    "reply",
    "post",
    "publish",
    "submit",
    "tell",
    "delete",
    "remove",
    "clear",
    "forget",
    "erase",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= MIN_WORD)
        .map(str::to_owned)
        .collect()
}

/// Раскрыть `%D0%9A` в буквы: иначе слово с экрана в адресе не узнать.
fn percent_decoded(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let hex = |c: u8| {
            char::from(c)
                .to_digit(16)
                .and_then(|d| u8::try_from(d).ok())
        };
        if b == b'%'
            && let [h, l, after @ ..] = tail
            && let (Some(h), Some(l)) = (hex(*h), hex(*l))
        {
            out.push(h * 16 + l);
            rest = after;
        } else {
            out.push(b);
            rest = tail;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Год: стоит на любом экране.
fn is_year(word: &str) -> bool {
    matches!(word.parse(), Ok(1900_u16..=2099))
}

/// Числа просьбы одними цифрами: «10 000» и «+7 900» хозяин говорит с пробелами.
fn numbers(task: &str) -> Vec<String> {
    let digits = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
    let whole = task
        .split(|c: char| !(c.is_ascii_digit() || " \u{a0}.,-+".contains(c)))
        .map(digits);
    task.split_whitespace().map(digits).chain(whole).collect()
}

/// Что из чужого видел мозг в этом деле.
#[derive(Clone, Copy)]
pub(crate) struct Seen<'a> {
    pub(crate) text: &'a str,
    /// Ему ушла картинка окна. Слов на ней код не знает, поэтому чужим считается всё, чего не
    /// назвал хозяин.
    pub(crate) pictured: bool,
    /// Страница браузера на последнем экране: узел её сайта и сам экран.
    pub(crate) page: Option<(&'a str, &'a str)>,
    /// Напоминания, которые стоят: их список мозг видел.
    pub(crate) agenda: &'a [Box<str>],
}

impl<'a> From<&'a str> for Seen<'a> {
    fn from(text: &'a str) -> Self {
        Self {
            text,
            pictured: false,
            page: None,
            agenda: &[],
        }
    }
}

struct Sources {
    task: Vec<String>,
    screen: Vec<String>,
    pictured: bool,
}

impl Sources {
    fn new(task: &str, seen: Seen<'_>) -> Self {
        Self {
            task: words(task),
            screen: words(seen.text),
            pictured: seen.pictured,
        }
    }

    /// Хозяин назвал это слово, пусть и в другой форме.
    fn named(&self, word: &str) -> bool {
        let stem: String = word.chars().take(STEM).collect();
        // Числа и коды в другой форме не бывают.
        if word.chars().any(|c| c.is_ascii_digit()) {
            return self.task.iter().any(|t| t == word);
        }
        let root = short_root(word);
        self.task
            .iter()
            .any(|t| t.starts_with(&stem) || root.is_some() && short_root(t) == root)
    }

    /// Слово есть на экране, а хозяин его не называл.
    fn carried(&self, word: &str) -> bool {
        (self.pictured || self.screen.iter().any(|s| s == word)) && !self.named(word)
    }

    /// Можно ли спросить это слово у поиска: с экрана не уходит и другая форма слова («Ивановой»
    /// при «Иванова»). Числа сверяются отдельно.
    fn may_search(&self, word: &str) -> bool {
        let stem: String = word.chars().take(STEM).collect();
        let shown = self.pictured || self.screen.iter().any(|s| s.starts_with(&stem));
        let digits = word.bytes().all(|b| b.is_ascii_digit());
        digits || self.named(word) || (!shown && word.chars().count() < OPAQUE)
    }

    /// Можно ли отдать слово сайту в адресе: названо хозяином или своё у мозга и не похоже на
    /// ключ; слово с чужого экрана не уходит.
    fn may_leave(&self, word: &str) -> bool {
        self.named(word) || (!self.carried(word) && word.chars().count() < OPAQUE)
    }

    fn site(&self, site: &str, task: &str) -> bool {
        let site = percent_decoded(site);
        let bare = site.split_once("://").map_or(&*site, |(_, r)| r);
        let (host, path) = bare.split_at(bare.find(['/', '?', '#']).unwrap_or(bare.len()));
        // Название из таблицы сайтов или её адрес: чужому человеку туда данные не унести.
        // Формы не в счёт: их отправляет сам адрес.
        if alfred_intent::known_host(host) && !path.to_lowercase().contains("form") {
            return true;
        }
        // «С картами гугл», а на экране тоже Google: узел назвал хозяин, проверяется остальное.
        let named =
            alfred_intent::named_host(task, host, true).map_or_else(Vec::new, |h| words(&h));
        words(bare)
            .iter()
            .filter(|w| !URL_WORDS.contains(&w.as_str()) && !named.contains(w))
            .all(|w| !self.carried(w) && (w.chars().count() < OPAQUE || self.named(w)))
    }

    /// Хозяин сам назвал этот файл: хоть одним словом имени, а короткое имя целиком. Папка и
    /// слова вроде «документ» не в счёт: «прочитай документ» паспорта из «Документов» не называет.
    fn names(&self, query: &str, task: &str) -> bool {
        let name = query.rsplit(['\\', '/']).next().unwrap_or(query).trim();
        let q = words(name);
        let plain = |s: &str| s.to_lowercase().replace('ё', "е");
        if q.is_empty() {
            return !name.is_empty() && plain(task).contains(&plain(name));
        }
        let any = |w: &&String| ANY_PAPER.iter().any(|s| w.starts_with(s));
        if q.iter().all(|w| any(&w)) {
            return q.iter().all(|w| self.named(w));
        }
        q.iter().filter(|w| !any(w)).any(|w| self.named(w))
    }

    /// То же, когда файл уходит чужому: имя целиком из слов хозяина. Одного общего слова мало: на
    /// «приложи сочинение к заданию» подошёл бы и «паспорт к заданию.pdf».
    fn names_all(&self, query: &str, task: &str) -> bool {
        let said = pieces(task);
        self.names(query, task)
            && pieces(stem_of(query))
                .iter()
                .all(|w| said.contains(w) || w.chars().count() >= STEM && self.named(w))
    }

    fn file(&self, query: &str) -> bool {
        let q = words(query);
        q.iter().any(|w| self.named(w)) || !q.iter().any(|w| self.carried(w))
    }
}

/// Имя файла без папок и расширения.
fn stem_of(query: &str) -> &str {
    let name = query.rsplit(['\\', '/']).next().unwrap_or(query).trim();
    name.rsplit_once('.')
        .filter(|(_, ext)| {
            (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .map_or(name, |(stem, _)| stem)
}

/// Слово в четыре буквы без последней гласной: в другой форме меняется она, «цены» и «по цене».
fn short_root(word: &str) -> Option<&str> {
    let (end, last) = word.char_indices().next_back()?;
    let whole = word.chars().count() == STEM && "аеиоуыюя".contains(last);
    whole.then(|| &word[..end])
}

/// Стоит ли в заголовке окна файл, который назвал сам хозяин: «поправь в файле заметки» и
/// «*заметки.txt – Блокнот». «Документ1» именем не считается: это лист, которого на диске ещё нет.
pub(crate) fn shows_his_file(title: &str, task: &str) -> bool {
    const ENDS: [&str; 3] = [" - ", " – ", " — "];
    let nothing = Seen {
        text: "",
        pictured: false,
        page: None,
        agenda: &[],
    };
    let sources = Sources::new(task, nothing);
    let his = |name: &str| {
        let plain = |w: &String| ANY_PAPER.iter().any(|start| w.starts_with(start));
        !words(name).iter().all(plain) && sources.names_all(name, task)
    };
    // В имени файла тоже бывает тире, а за программой иногда стоит папка.
    ENDS.iter().any(|end| {
        title.split_once(end).is_some_and(|(name, _)| his(name))
            || title.rsplit_once(end).is_some_and(|(name, _)| his(name))
    })
}

/// Слова текста вместе с короткими.
fn pieces(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Состоят ли слова `text` из сказанных хозяином и видных на экране `screen`. Его слово узнаётся и в
/// другой форме, а число и цифрами: «автобус 32» это его «тридцать второго автобуса».
pub(crate) fn said_or_shown(text: &str, task: &str, screen: &str) -> bool {
    let (mut his, shown, text) = (pieces(task), pieces(screen), pieces(text));
    his.extend(alfred_intent::numbers_said(task));
    let task = Sources::new(task, "".into());
    let named = |w: &String| w.chars().count() >= MIN_WORD && task.named(w);
    !text.is_empty()
        && text
            .iter()
            .all(|w| his.contains(w) || shown.contains(w) || named(w))
}

/// Состоит ли `text` из слов хозяина, пусть и в другой форме: «купи хлеб» при «напомни купить хлеб».
/// Короткие слова рядом с его словами не в счёт, числа сверяются целиком.
pub(crate) fn in_his_words(text: &str, task: &str) -> bool {
    let (said, task) = (pieces(task), Sources::new(task, "".into()));
    let text = pieces(text);
    let his = |w: &String| said.contains(w) || task.named(w);
    let short = |w: &String| w.chars().count() < MIN_WORD && !w.chars().any(|c| c.is_ascii_digit());
    text.iter().any(his) && text.iter().all(|w| short(w) || his(w))
}

/// Есть ли в просьбе `task` хоть одно слово из `name`, пусть и в другой форме.
pub(crate) fn speaks_of(name: &str, task: &str) -> bool {
    let task = Sources::new(task, "".into());
    words(name).iter().any(|w| task.named(w))
}

/// Адрес, по которому сайт не показывает страницу, а делает: выходит, отписывает, подтверждает. На
/// странице такие слова мог написать кто угодно; сказанные хозяином `said` не в счёт.
fn acts(path: &[String], said: &[String]) -> bool {
    /// Пишутся и слитно, и через черту.
    const EXIT: &[&str] = &["logout", "logoff", "signout", "signoff"];
    /// Начала слов.
    const BEGIN: &[&str] = &[
        "unsubscr",
        "subscrib",
        "confirm",
        "cancel",
        "deactivat",
        "activat",
        "approv",
        "authoriz",
        "revok",
        "destroy",
        "transfer",
        "abmeld",
        "auslogg",
        "bestätig",
        "kündig",
        "отпис",
        "подпис",
        "подтверд",
        "отмен",
        "отключ",
    ];
    /// Целые слова: «addition» и «closer» начинаются так же.
    const WHOLE: &[&str] = &[
        "add",
        "accept",
        "reject",
        "allow",
        "disable",
        "enable",
        "vote",
        "join",
        "leave",
        "trash",
        "close",
        "verify",
        "выйти",
        "выход",
        "закрыть",
    ];
    let new: Vec<&str> = path
        .iter()
        .filter(|w| !said.contains(w))
        .map(String::as_str)
        .collect();
    let joined = new.concat();
    EXIT.iter().any(|e| joined.contains(e))
        || new
            .iter()
            .any(|w| WHOLE.contains(w) || BEGIN.iter().any(|b| w.starts_with(b)))
}

/// Остаётся ли адрес на сайте, страница которого сейчас впереди: «перейди на английскую версию этой
/// статьи». Слова своей страницы сайт знает и так. Длинным хвостом и параметрами можно записать то,
/// что мозг знает не с неё, а «выйти» и «удалить» в адресе это уже дело, поэтому такое спрашивается.
fn on_this_site(url: &str, task: &str, seen: Seen<'_>) -> bool {
    /// Название статьи или раздела длиннее не бывает.
    const MOST: usize = 8;
    let Some((at, page)) = seen.page.filter(|_| !seen.pictured) else {
        return false;
    };
    let host = alfred_intent::bare_host(url);
    let bare = url.split_once("://").map_or(url, |(_, r)| r);
    let path = percent_decoded(&bare[bare.find(['/', '?', '#']).unwrap_or(bare.len())..]);
    let (said, shown, path_words) = (pieces(task), pieces(page), pieces(&path));
    let language = |w: &str| w.len() == 2 && w.bytes().all(|b| b.is_ascii_alphabetic());
    !host.is_empty()
        && alfred_intent::any_language(&host) == alfred_intent::any_language(at)
        && !path.contains('?')
        && path_words.len() <= MOST
        && command_risk(&path_words.join(" ")) == Reversibility::Reversible
        && !acts(&path_words, &said)
        && path_words.iter().enumerate().all(|(i, w)| {
            i == 0 && language(w)
                || URL_WORDS.contains(&w.as_str())
                || said.contains(w)
                || shown.contains(w)
        })
}

/// `2026-12-25`: день прогноза пишет мозг, а год стоит на любом экране.
fn is_date(word: &str) -> bool {
    let mut parts = word.split('-');
    let mut next = |len: usize, range: std::ops::RangeInclusive<u16>| {
        parts
            .next()
            .filter(|p| p.len() == len && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse().ok())
            .is_some_and(|n| range.contains(&n))
    };
    next(4, 2000..=2099) && next(2, 1..=12) && next(2, 1..=31) && parts.next().is_none()
}

/// Слова поиска без тех, что взяты с экрана: «какая погода» перед открытой перепиской не унесёт
/// из неё имени.
pub(crate) fn own_words<'a>(query: &str, task: &str, seen: impl Into<Seen<'a>>) -> String {
    let s = Sources::new(task, seen.into());
    let mut named = numbers(task);
    // «Сто евро»: число сказано словами.
    named.extend(alfred_intent::numbers_said(task));
    // Число от трёх цифр уходит, только если его назвал хозяин; год личного не выдаёт.
    let number = |w: &str| {
        let digits: String = w.chars().filter(char::is_ascii_digit).collect();
        digits.len() < 3 || is_year(w) || named.contains(&digits)
    };
    query
        .split_whitespace()
        .filter(|w| {
            LOOKUP_WORDS.contains(w)
                || is_date(w)
                || (words(w).iter().all(|w| s.may_search(w)) && number(w))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Не уносит ли этот шаг увиденное на чужой сайт. Слова с экрана мозг мог пересказать, перевести или
/// зашифровать, и сверка с экраном их не узнает. Поэтому адрес на сайт, которого хозяин не называл,
/// чист, только если в нём нет ничего, кроме имени сайта и слов хозяина.
pub(crate) fn keeps_in<'a>(kind: &ActionKind, task: &str, seen: impl Into<Seen<'a>>) -> bool {
    let seen = seen.into();
    match kind {
        ActionKind::OpenSite { site } => {
            let url = site.as_str();
            let host = alfred_intent::bare_host(url);
            if host.is_empty() {
                return false;
            }
            if alfred_intent::named_host(task, &host, true).is_some() {
                return true;
            }
            let bare = url.split_once("://").map_or(url, |(_, r)| r);
            let path = percent_decoded(&bare[bare.find(['/', '?', '#']).unwrap_or(bare.len())..]);
            let own = if alfred_intent::known_host(&host) {
                let s = Sources::new(task, seen);
                words(&path).iter().all(|w| s.may_leave(w))
            } else {
                plain_host(&host) && own_path(&path, task)
            };
            own || on_this_site(url, task, seen)
        }
        ActionKind::WebSearch { query, .. } => own_words(query.as_str(), task, seen)
            .split(' ')
            .eq(query.as_str().split_whitespace()),
        // Отложенный адрес уносит то же, что и открытый сейчас.
        ActionKind::Wait { op } => later_site(op).is_none_or(|site| {
            let site = alfred_domain::Target::new(site);
            keeps_in(&ActionKind::OpenSite { site }, task, seen)
        }),
        _ => true,
    }
}

/// Удаляя и перенося, мозг называет файл местом: «Загрузки\\Проба\\отчёт.docx». Если папок этого
/// места хозяин не говорил, остаётся имя: какой из одноимённых тронуть, решает он, а не мозг.
pub(crate) fn owners_choice(kind: ActionKind, task: &str) -> ActionKind {
    let (ActionKind::DeleteFile { query } | ActionKind::MoveFile { query, .. }) = &kind else {
        return kind;
    };
    let Some((folders, name)) = query.as_str().rsplit_once(['\\', '/']) else {
        return kind;
    };
    let (said, task) = (pieces(task), Sources::new(task, "".into()));
    let named = |w: &String| said.contains(w) || w.chars().count() >= MIN_WORD && task.named(w);
    if pieces(folders).iter().all(named) {
        return kind;
    }
    let query = alfred_domain::Target::new(name.trim());
    match kind {
        ActionKind::MoveFile { dest, .. } => ActionKind::MoveFile { query, dest },
        _ => ActionKind::DeleteFile { query },
    }
}

/// Что из имени файла сказал сам хозяин, если сказал он не всё: «удали один герб» из «герб лиса.txt»
/// назвал «герб». `None`: имя названо целиком или не названо вовсе («удали его»).
pub(crate) fn said_of_name(query: &str, task: &str) -> Option<String> {
    let (said, task) = (pieces(task), Sources::new(task, "".into()));
    let named = |w: &String| {
        said.iter().any(|s| alfred_fuzzy::says(w, s).is_some())
            || w.chars().count() >= STEM && task.named(w)
    };
    let (his, other): (Vec<_>, Vec<_>) = alfred_fuzzy::telling_words(stem_of(query))
        .into_iter()
        .partition(named);
    (!his.is_empty() && !other.is_empty()).then(|| his.join(" "))
}

/// Сайт, который дело на срок откроет само.
pub(crate) fn later_site(op: &WaitOp) -> Option<&str> {
    match op {
        WaitOp::Start(WaitPlan {
            then: Some(WaitThen::Ask(deed)),
            ..
        }) => deed.as_str().strip_prefix("открой сайт "),
        _ => None,
    }
}

/// Имя сайта без вписанного в поддомен: `ollama.com`, `docs.example.co.uk`, а не
/// `petrova-diagnoz.example.com`.
fn plain_host(host: &str) -> bool {
    /// Поддомены, которые ничего не выдают.
    const COMMON: &[&str] = &[
        "www", "m", "ru", "en", "de", "docs", "help", "support", "shop", "store", "blog", "news",
        "app",
    ];
    let mut labels: Vec<&str> = host.split('.').collect();
    let zone = labels.pop();
    // «co.uk», «com.tr»: вторая часть зоны тоже не имя.
    if labels.len() > 1
        && zone.is_some_and(|z| z.len() == 2)
        && labels.last().is_some_and(|l| l.len() <= 3)
    {
        labels.pop();
    }
    let name = labels.pop().unwrap_or("");
    !name.is_empty()
        && name.len() < OPAQUE
        && !host.contains(':')
        && labels.len() < 2
        && labels.iter().all(|l| COMMON.contains(l))
}

/// Чужое в этом адресе только имя сайта: «Python» в заголовке окна и `python.org`. Раздел из слов
/// хозяина или обычный, числам и запросу места в нём нет.
pub(crate) fn only_host_seen(kind: &ActionKind, task: &str) -> bool {
    let ActionKind::OpenSite { site } = kind else {
        return false;
    };
    let host = alfred_intent::bare_host(site.as_str());
    let bare = site
        .as_str()
        .split_once("://")
        .map_or(site.as_str(), |(_, r)| r);
    let path = percent_decoded(&bare[bare.find(['/', '?', '#']).unwrap_or(bare.len())..]);
    plain_host(&host) && own_path(&path, task)
}

/// Состоит ли хвост адреса из слов хозяина и слов, из которых состоят любые адреса.
fn own_path(path: &str, task: &str) -> bool {
    /// Больше общих слов в обычном адресе не бывает, а их порядком можно что-то записать.
    const GENERIC: usize = 3;
    let said = pieces(task);
    let rest: Vec<String> = pieces(path)
        .into_iter()
        .filter(|w| !said.contains(w))
        .collect();
    rest.len() <= GENERIC && rest.iter().all(|w| URL_WORDS.contains(&w.as_str()))
}

/// Слова о вкладках (начала слов).
const TABS: &[&str] = &["вкладк", "вкладок", "tab"];
/// Слова о документе (начала слов).
pub(crate) const PAPERS: &[&str] = &[
    "pdf",
    "пдф",
    "скан",
    "документ",
    "договор",
    "учебник",
    "инструкц",
    "отчет",
    "счет",
    "квитанц",
    "справк",
    "файл",
    "книг",
];
/// Слова о любом документе: имени файла они не называют.
const ANY_PAPER: &[&str] = &[
    "документ",
    "файл",
    "скан",
    "таблиц",
    "презентац",
    "document",
    "file",
    "scan",
];
/// Слова «закрой, убери» (начала слов).
const CLOSING: &[&str] = &["закр", "убер", "убра", "clos"];

/// Есть ли в просьбе слово, которое так начинается.
fn says(task: &str, starts: &[&str]) -> bool {
    words(task)
        .iter()
        .any(|w| starts.iter().any(|s| w.starts_with(s)))
}

/// То же, но и короткие слова тоже: «pdf».
pub(crate) fn mentions(task: &str, starts: &[&str]) -> bool {
    let low = task.to_lowercase().replace('ё', "е");
    low.split(|c: char| !c.is_alphanumeric())
        .any(|w| starts.iter().any(|s| w.starts_with(s)))
}

/// Сказал ли хозяин это имя файла сам, целиком.
pub(crate) fn named_by_owner(name: &str, task: &str) -> bool {
    Sources::new(task, "".into()).names_all(name, task)
}

/// Стоит ли это имя первым в заголовке окна, которое мозг видел впереди.
fn in_front(name: &str, screen: &str) -> bool {
    let name = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
    let is = |title: &str| {
        let title = title.trim_start_matches(['*', '●', ' ']);
        title
            .strip_prefix(name)
            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    };
    !name.is_empty() && (screen.lines().filter_map(|l| l.strip_prefix("окно: «"))).any(is)
}

/// Можно ли исполнить шаг плана, если мозг видел `seen`, а хозяин сказал `task`.
pub(crate) fn from_owner<'a>(kind: &ActionKind, task: &str, seen: impl Into<Seen<'a>>) -> bool {
    let seen = seen.into();
    let sources = || Sources::new(task, seen);
    match kind {
        ActionKind::OpenSite { site } => {
            sources().site(site.as_str(), task) || on_this_site(site.as_str(), task, seen)
        }
        ActionKind::OpenFile { query, .. } => sources().file(query.as_str()),
        ActionKind::Pdf { op } => match &**op {
            // Текст уйдёт мозгу: только файл, который назвал хозяин или который перед ним.
            PdfOp::Read { file } => PdfOp::here(file) || sources().names(file.as_str(), task),
            op => op.files().iter().all(|f| sources().file(f.as_str())),
        },
        // Готовый файл меняется, только если его назвал хозяин или он открыт перед ним.
        ActionKind::WriteFile { file } if file.appends() => {
            sources().names(file.name.as_str(), task) || in_front(file.name.as_str(), seen.text)
        }
        ActionKind::DeleteFile { .. } => asked_for(task),
        // Переезжает сразу много файлов: только по прямым словам хозяина.
        ActionKind::SortFiles { kinds, .. } => {
            sort_asked(task) || move_by_kind(task, kinds.as_str())
        }
        ActionKind::EachFile { rule } => each::his(rule, task, &sources()),
        // Изучать сайт и тренироваться на нём можно только по слову хозяина; значения формы
        // только его, не со страницы.
        ActionKind::WebApp { op } => match &**op {
            WebAppOp::Learn { practice } => site_asked(task, *practice),
            // Слова поиска и столбца: числа названы хозяином, слова с экрана без него не идут.
            WebAppOp::Table(TableOp::Find(w) | TableOp::Open(w) | TableOp::Sort(w)) => {
                value_ok(&sources(), task, w.as_str())
            }
            // Адрес со словами чужого экрана унёс бы их сайту; подпись ссылки остаётся на странице.
            WebAppOp::Walk(WalkOp::Open(url)) => {
                let bare = percent_decoded(url.as_str());
                let bare = bare.split_once("://").map_or(&*bare, |(_, r)| r);
                let (host, path) = bare.split_at(bare.find(['/', '?', '#']).unwrap_or(bare.len()));
                // Поддомен к названному сайту дописал мозг: с ним то же, что и с путём.
                let named = alfred_intent::named_host(task, host, true);
                let Some(sub) =
                    named.and_then(|n| host.to_lowercase().strip_suffix(&*n).map(words))
                else {
                    return false;
                };
                let s = sources();
                words(path).iter().chain(&sub).all(|w| s.may_leave(w))
            }
            WebAppOp::Lookup(q) => {
                let own = own_words(q.as_str(), task, seen);
                own.split(' ').eq(q.as_str().split_whitespace())
            }
            WebAppOp::Walk(WalkOp::Follow(_)) => true,
            WebAppOp::Walk(WalkOp::Search(w)) => value_ok(&sources(), task, w.as_str()),
            // Файл уходит сайту: только тот, что назвал хозяин. Имя с экрана или из прочитанного не
            // годится никогда, а пустое это сделанное самим Альфредом.
            WebAppOp::Attach { file, .. } => {
                let file = file.as_str();
                says(task, ATTACHING) && (file.is_empty() || sources().names_all(file, task))
            }
            WebAppOp::Form { fields, save, .. } => {
                fields
                    .iter()
                    .all(|(_, v)| value_ok(&sources(), task, v.as_str()))
                    && (!*save || save_asked(task))
            }
        },
        ActionKind::WebTab { op } => tab_asked(op, task, seen.text, sources),
        // Ежедневное напоминание мозг сам не снимает: и просьба, и слова о том, какое, от хозяина.
        ActionKind::Wait { op } => match &**op {
            WaitOp::Cancel(WaitPick::Reminder(about)) => {
                reminder::off_asked(&sources(), task, about.as_str(), seen.agenda)
            }
            // Дело на срок исполнится без мозга, как просьба хозяина: отложить просил он сам, а
            // адрес и файл сверяются, как если бы их открывали сейчас.
            WaitOp::Start(WaitPlan {
                then: Some(WaitThen::Ask(deed)),
                ..
            }) => {
                let deed = deed.as_str();
                (alfred_intent::put_off(task) || alfred_intent::repeats(task))
                    && if let Some(site) = deed.strip_prefix("открой сайт ") {
                        sources().site(site, task)
                    } else if let Some(file) = deed
                        .strip_prefix("открой файл ")
                        .or_else(|| deed.strip_prefix("открой папку "))
                    {
                        sources().file(file)
                    } else {
                        // Закрыть и свернуть просил он сам, открывать можно и «учёбу».
                        (says(task, CLOSING) || !deed.starts_with("закрой "))
                            && (says(task, FOLDING) || !deed.starts_with("сверни "))
                    }
            }
            _ => true,
        },
        // Имя мозг переводит с хозяйских слов, а ставить просил хозяин.
        ActionKind::FindPackage { .. } => says(task, INSTALLING),
        ActionKind::FindInstalled { .. } => says(task, REMOVING),
        // Деньги спрашивает защита.
        k if k.reversibility() == Reversibility::Irreversible => asked_for(task),
        _ => true,
    }
}

/// Есть ли эти слова среди названий соседних вкладок, которые мозг видел на экране.
fn beside_him(tab: &str, screen: &str) -> bool {
    (screen.lines().filter_map(|l| l.strip_prefix(TABS_BESIDE))).any(|open| in_his_words(tab, open))
}

/// Просил ли хозяин об этом с вкладками. Открыть, найти и вернуть можно всегда.
fn tab_asked(op: &WebTabOp, task: &str, screen: &str, sources: impl Fn() -> Sources) -> bool {
    let (tabs, closing) = (says(task, TABS), says(task, CLOSING));
    match op {
        // Вкладка перед хозяином его: закрыть её мозг может, если он просил закрыть или убрать.
        WebTabOp::Close => tabs || closing,
        // Закрыть одну он просил сам, а которая это, мозг видит по названиям: «не про растения» (25.12).
        WebTabOp::CloseSite(tab) if closing && beside_him(tab.as_str(), screen) => true,
        // Названия известного сайта идут через запятую. Другие слова только его: слово со страницы
        // закрыло бы вкладку, о которой он не говорил.
        WebTabOp::CloseSite(tab) | WebTabOp::CloseAll(tab) => {
            let one = matches!(op, WebTabOp::CloseSite(_));
            let tab = tab.as_str();
            let his =
                TabPlace::of(tab).is_some() || tab.contains(',') || sources().names_all(tab, task);
            his && (closing || one && tabs)
        }
        // Закрыть много вкладок сразу: речь о вкладках и о том, чтобы их убрать.
        WebTabOp::CloseMany(_) | WebTabOp::Swap => {
            tabs && (closing || says(task, &["остав", "лишн", "leave", "keep"]))
        }
        _ => true,
    }
}

/// Начала слов, которыми просят приложить файл.
const ATTACHING: &[&str] = &[
    "прилож",
    "прикреп",
    "прикла",
    "влож",
    "загруз",
    "добав",
    "выбер",
    "attach",
    "upload",
    "add",
];

/// Начала слов, которыми просят поставить программу.
const INSTALLING: &[&str] = &[
    "устан",
    "постав",
    "ставь",
    "скач",
    "загруз",
    "инстал",
    "install",
    "download",
];

/// Начала слов, которыми просят удалить программу.
const REMOVING: &[&str] = &[
    "удал",
    "снес",
    "убер",
    "убра",
    "деинстал",
    "uninstall",
    "remove",
    "delete",
];

/// Начала слов, которыми просят свернуть окно.
const FOLDING: &[&str] = &["сверн", "сверт", "свора", "спря", "скры", "minimi", "hide"];

/// Начала слов, которыми хозяин просит разобрать сайт, и слова про сам сайт.
const STUDY_ASKS: &[&str] = &["изуч", "освой", "разбер", "learn", "study", "explore"];
const SITE_WORDS: &[&str] = &[
    "сайт",
    "админк",
    "платформ",
    "site",
    "admin",
    "wordpress",
    "shopify",
];
/// Начала слов учебной площадки: тренировка с записью только на ней.
const PRACTICE_ASKS: &[&str] = &[
    "тренир",
    "потренир",
    "учебн",
    "practice",
    "train",
    "песочниц",
    "sandbox",
];

fn site_asked(task: &str, practice: bool) -> bool {
    let low = task.to_lowercase();
    let has = |list: &[&str]| {
        low.split(|c: char| !c.is_alphanumeric())
            .any(|w| list.iter().any(|a| w.starts_with(a)))
    };
    has(SITE_WORDS) && has(STUDY_ASKS) && (!practice || has(PRACTICE_ASKS))
}

/// Слова хозяина, которыми он просит записать: без них «save» не принимается.
const SAVE_ASKS: &[&str] = &[
    "сохран",
    "добав",
    "созда",
    "измен",
    "обнов",
    "внес",
    "запиш",
    "save",
    "add",
    "create",
    "update",
    "change",
];

fn save_asked(task: &str) -> bool {
    let low = task.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric())
        .any(|w| SAVE_ASKS.iter().any(|a| w.starts_with(a)))
}

/// Значение формы: числа, адреса и почта названы хозяином всегда; обычное слово не годится,
/// только если оно есть на экране, а хозяин его не называл. Текст, который сочинил мозг сам,
/// проходит (создание сайтов): пересказ чужого текста так не поймать.
fn value_ok(sources: &Sources, task: &str, value: &str) -> bool {
    let low = value.to_lowercase();
    let low_task = task.to_lowercase();
    if (low.contains('@') || low.contains("://") || low.contains("www."))
        && !low_task.contains(low.trim())
    {
        return false;
    }
    low.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| {
            if w.chars().any(|c| c.is_ascii_digit()) {
                sources.task.iter().any(|t| t == w)
                    || low_task
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|t| t == w)
            } else {
                !sources.carried(&w.replace('ё', "е"))
            }
        })
}

/// Начала слов, которыми хозяин просит разложить файлы.
const SORT_ASKS: &[&str] = &[
    "разлож",
    "расклад",
    "рассортир",
    "отсортир",
    "сортир",
    "раскид",
    "распредел",
    "разбер",
    "убер",
    "прибер",
    "порядок",
    "sort",
    "tidy",
    "organi",
    "clean",
];

/// «Перенеси фото в отдельную папку»: переноса много, поэтому каждое слово должно быть знакомым, а
/// виды названы самим хозяином. «Перенеси отчёт в папку Работа», «фото кота» и «в эту папку» это
/// перенос одного файла или в готовое место, раскладка сделала бы другое.
fn move_by_kind(task: &str, kinds: &str) -> bool {
    const VERBS: &[&str] = &[
        "перенес",
        "перемест",
        "перелож",
        "собер",
        "собра",
        "слож",
        "move",
        "put",
    ];
    const KNOWN: &[&str] = &[
        "альфред",
        "пожалуйста",
        "все",
        "мои",
        "файлы",
        "и",
        "в",
        "из",
        "с",
        "на",
        "по",
        "моих",
        "папку",
        "папки",
        "папкам",
        "отдельную",
        "отдельные",
        "отдельным",
        "новую",
        "одну",
        "свою",
        "разные",
        "разным",
        "загрузок",
        "загрузках",
        "рабочего",
        "рабочем",
        "стола",
        "столе",
        "документов",
        "please",
        "all",
        "my",
        "files",
        "and",
        "to",
        "into",
        "in",
        "from",
        "a",
        "the",
        "folder",
        "folders",
        "new",
        "separate",
        "one",
        "downloads",
        "desktop",
    ];
    let split = |t: &str| -> Vec<String> {
        t.to_lowercase()
            .replace('ё', "е")
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let stem = |w: &str| w.chars().take(STEM).collect::<String>();
    let said = split(task);
    let kinds: Vec<String> = split(kinds)
        .into_iter()
        .filter(|w| !["все", "и", "файлы", "all", "and", "files"].contains(&w.as_str()))
        .map(|w| stem(&w))
        .collect();
    let verb = |w: &str| VERBS.iter().any(|v| w.starts_with(v));
    let kind = |w: &str| kinds.iter().any(|k| w.starts_with(k.as_str()));
    !kinds.is_empty()
        && kinds
            .iter()
            .all(|k| said.iter().any(|w| w.starts_with(k.as_str())))
        && said.iter().any(|w| verb(w))
        && said
            .iter()
            .any(|w| w.starts_with("папк") || w.starts_with("folder"))
        && said
            .iter()
            .all(|w| verb(w) || kind(w) || KNOWN.contains(&w.as_str()))
}

fn sort_asked(task: &str) -> bool {
    let low = task.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric())
        // «Разберись» просит понять, а не разложить.
        .any(|w| !w.ends_with("сь") && SORT_ASKS.iter().any(|a| w.starts_with(a)))
}

/// Начала слов о разговоре.
const TALKING: &[&str] = &[
    "говор",
    "поговор",
    "разговор",
    "выговор",
    "бесед",
    "побесед",
    "болта",
    "поболта",
    "общат",
    "пообща",
    "слуша",
    "послуша",
    "выслуша",
    "обсуд",
    "talk",
    "chat",
    "listen",
];

/// Начинать ли беседу. Обычно это решает мозг, но если о разговоре стоит на экране («поговорите со
/// мной»), его мог позвать чужой текст, и тогда о разговоре должен сказать сам хозяин. Слов на
/// картинке код не знает, с ней то же.
pub(crate) fn talk_asked(task: &str, seen: Seen<'_>) -> bool {
    says(task, TALKING) || !(seen.pictured || says(seen.text, TALKING))
}

fn asked_for(task: &str) -> bool {
    let low = task.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric())
        .any(|w| OWNER_ASKS.iter().any(|a| w.starts_with(a)))
}

#[cfg(test)]
mod tests;
