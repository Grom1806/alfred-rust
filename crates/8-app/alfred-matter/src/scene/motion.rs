//! Чтение движений. Их три рода: повторяющиеся одним словом (`sway`, `bob`), ключи, то есть позы в
//! назначенные секунды, и позы за занятием. Ключами описано всё, что случается один раз: дверь
//! открылась, столбец вырос, лупа дошла до нужного листка. Занятиями живёт собеседник: он слушает,
//! пишет, думает.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::{FAR, Key, Many, Move, MoveKind, Pose};
use crate::math::V3;
use crate::mood::Mood;

/// Больше поз одной части не нужно ни одной сцене.
const MAX_KEYS: usize = 64;
/// Чаще кадра позы не нужны, а у почти совпавших скорость уходит в бесконечность.
const SOONEST: f32 = 0.01;
/// Сплющенное в ноль не имеет ни сторон, ни обратного места, поэтому совсем до нуля не доходит.
const THINNEST: f32 = 0.02;

/// `{"t":1.2,"at":[0,40,0],"rot":[0,90,0],"size":1.3}`; чего нет, то осталось как в прежнем ключе.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawKey {
    t: f32,
    at: Option<V3>,
    rot: Option<V3>,
    size: Option<Many>,
}

/// Собрать ключи части; `Err` говорит, что в них не так.
pub(super) fn read_keys(raw: Vec<RawKey>) -> Result<Vec<Key>, &'static str> {
    if raw.len() > MAX_KEYS {
        return Err("ключей больше 64");
    }
    let mut keys: Vec<Key> = Vec::with_capacity(raw.len());
    let (mut at, mut rot, mut size) = ([0.0; 3], [0.0; 3], [1.0; 3]);
    for key in raw {
        let t = key.t.clamp(0.0, 3600.0);
        if keys.last().is_some_and(|last| t < last.t + SOONEST) {
            return Err("время «t» в ключах должно расти хотя бы на 0.01");
        }
        at = key.at.unwrap_or(at).map(|v| v.clamp(-FAR, FAR));
        rot = key.rot.unwrap_or(rot).map(|v| v.clamp(-3600.0, 3600.0));
        if let Some(sides) = key.size {
            size = std::array::from_fn(|i| sides.pick(i).unwrap_or(1.0).clamp(THINNEST, 8.0));
        }
        keys.push(Key { t, at, rot, size });
    }
    Ok(keys)
}

/// `"poses":{"think":{"rot":[-8,14,0]}}`: занятие и как часть держится за ним.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPose {
    #[serde(default)]
    at: V3,
    #[serde(default)]
    rot: V3,
}

pub(super) fn read_poses(raw: BTreeMap<Mood, RawPose>) -> Vec<Pose> {
    raw.into_iter()
        .map(|(mood, RawPose { at, rot })| Pose {
            mood,
            at: at.map(|v| v.clamp(-FAR, FAR)),
            rot: rot.map(|v| v.clamp(-3600.0, 3600.0)),
        })
        .collect()
}

/// `["sway", 3, 4.3, 0.1, "write"]`: имя, размах, период, сдвиг и занятие, если движение нужно
/// только за ним. У вращения третьим стоит ось.
pub(super) fn read_move(raw: &[Value]) -> Option<Move> {
    let number = |at: usize| raw.get(at).and_then(Value::as_f64).map(|v| v as f32);
    let kind = match raw.first()?.as_str()? {
        "nod" => MoveKind::Nod,
        "turn" => MoveKind::Turn,
        "sway" => MoveKind::Sway,
        "spin" => MoveKind::Spin(match raw.get(2).and_then(Value::as_str) {
            Some("x") => 0,
            Some("z") => 2,
            _ => 1,
        }),
        "bob" => MoveKind::Bob,
        "slide" => MoveKind::Slide,
        "push" => MoveKind::Push,
        "pulse" => MoveKind::Pulse,
        "breathe" => MoveKind::Breathe,
        "blink" => MoveKind::Blink,
        "look" => MoveKind::Look,
        "lean" => MoveKind::Lean,
        "hop" => MoveKind::Hop,
        "beat" => MoveKind::Beat,
        "voice" => MoveKind::Voice,
        _ => return None,
    };
    let limit = match kind {
        MoveKind::Spin(_) => 720.0,
        MoveKind::Turn => 180.0,
        MoveKind::Pulse | MoveKind::Breathe | MoveKind::Beat | MoveKind::Blink => 1.0,
        _ => 60.0,
    };
    Some(Move {
        kind,
        amount: number(1)?.clamp(-limit, limit),
        period: number(2).unwrap_or(2.5).clamp(0.15, 60.0),
        phase: number(3).unwrap_or(0.0).clamp(-1.0, 1.0),
        when: match raw.get(4) {
            Some(mood) => Some(Mood::deserialize(mood).ok()?),
            None => None,
        },
    })
}
