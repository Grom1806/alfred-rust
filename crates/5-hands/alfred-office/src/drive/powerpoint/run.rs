//! Разбор операций по слайдам.

use super::super::{Com, ComError, Res, Session, Val, chart_type, fill_chart, rgb};
use super::Deck;
use crate::contrast;
use crate::ops::{Align, Direction, Entrance, Op, Rect, Text};

impl<O: Clone> Deck<O> {
    fn arrange<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        moved: Vec<(String, Rect)>,
    ) -> Res<()> {
        for (id, at) in moved {
            let Some(placed) = self.shapes.get_mut(&id) else {
                continue;
            };
            s.put(&placed.shape, "Left", Val::Num(at.x * self.scale.0))?;
            s.put(&placed.shape, "Top", Val::Num(at.y * self.scale.1))?;
            placed.at = at;
        }
        Ok(())
    }

    fn rects(&self, ids: &[String]) -> Vec<(String, Rect)> {
        ids.iter()
            .filter_map(|id| self.shapes.get(id).map(|p| (id.clone(), p.at)))
            .collect()
    }

    pub(in crate::drive) fn apply<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        op: &Op,
    ) -> Res<()> {
        // Что добавилось на готовый слайд, узнаётся по числу фигур до и после.
        let before = self.foreign.and_then(|_| {
            let shapes = self.shapes(s).ok()?;
            #[allow(clippy::cast_possible_truncation)]
            s.number(&shapes, "Count").ok().map(|n| n as i32)
        });
        let done = self.run(s, op);
        if let Some(before) = before
            && matches!(
                op,
                Op::Shape(_) | Op::Textbox(_) | Op::Table(_) | Op::Chart(_) | Op::Group { .. }
            )
        {
            self.note_added(s, before);
        }
        done
    }

    fn run<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, op: &Op) -> Res<()> {
        match op {
            Op::Edit(spec) => self.edit(s, spec),
            Op::OnSlide { slide } => self.on_slide(s, *slide),
            Op::AfterSlide { slide } => self.after_slide(s, *slide),
            Op::MoveSlide { slide, to } => self.move_slide(s, *slide, *to),
            Op::CopySlide { slide } => self.copy_slide(s, *slide),
            Op::DeleteSlide { slide } => self.delete_slide(s, *slide),
            Op::DeleteShape { slide, shape } => self.delete_shape(s, *slide, *shape),
            Op::ReplaceSlide { slide } => self.replace_slide(s, *slide),
            Op::AddSlide {
                layout,
                title,
                subtitle,
            } => self.add_slide(s, *layout, title.as_ref(), subtitle.as_ref()),
            Op::Shape(spec) => self.shape(s, spec),
            Op::Textbox(spec) => {
                let at = Rect {
                    x: spec.x,
                    y: spec.y,
                    w: spec.w,
                    h: spec.h,
                };
                let [x, y, w, h] = self.place(at);
                let shapes = self.shapes(s)?;
                // msoTextOrientationHorizontal = 1.
                let shape = s.obj(&shapes, "AddTextbox", &[Val::Int(1), x, y, w, h])?;
                let look = Text {
                    font: spec.font.as_deref(),
                    size: spec.size,
                    bold: spec.bold,
                    color: spec.color.as_deref(),
                    align: spec.align,
                };
                Self::write(s, &shape, &spec.text, &look)?;
                let (back, height) = (self.under(at), at.h * self.scale.1);
                self.keep(&shape, &spec.text, back, Some(height));
                self.remember(spec.id.as_ref(), shape, at);
                Ok(())
            }
            Op::SetBackground {
                slide,
                color,
                gradient,
            } => {
                if let Some(number) = slide {
                    self.on_slide(s, *number)?;
                }
                // Фон готового слайда вернётся вместе со всем слайдом из копии.
                if let Some(id) = self.foreign {
                    self.note_reshaped(id);
                }
                let slide = self
                    .slide
                    .as_ref()
                    .ok_or_else(|| ComError::Failed("нет слайда".to_owned()))?;
                s.put(slide, "FollowMasterBackground", Val::Int(0))?;
                let fill = s.path(slide, &["Background", "Fill"])?;
                if let Some(color) = color {
                    s.call(&fill, "Solid", &[])?;
                    s.set(&fill, &["ForeColor"], "RGB", Val::Int(rgb(color)))?;
                } else if let Some(g) = gradient {
                    s.call(&fill, "TwoColorGradient", &[Val::Int(1), Val::Int(1)])?;
                    s.set(&fill, &["ForeColor"], "RGB", Val::Int(rgb(&g.from)))?;
                    s.set(&fill, &["BackColor"], "RGB", Val::Int(rgb(&g.to)))?;
                    let _ = s.put(&fill, "GradientAngle", Val::Num(g.angle));
                }
                if self.foreign.is_none()
                    && let Some(page) = self.pages.get_mut(self.at_page)
                {
                    page.back = match (color, gradient) {
                        (Some(c), _) => Some(vec![contrast::parse(c)]),
                        (None, Some(g)) => {
                            Some(vec![contrast::parse(&g.from), contrast::parse(&g.to)])
                        }
                        (None, None) => None,
                    };
                }
                Ok(())
            }
            Op::Table(spec) => self.table(s, spec),
            Op::SlideDone {} => Ok(()),
            Op::Chart(spec) => {
                let at = Rect {
                    x: spec.x.unwrap_or(80.0),
                    y: spec.y.unwrap_or(120.0),
                    w: spec.w.unwrap_or(800.0),
                    h: spec.h.unwrap_or(360.0),
                };
                let [x, y, w, h] = self.place(at);
                let shapes = self.shapes(s)?;
                let kind = Val::Int(chart_type(spec.kind));
                let shape = s.obj(&shapes, "AddChart2", &[Val::Int(-1), kind, x, y, w, h])?;
                let chart = s.obj(&shape, "Chart", &[])?;
                fill_chart(s, &chart, spec)?;
                if self.foreign.is_none() {
                    self.charts.push((self.page(), chart));
                }
                self.remember(spec.id.as_ref(), shape, at);
                Ok(())
            }
            Op::Group { ids } => {
                let mut names = Vec::new();
                for id in ids {
                    if let Some(p) = self.shapes.get(id) {
                        names.push(Val::Str(s.text(&p.shape, "Name")?));
                    }
                }
                let shapes = self.shapes(s)?;
                let range = s.obj(&shapes, "Range", &[Val::List(names)])?;
                let group = s.call(&range, "Group", &[])?;
                if let Val::Obj(group) = group {
                    self.note_group(s, &group);
                }
                for id in ids {
                    self.shapes.remove(id);
                }
                Ok(())
            }
            Op::Align { ids, how } => {
                let mut all = self.rects(ids);
                let Some(first) = all.first().map(|p| p.1) else {
                    return Ok(());
                };
                for (_, r) in &mut all {
                    match how {
                        Align::Left => r.x = first.x,
                        Align::Center => r.x = first.x + (first.w - r.w) / 2.0,
                        Align::Right => r.x = first.x + first.w - r.w,
                        Align::Top => r.y = first.y,
                        Align::Middle => r.y = first.y + (first.h - r.h) / 2.0,
                        Align::Bottom => r.y = first.y + first.h - r.h,
                    }
                }
                self.arrange(s, all)
            }
            Op::Distribute { ids, dir } => {
                let mut all = self.rects(ids);
                let across = *dir == Direction::Horizontal;
                let start = |r: &Rect| if across { r.x } else { r.y };
                let length = |r: &Rect| if across { r.w } else { r.h };
                all.sort_by(|a, b| start(&a.1).total_cmp(&start(&b.1)));
                let (Some(first), Some(last)) = (all.first(), all.last()) else {
                    return Ok(());
                };
                let from = start(&first.1);
                let span = start(&last.1) + length(&last.1) - from;
                let filled: f64 = all.iter().map(|p| length(&p.1)).sum();
                #[allow(clippy::cast_precision_loss)]
                let gap = (span - filled) / (all.len().max(2) - 1) as f64;
                let mut cursor = from;
                for (_, r) in &mut all {
                    let size = length(r);
                    if across {
                        r.x = cursor;
                    } else {
                        r.y = cursor;
                    }
                    cursor += size + gap;
                }
                self.arrange(s, all)
            }
            Op::Animation { id, entrance } => {
                let (Some(slide), Some(placed)) = (&self.slide, self.shapes.get(id)) else {
                    return Err(ComError::Failed("нет фигуры".to_owned()));
                };
                let sequence = s.path(slide, &["TimeLine", "MainSequence"])?;
                let effect = match entrance {
                    Entrance::Appear => 1,
                    Entrance::Fade => 10,
                    Entrance::Wipe => 22,
                };
                // Уровень не задаём, запуск после предыдущего (3).
                s.call(
                    &sequence,
                    "AddEffect",
                    &[
                        Val::Obj(placed.shape.clone()),
                        Val::Int(effect),
                        Val::Int(0),
                        Val::Int(3),
                    ],
                )?;
                Ok(())
            }
            Op::Theme {
                colors,
                heading_font,
                body_font,
            } => {
                // Тема перекрасила бы и слайды хозяина: только в пустой презентации.
                if !self.fresh {
                    return Ok(());
                }
                let theme = s.path(&self.document, &["SlideMaster", "Theme"])?;
                if !colors.is_empty() {
                    let scheme = s.obj(&theme, "ThemeColorScheme", &[])?;
                    // msoThemeAccent1 = 5.
                    for (i, color) in (5..).zip(colors) {
                        let one = s.obj(&scheme, "Colors", &[Val::Int(i)])?;
                        s.put(&one, "RGB", Val::Int(rgb(color)))?;
                    }
                }
                let fonts = s.obj(&theme, "ThemeFontScheme", &[])?;
                for (role, name) in [("MajorFont", heading_font), ("MinorFont", body_font)] {
                    if let Some(name) = name {
                        let set = s.obj(&fonts, role, &[])?;
                        // msoThemeLatin = 1.
                        let latin = s.obj(&set, "Item", &[Val::Int(1)])?;
                        s.put(&latin, "Name", Val::Str(name.clone()))?;
                    }
                }
                Ok(())
            }
            _ => Err(ComError::Failed("не для PowerPoint".to_owned())),
        }
    }
}
