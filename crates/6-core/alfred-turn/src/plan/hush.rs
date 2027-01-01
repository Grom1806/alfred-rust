//! Что из дела звучит. Удавшиеся шаги молчат, и хозяин слышит итог, а не «Нажал. Напечатал,
//! проверить не могу. Нажал.» двадцать раз подряд (24.12). Дело в один шаг называет этот шаг, а
//! долгое на втором шаге или круге говорит «Делаю.»: чужие надписи с кнопок хозяину не ответ.
//!
//! Только для дела, на которое в конце смотрит проверяющий: недоказанное назовёт он, см.
//! [`verdict`](super::verdict). Без него каждый шаг звучит, как раньше.

use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, ActionOutcome, ActionRequest, FailReason, FolderAsk, WebTabOp};
use alfred_exec::{Answer, Clock, Detail, Drew, FolderTold, ForeignText, IntentLog, NO_SOURCE};

use super::Run;
use super::answer::asks;
use super::rounds::in_a_window;
use super::step::in_own_window;
use super::steps::Heard;
use crate::check::unproven;
use crate::unfinished::wants_words;
use crate::{PlanReply, TurnEngine, reply, reply_world};

/// Итог дела, о котором мозг не сказал ничего.
const READY: &str = "Готово.";
/// Первый звук долгого дела.
const GOING: &str = "Делаю.";
/// То же, пока мозг лишь ищет.
const SEEKING: &str = "Ищу.";

/// Сколько голос тратит на знак. Мера грубая: по ней видно лишь, отстал ли он от дела.
const PER_CHAR: Duration = Duration::from_millis(66);
/// Отчёт, до которого голосу говорить дольше, прозвучал бы, когда дело уже о другом, и задержал бы
/// ответ: хозяин ждал его лишние 4-12 секунд (шесть больших дел 25.12).
const LATE: Duration = Duration::from_secs(1);

/// Молчавшие шаги одного дела.
#[derive(Debug, Default)]
pub(super) struct Hush {
    /// Хозяин уже слышал, что дело пошло.
    begun: bool,
    /// Шаги, о которых хозяин после последних слов не слышал.
    steps: u32,
    /// Слова последнего из них.
    last: Box<str>,
    /// Что нашлось в файлах и папках, а хозяин ещё не слышал.
    found: Vec<Found>,
    /// Сколько удалось шагов, которые что-то сделали.
    deeds: usize,
    /// Мозг что-то назвал: «а большой назови сценарий» это уже дело, а не вопрос.
    renamed: bool,
    /// До какого мига голосу хватит уже отданных слов.
    speaks_until: Option<Instant>,
}

impl Hush {
    /// Слова ушли голосу: они прозвучат после прежних.
    pub(super) fn speaks(&mut self, words: &str) {
        let now = Instant::now();
        let from = self.speaks_until.map_or(now, |until| until.max(now));
        let chars = u32::try_from(words.chars().count()).unwrap_or(u32::MAX);
        self.speaks_until = from.checked_add(PER_CHAR.saturating_mul(chars));
    }

    /// Отстал ли голос от дела.
    fn is_late(&self) -> bool {
        self.speaks_until
            .is_some_and(|until| until.saturating_duration_since(Instant::now()) > LATE)
    }

    /// То же, что [`Rounds::untold`](super::Rounds::untold).
    pub(super) fn untold(&mut self, plan: &mut PlanReply) -> Option<String> {
        let mut words = Vec::new();
        for one in std::mem::take(&mut self.found) {
            words.push(one.words);
            if let Some(names) = one.names {
                plan.page = Some(match plan.page.take() {
                    Some(first) => joined(&first, &names),
                    None => names,
                });
            }
        }
        let words = words.join(" ");
        if words.is_empty() {
            return None;
        }
        if !plan.text.is_empty() {
            plan.text.push(' ');
        }
        plan.text.push_str(&words);
        Some(words)
    }

    /// Ждут ли имена из папки: их дали сайты.
    pub(super) fn names(&self) -> bool {
        self.found.iter().any(|f| f.names.is_some())
    }
}

