//! Урок одного умения: способы, пробы, отбор и подтверждение.

use super::{
    Drill, Expect, Noise, Picture, SETTLED, Sheet, Trial, moved, swapped, typed, types, yes,
};

#[derive(Clone, Copy)]
pub(super) enum Check {
    Passed,
    Wrong(Expect),
    Unread,
    Incomplete,
}

/// Урок одного умения на листе.
pub struct Lesson<S> {
    pub(super) sheet: S,
    pub(super) blank: Picture,
    /// Шум этого листа.
    pub(super) noise: Noise,
    /// Шагов после чистого листа: столько отмен может понадобиться.
    pub(super) dirty: usize,
    /// Слова последнего способа и в скольких местах они были видны до него.
    pub(super) words: Option<(Vec<String>, usize)>,
    /// Точный итог умения.
    pub(super) expect: Vec<Expect>,
    /// Другие числа для подтверждения.
    pub(super) swap: &'static [(&'static str, &'static str)],
    /// Хотя бы один способ полностью исполнен, но оценить его не удалось.
    pub(super) had_unread: bool,
}

impl<S: Sheet> Lesson<S> {
    /// Видны ли на листе напечатанные слова: снимок мелкий текст в большом окне может упустить.
    fn written(&mut self) -> bool {
        let Some((words, before)) = &self.words else {
            return false;
        };
        self.sheet.count(words).is_some_and(|now| now > *before)
    }

    /// Отменять, пока напечатанное не исчезнет: оформление и текст это разные записи отмены.
    fn unwrite(&mut self) -> bool {
        for _ in 0..=self.dirty * 2 {
            // Не прочитать — не доказано.
            let Some((words, before)) = &self.words else {
                return false;
            };
            match self.sheet.count(words) {
                Some(now) if now <= *before => return true,
                Some(_) if !self.sheet.interrupted() && self.sheet.undo() => {}
                _ => return false,
            }
        }
        false
    }

    /// Урок на листе, который сейчас чист. `None`: лист не снять, оценивать нечем.
    pub fn new(mut sheet: S) -> Option<Self> {
        let first = sheet.picture()?;
        sheet.blink();
        let blank = sheet.picture()?;
        let noise = Noise::between(&first, &blank);
        Some(Self {
            sheet,
            blank,
            noise,
            dirty: 0,
            words: None,
            expect: Vec::new(),
            swap: &[],
            had_unread: false,
        })
    }

    /// Сверять с точным итогом: след на листе говорит лишь, что что-то изменилось.
    #[must_use]
    pub fn expecting(mut self, expect: &[Expect]) -> Self {
        self.expect = expect.to_vec();
        self
    }

    /// Подтверждать удачу на других числах.
    #[must_use]
    pub const fn swapping(mut self, swap: &'static [(&'static str, &'static str)]) -> Self {
        self.swap = swap;
        self
    }

    /// Если нет победителя, при пропуске проверки рано признавать границу умения.
    #[must_use]
    pub const fn had_unread_result(&self) -> bool {
        self.had_unread
    }

    /// Одно явное несовпадение опровергает результат. Для успеха нужны все ответы.
    fn check(&mut self, shown: &[Option<usize>]) -> Check {
        let mut missing = None;
        for (&what, before) in self.expect.iter().zip(shown) {
            let holds = match what {
                Expect::Shown(value) => before
                    .zip(self.sheet.count(&[value.to_owned()]))
                    .map(|(before, now)| now > before),
                _ => self.sheet.holds(what),
            };
            match holds {
                Some(true) => {}
                Some(false) => return Check::Wrong(what),
                None => missing = Some(what),
            }
        }
        if let Some(what) = missing {
            self.had_unread = true;
            self.sheet.unread(what);
            Check::Unread
        } else {
            Check::Passed
        }
    }

    /// Снимок, который должен отличаться от `old`: если не отличается, программа могла ещё не
    /// перерисоваться, и второй взгляд идёт после долгого ожидания.
    fn look_twice(&mut self, old: &Picture) -> Option<Picture> {
        let now = self.sheet.picture()?;
        if now.differs_beyond(old, self.noise) || self.sheet.interrupted() {
            return Some(now);
        }
        self.sheet.linger();
        self.sheet.picture()
    }

    /// Вернуть лист, чтобы закрыть его.
    pub fn into_sheet(self) -> S {
        self.sheet
    }
}

