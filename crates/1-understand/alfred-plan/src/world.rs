//! Строки плана «в мир»: сайты, файлы, память, напоминания.
//!
//! Слова команд ASCII и простые, по одной команде в строке; остаток строки — текст как есть.
//! Неверная или неполная строка — `Unknown`: лучше ничего не делать, чем угадывать.

use alfred_domain::{
    ALARM, ActionKind, Day, FolderAsk, PdfOp, Period, RemindDay, ResultPick, SystemOp, TabPlace,
    TabSide, TableOp, Target, WaitOp, WaitPlan, WaitThen, WaitUntil, WalkOp, WebAppOp, WebBrowser,
    WebEngine, WebScroll, WebTabOp,
};
use std::fmt::Write as _;

use alfred_intent::{bare_host, site_url};

use crate::PlanLine;

/// Самая долгая просьба о времени: сутки.
const MAX_SECS: u32 = 86_400;

fn act(kind: ActionKind) -> PlanLine {
    PlanLine::Act(kind)
}

/// Текст в цель; пустой текст не действие.
fn text_kind(rest: &str, make: impl FnOnce(Target) -> ActionKind) -> PlanLine {
    let text = rest.trim();
    if text.is_empty() {
        PlanLine::Unknown
    } else {
        act(make(Target::new(text)))
    }
}

/// Осталось ли в строке место из протокола, `lookup weather <City> today` или `<город>`: города мозг
/// не знает, и ответ пришёл бы о чужом.
fn unfilled(rest: &str) -> bool {
    rest.split('<').skip(1).any(|part| {
        part.split_once('>').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphabetic() || c == ' ')
        })
    })
}

/// «Что > куда»: две непустые части вокруг последнего ` > `.
fn pair(rest: &str, make: impl FnOnce(Target, Target) -> ActionKind) -> PlanLine {
    rest.rsplit_once(" > ")
        .and_then(|(a, b)| {
            let (a, b) = (a.trim(), b.trim());
            (!a.is_empty() && !b.is_empty()).then(|| act(make(Target::new(a), Target::new(b))))
        })
        .unwrap_or(PlanLine::Unknown)
}

/// Время суток `ЧЧ:ММ` (24 часа) в минутах от полуночи.
fn clock_minute(word: &str) -> Option<u16> {
    let (h, m) = word.split_once(':')?;
    let ok = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !ok(h) || !ok(m) {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Время: `10` (минуты), `10m`, `30s`, `2h`. Меньше секунды и больше суток — нет.
fn seconds(word: &str) -> Option<u32> {
    let (digits, unit) = match word.char_indices().last() {
        Some((i, c)) if c.is_ascii_alphabetic() => (&word[..i], c.to_ascii_lowercase()),
        _ => (word, 'm'),
    };
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    let secs = n.checked_mul(match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    })?;
    (1..=MAX_SECS).contains(&secs).then_some(secs)
}

fn engine(word: &str) -> Option<WebEngine> {
    [
        WebEngine::Google,
        WebEngine::Yandex,
        WebEngine::YouTube,
        WebEngine::Bing,
        WebEngine::DuckDuckGo,
    ]
    .into_iter()
    .find(|e| word.eq_ignore_ascii_case(e.plan_word()))
}

/// Слова команд этого файла.
pub(crate) const WORDS: &[&str] = &[
    "site",
    "result",
    "visit",
    "search",
    "read",
    "back",
    "scroll",
    "click",
    "browser",
    "tab",
    "find_on_page",
    "learn_site",
    "form",
    "attach",
    "table_find",
    "table_open",
    "table_sort",
    "browse",
    "lookup",
    "follow",
    "site_search",
    "find_file",
    "open_file",
    "open_folder",
    "copy_file",
    "move_file",
    "rename_file",
    "delete_file",
    "restore_file",
    "create_folder",
    "sort_files",
    "each",
    "new_files",
    "folder_size",
    "write_file",
    "read_file",
    "pdf_read",
    "pdf_join",
    "pdf_pages",
    "remember",
    "recall",
    "forget",
    "remind",
    "remind_at",
    "later",
    "install",
    "uninstall",
    "power",
    "timer",
];

fn tab_side(word: &str) -> Option<TabSide> {
    match word.to_ascii_lowercase().as_str() {
        "others" => Some(TabSide::Others),
        "left" => Some(TabSide::Left),
        "right" => Some(TabSide::Right),
        _ => None,
    }
}

/// Есть ли здесь слово из названия вкладки: «tab close now» не должно закрыть случайную. Хозяйские
/// ли это слова, решает уже сам ход.
fn names_a_tab(words: &str) -> bool {
    const EMPTY: &[&str] = &[
        "all",
        "this",
        "that",
        "these",
        "it",
        "now",
        "current",
        "active",
        "open",
        "one",
        "tab",
        "tabs",
        "the",
        "все",
        "всё",
        "эту",
        "эта",
        "это",
        "её",
        "текущую",
        "открытую",
        "вкладку",
        "вкладки",
    ];
    words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|w| w.chars().count() > 1 && !EMPTY.contains(&w.to_lowercase().as_str()))
}

