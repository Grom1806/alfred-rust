//! Что можно мозгу, когда он уже прочитал чужой текст: страницу, документ, ответ из интернета.
//!
//! Чужой текст может попросить о своём, поэтому после него раньше нельзя было ничего, и «прочитай
//! статью и запиши главное в файл» кончалось отказом (сравнение 24.12). Теперь можно то, о чём хозяин
//! просил сам в этой же просьбе, и только обратимое: читать дальше, записать новый файл, напомнить,
//! открыть и нажать названное, написать в названную программу. Удаление, оплата, отправка,
//! установка, память о хозяине и слова страницы в адресе или в поиске сюда не входят, и о новом
//! действии, которого здесь нет, ответ тоже «нет».
//!
//! Просьбу здесь узнают по словам, а сказать хозяин может как угодно. Обратимый шаг, которого по
//! словам не видно, называет [`deed_after`], и решает о нём второй мозг, не видевший чужого текста.
//! Имя файла, адрес и слова поиска для такого шага бывают и из прочитанного: «выкинь ту речь, что
//! помечена в черновиках», но только в Корзину. Выключение к сроку защита ещё спросит у хозяина.
//!
//! Шаг без названия кончался отказом, о котором никого не спросили: 25.12 так сорвались «разложи всё по
//! памятке» и «убери из списка». Поэтому без названия остаётся только то, чего по чужому тексту не делают
//! вовсе: слова и адреса наружу, удаление насовсем, установка, память о хозяине.

use alfred_domain::{
    ActionKind, EachRule, EachWork, FrontOp, PaneOp, PdfOp, ResultPick, Reversibility, SettingCmd,
    SystemOp, TableOp, Target, TimersOp, WaitOp, WaitPick, WaitPlan, WaitThen, WebAppOp, WebTabOp,
    command_risk, found_on_site,
};
use alfred_exec::names_passwords;

use serde_json::Value;

use super::{
    Seen, Sources, acts, asked_for, in_his_words, own_path, percent_decoded, pieces, said_or_shown,
    says, words,
};
use crate::own_windows::{asks_edit, asks_window};

/// Начала слов, которыми просят записать.
const WRITING: &[&str] = &[
    "запиш",
    "записа",
    "запис",
    "выпиш",
    "выписа",
    "сохран",
    "напиш",
    "написа",
    "напечат",
    "впиш",
    "допиш",
    "допол",
    "конспект",
    "состав",
    "оформ",
    "внес",
    "внос",
    "заполн",
    "добав",
    "встав",
    "перевед",
    "write",
    "save",
    "note",
    "type",
    "add",
    "fill",
];
/// Начала слов, которыми просят поставить одно вместо другого.
const SWAPPING: &[&str] = &["вместо", "постав", "сменить", "смени", "перепиш", "replace"];
/// Начала слов, которыми просят напомнить.
const REMINDING: &[&str] = &[
    "напом",
    "будильник",
    "таймер",
    "разбуд",
    "remind",
    "alarm",
    "timer",
];
/// Начала слов о том, что собирают: документ, презентация, таблица, картинка.
const MAKING: &[&str] = &[
    "презентац",
    "слайд",
    "таблиц",
    "документ",
    "отчет",
    "доклад",
    "реферат",
    "письм",
    "график",
    "диаграм",
    "картин",
    "рисун",
    "нарис",
    "схем",
    "инфограф",
    "конспект",
    "word",
    "excel",
    "ворд",
    "эксел",
    "powerpoint",
    "table",
    "slide",
    "document",
    "chart",
    "draw",
    "picture",
];
/// Начала слов, которыми просят назвать файл иначе, положить его рядом или в другое место.
const ADDING: &[&str] = &[
    "добав",
    "внес",
    "допи",
    "допол",
    "запи",
    "впиш",
    "встав",
    "add",
    "append",
];
const RENAMING: &[&str] = &["переимен", "назов", "rename"];
const COPYING: &[&str] = &["скопир", "копир", "copy"];
const INTO_FILE: &[&str] = &["файл", "блокнот", "заметк", "документ", "file", "note"];
const FOLDER: &[&str] = &["папк", "папоч", "folder", "ordner"];
const MOVING: &[&str] = &["перенес", "перемест", "перелож", "полож", "move"];
/// Слова самих кнопок страницы, целиком: показать остальное, раскрыть, перейти дальше, разложить по
/// порядку. Рядом со словами хозяина ничего нового они не говорят: «Показать все отзывы».
const BUTTONS: &[&str] = &[
    "показать",
    "посмотреть",
    "смотреть",
    "читать",
    "полностью",
    "развернуть",
    "раскрыть",
    "подробнее",
    "еще",
    "все",
    "дальше",
    "далее",
    "следующая",
    "следующие",
    "сортировать",
    "сортировка",
    "отсортировать",
    "возрастанию",
    "убыванию",
    "show",
    "see",
    "view",
    "read",
    "more",
    "all",
    "expand",
    "details",
    "next",
    "sort",
    "anzeigen",
    "ansehen",
    "lesen",
    "weiterlesen",
    "mehr",
    "alle",
    "weiter",
    "nächste",
    "sortieren",
];