impl<S: Sheet> Drill for Lesson<S> {
    type Way = String;

    fn reset(&mut self) -> bool {
        let Some(mut last) = self.sheet.picture() else {
            return false;
        };
        let mut still = 0;
        // Один шаг плана может стать в программе несколькими записями отмены.
        for _ in 0..=self.dirty * 2 + SETTLED {
            // Лист чист, но окно выглядит иначе (открылась вкладка или панель): это новое начало.
            let same = !last.differs_beyond(&self.blank, self.noise) || still == SETTLED;
            // Снимок прежний, а пробный текст на листе: следующий способ принял бы его за свой.
            if same && !self.written() {
                self.blank = last;
                self.dirty = 0;
                self.words = None;
                return true;
            }
            if self.sheet.interrupted() || !self.sheet.undo() {
                return false;
            }
            let Some(now) = self.sheet.picture() else {
                return false;
            };
            still = if now.differs_beyond(&last, self.noise) {
                0
            } else {
                still + 1
            };
            last = now;
        }
        false
    }

    fn attempt(&mut self, way: &String) -> Option<Trial> {
        let words = typed(way);
        self.words = (!words.is_empty())
            .then(|| self.sheet.count(&words))
            .flatten()
            .map(|before| (words, before));
        let shown: Vec<Option<usize>> = self
            .expect
            .iter()
            .map(|e| match e {
                // Набранный ответ ничего не доказывает: посчитать его должна была программа.
                Expect::Shown(value) if types(way, value) => Some(usize::MAX),
                Expect::Shown(value) => self.sheet.count(&[(*value).to_owned()]),
                _ => None,
            })
            .collect();
        let began = self.sheet.now_ms();
        let steps = self.sheet.run(way);
        let took = self.sheet.now_ms().saturating_sub(began);
        self.dirty = steps.total.max(1);
        if steps.total == 0 {
            return None;
        }
        // След на листе это то, что исчезает от «отменить». Открытая вкладка, панель или выбранный
        // инструмент меняют окно, но отменять в них нечего.
        let blank = self.blank.clone();
        // Ни один шаг не исполнился: ждать следа незачем.
        let after = if steps.done == 0 {
            self.sheet.picture()?
        } else {
            self.look_twice(&blank)?
        };
        let marked = after.differs_beyond(&blank, self.noise);
        let written = steps.done > 0 && self.written();
        // До отмены: потом сверять уже нечего.
        let check = if steps.done == steps.total {
            self.check(&shown)
        } else {
            Check::Incomplete
        };
        let undone = (marked || written) && !self.sheet.interrupted() && self.sheet.undo();
        let changed = undone
            && (self.look_twice(&after)?.differs_beyond(&after, self.noise)
                || written && self.unwrite());
        if !changed && steps.done == steps.total {
            let (w, h) = (after.width, after.luma.len() / after.width.max(1));
            let Noise { shade, caret } = self.noise;
            self.sheet.no_trace(format!(
                "лист {w}×{h}, порог {shade}/{caret}, изменился: {}, текст найден: {}, отмена послана: {}",
                yes(marked),
                yes(written),
                yes(undone)
            ));
        }
        // Сначала обычная отмена, даже если итог прочитать не получилось.
        match check {
            Check::Unread => return None,
            Check::Wrong(what) => self.sheet.wrong(what),
            Check::Passed | Check::Incomplete => {}
        }
        #[allow(clippy::cast_precision_loss)]
        let share = |n: usize| n.min(steps.total) as f32 / steps.total as f32;
        // Без следа на листе умение не удалось, сколько бы кнопок ни нажалось.
        let good = changed && matches!(check, Check::Passed);
        let score =
            share(steps.done) * 70.0 + if good { 25.0 } else { 0.0 } + share(steps.proven) * 5.0;
        Some(Trial {
            score,
            cost: u32::try_from(took).unwrap_or(u32::MAX),
        })
    }

    fn confirm(&mut self, way: &String) -> Option<Trial> {
        if self.swap.is_empty() {
            return self.attempt(way);
        }
        let other = self.expect.iter().map(|e| e.swapped(self.swap)).collect();
        let usual = std::mem::replace(&mut self.expect, other);
        let trial = self.attempt(&moved(&swapped(way, self.swap)));
        self.expect = usual;
        trial
    }

    fn interrupted(&mut self) -> bool {
        self.sheet.interrupted()
    }
}
