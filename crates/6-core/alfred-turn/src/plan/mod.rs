//! План по строкам: каждая законченная строка ответа мозга исполняется сразу.

use alfred_desktop::Desktop;

use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, CheckCode, DenyReason, NotUnderstoodCause,
    Origin, PolicyDecision, Stage, TurnEvent, TurnId, WindowRef,
};
use alfred_exec::{CancelToken, Clock, Detail, ForeignText, IntentLog};
use alfred_plan::{LineSplitter, PlanLine, parse_line};

use crate::TurnEngine;
use crate::check::{Group, Looked, MAX_FIXES, fixable, in_front_window, risky, unproven};
use crate::marks::Marker;
use crate::provenance::from_owner;
use crate::reply;
use crate::smart::PageAsked;
use crate::unfinished::{wants_answer, wants_words};

/// Наибольшее число действий в одном плане; остальные действия игнорируются.
pub const MAX_PLAN_ACTIONS: usize = 8;

/// Потолок для задания хозяина в программе с листом или холстом: только действия внутри её окна.
pub(crate) const MAX_DESIGN_ACTIONS: usize = 60;

/// Итог плана.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanReply {
    /// Что сказать хозяину: строки `say` и итоги действий через пробел.
    pub text: String,
    /// События хода для журнала.
    pub events: Vec<TurnEvent>,
    /// Действие, которому нужно «да» хозяина (как `TurnReply::pending_consent`).
    pub pending_consent: Option<ActionRequest>,
    /// Сколько шагов дела не сделано: сверх [`MAX_PLAN_ACTIONS`], пропало без замены, не видно на
    /// последнем взгляде. Не ноль: способом такое дело не запоминается.
    pub ignored: u32,
    /// Короткое изложение страницы, прочитанной планом (`read`), чтобы озвучить его хозяину.
    ///
    /// Чужой текст: только для голоса и экрана. В `text`, в `on_say`, в историю, журнал и запрос
    /// к мозгу он не попадает; после чтения страницы остаток плана идёт с `foreign_seen`, и защита
    /// отказывает любому действию, на которое мог повлиять текст страницы.
    pub page: Option<ForeignText>,
    /// Строки действий, которые прошли защиту и были исполнены, с подставленными именами вместо
    /// `#N`. Из них учатся навыки; текст хозяина здесь есть, поэтому в журнал строки не идут.
    pub lines: Vec<Box<str>>,
    /// Номера строк [`Self::lines`], сделанных не до конца: документ собран, но часть не вышла.
    pub partly: Vec<usize>,
    /// Дело не закончено: мозгу нужен свежий экран и ещё один круг ([`Rounds`]).
    pub more: bool,
    /// Мозг в этом деле читал чужой текст: способом и опытом такое дело не становится.
    pub foreign: bool,
    /// Защита вернула мозгу хотя бы один шаг: хозяин может ответить на это «сделай всё равно».
    pub refused: bool,
}

impl PlanReply {
    /// Прочитанное ([`Self::page`]) для хозяина: сказать или показать после [`Self::text`], и
    /// больше никуда не передавать.
    #[must_use]
    pub fn aloud(&self) -> Option<String> {
        crate::input::aloud(self.page.as_ref(), self.pending_consent.is_some())
    }

    /// Приписать следующий круг того же дела: событиями, словами и строками подряд.
    pub fn join(&mut self, next: Self) {
        if !self.text.is_empty() && !next.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(&next.text);
        self.events.extend(next.events);
        let before = self.lines.len();
        self.partly.extend(next.partly.iter().map(|n| before + n));
        self.lines.extend(next.lines);
        self.ignored += next.ignored;
        self.pending_consent = next.pending_consent;
        self.page = next.page;
        self.more = next.more;
        self.foreign |= next.foreign;
        self.refused |= next.refused;
    }
}

/// Продолжать ли чтение плана.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Go,
    Stop,
}

/// Есть ли куда печатать.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InputPlace {
    /// Там, где ввод сейчас.
    Current,
    /// Шаг, который к месту ввода вёл, не вышел.
    Lost,
    /// Программа не открылась: впереди чужое ей окно, и в нём нельзя вообще ничего.
    NoWindow,
}

impl InputPlace {
    /// Начало круга: после личного окна впереди сперва нужно открыть свою программу.
    fn at_start(rounds: Option<&Rounds>) -> Self {
        if rounds.is_some_and(Rounds::blind) {
            Self::NoWindow
        } else {
            Self::Current
        }
    }
}