/// Ответ поиска в файлах. Его прочёл мозг, а хозяину он нужен, только если о нём и просили: «Нашёл 10
/// файлов. В папке «Ремонт» 2 файла. Дописал в план.txt. смета.xlsx, план.txt» вместо «Дописал в
/// план.txt» (25.12).
#[derive(Debug)]
struct Found {
    /// Круг, в котором нашлось: в том же круге мозг ответа ещё не видел.
    round: u32,
    /// Слова кода: «Нашёл: смета.pdf.»
    words: Box<str>,
    /// Имена из папки: чужой текст, только вслух.
    names: Option<ForeignText>,
    /// Что искали и что нашлось, строчными.
    about: Vec<String>,
    /// С найденным мозг уже что-то сделал.
    used: bool,
}

impl Found {
    fn new(round: u32, kind: &ActionKind, detail: &Detail, words: &str) -> Option<Self> {
        let sought = match (kind, detail) {
            (ActionKind::FindFile { query }, Detail::Found(found)) if !found.indexing => query,
            (ActionKind::AskFolder { folder, .. }, Detail::Folder(_)) => folder,
            _ => return None,
        };
        let name = |place: &str| {
            let name = place.rsplit(['\\', '/']).next().unwrap_or_default();
            name.to_lowercase()
        };
        let about = std::iter::once(sought.as_str()).chain(detail.places());
        Some(Self {
            round,
            words: words.into(),
            names: None,
            about: about.map(name).filter(|n| n.chars().count() > 2).collect(),
            used: false,
        })
    }

    /// Названо ли в `text` (строчными) то, что искали или нашли; окончание файла вслух не говорят.
    fn named(&self, text: &str) -> bool {
        let stem = |name: &String| {
            name.rsplit_once('.')
                .map_or(name.len(), |(stem, _)| stem.len())
        };
        self.about
            .iter()
            .any(|name| text.contains(&name[..stem(name)]))
    }
}

/// Молчит ли удавшийся шаг: дела вне окна впереди (файлы, напоминания, запуск) звучат всегда.
fn may_hush(kind: &ActionKind) -> bool {
    // Нужную вкладку мозг ищет перебором: «Переключился.» четыре раза подряд (проба 25.12).
    let looks_through = matches!(
        kind,
        ActionKind::FocusApp { .. }
            | ActionKind::WebTab {
                op: WebTabOp::Switch(_)
            }
    );
    in_own_window(kind) || looks_through || on_page(kind)
}

/// Осечка, после которой мозг пробует иначе: хозяину о ней слышать незачем, пока есть ещё круг.
const fn aside(kind: &ActionKind) -> bool {
    matches!(kind, ActionKind::LookImage) || on_page(kind)
}

/// Документ не начат: мозг макета не видел файла, о котором речь. Мозг прочтёт его и позовёт снова.
fn lacks_source(outcome: &ActionOutcome) -> bool {
    matches!(outcome, ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if detail == NO_SOURCE)
}

/// Отчёт ли это о деле, сделанном целиком. Ответ на вопрос, оговорка и неполный итог звучат всегда.
fn is_whole(detail: Option<&Detail>) -> bool {
    fn drawn(drew: &Drew) -> bool {
        match drew {
            Drew::Made { failed: 0, .. } => true,
            Drew::Saved { rest, file, .. } => file.is_ok() && drawn(rest),
            _ => false,
        }
    }
    match detail {
        Some(Detail::Sorted(_, count)) => count.skipped == 0 && !count.stopped,
        Some(Detail::Each(told)) => {
            told.missed().is_empty() && !told.stopped && told.waits.is_none()
        }
        Some(Detail::Drawn(drew)) => drawn(drew),
        Some(
            Detail::File(_)
            | Detail::Opened(..)
            | Detail::PdfMade(_)
            | Detail::Reminded(_)
            | Detail::Stored(_)
            | Detail::NewSheet,
        )
        | None => true,
        Some(_) => false,
    }
}

/// Шаг по открытой странице: сам он хозяину не ответ, ответ скажет мозг.
const fn on_page(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::FindOnPage { .. } | ActionKind::WebBack | ActionKind::WebScroll { .. }
    )
}

