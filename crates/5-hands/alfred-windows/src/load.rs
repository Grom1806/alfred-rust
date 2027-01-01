//! Слова ответа «что грузит компьютер»: без Windows, поэтому проверяется везде.

use std::fmt::Write as _;

use alfred_domain::LoadReport;

/// Сколько программ называть вслух.
const NAMED: usize = 3;
/// Меньше этого процессора программа не «грузит».
const LEAST_CPU: f64 = 1.0;
/// Меньше этого памяти называть незачем: 200 МБ.
const LEAST_BYTES: u64 = 200 << 20;

/// Расход одной программы со всеми её процессами.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Busy {
    /// Доля всего процессора, проценты.
    pub(crate) cpu: f64,
    /// Занятая память, байт.
    pub(crate) bytes: u64,
}

/// Оставить только тех, кто попадёт в ответ: за именами остальных в файлы не ходим.
pub(crate) fn keep_heaviest<K: Clone>(all: &mut Vec<(K, String, Busy)>) {
    all.sort_by_key(|x| std::cmp::Reverse(x.2.bytes));
    let memory: Vec<String> = all.iter().take(NAMED).map(|x| x.1.clone()).collect();
    all.sort_by(|a, b| b.2.cpu.total_cmp(&a.2.cpu));
    let mut place = 0;
    all.retain(|(_, name, _)| {
        place += 1;
        place <= NAMED || memory.contains(name)
    });
}

/// Ответ хозяину и те же числа для картины. `None` — ни одного процесса прочитать не вышло.
pub(crate) fn report(all: &[(String, Busy)]) -> Option<LoadReport> {
    if all.is_empty() {
        return None;
    }
    let list = |items: Vec<String>| items.join(", ");
    let mut by_cpu: Vec<_> = all.iter().filter(|x| x.1.cpu >= LEAST_CPU).collect();
    by_cpu.sort_by(|a, b| b.1.cpu.total_cmp(&a.1.cpu));
    let mut by_memory: Vec<_> = all.iter().filter(|x| x.1.bytes >= LEAST_BYTES).collect();
    by_memory.sort_by_key(|x| std::cmp::Reverse(x.1.bytes));
    by_cpu.truncate(NAMED);
    by_memory.truncate(NAMED);
    let cpu = by_cpu
        .iter()
        .map(|(name, one)| format!("{name} {:.0} %", one.cpu))
        .collect::<Vec<_>>();
    let memory = by_memory
        .iter()
        .map(|(name, one)| {
            let tenths = one.bytes * 10 / (1 << 30);
            format!("{name} {},{} ГБ", tenths / 10, tenths % 10)
        })
        .collect::<Vec<_>>();
    let mut said = if cpu.is_empty() {
        "Процессор почти свободен.".to_owned()
    } else {
        format!("Процессор больше всего занимают: {}.", list(cpu))
    };
    if !memory.is_empty() {
        let _ = write!(said, " Память: {}.", list(memory));
    }
    Some(LoadReport {
        said,
        // Доля не меньше единицы и не больше сотни: округление в целое ничего не теряет.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        cpu: by_cpu
            .iter()
            .map(|(name, one)| (name.clone(), one.cpu.round() as u32))
            .collect(),
        memory: by_memory
            .iter()
            .map(|(name, one)| (name.clone(), one.bytes))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heaviest_programs_are_named_once_with_their_numbers() {
        let one = |name: &str, cpu: f64, mb: u64| {
            let busy = Busy {
                cpu,
                bytes: mb << 20,
            };
            ((), name.to_owned(), busy)
        };
        let mut all = vec![
            one("Мелочь", 0.2, 30),
            one("Браузер", 12.4, 3300),
            one("Игра", 41.0, 900),
            one("Фон", 0.4, 5000),
            one("Почта", 2.0, 250),
        ];
        keep_heaviest(&mut all);
        assert_eq!(all.len(), 4);
        let named: Vec<_> = all.into_iter().map(|((), n, b)| (n, b)).collect();
        assert_eq!(
            report(&named).map(|r| r.said).as_deref(),
            Some(
                "Процессор больше всего занимают: Игра 41 %, Браузер 12 %, Почта 2 %. \
                 Память: Фон 4,8 ГБ, Браузер 3,2 ГБ, Игра 0,8 ГБ."
            )
        );
    }
}
