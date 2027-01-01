//! Любая установленная программа как цель команды: имена, слова и узнавание окон.
//!
//! [`AppTable`] строится из индекса ([`AppIndex`]): каждой программе даётся [`AppId`]
//! (транслитерированное название, без столкновений со встроенными), и по таблице
//! `WindowsDesktop` запускает программу и узнаёт её окна. Всё чистое и проверяется на любой ОС;
//! настоящие вызовы Win32 дают лишь исходные данные для [`WindowProbe`].
//!
//! # Насколько окну можно верить
//! - Ярлык с известным exe: окно принадлежит программе, если имя файла процесса совпало.
//!   Это сильное свидетельство.
//! - Программа из Магазина: у процесса окна (или процесса внутри рамки) есть AUMID. Совпал с
//!   записью: сильное свидетельство; другой пакет: окно точно чужое.
//! - Программа из Магазина, чей AUMID не прочитался, и ярлык без exe: слабое
//!   свидетельство. Окна UWP живут в `ApplicationFrameHost.exe`, поэтому смотрим на процесс
//!   дочернего окна рамки (имя файла похоже на название) и на заголовок окна. Остальные окна
//!   принимаются только если заголовок целиком равен названию или кончается на « - Название»,
//!   и это не браузер (заголовок вкладки «Discord - Chrome» не окно Discord).
//!   Исполнитель считает запуск удавшимся (`Done`), только когда **новое** окно прошло эту
//!   проверку; иначе после ожидания отвечает честным «не получилось дождаться окна».

mod icon;

use std::collections::{HashMap, HashSet};

use alfred_domain::{AppId, is_browser};

use crate::app_index::{
    AppEntry, AppIndex, Launch, aliases, also_known, is_noise, is_side, join_words, side_name,
    strip_all,
};

/// Процесс-хозяин рамок UWP-окон.
const FRAME_HOST: &str = "applicationframehost.exe";
/// Общие процессы: по ним нельзя отличить одну программу от другой.
const GENERIC_HOSTS: &[&str] = &[
    "explorer.exe",
    FRAME_HOST,
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "rundll32.exe",
    "mmc.exe",
    "msiexec.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "regsvr32.exe",
    "wusa.exe",
    "javaw.exe",
    "java.exe",
    "update.exe",
];
/// Разделители между документом и названием программы в заголовке: «Файл - Программа».
const TITLE_SEPARATORS: &[&str] = &[" - ", " — ", " – "];
/// Короче этого основа названия не годится для сравнения с именем процесса.
const MIN_STEM_CHARS: usize = 4;

/// Что известно об окне: по этому решают, чьё оно.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowProbe<'a> {
    /// Имя файла процесса окна (`chrome.exe`), если определилось.
    pub exe: Option<&'a str>,
    /// Имя файла процесса дочернего окна рамки `ApplicationFrameHost`, если определилось.
    pub frame_child_exe: Option<&'a str>,
    /// AUMID процесса окна (за рамкой: процесса внутри неё), если он из пакета.
    pub aumid: Option<&'a str>,
    /// Заголовок окна.
    pub title: &'a str,
}

/// Программа из индекса с назначенным именем.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    /// Каноническое имя.
    pub id: AppId,
    /// Запись индекса: название, способ запуска, exe.
    pub entry: AppEntry,
}

/// Программы из индекса: по `AppId` запускать, по окну узнавать.
#[derive(Debug, Clone, Default)]
pub struct AppTable {
    apps: Vec<InstalledApp>,
}

/// Программа для каталога намерений: имя, название для ответов, слова хозяина, звать ли её только
/// точным словом (программа без ярлыка).
pub type Listing = (AppId, Box<str>, Vec<Box<str>>, bool);

impl AppTable {
    /// Таблица по индексу. Имена назначаются по порядку индекса (он отсортирован по названию),
    /// поэтому для одного набора программ они всегда одинаковы; занятое (в том числе
    /// встроенное) получает суффикс `-2`, `-3`.
    #[must_use]
    pub fn from_index(index: &AppIndex) -> Self {
        let mut taken: HashSet<String> = crate::catalog::builtin_ids().map(str::to_owned).collect();
        // Программы без ярлыка последними: имя без суффикса остаётся за программой из «Пуска».
        let (tools, main): (Vec<_>, Vec<_>) = index.entries().iter().partition(|e| e.is_tool());
        let apps = main
            .into_iter()
            .chain(tools)
            .map(|entry| {
                let id = AppId::from_name(&entry.name, |s| taken.contains(s));
                taken.insert(id.as_str().to_owned());
                InstalledApp {
                    id,
                    entry: entry.clone(),
                }
            })
            .collect();
        Self { apps }
    }

    /// Число программ.
    #[must_use]
    pub fn len(&self) -> usize {
        self.apps.len()
    }

    /// Пуста ли таблица.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }

