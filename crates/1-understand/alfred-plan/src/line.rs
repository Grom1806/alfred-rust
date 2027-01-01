//! Разбор одной строки плана.

use alfred_domain::{
    ActionKind, AppCmd, AppId, DRAG_POINTS, FrontOp, PlanKey, Seek, SettingCmd, SheetPoint, Target,
    TextEdit, ValueSpec, WebScroll,
};
use alfred_intent::AppCatalog;

use crate::own::OwnSkill;
use crate::talk::TalkLine;

/// Одна строка плана после разбора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanLine {
    /// `open|close|minimize|maximize|focus <app>`: действие над известной программой.
    Act(ActionKind),
    /// `press <name> [@ <app>]`, `type <text>`, `menu <a> > <b> [@ <app>]`: руки внутри программ.
    /// Текст в действии оборачивается в `Target`: в журнал он не попадает.
    /// `set dark on|off`, `set volume N`, `undo`: системные настройки и «верни как было».
    /// `player open|play|close`: свой плеер Альфреда.
    /// `site`, `search`, `read`, `back`, `scroll`, `click`: Chrome; `find_file`, `open_file`, `open_folder`,
    /// `copy_file`, `move_file`, `rename_file`, `delete_file`, `sort_files`, `new_files`, `folder_size`,
    /// `read_file`, `pdf_join`, `pdf_pages`: файлы; `remember`, `recall`, `forget`: память;
    /// `remind`, `timer`: дела. Тексты оборачиваются в `Target`.
    /// `say <text>`: слова хозяину.
    Say(Box<str>),
    /// `look [слова]`: остановиться и получить свежий экран до следующих шагов; слова говорят,
    /// что на нём искать (пусто - всё окно).
    Look(Box<str>),
    /// `wait <секунды>`: подождать программу, от 1 до [`MAX_WAIT_SECS`].
    Wait(u8),
    /// `show <вопрос>`: рассказать об этом с живой картиной должен рассказчик ([`crate::show`]).
    Show(Box<str>),
    /// `talk on|off|act`: хозяин хочет поговорить с самим Альфредом ([`crate::talk`]).
    Talk(TalkLine),
    /// `own <умение>`: то, что делает сам код, просят своими словами ([`crate::own`]).
    Own(OwnSkill),
    /// `need <что должно найтись>`: доказательство, что дело сделано; код сверяет его на `done`.
    Need(Box<str>),
    /// `done`: план закончен.
    Done,
    /// Всё остальное, включая неизвестную программу. Исполняется как ничто.
    Unknown,
}

/// Дольше этого одна строка `wait` не ждёт.
pub const MAX_WAIT_SECS: u8 = 10;

/// Слова команд этого файла и рисунка.
const WORDS: [&str; 27] = [
    "open", "close", "minimize", "maximize", "focus", "window", "cmd", "type", "key", "press",
    "menu", "toggle", "select", "expand", "collapse", "set", "drag", "undo", "draw", "wait",
    "overlong", "untyped", "show", "talk", "own", "player", "replace",
];

/// Слова всех команд, потеря которых это потерянный шаг.
pub(crate) fn words() -> impl Iterator<Item = &'static str> {
    WORDS.iter().chain(crate::world::WORDS).copied()
}

/// Начинается ли строка словом команды, настоящей или придуманной («`right_click` Файл»):
/// неразобранная такая строка это потерянный шаг, а не болтовня вокруг плана («Вот план:»).
#[must_use]
pub fn is_command(line: &str) -> bool {
    let line = line.trim();
    let (word, _) = split_word(line);
    !is_speech(line)
        && (words().any(|w| word.eq_ignore_ascii_case(w)) || crate::notation::invented(word))
}

/// «Open the dialog, then press Save.»: предложение с большой буквы и точкой это речь.
pub(crate) fn is_speech(line: &str) -> bool {
    line.starts_with(char::is_uppercase) && line.ends_with(['.', '…', ':', '!'])
}

