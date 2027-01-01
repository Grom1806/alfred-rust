//! Типы ответов проб. PowerShell печатает один объект вместо массива из одного элемента и `null`
//! вместо пустого: читаем и так, и так.

use serde::{Deserialize, Deserializer};

/// Один элемент или список.
#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    Many(Vec<T>),
    One(T),
}

fn lenient<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match Option::<OneOrMany<T>>::deserialize(d)? {
        None => Vec::new(),
        Some(OneOrMany::Many(v)) => v,
        Some(OneOrMany::One(x)) => vec![x],
    })
}

/// Строка журнала событий.
#[derive(Debug, Deserialize)]
pub(crate) struct EventRow {
    /// `ProviderName`.
    pub(crate) p: String,
    /// `Id`.
    pub(crate) i: u32,
    /// `Level`.
    #[serde(default)]
    pub(crate) l: u8,
    /// Возраст в часах.
    #[serde(default)]
    pub(crate) h: i64,
    /// Первый параметр события (служба, программа).
    #[serde(default)]
    pub(crate) a: Option<String>,
}

/// Список строк любой пробы.
#[derive(Debug, Deserialize)]
#[serde(transparent, bound = "T: Deserialize<'de>")]
pub(crate) struct Many<T>(#[serde(deserialize_with = "lenient")] pub(crate) Vec<T>);

/// Список событий.
#[derive(Debug, Default, Deserialize)]
#[serde(transparent)]
pub(crate) struct Events(#[serde(deserialize_with = "lenient")] pub(crate) Vec<EventRow>);

/// Состояние Защитника.
#[derive(Debug, Deserialize)]
pub(crate) struct DefStatus {
    pub(crate) svc: bool,
    pub(crate) av: bool,
    pub(crate) rt: bool,
    /// Возраст сигнатур в днях.
    #[serde(default)]
    pub(crate) sig: i64,
}

/// Угроза из истории Защитника.
#[derive(Debug, Deserialize)]
pub(crate) struct Threat {
    #[serde(default)]
    pub(crate) n: String,
    /// Угроза ещё активна.
    pub(crate) act: bool,
    /// Возраст обнаружения в часах, если известен.
    #[serde(default)]
    pub(crate) h: Option<i64>,
}

/// Ответ пробы Защитника.
#[derive(Debug, Deserialize)]
pub(crate) struct DefenderData {
    #[serde(default)]
    pub(crate) st: Option<DefStatus>,
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) threats: Vec<Threat>,
    /// Антивирусы центра безопасности; `None` — не удалось прочитать.
    #[serde(default, deserialize_with = "lenient_opt")]
    pub(crate) other: Option<Vec<String>>,
}

fn lenient_opt<'de, D>(d: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(
        Option::<OneOrMany<String>>::deserialize(d)?.map(|v| match v {
            OneOrMany::Many(v) => v,
            OneOrMany::One(x) => vec![x],
        }),
    )
}

/// Том.
#[derive(Debug, Deserialize)]
pub(crate) struct Volume {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) size: u64,
    #[serde(default)]
    pub(crate) free: u64,
}

/// Физический диск.
#[derive(Debug, Deserialize)]
pub(crate) struct Physical {
    #[serde(default)]
    pub(crate) name: String,
    /// 0 здоров, 1 предупреждение, 2 неисправен, 5 неизвестно.
    #[serde(default)]
    pub(crate) health: Option<i32>,
}

/// Ответ пробы дисков.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct DiskData {
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) vols: Vec<Volume>,
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) phys: Vec<Physical>,
}

/// Ответ пробы перезагрузки.
#[derive(Debug, Deserialize)]
pub(crate) struct RebootData {
    pub(crate) cbs: bool,
    pub(crate) wu: bool,
    /// Суток с последней загрузки.
    #[serde(default)]
    pub(crate) up: Option<i64>,
}

/// Элемент автозагрузки.
#[derive(Debug, Deserialize)]
pub(crate) struct StartRow {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) cmd: String,
}

/// Список автозагрузки.
#[derive(Debug, Default, Deserialize)]
#[serde(transparent)]
pub(crate) struct Startup(#[serde(deserialize_with = "lenient")] pub(crate) Vec<StartRow>);

/// Звуковое устройство.
#[derive(Debug, Deserialize)]
pub(crate) struct SoundDev {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) status: String,
    /// Код ошибки диспетчера устройств; 0 — всё хорошо.
    #[serde(default)]
    pub(crate) code: i32,
}

/// Ответ пробы звука.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct AudioData {
    #[serde(default)]
    pub(crate) svc: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub(crate) dev: Vec<SoundDev>,
}