/// Знать ли мозгу, что хозяин уже услышал об этом шаге: ответ на вопрос второй раз звучать не должен,
/// а «Открыл Блокнот» ничего нового не говорит.
fn is_news(kind: &ActionKind, detail: Option<&Detail>) -> bool {
    let window = in_a_window(kind) && !matches!(kind, ActionKind::ReadValue { .. });
    let opens = matches!(
        kind,
        ActionKind::OpenApp { .. } | ActionKind::CloseApp { .. } | ActionKind::FocusApp { .. }
    );
    let shown = detail.is_some_and(|d| matches!(d.answer(), Answer::Nothing | Answer::Foreign(_)));
    !(window || opens || shown)
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Слова о конченом шаге.
    pub(super) fn tell_step(
        &self,
        req: &ActionRequest,
        outcome: &ActionOutcome,
        detail: Option<&Detail>,
        run: &mut Run<'_>,
    ) {
        let words = reply::spoken(outcome, &req.kind, self.parser.catalog(), detail);
        if !outcome.is_success() {
            let aside = aside(&req.kind) || lacks_source(outcome);
            if aside && run.rounds.is_some() && self.may_go_on() {
                return;
            }
            run.say(&words);
            // Неудача сказана вслух: итоговый взгляд второй фразой не нужен.
            run.told();
            return;
        }
        if detail.is_some_and(|d| run.holds_found(&req.kind, d, &words)) {
            return;
        }
        let checked = self.check.is_some() && !self.check_task.is_empty();
        let quiet = (detail.is_none() || on_page(&req.kind)) && may_hush(&req.kind);
        let late = run.is_late() && !asks(&req.kind, detail) && is_whole(detail);
        if checked && (quiet || late) {
            run.say_step(&words, unproven(&req.kind, outcome).is_some());
            // Хозяин этого не слышал: мозг узнаёт, что вышло, и скажет в ответе сам.
            let known = detail.is_some_and(|d| matches!(d.answer(), Answer::Local(_)));
            if !quiet
                && !known
                && is_news(&req.kind, detail)
                && let Some(r) = run.rounds.as_mut()
            {
                r.answer(Heard::found(&words));
            }
        } else {
            run.voice(&words);
            if let Some(r) = run.rounds.as_mut() {
                r.hush.begun = true;
                if is_news(&req.kind, detail) {
                    r.answer(Heard::told(&words));
                }
            }
        }
    }

    /// Конец дела: найденное звучит, если о нём и просили. Мозг сказал о нём сам или сделал с ним всё,
    /// о чём просили, значит, это были его поиски, и хозяину они ни к чему.
    pub(super) fn tell_found(&self, run: &mut Run<'_>) {
        let Some(h) = run.rounds.as_mut().map(|r| &mut r.hush) else {
            return;
        };
        let (found, deeds) = (std::mem::take(&mut h.found), h.deeds);
        let renamed = h.renamed;
        if found.is_empty() {
            return;
        }
        let task = self.for_the_brain();
        let asks = if renamed {
            wants_words(&task.to_lowercase().replace("назови", ""))
        } else {
            wants_words(task)
        };
        let done = deeds >= alfred_intent::parts(task) && !asks;
        for one in found.into_iter().filter(|f| !(f.used && done)) {
            run.voice(&one.words);
            if let Some(names) = one.names {
                run.page = Some(match run.page.take() {
                    Some(first) => joined(&first, &names),
                    None => names,
                });
            }
        }
    }
}

fn joined(first: &ForeignText, more: &ForeignText) -> ForeignText {
    ForeignText::new(format!("{} {}", first.expose(), more.expose()))
}

