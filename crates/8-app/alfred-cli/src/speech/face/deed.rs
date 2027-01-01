//! Дело для рисунка: имя сцены, настоящие имена и главное число. Мозга здесь нет: руки и так
//! знают, что делают.
//!
//! Подписи видит хозяин на своём экране; ни в журнал, ни мозгу они не идут. Но экран он бывает
//! что показывает другим, поэтому сюда не попадает то, без чего рисунок понятен: набранный текст,
//! значения полей, слова напоминаний, факты памяти. Имена с экрана идут через [`words`]: среди них
//! бывают и ПИН, и начало чужого сообщения.

use alfred_domain::{
    ActionKind, AppId, EachWork, FolderAsk, FrontOp, MouseDo, PdfOp, RemindDay, ResultPick, Seek,
    SettingCmd, SoundOut, SystemOp, TabPlace, TableOp, Target, WaitOp, WalkOp, WebAppOp, WebTabOp,
};
use alfred_exec::{Detail, Reminded};
use alfred_files::KnownFolder;
use alfred_intent::{bare_host, shown_host, wants_picture};

/// Длиннее имя в строку не идёт: под рисунком его всё равно сократят.
const LONGEST: usize = 200;
/// Дело с окном самого Альфреда. Сцены у него нет: окно и так собирается из точек, меняется и уходит
/// на глазах, а картина в углу показывала бы то же второй раз.
const ITSELF: &str = "own";

/// Дело, которое «Материя» показывает сценой (`deeds.txt`): там же, что значат имена.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Deed {
    what: &'static str,
    names: Vec<Box<str>>,
    big: Box<str>,
    /// Окно, которое сейчас повезут: точки обнимут его само, а не нарисуют похожее в углу.
    window: Option<Carried>,
    /// Где лежит значок программы, о которой речь: точки соберут его. Это путь на диске хозяина, и
    /// дальше «Материи» он не идёт.
    icon: Option<Box<str>>,
}

/// Кто знает программы.
#[derive(Clone, Copy)]
pub(crate) struct Programs {
    /// Название словами хозяина.
    pub(crate) name: fn(&AppId) -> Option<Box<str>>,
    /// Где лежит значок.
    pub(crate) icon: fn(&AppId) -> Option<Box<str>>,
}

/// Окно в пути: его номер, где стоит и где встанет. Левый, верхний, правый и нижний край в точках
/// всех экранов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Carried {
    pub(super) id: u64,
    pub(super) from: [i32; 4],
    pub(super) to: [i32; 4],
}

impl Deed {
    /// Дело, которое сейчас начнётся.
    pub(super) fn of(kind: &ActionKind, programs: Programs) -> Self {
        use ActionKind as K;
        let app = |what, app: &AppId| Self {
            icon: (programs.icon)(app),
            ..Self::named(what, (programs.name)(app).as_deref())
        };
        match kind {
            K::OpenApp { app: id } | K::FocusApp { app: id } => app("app", id),
            K::CloseApp { app: id } => app("close", id),
            K::MinimizeApp { app: id } => app("less", id),
            K::MaximizeApp { app: id } => app("more", id),
            K::FrontWindow { op } => Self::new(window(*op)),
            K::Press { target, .. }
            | K::Toggle { target, .. }
            | K::Select { target, .. }
            | K::Expand { target, .. }
            | K::ClickText { text: target } => press(target.as_str()),
            K::MenuSelect { path, .. } => {
                press(path.as_str().rsplit(',').next().unwrap_or_default())
            }
            K::ClickPoint { .. } | K::ClickNumber { .. } | K::AppCommand { .. } => {
                Self::new("press")
            }
            K::TypeText { .. } | K::EditText { .. } => Self::new("type"),
            K::SetValue { spec, .. } => Self::named("type", words(spec.target.as_str())),
            K::Key { key } => Self::named("key", [&*keycap(key.as_str())]),
            K::Draw {
                app: Some(app),
                by_hand: false,
                topic,
            } => {
                let what = drawn(app, topic.as_str());
                Self::named(what, (programs.name)(app).as_deref())
            }
            K::Draw { .. } | K::Drag { .. } => Self::new("paint"),
            K::Mouse { act } => match act.act {
                MouseDo::Drag | MouseDo::Hover => Self::new("pointer"),
                MouseDo::Wheel(_) | MouseDo::Sideways(_) => Self::new("scroll"),
                MouseDo::Click | MouseDo::Double | MouseDo::Right => press(act.what.as_str()),
            },
            K::LookImage => Self::new("see"),
            K::SetSetting(cmd) => setting(cmd),
            K::OwnPlayer { .. } | K::OwnWindow { .. } => Self::new(ITSELF),
            K::System { op } => system(*op),
            K::UndoLast => Self::new("undo"),
            _ => web(kind)
                .or_else(|| file(kind))
                .unwrap_or_else(|| time(kind)),
        }
    }