/// Рассуждает ли мозг вслух: «Third Saturday of January is the 16th.» Сказано, что есть, а не что
/// сделать, и пропасть вместе с такой строкой нечему. «Activate Notepad.» это потерянный шаг: текст
/// после него лёг бы в другое окно. Русское предложение и всё, где названо дело или сам
/// говорящий («Let me open Notepad.»), это возможный потерянный шаг.
#[must_use]
pub fn thinks_aloud(line: &str) -> bool {
    /// О себе и о том, что будет дальше.
    const PLANS: [&str; 14] = [
        "i", "let", "we", "now", "then", "next", "bring", "going", "screen", "make", "need",
        "needs", "should", "must",
    ];
    /// Чем говорят о том, что есть.
    const STATES: [&str; 6] = ["is", "are", "was", "were", "has", "have"];
    let line = line.trim();
    let said: Vec<String> = line
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let deed = |w: &String| {
        PLANS.contains(&&**w)
            || words().any(|c| c == w)
            || w.strip_suffix("ing")
                .is_some_and(|w| words().any(|c| c == w))
            || crate::notation::ACTS.contains(&&**w)
    };
    is_speech(line)
        && line.starts_with(|c: char| c.is_ascii_uppercase())
        && said.iter().any(|w| STATES.contains(&&**w))
        && !said.iter().any(deed)
}

/// Первое слово строки и остаток без пробелов в начале.
pub(crate) fn split_word(line: &str) -> (&str, &str) {
    line.split_once(char::is_whitespace)
        .map_or((line, ""), |(word, rest)| (word, rest.trim_start()))
}

/// Программа, которую назвала команда `word` (для хвоста после `@` слово пустое). Открыть и
/// вывести вперёд можно и по догадке, закрыть, свернуть или изменить только по самому имени.
#[must_use]
pub fn app_for(word: &str, name: &str, catalog: &AppCatalog) -> Option<AppId> {
    if ["open", "focus"]
        .iter()
        .any(|w| word.eq_ignore_ascii_case(w))
    {
        catalog.named(name)
    } else {
        catalog.surely(name)
    }
}

/// Разобрать строку ровно по протоколу; ту же команду в другой записи переписывает до этого
/// [`crate::plain_line`]. Слова команд ASCII, регистр не важен; свободный текст модели становится
/// `Say` только с приставкой `say `.
pub fn parse_line(line: &str, catalog: &AppCatalog) -> PlanLine {
    let (word, rest) = split_word(line.trim());
    if let Some(line) = crate::picture::picture_line(word, rest) {
        return line;
    }
    if word.eq_ignore_ascii_case("minimize") && rest.eq_ignore_ascii_case("all") {
        let op = alfred_domain::SystemOp::ShowDesktop;
        return PlanLine::Act(ActionKind::System { op });
    }
    let make: Option<fn(AppId) -> ActionKind> = if word.eq_ignore_ascii_case("open") {
        Some(|app| ActionKind::OpenApp { app })
    } else if word.eq_ignore_ascii_case("close") {
        Some(|app| ActionKind::CloseApp { app })
    } else if word.eq_ignore_ascii_case("minimize") {
        Some(|app| ActionKind::MinimizeApp { app })
    } else if word.eq_ignore_ascii_case("maximize") {
        Some(|app| ActionKind::MaximizeApp { app })
    } else if word.eq_ignore_ascii_case("focus") {
        Some(|app| ActionKind::FocusApp { app })
    } else {
        None
    };
    if let Some(make) = make {
        return app_for(word, rest, catalog)
            .map_or(PlanLine::Unknown, |app| PlanLine::Act(make(app)));
    }
    if word.eq_ignore_ascii_case("window") {
        return window_line(rest);
    }
    if word.eq_ignore_ascii_case("cmd") {
        return app_command_line(rest);
    }
    if let Some(line) = hands_line(word, rest, catalog) {
        return line;
    }
    if let Some(line) = settings_line(word, rest) {
        return line;
    }
    if let Some(line) = crate::world::world_line(word, rest) {
        return line;
    }
    if let Some(line) = crate::own_player::player_line(word, rest) {
        return line;
    }
    if let Some(line) = crate::draw::draw_line(word, rest, catalog) {
        return line;
    }
    if word.eq_ignore_ascii_case("say") && !rest.is_empty() {
        return PlanLine::Say(rest.into());
    }
    if word.eq_ignore_ascii_case("show") && !rest.is_empty() {
        return PlanLine::Show(rest.into());
    }
    if word.eq_ignore_ascii_case("talk") {
        return TalkLine::read(rest).map_or(PlanLine::Unknown, PlanLine::Talk);
    }
    if word.eq_ignore_ascii_case("own") {
        return OwnSkill::read(rest).map_or(PlanLine::Unknown, PlanLine::Own);
    }
    if word.eq_ignore_ascii_case("look") {
        return PlanLine::Look(rest.into());
    }
    if word.eq_ignore_ascii_case("wait") {
        let secs = rest.trim_end_matches('s').trim().parse::<u8>();
        return secs.map_or(PlanLine::Unknown, |s| {
            PlanLine::Wait(s.clamp(1, MAX_WAIT_SECS))
        });
    }
    if word.eq_ignore_ascii_case("need") && !rest.is_empty() {
        return PlanLine::Need(rest.into());
    }
    if word.eq_ignore_ascii_case("done") && rest.is_empty() {
        return PlanLine::Done;
    }
    // Слово `own` мозг иногда забывает: `voice softer`. Других команд с такими словами нет.
    OwnSkill::read(line).map_or(PlanLine::Unknown, PlanLine::Own)
}