/// Строка про вкладки: `switch <место или слова>`, `close [место|others|left|right|слова|all слова]`,
/// `reopen`, `swap`, `new`.
fn tab_line(rest: &str) -> PlanLine {
    let (op, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let arg = arg.trim();
    match (op.to_ascii_lowercase().as_str(), arg.is_empty()) {
        ("switch", false) => act(ActionKind::WebTab {
            op: WebTabOp::Switch(Target::new(&alfred_intent::tab_query(arg))),
        }),
        ("close", true) => act(ActionKind::WebTab {
            op: WebTabOp::Close,
        }),
        ("reopen", true) => act(ActionKind::WebTab {
            op: WebTabOp::Reopen,
        }),
        ("swap", true) => act(ActionKind::WebTab { op: WebTabOp::Swap }),
        ("close", false) if tab_side(arg).is_some() => {
            tab_side(arg).map_or(PlanLine::Unknown, |side| {
                act(ActionKind::WebTab {
                    op: WebTabOp::CloseMany(side),
                })
            })
        }
        ("close", false) if TabPlace::of(arg).is_some() => act(ActionKind::WebTab {
            op: WebTabOp::CloseSite(Target::new(arg)),
        }),
        ("close", false) => {
            let all = arg
                .split_once(char::is_whitespace)
                .filter(|(first, _)| first.eq_ignore_ascii_case("all"));
            let words = all.map_or(arg, |(_, rest)| rest.trim());
            if !names_a_tab(words) || all.is_some() && TabPlace::of(words).is_some() {
                return PlanLine::Unknown;
            }
            // Запятая отделяет названия известного сайта: с ней слова мозга сошли бы за них.
            let words = words.replace(',', " ");
            let tab = Target::new(&alfred_intent::tab_query(words.trim()));
            act(ActionKind::WebTab {
                op: if all.is_some() {
                    WebTabOp::CloseAll(tab)
                } else {
                    WebTabOp::CloseSite(tab)
                },
            })
        }
        ("new", true) => act(ActionKind::WebTab { op: WebTabOp::New }),
        _ => PlanLine::Unknown,
    }
}

/// `form <страница> | поле=значение | … [| save]`: заполнить форму сайта-админки по изученной
/// карте. Без страницы форма на открытой вкладке. Хотя бы одно поле обязательно.
fn form_line(rest: &str) -> PlanLine {
    let mut parts = rest.split('|').map(str::trim);
    let page = parts.next().unwrap_or("");
    let mut fields = Vec::new();
    let mut save = false;
    for part in parts {
        if part.eq_ignore_ascii_case("save") {
            save = true;
        } else if let Some((label, value)) = part.split_once('=') {
            let (label, value) = (label.trim(), value.trim());
            if label.is_empty() || value.is_empty() {
                return PlanLine::Unknown;
            }
            fields.push((Target::new(label), Target::new(value)));
        } else if !part.is_empty() {
            return PlanLine::Unknown;
        }
    }
    if fields.is_empty() {
        return PlanLine::Unknown;
    }
    act(ActionKind::WebApp {
        op: Box::new(WebAppOp::Form {
            page: Target::new(page),
            fields: fields.into_boxed_slice(),
            save,
        }),
    })
}

/// `attach <файл|new> [> <подпись кнопки>]`; `new`: последнее, что Альфред сделал сам.
fn attach_line(rest: &str) -> PlanLine {
    let (file, place) = rest.split_once(" > ").unwrap_or((rest, ""));
    let file = match file.trim() {
        "" => return PlanLine::Unknown,
        new if new.eq_ignore_ascii_case("new") => "",
        file => file,
    };
    act(ActionKind::WebApp {
        op: Box::new(WebAppOp::Attach {
            file: Target::new(file),
            place: Target::new(place.trim()),
        }),
    })
}

fn table(op: TableOp) -> ActionKind {
    ActionKind::WebApp {
        op: Box::new(WebAppOp::Table(op)),
    }
}

fn walk(op: WalkOp) -> ActionKind {
    ActionKind::WebApp {
        op: Box::new(WebAppOp::Walk(op)),
    }
}

/// Номер результата: 1..=20.
fn rank(word: &str) -> Option<u8> {
    word.parse::<u8>().ok().filter(|n| (1..=20).contains(n))
}

/// `result <номер>`, `result video <номер>`, `result <хост или слова>`.
fn result_line(rest: &str) -> PlanLine {
    let pick = if let Some(n) = rank(rest) {
        ResultPick::Nth(n)
    } else if let Some(n) = rest
        .split_once(char::is_whitespace)
        .filter(|(v, _)| v.eq_ignore_ascii_case("video"))
        .and_then(|(_, n)| rank(n.trim()))
    {
        ResultPick::NthVideo(n)
    } else if rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()) {
        return PlanLine::Unknown;
    } else {
        ResultPick::Words(Target::new(rest))
    };
    act(ActionKind::OpenResult { pick })
}

