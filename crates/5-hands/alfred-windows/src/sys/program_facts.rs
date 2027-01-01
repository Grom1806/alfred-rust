//! Что реестр знает о программе: объекты автоматизации, ключи запуска, типы файлов. Только
//! чтение (`KEY_READ`): ничего не пишется, не запускается и COM-объекты не создаются.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use ::windows::Win32::Storage::FileSystem::GetLongPathNameW;
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY,
    KEY_WOW64_64KEY, REG_SAM_FLAGS, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegEnumValueW,
    RegGetValueW, RegOpenKeyExW,
};
use ::windows::core::{HSTRING, PWSTR};
use alfred_desktop::{AutomationClass, ProgramFacts};

use crate::command_line;

/// Записей в каждом списке, не больше.
const MAX_ITEMS: usize = 64;
/// Команда длиннее этого нам не интересна.
const MAX_VALUE: usize = 1024;
/// Срок на обход `CLSID` одного вида реестра: там тысячи разделов.
const CLSID_BUDGET: Duration = Duration::from_millis(700);
/// Срок на обход расширений.
const EXTENSION_BUDGET: Duration = Duration::from_millis(500);

/// Открытый на чтение раздел, закрывается сам.
struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, path: &str, sam: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: строка пути живёт на время вызова, `key` — выходная переменная на стеке.
        let got = unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, sam, &raw mut key) };
        (got == ERROR_SUCCESS).then_some(Self(key))
    }

    /// Раздел внутри `HKEY_CLASSES_ROOT`.
    fn class(path: &str) -> Option<Self> {
        Self::open(HKEY_CLASSES_ROOT, path, KEY_READ)
    }

    /// Значение по умолчанию; `REG_EXPAND_SZ` система раскрывает сама.
    fn default_text(&self) -> Option<String> {
        let mut buf = [0u16; MAX_VALUE];
        let mut bytes = u32::try_from(size_of_val(&buf)).unwrap_or(0);
        // SAFETY: буфер и его размер в байтах согласованы; только чтение.
        let got = unsafe {
            RegGetValueW(
                self.0,
                None,
                None,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&raw mut bytes),
            )
        };
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
        (got == ERROR_SUCCESS && !text.is_empty()).then_some(text)
    }

    /// Имя подраздела по номеру. `None` — подразделы кончились.
    fn subkey(&self, index: u32) -> Option<String> {
        subkey_of(self.0, index)
    }

    /// Имя значения по номеру. `None` — значения кончились; длинное имя даёт пустую строку.
    fn value_name(&self, index: u32) -> Option<String> {
        let mut name = [0u16; 256];
        let mut len = 256;
        // SAFETY: буфер и его длина согласованы; данные значения не запрашиваются.
        let got = unsafe {
            RegEnumValueW(
                self.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &raw mut len,
                None,
                None,
                None,
                None,
            )
        };
        match got {
            ERROR_SUCCESS => Some(String::from_utf16_lossy(
                &name[..(len as usize).min(name.len())],
            )),
            ERROR_MORE_DATA => Some(String::new()),
            _ => None,
        }
    }
}

/// Имя подраздела по номеру. `None` — подразделы кончились. Отдельно от [`Key`]: системный
/// корень `HKEY_CLASSES_ROOT` не наш, и закрывать его нельзя.
fn subkey_of(key: HKEY, index: u32) -> Option<String> {
    // Имя раздела не длиннее 255 знаков.
    let mut name = [0u16; 256];
    let mut len = 256;
    // SAFETY: буфер и его длина согласованы, переменные живут на время вызова.
    let got = unsafe {
        RegEnumKeyExW(
            key,
            index,
            Some(PWSTR(name.as_mut_ptr())),
            &raw mut len,
            None,
            None,
            None,
            None,
        )
    };
    (got == ERROR_SUCCESS)
        .then(|| String::from_utf16_lossy(&name[..(len as usize).min(name.len())]))
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: раздел открыт нами и закрывается один раз.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Путь для сравнения. Короткие имена `PROGRA~1` раскрываются, но не на сетевом диске: там
/// пришлось бы долго ждать.
fn comparable(path: &str) -> String {
    if path.contains('~') && !super::drive::on_network(Path::new(path)) {
        let mut long = [0u16; MAX_VALUE];
        // SAFETY: строка пути живёт на время вызова, длину буфера передаёт срез.
        let len = unsafe { GetLongPathNameW(&HSTRING::from(path), Some(&mut long)) } as usize;
        if (1..long.len()).contains(&len) {
            return command_line::normalize(&String::from_utf16_lossy(&long[..len]));
        }
    }
    command_line::normalize(path)
}

/// Аргументы команды, если она запускает именно `exe`.
fn arguments<'a>(command: &'a str, exe: &str) -> Option<&'a str> {
    let (program, args) = command_line::split(command)?;
    let program = command_line::expand(program, |name| std::env::var(name).ok());
    command_line::same_program(&comparable(&program), exe).then_some(args)
}

