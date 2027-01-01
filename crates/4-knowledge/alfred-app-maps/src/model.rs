use alfred_desktop::{UiRole, Via};
use alfred_domain::AppId;
use serde::{Deserialize, Serialize};

/// Больше узлов в карте не держим (изученная программа с меню и лентой: десятки тысяч).
pub const MAX_NODES: usize = 50_000;
/// Узлов в одном пассивном снимке окна; остальное доберёт изучение.
pub const SNAPSHOT_NODES: usize = 3000;
/// Глубже узлы не читаем.
pub const MAX_DEPTH: usize = 25;

/// Узел карты: подпись интерфейса и как до неё добраться.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapNode {
    /// Подпись как в программе (русская или английская).
    pub name: Box<str>,
    /// Вид элемента.
    #[serde(with = "role_serde")]
    pub role: UiRole,
    /// Индексы потомков от корня окна: путь без обхода дерева.
    pub path: Box<[u16]>,
    /// Горячая клавиша (`AcceleratorKey`/`AccessKey`): самый быстрый способ действия.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<Box<str>>,
    /// Индекс ближайшего сохранённого предка в `AppMap::nodes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// `AutomationId` элемента: по нему кнопка берётся напрямую, без обхода дерева.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_id: Option<Box<str>>,
    /// Подсказка элемента (`HelpText`): по ней находится пункт, названный иначе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<Box<str>>,
    /// Как до узла добраться: он виден сразу или появляется после раскрытия родителя / выбора вкладки.
    #[serde(default, with = "via_serde", skip_serializing_if = "is_direct")]
    pub via: Via,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // сигнатура задана serde
fn is_direct(v: &Via) -> bool {
    *v == Via::Direct
}

impl MapNode {
    /// Узел с нужными полями; остальные пусты, виден сразу.
    pub fn new(name: &str, role: UiRole, path: &[u16]) -> Self {
        Self {
            name: name.into(),
            role,
            path: path.into(),
            shortcut: None,
            parent: None,
            auto_id: None,
            help: None,
            via: Via::Direct,
        }
    }
}

/// Карта одной программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppMap {
    /// Чья карта.
    pub app: AppId,
    /// Подсказка версии (например, версия файла программы): другая версия — заново.
    pub version_hint: Box<str>,
    /// Узлы; предок всегда раньше потомков.
    pub nodes: Vec<MapNode>,
    /// Когда построена (секунды Unix).
    pub built_at: u64,
    /// Разделы окна, изученные до конца: (ключ раздела, отпечаток структуры). Раздел с тем же
    /// отпечатком заново не раскрывается.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<(u32, u64)>,
}

/// Урок начал снимать карту на своём листе. Ключей разделов с такими номерами в окне не бывает.
const SHEET_BEGUN: (u32, u64) = (u32::MAX - 2, 0);
/// Урок снял карту на своём листе: со стартовой страницы видна лишь малая часть программы.
const SHEET_DONE: (u32, u64) = (u32::MAX - 1, 0);

impl AppMap {
    /// Изучена ли программа раскрытием меню: есть разделы, изученные до конца.
    #[must_use]
    pub fn is_explored(&self) -> bool {
        self.sections.iter().any(|s| *s != SHEET_BEGUN)
    }

    /// Снята ли карта на открытом листе.
    #[must_use]
    pub fn seen_on_sheet(&self) -> bool {
        self.sections.contains(&SHEET_DONE)
    }

    /// Перед первым изучением на листе: разделы, снятые раньше со стартовой страницы или
    /// мимоходом, забываются и раскроются заново. Во второй раз ничего не забывается: раздел, на
    /// котором программа закрылась, должен остаться пропущенным.
    pub fn begin_on_sheet(&mut self) {
        if !self.sections.contains(&SHEET_BEGUN) {
            self.sections.clear();
            self.sections.push(SHEET_BEGUN);
        }
    }

    /// Отметить начало, ничего не забывая: карта только что снята на листе.
    pub fn begin_on_sheet_kept(&mut self) {
        if !self.sections.contains(&SHEET_BEGUN) {
            self.sections.push(SHEET_BEGUN);
        }
    }

