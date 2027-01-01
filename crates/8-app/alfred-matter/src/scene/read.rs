//! Чтение описаний. Числа зажимаются в разумные пределы молча, а ошибка в строении названа словами:
//! мозг по ним исправит описание со второго раза.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::motion::{RawKey, RawPose, read_keys, read_move, read_poses};
use super::{
    After, FAR, Figure, Finish, MAX_SOLIDS, Many, Page, Part, SceneError, Shape, Solid, Step,
};
use crate::cloud::PAPER;
use crate::math::{Place, V3};
use crate::mood::Mood;
use crate::shape::outline_from_svg;

/// Готовые фигуры по именам: мозгу не нужно каждый раз описывать то, что уже описано.
pub type Library = HashMap<String, Arc<Figure>>;

/// Прочитать фигуру.
pub fn figure_from_json(text: &str) -> Result<Figure, SceneError> {
    serde_json::from_str::<RawFigure>(text)?.build()
}

/// Прочитать сцену: список шагов по порядку.
pub fn script_from_json(text: &str, library: &Library) -> Result<Vec<Step>, SceneError> {
    let raw: RawScript = serde_json::from_str(text)?;
    raw.steps
        .into_iter()
        .map(|step| step.build(library))
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScript {
    steps: Vec<RawStep>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RawStep {
    Listen {
        seconds: f32,
    },
    Figure {
        who: Who,
        seconds: f32,
        #[serde(default)]
        at: Option<[f32; 2]>,
        #[serde(default)]
        tall: Option<f32>,
    },
    Page {
        #[serde(default)]
        seconds: Option<f32>,
        page: Page,
    },
    Carry {
        to: [f32; 2],
    },
    Rest {
        seconds: f32,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Who {
    Known(String),
    New(Box<RawFigure>),
}

impl RawStep {
    fn build(self, library: &Library) -> Result<Step, SceneError> {
        let pause = |seconds: f32| seconds.clamp(0.0, 3600.0);
        Ok(match self {
            Self::Listen { seconds } => Step::Listen {
                seconds: pause(seconds),
            },
            Self::Rest { seconds } => Step::Rest {
                seconds: pause(seconds),
            },
            Self::Carry { to } => Step::Carry {
                to: to.map(|v| v.clamp(0.0, 1.0)),
            },
            Self::Page { page, seconds } => {
                fits(&page)?;
                Step::Page {
                    page,
                    seconds: pause(seconds.unwrap_or(30.0)),
                }
            }
            Self::Figure {
                who,
                seconds,
                at,
                tall,
            } => Step::Figure {
                figure: match who {
                    Who::Known(name) => match library.get(&name) {
                        Some(figure) => Arc::clone(figure),
                        None => return Err(SceneError::NoFigure(name)),
                    },
                    Who::New(raw) => Arc::new(raw.build()?),
                },
                seconds: pause(seconds),
                at: at.unwrap_or([0.5, 0.92]).map(|v| v.clamp(0.0, 1.0)),
                tall: tall.unwrap_or(0.6).clamp(0.05, 1.0),
            },
        })
    }
}

/// Чего сколько есть и сколько можно.
fn within(counts: &[(&'static str, usize, usize)]) -> Result<(), SceneError> {
    match counts.iter().find(|(_, count, limit)| count > limit) {
        Some(&(what, count, limit)) => Err(SceneError::TooMany { what, count, limit }),
        None => Ok(()),
    }
}

/// Лист должен поместиться и на небольшом экране; длинное мозг делит на несколько листов.
fn fits(page: &Page) -> Result<(), SceneError> {
    let long = |text: &String| text.chars().count();
    within(&[
        ("знаков в заголовке", long(&page.title), 160),
        ("знаков в тексте окна", long(&page.text), 1000),
        ("строк в тексте окна", page.text.lines().count(), 24),
        ("кнопок", page.buttons.len(), 6),
        (
            "знаков на кнопке",
            page.buttons.iter().map(long).max().unwrap_or(0),
            40,
        ),
    ])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFigure {
    #[serde(default)]
    name: String,
    height: Option<f32>,
    width: Option<f32>,
    #[serde(default)]
    yaw: f32,
    #[serde(default)]
    pitch: f32,
    floor: Option<f32>,
    ao: Option<f32>,
    #[serde(rename = "loop")]
    again: Option<f32>,
    words: Option<String>,
    parts: Vec<RawPart>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    id: String,
    parent: Option<String>,
    #[serde(default)]
    at: V3,
    #[serde(default)]
    rot: V3,
    #[serde(default)]
    blend: f32,
    #[serde(default, rename = "move")]
    moves: Vec<Vec<Value>>,
    #[serde(default)]
    keys: Vec<RawKey>,
    #[serde(default)]
    poses: BTreeMap<Mood, RawPose>,
    #[serde(default)]
    late: f32,
    #[serde(default)]
    solids: Vec<RawSolid>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
// Это поля описания, которое пишет мозг, а не состояния: каждое само по себе.
#[allow(clippy::struct_excessive_bools)]
struct RawSolid {
    ball: Option<Many>,
    r#box: Option<V3>,
    rod: Option<[V3; 2]>,
    tube: Option<Vec<V3>>,
    ring: Option<[f32; 2]>,
    lathe: Option<Vec<[f32; 2]>>,
    cyl: Option<[f32; 2]>,
    cone: Option<[f32; 3]>,
    flat: Option<String>,
    r: Option<Many>,
    round: f32,
    arc: Option<f32>,
    thick: Option<f32>,
    sharp: bool,
    open: bool,
    smooth: bool,
    closed: bool,
    at: V3,
    rot: V3,
    size: Option<f32>,
    ink: Option<String>,
    fine: Option<f32>,
    plain: bool,
    soft: bool,
    glass: bool,
    cut: bool,
    two: bool,
}

fn near(v: V3) -> V3 {
    v.map(|x| x.clamp(-FAR, FAR))
}

fn turned(v: V3) -> Place {
    // Десять оборотов хватит любому замыслу, а из бесконечности углов не выходит.
    Place::turn(v.map(|x| x.clamp(-3600.0, 3600.0)))
}

fn thickness(v: f32) -> f32 {
    v.clamp(0.1, 400.0)
}

impl RawFigure {
    fn build(self) -> Result<Figure, SceneError> {
        let solids = self.parts.iter().map(|p| p.solids.len()).sum();
        within(&[
            // Последнее место занимает лист со словами, фигуре оно не достаётся.
            ("частей", self.parts.len(), usize::from(PAPER)),
            ("тел", solids, MAX_SOLIDS),
        ])?;
        let mut numbers = HashMap::new();
        let mut parts = Vec::with_capacity(self.parts.len());
        for raw in self.parts {
            let part = raw.build(&numbers)?;
            if numbers.insert(part.id.clone(), parts.len()).is_some() {
                return Err(SceneError::SamePart(part.id.into()));
            }
            parts.push(part);
        }
        if solids == 0 {
            return Err(SceneError::Empty);
        }
        let words = self.words.map(|part| {
            let number = numbers.get(part.as_str()).copied();
            number.ok_or(SceneError::NoWords(part))
        });
        Ok(Figure {
            name: self.name.into(),
            size: self
                .height
                .map(|h| [h, self.width.unwrap_or(h)].map(|v| v.clamp(10.0, 4000.0))),
            facing: [self.yaw.clamp(-180.0, 180.0), self.pitch.clamp(-60.0, 60.0)],
            floor: self.floor.map(|y| y.clamp(-FAR, FAR)),
            shade: self.ao.unwrap_or(1.0).clamp(0.2, 4.0),
            after: self.again.map_or(After::Stay, |seconds| {
                After::Again(seconds.clamp(0.5, 600.0))
            }),
            words: words.transpose()?,
            parts,
        })
    }
}

impl RawPart {
    fn build(self, numbers: &HashMap<Box<str>, usize>) -> Result<Part, SceneError> {
        let parent = match self.parent {
            None => None,
            Some(parent) => {
                Some(
                    *numbers
                        .get(parent.as_str())
                        .ok_or_else(|| SceneError::NoParent {
                            part: self.id.clone(),
                            parent,
                        })?,
                )
            }
        };
        let solids = self.solids.into_iter().enumerate().map(|(i, solid)| {
            solid.build().map_err(|why| SceneError::Solid {
                part: self.id.clone(),
                number: i + 1,
                why,
            })
        });
        let solids = solids.collect::<Result<Vec<_>, _>>()?;
        let moves = self.moves.iter().map(|raw| {
            read_move(raw).ok_or_else(|| SceneError::Move {
                part: self.id.clone(),
                written: Value::from(raw.as_slice()).to_string(),
            })
        });
        let moves = moves.collect::<Result<Vec<_>, _>>()?;
        let keys = read_keys(self.keys).map_err(|why| SceneError::Keys {
            part: self.id.clone(),
            why,
        })?;
        Ok(Part {
            place: Place::at(near(self.at)).of(&turned(self.rot)),
            id: self.id.into(),
            parent,
            blend: self.blend.clamp(0.0, 40.0),
            moves,
            keys,
            poses: read_poses(self.poses),
            late: self.late.clamp(0.0, 2.0),
            roams: false,
            solids,
        })
    }
}

impl RawSolid {
    fn build(self) -> Result<Solid, &'static str> {
        let ink = match &self.ink {
            None => [222, 240, 232],
            Some(name) => ink_named(name).ok_or("такого цвета нет")?,
        };
        let finish = if self.glass {
            Finish::Glass
        } else if self.plain {
            Finish::Plain
        } else if self.soft {
            Finish::Soft
        } else {
            Finish::Dotted
        };
        Ok(Solid {
            place: Place::at(near(self.at)).of(&turned(self.rot)),
            size: self.size.unwrap_or(1.0).clamp(0.05, 20.0),
            ink,
            fine: self.fine.unwrap_or(1.0).clamp(0.05, 3.0),
            finish,
            cut: self.cut,
            shape: self.shape()?,
        })
    }

    fn shape(self) -> Result<Shape, &'static str> {
        let round = self.round.max(0.0);
        // Сплошное точёное тело: цилиндр и конус отличаются от него только профилем.
        let turned = |profile: Vec<[f32; 2]>| Shape::Lathe {
            profile,
            wall: None,
        };
        let radius = |at: usize| thickness(self.r.as_ref().and_then(|r| r.pick(at)).unwrap_or(5.0));
        if let Some(ball) = &self.ball {
            let side = |at| ball.pick(at).map(thickness).ok_or("у шара нет радиуса");
            return Ok(Shape::Ball([side(0)?, side(1)?, side(2)?]));
        }
        if let Some(size) = self.r#box {
            return Ok(Shape::Block {
                size: size.map(|v| v.clamp(0.2, FAR * 2.0)),
                round,
            });
        }
        if let Some(ends) = self.rod {
            return Ok(Shape::Rod {
                ends: ends.map(near),
                radii: [radius(0), radius(1)],
            });
        }
        if let Some(path) = &self.tube {
            if path.len() < 2 || path.len() > 64 {
                return Err("у трубки должно быть от 2 до 64 точек");
            }
            let radii = match &self.r {
                None => vec![5.0],
                Some(Many::One(r)) => vec![thickness(*r)],
                Some(Many::List(list)) if list.is_empty() => vec![5.0],
                Some(Many::List(list)) => list.iter().copied().map(thickness).collect(),
            };
            let path: Vec<V3> = path.iter().copied().map(near).collect();
            let path = if self.sharp {
                path
            } else {
                crate::shape::spline(&path, 8, self.closed)
            };
            return Ok(Shape::Tube { path, radii });
        }
        if let Some([radius, thick]) = self.ring {
            return Ok(Shape::Ring {
                radius: thickness(radius),
                thick: thickness(thick),
                arc: self.arc.unwrap_or(360.0).clamp(5.0, 360.0),
            });
        }
        if let Some([r, h]) = self.cyl {
            let (r, h) = (thickness(r), thickness(h) / 2.0);
            return Ok(turned(vec![[0.0, -h], [r, -h], [r, h], [0.0, h]]));
        }
        if let Some([low, high, h]) = self.cone {
            let (low, high, h) = (thickness(low), thickness(high), h.clamp(-FAR, FAR));
            return Ok(turned(vec![[0.0, 0.0], [low, 0.0], [high, h], [0.0, h]]));
        }
        if let Some(profile) = self.lathe {
            if profile.len() < 2 || profile.len() > 64 {
                return Err("у точёного тела должно быть от 2 до 64 точек профиля");
            }
            let mut profile: Vec<[f32; 2]> = profile
                .into_iter()
                .map(|[r, y]| [r.clamp(0.0, FAR), y.clamp(-FAR, FAR)])
                .collect();
            if self.smooth {
                let through: Vec<V3> = profile.iter().map(|p| [p[0], p[1], 0.0]).collect();
                profile = crate::shape::spline(&through, 6, false)
                    .into_iter()
                    .map(|p| [p[0].max(0.0), p[1]])
                    .collect();
            }
            // Открытое тело (чашка, абажур) рисуется стенкой, иначе видно его дно изнутри.
            let wall = (self.open || self.two).then(|| self.thick.unwrap_or(2.0).clamp(0.2, 40.0));
            return Ok(Shape::Lathe { profile, wall });
        }
        if let Some(outline) = &self.flat {
            let thick = self.thick.unwrap_or(4.0).clamp(0.5, 200.0);
            return Ok(Shape::Flat {
                outline: outline_from_svg(outline).ok_or("контур не читается")?,
                thick,
                round: round.min(thick / 2.0),
            });
        }
        Err("не названа форма")
    }
}

/// Имя цвета из набора «Материи» или `#rrggbb`.
pub(crate) fn ink_named(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "light" => [222, 240, 232],
        "white" => [246, 251, 248],
        "mint" => [190, 221, 208],
        "mid" => [132, 176, 161],
        "deep" => [58, 104, 91],
        "dark" => [17, 50, 43],
        "black" => [9, 28, 24],
        "accent" => [222, 72, 34],
        "warm" => [246, 205, 160],
        "skin" => [241, 226, 210],
        "sand" => [232, 214, 186],
        _ => {
            let hex = name.strip_prefix('#').unwrap_or(name);
            if hex.len() != 6 || !hex.is_ascii() {
                return None;
            }
            let all = u32::from_str_radix(hex, 16).ok()?;
            let [_, r, g, b] = all.to_be_bytes();
            [r, g, b]
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn mistakes_are_named_in_words() {
        let cases = [
            (r#"{"parts":[{"id":"a"}]}"#, "нет ни одного тела"),
            (
                r#"{"parts":[{"id":"рука","parent":"тело"}]}"#,
                "держится за «тело»",
            ),
            (r#"{"parts":[{"id":"a"},{"id":"a"}]}"#, "названа дважды"),
            (
                r#"{"parts":[{"id":"a","solids":[{"ink":"white"}]}]}"#,
                "тело 1: не названа форма",
            ),
            (
                r#"{"parts":[{"id":"a","move":[["летать",1]]}]}"#,
                "движение",
            ),
            (
                r#"{"parts":[{"id":"дверь","keys":[{"t":2},{"t":2.001}]}]}"#,
                "часть «дверь»: время",
            ),
            (r#"{"parts":[{"id":"a","colour":1}]}"#, "не читается"),
            (
                r#"{"parts":[{"id":"a","move":[["sway",1,2,0,"петь"]]}]}"#,
                "движение",
            ),
            (
                r#"{"parts":[{"id":"a","poses":{"петь":{}}}]}"#,
                "не читается",
            ),
            (
                r#"{"words":"рот","parts":[{"id":"a","solids":[{"ball":9}]}]}"#,
                "выходят из «рот»",
            ),
        ];
        for (text, expected) in cases {
            let error = figure_from_json(text).unwrap_err().to_string();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn numbers_out_of_reason_are_clamped_not_refused() {
        let figure = figure_from_json(
            r#"{"parts":[{"id":"a","at":[1e9,0,0],"move":[["breathe",50,0]],
                "solids":[{"ball":-3}]}]}"#,
        )
        .unwrap();
        let part = &figure.parts[0];
        assert!(part.place.0[0][3] <= FAR);
        assert!(part.moves[0].amount <= 1.0 && part.moves[0].period > 0.0);
        assert!(matches!(part.solids[0].shape, Shape::Ball([r, ..]) if r > 0.0));
    }

    #[test]
    fn a_script_takes_known_and_new_figures() {
        let one = r#"{"parts":[{"id":"a","solids":[{"ball":10}]}]}"#;
        let library = Library::from([("шар".into(), Arc::new(figure_from_json(one).unwrap()))]);
        let script = format!(
            r#"{{"steps":[{{"listen":{{"seconds":2}}}},
                {{"figure":{{"who":"шар","seconds":3}}}},
                {{"figure":{{"who":{one},"seconds":3,"tall":0.4}}}},
                {{"page":{{"page":{{"title":"Готово"}}}}}},
                {{"carry":{{"to":[0.6,0.2]}}}},{{"rest":{{"seconds":5}}}}]}}"#
        );
        assert_eq!(script_from_json(&script, &library).unwrap().len(), 6);
        assert!(matches!(
            script_from_json(&script, &Library::new()),
            Err(SceneError::NoFigure(name)) if name == "шар"
        ));
        let long = format!(
            r#"{{"steps":[{{"page":{{"page":{{"title":"а","text":"{}"}}}}}}]}}"#,
            "я".repeat(1001)
        );
        let refused = script_from_json(&long, &library).unwrap_err();
        assert!(refused.to_string().contains("1001, можно до 1000"));
    }
}
