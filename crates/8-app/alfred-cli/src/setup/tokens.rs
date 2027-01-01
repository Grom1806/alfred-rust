//! Учёт токенов в консоли: суффикс строки таймингов и итог сессии при выходе.

use std::fmt::Write as _;

use alfred_domain::TurnEvent;

/// Число с пробелами между тысячами: `18000` → `18 000`.
pub(crate) fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// Расход разового вопроса мозгу: ` · токены 2 650/4 (запись в кэш 2 640)`.
pub(crate) fn asked(s: &alfred_claude::TurnStats) -> String {
    format!(
        " · токены {}/{} (запись в кэш {})",
        group(s.input_tokens + s.cache_read_tokens + s.cache_creation_tokens),
        group(s.output_tokens),
        group(s.cache_creation_tokens),
    )
}

/// Суффикс для строки таймингов: ` · токены 1 234 (+кэш 18 000)`; пусто, если токенов нет.
///
/// «Токены» — вход плюс выход использованного хода, «кэш» — чтение плюс запись кэша; запись
/// названа и отдельно: она в десятки раз дороже чтения.
/// Выброшенная спекуляция показывается отдельно как «впустую».
pub(crate) fn timing_suffix(events: &[TurnEvent]) -> String {
    let (mut used, mut cache, mut stored, mut wasted) = (0_u64, 0_u64, 0_u64, 0_u64);
    let mut any = false;
    for e in events {
        if let TurnEvent::Tokens {
            input,
            output,
            cache_read,
            cache_write,
            speculative,
            ..
        } = e
        {
            let plain = u64::from(*input) + u64::from(*output);
            if *speculative {
                wasted += plain;
            } else {
                any = true;
                used += plain;
                cache += u64::from(*cache_read) + u64::from(*cache_write);
                stored += u64::from(*cache_write);
            }
        }
    }
    let mut out = String::new();
    if any {
        let _ = write!(out, " · токены {}", group(used));
        if cache > 0 {
            let _ = write!(out, " (+кэш {}", group(cache));
            if stored > 0 {
                let _ = write!(out, ", из них запись {}", group(stored));
            }
            out.push(')');
        }
    }
    if wasted > 0 {
        let _ = write!(out, " · впустую {}", group(wasted));
    }
    out
}

/// Сколько мозг прочитал и ответил за круги: известно и у дела, которое кончилось на `done` раньше
/// итоговой строки CLI.
#[derive(Debug, Default)]
pub(crate) struct Read {
    context: u64,
    cached: u64,
    stored: u64,
    letters: u64,
}

impl Read {
    pub(crate) fn observe(&mut self, event: &TurnEvent) {
        if let TurnEvent::Round {
            context,
            cached,
            stored,
            letters,
            ..
        } = event
        {
            self.context += u64::from(*context);
            self.cached += u64::from(*cached);
            self.stored += u64::from(*stored);
            self.letters += u64::from(*letters);
        }
    }

    /// ` · прочитал 7 903 (из кэша 7 000, запись в кэш 900), ответ 120 знаков`; пусто, если мозг
    /// чисел не сказал.
    pub(crate) fn suffix(&self) -> String {
        if self.context == 0 {
            return String::new();
        }
        format!(
            " · прочитал {} (из кэша {}, запись в кэш {}), ответ {} знаков",
            group(self.context),
            group(self.cached),
            group(self.stored),
            group(self.letters),
        )
    }
}

/// Накопитель итога сессии по потоку событий хода.
#[derive(Debug, Default)]
pub(crate) struct SessionTokens {
    /// Ходы, законченные кодом.
    finished: u64,
    /// Из них отданные мозгу: они посчитаны в `per_deed`.
    handed_to_brain: u64,
    /// Токены каждого дела мозга.
    per_deed: Vec<u64>,
    /// Все обращения к мозгу: в одном деле их бывает несколько.
    rounds: u64,
    /// Идёт круг мозга: его `Finished` кончает круг, а не ход хозяина.
    in_round: bool,
    read: Read,
    wasted: u64,
}

impl SessionTokens {
    /// Учесть одно событие. Ход, не понятый кодом, считается за то дело, что решит мозг.
    pub(crate) fn observe(&mut self, event: &TurnEvent) {
        self.read.observe(event);
        match event {
            TurnEvent::Finished { .. } => {
                self.finished += u64::from(!std::mem::take(&mut self.in_round));
            }
            TurnEvent::NotUnderstood { .. } => self.handed_to_brain += 1,
            TurnEvent::Round { n, .. } => {
                self.rounds += 1;
                self.in_round = true;
                if *n == 1 {
                    self.per_deed.push(0);
                }
            }
            TurnEvent::Tokens {
                input,
                output,
                speculative,
                ..
            } => {
                let plain = u64::from(*input) + u64::from(*output);
                if *speculative {
                    self.wasted += plain;
                } else if let Some(deed) = self.per_deed.last_mut() {
                    *deed += plain;
                }
            }
            _ => {}
        }
    }