    fn new(what: &'static str) -> Self {
        Self {
            what,
            ..Self::default()
        }
    }

    fn named<'a>(what: &'static str, names: impl IntoIterator<Item = &'a str>) -> Self {
        let cut = |name: &str| name.trim().chars().take(LONGEST).collect::<String>().into();
        Self {
            what,
            names: names.into_iter().map(cut).collect(),
            ..Self::default()
        }
    }

    fn sized(self, big: impl Into<Box<str>>) -> Self {
        Self {
            big: big.into(),
            ..self
        }
    }

    /// Имя сцены.
    pub(super) const fn what(&self) -> &'static str {
        self.what
    }

    /// Видно ли это дело без сцены, само.
    pub(super) fn shows_itself(&self) -> bool {
        self.what == ITSELF
    }

    /// Дело теперь видно на самом окне; `None`: снова сценой в углу.
    pub(super) const fn rides(&mut self, window: Option<Carried>) {
        self.window = window;
    }

    /// Показать без значка. `true`: он был.
    pub(super) fn bare(&mut self) -> bool {
        self.icon.take().is_some()
    }

    /// Руки узнали подробность: настоящее имя файла, время, сколько нашлось.
    pub(super) fn learn(&mut self, detail: &Detail) {
        match detail {
            Detail::File(name) | Detail::Opened(name, _) => {
                // У переименованного первым стоит прежнее имя.
                let own = self.names.get_mut(usize::from(self.what == "rename"));
                if let Some(own) = own {
                    own.clone_from(name);
                }
            }
            Detail::PdfMade(made) => {
                self.names = [made.name.clone()].into();
                self.big = made.pages.to_string().into();
            }
            Detail::Found(found) => {
                self.names.clone_from(&found.names);
                self.big = found.total.to_string().into();
            }
            Detail::Folder(told) if self.what == "weigh" => {
                self.big = alfred_exec::weight(told.bytes).into();
            }
            Detail::Folder(told) => {
                let fresh = told.fresh.iter().map(|name| name.expose().into());
                self.names = fresh.collect();
                self.big = told.files.to_string().into();
            }
            Detail::Each(told) => self.big = told.done.to_string().into(),
            Detail::Sorted(_, count) => self.big = count.moved.to_string().into(),
            Detail::Recalled(facts) => self.big = facts.len().to_string().into(),
            Detail::Tabs(report) if report.count > 1 => self.big = report.count.to_string().into(),
            Detail::Reminded(at) => {
                self.names = [day(at)].into();
                self.big = clock(at.minute.into());
            }
            Detail::Timers(report) => {
                if let Some(secs) = report.next_in_secs {
                    self.big = span(secs);
                }
            }
            _ => {}
        }
    }

    /// Строка для «Материи»; `state`: `do`, `done` или `fail`.
    pub(super) fn line(&self, state: &str) -> String {
        let names: Vec<&str> = self.names.iter().map(|name| &**name).collect();
        let (names, big) = (
            serde_json::Value::from(names),
            serde_json::Value::from(&*self.big),
        );
        let what = self.what;
        // Кончается дело и без окна: где оно теперь, «Материя» видит сама.
        let window = self.window.filter(|_| state == "do").map(|window| {
            let Carried { id, from, to } = window;
            format!(r#","window":{{"id":{id},"from":{from:?},"to":{to:?}}}"#)
        });
        let window = window.unwrap_or_default();
        // Со значком сцена и доигрывает: второй раз он ей не нужен.
        let icon = self.icon.as_deref().filter(|_| state == "do");
        let icon = icon.map(|icon| format!(r#","icon":{}"#, serde_json::Value::from(icon)));
        let icon = icon.unwrap_or_default();
        format!(
            r#"{{"state":"{state}","what":"{what}","names":{names},"big":{big}{window}{icon}}}"#
        )
    }
}

const fn window(op: FrontOp) -> &'static str {
    match op {
        FrontOp::Minimize | FrontOp::Smaller => "less",
        FrontOp::Maximize | FrontOp::Restore | FrontOp::Larger => "more",
        FrontOp::Close => "close",
        FrontOp::Left => "left",
        FrontOp::Right | FrontOp::Beside => "right",
        FrontOp::OtherScreen | FrontOp::MainScreen | FrontOp::SecondScreen => "screen",
    }
}

fn press(button: &str) -> Deed {
    // У кнопки внутри другой и у пункта меню назван весь путь, а нажимают последнее.
    Deed::named("press", button.rsplit('>').next().and_then(words))
}

/// Чем показать работу в программе. Таблицу, слайды и документ мозг заказывает той же строкой, что и
/// картинку, но хозяин видит разную работу, и мольберт в углу о ней врал бы.
fn drawn(app: &AppId, topic: &str) -> &'static str {
    match app.as_str() {
        "excel" => "table",
        "powerpoint" => "slides",
        // «Нарисуй кота в ворде» остаётся картинкой.
        "word" if !wants_picture(topic) => "type",
        _ => "paint",
    }
}

