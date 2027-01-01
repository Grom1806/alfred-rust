//! Память хозяина в запросе мозгу: топ воспоминаний на каждый ход, с учётом доверия к модели.
//!
//! Воспоминания идут в реплику `user`, а не в системный промпт: системный промпт один на всю
//! сессию, иначе тёплый процесс Claude перезапускался бы каждый ход.
//!
//! Приватность: если среди воспоминаний есть личные (их не видит бесплатное облако,
//! `ModelTrust::UntrustedCloud`) и бесплатное облако в строю, запрос помечается как личный, и
//! маршрутизатор пропускает бесплатное облако на этот ход. Подписка, платный ключ и локальная
//! модель видят всё.

use alfred_brains::{
    BrainRequest, HEARD_NOTE, HandGroup, PromptBuilder, SCREEN_NOTE, ScreenText, Tier, Trust,
};
use alfred_domain::{ActionKind, ActionOutcome, FailReason, TurnEvent};
use alfred_memory::{ModelTrust, Recalled, RecalledKind};
use alfred_run::PromptSource;
use alfred_turn::PlanReply;

use crate::hands::memory::{SharedMemory, lock};

/// Сколько символов воспоминаний кладём в запрос.
pub(super) const RECALL_CHARS: usize = 300;
/// Листок «о хозяине» на весь разговор с мозгом: вместе с заголовком около 150 токенов.
pub(super) const ABOUT_CHARS: usize = 380;
/// Говорится один раз, когда записан первый факт о здоровье.
const HEALTH_NEWS: &str = "Буду учитывать это в каждом разговоре, для этого оно уходит модели; \
выключить можно словами «не помни обо мне в каждом разговоре».";
/// То же для прошлого разговора, когда хозяин о нём вспоминает.
const TALK_CHARS: usize = 500;
/// Связь после перезапуска: последние просьбы не старше трёх часов, один раз.
const LINK_SECS: u64 = 3 * 60 * 60;
const LINK_TURNS: usize = 3;
const LINK_CHARS: usize = 240;
/// Дела, сделанные кодом с прошлого хода мозга: сколько помнить и сколько знаков от каждого.
const DONE_KEPT: usize = 3;
const DONE_CHARS: usize = 80;
/// Факты, близкие к просьбе.
pub(super) const KNOWN: &str = "Известно о хозяине (память Альфреда):";
/// Прошлое мозг знает, а не исполняет ещё раз.
const PAST: &str = "Прошлые просьбы хозяина (сами по себе не повторяются):";

/// Предел ответа рассказчика в токенах: слова и вся картина к ним. Обычного предела мало, и
/// длинный рассказ обрывался бы на полуслове.
const STORY_TOKENS: u32 = 4000;

/// Одна фраза про язык: формат плана английский, ответы хозяину русские.
const LANGUAGE: &str = "Альфред отвечает хозяину по-русски: текст после say пиши по-русски, а команды оставляй латиницей.";

/// Доверие памяти по виду провайдера.
pub(crate) fn model_trust(t: Trust) -> ModelTrust {
    match t {
        Trust::Local => ModelTrust::OnDevice,
        Trust::Subscription | Trust::PaidKey => ModelTrust::TrustedCloud,
        Trust::FreeCloud => ModelTrust::UntrustedCloud,
    }
}

/// Системный промпт: протокол плана со всеми руками и одна фраза про язык.
pub(crate) fn system_prompt() -> String {
    let all = [
        HandGroup::Apps,
        HandGroup::WindowsUi,
        HandGroup::Settings,
        HandGroup::Web,
        HandGroup::Files,
        HandGroup::Memory,
        HandGroup::Tasks,
    ];
    format!(
        "{}\n{LANGUAGE}\n{SCREEN_NOTE}\n{HEARD_NOTE}",
        PromptBuilder::new(&all).build()
    )
}

/// Размер запроса к мозгу по частям: системный промпт ставится один раз на тёплый процесс,
/// остальное идёт в каждую реплику и ограничено сверху.
pub(crate) fn sizes_line() -> String {
    let sys = system_prompt();
    format!(
        "запрос к мозгу: система {} Б (~{} ток., один раз на тёплый процесс); в каждой реплике до {} зн. экрана, до {} зн. памяти и сама фраза",
        sys.len(),
        alfred_brains::estimate_tokens(&sys),
        alfred_exec::SCREEN_CHARS,
        RECALL_CHARS
    )
}