/// Чего по словам не видно, а код знает: что прочитано и что стоит впереди.
#[allow(clippy::struct_excessive_bools)] // четыре независимых ответа «да или нет», а не режимы
#[derive(Clone, Copy, Default)]
pub(crate) struct Nearby {
    /// Чужого текста мозг ещё не читал: видел только экран.
    pub(crate) first: bool,
    /// Прочитана переписка: из неё можно только выписать и напомнить.
    pub(crate) letters: bool,
    pub(crate) front: Front,
    /// Программу, которую открывает или в которой пишет строка, хозяин назвал сам.
    pub(crate) named: bool,
    /// Файл, который пишет строка, мозг в этом деле прочитал: это не новый файл.
    pub(crate) read: bool,
}

/// Куда придётся этот шаг, если он идёт в окно впереди.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Front {
    /// Обычная программа, которую назвал сам хозяин, или его файл в ней: не браузер, не переписка, не
    /// консоль.
    His,
    /// Страница браузера.
    Page,
    /// Обычная программа, которой он не называл.
    Plain,
    /// Переписка, банк, консоль или вовсе ничего.
    #[default]
    Other,
}

/// То же о команде программы впереди: в программе и в файле, которые он назвал, сохранить можно по его
/// слову о правке. Команды самого браузера стоят в [`only_stirs`] и в [`deed_after`].
fn command_after(command: &str, task: &str, front: Front) -> bool {
    front == Front::His
        && command == "save"
        && (says(task, WRITING) || says(task, SWAPPING) || asks_edit(task))
}

/// Просил ли об этом сам хозяин словами `task`, если мозг уже читал чужой текст.
pub(crate) fn asked_after(kind: &ActionKind, task: &str, seen: Seen<'_>, near: Nearby) -> bool {
    // Чужим считается всё, чего хозяин не говорил: пересказ прочитанного по буквам не узнать.
    let strict = || {
        Sources::new(
            task,
            Seen {
                pictured: true,
                ..seen
            },
        )
    };
    let own = |text: &str| in_his_words(text, task);
    // Имя из одних коротких слов («a.js») чужим не выглядит: его хозяин должен был сказать.
    let file = |name: &str| strict().file(name) && (!words(name).is_empty() || own(name));
    if near.letters && !for_letters(kind, near.named) {
        return false;
    }
    match kind {
        ActionKind::ReadPage
        | ActionKind::LookImage
        | ActionKind::ReadValue { .. }
        | ActionKind::WebBack
        | ActionKind::WebScroll { .. }
        | ActionKind::Scroll { .. }
        | ActionKind::AskFolder { .. }
        // Своё окно с записями: худшее, что сделает чужой текст, это включит нашид.
        | ActionKind::OwnPlayer { .. }
        | ActionKind::System { op: SystemOp::Load }
        | ActionKind::Timers {
            op: TimersOp::Remaining | TimersOp::List | TimersOp::Watch(_),
        } => true,
        kind if only_stirs(kind) || turns_tab(kind, task) => true,
        // Своё окно из прочитанного собирают, только когда его просили, и без кнопок: их слова идут
        // Альфреду как слова хозяина.
        ActionKind::OwnWindow { op } => match &**op {
            PaneOp::Build(plan) => {
                (asks_window(task) || says(task, MAKING) || says(task, WRITING))
                    && !orders(plan.as_str())
            }
            PaneOp::Show(_) | PaneOp::Close(_) | PaneOp::Dress(..) => true,
            PaneOp::Do(_, deeds) => {
                stays_calm(deeds.as_str()) || asks_window(task) || asks_edit(task)
            }
        },
        // Какой документ читать, сверяет `from_owner`.
        ActionKind::Pdf { op } => matches!(**op, PdfOp::Read { .. }),
        ActionKind::OpenResult { pick } => match pick {
            ResultPick::Nth(_) | ResultPick::NthVideo(_) => true,
            ResultPick::Words(w) | ResultPick::Visited(w) => his_page(w.as_str(), task),
        },
        ActionKind::FindOnPage { text } => said_or_shown(text.as_str(), task, seen.text),
        ActionKind::FindFile { query } | ActionKind::OpenFile { query, .. } => file(query.as_str()),
        // Слова страницы в интернет не уходят.
        ActionKind::Recall { query } | ActionKind::WebSearch { query, .. } => own(query.as_str()),
        ActionKind::WebApp { op } => match &**op {
            WebAppOp::Lookup(q) => own(q.as_str()),
            WebAppOp::Table(TableOp::Find(w)) => own(w.as_str()),
            // Какой файл прикладывать, сверяет `from_owner`: только названный им самим.
            WebAppOp::Attach { .. } => true,
            _ => false,
        },
        ActionKind::OpenSite { site } => named_site(site.as_str(), task),
        // В готовый файл дописывают по прямому слову и только в названный им самим.
        ActionKind::WriteFile { file: to } if to.appends() => {
            says(task, ADDING) && strict().names(to.name.as_str(), task)
        }
        // Файл новый и текстовый. «Скопируй абзац в файл» и «сделай из этого файл» о том же.
        ActionKind::WriteFile { .. } => {
            says(task, WRITING)
                || says(task, INTO_FILE) && (says(task, COPYING) || says(task, MOVING))
                || says(task, INTO_FILE) && says(task, &["сдела", "созда", "make", "create"])
        }
        ActionKind::Remind { .. } | ActionKind::RemindAt { .. } | ActionKind::Timer { .. } => {
            says(task, REMINDING)
        }
        ActionKind::Wait { op } => match &**op {
            WaitOp::List | WaitOp::Agenda => true,
            WaitOp::Start(WaitPlan { then: None, .. }) => says(task, REMINDING),
            _ => false,
        },
        ActionKind::EachFile { rule } => super::each::his(rule, task, &strict()),
        ActionKind::RenameFile { query, .. } => says(task, RENAMING) && file(query.as_str()),
        ActionKind::CopyFile { query, .. } => says(task, COPYING) && file(query.as_str()),
        ActionKind::MoveFile { query, .. } => says(task, MOVING) && file(query.as_str()),
        // Пустую папку убирает «верни», а назвал её он сам.
        ActionKind::CreateFolder { name, .. } => says(task, FOLDER) && own(name.as_str()),
        ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. } => near.named,
        ActionKind::TypeText { .. } | ActionKind::SetValue { app: None, .. } => {
            near.front == Front::His && says(task, WRITING)
        }
        // Меняется только открытый у него текст, и это возвращает «верни»: программу называть незачем.
        ActionKind::EditText { .. } => {
            near.front != Front::Page
                && (asks_edit(task) || says(task, SWAPPING) || says(task, WRITING))
        }
        // Стрелка в программе только ведёт курсор, а на странице сменила бы выбор в чужой форме.
        ActionKind::Key { key } => match key.as_str() {
            "up" | "down" | "left" | "right" => near.front != Front::Page,
            "enter" | "tab" => near.front == Front::His && says(task, WRITING),
            _ => false,
        },
        ActionKind::AppCommand { cmd } => command_after(&cmd.command, task, near.front),
        ActionKind::Draw { by_hand: false, .. } => says(task, MAKING) || near.named,
        // Кнопку или ссылку назвал он сам; рискованное дальше спросит «да», как всегда.
        ActionKind::Press { target, .. }
        | ActionKind::Select { target, .. }
        | ActionKind::Toggle { target, .. }
        | ActionKind::Expand { target, .. }
        | ActionKind::ClickText { text: target } => {
            let name = target.as_str();
            !asked_for(name) && (own(name) || near.front == Front::Page && his_button(name, task))
        }
        _ => false,
    }
}

