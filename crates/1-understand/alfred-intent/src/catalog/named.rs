//! Программа по имени, которое написал мозг.
//!
//! Мозг пишет команды по памяти и чаще по-английски («open camera», «open premiere»), а в индексе
//! программа подписана иначе («Камера», «Adobe Premiere Pro 2026»). Точный каталог на таком имени
//! терял весь шаг. Здесь ещё три попытки, от надёжной к слабой: то же слитно или сокращённо,
//! название без версии и издания, похоже по звучанию. Каждая обязана указать ровно на одну
//! программу: открыть не ту хуже, чем переспросить. Две последние только открывают
//! ([`AppCatalog::named`]); закрывает и меняет по ним никто ([`AppCatalog::surely`]). Не вышло:
//! [`AppCatalog::names_like`] отдаёт мозгу настоящие названия, и он выбирает сам.
//!
//! Путь редкий (точное слово нашлось раньше), поэтому словарь звучания строится на месте и в
//! памяти не живёт.

use alfred_domain::AppId;
use alfred_fuzzy::{Lexicon, Lookup};

use super::{AppCatalog, Entry};
use crate::normalize::{app_token, eq_fold, fold, fold_char};
use crate::parser::MIN_CONFIDENCE_CLOSE;

/// Слова, без которых программу узнают: «Microsoft Word» и «word» это одно и то же.
const IDLE: &[&str] = &[
    "microsoft",
    "windows",
    "adobe",
    "google",
    "the",
    "app",
    "application",
    "program",
    "программа",
    "программу",
    "приложение",
];
/// Слова издания: с ними это та же программа. «Viewer» или «Manuals» это уже другая.
const EDITION: &[&str] = &[
    "pro",
    "professional",
    "community",
    "enterprise",
    "edition",
    "free",
    "lite",
    "desktop",
    "studio",
    "launcher",
    "client",
    "classic",
    "new",
    "beta",
    "preview",
    "work",
    "or",
    "school",
    "personal",
];
/// Длиннее этого имя уже фраза: по звучанию её не ищут.
const MAX_WORDS: usize = 3;
/// Короче этого слитное имя совпадёт с чужими начальными буквами.
const MIN_GLUED: usize = 3;
/// Короче этого слово найдётся внутри чужого имени файла случайно.
const MIN_IN_FILE: usize = 4;

/// Слова названия строчными. «+» и «#» часть имени: «Notepad++» это не «Notepad».
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in name.chars().map(fold_char).chain([' ']) {
        match c {
            '+' => word.push_str("plus"),
            '#' => word.push_str("sharp"),
            c if c.is_alphanumeric() => word.push(c),
            _ if word.is_empty() => {}
            _ => out.push(std::mem::take(&mut word)),
        }
    }
    out
}

/// Слова, по которым ищут: без [`IDLE`], если после этого что-то осталось.
fn telling(name: &str) -> Vec<String> {
    let all = words(name);
    let some: Vec<String> = all
        .iter()
        .filter(|w| !IDLE.contains(&w.as_str()))
        .cloned()
        .collect();
    if some.is_empty() { all } else { some }
}

/// Версия, год или разрядность: «2026», «v3», «x64», «64bit», «bit».
fn version(word: &str) -> bool {
    let number = word.trim_start_matches(['v', 'x']).trim_end_matches("bit");
    number.chars().all(|c| c.is_ascii_digit())
}

/// То же имя, написанное слитно («power point», «snippingtool») или первыми буквами («vs code»).
fn written_together(glued: &str, alias: &[String]) -> bool {
    (0..alias.len()).any(|cut| {
        let (short, whole) = alias.split_at(cut);
        // Одна буква на слово, а последнее слово целиком: «v» + «s» + «code».
        let first = short.iter().filter_map(|w| w.chars().next());
        first
            .chain(whole.iter().flat_map(|w| w.chars()))
            .eq(glued.chars())
    })
}