/// Имя с экрана, которое не выдаст чужого: два-три обычных слова. Цифрами набирают ПИН, и кнопка
/// «Семь» это тоже цифра, а «Иван: пароль от почты…» это строка списка чатов. `None`: рисунок
/// остаётся без подписи.
fn words(name: &str) -> Option<&str> {
    const MOST: usize = 3;
    /// Цифры на языках, на которых бывает Windows хозяина, кроме русского.
    const DIGITS: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "null",
        "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun",
    ];
    let is_digit = |word: &str| DIGITS.contains(&&*word.to_lowercase());
    let name = name.trim().trim_end_matches(['.', '…', ':']);
    let is_plain =
        |c: char| c.is_alphabetic() || c.is_whitespace() || matches!(c, '-' | '\'' | '’');
    let fits = name.chars().all(is_plain)
        && name.chars().filter(|c| c.is_alphabetic()).count() > 1
        && name.split_whitespace().count() <= MOST
        && !name.split_whitespace().any(is_digit)
        && alfred_intent::numbers_said(name).is_empty();
    (fits && !alfred_app_maps::private_title(name)).then_some(name)
}

/// «ctrl+s» так, как написано на клавишах: «Ctrl+S».
fn keycap(key: &str) -> String {
    let caps = key.split('+').map(|cap| {
        let mut cap = cap.chars();
        let first = cap.next().map(|c| c.to_ascii_uppercase());
        first.into_iter().chain(cap).collect::<String>()
    });
    caps.collect::<Vec<_>>().join("+")
}