/// Источник запросов с памятью.
pub(crate) struct MemoryPrompt {
    system: String,
    memory: Option<SharedMemory>,
    /// В строю есть бесплатное облако: личное надо отделять.
    free_cloud: bool,
    /// Контекст экрана для ближайшего запроса (берётся один раз).
    screen: Option<ScreenText>,
    /// Мозг ещё ничего не слышал: первая просьба после запуска или после «забудь».
    fresh: bool,
    /// Что с прошлого хода мозга сделали код и навыки.
    done: Vec<String>,
}

impl MemoryPrompt {
    pub(crate) fn new(memory: Option<SharedMemory>, free_cloud: bool) -> Self {
        let mut system = system_prompt();
        if let Some(names) = crate::mind::programs::note().filter(|_| !free_cloud) {
            system.push('\n');
            system.push_str(names);
        }
        Self {
            system,
            memory,
            free_cloud,
            screen: None,
            fresh: true,
            done: Vec::new(),
        }
    }

    /// Рядом есть рассказчик: мозг узнаёт, как отдать ему слово.
    pub(crate) fn with_teller(mut self) -> Self {
        self.system.push('\n');
        self.system.push_str(alfred_plan::SHOW_PROTOCOL);
        self
    }

    /// Рядом есть окна Альфреда: мозг узнаёт, из чего их собирать.
    pub(crate) fn with_windows(mut self) -> Self {
        self.system.push_str(alfred_plan::WINDOW_PROTOCOL);
        self
    }

    /// Рядом код, который исполнит умение самого Альфреда: мозг узнаёт, как его позвать.
    pub(crate) fn with_own(mut self) -> Self {
        self.system.push('\n');
        self.system.push_str(alfred_plan::OWN_PROTOCOL);
        self
    }

    /// Рядом есть и собеседник: мозг узнаёт, как начать беседу.
    pub(crate) fn with_talker(mut self) -> Self {
        self.system.push_str(alfred_plan::TALK_PROTOCOL);
        self
    }
}

/// Факт уже есть в листке «о хозяине».
pub(super) fn in_sheet(about: &[String], r: &Recalled) -> bool {
    about.iter().any(|a| r.text.starts_with(a.as_str()))
}

fn same_facts(a: &[Recalled], b: &[Recalled]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.kind == y.kind)
}

/// Дописать раздел: заголовок и строки списком. Пустой раздел не пишется.
pub(super) fn section<S: AsRef<str>>(
    out: &mut String,
    title: &str,
    lines: impl IntoIterator<Item = S>,
) {
    let mut lines = lines.into_iter().peekable();
    if lines.peek().is_none() {
        return;
    }
    out.push_str(title);
    out.push('\n');
    list(out, lines);
}

/// Строки списком.
pub(super) fn list<S: AsRef<str>>(out: &mut String, lines: impl IntoIterator<Item = S>) {
    for line in lines {
        out.push_str("- ");
        out.push_str(line.as_ref());
        out.push('\n');
    }
}

impl MemoryPrompt {
    /// Запрос с памятью, без экрана.
    fn with_memory(&self, text: &str) -> BrainRequest {
        let Some(shared) = &self.memory else {
            return BrainRequest::new(self.system.as_str(), text);
        };
        let mem = lock(shared);
        let mut known = mem.recall_for(text, RECALL_CHARS, model_trust(Trust::Local));
        let talk = mem.recall_talk(text, TALK_CHARS);
        // Личное закрывает ход бесплатному облаку, поэтому без просьбы вспомнить прошлое не идёт.
        let restored = if self.fresh && talk.is_none() && !self.free_cloud {
            mem.last_talk(LINK_SECS, LINK_TURNS, LINK_CHARS)
        } else {
            Vec::new()
        };
        // Та же самая просьба ничего к себе не добавляет, а показанное рядом не повторяется.
        let shown = self.free_cloud || talk.is_some() || !restored.is_empty();
        known.retain(|r| {
            !matches!(r.kind, RecalledKind::Turn(_)) || !shown && !r.text.ends_with(text)
        });
        let personal = self.free_cloud
            && (talk.as_ref().is_some_and(|t| !t.is_empty())
                || !known.is_empty()
                    && !same_facts(
                        &known,
                        &mem.recall_for(text, RECALL_CHARS, model_trust(Trust::FreeCloud)),
                    ));
        // Что мозг знает из листка, рядом с просьбой не повторяется. Бесплатному облаку листок не
        // идёт, и там факты к месту остаются.
        let about = mem.about_owner(ABOUT_CHARS);
        if !self.free_cloud {
            known.retain(|r| !in_sheet(&about, r));
        }
        drop(mem);
        let request = |user: &str| {
            let mut req = BrainRequest::new(self.system.as_str(), user);
            list(&mut req.about, &about);
            req
        };

        let mut user = String::new();
        section(&mut user, KNOWN, known.iter().map(|r| &r.text));
        match &talk {
            Some(found) if found.is_empty() => {
                user.push_str("О прошлом разговоре на эту тему в памяти ничего нет.\n");
            }
            Some(found) => section(&mut user, PAST, found),
            None => section(&mut user, PAST, &restored),
        }
        if !self.free_cloud {
            section(&mut user, "Только что сделано без тебя:", &self.done);
        }
        if user.is_empty() {
            return request(text);
        }
        user.push_str("\nФраза хозяина: ");
        user.push_str(text);
        let mut req = request(&user);
        req.contains_personal = personal;
        req
    }

