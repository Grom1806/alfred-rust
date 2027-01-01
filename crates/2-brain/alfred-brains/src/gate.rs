//! Ворота первой годной строки плана: держат события, пока не ясно, что ответ годен.
//!
//! Нужны двум обёрткам: [`crate::TieredBrain`] (быстрая модель либо даёт строку плана, либо ход
//! уходит главной) и [`crate::RaceBrain`] (побеждает первый, у кого строка годная). Пока ворота
//! закрыты, наружу ничего не уходит, поэтому отказ от ответа не портит уже исполняемый план.

use alfred_claude::BrainEvent;

use crate::repair::repair_line;

/// Слово-просьба быстрой модели передать ход главной.
pub const ESCALATE_WORD: &str = "escalate";

/// Постоянная добавка к системному промпту быстрой модели (один и тот же текст каждый ход,
/// чтобы тёплая сессия и кэш префикса не сбрасывались).
pub const FAST_NOTE: &str = "If the request is complex, needs more than three steps, or you cannot settle it with one short `say` question, answer with the single word `escalate` and nothing else.";

/// Первые слова всех команд протокола (`alfred_plan::PROTOCOL`) и его добавок.
const COMMANDS: &[&str] = &[
    "open",
    "close",
    "minimize",
    "maximize",
    "window",
    "focus",
    "press",
    "type",
    "replace",
    "menu",
    "cmd",
    "toggle",
    "select",
    "expand",
    "collapse",
    "key",
    "drag",
    "double",
    "right",
    "hover",
    "wheel",
    "set",
    "read",
    "scroll",
    "undo",
    "site",
    "result",
    "visit",
    "search",
    "back",
    "click",
    "browser",
    "tab",
    "find_on_page",
    "learn_site",
    "form",
    "attach",
    "table_find",
    "table_open",
    "table_sort",
    "browse",
    "follow",
    "site_search",
    "find_file",
    "open_file",
    "open_folder",
    "copy_file",
    "move_file",
    "rename_file",
    "delete_file",
    "restore_file",
    "create_folder",
    "sort_files",
    "each",
    "new_files",
    "folder_size",
    "write_file",
    "read_file",
    "pdf_read",
    "pdf_join",
    "pdf_pages",
    "need",
    "remember",
    "recall",
    "forget",
    "remind",
    "remind_at",
    "later",
    "install",
    "uninstall",
    "timer",
    "power",
    "draw",
    "player",
    "say",
    "show",
    "talk",
    "own",
    "look",
    "lookup",
    "wait",
    "done",
];

/// Признаки отказа в тексте `say`: быстрая модель сдаётся, пусть решает главная.
const GIVE_UP: &[&str] = &["не могу", "can't", "cannot", "unable to", "не умею"];

/// Что за строка пришла от модели.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// Команда протокола (после косметической починки).
    Valid,
    /// Просьба передать ход главной модели.
    Escalate,
    /// Всё остальное: рассуждения, пустые строки, ограждения.
    Other,
}

/// Классифицирует одну строку ответа.
#[must_use]
pub fn classify_line(line: &str) -> LineKind {
    let Some(fixed) = repair_line(line) else {
        return LineKind::Other;
    };
    let (word, rest) = fixed
        .split_once(char::is_whitespace)
        .map_or((fixed.as_str(), ""), |(w, r)| (w, r));
    let word = word.to_ascii_lowercase();
    // `shift+drag`, `ctrl+click`: клавиши перед мышью команды не меняют.
    let word = word.rsplit('+').next().unwrap_or(&word).to_owned();
    if word == ESCALATE_WORD {
        return LineKind::Escalate;
    }
    if !COMMANDS.contains(&word.as_str()) {
        return LineKind::Other;
    }
    if word == "say" {
        let rest = rest.to_lowercase();
        if GIVE_UP.iter().any(|g| rest.contains(g)) {
            return LineKind::Escalate;
        }
    }
    LineKind::Valid
}

/// Исход подачи события в ворота.
#[derive(Debug, PartialEq)]
pub enum GateOut {
    /// Событие удержано, ждём дальше.
    Held,
    /// Годная строка найдена: ворота открыты, это всё удержанное вместе с текущим событием.
    Release(Vec<BrainEvent>),
    /// Модель просит передать ход главной.
    Escalate,
    /// Ход кончился без годной строки: удержанное вместе с `Done` или `Closed`.
    Ended(Vec<BrainEvent>),
}

/// Ворота одного ответа.
#[derive(Debug)]
pub struct PlanGate {
    held: Vec<BrainEvent>,
    partial: String,
    seen_delta: bool,
    escalate_enabled: bool,
}

impl PlanGate {
    /// Новые ворота. `escalate_enabled = false`: отказ и `escalate` считаются обычной строкой
    /// (в гонке отказ одного соперника не должен блокировать его ответ).
    #[must_use]
    pub fn new(escalate_enabled: bool) -> Self {
        Self {
            held: Vec::new(),
            partial: String::new(),
            seen_delta: false,
            escalate_enabled,
        }
    }