fn setting(cmd: &SettingCmd) -> Deed {
    use SettingCmd as S;
    let either = |on: bool, yes, no| Deed::new(if on { yes } else { no });
    let word = |step: i8, more: &'static str, less| if step > 0 { more } else { less };
    match cmd {
        S::DarkMode(on) => either(*on, "night", "day"),
        S::Wifi(on) => either(*on, "wifi", "unwifi"),
        S::Bluetooth(on) => either(*on, "blue", "unblue"),
        S::Mute(on) => either(*on, "hush", "volume"),
        S::Mic(on) | S::Playing(on) => either(*on, "volume", "hush"),
        S::CursorSize(size) => Deed::new("pointer").sized(size.to_string()),
        S::CursorStep(step) => Deed::new("pointer").sized(word(*step, "крупнее", "мельче")),
        S::MouseSpeed(speed) => Deed::new("mouse").sized(speed.to_string()),
        S::MouseStep(step) => Deed::new("mouse").sized(word(*step, "быстрее", "медленнее")),
        S::TextScale(size) => Deed::new("letters").sized(format!("{size} %")),
        S::TextStep(step) => Deed::new("letters").sized(format!("{step:+} %")),
        S::Track(next) => {
            Deed::new("volume").sized(if *next { "дальше" } else { "назад" })
        }
        S::Seek(Seek::By(secs)) => Deed::new("volume").sized(format!("{secs:+} с")),
        S::Seek(Seek::To(at)) => Deed::new("volume").sized(clock((*at).into())),
        S::Output(SoundOut::Headphones) => Deed::new("blue"),
        // «50 %» под динамиком приняли бы за громкость.
        S::Seek(Seek::Share(_)) | S::Output(SoundOut::Speakers) => Deed::new("volume"),
        S::Volume(level) => Deed::new("volume").sized(format!("{level} %")),
        S::VolumeStep(step) => Deed::new("volume").sized(format!("{step:+} %")),
        S::Brightness(level) => Deed::new("bright").sized(format!("{level} %")),
        S::BrightnessStep(step) => Deed::new("bright").sized(format!("{step:+} %")),
        S::Wallpaper(_) => Deed::new("picture"),
    }
}

fn system(op: SystemOp) -> Deed {
    Deed::new(match op {
        SystemOp::RecycleBin => return Deed::named("enter", Some("Корзина")),
        SystemOp::Drive(letter) => {
            return Deed::named("enter", [format!("Диск {letter}").as_str()]);
        }
        SystemOp::Settings(_) => "settings",
        SystemOp::TaskManager | SystemOp::Load => "load",
        SystemOp::EmptyRecycleBin => "empty",
        SystemOp::ShowDesktop | SystemOp::OnlyFront => "desktop",
        SystemOp::RestoreWindows => "raise",
        SystemOp::Screenshot => "shot",
        SystemOp::Lock => "lock",
        SystemOp::Sleep => "sleep",
        SystemOp::SignOut | SystemOp::Shutdown => "off",
        SystemOp::Restart => "again",
        SystemOp::AbortShutdown => "undo",
        SystemOp::Autostart(_) => "self",
    })
}