    /// Записать просьбу в память разговора; `None`: хранить её нельзя, обмен просто кончился.
    fn store(&self, phrase: &str, events: Option<&[TurnEvent]>) {
        let Some(shared) = &self.memory else { return };
        let mut mem = lock(shared);
        let Some(events) = events else {
            mem.end_exchange();
            return;
        };
        if mem.add_turn(phrase, &ended(events), &[]).is_err() {
            eprintln!("память не записалась");
        }
    }
}

impl PromptSource for MemoryPrompt {
    fn request(&mut self, text: &str) -> BrainRequest {
        let mut req = self.with_memory(text);
        req.tier = Tier::for_phrase(text);
        match self.screen.take() {
            Some(s) => req.with_screen(s),
            None => req,
        }
    }

    fn set_screen(&mut self, screen: Option<ScreenText>) {
        self.screen = screen;
    }

    /// Пишутся только слова самого хозяина. Ответ мозга не хранится: в нём мог быть пересказ
    /// экрана или страницы. Продиктованное другим людям и просьбы к самой памяти не пишутся.
    fn note(&mut self, phrase: &str, plan: Option<&PlanReply>) {
        // Мозг это уже слышал.
        self.fresh = false;
        self.done.clear();
        let dictated = plan.is_some_and(|p| intents(&p.events).any(dictates));
        if let Some(shared) = &self.memory
            && !dictated
            && lock(shared).learn(phrase).is_err()
        {
            eprintln!("память не записалась");
        }
        let kept = plan.filter(|p| worth_a_turn(phrase, p));
        self.store(phrase, kept.map(|p| p.events.as_slice()));
    }

    fn done_without(&mut self, phrase: &str, events: &[TurnEvent]) {
        let private = |k: &ActionKind| dictates(k) || of_memory(k);
        let worth = !alfred_turn::is_consent_answer(phrase)
            && !alfred_memory::is_sensitive(phrase)
            && !intents(events).any(private)
            && intents(events).any(|k| !passing(k));
        if !worth {
            self.store(phrase, None);
            return;
        }
        // Данные из команды программе остаются только в живом разговоре.
        let on_disk = !intents(events).any(|k| matches!(k, ActionKind::AppCommand { .. }));
        self.store(phrase, on_disk.then_some(events));
        let mut line: String = phrase.chars().take(DONE_CHARS).collect();
        if failed(events) {
            line.push_str(" (не вышло)");
        }
        if self.done.len() >= DONE_KEPT {
            self.done.remove(0);
        }
        self.done.push(line);
    }

    /// Мозг эту фразу слышал, а память о ней не узнаёт: «забудь это» не достанет и до прошлого дела.
    fn talked(&mut self) {
        self.fresh = false;
        self.done.clear();
        self.store("", None);
    }

    fn take_notice(&mut self) -> Option<&'static str> {
        let shared = self.memory.as_ref()?;
        lock(shared).take_health_news().then_some(HEALTH_NEWS)
    }

    fn forget_talk(&mut self) {
        self.done.clear();
        // Мозг начинает заново: что осталось в памяти, он получит со следующей просьбой.
        self.fresh = true;
    }
}

/// Источник запросов рассказчика: о хозяине он знает то же, но вместо рук у него слова и картина.
pub(crate) struct TellerPrompt(MemoryPrompt);

