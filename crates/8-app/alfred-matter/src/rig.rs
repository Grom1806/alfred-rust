//! Движение частей: где каждая стоит в эту секунду.
//!
//! Всё считается из времени, без накопленного состояния: пропущенный кадр ничего не сдвигает, а
//! фигура, у которой нет движений, не требует ни одного кадра.

use std::f32::consts::TAU;

use crate::math::{Place, V3, add, scale};
use crate::mood::{Mood, Moods};
use crate::scene::{After, Figure, Key, MAX_PARTS, Move, MoveKind, Pose};

/// Что фигура слышит и видит.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Senses {
    /// Куда смотреть: указатель относительно фигуры, от -1 до 1 вправо и вниз.
    pub gaze: [f32; 2],
    /// Громкость голоса от 0 до 1.
    pub loud: f32,
    /// Чем она занята в беседе.
    pub moods: Moods,
}

/// Сколько секунд фигуре.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Age {
    /// От первой точки: повторяющиеся движения живут уже в полёте.
    pub seen: f32,
    /// От той секунды, когда она встала целиком; пока собирается, меньше нуля. Отсюда считаются
    /// ключи: дверь не должна открыться раньше, чем её видно.
    pub whole: f32,
}

/// Расставить части фигуры на её основании `ground`. У частей, начиная с названной в `guest`, своё
/// основание: это вторая картина рядом с первой.
pub fn settle(
    figure: &Figure,
    ground: &Place,
    guest: Option<(usize, Place)>,
    age: Age,
    senses: Senses,
    out: &mut [Place; MAX_PARTS],
) {
    let hour = hour(figure, age.whole);
    for (i, part) in figure.parts.iter().enumerate().take(MAX_PARTS) {
        let ground = guest
            .as_ref()
            .filter(|(from, _)| i >= *from)
            .map_or(ground, |(_, ground)| ground);
        // Опора стоит раньше: это проверено при чтении описания.
        let under = part.parent.map_or(*ground, |parent| out[parent]);
        let mut at = under.of(&part.place);
        if !part.keys.is_empty() {
            at = at.of(&pose(&part.keys, hour));
        }
        if !part.poses.is_empty() {
            at = at.of(&bearing(&part.poses, senses.moods));
        }
        out[i] = part
            .moves
            .iter()
            .fold(at, |at, step| at.of(&shift(*step, age.seen, senses)));
    }
}

/// Какую секунду ключей играть, когда фигура стоит целиком уже `whole` секунд.
fn hour(figure: &Figure, whole: f32) -> f32 {
    /// Сколько видно сделанное, во сколько раз быстрее дорога назад и сколько ждать нового раза.
    const SHOWN: f32 = 2.0;
    const QUICKER: f32 = 1.7;
    const PAUSE: f32 = 0.5;
    match figure.after {
        After::Again(circle) if whole > 0.0 => whole % circle,
        After::Back if whole > 0.0 => {
            let end = last_key(figure);
            let there = end + SHOWN;
            let t = whole % (there + end / QUICKER + PAUSE);
            if t < there {
                t.min(end)
            } else {
                (end - (t - there) * QUICKER).max(0.0)
            }
        }
        _ => whole,
    }
}

fn last_key(figure: &Figure) -> f32 {
    let last = figure.parts.iter().filter_map(|part| part.keys.last());
    last.map(|key| key.t).fold(0.0, f32::max)
}

/// Живая ли фигура: есть ли в ней движение, которое не кончается само. Мёртвой кадры не нужны.
pub fn moves_by_itself(figure: &Figure) -> bool {
    let restless = |step: &Move| step.amount != 0.0;
    let mut parts = figure.parts.iter();
    parts.any(|part| {
        part.moves.iter().any(restless) || (figure.after != After::Stay && part.keys.len() > 1)
    })
}

/// На какой секунде ключи сыграны до конца. У повторяющихся конца нет, у фигуры без ключей это 0.
pub fn plays_until(figure: &Figure) -> f32 {
    // Один ключ это просто поза: повторять в ней нечего.
    if figure.after != After::Stay && figure.parts.iter().any(|part| part.keys.len() > 1) {
        f32::INFINITY
    } else {
        last_key(figure)
    }
}

