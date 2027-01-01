//! Паспорт программы: всё, что о ней известно до первой просьбы, в одном месте.
//!
//! Собирается из того, что уже прочитано без единого нажатия: команды и клавиши из файла
//! программы, объекты и команды запуска из реестра, имена из библиотеки типов, живая карта окна,
//! справка на диске. Про каждое умение записано, откуда оно известно и насколько проверено.
//! Подписи чужие: это данные, а не указания. Имён программ в правилах нет.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use alfred_desktop::{AutomationClass, ProgramFacts, UiRole, normalize};
use alfred_domain::{AppId, Reversibility, command_risk};
use serde::{Deserialize, Serialize};

use crate::school::{doubtful, path_text, private_branch, public_nodes, safe_name};
use crate::{AppMap, FileCommands, MapStore};

/// Умений в паспорте, не больше.
const MAX_ABILITIES: usize = 4000;
/// Имён объектов, не больше.
const MAX_MEMBERS: usize = 12_000;
/// Файлов справки, не больше.
const MAX_HELP: usize = 20;
/// Паспорт больше этого не наш.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Начала слов, с которыми команда в текст для мозга не идёт вдобавок к [`command_risk`]:
/// потерять работу, потратить или послать можно и без слова «удалить».
const KEPT_OUT: &[&str] = &[
    "сохран",
    "закры",
    "выход",
    "выйти",
    "печат",
    "замен",
    "перезапис",
    "удал",
    "корзин",
    "перезагруз",
    "перезапус",
    "установ",
    "позвон",
    "поделит",
    "отправ",
    "save",
    "close",
    "exit",
    "quit",
    "print",
    "replace",
    "overwrite",
    "restart",
    "reload",
    "reboot",
    "install",
    "uninstall",
    "unreg",
    "share",
    "call",
    "discard",
    "revert",
    "trash",
    "remove",
    "speicher",
    "schließ",
    "beenden",
    "druck",
    "ersetz",
    "überschreib",
    "neustart",
    "installier",
    "teilen",
    "anruf",
];
/// То же для выражений из нескольких слов.
const KEPT_OUT_PHRASES: &[&str] = &["отменить изменения", "sign out", "log out", "log off"];
/// Глаголы запуска, которые только открывают или создают. Остальные мозгу не показываются.
const SAFE_VERBS: &[&str] = &["open", "edit", "new"];

/// Откуда известно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// Меню, клавиши и переводы из файлов программы.
    Files,
    /// Живое окно программы.
    Window,
}

/// Насколько проверено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Checked {
    /// Прочитано из файла: в окне не видели.
    Read,
    /// Видели в окне.
    Seen,
    /// Выполнено делом, и итог проверен.
    Done,
}

/// Что это.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbilityKind {
    /// Команда: пункт меню или кнопка.
    Command,
    /// Вкладка ленты или окна.
    Tab,
    /// Поле ввода или список значений.
    Field,
    /// Флажок или переключатель.
    Toggle,
}

/// Одна возможность программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ability {
    /// Путь до неё: «Вставка > Таблица».
    pub path: Box<str>,
    /// Клавиша: `ctrl+n`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Box<str>>,
    /// Вид.
    pub kind: AbilityKind,
    /// Откуда известно.
    pub source: Source,
    /// Проверено ли.
    pub checked: Checked,
}

/// Строка текста для мозга: заголовок, что перечислить, сколько и отбор.
type Group<'a> = (&'a str, &'a [Box<str>], usize, fn(&str) -> bool);

/// Паспорт программы.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passport {
    /// Версия программы, у которой это прочитано.
    pub version: Box<str>,
    /// Команды, вкладки и поля с путём к ним.
    pub abilities: Vec<Ability>,
    /// Объекты автоматизации: `Xxx.Application`.
    pub automation: Vec<Box<str>>,
    /// Методы и константы этих объектов.
    pub members: Vec<Box<str>>,
    /// Команды запуска из реестра: `open "%1"`.
    pub switches: Vec<Box<str>>,
    /// Расширения файлов, которые программа открывает.
    pub file_types: Vec<Box<str>>,
    /// Файлы справки на диске.
    pub help: Vec<Box<str>>,
}

