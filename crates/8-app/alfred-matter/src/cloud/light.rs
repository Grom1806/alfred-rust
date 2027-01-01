//! Последнее, что нужно точке: куда смотрит поверхность под ней, сколько света до неё доходит и
//! чьего она цвета.

use std::iter::successors;

use super::sculpt::Patch;
use super::sieve::Grain;
use super::{Dot, Kind, covering_byte, flag, gap_byte, normal_bytes};
use crate::math::{V3, add, dot, scale, sub};
use crate::scene::{Figure, Finish};
use crate::shape::{Lump, Near, Stuff};

/// Свет: насколько точку закрывают соседние части и пол.
pub(super) struct Light<'a> {
    patches: &'a [Patch],
    /// Кто и чем бросает тень на каждую часть.
    casts: Vec<Vec<(&'a Patch, &'a Lump)>>,
    floor: Option<f32>,
    steps: [f32; 4],
}

impl<'a> Light<'a> {
    const WEIGHTS: [f32; 4] = [0.34, 0.30, 0.22, 0.14];

    pub(super) fn new(figure: &Figure, patches: &'a [Patch]) -> Self {
        // Часть, которая уйдёт, бросает тень только на себя и на то, что унесёт с собой: на остальных
        // от неё осталось бы пятно.
        let under = |part| successors(Some(part), |part: &usize| figure.parts[*part].parent);
        let casts = |part| {
            let stays = |by: &&Patch| by.rides.is_none_or(|it| under(part).any(|at| at == it));
            let near = patches.iter().filter(stays);
            near.filter_map(|by| Some((by, by.shade.as_ref()?)))
                .collect()
        };
        // Пол не бывает выше самой нижней точки: наклонённая тетрадь лежала бы в нём наполовину.
        let low = patches.iter().map(|patch| patch.low);
        let low = low.fold(f32::INFINITY, f32::min);
        Self {
            patches,
            casts: (0..patches.len()).map(casts).collect(),
            floor: figure.floor.map(|floor| floor.min(low)),
            steps: [5.0, 13.0, 28.0, 56.0].map(|v| v * figure.shade),
        }
    }

    /// До ближайшей поверхности, которая закрывает часть `part` от света, но не дальше `limit`.
    fn distance(&self, part: u32, p: V3, limit: f32) -> f32 {
        let mut nearest = self.floor.map_or(limit, |floor| limit.min(p[1] - floor));
        for (patch, shade) in &self.casts[part as usize] {
            let gap = sub(p, patch.middle);
            let near = nearest + patch.reach;
            if near < 0.0 || dot(gap, gap) > near * near {
                continue;
            }
            nearest = nearest.min(shade.distance(patch.back.point(p), nearest));
        }
        nearest
    }

    /// Закончить кусок оставшихся точек: направление, тень, цвет.
    pub(super) fn finish(&self, piece: &[(u32, u32)], gap: f32) -> Vec<Dot> {
        let mut near = Near::default();
        piece
            .iter()
            .map(|&(part, grain)| {
                let patch = &self.patches[part as usize];
                self.dot(part, patch, patch.grains[grain as usize], gap, &mut near)
            })
            .collect()
    }

    fn dot(&self, part: u32, patch: &'a Patch, grain: Grain, gap: f32, near: &mut Near<'a>) -> Dot {
        let apart = grain.apart.map(usize::from);
        let apart = apart.and_then(|number| patch.lump.bodies(Stuff::Apart).get(number));
        let normal = if let Some(body) = apart {
            body.face.unwrap_or_else(|| body.normal(grain.at))
        } else {
            patch.lump.near(grain.at, 1.0, near);
            near.normal(grain.at)
        };
        let (at, way) = (patch.rest.point(grain.at), patch.rest.way(normal));
        let mut closed = 0.0;
        for (step, weight) in self.steps.into_iter().zip(Self::WEIGHTS) {
            let free = self.distance(part, add(at, scale(way, step)), step);
            closed += weight * ((step - free) / step).clamp(0.0, 1.0);
        }
        let owner = apart.or_else(|| near.owner(grain.at));
        let (ink, finish, thin) = owner.map_or(([222, 240, 232], Finish::Dotted, false), |body| {
            let paint = body.paint(grain.at);
            (paint.ink, paint.finish, body.thin)
        });
        let size = gap / grain.fine;
        Dot {
            pos: grain.at,
            order: 0.0,
            normal: normal_bytes(normal),
            open: ((1.0 - closed * 1.25).clamp(0.0, 1.0) * 127.0) as i8,
            ink,
            gap: covering_byte(size),
            part: part as u8,
            kind: Kind::Solid as u8,
            mark: gap_byte(size),
            flags: match finish {
                Finish::Dotted => 0,
                Finish::Plain => flag::PLAIN,
                Finish::Glass => flag::GLASS,
                Finish::Soft => flag::SOFT,
            } | if thin { flag::TWO } else { 0 },
        }
    }
}
