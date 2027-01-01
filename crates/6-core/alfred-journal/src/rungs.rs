//! Отчёт о времени по ступеням лестницы способов (`docs/LADDER.md`): из журнала событий, одни
//! числа. Проверочные запуски (поле `run`) не считаются.

use std::fmt::Write as _;
use std::io::BufRead;

use alfred_domain::{Rung, TurnEvent};

const RUNGS: [(Rung, &str); 6] = [
    (Rung::Code, "1. код"),
    (Rung::Objects, "1а. объекты программы"),
    (Rung::Learned, "2. выученное"),
    (Rung::Keys, "3. клавиши и кнопки"),
    (Rung::Screen, "4. экран без мозга"),
    (Rung::Brain, "5. мозг"),
];

#[derive(Default)]
struct Tally {
    all: usize,
    ok: usize,
    ms: Vec<u32>,
}

/// Текст отчёта. Строки чужого или оборванного вида пропускаются.
pub fn rungs_report(journal: impl BufRead) -> String {
    let mut tally: [Tally; 6] = Default::default();
    for line in journal.split(b'\n').map_while(Result::ok) {
        let Ok(row) = serde_json::from_slice::<serde_json::Value>(&line) else {
            continue;
        };
        if row.get("run").is_some() {
            continue;
        }
        let (rung, ms, ok) = match serde_json::from_value::<TurnEvent>(row) {
            Ok(TurnEvent::Rung { rung, ms, ok }) => (rung, Some(ms), ok),
            // Время мозга пишет сам ход мозга.
            Ok(TurnEvent::BrainDone {
                end_ms, finished, ..
            }) => (Rung::Brain, end_ms, finished),
            _ => continue,
        };
        let Some(at) = RUNGS.iter().position(|(r, _)| *r == rung) else {
            continue;
        };
        let t = &mut tally[at];
        t.all += 1;
        t.ok += usize::from(ok);
        t.ms.extend(ms);
    }
    let mut out = String::from("Время по ступеням:");
    for ((_, name), t) in RUNGS.iter().zip(&mut tally) {
        if t.all == 0 {
            continue;
        }
        t.ms.sort_unstable();
        // Запись в строку не отказывает.
        let _ = write!(out, "\n{name}: {} раз, вышло {}", t.all, t.ok);
        if let (Some(middle), Some(most)) = (t.ms.get(t.ms.len() / 2), t.ms.last()) {
            let _ = write!(out, ", обычно {middle} мс, самое долгое {most} мс");
        }
    }
    if tally.iter().all(|t| t.all == 0) {
        out.push_str(" замеров ещё нет");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_counts_real_turns_and_skips_test_runs_and_junk() {
        let journal = concat!(
            "{\"ms\":1,\"event\":\"rung\",\"rung\":\"keys\",\"ms_spent\":40,\"ok\":true}\n",
            "{\"ms\":2,\"event\":\"rung\",\"rung\":\"keys\",\"ms_spent\":900,\"ok\":false}\n",
            "{\"ms\":3,\"run\":\"test\",\"event\":\"rung\",\"rung\":\"code\",\"ms_spent\":5,\"ok\":true}\n",
            "{\"ms\":4,\"event\":\"brain_done\",\"turn\":1,\"end_ms\":750,\"finished\":true}\n",
            "обрыв"
        );
        assert_eq!(
            rungs_report(journal.as_bytes()),
            "Время по ступеням:\n3. клавиши и кнопки: 2 раз, вышло 1, обычно 900 мс, самое долгое \
             900 мс\n5. мозг: 1 раз, вышло 1, обычно 750 мс, самое долгое 750 мс"
        );
    }
}