impl AppCatalog {
    /// Программа, которую мозг велел открыть по памяти. Точное слово сильнее всего; дальше имя
    /// обязано указывать ровно на одну программу.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<AppId> {
        self.surely(name).or_else(|| {
            let asked = telling(app_token(name));
            self.edition(&asked)
                .or_else(|| self.by_file(&asked))
                .or_else(|| self.by_sound(&asked))
        })
    }

    /// То же для дел, где ошибка закроет или изменит чужое (`close`, `@`): только само имя, слитно
    /// или первыми буквами, без догадок.
    #[must_use]
    pub fn surely(&self, name: &str) -> Option<AppId> {
        if let Some(app) = self.resolve(name) {
            return Some(app);
        }
        // «Control Panel» подписана ровно так, хотя это же слово есть у «NVIDIA Control Panel».
        let shown = fold(name);
        let same = |e: &&Entry| e.display.as_deref().is_some_and(|d| eq_fold(d, &shown));
        if let Some(e) = self.all().find(same) {
            return Some(e.canonical.clone());
        }
        self.together(&telling(app_token(name)))
    }

    /// Есть ли уже такая программа, пусть и без ярлыка: перед тем как предлагать установку.
    #[must_use]
    pub fn present(&self, name: &str) -> Option<AppId> {
        self.surely(name)
            .or_else(|| self.by_file(&telling(app_token(name))))
    }

    /// Настоящие названия для мозга: сперва те, где есть слово из `name`, потом остальные, пока
    /// хватает `room` знаков. Программы без ярлыка идут последними: их десятки, и нужны они редко.
    /// `tell` решает по программе, её названию и тому, есть ли в нём слово из `name`, можно ли её
    /// называть.
    #[must_use]
    pub fn names_like(
        &self,
        name: &str,
        room: usize,
        tell: impl Fn(&AppId, &str, bool) -> bool,
    ) -> String {
        let asked = telling(app_token(name));
        let near = |shown: &str| {
            let have = words(shown);
            asked.iter().any(|w| have.contains(w))
        };
        let mut names: Vec<(bool, bool, &str)> = self
            .all()
            .filter_map(|e| {
                let shown = e.display.as_deref()?;
                let near = near(shown);
                tell(&e.canonical, shown, near).then_some((!near, e.strict, shown))
            })
            .collect();
        names.sort_by_key(|(far, strict, _)| (*far, *strict));
        let mut out = String::new();
        for (.., n) in names {
            if out.chars().count() + n.chars().count() + 2 > room {
                break;
            }
            if !out.is_empty() {
                out.push_str("; ");
            }
            out.push_str(n);
        }
        out
    }

    fn all(&self) -> impl Iterator<Item = &Entry> {
        self.base.iter().chain(&self.extended)
    }

    /// Ровно одна программа, чьё имя написано слитно или первыми буквами.
    fn together(&self, asked: &[String]) -> Option<AppId> {
        let glued = asked.concat();
        if glued.chars().count() < MIN_GLUED {
            return None;
        }
        let fits = |a: &str| written_together(&glued, &telling(a));
        let mut same = self.all().filter(|e| e.heard().iter().any(|a| fits(a)));
        let app = same.next()?;
        same.next().is_none().then(|| app.canonical.clone())
    }

    /// Название это же имя с версией или изданием: «premiere» и «Adobe Premiere Pro 2026».
    /// Именно начинается с него: последнее слово у чужих программ общее («WSL Settings»). Рядом
    /// такая же близкая программа с другим словом («Premiere Rush»): выбирает мозг.
    fn edition(&self, asked: &[String]) -> Option<AppId> {
        if asked.is_empty() {
            return None;
        }
        // Другая ли это программа и сколько в названии слов сверх имени и версии.
        let extra = |a: &str| {
            let have = telling(a);
            let more = have.strip_prefix(asked)?.iter().filter(|w| !version(w));
            let other = more.clone().any(|w| !EDITION.contains(&w.as_str()));
            Some((other, more.count()))
        };
        let near: Vec<(&AppId, (bool, usize))> = self
            .all()
            .filter_map(|e| {
                Some((
                    &e.canonical,
                    e.heard().iter().filter_map(|a| extra(a)).min()?,
                ))
            })
            .collect();
        let mut same = near.iter().filter(|(_, (other, _))| !other);
        let (app, (_, words)) = same.next()?;
        let rival = near.iter().any(|(_, (other, n))| *other && n <= words);
        (same.next().is_none() && !rival).then(|| (*app).clone())
    }

    /// Программа без ярлыка, которую зовут по набору и файлу вместе: «`LibreOffice` Calc», где файл
    /// `scalc.exe`, а описан он одним словом «`LibreOffice`». Каждое слово просьбы есть в названии
    /// или в имени файла, и хотя бы одно в имени файла. Подходят несколько: выбирает мозг.
    fn by_file(&self, asked: &[String]) -> Option<AppId> {
        if asked.len() < 2 {
            return None;
        }
        let fits = |e: &&Entry| {
            let shown = words(e.display.as_deref().unwrap_or_default());
            let in_file = |w: &String| {
                w.chars().count() >= MIN_IN_FILE
                    && e.aliases
                        .iter()
                        .any(|a| !a.contains(' ') && a.contains(w.as_str()))
            };
            e.strict
                && asked.iter().any(in_file)
                && asked.iter().all(|w| shown.contains(w) || in_file(w))
        };
        let mut same = self.all().filter(fits);
        let app = same.next()?;
        same.next().is_none().then(|| app.canonical.clone())
    }

    /// «дискорд» и «Discord»: одинаково звучат, написаны разными буквами. Латиницей похожее имя
    /// чаще чужое («discard», «visual studio» при одном Visual Studio Code), и слов в названии
    /// должно быть столько же.
    fn by_sound(&self, asked: &[String]) -> Option<AppId> {
        if asked.len() > MAX_WORDS || asked.iter().all(|w| w.is_ascii()) {
            return None;
        }
        let mut heard = Lexicon::new();
        for (i, e) in self.all().enumerate() {
            let words = e.heard().iter().map(|a| &**a);
            let refs: Vec<&str> = words.filter(|a| telling(a).len() == asked.len()).collect();
            heard.add_all(&refs, i);
        }
        let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
        let Lookup::Found(m) = heard.lookup(&asked) else {
            return None;
        };
        // Имя совпало всё, а не одним своим словом.
        let whole = m.start == 0 && m.words_used == asked.len();
        (whole && m.score >= MIN_CONFIDENCE_CLOSE)
            .then(|| self.app_at(m.value).cloned())
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use alfred_domain::AppId;

    use super::super::AppCatalog;

    fn id(name: &str) -> AppId {
        AppId::new(name).unwrap_or_else(|| unreachable!("тестовое имя {name}"))
    }

    /// Каталог, каким его даёт индекс русской Windows: названия по-русски, английские имена
    /// только у тех, у кого есть exe или пакет.
    fn catalog() -> AppCatalog {
        let mut c = AppCatalog::builtin();
        c.extend(
            [
                ("notepad-plus", "Npp", &["Npp", "Notepad++"][..]),
                ("camera", "Камера", &["Камера", "Camera"]),
                ("code", "Visual Studio Code", &["Visual Studio Code"]),
                (
                    "premiere",
                    "Adobe Premiere Pro 2026",
                    &["Adobe Premiere Pro 2026", "Premiere Pro"],
                ),
                ("ppt", "PowerPoint", &["PowerPoint"]),
                ("discord", "Discord", &["Discord"]),
                ("writer", "LibreOffice Writer", &["LibreOffice Writer"]),
                ("calc", "LibreOffice Calc", &["LibreOffice Calc"]),
                ("obs", "OBS Studio", &["OBS Studio", "OBS"]),
                ("snip", "Ножницы", &["Ножницы", "Screen Sketch"]),
                ("wsl", "WSL Settings", &["WSL Settings"]),
                ("panel", "Control Panel", &["Control Panel"]),
                (
                    "nvidia",
                    "NVIDIA Control Panel",
                    &["NVIDIA Control Panel", "Control Panel"],
                ),
                ("viewer", "Word Viewer", &["Word Viewer"]),
                ("manuals", "Python 3.12 Manuals", &["Python 3.12 Manuals"]),
                ("python", "Python 3.12 (64-bit)", &["Python 3.12 (64-bit)"]),
                ("blender-a", "Blender 4.2", &["Blender 4.2"]),
                ("blender-b", "Blender 4.5", &["Blender 4.5"]),
                ("roblox-a", "Roblox Player", &["Roblox Player"]),
                ("roblox-b", "Roblox Studio", &["Roblox Studio"]),
            ]
            .map(|(slug, shown, words)| {
                let words = words.iter().map(|w| (*w).into()).collect();
                (id(slug), shown.into(), words, false)
            }),
        );
        c
    }

    #[test]
    fn a_program_is_found_by_the_name_the_brain_remembers() {
        let c = catalog();
        for (said, app) in [
            ("camera", "camera"),
            ("Windows Camera", "camera"),
            ("vs code", "code"),
            ("vscode", "code"),
            ("power point", "ppt"),
            ("Microsoft PowerPoint", "ppt"),
            ("premiere", "premiere"),
            ("Adobe Premiere", "premiere"),
            ("дискорд", "discord"),
            ("notepad plus plus", "notepad-plus"),
            ("control panel", "panel"),
            ("obs.exe", "obs"),
        ] {
            assert_eq!(c.named(said), Some(id(app)), "{said}");
        }
    }

    /// «Notepad++» это не «Блокнот», а «libreoffice» это две программы: угадывать нельзя.
    #[test]
    fn a_name_that_fits_two_programs_or_none_is_not_guessed() {
        let c = catalog();
        assert_eq!(c.named("notepad"), Some(id("notepad")));
        assert_eq!(c.named("notepad++"), Some(id("notepad-plus")));
        assert_eq!(c.named("python"), Some(id("python")));
        for said in [
            "libreoffice",
            "snipping tool",
            "visual paradigm",
            // Другое слово в названии это другая программа, а две версии выбирает мозг.
            "visual studio",
            "визуал студио",
            "discard",
            "word viewer pro",
            "blender",
            "roblox",
            // Последнее слово чужого названия программу не называет.
            "settings",
            "windows settings",
            "",
            "+",
        ] {
            assert_eq!(c.named(said), None, "{said}");
        }
    }

    /// Закрыть и изменить чужое по догадке нельзя: ни по началу имени, ни по звучанию.
    #[test]
    fn a_guess_never_closes_a_program() {
        let c = catalog();
        for (said, app) in [("vs code", "code"), ("power point", "ppt"), ("obs", "obs")] {
            assert_eq!(c.surely(said), Some(id(app)), "{said}");
        }
        for said in ["premiere", "дискорд", "visual studio"] {
            assert_eq!(c.surely(said), None, "{said}");
        }
    }

    #[test]
    fn the_brain_is_told_real_names_and_the_nearest_first() {
        let c = catalog();
        let all = |_: &AppId, _: &str, _: bool| true;
        let told = c.names_like("libreoffice", 400, all);
        assert!(
            told.starts_with("LibreOffice Writer; LibreOffice Calc; "),
            "{told}"
        );
        assert!(told.contains("Ножницы"), "{told}");
        assert!(c.names_like("libreoffice", 40, all).chars().count() <= 40);
    }
}