    /// Запись по имени.
    #[must_use]
    pub fn entry(&self, id: &AppId) -> Option<&AppEntry> {
        self.apps.iter().find(|a| a.id == *id).map(|a| &a.entry)
    }

    /// Чьё окно: сначала сильные свидетельства (известный exe), потом слабые. Программы без ярлыка
    /// тут не участвуют: их окну имя даёт процесс, с проверкой на личные программы.
    #[must_use]
    pub fn identify(&self, probe: &WindowProbe<'_>) -> Option<&AppId> {
        let strong = self
            .apps
            .iter()
            .filter(|a| !a.entry.is_tool() && strong_hint(&a.entry).is_some())
            .find(|a| window_matches(&a.entry, probe));
        // Свой AUMID сильнее похожего заголовка у соседа по пакету.
        let packaged = || {
            self.apps
                .iter()
                .find(|a| same_package(&a.entry, probe) == Some(true))
        };
        strong
            .or_else(packaged)
            .or_else(|| {
                self.apps
                    .iter()
                    .filter(|a| strong_hint(&a.entry).is_none())
                    .find(|a| window_matches(&a.entry, probe))
            })
            .map(|a| &a.id)
    }

    /// Программы, чьи ярлыки ведут на файл с тем же именем, что у `app`, и она сама: 32 и 64 бита,
    /// две версии рядом. По окну их не различить. Файл свой у одной `app`: пусто.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn twins(&self, app: &AppId) -> Vec<(AppId, AppEntry)> {
        let Some(file) = self.entry(app).and_then(strong_hint) else {
            return Vec::new();
        };
        let same = |a: &&InstalledApp| {
            !a.entry.is_tool()
                && strong_hint(&a.entry).is_some_and(|h| h.eq_ignore_ascii_case(file))
        };
        if self.apps.iter().filter(same).count() < 2 {
            return Vec::new();
        }
        let twins = self.apps.iter().filter(same);
        twins.map(|a| (a.id.clone(), a.entry.clone())).collect()
    }

    /// Программы с ярлыком, названные в конце заголовка, самое полное название первым: «Отчёт —
    /// Набор Письмо» это «Набор Письмо», а не «Набор».
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn titled(&self, title: &str) -> Vec<(&AppId, &AppEntry)> {
        let mut found: Vec<_> = self
            .apps
            .iter()
            .filter(|a| matches!(a.entry.launch, Launch::Shortcut(_)))
            .filter(|a| titled_as(title, &a.entry.name))
            .map(|a| (&a.id, &a.entry))
            .collect();
        found.sort_by_key(|(_, e)| std::cmp::Reverse(e.name.chars().count()));
        found
    }

    /// Назвал ли конец заголовка другую программу, а не `app`: «Без имени — Набор Письмо» это не
    /// окно «Набор Рисунок», хотя рисует их один процесс. Имя, которое носят несколько программ
    /// («Набор»), ни на одну не указывает.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn names_another(&self, title: &str, app: &AppId) -> bool {
        let last = words(last_part(title));
        let mut said: Vec<(&AppId, &str, bool)> = Vec::new();
        for a in &self.apps {
            // Имя с ярлыка узнаётся и внутри названия, описание из файла только целиком.
            let shortcut = matches!(a.entry.launch, Launch::Shortcut(_));
            let own = std::iter::once((&*a.entry.name, shortcut));
            for (name, sure) in own.chain(a.entry.also.iter().map(|n| (&**n, false))) {
                let name_words = words(name);
                if contains(&last, &name_words) {
                    said.push((&a.id, name, sure || name_words.len() == last.len()));
                }
            }
        }
        let single =
            |id: &AppId, name: &str| said.iter().all(|(other, n, _)| *n != name || *other == id);
        let mut speaking = said.iter().filter(|(id, name, _)| single(id, name));
        !speaking.clone().any(|(id, ..)| *id == app) && speaking.any(|(.., sure)| *sure)
    }

    /// Есть ли в «Пуске» программа с таким файлом; расширение не важно.
    #[must_use]
    pub fn lists_file(&self, exe: &str) -> bool {
        let stem = |f: &str| f.rsplit_once('.').map_or(f, |(s, _)| s).to_lowercase();
        let hints = self.apps.iter().filter(|a| !a.entry.is_tool());
        let own = stem(exe);
        !is_shared_host(exe)
            && hints
                .filter_map(|a| strong_hint(&a.entry))
                .any(|h| stem(h) == own)
    }

    /// Программы для каталога намерений (`Parser::extend`). Программы без ярлыка и спутники
    /// (установщик, справка, сайт) идут вторыми и слова у остальных не отбирают.
    #[must_use]
    pub fn listings(&self) -> Vec<Listing> {
        let (tools, main): (Vec<_>, Vec<_>) = self
            .apps
            .iter()
            .partition(|a| a.entry.is_tool() || is_side(&a.entry));
        let mut taken = HashSet::new();
        let mut out = named(&main, &mut taken);
        taken.extend(out.iter().flat_map(|l| &l.2).map(|w| w.to_lowercase()));
        out.extend(named(&tools, &mut taken));
        out
    }
}