/// `cmd [<программа>] <команда> [<аргумент>]`: команда из пакета программы. Программа — ключ
/// пакета, одно из его слов (`vscode`, `premiere`) или имя её файла (`chrome`); без неё команда идёт
/// окну впереди.
/// Имя команды ASCII без пробелов; аргумент — остаток строки.
fn app_command_line(rest: &str) -> PlanLine {
    let book = alfred_app_commands::builtin();
    let learned = alfred_app_commands::learned();
    let (first, tail) = rest
        .split_once(char::is_whitespace)
        .map_or((rest, ""), |(w, t)| (w, t.trim_start()));
    let named = book
        .by_app(&first.to_lowercase())
        .or_else(|| book.by_alias(first))
        .map(|p| p.app.clone())
        .or_else(|| learned.app_by_word(first))
        .or_else(|| {
            // «cmd notepad undo»: у программы своего пакета нет, а команда общая для всех. «cmd chrome
            // new_tab»: пакет общий для браузеров, а мозг пишет ту программу, что видит на экране.
            let generic = book.generic()?;
            let id = tail.split_whitespace().next()?;
            let pack = book.by_exe(&format!("{first}.exe")).unwrap_or(generic);
            (generic.command(first).is_none() && pack.command(id).is_some())
                .then(|| first.to_lowercase().into())
        });
    let (app, command, arg) = match named {
        // Название программы без команды после него — пустая строка.
        Some(app) => {
            let (cmd, arg) = tail
                .split_once(char::is_whitespace)
                .map_or((tail, ""), |(c, a)| (c, a.trim()));
            (Some(app), cmd, arg)
        }
        None => (None, first, tail.trim()),
    };
    let command = command.to_ascii_lowercase();
    let valid = !command.is_empty()
        && command.len() <= 40
        && command
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if !valid || arg.chars().count() > 200 {
        return PlanLine::Unknown;
    }
    let risk = learned.risk(app.as_deref(), &command);
    PlanLine::Act(ActionKind::AppCommand {
        cmd: Box::new(AppCmd {
            risk,
            app,
            command: command.into(),
            arg: (!arg.is_empty()).then(|| Target::new(arg)),
        }),
    })
}

