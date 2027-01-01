//! Предохранитель ожидания: «нажали, ждём, пока откроется окно или меню». Чтение дерева программы
//! дорого, а опрос каждые 40 мс подвесил программу и раздул её память (живая проба 22.12). Одно
//! правило для любых действий, открывающих диалог:
//! - дерево читается один раз за взгляд;
//! - взглядов не больше `max`, между ними пауза `gap_ms`;
//! - перед каждым взглядом проверяется, что окно отвечает; молчит — взглядов больше нет.
//!
//! Время и проверка отклика приходят снаружи, поэтому правило проверяется без настоящей программы.

use alfred_domain::WindowRef;

use crate::Desktop;

/// Рост памяти программы с начала действия, после которого она считается неисправной, байт.
pub const MEMORY_GROWTH_LIMIT: u64 = 300 * 1024 * 1024;

/// Состояние окна после шага. Вызывающий решает сам: вопрос закрывается только отменой в окне,
/// которое открыл сам этот шаг, а на остальные за хозяина не отвечаем; на молчание и рост памяти
/// стоп без новых нажатий; на чужое окно не нажимать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterStep {
    /// Окно отвечает, вопросов нет, впереди оно же.
    Ready,
    /// Впереди вопрос или диалог этого окна.
    Question(WindowRef),
    /// Окно не отвечает.
    Silent,
    /// Память процесса выросла больше [`MEMORY_GROWTH_LIMIT`] с начала действия.
    MemoryGrowing,
    /// Впереди другое окно: чужая программа или другой документ того же процесса (он может быть
    /// открыт хозяином), вместе с их вопросами.
    Foreign(WindowRef),
}

/// Оценить окно. `memory_at_start` — память процесса, снятая до действия (`None` — не знаем).
/// Порядок: молчание и память важнее чужого окна, чужое окно важнее вопроса. Проверки,
/// которые не удались, не доказывают беды и пропускаются.
pub fn after_step(
    desktop: &impl Desktop,
    window: WindowRef,
    memory_at_start: Option<u64>,
) -> AfterStep {
    if desktop.responsiveness(window).is_ok_and(|r| r.hung) {
        return AfterStep::Silent;
    }
    if let (Some(start), Ok(Some(now))) = (memory_at_start, desktop.process_memory(window.pid))
        && now.saturating_sub(start) > MEMORY_GROWTH_LIMIT
    {
        return AfterStep::MemoryGrowing;
    }
    // У диалога с владельцем впереди числится владелец, то есть само окно.
    if let Ok(Some(front)) = desktop.foreground()
        && front != window
    {
        return AfterStep::Foreign(front);
    }
    match desktop.front_dialog() {
        Ok(Some(dialog)) => AfterStep::Question(dialog),
        _ => AfterStep::Ready,
    }
}

/// Чем кончилось ожидание.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait<T> {
    /// Дождались: результат взгляда.
    Seen(T),
    /// Окно перестало отвечать: ничего больше не читаем и не нажимаем.
    Silent,
    /// Взгляды кончились, а ждали зря.
    GaveUp,
}

/// Смотреть до `max` раз с паузой `gap_ms`. `pause(ms)` ждёт и говорит, отвечает ли окно
/// (`false` — молчит). `look` читает дерево один раз и возвращает результат, когда дождались.
pub fn look_until<T>(
    max: u32,
    gap_ms: u64,
    mut pause: impl FnMut(u64) -> bool,
    mut look: impl FnMut() -> Option<T>,
) -> Wait<T> {
    for _ in 0..max {
        if !pause(gap_ms) {
            return Wait::Silent;
        }
        if let Some(found) = look() {
            return Wait::Seen(found);
        }
    }
    Wait::GaveUp
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::FakeDesktop;
    use alfred_domain::AppId;

    #[test]
    fn after_step_puts_silence_before_a_question_and_a_question_before_ready() {
        let d = FakeDesktop::new();
        let w = d.add_window(AppId::new("notepad").expect("каноническое имя"));
        d.set_foreground(w);
        assert_eq!(after_step(&d, w, None), AfterStep::Ready);
        d.set_class(w, "#32770");
        assert_eq!(after_step(&d, w, None), AfterStep::Question(w));
        // Вопрос чужого окна не наш.
        let other = d.add_window(AppId::new("paint").expect("каноническое имя"));
        d.set_class(other, "#32770").set_foreground(other);
        assert_eq!(after_step(&d, w, None), AfterStep::Foreign(other));
        d.set_responsiveness(w, 5000, true);
        assert_eq!(after_step(&d, w, None), AfterStep::Silent);
    }

    #[test]
    fn stops_at_the_limit_and_does_not_read_a_silent_window() {
        let mut reads = 0;
        let got = look_until(
            4,
            250,
            |_| true,
            || {
                reads += 1;
                None::<()>
            },
        );
        assert_eq!((got, reads), (Wait::GaveUp, 4));
        let mut reads = 0;
        let mut answers = [true, true, false].into_iter();
        let got = look_until(
            6,
            250,
            |_| answers.next().unwrap_or(false),
            || {
                reads += 1;
                None::<()>
            },
        );
        // Третий раз окно промолчало: прочитали дважды, дальше не лезем.
        assert_eq!((got, reads), (Wait::Silent, 2));
        assert_eq!(look_until(3, 1, |_| true, || Some(7)), Wait::Seen(7));
    }
}
