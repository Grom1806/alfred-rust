//! Тренировка одного умения: способы пробуются по очереди, итог измеряется, остаётся лучший.

/// Итог одной пробы: насколько вышло задуманное и чего это стоило.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trial {
    /// Оценка по прочитанному состоянию, 0..100.
    pub score: f32,
    /// Цена: миллисекунды или другая мера, одна на всю тренировку.
    pub cost: u32,
}

/// Проба умения в настоящей программе или на виртуальном холсте.
pub trait Drill {
    /// Способ сделать одно и то же.
    type Way;
    /// Вернуть чистый лист. `false`: не вышло, тренировка прекращается.
    fn reset(&mut self) -> bool;
    /// Сделать этим способом и оценить. `None`: способ не сработал.
    fn attempt(&mut self, way: &Self::Way) -> Option<Trial>;
    /// Подтвердить удачу тем же способом. Где можно, на других числах.
    fn confirm(&mut self, way: &Self::Way) -> Option<Trial> {
        self.attempt(way)
    }
    /// Не пора ли прекратить: хозяин вернулся за компьютер.
    fn interrupted(&mut self) -> bool {
        false
    }
}

/// Пределы тренировки.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Проб всего.
    pub trials: usize,
    /// Разница оценок, которую глаз не заметит: внутри неё выигрывает дешёвый способ.
    pub same: f32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            trials: 12,
            same: 0.5,
        }
    }
}

/// Чему научились.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Learned {
    /// Лучший способ и его худшая из двух оценок.
    Best {
        /// Номер способа.
        way: usize,
        /// Итог, который подтвердился повтором.
        trial: Trial,
    },
    /// Ни один способ не дал цели: лучший известный или ничего.
    Limit(Option<(usize, Trial)>),
    /// Прервано: хозяин вернулся или лист не очистился. Выводов нет.
    Stopped,
}

/// Тренировать умение. Каждый способ пробуется раз; лучший повторяется, и освоенным умение
/// считается, только если цель взята оба раза: одна удача ещё не умение.
pub fn practice<D: Drill>(drill: &mut D, ways: &[D::Way], goal: f32, budget: Budget) -> Learned {
    let mut left = budget.trials;
    let mut tried: Vec<(usize, Trial)> = Vec::with_capacity(ways.len());
    for (i, way) in ways.iter().enumerate() {
        // Одна проба остаётся на подтверждение.
        if left <= 1 {
            break;
        }
        left -= 1;
        if drill.interrupted() || !drill.reset() {
            return Learned::Stopped;
        }
        if let Some(t) = drill.attempt(way) {
            tried.push((i, t));
        }
    }
    let mut limit: Option<(usize, Trial)> = None;
    while let Some(at) = pick(&tried, budget.same) {
        let (way, first) = tried.swap_remove(at);
        if first.score < goal || left == 0 {
            limit = limit.or(Some((way, first)));
            break;
        }
        left -= 1;
        if drill.interrupted() || !drill.reset() {
            return Learned::Stopped;
        }
        if let Some(second) = drill.confirm(&ways[way]) {
            let trial = Trial {
                score: first.score.min(second.score),
                cost: first.cost.max(second.cost),
            };
            if trial.score >= goal {
                return Learned::Best { way, trial };
            }
            limit = limit.or(Some((way, trial)));
        }
    }
    Learned::Limit(limit)
}

/// Самый дешёвый среди неотличимых от лучшего по оценке.
fn pick(tried: &[(usize, Trial)], same: f32) -> Option<usize> {
    let top = tried.iter().map(|(_, t)| t.score).reduce(f32::max)?;
    (0..tried.len())
        .filter(|&i| tried[i].1.score >= top - same)
        .min_by_key(|&i| tried[i].1.cost)
}

/// Одно молчание мозга — ещё не повод бросать умение: просим ещё раз. Ошибка — код причины.
/// `hopeless` — повтор не поможет (кончился лимит, нет входа): только тратил бы подписку.
///
/// # Errors
/// Код причины последней из двух просьб (или первой, если пора уступить компьютер).
pub fn twice<T>(
    pause: std::time::Duration,
    stop: &dyn Fn() -> bool,
    hopeless: &dyn Fn(&str) -> bool,
    mut ask: impl FnMut() -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    ask().or_else(|why| {
        if hopeless(why) {
            return Err(why);
        }
        std::thread::sleep(pause);
        if stop() { Err(why) } else { ask() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Способ это список итогов по порядку проб.
    struct Fake {
        seen: Vec<usize>,
        stop: bool,
    }

    impl Drill for Fake {
        type Way = (usize, &'static [Option<(f32, u32)>]);
        fn reset(&mut self) -> bool {
            true
        }
        fn attempt(&mut self, (id, results): &Self::Way) -> Option<Trial> {
            let n = self.seen.iter().filter(|s| *s == id).count();
            self.seen.push(*id);
            results[n.min(results.len() - 1)].map(|(score, cost)| Trial { score, cost })
        }
        fn interrupted(&mut self) -> bool {
            self.stop
        }
    }

    fn run(ways: &[<Fake as Drill>::Way], stop: bool) -> Learned {
        let mut fake = Fake {
            seen: Vec::new(),
            stop,
        };
        practice(&mut fake, ways, 90.0, Budget::default())
    }

    #[test]
    fn cheap_way_wins_among_equals_and_one_lucky_try_is_not_mastery() {
        let way = |l| match l {
            Learned::Best { way, .. } => Some(way),
            _ => None,
        };
        // Второй так же хорош и дешевле; третий сломан.
        let ways: &[<Fake as Drill>::Way] = &[
            (0, &[Some((97.0, 900))]),
            (1, &[Some((96.8, 100))]),
            (2, &[None]),
        ];
        assert_eq!(way(run(ways, false)), Some(1));
        // Лучший при повторе сорвался: берётся следующий надёжный.
        let ways: &[<Fake as Drill>::Way] = &[
            (0, &[Some((99.0, 10)), Some((20.0, 10))]),
            (1, &[Some((92.0, 50))]),
        ];
        assert_eq!(way(run(ways, false)), Some(1));
        let weak: &[<Fake as Drill>::Way] = &[(0, &[Some((40.0, 10))])];
        assert!(matches!(run(weak, false), Learned::Limit(Some((0, _)))));
        assert_eq!(run(weak, true), Learned::Stopped);
    }

    #[test]
    fn one_silence_is_asked_again_and_two_report_the_code() {
        let pause = std::time::Duration::ZERO;
        let mut answers = vec![Ok("способы"), Err("таймаут")];
        let limit = |why: &str| why == "лимит";
        let got = twice(pause, &|| false, &limit, || {
            answers.pop().unwrap_or(Err("лишняя просьба"))
        });
        assert_eq!(got, Ok("способы"));
        let mut answers = vec![Err("лимит"), Err("таймаут")];
        let mut ask = || answers.pop().unwrap_or(Err("лишняя просьба"));
        let got: Result<(), _> = twice(pause, &|| false, &limit, &mut ask);
        assert_eq!(got, Err("лимит"));
        // Лимит кончился: второй просьбы нет.
        let mut asked = 0;
        let got: Result<(), _> = twice(pause, &|| false, &limit, || {
            asked += 1;
            Err("лимит")
        });
        assert_eq!((got, asked), (Err("лимит"), 1));
    }
}
