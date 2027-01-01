//! Формат строк журнала намерений.

use alfred_domain::{ActionId, ActionKind, ActionOutcome, ActionRequest, Origin, TurnId};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

/// Метка источника запуска из `ALFRED_RUN` (например `test`): прогоны проверок не смешиваются с
/// настоящими ходами хозяина. Только до 12 латинских букв, цифр и `_`/`-`; настоящие ходы без метки.
pub(crate) fn run_tag() -> Option<&'static str> {
    static TAG: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    TAG.get_or_init(|| tag_of(std::env::var("ALFRED_RUN").ok().as_deref()))
        .as_deref()
}

fn tag_of(v: Option<&str>) -> Option<String> {
    let v = v?;
    let ok = !v.is_empty()
        && v.len() <= 12
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    ok.then(|| v.to_owned())
}

/// Строка на запись (по ссылкам, без копий).
#[derive(Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum LineOut<'a> {
    Begin {
        id: ActionId,
        turn: TurnId,
        kind: &'a ActionKind,
        origin: &'a Origin,
        #[serde(skip_serializing_if = "Option::is_none")]
        run: Option<&'static str>,
    },
    Finish {
        id: ActionId,
        outcome: &'a ActionOutcome,
    },
}

impl<'a> LineOut<'a> {
    pub(crate) fn begin(req: &'a ActionRequest) -> Self {
        Self::Begin {
            id: req.id,
            turn: req.turn,
            kind: &req.kind,
            origin: &req.origin,
            run: run_tag(),
        }
    }
}

/// Строка на чтение. Итог при разборе не нужен: достаточно знать, что действие завершено.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum LineIn {
    Begin {
        id: ActionId,
        turn: TurnId,
        kind: ActionKind,
        origin: Origin,
    },
    Finish {
        id: ActionId,
        #[allow(dead_code)]
        outcome: IgnoredAny,
    },
}

impl LineIn {
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::tag_of;

    #[test]
    fn run_tag_is_short_plain_or_absent() {
        assert_eq!(tag_of(Some("test")).as_deref(), Some("test"));
        assert_eq!(tag_of(None), None);
        assert_eq!(tag_of(Some("")), None);
        assert_eq!(tag_of(Some("a b")), None);
        assert_eq!(tag_of(Some("слово")), None);
        assert_eq!(tag_of(Some("0123456789abc")), None);
    }
}