impl TellerPrompt {
    pub(crate) fn new(memory: Option<SharedMemory>, free_cloud: bool) -> Self {
        let mut prompt = MemoryPrompt::new(memory, free_cloud);
        prompt.system = alfred_plan::show_system();
        // Рассказчику сказанное до него отдаёт голосовой цикл.
        prompt.fresh = false;
        Self(prompt)
    }
}

impl PromptSource for TellerPrompt {
    fn request(&mut self, text: &str) -> BrainRequest {
        let mut req = self.0.request(text);
        // Картину лепит только главная модель: у быстрой вещи разваливаются.
        req.tier = Tier::Main;
        req.max_tokens = Some(STORY_TOKENS);
        req
    }

    fn set_screen(&mut self, screen: Option<ScreenText>) {
        self.0.set_screen(screen);
    }
}

fn intents(events: &[TurnEvent]) -> impl Iterator<Item = &ActionKind> {
    events.iter().filter_map(|e| match e {
        TurnEvent::Intent { kind, .. } => Some(kind),
        _ => None,
    })
}

/// Шаг вписал слова: они могли быть не о хозяине, а для другого человека.
const fn dictates(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::WriteFile { .. }
    )
}

/// Просьба к самой памяти.
const fn of_memory(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::Remember { .. } | ActionKind::Recall { .. } | ActionKind::Forget { .. }
    )
}

/// Мелочь, к которой не возвращаются словами «сделай то же».
const fn passing(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::SetSetting(_)
            | ActionKind::OwnPlayer { .. }
            | ActionKind::OwnWindow { .. }
            | ActionKind::System { .. }
            | ActionKind::UndoLast
            | ActionKind::Wait { .. }
            | ActionKind::Timers { .. }
            | ActionKind::Timer { .. }
            | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::FrontWindow { .. }
            | ActionKind::Scroll { .. }
            | ActionKind::WebScroll { .. }
            | ActionKind::WebBack
            | ActionKind::Key { .. }
    )
}

/// Чем кончилось дело: последний шаг не удался.
fn failed(events: &[TurnEvent]) -> bool {
    last_outcome(events).is_some_and(|o| {
        !matches!(
            o,
            ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. }
        )
    })
}

fn last_outcome(events: &[TurnEvent]) -> Option<&ActionOutcome> {
    events.iter().rev().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    })
}

/// Чем кончилась просьба, для памяти и окна «Журнал»: пусто, если сделана. Слов рук здесь нет: в них
/// бывают имена чужих файлов и окон.
fn ended(events: &[TurnEvent]) -> String {
    if !failed(events) {
        return String::new();
    }
    let why = match last_outcome(events) {
        Some(ActionOutcome::Ambiguous { .. }) => "подошло несколько",
        Some(ActionOutcome::Failed(why)) => match why {
            FailReason::NotInstalled => "такой программы нет",
            FailReason::NotFound => "не нашёл",
            FailReason::NotRunning => "программа не была открыта",
            FailReason::WrongTarget { .. } => "открылось другое",
            FailReason::Timeout => "не дождался",
            FailReason::StillStarting => "ещё открывалось",
            FailReason::WaitingForOwner => "программа спросила вас",
            FailReason::LaunchFailed { .. } => "не получилось",
        },
        _ => return "не вышло".to_owned(),
    };
    format!("не вышло: {why}")
}

