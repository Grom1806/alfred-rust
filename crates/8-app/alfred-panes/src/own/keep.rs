//! Память одного окна: описание, по которому его собрали, и что хозяин в нём сделал.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::flow::Part;
use super::plan::Plan;
use crate::store::Store;

/// Столько частей, пропавших из описания, ещё ждут, что их вернут.
const LOST: usize = 40;

/// Запись окна.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Kept {
    /// Чья она: у файла вместо имени отпечаток.
    name: String,
    /// Каким окно было, и поставил ли этот размер сам хозяин.
    pub(super) size: Option<[f32; 2]>,
    pub(super) led: bool,
    pub(super) blocks: Value,
    pub(super) parts: Vec<Part>,
    /// Каким окно было на экране: это читает Альфред, когда о закрытом окне спрашивают.
    inside: Value,
}

/// Имя записи. В имени окна могут быть любые знаки, а в имени файла нет, поэтому это отпечаток.
fn file(name: &str) -> String {
    let start = 0xCBF2_9CE4_8422_2325_u64;
    let print = name.to_lowercase().bytes().fold(start, |print, byte| {
        (print ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    });
    format!("own-{print:016x}")
}

/// Описание без слов «пустить сразу»: открыли окно снова, и таймер ждёт, пока его пустят.
fn still(blocks: &Value) -> Value {
    match blocks {
        Value::Array(all) => all.iter().map(still).collect(),
        Value::Object(map) => {
            let kept = map
                .iter()
                .filter(|(key, _)| !matches!(&***key, "go" | "start"));
            Value::Object(kept.map(|(k, value)| (k.clone(), still(value))).collect())
        }
        other => other.clone(),
    }
}

impl Kept {
    /// Прочитать запись этого окна. Её нет, она испорчена или чужая: окно начинает с чистого листа.
    pub(super) fn read(store: &Store, name: &str) -> Self {
        let kept: Self = store.read(&file(name));
        if kept.name.to_lowercase() == name.to_lowercase() {
            kept
        } else {
            Self::default()
        }
    }

    pub(super) fn new(
        plan: &Plan,
        (size, led): ([f32; 2], bool),
        mut parts: Vec<Part>,
        lost: &[Part],
        inside: Value,
    ) -> Self {
        let name = plan.name.clone();
        let size = Some(size);
        if plan.passing {
            return Self {
                name,
                size,
                led,
                ..Self::default()
            };
        }
        parts.extend(lost.iter().rev().take(LOST).rev().cloned());
        Self {
            name,
            size,
            led,
            blocks: still(&plan.raw),
            parts,
            inside,
        }
    }

    /// Записать. Не вышло: окно работает и без этого, а в журнал Альфреда уходит причина.
    pub(super) fn write(&self, store: &Store) {
        let file = file(&self.name);
        if let Err(why) = store.write(&file, self) {
            eprintln!("Окна: {file} не записалось: {why}");
        }
    }
}
