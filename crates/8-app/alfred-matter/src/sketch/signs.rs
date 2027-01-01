//! Знаки, которым не нужны тела: стрелка, бегущая струйка и расходящиеся волны.

use super::solid::{Body, Ink, ink, numbers};
use super::{MOST_PARTS, Sketch};
use crate::math::{Place, V3, add, len, scale, sub, unit};
use crate::scene::{Move, MoveKind};

impl Sketch {
    /// Стрелка, струйка и волны: целая часть одной строкой.
    pub(super) fn sign(&mut self, kind: &str, words: &[&str]) -> Option<usize> {
        let (name, rest) = words.split_first()?;
        if self.drafts.len() >= MOST_PARTS {
            return None;
        }
        let (on, rest) = match rest {
            ["on", on, rest @ ..] => (Some(*on), rest),
            rest => (None, rest),
        };
        let named = rest.first().and_then(|word| ink(word));
        let given = numbers(&rest[usize::from(named.is_some())..], 600.0);
        let colour = Ink::Named(named.unwrap_or([222, 72, 34]));
        let points: Vec<V3> = given.as_chunks().0.iter().take(8).copied().collect();
        if kind == "waves" {
            /// Во сколько раз каждый круг меньше следующего.
            const APART: f32 = 1.55;
            let part = self.open(name, on, *points.first()?);
            let far = given.get(3).copied().unwrap_or(60.0).clamp(12.0, 200.0);
            let rings = (0..4_u8).map(|number| {
                let less = APART.powi(i32::from(number));
                let thick = (2.8 / less.powf(0.6)).max(1.2);
                Body::ring(colour, [0.0; 3], far / less, thick)
            });
            self.fill(
                part,
                &rings.collect::<Vec<_>>(),
                Some((MoveKind::Spread, APART, 1.5)),
            );
            self.ready = self.drafts.len();
            return Some(part);
        }
        if points.len() < 2 {
            return None;
        }
        let middle = points[points.len() / 2];
        let longs: Vec<f32> = points
            .windows(2)
            .map(|p| len(sub(p[1], p[0])).max(1.0))
            .collect();
        let thick = (longs.iter().sum::<f32>() / 46.0).clamp(2.6, 5.0);
        let part = self.open(name, on, middle);
        let near = |p: V3| sub(p, middle);
        if kind == "arrow" {
            let (tail, tip) = (points[points.len() - 2], points[points.len() - 1]);
            let neck = sub(tip, scale(unit(sub(tip, tail)), thick * 4.2));
            let mut line = points.clone();
            if let Some(last) = line.last_mut() {
                *last = neck;
            }
            let shaft = line.windows(2).map(|p| [near(p[0]), near(p[1])]);
            let shaft = shaft.map(|ends| Body::rod(colour, ends, [thick * 0.72; 2]));
            let head = Body::rod(colour, [near(neck), near(tip)], [thick * 1.9, 0.3]);
            self.fill(part, &shaft.chain([head]).collect::<Vec<_>>(), None);
        } else {
            // Тонкая дорожка, а по ней капли: у каждого отрезка они сдвигаются ровно на свой шаг.
            let track = points.windows(2).map(|p| [near(p[0]), near(p[1])]);
            let track = track.map(|ends| Body::rod(colour, ends, [thick * 0.24; 2]).plain(1.0));
            self.fill(part, &track.collect::<Vec<_>>(), None);
            if self.drafts.len() + longs.len() <= MOST_PARTS {
                for (number, (ends, long)) in points.windows(2).zip(&longs).enumerate() {
                    let count = (long / (thick * 5.0)).round().max(1.0);
                    let step = scale(sub(ends[1], ends[0]), 1.0 / count);
                    let way = unit(step);
                    let drops = (0..count as u16).map(|drop| {
                        let at = scale(step, f32::from(drop));
                        let ends = [
                            sub(at, scale(way, thick * 0.5)),
                            add(at, scale(way, thick * 0.7)),
                        ];
                        Body::rod(colour, ends, [thick * 0.62, thick])
                    });
                    let run = Some((MoveKind::Run(step), 1.0, 0.8));
                    let run_part = self.add(&format!("{name}.{number}"), Some(part), ends[0], None);
                    self.drafts[run_part].drawn.of = Some(part);
                    self.fill(run_part, &drops.collect::<Vec<_>>(), run);
                }
            }
        }
        self.current = Some(part);
        self.ready = self.drafts.len();
        Some(part)
    }

    fn fill(&mut self, part: usize, bodies: &[Body], step: Option<(MoveKind, f32, f32)>) {
        self.bodies += bodies.len();
        let own = &mut self.drafts[part].drawn.part;
        let solids = bodies
            .iter()
            .map(|body| body.put(1.0, &Place::HERE, &[[0; 3]; 4]));
        own.solids.extend(solids);
        own.moves.extend(step.map(|(kind, amount, period)| Move {
            kind,
            amount,
            period,
            phase: 0.0,
            when: None,
        }));
    }
}