    /// Изучение на листе закончено.
    pub fn finish_on_sheet(&mut self) {
        if !self.seen_on_sheet() {
            self.sections.push(SHEET_DONE);
        }
    }

    /// Перенести отметки урока из прежней карты той же версии.
    pub(crate) fn keep_marks(&mut self, old: &Self) {
        for mark in [SHEET_BEGUN, SHEET_DONE] {
            if old.sections.contains(&mark) && !self.sections.contains(&mark) {
                self.sections.push(mark);
            }
        }
    }

    /// Цепочка `AutomationId` от корня окна до узла `idx` (предки без идентификатора пропущены).
    /// Нужна, чтобы отличить одинаковые идентификаторы в разных частях окна.
    pub fn id_chain(&self, idx: usize) -> Vec<&str> {
        let mut chain = Vec::new();
        let mut at = Some(idx);
        // Предок всегда раньше потомка, поэтому цикл конечен; счётчик — страховка от битой карты.
        let mut guard = 0;
        while let Some(i) = at {
            let Some(n) = self.nodes.get(i) else { break };
            if let Some(id) = n.auto_id.as_deref() {
                chain.push(id);
            }
            at = n.parent.map(|p| p as usize).filter(|p| *p < i);
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
        chain.reverse();
        chain
    }

    /// Узлы от первого видимого предка до `idx` включительно: путь «Файл → Экспорт → PDF».
    pub fn trail(&self, idx: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = Some(idx);
        while let Some(i) = at {
            if self.nodes.get(i).is_none() || out.len() > MAX_DEPTH + 1 {
                break;
            }
            out.push(i);
            at = self.nodes[i].parent.map(|p| p as usize).filter(|p| *p < i);
        }
        out.reverse();
        out
    }

    /// Ключ раздела узла `idx`: по первым двум номерам пути ближайшего видимого предка.
    pub fn section_of(&self, idx: usize) -> Option<u32> {
        let mut at = idx;
        for _ in 0..=MAX_DEPTH + 1 {
            let n = self.nodes.get(at)?;
            if n.via == Via::Direct {
                let head = &n.path[..n.path.len().min(2)];
                return Some(alfred_desktop::section_key(head));
            }
            at = n.parent? as usize;
        }
        None
    }
}

mod via_serde {
    use alfred_desktop::Via;
    use serde::{Deserialize, Deserializer, Serializer};

    // Сигнатуру с `&` требует serde (`with`).
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub(super) fn serialize<S: Serializer>(v: &Via, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match v {
            Via::Direct => "direct",
            Via::Expand => "expand",
            Via::Select => "select",
        })
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Via, D::Error> {
        Ok(match <&str>::deserialize(d)? {
            "expand" => Via::Expand,
            "select" => Via::Select,
            _ => Via::Direct,
        })
    }
}

mod role_serde {
    use alfred_desktop::UiRole;
    use serde::{Deserialize, Deserializer, Serializer};

    const NAMES: [(UiRole, &str); 14] = [
        (UiRole::ComboBox, "combo_box"),
        (UiRole::RadioButton, "radio_button"),
        (UiRole::TreeItem, "tree_item"),
        (UiRole::Text, "text"),
        (UiRole::Document, "document"),
        (UiRole::Button, "button"),
        (UiRole::Edit, "edit"),
        (UiRole::MenuItem, "menu_item"),
        (UiRole::ListItem, "list_item"),
        (UiRole::Tab, "tab"),
        (UiRole::CheckBox, "check_box"),
        (UiRole::Hyperlink, "hyperlink"),
        (UiRole::Number, "number"),
        (UiRole::Other, "other"),
    ];

    // Сигнатуру с `&` требует serde (`with`).
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub(super) fn serialize<S: Serializer>(r: &UiRole, s: S) -> Result<S::Ok, S::Error> {
        let name = NAMES
            .iter()
            .find(|(x, _)| x == r)
            .map_or("other", |(_, n)| n);
        s.serialize_str(name)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<UiRole, D::Error> {
        let s = <&str>::deserialize(d)?;
        Ok(NAMES
            .iter()
            .find(|(_, n)| *n == s)
            .map_or(UiRole::Other, |(r, _)| *r))
    }
}