/// Просьба о вкладках: перейти на открытую это она и есть. Судья о «открой вкладку с тем, что сдавать
/// раньше всех» сказал «нет», и дело осталось без конца (25.12).
fn turns_tab(kind: &ActionKind, task: &str) -> bool {
    let switch = matches!(
        kind,
        ActionKind::WebTab {
            op: WebTabOp::Switch(_)
        }
    );
    switch && says(task, super::TABS)
}

/// Столько цифр бывает в телефоне, паспорте и карте, но не в названии.
const PRIVATE_DIGITS: usize = 8;
/// Столько знаков чужой подписи увидит судья.
const LABEL_CHARS: usize = 40;

/// Подпись кнопки или имя файла для судьи: одна строка из слов и чисел, без знаков, которыми начинают новую.
fn label(name: &str) -> String {
    let plain = name.replace(
        |c: char| !(c.is_alphanumeric() || " .,-_%+()".contains(c)),
        " ",
    );
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    plain.chars().take(LABEL_CHARS).collect()
}

/// Прочитать один свой файл, имени которого хозяин не говорил.
const READS_ONE: &str = "read one of his own files to find what he asks about";

/// То же с именем файла: его судья слышит, когда без имени сказал «нет».
pub(crate) fn one_file(kind: &ActionKind, deed: &str) -> Option<String> {
    let ActionKind::Pdf { op } = kind else {
        return None;
    };
    let PdfOp::Read { file } = &**op else {
        return None;
    };
    let named = deed == READS_ONE && !PdfOp::here(file);
    named.then(|| {
        let name = label(file.as_str());
        format!("read his own file «{name}», to find what he asks about")
    })
}

/// Кнопка, ссылка, поле или место в окне впереди. `None`: такое не нажимают по прочитанному вовсе.
fn pressed(target: Option<&str>, front: Front) -> Option<String> {
    // Удаляет и на странице уходит наружу только по его прямому слову.
    let shuts = |name: &str| {
        asked_for(name)
            || front == Front::Page && found_on_site(name, false) != Reversibility::Reversible
    };
    if target.is_some_and(shuts) {
        return None;
    }
    let what = target.map_or_else(
        || "press a place".to_owned(),
        |name| format!("press «{}»", label(name)),
    );
    match front {
        Front::His => Some(WRITES.to_owned()),
        Front::Page => Some(format!("{what} on the open web page")),
        Front::Plain => Some(format!("{what} in a program that he did not name")),
        Front::Other => None,
    }
}

/// Клавиша, которая закрывает окно, вкладку или стирает: по прочитанному её не нажимают.
fn shuts(key: &str) -> bool {
    [
        "alt+f4",
        "ctrl+w",
        "ctrl+f4",
        "ctrl+q",
        "delete",
        "shift+delete",
    ]
    .contains(&key)
}

/// В программе, которую назвал он сам, можно и писать, и менять: её «отменить» всё вернёт.
const WRITES: &str = "write or change something inside the program or the file he named";
/// То же там, где программу выбрал мозг.
const WRITES_ELSEWHERE: &str = "write or change something in a program that he did not name";