    /// Подаёт событие мозга.
    pub fn feed(&mut self, ev: BrainEvent) -> GateOut {
        match &ev {
            BrainEvent::TextDelta(t) => {
                self.seen_delta = true;
                self.partial.push_str(t);
            }
            // Мозг начал ответ заново, а отсюда ещё ничего не ушло: прежнее забыто.
            BrainEvent::Anew => {
                self.held.clear();
                self.partial.clear();
                self.seen_delta = false;
                return GateOut::Held;
            }
            // Полный текст после дельт - дубль, как в `RouterChunks`.
            BrainEvent::Text(_) if self.seen_delta => return GateOut::Held,
            BrainEvent::Text(t) => self.partial.push_str(t),
            BrainEvent::Done(_) | BrainEvent::Closed => {
                // Хвост без перевода строки тоже строка.
                let tail = std::mem::take(&mut self.partial);
                if let Some(out) = self.judge(&tail, &ev) {
                    return out;
                }
                self.held.push(ev);
                return GateOut::Ended(std::mem::take(&mut self.held));
            }
            _ => {}
        }
        // Полные строки, накопленные к этому моменту.
        while let Some(i) = self.partial.find('\n') {
            let line: String = self.partial.drain(..=i).collect();
            if let Some(out) = self.judge(&line, &ev) {
                return out;
            }
        }
        self.held.push(ev);
        GateOut::Held
    }

    /// `Some`, если строка решает судьбу ответа.
    fn judge(&mut self, line: &str, current: &BrainEvent) -> Option<GateOut> {
        match classify_line(line) {
            LineKind::Escalate if self.escalate_enabled => Some(GateOut::Escalate),
            LineKind::Valid | LineKind::Escalate => {
                self.held.push(current.clone());
                Some(GateOut::Release(std::mem::take(&mut self.held)))
            }
            LineKind::Other => None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use alfred_claude::TurnStats;

    fn d(s: &str) -> BrainEvent {
        BrainEvent::TextDelta(s.into())
    }

    #[test]
    fn every_protocol_command_word_is_known() {
        for line in alfred_plan::PROTOCOL.lines().skip(2) {
            if line.contains(" - ") && !line.starts_with('`') {
                let word = line.split_whitespace().next().unwrap_or("");
                assert!(COMMANDS.contains(&word), "{word}");
            }
        }
        for line in [
            alfred_plan::SHOW_PROTOCOL,
            alfred_plan::TALK_PROTOCOL,
            alfred_plan::OWN_PROTOCOL,
        ] {
            assert_eq!(classify_line(line), LineKind::Valid, "{line}");
        }
        assert_eq!(classify_line("open notepad"), LineKind::Valid);
        assert_eq!(classify_line("`delete_file отчёт`"), LineKind::Valid);
        assert_eq!(classify_line("1. press Save"), LineKind::Valid);
        assert_eq!(classify_line("открой chrome"), LineKind::Valid);
    }

    #[test]
    fn prose_and_fences_are_not_plan_lines() {
        assert_eq!(classify_line("Конечно, сейчас сделаю."), LineKind::Other);
        assert_eq!(classify_line("```"), LineKind::Other);
        assert_eq!(classify_line(""), LineKind::Other);
    }

    #[test]
    fn escalate_word_and_give_up_say() {
        assert_eq!(classify_line("escalate"), LineKind::Escalate);
        assert_eq!(classify_line("`escalate`"), LineKind::Escalate);
        assert_eq!(
            classify_line("say Не могу это сделать."),
            LineKind::Escalate
        );
        assert_eq!(classify_line("say Opened it."), LineKind::Valid);
    }

    #[test]
    fn gate_holds_until_first_complete_valid_line_then_releases_all() {
        let mut g = PlanGate::new(true);
        assert_eq!(g.feed(d("ope")), GateOut::Held);
        assert_eq!(g.feed(d("n notepad")), GateOut::Held);
        let GateOut::Release(evs) = g.feed(d("\n")) else {
            panic!("ворота должны открыться");
        };
        assert_eq!(evs, vec![d("ope"), d("n notepad"), d("\n")]);
    }

    #[test]
    fn prose_first_then_command_still_opens() {
        let mut g = PlanGate::new(true);
        assert_eq!(g.feed(d("Хорошо.\n")), GateOut::Held);
        assert!(matches!(g.feed(d("open x\n")), GateOut::Release(v) if v.len() == 2));
    }

    #[test]
    fn full_text_without_newline_is_judged_on_done() {
        let mut g = PlanGate::new(true);
        assert_eq!(g.feed(BrainEvent::Text("open x".into())), GateOut::Held);
        let GateOut::Release(v) = g.feed(BrainEvent::Done(TurnStats::default())) else {
            panic!();
        };
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn duplicate_full_text_after_deltas_is_dropped() {
        let mut g = PlanGate::new(true);
        assert_eq!(g.feed(d("hm\n")), GateOut::Held);
        assert_eq!(g.feed(BrainEvent::Text("open x\n".into())), GateOut::Held);
    }

    #[test]
    fn escalate_and_end_without_plan() {
        let mut g = PlanGate::new(true);
        assert_eq!(g.feed(d("escalate\n")), GateOut::Escalate);
        let mut g = PlanGate::new(true);
        assert_eq!(g.feed(d("Не знаю\n")), GateOut::Held);
        let GateOut::Ended(v) = g.feed(BrainEvent::Closed) else {
            panic!();
        };
        assert_eq!(v.last(), Some(&BrainEvent::Closed));
    }

    #[test]
    fn disabled_escalation_treats_refusal_as_a_line() {
        let mut g = PlanGate::new(false);
        assert!(matches!(g.feed(d("say Не могу.\n")), GateOut::Release(_)));
    }
}