/// `имя` или `имя > известная папка`; без папки - открытая впереди или рабочий стол.
fn create_folder_line(rest: &str) -> PlanLine {
    let (name, parent) = rest.rsplit_once(" > ").unwrap_or((rest, ""));
    let name = name.trim();
    if name.is_empty() {
        return PlanLine::Unknown;
    }
    act(ActionKind::CreateFolder {
        name: Target::new(name),
        parent: Target::new(parent.trim()),
    })
}

/// `[папка] [| виды]`: без папки - открытая в Проводнике, без видов - обычные.
fn sort_files_line(rest: &str) -> PlanLine {
    let (folder, kinds) = rest.split_once('|').unwrap_or((rest, ""));
    act(ActionKind::SortFiles {
        folder: Target::new(folder.trim()),
        kinds: Target::new(kinds.trim()),
    })
}

/// `[папка] [| срок]`: без папки - загрузки, без срока - сегодня. Непонятный срок не угадывается.
fn new_files_line(rest: &str) -> PlanLine {
    let (folder, period) = rest.split_once('|').unwrap_or_else(|| {
        // Черту перед сроком мозг забывает: `new_files here all` (проба 25.12).
        let (folder, last) = rest.rsplit_once(' ').unwrap_or(("", rest));
        match Period::parse(last) {
            Some(_) => (folder, last),
            None => (rest, ""),
        }
    });
    let folder = match folder.trim() {
        "" => "downloads",
        named => named,
    };
    let period = match period.trim() {
        "" => Some(Period::Today),
        named => Period::parse(named),
    };
    period.map_or(PlanLine::Unknown, |p| {
        ask_folder(folder, FolderAsk::Fresh(p))
    })
}

/// Вопрос о папке: вес или новые файлы.
fn ask_folder_line(word: &str, rest: &str) -> PlanLine {
    if word == "folder_size" {
        ask_folder(rest, FolderAsk::Size)
    } else {
        new_files_line(rest)
    }
}

fn ask_folder(folder: &str, ask: FolderAsk) -> PlanLine {
    let folder = Target::new(folder.trim());
    act(ActionKind::AskFolder { folder, ask })
}