/// Имена и слова программ; занятое (`taken`) другим не достаётся.
fn named(apps: &[&InstalledApp], taken: &mut HashSet<String>) -> Vec<Listing> {
    // Имя с ярлыка сильнее имени из файла: второе не отбирает слово у другой программы.
    // Два ярлыка одной программы своё общее имя тоже не делят: его берёт первый. Имя сразу
    // у разных программ («Операционная система Windows») никого не называет.
    let own: Vec<Vec<String>> = apps
        .iter()
        .map(|a| {
            let mut words = aliases(&a.entry.name);
            words.retain(|w| !taken.contains(&w.to_lowercase()));
            words
        })
        .collect();
    taken.extend(own.iter().flatten().map(|w| w.to_lowercase()));
    let more: Vec<Vec<Box<str>>> = apps
        .iter()
        .map(|a| also_known(&a.entry, is_shared_host))
        .collect();
    let mut owners: HashMap<String, HashSet<Option<&str>>> = HashMap::new();
    for (a, names) in apps.iter().zip(&more) {
        for w in names {
            let exes = owners.entry(w.to_lowercase()).or_default();
            exes.insert(a.entry.exe_hint.as_deref());
        }
    }
    taken.extend(owners.into_iter().filter(|(_, e)| e.len() > 1).map(|o| o.0));
    // Пакет из нескольких программ («MicrosoftWindows.Client.CBS») имени ни одной не даёт.
    let mut in_package: HashMap<&str, usize> = HashMap::new();
    for a in apps {
        if let Some(family) = family_of(&a.entry) {
            *in_package.entry(family).or_default() += 1;
        }
    }
    let alone = |e: &AppEntry| family_of(e).is_some_and(|f| in_package.get(f) == Some(&1));
    apps.iter()
        .zip(own.into_iter().zip(more))
        .map(|(a, (own, more))| {
            let mut words: Vec<Box<str>> = own.into_iter().map(String::into_boxed_str).collect();
            // Магазинная программа часто зовётся иначе, чем пакет: «ChatGPT» из пакета Codex.
            if let Some(w) = package_alias(&a.entry, &words) {
                words.push(w);
            }
            if let Some(w) = store_name(&a.entry).filter(|_| alone(&a.entry))
                && taken.insert(w.to_lowercase())
            {
                words.push(w.into());
            }
            words.extend(more.into_iter().filter(|w| taken.insert(w.to_lowercase())));
            let name = shown(&a.entry, &words);
            let side = is_side(&a.entry);
            if side {
                // «Microsoft Visual Studio» в описании установщика это не его имя. Слова спутника
                // нет и в названии: тогда его зовут только этим названием.
                let own = side_name(&a.entry.name);
                words.retain(|w| **w == *a.entry.name || own && side_name(w));
            }
            (a.id.clone(), name, words, side || a.entry.is_tool())
        })
        .collect()
}

/// Как назвать программу хозяину: у программы без ярлыка имя файла ничего не говорит, поэтому
/// берётся её описание или продукт. Они общие на весь набор: добавляется имя файла.
fn shown(entry: &AppEntry, words: &[Box<str>]) -> Box<str> {
    let Some(first) = entry.also.first().filter(|_| entry.is_tool()) else {
        return entry.name.clone();
    };
    let own = entry.also.iter().find(|n| words.contains(n));
    own.cloned()
        .unwrap_or_else(|| format!("{first} ({})", entry.name).into())
}

/// Имя пакета основной программы из Магазина (`OpenAI.Codex_x!App` даёт «Codex»), если оно
/// отличается от названия и ещё не среди слов: хозяин называет программу по пакету.
fn package_alias(entry: &AppEntry, words: &[Box<str>]) -> Option<Box<str>> {
    let Launch::Aumid(id) = &entry.launch else {
        return None;
    };
    let family = id.strip_suffix("!App")?.split('_').next()?;
    let name = family.rsplit('.').next()?;
    let usable = name.chars().count() >= 4 && name.chars().all(char::is_alphabetic);
    (usable && !words.iter().any(|w| w.eq_ignore_ascii_case(name))).then(|| name.into())
}

/// Пакет программы из Магазина без издательского хвоста: `Microsoft.WindowsCamera`.
fn family_of(entry: &AppEntry) -> Option<&str> {
    let Launch::Aumid(id) = &entry.launch else {
        return None;
    };
    let (package, _) = id.split_once('!')?;
    package.split('_').next()
}