/// Накопитель результата одного плана.
#[allow(clippy::struct_excessive_bools)]
struct Run<'a> {
    turn: TurnId,
    m: Marker,
    text: String,
    events: Vec<TurnEvent>,
    pending: Option<ActionRequest>,
    ignored: u32,
    actions: usize,
    /// Сколько из них потолка не занимают: только читали или раскладывали файлы.
    light: usize,
    /// Источник действий плана; после чтения страницы модель видела чужой текст.
    origin: Origin,
    /// Источник до первого текста, который мозг попросил в этом ответе: документа или страницы.
    before_text: Option<Origin>,
    /// Текст страницы придёт мозгу следующим экраном: до него она должна остаться впереди.
    page_ahead: bool,
    /// Ответ мозга кончила его же просьба посмотреть.
    by_look: bool,
    /// Изложение прочитанной страницы.
    page: Option<ForeignText>,
    /// Сколько ответов нашёл поиск, если из чужого в этом плане прочитано только это.
    answers: u8,
    /// Сколько раз поиск спрашивали, с ответом или без.
    asked: u8,
    /// Исполненные строки действий.
    lines: Vec<Box<str>>,
    /// Какие из них сделаны не до конца.
    partly: Vec<usize>,
    /// Обратимые недоказанные шаги, ещё не показанные проверяющему.
    group: Group,
    /// Куда лягут следующие текст и клавиши.
    input: InputPlace,
    /// Проверяющему уже сказано готовиться.
    check_begun: bool,
    /// Дело по кругам «шаг, посмотрел, следующий шаг»; `None` — план исполняется один раз.
    rounds: Option<&'a mut Rounds>,
    /// Нужен ещё один круг.
    more: bool,
    /// Строки мозга, которые не разобрались; слова вокруг плана только если команд нет.
    unread: Vec<Box<str>>,
    /// Строки конспекта страницы: они идут в файл, а не вслух.
    note: Vec<Box<str>>,
    /// Имя файла для них, если его назвал хозяин.
    note_name: Option<Box<str>>,
    /// Мозг сам закончил план строкой `done`.
    finished: bool,
    /// Где и чем план остановлен раньше конца.
    stopped: Option<ended::Stopped>,
    /// Слова мозга, которые ждут конца дела и взгляда на него: за мозгом пропавший шаг ([`debts`]).
    held: debts::Held,
    /// Строки черновика ответа ([`draft`]).
    draft: Vec<String>,
    /// Была ли прошлая строка плана словами хозяину.
    telling: spoken::Telling,
    /// Куда сразу отдавать каждую фразу ответа (речь потоком).
    on_say: &'a mut dyn FnMut(&str),
}