/// `имя > папка | текст`: без папки - открытая впереди или рабочий стол, `\\n` в тексте - новая строка.
/// `имя >> текст`: в конец готового файла, `имя << текст`: в начало; `имя > папка >> текст` тоже,
/// папка уходит в его имя.
fn write_file_line(rest: &str) -> PlanLine {
    use alfred_domain::NewFile;
    // Дальше первого знака идёт сам текст, какие бы стрелки в нём ни были.
    let into = [NewFile::END, NewFile::TOP]
        .into_iter()
        .filter_map(|mark| Some((rest.split_once(&format!(" {mark} "))?, mark)))
        .min_by_key(|((at, _), _)| at.len())
        .filter(|((at, _), _)| !at.contains(" | "));
    let inside;
    let (name, folder, text) = if let Some(((place, text), mark)) = into {
        let name = match place.split_once(" > ") {
            Some((name, folder)) => {
                inside = format!("{}/{}", folder.trim(), name.trim());
                &inside
            }
            None => place,
        };
        (name, mark, text)
    } else if let Some((place, text)) = rest.split_once(" | ") {
        let (name, folder) = place.rsplit_once(" > ").unwrap_or((place, ""));
        (name, folder, text)
    } else {
        return PlanLine::Unknown;
    };
    let text = crate::several::real_lines(text.trim(), true);
    if name.trim().is_empty() || text.is_empty() {
        return PlanLine::Unknown;
    }
    act(ActionKind::WriteFile {
        file: Box::new(NewFile {
            name: Target::new(name.trim()),
            folder: Target::new(folder.trim()),
            text: Target::new(&text),
        }),
    })
}

/// `read_file <файл>` (прежде `pdf_read`), `pdf_join <файл> | <файл> [> имя]`,
/// `pdf_pages <файл> | [not] 2-5,8 [> имя]`.
/// Какие страницы, не угадывается: непонятное это не план.
fn pdf_line(word: &str, rest: &str) -> PlanLine {
    let (what, name) = rest.rsplit_once(" > ").unwrap_or((rest, ""));
    let target = |s: &str| Target::new(s.trim());
    let op = match word {
        "read_file" | "pdf_read" => PdfOp::Read { file: target(rest) },
        "pdf_join" => PdfOp::Join {
            files: what
                .split('|')
                .filter(|f| !f.trim().is_empty())
                .map(target)
                .collect(),
            name: target(name),
        },
        _ => {
            let (file, pages) = what.split_once('|').unwrap_or(("", what));
            let pages = pages.trim();
            let kept = pages.strip_prefix("not ");
            let drop = kept.is_some();
            let pages = kept.unwrap_or(pages).replace(' ', "");
            let edge = |w: &str| w == "last" || w.parse::<u16>().is_ok_and(|n| n > 0);
            let whole = |part: &str| part.splitn(2, '-').all(edge);
            if !pages.split(',').all(whole) {
                return PlanLine::Unknown;
            }
            PdfOp::Pages {
                file: target(file),
                pages: Target::new(&pages),
                drop,
                name: target(name),
            }
        }
    };
    if op.files().is_empty() {
        return PlanLine::Unknown;
    }
    act(ActionKind::Pdf { op: Box::new(op) })
}

/// Срок и остаток строки: `ЧЧ:ММ …` (ближайшее), `+ЧЧ:ММ …` (завтра), `ГГГГ-ММ-ДД ЧЧ:ММ …` и
/// `every day|mon,fri ЧЧ:ММ …`.
fn dated(rest: &str) -> Option<(u16, RemindDay, String)> {
    let word = |s: &str| {
        let (a, b) = s.trim().split_once(char::is_whitespace)?;
        Some((a.to_ascii_lowercase(), b.trim().to_owned()))
    };
    let (first, tail) = word(rest)?;
    let (day, when, text) = if first == "every" {
        let (days, tail) = word(&tail)?;
        let (when, text) = word(&tail)?;
        (RemindDay::Every(week_mask(&days)?), when, text)
    } else if let Some(d) = Day::parse(&first) {
        let (when, text) = word(&tail)?;
        let day = RemindDay::Date {
            day: d.day,
            month: Some(d.month),
            year: Some(d.year),
        };
        (day, when, text)
    } else if let Some(when) = first.strip_prefix('+') {
        (RemindDay::Tomorrow, when.to_owned(), tail)
    } else {
        (RemindDay::Nearest, first, tail)
    };
    let minute = clock_minute(&when)?;
    (!text.is_empty()).then_some((minute, day, text))
}