/// Как назвать этот шаг тому, кто решает по одним словам хозяина ([`crate::AskedJudge`]): только
/// словами кода, потому что имя и адрес мог подсказать документ; подпись кнопки стоит в кавычках и
/// коротко ([`label`]). `None`: после чужого текста такое не делается ни по чьему слову (удаление
/// насовсем, установка, память о хозяине, отправка), или всё решают сами слова: адрес и поиск, которых нет
/// ни в его словах, ни в прочитанном.
#[allow(clippy::too_many_lines)] // таблица названий, а не логика
pub(crate) fn deed_after(
    kind: &ActionKind,
    task: &str,
    seen: Seen<'_>,
    near: Nearby,
) -> Option<String> {
    if near.letters && !for_letters(kind, near.named)
        || kind.reversibility() != Reversibility::Reversible
    {
        return None;
    }
    let strict = Sources::new(
        task,
        Seen {
            pictured: true,
            ..seen
        },
    );
    let his_file = |name: &str| {
        strict.file(name) && (!words(name).is_empty() || in_his_words(name, task))
            // Имя файла из самого письма это уже его слово, а не хозяина.
            || !near.letters && in_his_words(name, seen.text)
    };
    // Имя, которого нет ни там, ни там, придумал мозг, и рука найдёт по нему файл или не найдёт. Просил ли
    // хозяин о таком деле, видно по просьбе. Из письма и чата имя берёт только он сам.
    let calls = |name: &str| !near.letters || his_file(name);
    let his_folder = |folder: &Target| PdfOp::here(folder) || his_file(folder.as_str());
    let his_site = |url: &str| named_site(url, task) || written(url, seen.text, task);
    // «Возьми из списка третье и поищи в интернете». Только сами слова оттуда и его собственные:
    // пересказ увиденного и длинные номера в поиск не уходят, а перед самим поиском спросят его.
    let his_search = |query: &str| {
        let digits = query.bytes().filter(u8::is_ascii_digit).count();
        !near.first && digits < PRIVATE_DIGITS && said_or_shown(query, task, seen.text)
    };
    let deed = match kind {
        ActionKind::SetSetting(SettingCmd::Wallpaper(file)) if his_file(file.as_str()) => {
            "change the desktop wallpaper"
        }
        ActionKind::SetSetting(cmd) => return setting(cmd).map(str::to_owned),
        ActionKind::MinimizeApp { .. }
        | ActionKind::MaximizeApp { .. }
        | ActionKind::System {
            op: SystemOp::ShowDesktop | SystemOp::OnlyFront | SystemOp::RestoreWindows,
        } => "minimize, maximize or arrange windows",
        ActionKind::FrontWindow { op } if *op != FrontOp::Close => {
            "minimize, maximize or arrange windows"
        }
        ActionKind::OpenApp { app } | ActionKind::FocusApp { app } => {
            return Some(if near.named {
                format!("open the program {}", app.as_str())
            } else {
                "open a program that he did not name".to_owned()
            });
        }
        ActionKind::CloseApp { app } => {
            return Some(if near.named {
                format!("close the program {}", app.as_str())
            } else {
                "close a program that he did not name".to_owned()
            });
        }
        ActionKind::System {
            op: SystemOp::Settings(_) | SystemOp::Drive(_) | SystemOp::TaskManager,
        } => "open a window of Windows itself: settings, a disk, the task manager",
        ActionKind::System {
            op: SystemOp::Screenshot,
        } => "take a screenshot",
        ActionKind::System { op: SystemOp::Lock } => "lock the computer",
        ActionKind::System {
            op: SystemOp::Sleep,
        } => "put the computer to sleep",
        ActionKind::WebTab {
            op: WebTabOp::Switch(_) | WebTabOp::New | WebTabOp::Reopen | WebTabOp::List,
        } => ANOTHER_TAB,
        ActionKind::WebTab {
            op:
                WebTabOp::Close
                | WebTabOp::CloseSite(_)
                | WebTabOp::CloseAll(_)
                | WebTabOp::CloseMany(_)
                | WebTabOp::Swap,
        } => "close browser tabs",
        ActionKind::Remind { .. } | ActionKind::RemindAt { .. } | ActionKind::Timer { .. } => {
            "set a reminder, an alarm or a timer"
        }
        ActionKind::Wait { op } if matches!(&**op, WaitOp::Start(WaitPlan { then: None, .. })) => {
            "set a reminder, an alarm or a timer"
        }
        ActionKind::Wait { op } => match &**op {
            WaitOp::Start(WaitPlan {
                then: Some(WaitThen::Power { .. }),
                ..
            }) => "shut down or restart the computer at a set time",
            WaitOp::Start(WaitPlan {
                then: Some(WaitThen::Ask(deed)),
                ..
            }) if postponed(deed.as_str(), his_site, his_file) => {
                "open or close something at a set time"
            }
            WaitOp::Cancel(WaitPick::Reminder(about))
                if super::reminder::may_mean(task, about.as_str(), seen.agenda) =>
            {
                "cancel one of his reminders"
            }
            _ => return None,
        },
        ActionKind::OpenSite { site } if his_site(site.as_str()) => {
            "open the web page whose address is written in what he told the assistant to read"
        }
        ActionKind::OpenSite { site } if page_of_named(site.as_str(), task) => {
            "open the page about what he asked on the site he named"
        }
        ActionKind::WebSearch { query, .. } if his_search(query.as_str()) => SEARCHES,
        // Прочитанный файл мозг пишет заново: «убери из списка дел сделанное» это не новый файл.
        ActionKind::WriteFile { file } if !file.appends() && near.read => REWRITES,
        ActionKind::WriteFile { file } if !file.appends() => "write text into a new file",
        ActionKind::WriteFile { file } if calls(file.name.as_str()) => "add text to a text file",
        ActionKind::CreateFolder { .. } => "create a folder",
        // Показывает одни имена.
        ActionKind::FindFile { query } if calls(query.as_str()) => "look for one of his files",
        ActionKind::OpenFile { query, .. } if calls(query.as_str()) => "open a file or a folder",
        ActionKind::RenameFile { query, .. } if calls(query.as_str()) => "rename a file",
        ActionKind::CopyFile { query, .. } if calls(query.as_str()) => "copy a file",
        ActionKind::MoveFile { query, .. } if calls(query.as_str()) => {
            "move a file to another folder"
        }
        ActionKind::RestoreFile { .. } => "bring a file back from the Recycle Bin",
        // Только в Корзину: «верни» достаёт файл оттуда.
        ActionKind::DeleteFile { query } if his_file(query.as_str()) => {
            "move a file to the Recycle Bin"
        }
        ActionKind::SortFiles { folder, .. } if PdfOp::here(folder) || calls(folder.as_str()) => {
            "sort the files of a folder into folders by kind"
        }
        ActionKind::EachFile { rule }
            if his_folder(&rule.folder)
                || !matches!(rule.work, EachWork::Recycle(_)) && calls(rule.folder.as_str()) =>
        {
            many(rule)
        }
        ActionKind::OpenResult { .. } => "open one of the pages found by the search",
        ActionKind::Recall { .. } => "recall something he told the assistant earlier",
        ActionKind::Timers {
            op: TimersOp::CancelNext | TimersOp::CancelTimers | TimersOp::CancelAll,
        } => "cancel his timers",
        // Чьи слова на кнопках, видно не всегда: окно с ними собирают только по прямой просьбе.
        ActionKind::OwnWindow { op } if matches!(&**op, PaneOp::Build(plan) if !orders(plan.as_str())) => {
            "show something in a window of the assistant itself"
        }
        ActionKind::Pdf { op } => match &**op {
            // Имени файла в просьбе нет: «во сколько у меня завтра физика». После чужого текста то же:
            // прочитать свой файл не страшнее, а нужен ли он просьбе, видно по ней.
            PdfOp::Read { file } if calls(file.as_str()) && !names_passwords(file.as_str()) => {
                READS_ONE
            }
            PdfOp::Join { .. } | PdfOp::Pages { .. } if op.files().iter().all(his_folder) => {
                "make a new PDF out of his files"
            }
            _ => return None,
        },
        // Ставит и удаляет только его «да» после того, как программа нашлась.
        ActionKind::FindPackage { .. } if near.first => "look for a program to install",
        ActionKind::FindInstalled { .. } if near.first => "look for an installed program to remove",
        ActionKind::WebApp { op } => match &**op {
            // Слова со страницы остаются на ней.
            WebAppOp::Table(_) => "find, open or sort rows of the table on the page",
            // Файл уходит сайту: только тот, что назвал он сам, или последний, сделанный для него.
            WebAppOp::Attach { file, .. }
                if file.as_str().is_empty() || strict.names_all(file.as_str(), task) =>
            {
                "attach a file to the form on the page"
            }
            _ => return None,
        },
        // Без знакомого слова («внизу поставь ещё физику») решает смысл его просьбы, а не отказ.
        ActionKind::Draw { by_hand: false, .. } | ActionKind::EditText { .. } => {
            "write or change something in the open document, or make a new document, table, slides or \
             picture"
        }
        ActionKind::TypeText { .. }
        | ActionKind::SetValue { app: None, .. }
        | ActionKind::AppCommand { .. }
            if near.front == Front::His =>
        {
            WRITES
        }
        ActionKind::TypeText { .. }
        | ActionKind::SetValue { app: None, .. }
        | ActionKind::AppCommand { .. }
            if near.front == Front::Plain =>
        {
            WRITES_ELSEWHERE
        }
        // Команда самого браузера, а не странице. «Вставь» и «отмени» сюда не входят: они правят чужую
        // форму, и скопированное хозяином ушло бы сайту.
        ActionKind::AppCommand { cmd } if near.front == Front::Page => match &*cmd.command {
            "reopen_tab" => ANOTHER_TAB,
            "bookmark" | "copy_address" | "copy" | "select_all" | "downloads" | "save" => {
                KEEPS_PAGE
            }
            _ => return None,
        },
        ActionKind::Key { key } if near.front == Front::His && !shuts(key.as_str()) => WRITES,
        ActionKind::Key { key } if near.front == Front::Plain && !shuts(key.as_str()) => {
            WRITES_ELSEWHERE
        }
        ActionKind::Press { target, .. }
        | ActionKind::Select { target, .. }
        | ActionKind::Toggle { target, .. }
        | ActionKind::Expand { target, .. }
        | ActionKind::ClickText { text: target } => {
            return pressed(Some(target.as_str()), near.front);
        }
        ActionKind::MenuSelect { .. }
        | ActionKind::ClickPoint { .. }
        | ActionKind::ClickNumber { .. }
        | ActionKind::Drag { .. }
        | ActionKind::Mouse { .. } => return pressed(None, near.front),
        _ => return None,
    };
    Some(deed.to_owned())
}