/// Слова, с которых Microsoft начинает имена своих пакетов: программу так никто не зовёт.
const STORE_BRANDS: &[&str] = &["bing", "zune"];

/// Английское имя программы из Магазина: `Microsoft.WindowsCamera_x!App` даёт «Camera». В русской
/// Windows подпись только русская («Камера»), а мозг пишет команды по-английски.
fn store_name(entry: &AppEntry) -> Option<String> {
    let name = family_of(entry)?.rsplit('.').next()?;
    let mut spaced = String::with_capacity(name.len() + 8);
    let letters: Vec<char> = name.chars().collect();
    for (i, c) in letters.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|b| letters.get(b));
        let after = letters.get(i + 1);
        // «StickyNotes» и «NVIDIAControl»: слово начинается с большой буквы после маленькой или
        // перед маленькой.
        let starts = c.is_uppercase()
            && before.is_some_and(|b| b.is_lowercase() || after.is_some_and(|a| a.is_lowercase()));
        if starts {
            spaced.push(' ');
        }
        spaced.push(*c);
    }
    let own = join_words(&strip_all(&spaced), |w| STORE_BRANDS.contains(&w));
    let usable = own.chars().count() >= 4
        && own.chars().all(|c| c.is_alphabetic() || c == ' ')
        && !is_noise(&own);
    usable.then_some(own)
}

/// Exe записи, если по нему можно узнавать окна (не общий процесс).
fn strong_hint(entry: &AppEntry) -> Option<&str> {
    entry.exe_hint.as_deref().filter(|h| !is_shared_host(h))
}

/// Общий процесс: по нему не понять, какая это программа.
pub(crate) fn is_shared_host(exe: &str) -> bool {
    GENERIC_HOSTS.iter().any(|g| g.eq_ignore_ascii_case(exe))
}

/// Окно принадлежит программе `entry`? Правила и их надёжность — в описании модуля.
#[must_use]
pub fn window_matches(entry: &AppEntry, probe: &WindowProbe<'_>) -> bool {
    let exe = probe.exe.unwrap_or("");
    if let Some(hint) = strong_hint(entry) {
        return exe.eq_ignore_ascii_case(hint);
    }
    if let Some(same) = same_package(entry, probe) {
        return same;
    }
    if exe.eq_ignore_ascii_case(FRAME_HOST) {
        return frame_child_matches(&entry.name, probe.frame_child_exe)
            || title_contains(probe.title, &entry.name);
    }
    // Заголовок окна браузера — чужая страница, а не название программы.
    if is_browser(exe) {
        return false;
    }
    title_is_program(probe.title, &entry.name)
}

/// Из пакета ли этой записи процесс окна. `None`: AUMID неизвестен или это другое приложение
/// того же пакета (один процесс может держать окна обоих), решают остальные приметы.
fn same_package(entry: &AppEntry, probe: &WindowProbe<'_>) -> Option<bool> {
    let Launch::Aumid(want) = &entry.launch else {
        return None;
    };
    let have = probe.aumid?;
    if have.eq_ignore_ascii_case(want) {
        return Some(true);
    }
    // У записи обычной программы вместо пакета путь или своё имя: сравнивать не с чем.
    let family = |id: &str| id.split_once('!').map(|(f, _)| f.to_lowercase());
    (family(want)? != family(have)?).then_some(false)
}