fn remind_at_line(rest: &str) -> PlanLine {
    dated(rest).map_or(PlanLine::Unknown, |(minute, day, text)| {
        act(ActionKind::RemindAt {
            minute,
            either_half: false,
            day,
            text: reminder(&text),
        })
    })
}

/// Текст напоминания. `alarm: таблетки` просит разбудить: такое звенит, пока его не погасят.
fn reminder(text: &str) -> Target {
    let (word, about) = text.split_once([':', ' ']).unwrap_or((text, ""));
    if !word.eq_ignore_ascii_case("alarm") {
        return Target::new(text);
    }
    match about.trim_start_matches([':', ' ']) {
        "" => Target::new(ALARM),
        about => Target::new(&format!("{ALARM}: {about}")),
    }
}

/// `later every day 08:00 site youtube`: дело на срок. Хранится словами хозяйского языка и в срок
/// проходит разбор и защиту как обычная просьба, поэтому команд немного и все обратимы.
/// `later 20m open calc`: срок от этой минуты, как у `remind`.
fn later_line(rest: &str) -> PlanLine {
    let parse = || {
        let soon = rest.trim().split_once(char::is_whitespace);
        let soon = soon.and_then(|(when, line)| Some((seconds(when)?, line.trim().to_owned())));
        let (until, line) = if let Some((secs, line)) = soon {
            (WaitUntil::After { secs }, line)
        } else {
            let (minute, day, line) = dated(rest)?;
            // Ближайшее время и «завтра» у ожидания свои.
            let until = match day {
                RemindDay::Nearest | RemindDay::Tomorrow => WaitUntil::At {
                    minute,
                    either_half: false,
                    tomorrow: day == RemindDay::Tomorrow,
                },
                day => WaitUntil::Day { minute, day },
            };
            (until, line)
        };
        let (word, what) = line.split_once(char::is_whitespace)?;
        let what = what.trim();
        let say = match word.to_ascii_lowercase().as_str() {
            "open" => "открой",
            "close" => "закрой",
            "minimize" => "сверни",
            "site" => "открой сайт",
            "open_file" => "открой файл",
            "open_folder" => "открой папку",
            _ => return None,
        };
        // Строка в срок разбирается как фраза: вторая просьба внутри имени исполнилась бы сама.
        if !alfred_intent::is_one_thing(what) {
            return None;
        }
        Some(ActionKind::Wait {
            op: Box::new(WaitOp::Start(WaitPlan {
                until,
                say: None,
                then: Some(WaitThen::Ask(Target::new(&format!("{say} {what}")))),
            })),
        })
    };
    parse().map_or(PlanLine::Unknown, act)
}

/// `day` или дни через запятую: `mon,wed`.
fn week_mask(days: &str) -> Option<u8> {
    const WEEK: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    if days == "day" {
        return Some(RemindDay::ALL);
    }
    days.split(',').try_fold(0, |mask, d| {
        let at = WEEK.iter().position(|w| d.trim().starts_with(w))?;
        Some(mask | 1 << at)
    })
}

/// `shutdown 60m`, `restart 23:00`, `shutdown +07:00`, `shutdown downloaded`, `cancel`.
/// Без срока строки нет: сразу мозг компьютер не выключает.
fn power_line(rest: &str) -> PlanLine {
    let rest = rest.to_ascii_lowercase();
    let (what, when) = rest.split_once(char::is_whitespace).unwrap_or((&rest, ""));
    let when = when.trim();
    let restart = match what {
        "cancel" if when.is_empty() => {
            return act(ActionKind::System {
                op: SystemOp::AbortShutdown,
            });
        }
        "shutdown" => false,
        "restart" => true,
        _ => return PlanLine::Unknown,
    };
    let (clock, tomorrow) = when.strip_prefix('+').map_or((when, false), |w| (w, true));
    let until = if when == "downloaded" {
        WaitUntil::Downloaded { all: true }
    } else if let Some(minute) = clock_minute(clock) {
        WaitUntil::At {
            minute,
            either_half: false,
            tomorrow,
        }
    } else if let Some(secs) = seconds(when) {
        WaitUntil::After { secs }
    } else {
        return PlanLine::Unknown;
    };
    act(ActionKind::Wait {
        op: Box::new(WaitOp::Start(WaitPlan {
            until,
            say: None,
            then: Some(WaitThen::Power { restart }),
        })),
    })
}