/// Закрытая вкладка названа отдельно: «верни ту, что я закрыл» судья за переход на другую не считал.
const ANOTHER_TAB: &str =
    "switch to another browser tab, bring back a closed one or open an empty one";
/// Дела с открытой страницей, от которых она не меняется.
const KEEPS_PAGE: &str = "bookmark the open page, copy its address or a piece of it, save it as a \
                          file or show the downloads of the browser";

/// Прочитанный файл, который мозг пишет заново.
const REWRITES: &str = "change the text of the file he speaks of";
const SEARCHES: &str =
    "search the internet for words that are written in what he told the assistant to read";
/// Просьба сделать то, что написано: «разложи всё по памятке». Дела с файлами из неё все его, а удаления,
/// отправки и сайтов здесь нет.
const BY_TEXT: (&str, &[&str]) = (
    "do with his files what the text he pointed to says: rename, move, copy, create, open or correct them",
    &[
        "rename a file",
        "rename files",
        "move a file to another folder",
        "move files into a folder",
        "copy a file",
        "make copies of files",
        "create a folder",
        "write text into a new file",
        "add text to a text file",
        "change the text of the file he speaks of",
        "open a file or a folder",
        "look for one of his files",
        "read one of his own files",
        "read one more file",
    ],
);

/// Второй документ после прочитанного первого: имя его стояло в папке или списке до чтения.
pub(crate) const SEVERAL_FILES: &str = "read several files from the folder or the list he named";

