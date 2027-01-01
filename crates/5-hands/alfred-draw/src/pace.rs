//! Темп мазков по ответам программы. Предела точек в секунду заранее не знаем: у программы своя
//! скорость. Начинаем с малого (около тысячи точек в секунду), после каждой порции смотрим, как
//! быстро окно ответило: медленно — пауза растёт сразу, быстро — убывает по шагу.

/// Пауза между порциями в начале, мс.
pub const START_PAUSE_MS: u64 = 8;
/// Наименьшая пауза, мс.
const MIN_PAUSE_MS: u64 = 2;
/// Наибольшая пауза, мс.
const MAX_PAUSE_MS: u64 = 250;
/// Ответ окна дольше этого, мс, считается медленным.
const SLOW_MS: u64 = 40;
/// Ответ окна быстрее этого, мс, считается свободным.
const FAST_MS: u64 = 10;

/// Сколько ждём, пока зависшая программа очнётся, мс.
pub const HUNG_WAIT_MS: u64 = 5000;
/// Шаг ожидания, мс.
const HUNG_TICK_MS: u64 = 100;

/// Программа не успевает: не отвечает дольше срока.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hung;

/// Темп.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Пауза между порциями, мс.
    pub pause: u64,
    /// Самый долгий ответ окна за всё время, мс.
    pub worst: u64,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            pause: START_PAUSE_MS,
            worst: 0,
        }
    }
}

impl Pace {
    /// Учесть ответ окна `ms`.
    pub fn answered(&mut self, ms: u64) {
        self.worst = self.worst.max(ms);
        if ms > SLOW_MS {
            self.slower();
        } else if ms < FAST_MS {
            self.pause = self.pause.saturating_sub(1).max(MIN_PAUSE_MS);
        }
    }

    /// После зависания: пауза длиннее, ждём до [`HUNG_WAIT_MS`], пока `probe` снова ответит.
    ///
    /// # Errors
    /// [`Hung`]: программа так и не ответила, новых событий слать нельзя.
    pub fn recover(
        &mut self,
        probe: &mut dyn FnMut() -> Option<u64>,
        sleep: &mut dyn FnMut(u64),
    ) -> Result<(), Hung> {
        self.slower();
        let mut waited = 0;
        while probe().is_none() {
            if waited >= HUNG_WAIT_MS {
                return Err(Hung);
            }
            sleep(HUNG_TICK_MS);
            waited += HUNG_TICK_MS;
        }
        Ok(())
    }

    /// Пауза после порции событий по ответу окна: учесть ответ, при зависании ждать.
    ///
    /// # Errors
    /// [`Hung`], см. [`Pace::recover`].
    pub fn after_batch(
        &mut self,
        probe: &mut dyn FnMut() -> Option<u64>,
        sleep: &mut dyn FnMut(u64),
    ) -> Result<(), Hung> {
        sleep(self.pause);
        match probe() {
            Some(ms) => {
                self.answered(ms);
                Ok(())
            }
            None => self.recover(probe, sleep),
        }
    }

    /// Программа не успевает: пауза вдвое длиннее.
    pub fn slower(&mut self) {
        self.pause = (self.pause * 2).clamp(START_PAUSE_MS, MAX_PAUSE_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_answers_stretch_the_pause_at_once_and_fast_ones_shrink_it_slowly() {
        let mut p = Pace::default();
        p.answered(90);
        assert_eq!(p.pause, 2 * START_PAUSE_MS);
        assert_eq!(p.worst, 90);
        p.answered(1);
        assert_eq!(p.pause, 2 * START_PAUSE_MS - 1);
        for _ in 0..1000 {
            p.slower();
        }
        assert_eq!(p.pause, 250);
    }

    #[test]
    fn a_slow_window_slows_the_pace_and_a_hung_one_stops_the_batch() {
        let mut p = Pace::default();
        let mut slept = 0;
        // Окно отвечает за 90 мс три раза подряд: пауза растёт каждый раз.
        for _ in 0..3 {
            let before = p.pause;
            assert_eq!(
                p.after_batch(&mut || Some(90), &mut |ms| slept += ms),
                Ok(())
            );
            assert!(p.pause > before || p.pause == 250);
        }
        assert!(slept >= 3 * START_PAUSE_MS);
        // Окно очнулось за 300 мс: продолжаем.
        let mut left = 3;
        let mut probe = || {
            left -= 1;
            (left < 0).then_some(5)
        };
        assert_eq!(p.recover(&mut probe, &mut |_| ()), Ok(()));
        // Окно не отвечает вовсе: честный отказ после срока.
        let mut total = 0;
        assert_eq!(p.recover(&mut || None, &mut |ms| total += ms), Err(Hung));
        assert_eq!(total, HUNG_WAIT_MS);
    }
}