/// Сколько секунд смотреть на фигуру, чтобы увидеть все её позы.
pub fn shows_all_in(figure: &Figure) -> f32 {
    /// В столько укладываются повторяющиеся движения готовых фигур.
    const SLOW: f32 = 8.0;
    match figure.after {
        After::Again(circle) => circle,
        // Назад она идёт через те же позы.
        After::Stay | After::Back => last_key(figure),
    }
    .max(SLOW)
}

/// Как часть держится за тем, чем фигура занята. Занятия сменяются плавно, поэтому на полпути видно
/// понемногу от обоих.
fn bearing(poses: &[Pose], moods: Moods) -> Place {
    let sum = |side: fn(&Pose) -> V3| {
        let shares = poses.iter().map(|pose| (side(pose), moods.of(pose.mood)));
        shares.fold([0.0; 3], |sum, (way, share)| add(sum, scale(way, share)))
    };
    Place::at(sum(|pose| pose.at)).of(&Place::turn(sum(|pose| pose.rot)))
}

/// Поза между двумя ключами. Кривая проходит через ключи без остановок, но нигде не проскакивает:
/// если две позы подряд одинаковы, часть между ними правда стоит.
fn pose(keys: &[Key], time: f32) -> Place {
    let next = keys.partition_point(|key| key.t <= time);
    let set = |key: &Key| [key.at, key.rot, key.size];
    let [at, rot, size] = match (next.checked_sub(1), keys.get(next)) {
        (Some(from), Some(to)) => {
            let long = to.t - keys[from].t;
            let part = (time - keys[from].t) / long;
            std::array::from_fn(|kind| {
                std::array::from_fn(|axis| {
                    let value = |key: &Key| set(key)[kind][axis];
                    let speed = |number: usize| speed_at(keys, number, value) * long;
                    let (a, b) = (value(&keys[from]), value(to));
                    let left = 1.0 - part;
                    left * left * ((1.0 + 2.0 * part) * a + part * speed(from))
                        + part * part * ((1.0 + 2.0 * left) * b - left * speed(next))
                })
            })
        }
        (Some(last), None) => set(&keys[last]),
        (None, _) => set(&keys[0]),
    };
    Place::at(at).of(&Place::turn(rot)).of(&Place::grow(size))
}

/// Скорость в ключе: у крайних и на повороте ноль, иначе среднее гармоническое двух наклонов. От
/// него кривая не выходит за соседние позы.
fn speed_at(keys: &[Key], number: usize, value: impl Fn(&Key) -> f32) -> f32 {
    let slope = |from: usize| {
        let (a, b) = (&keys[from], &keys[from + 1]);
        (value(b) - value(a)) / (b.t - a.t)
    };
    if number == 0 || number + 1 == keys.len() {
        return 0.0;
    }
    let (before, after) = (slope(number - 1), slope(number));
    if before * after <= 0.0 {
        0.0
    } else {
        2.0 * before * after / (before + after)
    }
}

fn shift(step: Move, time: f32, senses: Senses) -> Place {
    let Move {
        kind,
        amount,
        period,
        phase,
        when,
    } = step;
    let amount = amount * when.map_or(1.0, |mood| senses.moods.of(mood));
    let wave = amount * ((time / period + phase) * TAU).sin();
    match kind {
        MoveKind::Nod => Place::turn([wave, 0.0, 0.0]),
        MoveKind::Turn => Place::turn([0.0, wave, 0.0]),
        MoveKind::Sway => Place::turn([0.0, 0.0, wave]),
        MoveKind::Spin(axis) => Place::turn(along(axis, (amount * time) % 360.0)),
        MoveKind::Bob => Place::at([0.0, wave, 0.0]),
        MoveKind::Slide => Place::at([wave, 0.0, 0.0]),
        MoveKind::Push => Place::at([0.0, 0.0, wave]),
        MoveKind::Pulse => Place::grow([1.0 + wave; 3]),
        MoveKind::Breathe => Place::grow([1.0 + wave, 1.0 - wave * 0.6, 1.0 + wave]),
        MoveKind::Blink => Place::grow([1.0, lids(time + phase * period, period), 1.0]),
        MoveKind::Look => {
            // Кто пишет или задумался, на указатель не смотрит.
            let [write, think] = [Mood::Write, Mood::Think].map(|mood| senses.moods.of(mood));
            let [x, y] = senses.gaze.map(|v| v * amount * (1.0 - write.max(think)));
            Place::turn([y * 0.7, x, 0.0])
        }
        MoveKind::Lean => Place::turn([0.0, 0.0, -senses.gaze[0] * amount]),
        MoveKind::Voice => Place::turn([amount * senses.loud, 0.0, 0.0]),
        MoveKind::Beat => Place::grow([1.0 + amount * senses.loud; 3]),
        MoveKind::Hop => {
            let part = (time / period + phase).rem_euclid(1.0);
            let up = if part < 0.5 { (part * TAU).sin() } else { 0.0 };
            Place::at([0.0, amount * up, 0.0])
        }
        MoveKind::Run(way) => Place::at(scale(way, (time / period + phase).rem_euclid(1.0))),
        MoveKind::Spread => {
            let part = (time / period + phase).rem_euclid(1.0);
            Place::grow([amount.powf(part - 1.0); 3])
        }
    }
}