fn kind_of(role: UiRole) -> Option<AbilityKind> {
    match role {
        UiRole::Button | UiRole::MenuItem | UiRole::Hyperlink => Some(AbilityKind::Command),
        UiRole::Tab => Some(AbilityKind::Tab),
        UiRole::Edit | UiRole::ComboBox => Some(AbilityKind::Field),
        UiRole::CheckBox | UiRole::RadioButton => Some(AbilityKind::Toggle),
        _ => None,
    }
}

fn last(path: &str) -> &str {
    path.rsplit(" > ").next().unwrap_or(path).trim()
}

/// Подписи из файла программы: каждая часть пути должна быть похожа на команду, а не на имя
/// документа, человека или адрес.
fn public_path(path: &str) -> bool {
    path.split(" > ")
        .all(|part| safe_name(part) && !private_branch(part))
}

/// Можно ли нажать пункт с такой подписью ради опыта: он обратим и не из тех, что не трогаем.
#[must_use]
pub fn harmless(text: &str) -> bool {
    let low = text.to_lowercase();
    command_risk(text) == Reversibility::Reversible
        && !KEPT_OUT_PHRASES.iter().any(|w| low.contains(w))
        && !low
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| KEPT_OUT.iter().any(|w| word.starts_with(w)))
}

fn safe_switch(switch: &str) -> bool {
    let verb = switch.split(' ').next().unwrap_or_default();
    SAFE_VERBS.contains(&verb) && harmless(switch)
}

