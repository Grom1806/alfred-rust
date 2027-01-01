//! Программа из каталога, которую можно поставить.

use serde::{Deserialize, Serialize};

use crate::Target;

/// Откуда ставится.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackSource {
    /// Каталог winget.
    Winget,
    /// Магазин Microsoft.
    Store,
    /// Уже стоит: запись в списке установленных программ Windows, номер это её имя.
    Listed,
    /// Уже стоит: приложение из Магазина, номер это семейство пакета.
    Packaged,
}

/// Найденный пакет: ставится ровно он, а не «что-то с таким именем».
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Package {
    /// Название, как его пишет каталог.
    pub name: Target,
    /// Номер пакета в источнике.
    pub id: Target,
    /// Издатель: у каталога winget это начало номера, у Магазина его называет страница программы.
    pub publisher: Target,
    /// Источник.
    pub source: PackSource,
}

impl PackSource {
    /// Уже стоит на компьютере, а не лежит в каталоге.
    #[must_use]
    pub const fn stands(self) -> bool {
        matches!(self, Self::Listed | Self::Packaged)
    }
}

/// Почему программа не удаляется совсем: сам Альфред, защита, часть Windows. Это запрет, а
/// не помеха: другим путём мозг её удалять не должен.
pub const KEPT: [&str; 3] = [
    "это я сам",
    "это защита компьютера, её снимаете только вы сами",
    "это часть Windows, или она сама запрещает удаление",
];

/// Слова в названиях частей, на которых работают другие программы.
const PARTS: &[&str] = &[
    "redistributable",
    "runtime",
    "webview2",
    "net framework",
    "net sdk",
    "directx",
];
/// Слова в названиях драйверов: без них не работает само устройство.
const DRIVERS: &[&str] = &[
    "driver",
    "drivers",
    "treiber",
    "драйвер",
    "драйверы",
    "chipset",
];
/// Слова в названиях защиты компьютера.
const SHIELDS: &[&str] = &[
    "antivirus",
    "антивирус",
    "defender",
    "защитник",
    "firewall",
    "kaspersky",
    "eset",
    "avast",
    "avg",
    "avira",
    "bitdefender",
    "norton",
    "mcafee",
    "malwarebytes",
    "sophos",
    "dr web",
];

impl Package {
    /// Есть ли в названии одно из этих слов целиком.
    fn called(&self, words: &[&str]) -> bool {
        let name = self.name.as_str().to_lowercase();
        let name: Vec<&str> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let name = format!(" {} ", name.join(" "));
        words.iter().any(|w| name.contains(&format!(" {w} ")))
    }

    /// «Driver Booster» и подобные это программы о драйверах, а не драйвер: слово у них первое.
    fn is_driver_tool(&self) -> bool {
        self.name.as_str().to_lowercase().starts_with("driver")
    }

    /// О чём предупредить в вопросе об удалении: драйвер или часть, на которой работают другие.
    #[must_use]
    pub fn missed_by(&self) -> Option<&'static str> {
        if self.called(DRIVERS) && !self.is_driver_tool() {
            Some("Это драйвер, без него может не заработать устройство.")
        } else if self.called(PARTS) {
            Some("На ней работают другие программы, без неё они могут не запуститься.")
        } else {
            None
        }
    }

    /// Почему такое не удаляется даже на «да». `None`: можно спросить.
    #[must_use]
    pub fn kept(&self) -> Option<&'static str> {
        if self.called(&["alfred", "альфред"]) {
            Some(KEPT[0])
        } else if self.called(SHIELDS) {
            Some(KEPT[1])
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PackSource, Package};
    use crate::Target;

    #[test]
    fn shields_are_kept_and_drivers_and_shared_parts_are_told_about() {
        for (name, kept, shared) in [
            ("NVIDIA Графический драйвер 591.44", false, true),
            ("ESET Security", true, false),
            ("Alfred", true, false),
            (
                "Microsoft Visual C++ 2022 Redistributable (x64)",
                false,
                true,
            ),
            ("Paint.NET", false, false),
            ("Driver Booster 12", false, false),
            ("Discord", false, false),
        ] {
            let pack = Package {
                name: Target::new(name),
                id: Target::new("x"),
                publisher: Target::new(""),
                source: PackSource::Listed,
            };
            assert_eq!(
                (pack.kept().is_some(), pack.missed_by().is_some()),
                (kept, shared),
                "{name}"
            );
        }
    }
}