/// Основа названия без пробелов и знаков, строчными: «Adobe Photoshop 2026» → `photoshop`.
fn stem(name: &str) -> String {
    strip_all(name)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Процесс за рамкой похож на название: `CalculatorApp.exe` для «Calculator».
fn frame_child_matches(name: &str, child: Option<&str>) -> bool {
    let Some(child) = child else {
        return false;
    };
    let want = stem(name);
    let have: String = child
        .to_lowercase()
        .trim_end_matches(".exe")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    want.chars().count() >= MIN_STEM_CHARS && have.starts_with(&want)
}

/// Заголовок содержит название (без учёта регистра).
fn title_contains(title: &str, name: &str) -> bool {
    !name.trim().is_empty() && title.to_lowercase().contains(&name.trim().to_lowercase())
}

/// Последняя часть заголовка: «Документ - Название 7.2».
fn last_part(title: &str) -> &str {
    TITLE_SEPARATORS
        .iter()
        .filter_map(|sep| title.rfind(sep).map(|i| i + sep.len()))
        .max()
        .map_or(title, |i| &title[i..])
}

/// Слова строчными, без знаков.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Стоит ли `name` в `all` целыми словами подряд.
fn contains(all: &[String], name: &[String]) -> bool {
    !name.is_empty() && all.windows(name.len()).any(|part| part == name)
}

/// Последняя часть заголовка содержит название целыми словами.
pub(crate) fn titled_as(title: &str, name: &str) -> bool {
    contains(&words(last_part(title)), &words(name))
}

/// Заголовок — название программы или «Документ - Название».
fn title_is_program(title: &str, name: &str) -> bool {
    let (title, name) = (title.trim().to_lowercase(), name.trim().to_lowercase());
    if name.is_empty() {
        return false;
    }
    title == name
        || TITLE_SEPARATORS
            .iter()
            .any(|sep| title.ends_with(&format!("{sep}{name}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_index::Launch;
    use std::path::PathBuf;

    fn shortcut(name: &str, exe: Option<&str>) -> AppEntry {
        AppEntry {
            name: name.into(),
            launch: Launch::Shortcut(PathBuf::from(format!("{name}.lnk"))),
            exe_hint: exe.map(Into::into),
            also: Vec::new(),
            side: false,
        }
    }

    fn store(name: &str) -> AppEntry {
        AppEntry {
            name: name.into(),
            launch: Launch::Aumid(format!("{name}!App").into()),
            exe_hint: None,
            also: Vec::new(),
            side: false,
        }
    }

    fn table(entries: Vec<AppEntry>) -> AppTable {
        AppTable::from_index(&AppIndex::from_entries(entries))
    }

    fn id(n: &str) -> AppId {
        AppId::new(n).unwrap_or_else(|| unreachable!("имя верное"))
    }

    #[test]
    fn ids_are_slugs_deduped_and_avoid_builtins() {
        let t = table(vec![
            shortcut("Adobe Photoshop 2026", Some("photoshop.exe")),
            store("Calculator"),
            store("Zed"),
            shortcut("ZED", None),
            shortcut("Яндекс Музыка", None),
        ]);
        let ids: Vec<&str> = t.apps.iter().map(|a| a.id.as_str()).collect();
        assert!(ids.contains(&"adobe-photoshop-2026"), "{ids:?}");
        assert!(ids.contains(&"calculator-2"), "{ids:?}");
        assert!(ids.contains(&"yandeks-muzyka"), "{ids:?}");
        // «Zed» и «ZED» — одно название: индекс оставил одну запись.
        assert_eq!(ids.iter().filter(|i| i.starts_with("zed")).count(), 1);
        let mut all = ids.clone();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), ids.len());
    }

    #[test]
    fn listings_carry_real_names_and_aliases() {
        let t = table(vec![shortcut(
            "Adobe Photoshop 2026",
            Some("photoshop.exe"),
        )]);
        let list = t.listings();
        assert_eq!(list.len(), 1);
        let (aid, display, words, _) = &list[0];
        assert_eq!(aid.as_str(), "adobe-photoshop-2026");
        assert_eq!(&**display, "Adobe Photoshop 2026");
        assert!(words.iter().any(|w| &**w == "Photoshop"), "{words:?}");
    }

    /// Ярлык подписан коротко или по-английски, а зовут программу её настоящим именем.
    #[test]
    fn a_program_is_called_by_the_name_from_its_file() {
        let known = |name: &str, exe: &str, also: &[&str]| AppEntry {
            also: also.iter().map(|x| (*x).into()).collect(),
            ..shortcut(name, Some(exe))
        };
        let list = table(vec![
            known("Npp", "notepad++.exe", &["Notepad++"]),
            known("Character Map", "charmap.exe", &["Таблица символов"]),
            known("Таблица", "table.exe", &["Npp", "Uninstall Table"]),
            known("Часы", "clock.exe", &["Набор Windows"]),
            known("Лупа", "magnify.exe", &["Набор Windows"]),
            known("Мой сценарий", "cmd.exe", &["Windows Command Processor"]),
        ])
        .listings();
        let owner = |word: &str| -> Vec<&str> {
            list.iter()
                .filter(|l| l.2.iter().any(|w| w.eq_ignore_ascii_case(word)))
                .map(|l| &*l.1)
                .collect()
        };
        assert_eq!(owner("notepad++"), ["Npp"]);
        assert_eq!(owner("Таблица символов"), ["Character Map"]);
        assert_eq!(owner("charmap"), ["Character Map"]);
        // Имя с ярлыка не отбирают, служебное и общий процесс имени не дают.
        assert_eq!(owner("Npp"), ["Npp"]);
        assert_eq!(owner("Набор Windows"), [""; 0]);
        assert_eq!(owner("Uninstall Table"), [""; 0]);
        assert_eq!(owner("Windows Command Processor"), [""; 0]);
    }

    /// Программа без ярлыка зовётся именем файла и описанием, но чужое слово не занимает.
    #[test]
    fn a_program_without_a_shortcut_is_called_by_its_exact_name_only() {
        let tool = |name: &str, also: &[&str]| AppEntry {
            name: name.into(),
            launch: Launch::Program(PathBuf::from(format!("C:\\Windows\\{name}.exe"))),
            exe_hint: Some(format!("{name}.exe").into()),
            also: also.iter().map(|x| (*x).into()).collect(),
            side: false,
        };
        let t = table(vec![
            tool("lens", &["Экранная лупа", "Windows"]),
            tool("chat", &["Discord"]),
            shortcut("Discord", Some("discordapp.exe")),
        ]);
        let list = t.listings();
        assert_eq!(list[1].2, [Box::from("chat")]);
        let mut parser = alfred_intent::Parser::default();
        parser.extend(list);
        let lens = Some(id("lens"));
        assert_eq!(parser.catalog().resolve("lens.exe"), lens);
        assert_eq!(parser.catalog().resolve("Экранная лупа"), lens);
        assert_eq!(parser.catalog().display(&id("lens")), Some("Экранная лупа"));
        // На слух она не угадывается: похожее слово решает мозг.
        assert!(parser.parse("открой ленс").is_none());
        // Набор с одним ярлыком: своё имя у программы в продукте или в имени файла.
        let t = table(vec![
            shortcut("LibreOffice", Some("soffice.exe")),
            tool("scalc", &["LibreOffice", "LibreOffice Calc"]),
            tool("sdraw", &["LibreOffice"]),
            tool("smath", &["LibreOffice"]),
        ]);
        let mut suite = alfred_intent::Parser::default();
        suite.extend(t.listings());
        let suite = suite.catalog();
        assert_eq!(suite.resolve("libreoffice calc"), Some(id("scalc")));
        assert_eq!(suite.display(&id("scalc")), Some("LibreOffice Calc"));
        assert_eq!(suite.named("LibreOffice Draw"), Some(id("sdraw")));
        assert_eq!(suite.display(&id("sdraw")), Some("LibreOffice (sdraw)"));
        assert_eq!(suite.named("LibreOffice Impress"), None);
        assert_eq!(suite.present("LibreOffice Draw"), Some(id("sdraw")));
        assert_eq!(suite.surely("LibreOffice Draw"), None);
        // Установщик уступает программе и её слов не занимает, а своим именем зовётся.
        let setup = AppEntry {
            also: vec!["Visual Studio".into()],
            ..shortcut("Visual Studio Installer", Some("setup.exe"))
        };
        let code = shortcut("Visual Studio Code", Some("code.exe"));
        let mut both = alfred_intent::Parser::default();
        both.extend(table(vec![setup, code]).listings());
        let opens = |p: &mut alfred_intent::Parser, said: &str| match p.parse(said)?.kind {
            alfred_domain::ActionKind::OpenApp { app } => Some(app),
            _ => None,
        };
        let code = Some(id("visual-studio-code"));
        let setup = Some(id("visual-studio-installer"));
        assert_eq!(opens(&mut both, "открой визуал студио код"), code);
        assert_eq!(opens(&mut both, "открой visual studio installer"), setup);
        assert_ne!(opens(&mut both, "открой visual studio"), setup);
        assert_ne!(both.catalog().named("visual studio"), setup);
        // Окну имя даёт процесс, а не таблица.
        let window = WindowProbe {
            exe: Some("lens.exe"),
            ..WindowProbe::default()
        };
        assert_eq!(t.identify(&window), None);
    }

    #[test]
    fn store_program_is_also_called_by_its_package_name() {
        let store = |name: &str, aumid: &str| AppEntry {
            name: name.into(),
            launch: Launch::Aumid(aumid.into()),
            exe_hint: None,
            also: Vec::new(),
            side: false,
        };
        let list = table(vec![
            store("ChatGPT", "OpenAI.Codex_2p2nqsd0c76g0!App"),
            store("Skydive", "OpenAI.Codex_2p2nqsd0c76g0!Skydive"),
            store("Calculator", "Microsoft.Calculator_8wekyb3d8bbwe!App"),
        ])
        .listings();
        let words = |n: &str| {
            list.iter()
                .find(|l| &*l.1 == n)
                .map_or_else(Vec::new, |l| l.2.clone())
        };
        assert!(words("ChatGPT").iter().any(|w| &**w == "Codex"));
        assert!(!words("Skydive").iter().any(|w| &**w == "Codex"));
        // Название уже совпадает с пакетом: второго слова нет.
        assert_eq!(words("Calculator").len(), 1);
    }

    /// 23.12: «open camera» и «open terminal» терялись: в русской Windows у этих программ только
    /// русские подписи.
    #[test]
    fn a_store_program_has_an_english_name_too() {
        let store = |name: &str, aumid: &str| AppEntry {
            name: name.into(),
            launch: Launch::Aumid(aumid.into()),
            exe_hint: None,
            also: Vec::new(),
            side: false,
        };
        let t = table(vec![
            store("Камера", "Microsoft.WindowsCamera_8wekyb3d8bbwe!App"),
            store(
                "Записки",
                "Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App",
            ),
            store("Погода", "Microsoft.BingWeather_8wekyb3d8bbwe!App"),
            store(
                "Архивация",
                "MicrosoftWindows.Client.CBS_cw5n1h2txyewy!Backup",
            ),
            store("Начало", "MicrosoftWindows.Client.CBS_cw5n1h2txyewy!Start"),
        ]);
        let mut catalog = alfred_intent::AppCatalog::builtin();
        catalog.extend(t.listings());
        for (said, shown) in [
            ("camera", "Камера"),
            ("sticky notes", "Записки"),
            ("Weather", "Погода"),
        ] {
            let app = catalog.named(said);
            let name = app.as_ref().and_then(|a| catalog.display(a));
            assert_eq!(name, Some(shown), "{said}");
        }
        // Два дела одного пакета его именем не зовутся.
        assert_eq!(catalog.named("cbs"), None);
    }

    #[test]
    fn listings_make_the_parser_hear_the_program() {
        let t = table(vec![
            shortcut("Adobe Photoshop 2026", Some("photoshop.exe")),
            shortcut("Discord", Some("discord.exe")),
        ]);
        let mut parser = alfred_intent::Parser::default();
        parser.extend(t.listings());
        let heard = parser.parse("открой фотошоп").map(|p| p.kind);
        assert_eq!(
            heard,
            Some(alfred_domain::ActionKind::OpenApp {
                app: id("adobe-photoshop-2026")
            })
        );
        assert_eq!(
            parser.catalog().display(&id("adobe-photoshop-2026")),
            Some("Adobe Photoshop 2026")
        );
        assert!(matches!(
            parser.parse("закрой дискорд").map(|p| p.kind),
            Some(alfred_domain::ActionKind::CloseApp { .. })
        ));
        // Встроенное по-прежнему встроенное.
        assert_eq!(
            parser.parse("открой блокнот").map(|p| p.kind),
            Some(alfred_domain::ActionKind::OpenApp { app: id("notepad") })
        );
    }

    /// Окно «Чат | Рабочая программа» заголовком себя не выдаёт, зато процесс из её пакета.
    #[test]
    fn a_packaged_process_names_its_program_whatever_the_title() {
        let app = |name: &str, aumid: &str| AppEntry {
            launch: Launch::Aumid(aumid.into()),
            ..store(name)
        };
        let work = app("Work Chat", "WorkChat_x!App");
        let probe = |aumid, title| WindowProbe {
            exe: Some("work.exe"),
            aumid,
            title,
            ..WindowProbe::default()
        };
        assert!(window_matches(
            &work,
            &probe(Some("workchat_x!app"), "Иван | Чат")
        ));
        assert!(!window_matches(
            &work,
            &probe(Some("Other_x!App"), "Work Chat")
        ));
        assert!(window_matches(&work, &probe(None, "Work Chat")));
        // Два приложения одного пакета: своё окно остаётся своим.
        let t = table(vec![
            app("Assistant", "Pack_x!App"),
            app("Side", "Pack_x!Side"),
        ]);
        let owner = t.identify(&probe(Some("Pack_x!Side"), "Assistant"));
        assert_eq!(owner, Some(&id("side")));
    }

    #[test]
    fn exe_hint_is_strong_evidence() {
        let e = shortcut("Discord", Some("Discord.exe"));
        let hit = WindowProbe {
            exe: Some("discord.exe"),
            ..WindowProbe::default()
        };
        let miss = WindowProbe {
            exe: Some("chrome.exe"),
            title: "Discord",
            ..WindowProbe::default()
        };
        assert!(window_matches(&e, &hit));
        assert!(!window_matches(&e, &miss));
    }

    #[test]
    fn generic_host_exe_is_not_a_hint() {
        let e = shortcut("Командная строка", Some("cmd.exe"));
        let by_exe = WindowProbe {
            exe: Some("cmd.exe"),
            title: r"C:\Windows\system32\cmd.exe",
            ..WindowProbe::default()
        };
        assert!(!window_matches(&e, &by_exe));
    }

    #[test]
    fn store_app_found_through_frame_child_or_title() {
        let e = store("Calculator");
        let by_child = WindowProbe {
            exe: Some("applicationframehost.exe"),
            frame_child_exe: Some("CalculatorApp.exe"),
            title: "",
            aumid: None,
        };
        assert!(window_matches(&e, &by_child));
        let by_title = WindowProbe {
            exe: Some("ApplicationFrameHost.exe"),
            frame_child_exe: None,
            title: "Calculator",
            aumid: None,
        };
        assert!(window_matches(&e, &by_title));
        let other = WindowProbe {
            exe: Some("applicationframehost.exe"),
            frame_child_exe: Some("SystemSettings.exe"),
            title: "Settings",
            aumid: None,
        };
        assert!(!window_matches(&e, &other));
    }

    #[test]
    fn weak_title_rule_rejects_browser_tabs_and_substrings() {
        let e = store("Discord");
        let tab = WindowProbe {
            exe: Some("chrome.exe"),
            title: "Discord",
            ..WindowProbe::default()
        };
        assert!(!window_matches(&e, &tab));
        let doc = WindowProbe {
            exe: Some("whatever.exe"),
            title: "Общий чат - Discord",
            ..WindowProbe::default()
        };
        assert!(window_matches(&e, &doc));
        let talk = WindowProbe {
            exe: Some("notes.exe"),
            title: "про Discord заметки",
            ..WindowProbe::default()
        };
        assert!(!window_matches(&e, &talk));
    }

    /// Ярлык ведёт на пускатель, окно рисует другой файл: программу называет конец заголовка.
    #[test]
    fn the_end_of_a_title_names_the_program_of_a_launcher() {
        let t = table(vec![
            shortcut("LibreOffice", Some("soffice.exe")),
            shortcut("LibreOffice Writer", Some("swriter.exe")),
            shortcut("Studio", Some("studio.exe")),
        ]);
        let called = |title: &str| -> Vec<&str> {
            let found = t.titled(title);
            found.iter().map(|(id, _)| id.as_str()).collect()
        };
        assert_eq!(
            called("Без имени 1 — LibreOffice Writer"),
            ["libreoffice-writer", "libreoffice"]
        );
        assert_eq!(called("LibreOffice 26.2"), ["libreoffice"]);
        assert_eq!(called("LibreOffice Writer.docx - Word"), [""; 0]);
        assert_eq!(called("Проект - Studios"), [""; 0]);
    }

    /// Набор рисует все свои программы одним процессом: чьё окно, говорит конец заголовка.
    #[test]
    fn a_title_naming_a_sibling_is_not_ours() {
        let tool = |name: &str, about: &str| AppEntry {
            launch: Launch::Program(PathBuf::from(format!("C:\\Suite\\{name}.exe"))),
            also: vec!["LibreOffice".into(), about.into()],
            ..shortcut(name, Some(&format!("{name}.exe")))
        };
        let t = table(vec![
            shortcut("Writer", Some("soffice.exe")),
            tool("swriter", "LibreOffice Writer"),
            tool("sdraw", "LibreOffice Draw"),
            tool("smath", "LibreOffice Math"),
            tool("launcher", "Launcher"),
        ]);
        let another = |title: &str, app: &str| t.names_another(title, &id(app));
        for (app, own) in [("writer", "Writer"), ("sdraw", "Draw"), ("smath", "Math")] {
            let title = |name: &str| format!("Без имени 1 — LibreOffice {name}");
            for name in ["Writer", "Draw", "Math"] {
                assert_eq!(another(&title(name), app), name != own, "{app} {name}");
            }
            // Общее имя набора, диалог и чужой пускатель ничего не говорят.
            for title in ["LibreOffice", "Выберите шаблон", "Majestic Launcher", ""] {
                assert!(!another(title, app), "{app} {title}");
            }
        }
    }

    /// 24.12, ODBC на ПК: два ярлыка ведут на файлы с одним именем, и открытую вторую программу
    /// Альфред называл первой: «запустилось не то». Такие видны, и выбор между ними идёт по пути.
    #[test]
    fn programs_with_the_same_file_name_are_told_to_be_twins() {
        let t = table(vec![
            shortcut("Sources (32-bit)", Some("odbcad32.exe")),
            shortcut("Sources (64-bit)", Some("ODBCAD32.exe")),
            shortcut("Paint", Some("mspaint.exe")),
        ]);
        let id = |name: &str| AppId::new(name).unwrap_or_else(|| unreachable!("имя верное"));
        let twins = |name| {
            t.twins(&id(name))
                .into_iter()
                .map(|(a, _)| a)
                .collect::<Vec<_>>()
        };
        let both = [id("sources-32-bit"), id("sources-64-bit")];
        assert_eq!(twins("sources-32-bit"), both);
        assert_eq!(twins("sources-64-bit"), both);
        assert_eq!(twins("paint"), []);
    }

    #[test]
    fn identify_prefers_strong_evidence() {
        let t = table(vec![
            store("Discord"),
            shortcut("Discord Canary", Some("discordcanary.exe")),
        ]);
        let probe = WindowProbe {
            exe: Some("discordcanary.exe"),
            title: "Discord",
            ..WindowProbe::default()
        };
        assert_eq!(
            t.identify(&probe).map(AppId::as_str),
            Some("discord-canary")
        );
        let none = WindowProbe {
            exe: Some("other.exe"),
            title: "Notes",
            ..WindowProbe::default()
        };
        assert_eq!(t.identify(&none), None);
    }

    #[test]
    fn entry_lookup_by_id() {
        let t = table(vec![store("Discord")]);
        assert!(t.entry(&id("discord")).is_some());
        assert!(t.entry(&id("nope")).is_none());
    }
}