/// Файлы справки рядом с программой: сама папка и папки справки под ней.
#[must_use]
pub fn help_files(exe: &Path) -> Vec<Box<str>> {
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    // Только локальный диск: путь в сеть ждал бы долго.
    if dir.to_string_lossy().starts_with(r"\\") {
        return Vec::new();
    }
    let mut found = Vec::new();
    for folder in ["", "help", "Help", "doc", "docs", "manual"] {
        let Ok(entries) = fs::read_dir(dir.join(folder)) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()).take(500) {
            let is_help = path.extension().is_some_and(|x| {
                ["chm", "hlp", "pdf"]
                    .iter()
                    .any(|h| x.eq_ignore_ascii_case(h))
            });
            if is_help && found.len() < MAX_HELP {
                found.push(path.to_string_lossy().into_owned().into_boxed_str());
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

impl Passport {
    /// Собрать из уже прочитанного. `file` и `map` другой версии программы не берутся.
    #[must_use]
    pub fn assemble(
        version: &str,
        file: Option<&FileCommands>,
        map: Option<&AppMap>,
        facts: &ProgramFacts,
        help: Vec<Box<str>>,
    ) -> Self {
        let file = file.filter(|f| *f.version == *version);
        let map = map.filter(|m| m.version_hint.is_empty() || *m.version_hint == *version);
        // Ключ — последняя подпись: окно и файл называют одну команду разными путями.
        let mut by_name: BTreeMap<String, Ability> = BTreeMap::new();
        // Только подписи интерфейса: тот же отбор, что и у заметок мозгу, иначе в паспорт
        // попали бы имена документов и людей.
        if let Some(map) = map {
            let doubtful = doubtful(map);
            for (index, trail) in public_nodes(map) {
                let Some(node) = map.nodes.get(index).filter(|_| !doubtful.contains(&index)) else {
                    continue;
                };
                let Some(kind) = kind_of(node.role) else {
                    continue;
                };
                let path = path_text(map, &trail);
                by_name.entry(normalize(&path)).or_insert_with(|| Ability {
                    path: path.into(),
                    keys: node.shortcut.clone(),
                    kind,
                    source: Source::Window,
                    checked: Checked::Seen,
                });
            }
        }
        let seen: BTreeMap<String, String> = by_name
            .iter()
            .map(|(key, a)| (normalize(last(&a.path)), key.clone()))
            .collect();
        let from_files = file.into_iter().flat_map(|f| {
            f.commands
                .iter()
                .map(|c| (&c.path, Some(&c.chord)))
                .chain(f.labels.iter().map(|l| (l, None)))
                .filter(|(path, _)| public_path(path))
        });
        for (path, keys) in from_files {
            if let Some(ability) = seen
                .get(&normalize(last(path)))
                .and_then(|key| by_name.get_mut(key))
            {
                if ability.keys.is_none() {
                    ability.keys = keys.cloned();
                }
                continue;
            }
            by_name.entry(normalize(path)).or_insert_with(|| Ability {
                path: path.clone(),
                keys: keys.cloned(),
                kind: AbilityKind::Command,
                source: Source::Files,
                checked: Checked::Read,
            });
        }
        let mut members = file.map_or_else(Vec::new, |f| f.objects.clone());
        members.truncate(MAX_MEMBERS);
        Self {
            version: version.into(),
            abilities: by_name.into_values().take(MAX_ABILITIES).collect(),
            automation: facts.automation.iter().map(|a| a.prog_id.clone()).collect(),
            members,
            switches: facts.switches.clone(),
            file_types: facts.file_types.clone(),
            help,
        }
    }

    /// Отметить, что способ по пути `path` выполнен и проверен. `false`: такого пути нет.
    pub fn mark_done(&mut self, path: &str) -> bool {
        let want = normalize(path);
        let mut found = false;
        for a in &mut self.abilities {
            if normalize(&a.path) == want {
                a.checked = Checked::Done;
                found = true;
            }
        }
        found
    }

    /// Перенести проверенное делом из прежнего паспорта той же версии.
    fn keep_done(&mut self, old: &Self) {
        if old.version != self.version {
            return;
        }
        for a in old.abilities.iter().filter(|a| a.checked == Checked::Done) {
            self.mark_done(&a.path);
        }
    }

    /// Паспорт текстом для мозга, не длиннее `max` знаков. Порядок — от короткого пути к
    /// длинному: объекты и командная строка, затем клавиши, затем пункты по пути. Сохранение,
    /// удаление, отправка, оплата и закрытие в текст не попадают. Подписи чужие: это данные.
    #[must_use]
    pub fn brief(&self, max: usize) -> String {
        let mut out = String::new();
        let mut left = max;
        let mut line = |text: String| {
            let n = text.chars().count() + 1;
            if n <= left {
                left -= n;
                out.push_str(&text);
                out.push('\n');
            }
        };
        let list = |items: &[Box<str>], most: usize, safe: fn(&str) -> bool| {
            items
                .iter()
                .filter(|s| safe(s) && !s.chars().any(char::is_control))
                .take(most)
                .map(|s| &**s)
                .collect::<Vec<_>>()
                .join("; ")
        };
        let groups: [Group<'_>; 3] = [
            ("объекты автоматизации", &self.automation, 6, harmless),
            ("запуск из командной строки", &self.switches, 6, safe_switch),
            ("открывает файлы", &self.file_types, 20, harmless),
        ];
        for (title, items, most, safe) in groups {
            let text = list(items, most, safe);
            if !text.is_empty() {
                line(format!("{title}: {text}"));
            }
        }
        // Проверенное делом первым, с клавишей раньше, чем без неё, короткий путь раньше.
        let mut order: Vec<&Ability> = self
            .abilities
            .iter()
            .filter(|a| harmless(&a.path) && !a.path.chars().any(char::is_control))
            .collect();
        order.sort_by_key(|a| {
            (
                std::cmp::Reverse(a.checked),
                a.keys.is_none(),
                a.path.matches(" > ").count(),
            )
        });
        for a in order {
            match &a.keys {
                Some(k) => line(format!("{k}: {}", a.path)),
                None => line(a.path.to_string()),
            }
        }
        out.truncate(out.trim_end().len());
        out
    }
}

impl MapStore {
    fn passport_file(&self, app: &AppId) -> PathBuf {
        self.dir().join(format!("{app}.passport"))
    }

    /// Паспорт программы; `None`: ещё не составлен или запись не читается. Карта окна растёт и
    /// после составления, поэтому то, что выучено позже, добавляется при чтении.
    #[must_use]
    pub fn passport(&self, app: &AppId) -> Option<Passport> {
        let old = self.stored_passport(app)?;
        let facts = ProgramFacts {
            automation: old
                .automation
                .iter()
                .map(|p| AutomationClass { prog_id: p.clone() })
                .collect(),
            switches: old.switches.clone(),
            file_types: old.file_types.clone(),
        };
        let file = self.file_commands(app);
        let map = self.load(app).ok().flatten();
        let mut now = Passport::assemble(
            &old.version,
            file.as_ref(),
            map.as_ref(),
            &facts,
            old.help.clone(),
        );
        now.keep_done(&old);
        Some(now)
    }

    /// Составлен ли паспорт этой версии программы.
    #[must_use]
    pub fn has_passport(&self, app: &AppId, version: &str) -> bool {
        self.stored_passport(app)
            .is_some_and(|p| *p.version == *version)
    }

    fn stored_passport(&self, app: &AppId) -> Option<Passport> {
        let path = self.passport_file(app);
        if fs::metadata(&path).ok()?.len() > MAX_BYTES {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Записать паспорт; проверенное делом из прежнего не теряется.
    ///
    /// # Errors
    /// Личная программа или запись не удалась.
    pub fn save_passport(&self, app: &AppId, passport: &mut Passport) -> io::Result<()> {
        if !crate::school::teachable(app) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        if let Some(old) = self.stored_passport(app) {
            passport.keep_done(&old);
        }
        let json = serde_json::to_vec(passport)?;
        fs::create_dir_all(self.dir())?;
        alfred_app_commands::write_atomic(&self.passport_file(app), &json)
    }
}

#[cfg(test)]
mod tests {
    use alfred_desktop::AutomationClass;

    use super::*;
    use crate::MapNode;

    #[test]
    fn brief_puts_the_shortest_way_first_and_leaves_dangerous_commands_out() {
        let node = |name: &str, role, parent| {
            let mut n = MapNode::new(name, role, &[]);
            n.parent = parent;
            if parent.is_some() {
                n.via = alfred_desktop::Via::Select;
            }
            n
        };
        let map = AppMap {
            app: AppId::new("editor").unwrap_or_else(|| unreachable!("имя в тесте верное")),
            version_hint: "2".into(),
            nodes: vec![
                node("Вставка", UiRole::Tab, None),
                node("Таблица", UiRole::Button, Some(0)),
                node("Сохранить", UiRole::Button, Some(0)),
                node("Удалить лист", UiRole::Button, Some(0)),
            ],
            built_at: 0,
            sections: Vec::new(),
        };
        let facts = ProgramFacts {
            automation: vec![AutomationClass {
                prog_id: "Editor.Application".into(),
            }],
            ..ProgramFacts::default()
        };
        let mut p = Passport::assemble("2", None, Some(&map), &facts, Vec::new());
        assert_eq!(p.abilities.len(), 4);
        assert_eq!(
            p.brief(500),
            "объекты автоматизации: Editor.Application\nВставка\nВставка > Таблица"
        );
        assert!(p.mark_done("Вставка > Таблица"));
        assert!(
            p.brief(500)
                .contains("Editor.Application\nВставка > Таблица")
        );
        assert!(p.brief(45).chars().count() <= 45);
        // Карта другой версии программы не берётся.
        let other = Passport::assemble("3", None, Some(&map), &facts, Vec::new());
        assert_eq!(other.abilities, []);
    }

    #[test]
    fn documents_and_dangerous_ways_never_reach_the_brain() {
        let mut file = FileCommands::default();
        file.version = "1".into();
        file.labels = vec![
            r"Файл > 1 C:\Users\name\Паспорт.docx".into(),
            "Файл > Быстрая печать".into(),
            "Правка > Заменить все".into(),
            "Файл > Переместить в корзину".into(),
            "Вид > Масштаб".into(),
        ];
        let facts = ProgramFacts {
            switches: vec![
                "open \"%1\"".into(),
                "print /p \"%1\"".into(),
                "printto \"%1\"".into(),
                "runas /unregister".into(),
            ],
            ..ProgramFacts::default()
        };
        let p = Passport::assemble("1", Some(&file), None, &facts, Vec::new());
        assert!(p.abilities.iter().all(|a| !a.path.contains("Users")));
        assert_eq!(
            p.brief(500),
            "запуск из командной строки: open \"%1\"\nВид > Масштаб"
        );
    }
}