/// `window left|right|restore|main_screen|second_screen|other_screen`: место окна впереди.
/// `maximize` и `minimize` мозг пишет и здесь, хотя в протоколе у них своя строка с программой.
/// Остальное после `window` о своих окнах Альфреда.
fn window_line(rest: &str) -> PlanLine {
    const PLACES: [(&str, FrontOp); 8] = [
        ("maximize", FrontOp::Maximize),
        ("minimize", FrontOp::Minimize),
        ("left", FrontOp::Left),
        ("right", FrontOp::Right),
        ("restore", FrontOp::Restore),
        ("other_screen", FrontOp::OtherScreen),
        ("main_screen", FrontOp::MainScreen),
        ("second_screen", FrontOp::SecondScreen),
    ];
    PLACES
        .iter()
        .find(|(name, _)| rest.eq_ignore_ascii_case(name))
        .map_or_else(
            || crate::own_window::own_window_line(rest),
            |&(_, op)| PlanLine::Act(ActionKind::FrontWindow { op }),
        )
}

/// Доля от 0 до 100.
fn percent(value: &str) -> Option<u8> {
    value.parse().ok().filter(|v| *v <= 100)
}

/// Строки настроек: `set dark on|off`, `set volume|brightness 0..=100|up|down`, `set player …`, `undo`. `None` — слово не из них;
/// лишние или неверные аргументы дают `Unknown`: лучше ничего не менять, чем угадывать.
fn settings_line(word: &str, rest: &str) -> Option<PlanLine> {
    if word.eq_ignore_ascii_case("undo") {
        return Some(if rest.is_empty() {
            PlanLine::Act(ActionKind::UndoLast)
        } else {
            PlanLine::Unknown
        });
    }
    if !word.eq_ignore_ascii_case("set") {
        return None;
    }
    let mut args = rest.split_whitespace();
    let cmd = match (args.next(), args.next(), args.next()) {
        (Some(what), Some(value), None) if what.eq_ignore_ascii_case("dark") => {
            if value.eq_ignore_ascii_case("on") {
                Some(SettingCmd::DarkMode(true))
            } else if value.eq_ignore_ascii_case("off") {
                Some(SettingCmd::DarkMode(false))
            } else {
                None
            }
        }
        (Some(what), Some(value), None) if what.eq_ignore_ascii_case("volume") => match value {
            "up" => Some(SettingCmd::VolumeStep(alfred_domain::VOLUME_STEP)),
            "down" => Some(SettingCmd::VolumeStep(-alfred_domain::VOLUME_STEP)),
            _ => percent(value).map(SettingCmd::Volume),
        },
        (Some(what), Some(value), None) if what.eq_ignore_ascii_case("brightness") => match value {
            "up" => Some(SettingCmd::BrightnessStep(alfred_domain::BRIGHTNESS_STEP)),
            "down" => Some(SettingCmd::BrightnessStep(-alfred_domain::BRIGHTNESS_STEP)),
            _ => percent(value).map(SettingCmd::Brightness),
        },
        (Some(what), Some(value), None) if what.eq_ignore_ascii_case("player") => {
            player_line(value)
        }
        _ => None,
    };
    Some(cmd.map_or(PlanLine::Unknown, |c| {
        PlanLine::Act(ActionKind::SetSetting(c))
    }))
}

/// `set player pause|play|next|prev|+30|-30|90`: то, что играет у хозяина. Секунды со знаком
/// отсчитываются от нынешнего места, без знака от начала.
fn player_line(value: &str) -> Option<SettingCmd> {
    Some(match value {
        "pause" => SettingCmd::Playing(false),
        "play" => SettingCmd::Playing(true),
        "next" => SettingCmd::Track(true),
        "prev" => SettingCmd::Track(false),
        _ if value.starts_with(['+', '-']) => SettingCmd::Seek(Seek::By(value.parse().ok()?)),
        _ => SettingCmd::Seek(Seek::To(value.parse().ok()?)),
    })
}