/// `learn_site [practice]`: изучить открытый сайт управления.
fn learn_line(rest: &str) -> PlanLine {
    let practice = match rest.to_ascii_lowercase().as_str() {
        "" => false,
        "practice" => true,
        _ => return PlanLine::Unknown,
    };
    act(ActionKind::WebApp {
        op: Box::new(WebAppOp::Learn { practice }),
    })
}

fn scroll_line(rest: &str) -> PlanLine {
    let dir = match rest.to_ascii_lowercase().as_str() {
        "down" => WebScroll::Down,
        "up" => WebScroll::Up,
        "top" => WebScroll::Top,
        "bottom" => WebScroll::Bottom,
        _ => return PlanLine::Unknown,
    };
    act(ActionKind::WebScroll { dir })
}

/// `site <имя или адрес>`. «site википедия дирижабль»: сайт первым словом, остальное мозг ищет на нём
/// (25.12, настоящий Claude пишет так сам). Страница поиска Википедии сразу открывает статью с таким
/// именем, а нет её, показывает похожие. Где ищут на прочих сайтах, код не знает: это решит мозг.
fn site_line(rest: &str) -> PlanLine {
    let open = |url: &str| {
        act(ActionKind::OpenSite {
            site: Target::new(url),
        })
    };
    if let Some(url) = site_url(rest) {
        return open(&url);
    }
    let Some((name, about)) = rest.split_once(char::is_whitespace) else {
        return PlanLine::Unknown;
    };
    if engine(name).is_some() {
        return search_line(rest);
    }
    let wiki = |url: &String| url.trim_end_matches('/').ends_with(".wikipedia.org");
    let about = page_name(about);
    match site_url(name).filter(wiki) {
        Some(url) if !about.is_empty() => open(&format!(
            "https://{}/wiki/Special:Search/{about}",
            bare_host(&url)
        )),
        _ => PlanLine::Unknown,
    }
}

/// Слова так, как их пишут в адресе страницы: «Орион (созвездие)» и `Орион_(созвездие)`.
fn page_name(words: &str) -> String {
    let mut name = String::new();
    for word in words.split_whitespace() {
        let word = word.trim_matches(['«', '»', '"', '“', '”', '„']);
        if !name.is_empty() && !word.is_empty() {
            name.push('_');
        }
        for c in word.chars() {
            if c.is_alphanumeric() || "-_.,()".contains(c) {
                name.push(c);
            } else {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    let _ = write!(name, "%{byte:02X}");
                }
            }
        }
    }
    name
}

/// `search google погода`.
fn search_line(rest: &str) -> PlanLine {
    let (eng, query) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let query = query.trim();
    match engine(eng) {
        Some(engine) if !query.is_empty() => act(ActionKind::WebSearch {
            engine,
            query: Target::new(query),
        }),
        _ => PlanLine::Unknown,
    }
}