impl Run<'_> {
    /// Итог круга. `foreign_seen`: чужой текст был перед мозгом ещё до него.
    fn into_reply(self, foreign_seen: bool) -> PlanReply {
        let mut foreign = foreign_seen || self.page.is_some();
        let refused = self.rounds.as_ref().is_some_and(|r| r.answers.refuses());
        let page = match self.rounds {
            Some(r) => {
                foreign |= r.answers.foreign() || r.hush.names();
                r.answers.aloud(self.page, self.more)
            }
            None => self.page,
        };
        PlanReply {
            text: self.text,
            events: self.events,
            pending_consent: self.pending,
            ignored: self.ignored,
            page,
            lines: self.lines,
            partly: self.partly,
            more: self.more,
            foreign,
            refused,
        }
    }

    /// Сказать хозяину.
    fn say(&mut self, part: &str) {
        if !part.is_empty() {
            self.heard_words();
        }
        self.voice(part);
    }

    /// Дописать фразу к ответу через пробел и тут же отдать её слушателю.
    fn voice(&mut self, part: &str) {
        // Четыре строки стиха это «Напечатал.», а не «Напечатал. Нажал. Напечатал. Нажал.».
        const TYPED: [&str; 4] = ["Напечатал.", "Нажал.", "Нажал клавиши.", "Поставил курсор."];
        // Пять замен звучат один раз. А «Заменил. Убрал.» это два дела, и слышны оба.
        const EDITED: [&str; 3] = ["Заменил.", "Дописал.", "Убрал."];
        if part.is_empty() {
            return;
        }
        let mut said = self.text.as_str();
        while let Some(last) = TYPED.iter().chain(&EDITED).find(|b| said.ends_with(**b)) {
            if *last == part || TYPED.contains(last) && TYPED.contains(&part) {
                return;
            }
            said = said[..said.len() - last.len()].trim_end();
        }
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(part);
        if let Some(r) = self.rounds.as_mut() {
            r.hush.speaks(part);
        }
        (self.on_say)(part);
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Выполнить план по кускам ответа мозга.
    ///
    /// Строка исполняется сразу, как дописана, до чтения следующего куска.
    /// Источник действий — модель; решение защиты то же, что в `handle`.
    /// `Done`, отмена, отказ защиты или вопрос о согласии останавливают чтение.
    pub fn run_plan<I, S>(
        &mut self,
        chunks: I,
        foreign_seen: bool,
        cancel: &CancelToken,
    ) -> PlanReply
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.run_plan_with(chunks, foreign_seen, cancel, &mut |_| {})
    }

    /// То же, что [`Self::run_plan`], но каждая фраза `say` и текст итога действия
    /// отдаётся в `on_say` сразу, как получена: речь начинается, не дожидаясь конца плана.
    /// Итоговый `PlanReply::text` остаётся прежним.
    pub fn run_plan_with<I, S>(
        &mut self,
        chunks: I,
        foreign_seen: bool,
        cancel: &CancelToken,
        on_say: &mut dyn FnMut(&str),
    ) -> PlanReply
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.run_plan_rounds(chunks, foreign_seen, cancel, on_say, None)
    }

    /// Один круг дела: как [`Self::run_plan_with`], но `look` и ненайденный элемент не кончают
    /// дело, а просят следующий круг ([`PlanReply::more`]) со свежим экраном.
    pub fn run_round<I, S>(
        &mut self,
        chunks: I,
        rounds: &mut Rounds,
        cancel: &CancelToken,
        on_say: &mut dyn FnMut(&str),
    ) -> PlanReply
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        if self.smart.answer_begins() {
            self.exec.letters_were_seen();
        }
        let now = self.exec.clock().now();
        // Имя нажатой кнопки и слова взгляда мозг прочитал перед экраном: адрес или файл оттуда такой
        // же чужой, как и с экрана.
        let heard = rounds.heard();
        rounds.begin(self.smart.seen(), self.smart.shot(), now);
        if !heard.is_empty() {
            self.smart.showed(&heard, None);
            rounds.read_up_to(self.smart.seen().len());
        }
        if rounds.is_slow() {
            on_say(reply::STILL_DOING);
        }
        // Страницу, о которой спросили, прочитать нельзя: причину знает и говорит код. Мозгу остаются
        // другие части просьбы: «когда забрать книжки? и рисовалку запусти» (25.12).
        if let Some(PageAsked::Refused(why)) = self.smart.page() {
            self.smart.forget_screen();
            // Посмотреть ещё раз незачем: «не вижу адреса» здесь говорит не мозг.
            rounds.answers.looked();
            rounds.page_shut();
            let line = format!("say {}\n", reply::page_refused(why));
            if self.asks_one() {
                let lines = [line + "done\n"];
                return self.run_plan_rounds(lines, false, cancel, on_say, Some(rounds));
            }
            let rest = chunks.into_iter().map(|chunk| chunk.as_ref().to_owned());
            let lines = std::iter::once(line).chain(rest);
            return self.run_plan_rounds(lines, false, cancel, on_say, Some(rounds));
        }
        // Мозг видел чужой текст: весь остаток дела его слова могут быть отголоском.
        let foreign = rounds.read_text()
            || self.smart.answers_now()
            || self.smart.read_before
            || rounds.after_foreign();
        if foreign {
            self.judge_ahead();
        }
        rounds.debts.for_one(self.asks_one());
        let reply = self.run_plan_rounds(chunks, foreign, cancel, on_say, Some(&mut *rounds));
        if reply.more {
            self.judge_ahead();
        }
        if let Some(place) = rounds.place() {
            self.worked_in = Some(place.clone());
        }
        reply
    }

    fn run_plan_rounds<I, S>(
        &mut self,
        chunks: I,
        foreign_seen: bool,
        cancel: &CancelToken,
        on_say: &mut dyn FnMut(&str),
        rounds: Option<&mut Rounds>,
    ) -> PlanReply
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        // Пока ход идёт, руки слушают события окон и держат снимки; вне хода подписок нет.
        match &rounds {
            Some(r) => {
                self.exec.begin_round(r.is_first());
                if r.is_last() {
                    self.exec.last_round();
                }
            }
            None => self.exec.turn_events(true),
        }
        let reply = self.run_plan_turn(chunks, foreign_seen, cancel, on_say, rounds);
        // Экраны всех кругов дела нужны до конца: с ними сверяются слова следующих шагов.
        if !reply.more {
            self.smart.forget_screen();
        }
        self.exec.end_round(reply.more);
        reply
    }

    fn run_plan_turn<I, S>(
        &mut self,
        chunks: I,
        foreign_seen: bool,
        cancel: &CancelToken,
        on_say: &mut dyn FnMut(&str),
        rounds: Option<&mut Rounds>,
    ) -> PlanReply
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.sync_apps();
        self.early.forget_partial();
        let turn = self.ids.turn();
        let m = Marker::new(turn, self.exec.clock().now(), self.cfg.marks);
        let mut run = Run {
            turn,
            m,
            text: String::new(),
            events: Vec::with_capacity(8 + m.extra(9)),
            pending: None,
            ignored: 0,
            actions: 0,
            light: 0,
            before_text: None,
            page_ahead: false,
            by_look: false,
            origin: Origin::Model { foreign_seen },
            page: None,
            answers: 0,
            asked: 0,
            lines: Vec::new(),
            partly: Vec::new(),
            group: Group::default(),
            input: InputPlace::at_start(rounds.as_deref()),
            check_begun: false,
            rounds,
            more: false,
            unread: Vec::new(),
            note: Vec::new(),
            note_name: None,
            finished: false,
            stopped: None,
            held: debts::Held::default(),
            draft: Vec::new(),
            telling: spoken::Telling::default(),
            on_say,
        };
        if let Some(r) = run.rounds.as_mut() {
            r.answers.named(self.smart.by_code.take_files());
        }
        // Длина фразы до разбора неизвестна: поток ещё идёт.
        run.events.push(TurnEvent::Started { turn, chars: 0 });
        m.mark(self.exec.clock().now(), Stage::Heard, &mut run.events);
        // Замеры, сделанные до хода (сборка контекста экрана, поиск навыка).
        for (stage, at_us) in self.smart.take_marks() {
            if self.cfg.marks {
                run.events.push(TurnEvent::Mark { turn, stage, at_us });
            }
        }
        let this: &Self = self;
        std::thread::scope(|scope| {
            let mut fleet: Vec<Flight<'_>> = Vec::new();
            let mut splitter = LineSplitter::new();
            let mut lines: Vec<Box<str>> = Vec::new();
            let mut flow = Flow::Go;
            let mut first_chunk = true;
            let mut chunks = chunks.into_iter();
            for chunk in chunks.by_ref() {
                if first_chunk {
                    // Первый кусок ответа мозга: от начала чтения плана до первого токена.
                    first_chunk = false;
                    m.mark(
                        this.exec.clock().now(),
                        Stage::BrainFirstToken,
                        &mut run.events,
                    );
                }
                splitter.push(chunk.as_ref(), &mut lines);
                flow = this.drain_lines(scope, &mut fleet, &mut lines, cancel, &mut run);
                if flow == Flow::Stop {
                    break;
                }
            }
            if flow == Flow::Go {
                splitter.finish(&mut lines);
                // Последняя строка без перевода строки тоже могла кончиться отказом.
                flow = this.drain_lines(scope, &mut fleet, &mut lines, cancel, &mut run);
            }
            // Начатые действия всегда доводятся до итога: бросить их на полпути нельзя.
            this.settle(&mut fleet, &mut run);
            let ended = flow == Flow::Go || run.finished;
            run.left_over(ended, (lines, splitter), chunks, this.catalog());
            this.wrap_up(&mut run, ended, cancel);
            if flow == Flow::Go {
                // Мозг закончил сам, без `done`: последняя строка - конец потока.
                m.mark(this.exec.clock().now(), Stage::EndLine, &mut run.events);
            }
        });
        self.own_ends(&run);
        self.keep_walked(cancel, &mut run);
        if let Some(r) = run.rounds.as_mut() {
            r.close();
        }
        self.renew_check(run.more);
        self.look_ahead(&mut run);
        // Снимки мозга по картинке тоже живут только этот план.
        self.exec.end_looks();
        if let Some(req) = run.pending.clone() {
            self.remember_question(req);
        }
        if !run.more && run.rounds.is_some() {
            run.events.push(self.who_ended(&run, cancel));
        }
        m.mark(self.exec.clock().now(), Stage::Finished, &mut run.events);
        run.events.push(TurnEvent::Finished { turn });
        // Номера элементов живут один план: следующий ход получит свежий снимок.
        self.exec.clear_screen();
        run.into_reply(foreign_seen)
    }

    /// Конец ответа мозга: взгляд на сделанное, пропавшие шаги и честный итог. `ended`: план дошёл
    /// до конца, его ничто не оборвало.
    fn wrap_up(&self, run: &mut Run<'_>, ended: bool, cancel: &CancelToken) {
        // Черновик ответа: шагов у мозга не было, проверять и доделывать нечего.
        if self.drafting() {
            self.put_draft(cancel, run);
            return;
        }
        if ended && !run.more {
            run.take_words_back();
        }
        // Названное мозгом доказательство код сверяет сам, остальное видит один взгляд в конце плана.
        self.prove(cancel, run, ended);
        self.check_last_group(cancel, run, ended);
        let open = run.pending.is_none() && !cancel.is_cancelled();
        // Дело не кончается молча и на середине: мозг ещё раз сверяет страницу или ответ руки с
        // просьбой.
        if ended && open && !run.more {
            run.more = self.owes_figures(run)
                || self.owes_reading(run)
                || self.owes_parts(run)
                || self.owes_answer(run)
                || self.owes_look(run)
                || self.owes_save(run)
                || self.owes_words(run);
        }
        if open {
            self.give_back(run, ended);
        }
        self.save_note(cancel, run);
        self.never_silent(cancel, run);
        // В окнах дело не было: снимок ничего не скажет о пропавшей строке, а мозг скажет.
        if ended && open && !run.touched_window() {
            self.asks_if_done(run);
        }
        // Дело в несколько кругов: итог сверяется с просьбой одним взглядом на всё сделанное.
        self.final_check(cancel, run, ended);
        // Взгляд не помог: прежде чем сказать о сомнении хозяину, спросить мозг.
        if ended && open {
            self.asks_if_done(run);
        }
        if !ended || run.more || cancel.is_cancelled() {
            run.unsay();
        }
        // Что так и осталось непроверенным или пропало, в конце дела говорится вслух.
        run.close_verdict(open);
        if open && !run.more {
            self.tell_found(run);
        }
        run.tell_held();
        if open && run.more {
            run.say_going();
        } else if open {
            run.tell_unread();
            run.say_ready();
        }
    }

    /// Хозяин спросил о странице: молчать в ответ нельзя, даже если мозг сказать забыл.
    fn never_silent(&self, cancel: &CancelToken, run: &mut Run<'_>) {
        let silent = run.text.is_empty()
            && run.held.is_empty()
            && !run.has_found()
            && !run.more
            && !run.wants_show()
            && !run.is_own()
            && !cancel.is_cancelled();
        // «Покажи расписание автобуса»: вкладка открыта, отвечать словами не просили (проба 25.12).
        // «Посмотри, что мне сдавать, запиши в файл и напомни»: на страницу смотрели ради дел, и они
        // сделаны все (большие дела 25.12).
        let task = self.for_the_brain();
        let shown = run.rounds.as_ref().is_some_and(|r| r.answers.any_done())
            && (!wants_words(task) || !wants_answer(task) && run.did_all(task));
        if silent
            && !shown
            && let Some(asked) = self.smart.page()
        {
            run.say(reply::page_unanswered(asked));
        }
    }
}

mod answer;
mod check;
mod claims;
mod debts;
mod doubt;
mod draft;
mod ended;
mod fact;
mod figures;
mod flight;
mod guards;
mod hush;
mod meant;
mod need;
mod note;
mod own;
mod pace;
mod question;
mod rounds;
mod show;
mod spoken;
mod step;
mod steps;
mod talk;
mod trail;
mod verdict;
mod walk;

use flight::{Flight, run_one};

pub(crate) use answer::asks;
pub use debts::LOST;
pub(crate) use flight::stands_alone;
pub use pace::MAX_ROUNDS;
pub use rounds::Rounds;
pub use show::{ShowReply, ShowTask};
pub(crate) use spoken::{admits, sentences};
pub use talk::{TalkEnd, TalkReply};
pub(crate) use walk::PAPER_BELOW;