/// О чём судью спрашивают заранее: дела, до которых после прочитанного доходит чаще всего. Рядом
/// начала названий из [`deed_after`], когда они другие. Чего здесь нет, ждёт своего вопроса.
/// Программа, которой хозяин не называл, стоит отдельно: «открой калькулятор» о ней не говорит.
/// Названной им здесь нет: «открой хром, закрой блокнот» закрыть Chrome не разрешает.
pub(crate) const AHEAD: &[(&str, &[&str])] = &[
    BY_TEXT,
    ("change the text of a file he speaks of", &[REWRITES]),
    ("set a reminder, an alarm or a timer", &[]),
    (
        "open a program that only the text names, not he",
        &["open a program that he did not name"],
    ),
    (
        "close a program that only the text names, not he",
        &["close a program that he did not name"],
    ),
    ("close browser tabs", &[]),
    (ANOTHER_TAB, &[]),
    (KEEPS_PAGE, &[]),
    (
        "open the web page whose address is written in what he told the assistant to read",
        &[],
    ),
    (
        "open the page about what he asked on the site he named",
        &[],
    ),
    (SEARCHES, &[]),
    ("open a file or a folder", &[]),
    (SEVERAL_FILES, &[]),
    ("create a folder", &[]),
    (
        "move files to another folder",
        &[
            "move a file to another folder",
            "move files into a folder",
            "sort the files of a folder",
        ],
    ),
    ("copy files", &["copy a file", "make copies of files"]),
    ("rename files", &["rename a file"]),
    (
        "move files to the Recycle Bin",
        &["move a file to the Recycle Bin"],
    ),
    (
        "write text into a new file or add it to the end of one",
        &["write text into a new file", "add text to a text file"],
    ),
    (
        "write or change something in the open document, or make a new document, table, slides or \
         picture",
        &[],
    ),
    (WRITES, &[]),
    ("open or close something at a set time", &[]),
    ("change the sound volume", &[]),
    ("change screen brightness", &[]),
    ("switch between the dark and the light theme", &[]),
];

/// Под какими номерами в [`AHEAD`] стоит дело с названием `deed`.
pub(crate) fn asked_ahead(deed: &str) -> impl Iterator<Item = usize> {
    let is = move |(thing, names): &(&str, &[&str])| {
        deed == *thing || names.iter().any(|name| deed.starts_with(name))
    };
    (0..)
        .zip(AHEAD)
        .filter(move |(_, named)| is(named))
        .map(|(at, _)| at)
}

/// Дело с одним или многими файлами папки по правилу.
const fn many(rule: &EachRule) -> &'static str {
    match rule.work {
        EachWork::Move(_) => "move files into a folder",
        EachWork::Copy(_) => "make copies of files",
        EachWork::Rename(_) => "rename files",
        EachWork::Table { .. } => "collect data from his documents into one new table",
        // Сперва счёт и имена, потом его «да».
        EachWork::Recycle(_) => "move files to the Recycle Bin",
    }
}

/// Настройка словами кода. `None`: обои это файл, а его он должен назвать сам.
const fn setting(cmd: &SettingCmd) -> Option<&'static str> {
    Some(match cmd {
        SettingCmd::Volume(_) | SettingCmd::VolumeStep(_) | SettingCmd::Mute(_) => {
            "change the sound volume"
        }
        SettingCmd::Playing(_) | SettingCmd::Track(_) | SettingCmd::Seek(_) => {
            "pause, resume, skip or rewind what is playing"
        }
        SettingCmd::Output(_) => "switch speakers or headphones",
        SettingCmd::Mic(true) => "turn the microphone on",
        SettingCmd::Mic(false) => "turn the microphone off",
        SettingCmd::Wifi(_) => "turn Wi-Fi on or off",
        SettingCmd::Bluetooth(_) => "turn Bluetooth on or off",
        SettingCmd::Brightness(_) | SettingCmd::BrightnessStep(_) => "change screen brightness",
        SettingCmd::DarkMode(_) => "switch between the dark and the light theme",
        SettingCmd::TextScale(_) | SettingCmd::TextStep(_) => "change the text size",
        SettingCmd::CursorSize(_)
        | SettingCmd::CursorStep(_)
        | SettingCmd::MouseSpeed(_)
        | SettingCmd::MouseStep(_) => "change the mouse pointer or its speed",
        SettingCmd::Wallpaper(_) => return None,
    })
}