fn along(axis: usize, value: f32) -> V3 {
    std::array::from_fn(|i| if i == axis { value } else { 0.0 })
}

/// Насколько открыты глаза: раз в период веки смыкаются на шестую долю секунды.
fn lids(time: f32, period: f32) -> f32 {
    const BLINK: f32 = 0.16;
    let since = time.rem_euclid(period);
    if since < BLINK {
        1.0 - (since / BLINK * TAU / 2.0).sin() * 0.94
    } else {
        1.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::scene::figure_from_json;

    #[test]
    fn a_child_follows_its_parent() {
        let figure = figure_from_json(
            r#"{"parts":[{"id":"плечо","move":[["sway",60,4]]},
                {"id":"кисть","parent":"плечо","at":[0,100,0],"solids":[{"ball":9}]}]}"#,
        )
        .unwrap();
        let mut out = [Place::HERE; MAX_PARTS];
        // Через четверть периода плечо отведено до упора, и кисть уходит вбок вместе с ним.
        let age = Age {
            seen: 1.0,
            whole: -1.0,
        };
        settle(
            &figure,
            &Place::HERE,
            None,
            age,
            Senses::default(),
            &mut out,
        );
        let hand = out[1].point([0.0; 3]);
        assert!(
            (hand[0] + 86.6).abs() < 0.1 && (hand[1] - 50.0).abs() < 0.1,
            "{hand:?}"
        );
        assert!(moves_by_itself(&figure));
    }

    #[test]
    fn keys_wait_for_the_figure_play_once_and_hold() {
        let read = |head: &str| {
            figure_from_json(&format!(
                r#"{{{head}"parts":[{{"id":"лупа","at":[5,0,0],"solids":[{{"ball":9}}],"keys":[{{"t":1}},
                    {{"t":2,"at":[60,0,0]}},{{"t":3,"at":[100,0,0]}},{{"t":4,"size":2}}]}}]}}"#
            ))
            .unwrap()
        };
        let place = |figure: &Figure, whole: f32| {
            let (mut out, age) = ([Place::HERE; MAX_PARTS], Age { seen: 9.0, whole });
            settle(figure, &Place::HERE, None, age, Senses::default(), &mut out);
            (out[0].point([0.0; 3])[0], out[0].0[1][1])
        };
        let once = read("");
        assert_eq!(place(&once, -1.5), (5.0, 1.0));
        assert_eq!(place(&once, 2.0), (65.0, 1.0));
        // Через средний ключ лупа проходит без остановки и нигде не идёт назад.
        let way: Vec<f32> = (0..=300).map(|i| place(&once, i as f32 * 0.01).0).collect();
        assert!(way.windows(2).all(|pair| pair[1] >= pair[0]));
        assert!(place(&once, 2.05).0 > 66.5 && place(&once, 1.95).0 < 63.5);
        assert_eq!(place(&once, 50.0), (105.0, 2.0));
        assert!(!moves_by_itself(&once) && plays_until(&once) >= 4.0);

        let again = read(r#""loop":5,"#);
        assert_eq!(place(&again, 52.0), (65.0, 1.0));
        assert!(moves_by_itself(&again) && plays_until(&again).is_infinite());

        // Незаконченное дело возвращается тем же путём, а не прыжком.
        let busy = once.unfinished();
        let way: Vec<f32> = (0..1500).map(|i| place(&busy, i as f32 * 0.01).0).collect();
        assert!(way.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 2.0));
        let turns = way.iter().filter(|x| **x > 104.9).count();
        assert!(turns > 300 && way[900..].iter().any(|x| *x < 5.1));
        assert!(moves_by_itself(&busy));
    }
}