/// Можно ли хранить просьбу в памяти разговора.
fn worth_a_turn(phrase: &str, plan: &PlanReply) -> bool {
    let private = |k: &ActionKind| {
        of_memory(k)
            || matches!(
                k,
                ActionKind::TypeText { .. }
                    | ActionKind::EditText { .. }
                    | ActionKind::SetValue { .. }
                    | ActionKind::AppCommand { .. }
            )
    };
    !alfred_memory::is_sensitive(phrase)
        && plan.pending_consent.is_none()
        && !intents(&plan.events).any(private)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_memory::{Memory, NewFact, Subject};

    fn memory(dir: &std::path::Path) -> SharedMemory {
        let mut m = Memory::open(dir).unwrap();
        m.remember("любимый цвет хозяина синий", Subject::Owner)
            .unwrap();
        std::sync::Arc::new(std::sync::Mutex::new(m))
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("alfred-mem-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn trust_mapping_hides_memory_only_from_free_cloud() {
        assert!(!model_trust(Trust::FreeCloud).allows(alfred_memory::MemoryScope::Local));
        for t in [Trust::Local, Trust::Subscription, Trust::PaidKey] {
            assert!(model_trust(t).allows(alfred_memory::MemoryScope::Local));
        }
    }

    #[test]
    fn without_memory_request_is_plain_and_system_is_stable() {
        let mut p = MemoryPrompt::new(None, true);
        let a = p.request("какой мой любимый цвет");
        let b = p.request("другая фраза");
        assert_eq!(a.user, "какой мой любимый цвет");
        assert!(!a.contains_personal);
        assert_eq!(a.system, b.system);
        assert!(a.system.contains("say <text>"));
    }

    #[test]
    fn screen_is_taken_once_and_system_prompt_explains_numbers() {
        let mut p = MemoryPrompt::new(None, false);
        p.set_screen(Some(ScreenText {
            full: "#1 кнопка «Да»".into(),
            image: None,
            redacted: "кнопок 1".into(),
        }));
        let first = p.request("нажми да");
        assert_eq!(
            first.screen.as_ref().map(|s| s.full.as_str()),
            Some("#1 кнопка «Да»")
        );
        // Экран одноразовый: следующий ход его не наследует. Системный промпт тот же.
        let second = p.request("ещё фраза");
        assert!(second.screen.is_none());
        assert_eq!(first.system, second.system);
        assert!(first.system.contains("press #12") && first.system.contains("<<<экран"));
    }

    #[test]
    fn recalled_personal_fact_goes_to_user_and_marks_request_when_free_cloud_present() {
        let dir = tmp("a");
        let mut p = MemoryPrompt::new(Some(memory(&dir)), true);
        let r = p.request("какой мой любимый цвет");
        assert!(r.user.contains("синий"), "{}", r.user);
        assert!(r.user.ends_with("какой мой любимый цвет"));
        assert!(!r.system.contains("синий"));
        assert!(r.contains_personal);

        let mut p = MemoryPrompt::new(Some(memory(&dir)), false);
        assert!(!p.request("какой мой любимый цвет").contains_personal);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn owner_words_are_remembered_and_forgotten_but_dictation_is_not() {
        let dir = tmp("note");
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Memory::open(&dir).unwrap()));
        let mut p = MemoryPrompt::new(Some(shared.clone()), false);
        let plan = |kind: Option<ActionKind>| PlanReply {
            text: "на экране письмо банка".into(),
            events: kind
                .map(|kind| TurnEvent::Intent {
                    action: alfred_domain::ActionId::new(1),
                    kind,
                    has_tail: false,
                })
                .into_iter()
                .collect(),
            pending_consent: None,
            ignored: 0,
            page: None,
            lines: Vec::new(),
            partly: Vec::new(),
            more: false,
            foreign: false,
            refused: false,
        };
        p.note("меня зовут Тимур", None);
        p.note("сделай слайд про музей", Some(&plan(None)));
        p.note("мой пароль от музея кит", Some(&plan(None)));
        let typed = ActionKind::TypeText {
            text: alfred_domain::Target::new("приду в музей"),
        };
        p.note("напиши Маше приду в музей", Some(&plan(Some(typed))));
        let added = ActionKind::EditText {
            edit: Box::new(alfred_domain::TextEdit::at_the_end("Лёше билет в музей")),
        };
        p.note(
            "допиши в конец Лёше билет в музей",
            Some(&plan(Some(added))),
        );

        assert!(p.request("рецепт пирога").about.contains("Тимур"));
        let user = p.request("продолжи про музей").user;
        assert!(user.contains("сделай слайд про музей"), "{user}");
        for secret in ["кит", "Маше", "Лёше", "банка"] {
            assert!(!user.contains(secret), "{user}");
        }
        let hands = crate::hands::memory::MemHands::new(shared);
        assert_eq!(
            alfred_exec::MemoryHands::forget(&hands, "музей")
                .unwrap()
                .count,
            1
        );
        assert_eq!(p.request("продолжи про музей").user, "продолжи про музей");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn did(kind: ActionKind) -> Vec<TurnEvent> {
        vec![TurnEvent::Intent {
            action: alfred_domain::ActionId::new(1),
            kind,
            has_tail: false,
        }]
    }

    fn site() -> ActionKind {
        ActionKind::OpenFile {
            query: alfred_domain::Target::new("смета"),
            folder: false,
        }
    }

    #[test]
    fn a_restart_keeps_the_thread_and_forget_this_clears_it_everywhere() {
        let dir = tmp("link");
        let open = || std::sync::Arc::new(std::sync::Mutex::new(Memory::open(&dir).unwrap()));
        let mut p = MemoryPrompt::new(Some(open()), false);
        p.done_without("открой смету ремонта", &did(site()));
        // Сделанное кодом мозг узнаёт с ближайшей просьбой, и только с ней.
        let asked = p.request("сделай то же с тем файлом").user;
        assert!(asked.contains("открой смету ремонта"), "{asked}");
        p.note("сделай то же с тем файлом", None);
        assert_eq!(p.request("громче").user, "громче");

        // Альфреда перезапустили.
        let shared = open();
        let mut p = MemoryPrompt::new(Some(shared.clone()), false);
        assert!(p.request("теперь закрой").user.contains("смету ремонта"));
        p.note("теперь закрой", None);
        assert_eq!(p.request("громче").user, "громче");

        p.done_without("открой смету кухни", &did(site()));
        let hands = crate::hands::memory::MemHands::new(shared);
        let gone = alfred_exec::MemoryHands::forget(&hands, "это").unwrap();
        assert_eq!(gone.count, 1);
        p.forget_talk();
        let user = p.request("что там").user;
        assert!(
            user.contains("ремонта") && !user.contains("кухни"),
            "{user}"
        );
        let disk = std::fs::read_to_string(dir.join("conversation.jsonl")).unwrap();
        assert!(!disk.contains("кухни"), "{disk}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_phrase_that_began_a_talk_stays_out_of_memory() {
        let dir = tmp("talked");
        let shared = memory(&dir);
        let mut p = MemoryPrompt::new(Some(shared.clone()), false);
        p.done_without("открой смету ремонта", &did(site()));
        let user = p.request("я люблю чай, давай поговорим").user;
        assert!(user.contains("смету"), "{user}");
        p.talked();
        // Сделанное кодом мозг с этой фразой уже получил, а «забудь это» прошлого дела не тронет.
        assert_eq!(p.request("громче").user, "громче");
        assert!(lock(&shared).forget_last().unwrap().is_empty());
        let all = std::fs::read_dir(&dir).unwrap();
        for file in all.map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap()) {
            assert!(!file.contains("чай"), "{file}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_brain_with_a_talker_beside_it_learns_how_to_begin_a_talk() {
        let system = |p: MemoryPrompt| p.system;
        let shows = || MemoryPrompt::new(None, false).with_teller();
        let alone = system(shows());
        assert!(!alone.contains("talk on"));
        assert_eq!(
            system(shows().with_talker()),
            alone + alfred_plan::TALK_PROTOCOL
        );
    }

    #[test]
    fn cloud_allowed_fact_does_not_block_free_cloud() {
        let dir = tmp("b");
        let mut m = Memory::open(&dir).unwrap();
        let mut nf = NewFact::owner_said(Subject::Owner, "город хозяина Казань");
        nf.scope = Some(alfred_memory::MemoryScope::CloudAllowed);
        m.propose(nf).unwrap();
        let mut p = MemoryPrompt::new(Some(std::sync::Arc::new(std::sync::Mutex::new(m))), true);
        let r = p.request("в каком городе я живу, город");
        assert!(r.user.contains("Казань"), "{}", r.user);
        assert!(!r.contains_personal);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cached_prefix_is_byte_identical_and_variable_parts_trail_it() {
        assert_eq!(system_prompt(), system_prompt());
        let mut p = MemoryPrompt::new(None, false);
        let shot = |t: &str| ScreenText {
            full: format!("#1 {t}"),
            redacted: "кнопок 1".into(),
            image: None,
        };
        p.set_screen(Some(shot("первый")));
        let a = p.request("открой блокнот");
        p.set_screen(Some(shot("второй")));
        let b = p.request("сверни хром");
        assert_eq!(a.system.as_bytes(), b.system.as_bytes());
        // Экран и фраза (то, что меняется) лежат в user, после неизменного системного промпта.
        let seen = a.for_trust(Trust::Subscription);
        assert!(seen.user.contains("#1 первый") && seen.user.ends_with("открой блокнот"));
        assert!(!a.system.contains("первый") && !a.system.contains("блокнот"));
    }

    #[test]
    fn requests_carry_the_tier_of_the_phrase() {
        let mut p = MemoryPrompt::new(None, false);
        assert_eq!(p.request("открой блокнот").tier, Tier::Fast);
        assert_eq!(
            p.request("открой блокнот и потом напиши привет").tier,
            Tier::Main
        );
    }
}