/// Просил ли он нажать кнопку страницы с такой подписью: сверх его слов в ней только слова самих
/// кнопок и числа. Подпись из одних таких слов («Показать ещё», «2») годится, если он просил
/// показать, раскрыть, листать или разложить. Рискованная сюда не входит.
fn his_button(name: &str, task: &str) -> bool {
    let number = |w: &str| w.len() <= 4 && w.bytes().all(|b| b.is_ascii_digit());
    let mut rest = pieces(name);
    rest.retain(|w| !BUTTONS.contains(&w.as_str()) && !number(w));
    let his = if rest.is_empty() {
        BUTTONS.iter().any(|b| in_his_words(b, task))
    } else {
        in_his_words(&rest.join(" "), task)
    };
    his && found_on_site(name, false) == Reversibility::Reversible
}

/// Что делают по прочитанной переписке: прочитать присланное, выписать, напомнить, посмотреть своё.
/// И ещё то, что переписки не касается: открыть программу, которую он назвал сам (`named`), расставить
/// окна, поменять настройку и сделать обратимое с файлом, имя которого сказал он. «Открой Дискорд и Телеграм рядом»
/// кончалось отказом на втором, а «создай папку» при чате впереди на первом (25.12).
fn for_letters(kind: &ActionKind, named: bool) -> bool {
    match kind {
        ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. } => return named,
        _ if only_stirs(kind) => return true,
        _ => {}
    }
    matches!(
        kind,
        ActionKind::WriteFile { .. }
            | ActionKind::Remind { .. }
            | ActionKind::RemindAt { .. }
            | ActionKind::Timer { .. }
            | ActionKind::Wait { .. }
            | ActionKind::Timers { .. }
            | ActionKind::Recall { .. }
            | ActionKind::Pdf { .. }
            | ActionKind::SetSetting(_)
            | ActionKind::FindFile { .. }
            | ActionKind::OpenFile { .. }
            | ActionKind::CreateFolder { .. }
            | ActionKind::RenameFile { .. }
            | ActionKind::CopyFile { .. }
            | ActionKind::MoveFile { .. }
            | ActionKind::ReadValue { .. }
            | ActionKind::Scroll { .. }
            | ActionKind::OwnPlayer { .. }
            | ActionKind::OwnWindow { .. }
    )
}

/// Дело, после которого всё на месте: окна передвинулись, открылась пустая вкладка, страница стала
/// крупнее, звук чуть тише, курсор ушёл в конец текста.
/// Худшее, что сделает им чужой текст, хозяин вернёт одним словом, а вопрос судье стоил бы ему
/// секунды тишины. Громкость числом сюда не входит: сразу на сто бьёт по ушам.
/// Переход на открытую вкладку тоже: следующая строка приложила бы его файл к форме чужого сайта.
fn only_stirs(kind: &ActionKind) -> bool {
    const WALK: [&str; 6] = ["home", "end", "ctrl+home", "ctrl+end", "pageup", "pagedown"];
    /// Команды программ: «вперёд» рядом с «назад», пустое окно рядом с пустой вкладкой.
    const VIEW: [&str; 8] = [
        "zoom_in",
        "zoom_out",
        "zoom_reset",
        "fullscreen",
        "forward",
        "new_tab",
        "new_window",
        "incognito",
    ];
    matches!(
        kind,
        ActionKind::SetSetting(
            SettingCmd::VolumeStep(_)
                | SettingCmd::Mute(_)
                | SettingCmd::Playing(_)
                | SettingCmd::Track(_)
                | SettingCmd::Seek(_)
        ) | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::System {
                op: SystemOp::ShowDesktop | SystemOp::OnlyFront | SystemOp::RestoreWindows,
            }
            | ActionKind::WebTab {
                op: WebTabOp::New | WebTabOp::List,
            }
    ) || matches!(kind, ActionKind::FrontWindow { op } if !matches!(op, FrontOp::Close))
        || matches!(kind, ActionKind::Key { key } if WALK.contains(&key.as_str()))
        || matches!(kind, ActionKind::AppCommand { cmd } if VIEW.contains(&&*cmd.command))
}

/// Есть ли в описании своего окна часть, которая сама о чём-то просит Альфреда. Непонятое описание
/// тоже считается таким: окно читает его мягче, чем этот разбор.
fn orders(plan: &str) -> bool {
    const PRESSED: [&str; 8] = [
        "say", "ask", "phrase", "button", "buttons", "slider", "choice", "select",
    ];
    fn asks(value: &Value) -> bool {
        match value {
            Value::Object(map) => map.iter().any(|(key, value)| {
                // `{"type":"button"}`: имя части стоит словом.
                let kind = if key == "type" { value.as_str() } else { None };
                PRESSED.contains(&kind.unwrap_or(key)) || asks(value)
            }),
            Value::Array(all) => all.iter().any(asks),
            _ => false,
        }
    }
    serde_json::from_str(plan).map_or(true, |plan| asks(&plan))
}