impl Run<'_> {
    /// Прозвучал бы отчёт о шаге заметно позже самого шага.
    fn is_late(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.hush.is_late())
    }

    /// Придержать найденное в деле по кругам. `false`: это не поиск в файлах или мозг ответа не увидит.
    fn holds_found(&mut self, kind: &ActionKind, detail: &Detail, words: &str) -> bool {
        let Some(r) = self.rounds.as_mut() else {
            return false;
        };
        let found = Found::new(r.number(), kind, detail, words);
        let held = found.is_some();
        r.hush.found.extend(found);
        held
    }

    /// Имена файлов дали сайты: только вслух, в историю они не идут. Спросили о нескольком сразу:
    /// звучит всё.
    pub(super) fn hears_names(&mut self, kind: &ActionKind, told: FolderTold) {
        let ActionKind::AskFolder { ask, .. } = kind else {
            return;
        };
        let held = self.rounds.as_mut().map(|r| &mut r.hush.found);
        let first =
            self.page.is_some() || held.is_some_and(|all| all.iter().any(|f| f.names.is_some()));
        let more = match ask {
            FolderAsk::Size => ForeignText::new(reply_world::largest(&told)),
            FolderAsk::Fresh(p) if first => {
                let names = told.names.expose();
                ForeignText::new(format!("{}: {names}", reply_world::period(*p)))
            }
            FolderAsk::Fresh(_) => told.names,
        };
        let last = self.rounds.as_mut().and_then(|r| r.hush.found.last_mut());
        if let Some(last) = last {
            last.names = Some(more);
            return;
        }
        self.page = Some(match self.page.take() {
            Some(first) => joined(&first, &more),
            None => more,
        });
    }

    /// Шаг удался. Назвал найденное или место, где искал, значит, ради этого и искал.
    pub(super) fn deed_done(&mut self, kind: &ActionKind, detail: Option<&Detail>, line: &str) {
        let Some(r) = self.rounds.as_mut().filter(|_| !asks(kind, detail)) else {
            return;
        };
        r.hush.deeds += 1;
        r.hush.renamed |= matches!(kind, ActionKind::RenameFile { .. });
        let line = line.to_lowercase();
        for found in &mut r.hush.found {
            found.used |= found.about.iter().any(|name| line.contains(name));
        }
    }

    /// Мозг ответил хозяину сам: найденное до этого ответа он уже видел. Просьба не из `one` части:
    /// «Перенёс билет» о найденной смете ничего не говорит, и она ещё прозвучит.
    pub(super) fn found_told(&mut self, text: &str, one: bool) {
        if let Some(r) = self.rounds.as_mut() {
            let (now, text) = (r.number(), text.to_lowercase());
            r.hush
                .found
                .retain(|f| f.round == now || !one && !f.named(&text));
        }
    }

    /// Удачных шагов за дело не меньше, чем частей в просьбе.
    pub(super) fn did_all(&self, task: &str) -> bool {
        // «Посмотри тут про мост и запиши это в файл»: взгляд на то, из чего делают, это не дело.
        let look = usize::from(alfred_exec::makes_of_it(task));
        let rounds = self.rounds.as_ref();
        rounds.is_some_and(|r| r.hush.deeds + look >= alfred_intent::parts(task))
    }

    /// Есть ли найденное, о котором хозяин ещё не слышал.
    pub(super) fn has_found(&self) -> bool {
        let rounds = self.rounds.as_ref();
        rounds.is_some_and(|r| !r.hush.found.is_empty())
    }

    /// Слова об удавшемся шаге в окне. `awaits`: итог ещё проверит взгляд, он и скажет, если
    /// разобрать нечего.
    fn say_step(&mut self, words: &str, awaits: bool) {
        let words = if awaits {
            words.replace(", проверить не могу.", ".")
        } else {
            words.to_owned()
        };
        let Some(h) = self.rounds.as_mut().map(|r| &mut r.hush) else {
            return self.voice(&words);
        };
        h.steps += 1;
        h.last = words.into();
        if h.steps > 1 {
            self.say_going();
        }
    }

    /// Дело идёт дальше, а хозяин о нём ещё ничего не слышал.
    pub(super) fn say_going(&mut self) {
        if let Some(h) = self.rounds.as_mut().map(|r| &mut r.hush)
            && (h.steps > 0 || !h.found.is_empty())
            && !std::mem::replace(&mut h.begun, true)
        {
            let words = if h.steps > 0 { GOING } else { SEEKING };
            self.voice(words);
        }
    }

    /// Хозяин услышал о деле что-то своё: слова мозга, неудачу или честное «не проверил».
    pub(super) fn heard_words(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            r.hush.begun = true;
            r.hush.steps = 0;
        }
    }

    /// Конец дела, а после молчавших шагов не сказано ничего.
    pub(super) fn say_ready(&mut self) {
        let Some(h) = self.rounds.as_mut().map(|r| &mut r.hush) else {
            return;
        };
        let (steps, last) = (std::mem::take(&mut h.steps), std::mem::take(&mut h.last));
        match steps {
            0 => {}
            1 => self.voice(&last),
            _ => self.voice(READY),
        }
    }
}