    /// Учесть все события.
    pub(crate) fn observe_all(&mut self, events: &[TurnEvent]) {
        for e in events {
            self.observe(e);
        }
    }

    /// Напечатать итог сессии, если ходы были.
    pub(crate) fn print_summary(&self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        self.summary().map_or(Ok(()), |s| writeln!(out, "{s}"))
    }

    /// Итог сессии: одна строка; `None`, если ходов не было.
    pub(crate) fn summary(&self) -> Option<String> {
        let brain = u64::try_from(self.per_deed.len()).unwrap_or(u64::MAX);
        let code = self.finished.saturating_sub(self.handed_to_brain);
        if code + brain == 0 {
            return None;
        }
        let sum: u64 = self.per_deed.iter().sum();
        Some(format!(
            "итог сессии: ходов {} · без мозга {code} · с мозгом {brain} (кругов {}) · токенов {} (медиана {} на ход) · впустую {}{}",
            code + brain,
            self.rounds,
            group(sum),
            group(median(&self.per_deed)),
            group(self.wasted),
            self.read.suffix(),
        ))
    }
}

/// Медиана; для чётного числа значений — целое среднее двух средних; для пустого — 0.
fn median(values: &[u64]) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    match (sorted.get(mid.wrapping_sub(1)), sorted.get(mid)) {
        (Some(lo), Some(hi)) if sorted.len().is_multiple_of(2) => (lo + hi) / 2,
        (_, Some(m)) => *m,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::TurnId;

    fn tokens(input: u32, output: u32, cache: u32, speculative: bool) -> TurnEvent {
        TurnEvent::Tokens {
            turn: TurnId::new(1),
            input,
            output,
            cache_read: cache,
            cache_write: 0,
            brain_calls: 1,
            speculative,
        }
    }

    fn finished() -> TurnEvent {
        TurnEvent::Finished {
            turn: TurnId::new(1),
        }
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1234), "1 234");
        assert_eq!(group(18_000), "18 000");
        assert_eq!(group(1_234_567), "1 234 567");
    }

    #[test]
    fn suffix_formats_tokens_cache_and_waste() {
        assert_eq!(timing_suffix(&[]), "");
        assert_eq!(
            timing_suffix(&[tokens(1000, 234, 18_000, false)]),
            " · токены 1 234 (+кэш 18 000)"
        );
        assert_eq!(timing_suffix(&[tokens(5, 5, 0, false)]), " · токены 10");
        let mut wrote = tokens(1, 2, 2700, false);
        if let TurnEvent::Tokens { cache_write, .. } = &mut wrote {
            *cache_write = 900;
        }
        assert_eq!(
            timing_suffix(&[wrote]),
            " · токены 3 (+кэш 3 600, из них запись 900)"
        );
        assert_eq!(
            timing_suffix(&[tokens(40, 60, 0, true), tokens(1, 2, 0, false)]),
            " · токены 3 · впустую 100"
        );
    }

    #[test]
    fn median_odd_even_empty() {
        assert_eq!(median(&[]), 0);
        assert_eq!(median(&[7]), 7);
        assert_eq!(median(&[9, 1, 5]), 5);
        assert_eq!(median(&[10, 2, 4, 8]), 6);
    }

    #[test]
    fn summary_counts_turns_and_waste() {
        let mut s = SessionTokens::default();
        assert_eq!(s.summary(), None);
        let round = |n| TurnEvent::Round {
            n,
            at_ms: 0,
            first_ms: None,
            wait_ms: 0,
            ms: 0,
            context: 7903,
            cached: 7000,
            stored: 900,
            letters: 40,
            model: "m".into(),
        };
        let handed = || TurnEvent::NotUnderstood {
            cause: alfred_domain::NotUnderstoodCause::Unknown,
            word: None,
        };
        // Два хода кода; дело мозга в один круг и дело в два круга; выброшенный запуск.
        s.observe_all(&[finished(), finished()]);
        s.observe_all(&[handed(), finished()]);
        s.observe_all(&[round(1), tokens(100, 50, 9000, false), finished()]);
        s.observe(&tokens(30, 20, 0, true));
        s.observe_all(&[handed(), finished()]);
        s.observe_all(&[round(1), tokens(200, 50, 0, false), finished()]);
        s.observe_all(&[round(2), tokens(100, 100, 0, false), finished()]);
        assert_eq!(
            s.summary().as_deref(),
            Some(
                "итог сессии: ходов 4 · без мозга 2 · с мозгом 2 (кругов 3) · токенов 600 (медиана 300 на ход) · впустую 50 \
· прочитал 23 709 (из кэша 21 000, запись в кэш 2 700), ответ 120 знаков"
            )
        );
    }
}