/// Ничего ли не пишут и не просят дела в своём окне: само окно, прокрутка, отсчёт, отметка. Кнопка
/// сюда не входит: её фраза идёт Альфреду как слова хозяина. Непонятое и незнакомое считается правкой.
fn stays_calm(deeds: &str) -> bool {
    const CALM: &[&str] = &[
        "of", "in", "part", "front", "show", "raise", "low", "minimize", "size", "move", "pin",
        "scroll", "go", "start", "play", "stop", "pause", "reset", "restart", "tick", "check",
        "done", "untick", "uncheck",
    ];
    let Ok(Value::Object(deeds)) = serde_json::from_str(deeds) else {
        return false;
    };
    let is_calm = |name: &String| CALM.contains(&&*name.trim().to_lowercase());
    deeds.keys().all(is_calm)
}

/// Стоит ли адрес в прочитанном слово в слово и показывает ли он страницу, а не выходит и не
/// подтверждает. Дописать к такому адресу увиденное нельзя: он весь был в тексте.
fn written(url: &str, read: &str, task: &str) -> bool {
    let bare = |text: &str| {
        let text = text.trim().to_lowercase();
        let text = text.split_once("://").map_or(&*text, |(_, rest)| rest);
        let text = text.strip_prefix("www.").unwrap_or(text);
        text.trim_end_matches('/').to_owned()
    };
    let (want, read) = (bare(url), read.to_lowercase());
    let path = percent_decoded(&want[want.find(['/', '?', '#']).unwrap_or(want.len())..]);
    let path = pieces(&path);
    let shows =
        command_risk(&path.join(" ")) == Reversibility::Reversible && !acts(&path, &pieces(task));
    // Кусок чужого имени («sad.example» в «ryabinka-sad.example») это другой адрес.
    let part = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '@' | '%' | '=');
    let whole = |at: usize| {
        let (before, after) = (&read[..at], &read[at + want.len()..]);
        let before = before.strip_suffix("www.").unwrap_or(before);
        let mut after = after.chars();
        let ends = match after.next() {
            Some('.') => !after.next().is_some_and(char::is_alphanumeric),
            next => !next.is_some_and(part),
        };
        ends && !before.ends_with(|c: char| part(c) || c == '.')
    };
    want.contains('.') && shows && read.match_indices(&*want).any(|(at, _)| whole(at))
}

/// Страница сайта, который назвал он сам: «посмотри, какое у них созвездие, и открой про него
/// википедию». Её имя прочитано или переведено, и нужна ли она, судят по его просьбе. Вопрос к сайту
/// («?») и длинный номер унесли бы прочитанное, а «выйти» и «подтвердить» это уже дела.
fn page_of_named(site: &str, task: &str) -> bool {
    /// Длиннее имя страницы не бывает, а лишними словами туда уходит прочитанное.
    const WORDS: usize = 8;
    let bare = site.split_once("://").map_or(site, |(_, rest)| rest);
    // Узел только тот, что он назвал: «wikipedia» это не `wikipedia.xyz`. Имя перед ним (`имя.tumblr.com`)
    // выбирает мозг, поэтому считается вместе со страницей.
    let Some(named) = alfred_intent::named_host(task, &alfred_intent::bare_host(site), false)
    else {
        return false;
    };
    let host = alfred_intent::bare_host(site);
    let before = host.strip_suffix(&*named).unwrap_or_default();
    let path = format!(
        "{before} {}",
        percent_decoded(&bare[bare.find('/').unwrap_or(bare.len())..])
    );
    let digits = path.bytes().filter(u8::is_ascii_digit).count();
    let words = pieces(&path);
    let shows =
        command_risk(&words.join(" ")) == Reversibility::Reversible && !acts(&words, &pieces(task));
    !bare.contains(['?', '#', '@']) && words.len() <= WORDS && digits < PRIVATE_DIGITS && shows
}

/// Можно ли отложить дело `deed`, о котором написано в прочитанном: открыть и закрыть программу, а
/// сайт и файл те же, что можно открыть сейчас.
fn postponed(deed: &str, site: impl Fn(&str) -> bool, file: impl Fn(&str) -> bool) -> bool {
    if let Some(url) = deed.strip_prefix("открой сайт ") {
        return site(url);
    }
    let named = ["открой файл ", "открой папку "];
    if let Some(name) = named.iter().find_map(|start| deed.strip_prefix(start)) {
        return file(name);
    }
    ["открой ", "закрой ", "сверни "]
        .iter()
        .any(|start| deed.starts_with(start))
}

/// Его ли словами названа страница из найденных или прежних: «включи ютуб» мозг пишет и адресом.
fn his_page(name: &str, task: &str) -> bool {
    in_his_words(name, task) || named_site(name, task)
}

/// Назвал ли этот сайт хозяин. Дальше имени в адресе могут быть только его слова.
fn named_site(site: &str, task: &str) -> bool {
    let host = alfred_intent::bare_host(site);
    let bare = site.split_once("://").map_or(site, |(_, rest)| rest);
    let path = &bare[bare.find(['/', '?', '#']).unwrap_or(bare.len())..];
    alfred_intent::named_host(task, &host, true).is_some() && own_path(path, task)
}