/// `replace [line] [#N] слова => новое`: пусто после `=>` убирает кусок. Без самого `=>` строка
/// непонятна: оборванный ответ не должен ничего стирать.
fn replace_line(rest: &str) -> PlanLine {
    let Some((place, with)) = rest.split_once("=>") else {
        return PlanLine::Unknown;
    };
    let (word, after) = split_word(place.trim());
    let line = word.eq_ignore_ascii_case("line") && !after.trim().is_empty();
    let place = if line { after.trim() } else { place.trim() };
    let (word, after) = split_word(place);
    let nth = word.strip_prefix('#').and_then(|n| n.parse().ok());
    let find = if nth.is_some() { after.trim() } else { place };
    if find.is_empty() || nth == Some(0) {
        return PlanLine::Unknown;
    }
    PlanLine::Act(ActionKind::EditText {
        edit: Box::new(TextEdit {
            // «Соедини эти строчки»: кусок бывает и через новую строку.
            find: Target::new(&crate::several::real_lines(find, false)),
            with: Target::new(&crate::several::real_lines(with.trim(), false)),
            line,
            nth,
        }),
    })
}

/// `type >> текст`: новыми строками в конец открытого текста. Сам перевод строки ставит рука.
fn add_line(text: &str) -> PlanLine {
    let text = crate::several::real_lines(text.trim(), false);
    let text = text.trim_matches('\n');
    if text.trim().is_empty() {
        return PlanLine::Unknown;
    }
    PlanLine::Act(ActionKind::EditText {
        edit: Box::new(TextEdit::at_the_end(text)),
    })
}

/// Строки рук. `None` — слово не из них. Пустой текст или неизвестная программа после `@` — `Unknown`:
/// при сомнении лучше ничего не делать, чем нажать в окне впереди.
fn hands_line(word: &str, rest: &str, catalog: &AppCatalog) -> Option<PlanLine> {
    let is = |w: &str| word.eq_ignore_ascii_case(w);
    if is("type") {
        let text = rest.trim();
        if let (">>", added) = split_word(text) {
            return Some(add_line(added));
        }
        return Some(if text.is_empty() {
            PlanLine::Unknown
        } else {
            PlanLine::Act(ActionKind::TypeText {
                text: Target::new(&crate::several::real_lines(text, false)),
            })
        });
    }
    if is("replace") {
        return Some(replace_line(rest));
    }
    if is("key") {
        return Some(PlanKey::new(rest).map_or(PlanLine::Unknown, |key| {
            PlanLine::Act(ActionKind::Key { key })
        }));
    }
    if let Some(line) = element_line(word, rest, catalog) {
        return Some(line);
    }
    if !is("press") && !is("menu") {
        return None;
    }
    // «press ctrl+b», «press F12»: это о клавишах, кнопок с такими именами нет.
    if is("press")
        && let Some(key) = PlanKey::new(rest).filter(|k| k.is_shortcut())
    {
        return Some(PlanLine::Act(ActionKind::Key { key }));
    }
    // Программа после последнего « @ »: имя элемента может содержать собаку, программа — нет.
    let (body, app) = match rest.rsplit_once(" @ ") {
        Some((body, app)) => match catalog.surely(app) {
            Some(app) => (body, Some(app)),
            None => return Some(PlanLine::Unknown),
        },
        None => (rest, None),
    };
    let body = body.trim();
    if body.is_empty() || body.starts_with('@') {
        return Some(PlanLine::Unknown);
    }
    Some(PlanLine::Act(if is("press") {
        ActionKind::Press {
            app,
            target: Target::new(body),
        }
    } else {
        ActionKind::MenuSelect {
            app,
            path: Target::new(body),
        }
    }))
}

/// Отделить хвост « @ <программа>». Нет хвоста — программы нет; неизвестная программа — `Err`.
fn split_app<'a>(rest: &'a str, catalog: &AppCatalog) -> Result<(&'a str, Option<AppId>), ()> {
    match rest.rsplit_once(" @ ") {
        Some((body, app)) => catalog.surely(app).map(|a| (body, Some(a))).ok_or(()),
        None => Ok((rest, None)),
    }
}