/// Собрать `verb args` из `<path>\shell`. `true` — команда `open` запускает эту программу.
fn verbs(path: &str, exe: &str, switches: &mut BTreeSet<Box<str>>) -> bool {
    let Some(shell) = Key::class(&format!("{path}\\shell")) else {
        return false;
    };
    let mut opens = false;
    for verb in (0..).map_while(|i| shell.subkey(i)).take(MAX_ITEMS) {
        let command = Key::open(shell.0, &format!("{verb}\\command"), KEY_READ)
            .and_then(|key| key.default_text());
        if let Some(args) = command.as_deref().and_then(|c| arguments(c, exe)) {
            opens |= verb.eq_ignore_ascii_case("open");
            switches.insert(command_line::switch(&verb, args));
        }
    }
    opens
}

/// `ProgID` классов, чей `LocalServer32` — эта программа, в одном виде реестра.
fn automation(view: REG_SAM_FLAGS, exe: &str, out: &mut BTreeSet<Box<str>>) {
    let sam = KEY_READ | view;
    let Some(classes) = Key::open(HKEY_CLASSES_ROOT, "CLSID", sam) else {
        return;
    };
    let deadline = Instant::now() + CLSID_BUDGET;
    for id in (0..).map_while(|i| classes.subkey(i)) {
        if Instant::now() > deadline {
            break;
        }
        let read = |name: &str| {
            Key::open(classes.0, &format!("{id}\\{name}"), sam).and_then(|k| k.default_text())
        };
        if read("LocalServer32").is_some_and(|c| arguments(&c, exe).is_some())
            // Имя без номера версии переживает обновление программы.
            && let Some(prog_id) = read("VersionIndependentProgID").or_else(|| read("ProgID"))
        {
            out.insert(prog_id.into());
        }
    }
}

/// Расширения, чей `ProgID` по умолчанию открывается этой программой.
fn extensions(
    exe: &str,
    seen: &mut HashSet<String>,
    types: &mut BTreeSet<Box<str>>,
    switches: &mut BTreeSet<Box<str>>,
) {
    let deadline = Instant::now() + EXTENSION_BUDGET;
    // Ответ по уже проверенному `ProgID`: на один часто ссылаются десятки расширений.
    let mut opening = HashSet::new();
    for name in (0..).map_while(|i| subkey_of(HKEY_CLASSES_ROOT, i)) {
        if Instant::now() > deadline {
            break;
        }
        if !name.starts_with('.') {
            continue;
        }
        let Some(prog_id) = Key::class(&name).and_then(|k| k.default_text()) else {
            continue;
        };
        if seen.insert(prog_id.clone()) && verbs(&prog_id, exe, switches) {
            opening.insert(prog_id.clone());
        }
        if opening.contains(&prog_id) {
            types.insert(name.to_lowercase().into());
        }
    }
}

/// Раздел программ, которые Windows запускает по имени (окно «Выполнить»).
const APP_PATHS: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths";
/// Разделов `App Paths` не больше этого: у обычного компьютера их десятки.
const MAX_APP_PATHS: usize = 512;

/// Полные пути программ из `App Paths`.
pub(crate) fn app_paths() -> Vec<String> {
    let mut out = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let Some(list) = Key::open(root, APP_PATHS, KEY_READ) else {
            continue;
        };
        out.extend(
            (0..)
                .map_while(|i| list.subkey(i))
                .take(MAX_APP_PATHS)
                .filter_map(|name| Key::open(list.0, &name, KEY_READ)?.default_text())
                .map(|path| path.trim_matches('"').to_owned()),
        );
    }
    out
}

/// Всё, что реестр знает о программе `exe`.
pub(crate) fn program_facts(exe: &Path) -> ProgramFacts {
    let (Some(path), Some(name)) = (exe.to_str(), exe.file_name().and_then(|n| n.to_str())) else {
        return ProgramFacts::default();
    };
    let exe = comparable(path);
    let mut classes = BTreeSet::new();
    let mut switches = BTreeSet::new();
    let mut types = BTreeSet::new();

    let application = format!("Applications\\{name}");
    verbs(&application, &exe, &mut switches);
    if let Some(supported) = Key::class(&format!("{application}\\SupportedTypes")) {
        types.extend(
            (0..)
                .map_while(|i| supported.value_name(i))
                .filter(|v| v.starts_with('.'))
                .take(MAX_ITEMS)
                .map(|v| v.to_lowercase().into_boxed_str()),
        );
    }

    for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
        automation(view, &exe, &mut classes);
    }
    let mut seen = HashSet::new();
    for prog_id in &classes {
        if seen.insert(prog_id.to_string()) {
            verbs(prog_id, &exe, &mut switches);
        }
    }
    extensions(&exe, &mut seen, &mut types, &mut switches);

    ProgramFacts {
        automation: classes
            .into_iter()
            .take(MAX_ITEMS)
            .map(|prog_id| AutomationClass { prog_id })
            .collect(),
        switches: switches.into_iter().take(MAX_ITEMS).collect(),
        file_types: types.into_iter().take(MAX_ITEMS).collect(),
    }
}