/// Сайты, вкладки и чтение того, что на экране.
fn web(kind: &ActionKind) -> Option<Deed> {
    use ActionKind as K;
    let said = |what, text: &Target| Deed::named(what, Some(text.as_str()));
    Some(match kind {
        K::OpenSite { site } => page("site", site),
        K::OpenResult { pick } => match pick {
            ResultPick::Words(title) | ResultPick::Visited(title) => page("site", title),
            ResultPick::Nth(_) | ResultPick::NthVideo(_) => Deed::new("site"),
        },
        K::WebSearch { query, .. } | K::FindOnPage { text: query } => said("search", query),
        K::ReadPage | K::ReadValue { .. } => Deed::new("read"),
        K::WebBack => Deed::new("back"),
        K::Scroll { .. } | K::WebScroll { .. } => Deed::new("scroll"),
        K::UseBrowser { browser } => Deed::named("app", [&*keycap(browser.plan_word())]),
        K::WebTab { op } => match op {
            WebTabOp::Switch(tab) if TabPlace::of(tab.as_str()).is_some() => Deed::new("tab"),
            WebTabOp::Switch(tab) => page("tab", tab),
            WebTabOp::OpenIn { site, .. } => page("site", site),
            WebTabOp::New | WebTabOp::Swap => Deed::new("tab"),
            WebTabOp::CloseSite(tab) if TabPlace::of(tab.as_str()).is_some() => Deed::new("tabs"),
            WebTabOp::CloseSite(site) | WebTabOp::CloseAll(site) => page("tabs", site),
            WebTabOp::Close | WebTabOp::CloseMany(_) => Deed::new("tabs"),
            WebTabOp::Reopen => Deed::new("untabs"),
            WebTabOp::List => Deed::new("read"),
        },
        K::WebApp { op } => match &**op {
            WebAppOp::Walk(WalkOp::Open(site)) => page("site", site),
            WebAppOp::Table(TableOp::Find(words))
            | WebAppOp::Walk(WalkOp::Search(words))
            | WebAppOp::Lookup(words) => said("search", words),
            WebAppOp::Table(TableOp::Open(button) | TableOp::Sort(button))
            | WebAppOp::Walk(WalkOp::Follow(button)) => press(button.as_str()),
            WebAppOp::Learn { .. } => Deed::new("read"),
            WebAppOp::Form { .. } | WebAppOp::Attach { .. } => Deed::new("type"),
        },
        _ => return None,
    })
}

/// Сайт, страница или вкладка. Из адреса виден только узел: дальше бывают номера заказов и ключи
/// входа.
fn page(what: &'static str, name: &Target) -> Deed {
    let host = shown_host(&bare_host(name.as_str()));
    let is_host = host.contains('.');
    Deed::named(
        what,
        if is_host {
            Some(&*host)
        } else {
            words(name.as_str())
        },
    )
}

/// Файлы, папки и память.
fn file(kind: &ActionKind) -> Option<Deed> {
    use ActionKind as K;
    let one = |what, file: &Target| Deed::named(what, Some(last(file)));
    let two = |what, file: &Target, then: &Target| Deed::named(what, [last(file), last(then)]);
    // Куда разложено, говорит больше, чем откуда. Но «{taken:YYYY-MM}» это образец, а не папка.
    let is_folder = |to: &Target| !to.as_str().contains('{');
    Some(match kind {
        K::FindFile { query } => one("look", query),
        K::OpenFile { query, folder } => one(if *folder { "enter" } else { "open" }, query),
        K::CopyFile { query, dest } => two("copy", query, dest),
        K::MoveFile { query, dest } => two("move", query, dest),
        K::RenameFile { query, new_name } => two("rename", query, new_name),
        K::DeleteFile { query } => one("bin", query),
        K::RunFile { path } => {
            let name = path.as_str().rsplit(['\\', '/']).next();
            Deed::named("open", name)
        }
        K::FindPackage { name } | K::FindInstalled { name } => one("look", name),
        K::RemovePackage { pack } => one("bin", &pack.name),
        K::InstallPackage { pack, .. } => one("open", &pack.name),
        K::RestoreFile { query } => one("unbin", query),
        K::CreateFolder { name, .. } => one("folder", name),
        K::SortFiles { folder, .. } => one("sort", folder),
        K::EachFile { rule } => match &rule.work {
            EachWork::Move(to) if is_folder(to) => one("sort", to),
            EachWork::Move(_) => one("sort", &rule.folder),
            EachWork::Copy(to) if is_folder(to) => two("copy", &rule.folder, to),
            EachWork::Copy(_) => one("copy", &rule.folder),
            EachWork::Rename(_) => one("rename", &rule.folder),
            EachWork::Table { name, .. } => one("table", name),
            EachWork::Recycle(_) => one("bin", &rule.folder),
        },
        K::AskFolder { folder, ask } => match ask {
            FolderAsk::Size => one("weigh", folder),
            FolderAsk::Fresh(_) => one("fresh", folder),
        },
        K::WriteFile { file } => one("write", &file.name),
        K::Pdf { op } => match &**op {
            PdfOp::Read { file } => one("read-file", file),
            PdfOp::Join { name, .. } | PdfOp::Pages { name, .. } => one("write", name),
        },
        K::Remember { .. } => Deed::new("note"),
        K::Recall { .. } => Deed::new("recall"),
        K::Forget { .. } => Deed::new("forget"),
        _ => return None,
    })
}