/// Строки универсальных рук: `toggle`, `select`, `expand`, `collapse`, `set <имя> = <текст>`,
/// `read <имя>`, `scroll <куда> <имя>`. `None` — слово не из них (или `read`/`scroll`, которые
/// без имени и без программы относятся к Chrome и разбираются в `world`).
fn element_line(word: &str, rest: &str, catalog: &AppCatalog) -> Option<PlanLine> {
    let w = word.to_ascii_lowercase();
    let act = |kind| Some(PlanLine::Act(kind));
    match w.as_str() {
        "set" if rest.contains(" = ") => {
            // Хвост « @ программа» берётся, только если программа известна: иначе это часть текста.
            let (body, app) = match split_app(rest, catalog) {
                Ok((b, Some(a))) if b.contains(" = ") => (b, Some(a)),
                _ => (rest, None),
            };
            let (name, text) = body.split_once(" = ")?;
            let (name, text) = (name.trim(), text.trim());
            if name.is_empty() || text.is_empty() {
                return Some(PlanLine::Unknown);
            }
            act(ActionKind::SetValue {
                app,
                spec: Box::new(ValueSpec {
                    target: Target::new(name),
                    text: Target::new(text),
                }),
            })
        }
        "toggle" | "select" | "expand" | "collapse" | "read" => {
            if w == "read" && rest.trim().is_empty() {
                return None;
            }
            let Ok((body, app)) = split_app(rest, catalog) else {
                return Some(PlanLine::Unknown);
            };
            let mut body = body.trim();
            let mut on = None;
            if w == "toggle"
                && let Some((name, state)) = body.rsplit_once(" = ")
            {
                on = match state.trim().to_ascii_lowercase().as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => return Some(PlanLine::Unknown),
                };
                body = name.trim();
            }
            if body.is_empty() || body.starts_with('@') {
                return Some(PlanLine::Unknown);
            }
            let target = Target::new(body);
            act(match w.as_str() {
                "toggle" => ActionKind::Toggle { app, target, on },
                "select" => ActionKind::Select { app, target },
                "read" => ActionKind::ReadValue { app, target },
                _ => ActionKind::Expand {
                    app,
                    target,
                    open: w == "expand",
                },
            })
        }
        "drag" => {
            let Ok((body, app)) = split_app(rest, catalog) else {
                return Some(PlanLine::Unknown);
            };
            sheet_path(body).map_or(Some(PlanLine::Unknown), |path| {
                act(ActionKind::Drag { app, path })
            })
        }
        "scroll" => {
            let Ok((body, app)) = split_app(rest, catalog) else {
                return Some(PlanLine::Unknown);
            };
            let body = body.trim();
            let (dir_word, name) = body
                .split_once(char::is_whitespace)
                .map_or((body, ""), |(d, n)| (d, n.trim()));
            // Без имени и без программы это прокрутка страницы в Chrome.
            if name.is_empty() && app.is_none() {
                return None;
            }
            let dir = match dir_word.to_ascii_lowercase().as_str() {
                "down" => WebScroll::Down,
                "up" => WebScroll::Up,
                "top" => WebScroll::Top,
                "bottom" => WebScroll::Bottom,
                _ => return Some(PlanLine::Unknown),
            };
            act(ActionKind::Scroll {
                app,
                target: (!name.is_empty()).then(|| Target::new(name)),
                dir,
            })
        }
        _ => None,
    }
}

/// `X1,Y1 > X2,Y2`: проценты листа от левого верхнего угла, дробь через точку. Точка вне листа
/// не прижимается к краю: лучше отказ, чем мазок не там.
fn sheet_path(text: &str) -> Option<Box<[SheetPoint]>> {
    let share = |s: &str| -> Option<u16> {
        let v: f32 = s.trim().trim_end_matches('%').parse().ok()?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (0.0..=100.0)
            .contains(&v)
            .then(|| (v * 10.0).round() as u16)
    };
    let path = text
        .split('>')
        .map(|p| {
            let (x, y) = p.split_once(',')?;
            Some(SheetPoint {
                x: share(x)?,
                y: share(y)?,
            })
        })
        .collect::<Option<Box<[_]>>>()?;
    let moves = path.iter().any(|p| Some(p) != path.first());
    (moves && path.len() <= DRAG_POINTS).then_some(path)
}

#[cfg(test)]
mod tests;