/// Строка «в мир». `None` — слово не из них; всё неверное в своих словах — `Unknown`.
pub(crate) fn world_line(word: &str, rest: &str) -> Option<PlanLine> {
    let w = word.to_ascii_lowercase();
    if !WORDS.contains(&w.as_str()) {
        return None;
    }
    let rest = rest.trim();
    if unfilled(rest) && !matches!(w.as_str(), "write_file" | "click" | "remember") {
        return Some(PlanLine::Unknown);
    }
    Some(match w.as_str() {
        "site" => site_line(rest),
        "search" => search_line(rest),
        "result" => result_line(rest),
        "visit" => text_kind(rest, |t| ActionKind::OpenResult {
            pick: ResultPick::Visited(t),
        }),
        "read" if rest.is_empty() => act(ActionKind::ReadPage),
        "back" if rest.is_empty() => act(ActionKind::WebBack),
        "scroll" => scroll_line(rest),
        "click" => text_kind(rest, |t| ActionKind::ClickText { text: t }),
        "browser" => WebBrowser::from_plan_word(rest).map_or(PlanLine::Unknown, |browser| {
            act(ActionKind::UseBrowser { browser })
        }),
        "tab" => tab_line(rest),
        "find_on_page" => text_kind(rest, |t| ActionKind::FindOnPage { text: t }),
        "learn_site" => learn_line(rest),
        "form" => form_line(rest),
        "attach" => attach_line(rest),
        "table_find" => text_kind(rest, |t| table(TableOp::Find(t))),
        "table_open" => text_kind(rest, |t| table(TableOp::Open(t))),
        "table_sort" => text_kind(rest, |t| table(TableOp::Sort(t))),
        // «browse ru.wikipedia.org Эйфелева башня»: сайт первым словом, искать мозг будет на нём.
        "browse" => site_url(rest)
            .or_else(|| {
                // «browse wikipedia Эйфелева башня»: сайт тот, а слова мозг спросит уже на нём.
                site_url(rest.split_once(char::is_whitespace)?.0)
            })
            .map_or(PlanLine::Unknown, |u| {
                act(walk(WalkOp::Open(Target::new(&u))))
            }),
        "lookup" => text_kind(rest, |t| ActionKind::WebApp {
            op: Box::new(WebAppOp::Lookup(t)),
        }),
        "follow" => text_kind(rest, |t| walk(WalkOp::Follow(t))),
        "site_search" => text_kind(rest, |t| walk(WalkOp::Search(t))),
        "find_file" => text_kind(rest, |q| ActionKind::FindFile { query: q }),
        "open_file" => text_kind(rest, |q| ActionKind::OpenFile {
            query: q,
            folder: false,
        }),
        "open_folder" => text_kind(rest, |q| ActionKind::OpenFile {
            query: q,
            folder: true,
        }),
        "copy_file" => pair(rest, |q, d| ActionKind::CopyFile { query: q, dest: d }),
        "move_file" => pair(rest, |q, d| ActionKind::MoveFile { query: q, dest: d }),
        "rename_file" => pair(rest, |q, n| ActionKind::RenameFile {
            query: q,
            new_name: n,
        }),
        "delete_file" => text_kind(rest, |q| ActionKind::DeleteFile { query: q }),
        "restore_file" => text_kind(rest, |q| ActionKind::RestoreFile { query: q }),
        "create_folder" => create_folder_line(rest),
        "sort_files" => sort_files_line(rest),
        "each" => crate::each::line(rest),
        "new_files" | "folder_size" => ask_folder_line(word, rest),
        "write_file" => write_file_line(rest),
        "read_file" | "pdf_read" | "pdf_join" | "pdf_pages" => pdf_line(word, rest),
        "remember" => text_kind(rest, |t| ActionKind::Remember { text: t }),
        "recall" => text_kind(rest, |q| ActionKind::Recall { query: q }),
        "forget" => text_kind(rest, |q| ActionKind::Forget { query: q }),
        "remind" => {
            let (when, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let text = text.trim();
            if when.eq_ignore_ascii_case("off") {
                let pick = alfred_domain::WaitPick::Reminder(Target::new(text));
                return Some(act(ActionKind::Wait {
                    op: Box::new(alfred_domain::WaitOp::Cancel(pick)),
                }));
            }
            match seconds(when) {
                Some(after_secs) if !text.is_empty() => act(ActionKind::Remind {
                    after_secs,
                    text: reminder(text),
                }),
                _ => PlanLine::Unknown,
            }
        }
        "remind_at" => remind_at_line(rest),
        "later" => later_line(rest),
        "install" => text_kind(rest, |name| ActionKind::FindPackage { name }),
        "uninstall" => text_kind(rest, |name| ActionKind::FindInstalled { name }),
        "power" => power_line(rest),
        "timer" => seconds(rest).map_or(PlanLine::Unknown, |secs| act(ActionKind::Timer { secs })),
        _ => PlanLine::Unknown,
    })
}

#[cfg(test)]
mod tests;