/// Имя файла без пути; пусто, если это не имя, а адрес: в его хвосте ездят ключи входа. Мозг пишет
/// «downloads», а хозяин видит эту папку в Проводнике по-русски.
fn last(file: &Target) -> &str {
    let file = file.as_str();
    let mut parts = file.rsplit(['\\', '/']);
    let name = parts.find(|part| !part.is_empty()).unwrap_or_default();
    let is_address = file.contains("://") || name.contains([':', '?', '=', '&', '%', '|']);
    match KnownFolder::from_home_name(name) {
        _ if is_address => "",
        Some(folder) => folder.title(),
        None => name,
    }
}

/// Напоминания, таймеры и ожидания. Незнакомое дело это просто работа.
fn time(kind: &ActionKind) -> Deed {
    use ActionKind as K;
    match kind {
        K::Remind { after_secs, .. } => {
            let at =
                std::time::SystemTime::now() + std::time::Duration::from_secs((*after_secs).into());
            let at = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let at = i64::try_from(at.as_secs()).unwrap_or_default();
            Deed::new("remind").sized(clock(crate::hands::tasks::local_minute(at)))
        }
        K::RemindAt { minute, .. } => Deed::new("remind").sized(clock((*minute).into())),
        K::Timer { secs } => Deed::new("timer").sized(span(*secs)),
        K::Timers { op } => Deed::new(match op {
            op if op.cancels() => "untimer",
            _ => "timers",
        }),
        K::Wait { op } => match &**op {
            WaitOp::Start(plan) => Deed::named("wait", Some(&*plan.until.title())),
            WaitOp::List => Deed::new("wait"),
            WaitOp::Agenda => Deed::new("timers"),
            WaitOp::Cancel(_) => Deed::new("untimer"),
        },
        _ => Deed::new("other"),
    }
}

/// День напоминания, как его пишут на листке календаря: «завтра», «7 января», «по будням».
fn day(at: &Reminded) -> Box<str> {
    /// Дальше этого по числу и месяцу год уже не угадать.
    const NEAR: i64 = 300;
    let Some(on) = at.named else {
        return if at.tomorrow {
            "завтра"
        } else {
            "сегодня"
        }
        .into();
    };
    let month = crate::mind::quick_facts::month(on.date.month.into()).unwrap_or_default();
    match on.ahead {
        _ if on.every != 0 => RemindDay::every_words(on.every),
        0 => "сегодня".to_owned(),
        1 => "завтра".to_owned(),
        ahead if ahead > NEAR => format!("{} {month} {}", on.date.day, on.date.year),
        _ => format!("{} {month}", on.date.day),
    }
    .into()
}

/// Минута суток как на часах: «15:30». И секунда записи так же: «1:20».
fn clock(at: i64) -> Box<str> {
    format!("{}:{:02}", at / 60, at % 60).into()
}

/// Срок коротко: «5 мин», «1 ч 20 мин».
fn span(secs: u32) -> Box<str> {
    let text = match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s} с"),
        (0, m, 0) => format!("{m} мин"),
        (0, m, s) => format!("{m} мин {s} с"),
        (h, 0, _) => format!("{h} ч"),
        (h, m, _) => format!("{h} ч {m} мин"),
    };
    text.into()
}

#[cfg(test)]
mod tests;
