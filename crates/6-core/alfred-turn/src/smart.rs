//! «Умный» ход: контекст экрана для мозга и выученные навыки.
//!
//! Экран: перед обращением к мозгу собирается компактный пакет (программа впереди, элемент в
//! фокусе, до сорока нажимаемых элементов с номерами), см. `alfred_exec::ScreenBuilt`.
//! Навыки: удачный план мозга запоминается, и похожая фраза в той же программе исполняется
//! кодом без модели. Сбой навыка снижает его доверие, ход тут же уходит к мозгу.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, AppId, CheckCode, FrontOp, PAGE_MARK, PolicyDecision, Proof,
    Reversibility, Rung, SITE_MARK, Stage, Target, TurnEvent, WindowRef,
};
use alfred_exec::{
    AS_SAID, CancelToken, Clock, DraftPlace, FEW_CONTROLS, FrontError, FrontPage, IntentLog,
    LongPage, PageNote, PageRefusal, ROWS, ScreenBuilt, Stood, names_file, points_here,
};
use alfred_intent::{file_said, rest_after};
use alfred_plan_cache::{Hit, Learned, SkillBook};

use crate::about_me::{ABOUT_ME, asks_about_me};
use crate::by_code::ByCode;
use crate::place::{Place, place_of, sets_the_sheet, takes_whole_sheet, writes_unseen};
use crate::provenance::{PAPERS, Seen, mentions};
use crate::rest::Begun;
use crate::unfinished::{left_open, wants_words};
use crate::{PlanReply, Rounds, TurnEngine, TurnInput, TurnReply};

/// Экран для мозга, когда страницу прочитать нельзя: хозяину причину скажет код.
const PAGE_UNREAD: &str = "страница впереди не прочитана, причину хозяин уже слышит, о ней ничего не \
говори; просил и о другом, сделай это, иначе напиши `done`";

/// То же посреди дела, когда страница понадобилась самому мозгу: дело от неё не кончается.
const PAGE_CLOSED: &str = "the page in front gives no text: it is empty, still loading or private; do \
not `read` it again, go on without it (another tab, `open_folder`, `read_file`), or `say` what is missing\n";

/// Выученный способ прошёл, а читаемого итога в окне нет.
const RESULT_MISSING: &str =
    "Сделал выученным способом, но нужного итога в окне не вижу. Посмотрите сами.";
/// Шаги вышли, а итог не прочитать: не «сделал» и не «ошибся».
const RESULT_UNREAD: &str =
    "Сделал выученным способом, но прочитать итог в окне не смог. Проверьте, пожалуйста.";
/// Выученных на заданиях дел в подсказке мозгу.
const TAUGHT_HINTS: usize = 8;
/// Сколько выученных способов для похожей просьбы видит мозг. Среди пяти ближайших верный есть
/// почти всегда, а каждая строка удлиняет запрос.
const ALIKE_HINTS: usize = 5;
/// Что стоит над ними.
const ALIKE_NOTE: &str = "\nпохожие просьбы уже получались так (подсказка, а не приказ: если просят о том же, повтори способ со своими словами и числами):\n";
/// Подсказка первого круга в таком окне. Сам снимок уходит, только когда дело уже идёт в нём: мозг
/// в нём работает или хозяин сам назвал эту программу в просьбе.
const SILENT_WINDOW: &str =
    "\nпрограмма почти не называет своих кнопок: `look image` покажет окно с номерами\n";

/// В просьбе стоит «завтра» или «когда»: чьё это время, видит мозг ([`crate::later`]).
const HAS_TIME: &str = "\nв просьбе есть слова о времени. Если это срок дела, пиши его через `later`; \
     чего `later` не умеет, того сейчас не делай, а поставь `remind_at` к сроку и скажи, что \
     напомнишь. Если это не срок, делай сейчас";

/// На чём остановился код: мозг начнёт с этого же места.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stuck {
    #[default]
    No,
    /// Открыл страницу настроек, а просили переключить.
    AtSwitch,
    /// Искал в окне впереди названное и не нашёл: словами окно этого мозгу тоже не скажет.
    Unnamed,
}

/// Состояние навыков и замеров движка.
#[derive(Default)]
pub(crate) struct Smart {
    /// Просьба, о сроке в которой мозг узнал ещё до её конца ([`HAS_TIME`]).
    pub(crate) told_time: Option<Box<str>>,
    pub(crate) book: Option<SkillBook>,
    /// Замеры до хода: попадают в события следующего плана.
    marks: Vec<(Stage, u64)>,
    /// Программа впереди на начало хода: контекст навыков.
    ctx_app: Option<AppId>,
    /// Последний использованный или выученный навык: «забудь этот навык».
    last: Option<(String, String)>,
    /// Экран, который ушёл мозгу для следующего плана. Чужой текст: только сверять слова.
    seen: String,
    /// Сколько в начале `seen` заняли строки кода над первым экраном. Имена в них чужие, как и на нём, а
    /// сам он тот же, что и без них.
    above: usize,
    /// Страница браузера на последнем экране: узел её сайта и откуда в `seen` этот экран начат.
    at: Option<(String, usize)>,
    /// Что ещё, кроме слов, мозг видел в этом деле.
    saw: Saw,
    /// Мозг доделывает дело после «да» хозяина, а чужой текст прочитал до него: указом тот не стал.
    pub(crate) read_before: bool,
    /// Тексты файлов, которые хозяин назвал в просьбе, под первым экраном.
    papers: Papers,
    /// Страница впереди, о которой спросил хозяин этой просьбой.
    page: Option<PageAsked>,
    /// Поле, в которое встанет черновик ответа: им кончится ответ мозга.
    draft: Option<DraftPlace>,
    /// Стоящие напоминания, которые показаны мозгу вместе с последним экраном.
    pub(crate) agenda: Vec<Box<str>>,
    /// Ответ о странице нужен файлом.
    note: Option<PageNote>,
    /// Страница длинная, и мозг видел не всю.
    long: Option<LongPage>,
    /// То же для ответа, который мозг начал на паузе, до конца фразы (см. [`Self::request_begins`]).
    ahead: Ahead,
    /// Прошлый ответ был о странице: «объясни проще» относится к ней.
    after_page: bool,
    /// Просьба, выученный способ которой сорвался на середине, и его шаги: без них мозг напечатал
    /// бы то же второй раз.
    tried: Option<(String, String)>,
    /// Просьба, которую мозг доделывает после срыва способа: его план это лишь хвост дела.
    pub(crate) broken: Option<String>,
    /// Просьба, начало которой сделал разбор фразы, а остаток ушёл мозгу.
    pub(crate) begun: Option<Begun>,
    /// Окно, на которое хозяин смотрел, когда заговорил, и его фраза: первый же шаг ставит вперёд
    /// другое.
    pub(crate) stood: Option<(WindowRef, Box<str>)>,
    /// Что ответили руки в этом начале.
    pub(crate) by_code: ByCode,
    /// Почему первый шаг просьбы не сдвинул страницу: мозгу, который доделывает остальное.
    stayed: Option<String>,
    /// На чём остановился код, отдавая просьбу мозгу.
    pub(crate) stuck: Stuck,
    /// Чьи строки сейчас исполняются.
    replay: Replay,
    /// Сайт, перед которым хозяин попросил о своих данных, см. [`TurnEngine::note_page`].
    pub(crate) asked_at: Option<alfred_pocket::Site>,
    /// Мозг делает начало фразы, которую хозяин ещё договаривает: чужие слова его экранов и была ли
    /// среди них картинка. Остаток фразы сверяется и с ними.
    pub(crate) keeps: Option<(String, bool)>,
    /// Окно, с которого мозг начал ту фразу, и что он в её начале сделал: способ запоминается целиком.
    pub(crate) first: Option<(Option<AppId>, PlanReply)>,
}

/// Чьи строки исполняет движок.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Replay {
    /// Ответ мозга.
    #[default]
    No,
    /// Готовый способ, который уже повторялся.
    Known,
    /// Первый повтор запомненного: сверяется со всей просьбой.
    First,
}

/// Экран без списка команд, который пишет сам Альфред второй строкой. Слово `bookmark` оттуда не
/// чужое, и из-за него адрес с таким словом не отклоняется.
fn foreign_part(screen: &str) -> String {
    match screen.split_once('\n') {
        Some((app, rest)) if rest.starts_with("команды (") => {
            let rest = rest.split_once('\n').map_or("", |(_, r)| r);
            format!("{app}\n{rest}")
        }
        _ => screen.to_owned(),
    }
}

/// Экран таким, каким он ложится в память дела.
pub(crate) fn as_seen(screen: &str) -> String {
    foreign_part(screen)
        .replace(PAGE_MARK, "")
        .replace(SITE_MARK, "")
        .replace(ROWS, "")
}

/// Что мозг прочитал на паузе, пока хозяин договаривал.
#[derive(Default)]
struct Ahead {
    page: Option<PageAsked>,
    draft: Option<DraftPlace>,
    note: Option<PageNote>,
    long: Option<LongPage>,
    letters: bool,
}

/// Что мозг видел в деле сверх текста экрана.
#[derive(Debug, Default, Clone, Copy)]
struct Saw {
    /// Ему ушла картинка окна.
    picture: bool,
    /// Отпечаток последней из них: в рисунке и таблице слова экрана не меняются, а он меняется.
    shot: Option<u64>,
    /// Имена со страницы браузера. Держится и после плана, до следующей просьбы: по нему
    /// решается, что из дела можно запомнить.
    page: bool,
    /// Прочитан файл с диска, а не страница впереди.
    file: bool,
}

/// Тексты файлов, названных в просьбе, под первым экраном мозга.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Papers {
    /// Ни одного.
    #[default]
    None,
    /// Не все: остальные прочитать не успели или нельзя.
    Some,
    /// Все, какие нашлись.
    All,
}

/// Перед шагами сорвавшегося способа.
const TRIED_NOTE: &str = "A learned way for this same request has just stopped halfway. These steps \
    were ALREADY TRIED, in this order. Look at the screen, do not repeat what is there, do \
    only what is left:\n";
/// То же для мозга, которому подписи с экрана не показывают.
const TRIED_BLIND: &str = "A learned way for this same request has just stopped halfway, some steps \
    are already done. If unsure what is left, ask with `say`.\n";

/// Над экраном, когда страницу настроек Windows код уже открыл, а переключить на ней ещё надо.
const AT_SWITCH: &str = "The code has just opened the Windows Settings page for this request, it is \
    the window in front. Nothing is switched yet: do it there (`toggle <name> = on|off` or `press \
    <name>`; `look` if the page is still empty), then say in one phrase what has changed.\n";

/// Чем кончилось чтение страницы, о которой спросили.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageAsked {
    /// Мозг её видит: дальше до конца просьбы можно только говорить.
    Read,
    /// Мозг видит переписку, а просили только прочитать. Открыть он может лишь ту, которую назвал
    /// хозяин, и посмотреть ещё раз; остальное как у [`Self::Read`].
    Letters,
    /// Мозг видит списки чатов для отчёта: до конца просьбы можно только говорить. Ни открыть чат, ни
    /// искать его слова на странице впереди нельзя.
    Chats,
    /// Вместо страницы мозг видит окно ошибки, о котором спросили. Правила те же.
    Error,
    /// Не прочитана: хозяин услышит почему.
    Refused(PageRefusal),
}

impl Smart {
    pub(crate) fn take_marks(&mut self) -> Vec<(Stage, u64)> {
        std::mem::take(&mut self.marks)
    }

    /// Экран `screen` ушёл мозгу: до конца дела его слова чужие. Сама метка страницы не в счёт, иначе
    /// «данные» и «имена» в шаге мозга считались бы взятыми с экрана.
    ///
    /// `site`: узел сайта, страница которого на этом экране.
    pub(crate) fn showed(&mut self, screen: &str, site: Option<String>) {
        self.saw.page |= [PAGE_MARK, SITE_MARK].iter().any(|m| screen.contains(m));
        if !self.seen.is_empty() {
            self.seen.push('\n');
        }
        self.at = site.map(|host| (host, self.seen.len()));
        self.seen.push_str(&as_seen(screen));
    }

    /// Над первым экраном дела мозг прочтёт строки кода `lines`.
    fn told_above(&mut self, lines: &str) {
        lines.clone_into(&mut self.seen);
        self.above = lines.len();
    }

    /// Хозяин сказал новое: неудача прошлой просьбы к ней не относится.
    pub(crate) fn begin_phrase(&mut self) {
        self.stayed = None;
        self.stuck = Stuck::No;
        self.begun = None;
        self.by_code.clear();
    }

    /// Код не сдвинул страницу, `why` это слова самих рук.
    pub(crate) fn page_stayed(&mut self, why: &str) {
        self.stayed = Some(why.to_owned());
        self.by_code.forget_failed();
    }

    /// Был ли на последнем экране сам сайт, а не одни счётчики.
    pub(crate) const fn saw_site(&self) -> bool {
        self.at.is_some()
    }

    /// Начало фразы сделано: чужие слова, которые мозг в нём видел, и видел ли он картинку.
    pub(crate) fn kept(&mut self) -> (String, bool) {
        let (seen, pictured) = self.keeps.take().unwrap_or_default();
        // Оборванный ход экрана не забыл.
        (seen + &self.seen, pictured || self.saw.picture)
    }

    /// План кончился: экран к следующему не относится.
    pub(crate) fn forget_screen(&mut self) {
        if let Some((seen, pictured)) = &mut self.keeps {
            seen.push_str(&self.seen);
            *pictured |= self.saw.picture;
        }
        self.told_above("");
        self.at = None;
        self.saw.picture = false;
        self.read_before = false;
        self.saw.shot = None;
        // После файла с диска «объясни проще» относится не к странице, что впереди.
        self.after_page =
            !self.saw.file && matches!(self.page, Some(PageAsked::Read | PageAsked::Letters));
        self.page = None;
        self.draft = None;
        self.note = None;
        self.long = None;
    }

    /// Просьбу сделал код: разговор о странице кончился.
    pub(crate) const fn leave_page(&mut self) {
        self.after_page = false;
    }

    /// Хозяин договорил. На паузе мозг мог уже получить страницу или переписку (`letters`) и начать
    /// ответ. Возьмут ли этот ответ, решат после разбора фразы, поэтому прочитанное ждёт его здесь, а
    /// делу кода не мешает.
    pub(crate) fn request_begins(&mut self, letters: bool) {
        self.by_code.forget_failed();
        self.first = None;
        let read = Ahead {
            page: self.page.take(),
            draft: self.draft.take(),
            note: self.note.take(),
            long: self.long.take(),
            letters,
        };
        if read.page.is_some() || letters {
            self.ahead = read;
        }
    }

    /// Мозг отвечает. Нового экрана ему не показывали, значит, ответ начат на паузе, и запрет
    /// действовать после прочитанного держится, какую бы часть фразы он ни доделывал. `true`: он
    /// видел тогда переписку.
    pub(crate) fn answer_begins(&mut self) -> bool {
        let read = std::mem::take(&mut self.ahead);
        if read.page.is_some() || read.draft.is_some() {
            (self.page, self.draft, self.note) = (read.page, read.draft, read.note);
            self.long = read.long;
        }
        read.letters
    }

    /// Куда и под каким заголовком записать ответ о странице.
    pub(crate) const fn note(&self) -> Option<&PageNote> {
        self.note.as_ref()
    }

    /// Способ сорвался, а мозгу уходит только остаток `rest` просьбы `whole`: шаги он узнаёт по
    /// остатку, доделанное же остаётся хвостом всей просьбы.
    pub(crate) fn left_over(&mut self, whole: &str, rest: &str) {
        if let Some((wish, _)) = &mut self.tried {
            rest.clone_into(wish);
            self.broken = Some(whole.to_owned());
        }
    }

    pub(crate) const fn page(&self) -> Option<PageAsked> {
        self.page
    }

    /// Прочитано то, о чём спросили, и смотреть дальше незачем: мозгу осталось ответить.
    pub(crate) fn answers_now(&self) -> bool {
        self.page.is_some_and(|p| p != PageAsked::Letters)
    }

    /// Прочитано не всё, и другие места страницы мозг ещё может спросить.
    pub(crate) fn has_more_page(&self) -> bool {
        self.long.as_ref().is_some_and(LongPage::has_more)
    }

    pub(crate) const fn draft(&self) -> Option<&DraftPlace> {
        self.draft.as_ref()
    }

    /// Экраны этого дела подряд, без строк кода над первым из них.
    pub(crate) fn seen(&self) -> &str {
        self.seen.get(self.above..).unwrap_or_default()
    }

    /// Отпечаток снимка, который ушёл мозгу с последним экраном.
    pub(crate) const fn shot(&self) -> Option<u64> {
        self.saw.shot
    }

    /// С экраном `built` мозгу ушёл снимок или не ушёл.
    fn pictured(&mut self, built: &ScreenBuilt) {
        self.saw.picture |= built.image.is_some();
        self.saw.shot = built.image.as_ref().map(|jpeg| {
            let mut h = DefaultHasher::new();
            jpeg.hash(&mut h);
            h.finish()
        });
    }

    /// Видел ли мозг в этом деле страницу браузера.
    pub(crate) const fn paged(&self) -> bool {
        self.saw.page
    }

    /// Сейчас идёт готовый способ, а не ответ мозга.
    pub(crate) const fn replays(&self) -> bool {
        !matches!(self.replay, Replay::No)
    }

    /// Способ повторяется впервые: запомниться могло и недоделанное.
    pub(crate) const fn replays_first(&self) -> bool {
        matches!(self.replay, Replay::First)
    }

    /// Чужое, с которым сверяются слова шага.
    pub(crate) fn foreign(&self) -> Seen<'_> {
        Seen {
            text: &self.seen,
            pictured: self.saw.picture,
            page: self.at.as_ref().and_then(|(host, from)| {
                let screen = self.seen.get(*from..)?;
                Some((host.as_str(), screen))
            }),
            agenda: &self.agenda,
        }
    }

    /// Программа, в которой хозяин стоял, когда просил.
    pub(crate) const fn began_in(&self) -> Option<&AppId> {
        self.ctx_app.as_ref()
    }

    pub(crate) fn app_key(&self) -> &str {
        self.ctx_app.as_ref().map_or("", AppId::as_str)
    }
}

/// Чем кончился прогон навыка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillRun {
    /// Подходящего навыка нет: дальше мозг.
    Miss,
    /// Навык исполнен (или упёрся в защиту и «да» хозяина): мозг не нужен. Токенов ноль.
    Done(PlanReply),
    /// Навык подвёл и понижен; события неудачной попытки нужно записать, дальше мозг.
    Failed(PlanReply),
}

/// Как судить исполненный план.
enum Verdict {
    /// Все действия выполнены с доказательством.
    Good,
    /// Защита отказала или нужно «да»: к навыку это не относится.
    Blocked,
    /// Что-то не удалось.
    Bad,
}

fn verdict(plan: &PlanReply) -> Verdict {
    if plan.pending_consent.is_some()
        || plan.events.iter().any(|e| {
            matches!(
                e,
                TurnEvent::Policy {
                    decision: PolicyDecision::Ask | PolicyDecision::Deny(_),
                    ..
                }
            )
        })
    {
        return Verdict::Blocked;
    }
    let intents = plan
        .events
        .iter()
        .filter(|e| matches!(e, TurnEvent::Intent { .. }))
        .count();
    let good = plan
        .events
        .iter()
        .filter(|e| matches!(e, TurnEvent::Outcome { outcome, .. } if proven(outcome)))
        .count();
    let bad = plan.events.iter().any(|e| {
        matches!(
            e,
            TurnEvent::NotUnderstood { .. } | TurnEvent::Outcome { .. }
        ) && !is_good(e)
    });
    if intents > 0 && good == intents && !bad && plan.ignored == 0 {
        Verdict::Good
    } else {
        Verdict::Bad
    }
}

fn is_good(e: &TurnEvent) -> bool {
    matches!(e, TurnEvent::Outcome { outcome, .. } if proven(outcome))
}

/// Действие выполнено и подтверждено; «вызов ушёл в фон» подтверждением не считается.
pub(crate) fn proven(o: &ActionOutcome) -> bool {
    match o {
        ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence } => {
            evidence.proof != Proof::Dispatched
        }
        _ => false,
    }
}

/// Шаги сорвавшегося способа для мозга; у каждого, что не вышел, это сказано.
fn tried_steps(plan: &PlanReply) -> String {
    let ends = plan.events.iter().filter_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    });
    let step = |(line, end): (&str, &ActionOutcome)| match end {
        o if proven(o) => line.to_owned(),
        ActionOutcome::Failed(_) => format!("{line} - FAILED"),
        _ => format!("{line} - NOT CONFIRMED, it may have worked"),
    };
    let steps: Vec<String> = plan
        .lines
        .iter()
        .map(|l| &**l)
        .zip(ends)
        .map(step)
        .collect();
    steps.join("\n")
}

/// Видел ли кто-нибудь, что вышло. «Клавиша ушла» ещё ничего не значит: её подтверждает взгляд на
/// окно или прочитанное после неё значение. Последний взгляд решает за всё дело: просимого на
/// экране нет, значит, и способ неверный.
fn confirmed(plan: &PlanReply) -> bool {
    let mut blind = false;
    for e in &plan.events {
        match e {
            TurnEvent::Checked { code, .. } => blind = !code.is_good(),
            TurnEvent::Outcome {
                outcome: ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence },
                ..
            } => match evidence.proof {
                Proof::Dispatched | Proof::KeysSent => blind = true,
                Proof::ValueRead | Proof::StateRead => blind = false,
                _ => {}
            },
            _ => {}
        }
    }
    !blind
}

/// Команды для PDF: приходят только с просьбой, где о них может идти речь, и в остальное время
/// ничего не стоят.
const PDF_HINT: &str = "\nPDF commands (sources are never changed, the result is a new file; name \
files as the owner did; `here` = the PDF open in front or the file selected in Explorer, for \
`read_file` too):\n\
pdf_join <file> | <file> [> <new name>] - one PDF from PDFs, JPG, PNG or a folder of them, in \
this order; `selected` = everything selected in Explorer or the photos of the folder open there\n\
pdf_pages <file|here> | [not] 2-5,8,last [> <new name>] - only these pages, with `not` all others";

/// То же, когда перед хозяином переписка: присланный файл можно прочитать, и только.
const PDF_IN_CHAT: &str = "\nесли хозяин спрашивает о файле, который сам назвал: `read_file <файл>` \
покажет тебе текст, потом ответь";

/// Документ программы `app` уже делает мозг макета: первому незачем пересказывать ему просьбу.
fn drafting(app: &AppId, new: bool) -> String {
    let (app, what) = (
        app.as_str(),
        if new {
            "is already making a new document by them"
        } else {
            "is already working by them on the document open in front"
        },
    );
    format!(
        "Another model has the owner's exact words and the text of the files or page shown here and \
         {what}, saving included; what he wants to be told about that document or about what it is \
         made from, it tells him itself: do not `say` it too. If that document needs nothing else, \
         retell nothing, just write `draw {AS_SAID} @ {app}`. If something only you know has to go into it (the web, your \
         memory, earlier talk), write a usual `draw` line with it. Everything else he asked for is \
         still yours, in your own lines and never inside `draw`: a letter, a note or any other file \
         with words is your `write_file`.\n"
    )
}

/// Может ли просьба быть о PDF.
fn about_pdf(wish: &str) -> bool {
    /// Начала слов: что собирают и как.
    const PHOTOS: &[&str] = &["фото", "картин", "снимк", "снимок", "страниц", "скрин"];
    const DEEDS: &[&str] = &[
        "объедин",
        "склей",
        "соедин",
        "собер",
        "собра",
        "вырез",
        "вырежи",
        "достан",
        "убер",
    ];
    mentions(wish, PAPERS) || (mentions(wish, PHOTOS) && mentions(wish, DEEDS))
}

/// Можно ли учиться на таком действии: обратимое, не про чужие тексты, не про деньги.
fn learnable_kind(k: &ActionKind) -> bool {
    matches!(
        k,
        ActionKind::OpenApp { .. }
            | ActionKind::CloseApp { .. }
            | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::Toggle { .. }
            | ActionKind::Select { .. }
            | ActionKind::Expand { .. }
            | ActionKind::Scroll { .. }
            | ActionKind::SetSetting(_)
            | ActionKind::SetValue { .. }
            | ActionKind::TypeText { .. }
            | ActionKind::Key { .. }
            | ActionKind::OpenSite { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::WebBack
            | ActionKind::WebScroll { .. }
            | ActionKind::UseBrowser { .. }
            | ActionKind::AppCommand { .. }
            | ActionKind::FrontWindow {
                op: FrontOp::Minimize
                    | FrontOp::Maximize
                    | FrontOp::Restore
                    | FrontOp::Left
                    | FrontOp::Right
                    | FrontOp::OtherScreen
                    | FrontOp::MainScreen
                    | FrontOp::SecondScreen
                    | FrontOp::Smaller
                    | FrontOp::Larger
                    | FrontOp::Beside
            }
    ) && k.reversibility() == Reversibility::Reversible
}

/// Свободный текст строки плана (набор, значение поля, сайт, запрос): он должен быть словами
/// самого хозяина из его фразы, иначе это сочинение модели, и повторять его вслепую нельзя.
fn free_text_of(line: &str) -> Option<&str> {
    let line = line.trim();
    let (verb, rest) = line.split_once(char::is_whitespace)?;
    let verb = verb.to_ascii_lowercase();
    match verb.as_str() {
        "type" | "site" => Some(rest.trim()),
        "search" => rest
            .trim()
            .split_once(char::is_whitespace)
            .map(|(_, q)| q.trim()),
        "set" => rest.split_once(" = ").map(|(_, t)| t.trim()),
        _ => None,
    }
}

/// Имя кнопки, поля или пункта в шаге. Узнать его мозг мог только с экрана.
fn name_in(kind: &ActionKind) -> Option<&str> {
    match kind {
        ActionKind::Press { target, .. }
        | ActionKind::Toggle { target, .. }
        | ActionKind::Select { target, .. }
        | ActionKind::Expand { target, .. } => Some(target.as_str()),
        ActionKind::MenuSelect { path, .. } => Some(path.as_str()),
        ActionKind::SetValue { spec, .. } => Some(spec.target.as_str()),
        ActionKind::Scroll { target, .. } => target.as_ref().map(Target::as_str),
        _ => None,
    }
}

/// Все имена в шагах назвал сам хозяин.
fn names_said(phrase: &str, plan: &PlanReply) -> bool {
    plan.events.iter().all(|e| match e {
        TurnEvent::Intent { kind, .. } => {
            name_in(kind).is_none_or(|n| !n.is_empty() && said_by_owner(phrase, n))
        }
        _ => true,
    })
}

/// Фраза хозяина содержит этот текст (без учёта регистра).
fn said_by_owner(phrase: &str, text: &str) -> bool {
    phrase.to_lowercase().contains(&text.to_lowercase())
}

/// Годится ли исполненный план для обучения.
fn plan_is_learnable(plan: &PlanReply) -> bool {
    // С поправкой по снимку план не учим: в нём строки, пришедшие после взгляда на экран.
    let fixed = plan.events.iter().any(|e| {
        matches!(
            e,
            TurnEvent::Checked {
                code: CheckCode::Fix,
                ..
            }
        )
    });
    !fixed
        && confirmed(plan)
        && matches!(verdict(plan), Verdict::Good)
        && plan.page.is_none()
        && !plan.foreign
        && !plan.lines.is_empty()
}

/// Действия плана обычные, а текст в них сказал сам хозяин.
fn in_owners_words(phrase: &str, plan: &PlanReply) -> bool {
    let kinds: Vec<&ActionKind> = plan
        .events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Intent { kind, .. } => Some(kind),
            _ => None,
        })
        .collect();
    // Слово команды («перейди к строке 120») тоже должно быть словом хозяина.
    let owners = |k: &ActionKind| match k {
        ActionKind::AppCommand { cmd } => {
            let arg = cmd.arg.as_ref().map(alfred_domain::Target::as_str);
            arg.is_none_or(|a| said_by_owner(phrase, a))
        }
        _ => true,
    };
    kinds.len() == plan.lines.len()
        && kinds.iter().all(|k| learnable_kind(k) && owners(k))
        && plan
            .lines
            .iter()
            .filter_map(|l| free_text_of(l))
            .all(|t| !t.is_empty() && said_by_owner(phrase, t))
}

/// Перечитан ли в программе итог последнего шага. «Клавиша ушла» и «окно на месте» не чтение.
fn end_was_read(plan: &PlanReply) -> bool {
    let end = plan.events.iter().rev().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    });
    matches!(
        end,
        Some(ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence })
            if matches!(evidence.proof, Proof::ValueRead | Proof::StateRead | Proof::SettingRead)
    )
}

/// Спрашивают ли о самом компьютере: только тогда сведения о нём уходят мозгу.
fn about_machine(wish: &str) -> bool {
    const STEMS: &[&str] = &[
        "диск",
        "мест",
        "памят",
        "оперативк",
        "заряд",
        "батаре",
        "процессор",
        "видеокарт",
        "компьютер",
        "ноут",
        "желез",
        "характеристик",
        "потян",
        "винд",
        "windows",
        "disk",
        "memory",
        "battery",
    ];
    wish.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            ["пк", "комп", "cpu", "gpu", "ram"].contains(&w)
                || STEMS.iter().any(|s| w.starts_with(s))
        })
}

/// О громкости ли просьба и о яркости ли: тогда мозг видит, какие они сейчас.
fn about_level(wish: &str) -> (bool, bool) {
    let low = wish.to_lowercase();
    let says = |stems: &[&str]| {
        low.split(|c: char| !c.is_alphanumeric())
            .any(|w| stems.iter().any(|s| w.starts_with(s)))
    };
    (
        says(&[
            "громк",
            "громч",
            "погромч",
            "тише",
            "потише",
            "тих",
            "звук",
            "volume",
            "loud",
            "quiet",
            "laut",
            "leise",
        ]),
        says(&[
            "ярк",
            "ярч",
            "поярч",
            "темнее",
            "потемн",
            "светлее",
            "посветл",
            "bright",
            "hell",
            "dunk",
        ]),
    )
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn micros(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Слова после «в»: `что ты умеешь в блокноте` -> `блокноте`.
fn app_words_after_in(text: &str) -> Option<String> {
    let low = text.trim().trim_end_matches(['?', '.', '!']).to_lowercase();
    let rest = [
        "что ты умеешь в ",
        "что умеешь в ",
        "что ты выучил в ",
        "что ты знаешь в ",
    ]
    .iter()
    .find_map(|p| low.strip_prefix(p))?;
    let rest = rest.trim();
    let rest = rest
        .strip_prefix("программе ")
        .or_else(|| rest.strip_prefix("приложении "))
        .unwrap_or(rest);
    (!rest.is_empty()).then(|| rest.to_owned())
}

fn is_forget_skill(text: &str) -> bool {
    let low = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    [
        "забудь этот навык",
        "забудь навык",
        "забудь этот выученный навык",
    ]
    .contains(&low.as_str())
}

/// «Забудь свой опыт»: весь дневник дел.
fn is_forget_diary(text: &str) -> bool {
    let low = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    [
        "забудь свой опыт",
        "забудь весь свой опыт",
        "сотри свой опыт",
        "очисти дневник опыта",
        "сотри дневник опыта",
    ]
    .contains(&low.as_str())
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Подключить книгу выученных навыков. Без неё мозг работает как раньше.
    #[must_use]
    pub fn with_skills(mut self, book: SkillBook) -> Self {
        self.smart.book = Some(book);
        self
    }

    /// Сколько навыков выучено.
    pub fn skills_len(&self) -> usize {
        self.smart.book.as_ref().map_or(0, SkillBook::len)
    }

    /// Хозяин ещё говорит: окно впереди начинает читаться рядом, чтобы [`Self::screen_context_for`]
    /// после фразы не ждал большое окно, а если экран понадобится вот-вот (`soon`), то и никакое.
    /// Ничего не отправляет и не меняет.
    pub fn read_ahead(&self, soon: bool) {
        self.exec.read_ahead(soon);
    }

    /// Фраза хозяина целиком уходит мозгу: если впереди таблица или презентация, её мозг макета
    /// начинает думать сейчас, а не после строки `draw`. Исполнить он ничего не может.
    /// Вопрос о мире, а не о самом компьютере, тогда же уходит поиску.
    pub fn think_ahead(&self, wish: &str) {
        self.exec.think_ahead(wish);
        if !about_machine(wish) {
            self.exec.look_ahead(wish);
        }
    }

    /// Первый экран ушёл мозгу, и файлы, названные в просьбе [`Self::think_ahead`], прочитаны: документ по
    /// ним мозг макета начинает сейчас.
    pub fn draft_ahead(&self) {
        self.exec.draft_ahead();
    }

    /// Хватит ли мозгу макета слов хозяина `wish` и того, что для них прочитано: писем и страницы,
    /// показанной первому мозгу лишь на всякий случай, он не видит, а чего не прочли, то сочинил бы.
    fn by_words_alone(&self, wish: &str) -> bool {
        let now = &self.smart;
        let page = now.page == Some(PageAsked::Read) && self.exec.keeps_page();
        let files = match now.papers {
            Papers::All => true,
            Papers::Some => false,
            // «По этой статье»: так говорят и о странице, а «в файле смета» только о файле.
            Papers::None if page => file_said(wish).after.is_empty(),
            Papers::None => !names_file(wish),
        };
        now.saw.file || files && (page || now.page.is_none())
    }

    /// Мозг не ответил: начатое в [`Self::think_ahead`] бросить.
    pub fn forget_ahead(&self) {
        self.exec.forget_ahead();
    }

    /// Слова, с которых мозг начнёт ответ, хозяин услышит как есть: это не черновик сообщения и не
    /// конспект в файл.
    pub fn answers_aloud(&self) -> bool {
        let (now, ahead) = (&self.smart, &self.smart.ahead);
        now.draft.is_none() && now.note.is_none() && ahead.draft.is_none() && ahead.note.is_none()
    }

    /// Впереди PDF или найден файл, о котором спрашивает недосказанная фраза: её надо дослушать.
    pub fn asks_front_pdf(&self, wish: &str) -> bool {
        self.exec.asks_front_pdf(wish, self.smart.after_page)
            || alfred_intent::last_file_asked(wish).is_some()
            || self.smart.by_code.asked(wish).is_some()
            || !self.exec.meant_files(wish, Instant::now()).is_empty()
    }

    /// Собрать контекст экрана для мозга. Замер времени попадает в события следующего плана
    /// отметкой `ScreenBuilt`; программа впереди запоминается как контекст обучения.
    pub fn screen_context(&mut self) -> ScreenBuilt {
        self.screen_context_for("")
    }

    /// То же под просьбу хозяина: освоенное, что к ней подходит, мозг увидит первым.
    pub fn screen_context_for(&mut self, wish: &str) -> ScreenBuilt {
        let mut built = self.lesson_screen_for(wish);
        if self.by_words_alone(wish)
            && let Some((app, new)) = self.exec.drafts(wish)
        {
            built.full.insert_str(0, &drafting(&app, new));
        }
        built
    }

    /// То же для учебного задания: его первый мозг делает сам, мозг макета наперёд не берётся.
    pub fn lesson_screen_for(&mut self, wish: &str) -> ScreenBuilt {
        let mut built = self.deed_screen(wish);
        self.note_page(wish);
        self.exec.hide_mine(&mut built);
        built
    }

    /// Окно, которое о себе ничего не говорит: мозгу его снимок или слова об этом. Снимок уходит
    /// сразу, если просьба об этом окне: без него первый круг мозга ушёл бы на `look image`.
    fn show_silent(&mut self, wish: &str, stuck: Stuck, built: &mut ScreenBuilt) {
        // Названного не нашёл уже код: кнопок может быть и много, а нужная без имени.
        let unnamed = stuck == Stuck::Unnamed;
        if self.smart.page.is_some()
            || built.elements >= FEW_CONTROLS && !unnamed
            || !self.exec.may_picture()
        {
            return;
        }
        if self.told_here(built.app.as_ref()) {
            // «Открой Krita и нарисуй дом»: программа ещё дорисовывает своё окно.
            self.exec.look_drawn(true);
        } else if unnamed || points_here(wish) || self.exec.front_letters().is_some() {
            self.exec.look_unasked(wish, true);
        }
        self.exec.show_shot(built);
        if built.image.is_none() {
            built.full.push_str(SILENT_WINDOW);
        }
    }

    fn deed_screen(&mut self, wish: &str) -> ScreenBuilt {
        (self.smart.note, self.smart.long) = (None, None);
        self.exec.new_screen_begins(wish);
        self.lend_named();
        // «Утренний отчёт по телеграму»: списки чатов названных программ, а не окно впереди.
        let chats = self.parser.report_now(wish);
        let report = chats.is_some();
        let whole = self.smart.begun.as_ref().and_then(|b| b.whole_of(wish));
        let whole = whole.unwrap_or(wish).to_owned();
        let stood = self.looked_at(&whole);
        let asked = if let Some(chats) = chats {
            Some(self.exec.chat_report(&chats))
        } else {
            let file = self.asked_file(wish, &whole);
            self.smart.saw.file = file.is_some();
            file.or_else(|| self.exec.front_page(wish, self.smart.after_page))
        };
        let (mut built, page) = match asked {
            Some(page) => {
                let (screen, asked) = self.page_alone(page);
                let asked = match asked {
                    PageAsked::Read if report => PageAsked::Chats,
                    asked => asked,
                };
                (screen, Some(asked))
            }
            None => match self.exec.front_error(wish) {
                Some(FrontError::Read(built)) => (built, Some(PageAsked::Error)),
                // Объяснённое кодом до мозга не доходит: хозяин ответ уже услышал.
                Some(FrontError::Told(_)) | None => {
                    let built = self.exec.build_screen_for(wish);
                    let read = self.exec.only_reading().then_some(PageAsked::Letters);
                    (built, read)
                }
            },
        };
        self.smart.page = page;
        self.smart.draft = self.exec.take_draft_place();
        self.smart.ahead = Ahead::default();
        self.smart.ctx_app.clone_from(&built.app);
        self.deed_begins(built.app.as_ref());
        self.leaf_begins(&whole);
        // Листок собран из тех же дел и точнее: прежние подсказки рядом с ним только место занимают.
        if !self.leaf_screen(&mut built, self.smart.page.is_some()) {
            self.add_alike(wish, &mut built);
            self.add_taught(wish, &mut built);
            if self.smart.page.is_none() {
                self.add_experience(wish, &mut built);
            }
        }
        let stuck = std::mem::take(&mut self.smart.stuck);
        self.show_silent(&whole, stuck, &mut built);
        // Спросили только о странице, и вместо экрана мозг видит её.
        let alone = self.smart.page.is_some();
        self.add_page_beside(wish, &mut built);
        self.add_looked(&whole, stood, &mut built);
        // «Глянь в записках в Полке»: без этого мозг искал папку на экране и среди программ.
        let (started, folders) = (Instant::now(), self.exec.named_folders(&whole));
        // Дальше мозг говорит уже после чужого текста, как если бы сам попросил файл.
        self.smart.papers = if alone {
            Papers::None
        } else {
            self.add_file_beside(wish, &whole, &mut built)
        };
        let folders = folders.since(started).unwrap_or_default();
        self.smart.by_code.named(&folders);
        // «Открой договор.pdf и объясни первую страницу»: о документе сказано в начале, а его сделал
        // код.
        let paper = about_pdf(&whole);
        let is_absent = self.told_by_code(whole != wish, &mut built);
        self.smart.saw.picture = false;
        self.smart.read_before = self.smart.papers != Papers::None;
        self.smart.pictured(&built);
        self.smart.marks.push((
            Stage::ScreenBuilt,
            u64::try_from(built.took.as_micros()).unwrap_or(u64::MAX),
        ));
        self.add_clock(wish, true, &mut built);
        if self.smart.page.is_none() && paper {
            built.full.push_str(PDF_HINT);
            built.redacted.push_str(PDF_HINT);
        }
        if self.exec.only_reading() && about_pdf(wish) {
            built.full.push_str(PDF_IN_CHAT);
        }
        if asks_about_me(wish) {
            built.full.push_str(ABOUT_ME);
            built.redacted.push_str(ABOUT_ME);
        }
        self.add_own_windows(wish, &mut built);
        if !is_absent {
            self.add_told(&mut built);
        }
        if let Some(why) = self.smart.stayed.take() {
            let line = format!(
                "The first step of this request has just been tried and the page stayed as it was \
                 ({why}). Do not try it again, do the rest.\n"
            );
            built.full.insert_str(0, &line);
            built.redacted.insert_str(0, &line);
        }
        if stuck == Stuck::AtSwitch {
            built.full.insert_str(0, AT_SWITCH);
            built.redacted.insert_str(0, AT_SWITCH);
        }
        self.add_tried(wish, &mut built);
        built
    }

    /// Над экраном встаёт то, что код уже нашёл, сделал (`begun`: начало просьбы) или не смог; в память
    /// дела экран ложится отдельно от этих строк. `true`: программы, которую просили открыть, нет.
    fn told_by_code(&mut self, begun: bool, built: &mut ScreenBuilt) -> bool {
        let screen = built.full.len();
        let by_code = &mut self.smart.by_code;
        if begun {
            by_code.show(built);
        }
        by_code.show_last(built);
        let is_absent = by_code.show_failed(built);
        let (above, screen) = built.full.split_at(built.full.len() - screen);
        // Экран и снимок прежнего дела, оборванного хозяином, к новой просьбе не относятся.
        self.smart.told_above(above);
        self.smart.saw.page = false;
        self.show_brain(screen);
        is_absent
    }

    /// Экран ушёл мозгу. Чья на нём страница, важно для адресов, которые он назовёт сам; переписка и
    /// страница, которую просили только прочитать, сюда не относятся.
    fn show_brain(&mut self, screen: &str) {
        let site = (self.smart.page.is_none() && !self.exec.letters_seen())
            .then(|| self.exec.page_site())
            .flatten();
        self.smart.showed(screen, site);
    }

    /// Впереди ли программа, которую хозяин велел открыть в этой же просьбе.
    fn told_here(&self, front: Option<&AppId>) -> bool {
        matches!(&self.told, Some((app, true)) if front == Some(app))
    }

    /// Программу хозяин назвал, а впереди другое окно или её вопрос: мозг, который этого не знал,
    /// делал дело в другой программе (24.12: слайд для Impress лёг в `PowerPoint`).
    fn add_told(&self, built: &mut ScreenBuilt) {
        let Some((app, open)) = &self.told else {
            return;
        };
        if self.smart.page.is_some() || *open && built.app.as_ref() == Some(app) {
            return;
        }
        let line = if *open {
            format!(
                "The owner opened {app} for this. Another window or its question is in front now: \
                 close it or `focus {app}` first.\n"
            )
        } else {
            format!(
                "The owner wants this in {app}, and it has not opened yet. If a question or a \
                 message is in front, answer or close it, then `open {app}` again.\n"
            )
        };
        built.full.insert_str(0, &line);
        built.redacted.insert_str(0, &line);
    }

    /// Страница уходит мозгу одна, без остального экрана.
    fn page_alone(&mut self, page: FrontPage) -> (ScreenBuilt, PageAsked) {
        match page {
            FrontPage::Read { screen, note, long } => {
                (self.smart.note, self.smart.long) = (note, long);
                (screen, PageAsked::Read)
            }
            FrontPage::Refused(why) => {
                let screen = ScreenBuilt {
                    full: PAGE_UNREAD.to_owned(),
                    redacted: PAGE_UNREAD.to_owned(),
                    app: self.exec.foreground_app(),
                    elements: 0,
                    took: std::time::Duration::ZERO,
                    image: None,
                };
                (screen, PageAsked::Refused(why))
            }
        }
    }

    /// Впереди окно, на которое хозяин смотрит, говоря `said`. Начало, сделанное по ходу речи, уже
    /// поставило вперёд другое, и помнится прежнее.
    pub(crate) fn remember_looked(&mut self, said: &str) {
        let early = self.smart.stood.take();
        let early = early.filter(|_| self.early.has_executed());
        let window = early.map_or_else(|| self.front_window(), |(window, _)| Some(window));
        // Выученный способ экрана не строит, и без этого «это» осталось бы в окне прошлой просьбы.
        self.exec.asked_in(window);
        self.smart.stood = window.map(|window| (window, said.into()));
    }

    /// Окно, на которое хозяин смотрел, когда говорил `whole`. Экраны других дел, назначенных или
    /// начатых раньше, сюда не входят.
    fn looked_at(&self, whole: &str) -> Option<Stood> {
        let spoken = self.smart.stood.as_ref();
        let his = spoken.filter(|(_, said)| self.early.has_executed() || **said == *whole);
        self.exec.stood(his.map(|(window, _)| *window))
    }

    /// Страницу, о которой просьба, мозг и так получил целиком: прежнее окно ей не нужно.
    fn add_looked(&self, whole: &str, stood: Option<Stood>, built: &mut ScreenBuilt) {
        if let Some(stood) = stood.filter(|_| self.smart.page.is_none()) {
            let told = stood.told(whole);
            built.full.push_str(&told.full);
            built.redacted.push_str(&told.redacted);
        }
    }

    /// «Глянь тут, до какого числа записаться, и напомни мне за день»: текст страницы встаёт под её
    /// именами, а дальше всё так, как если бы мозг попросил его сам.
    fn add_page_beside(&mut self, wish: &str, built: &mut ScreenBuilt) {
        if self.smart.page.is_none()
            && let Some(page) = self.exec.page_beside(wish, self.smart.after_page)
        {
            let (page, asked) = self.page_alone(page);
            self.smart.page = Some(asked);
            built.add_page(&page);
        }
    }

    /// Что выученный способ успел до срыва. Подписи в шагах с экрана, поэтому это часть экрана.
    fn add_tried(&mut self, wish: &str, built: &mut ScreenBuilt) {
        if let Some((_, steps)) = self.smart.tried.take_if(|(w, _)| w == wish) {
            built.full.insert_str(0, &format!("{TRIED_NOTE}{steps}\n"));
            built.redacted.insert_str(0, TRIED_BLIND);
        }
    }

    /// Как уже получались похожие просьбы. Точно такую же сделал бы код без мозга, сюда доходит
    /// сказанное другими словами: раньше такая просьба каждый раз решалась с нуля. Удачный повтор
    /// запоминается под новой фразой, и способ узнаётся всё шире.
    fn add_alike(&self, wish: &str, built: &mut ScreenBuilt) {
        let Some(book) = self
            .smart
            .book
            .as_ref()
            .filter(|_| self.smart.page.is_none())
        else {
            return;
        };
        let app = built.app.as_ref().map_or("", AppId::as_str);
        let ways = book.alike(wish, app, ALIKE_HINTS);
        if !ways.is_empty() {
            built.full.push_str(ALIKE_NOTE);
            built.full.push_str(&ways.join("\n"));
        }
    }

    /// Дела, выученные на заданиях в этой программе: не та же просьба, но похожая делается теми
    /// же командами.
    fn add_taught(&self, wish: &str, built: &mut ScreenBuilt) {
        let (Some(book), Some(app)) = (&self.smart.book, &built.app) else {
            return;
        };
        if self.smart.page.is_some() {
            return;
        }
        let mut taught = book.taught_for(app.as_str(), wish, TAUGHT_HINTS);
        // Похожие просьбы их уже назвали.
        taught.retain(|way| !built.full.contains(way.as_str()));
        if !taught.is_empty() {
            built
                .full
                .push_str("\nпроверено на заданиях в этой программе:\n");
            built.full.push_str(&taught.join("\n"));
        }
    }

    /// Запомнить способ, который вышел на двух разных заданиях: `lines` с данными просьбы
    /// `phrase`, `check` — что прочитать в конце. `false`: не годится или не записался.
    pub fn teach_way(
        &mut self,
        app: &AppId,
        phrase: &str,
        lines: &[String],
        check: Option<&str>,
    ) -> bool {
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.smart.book.as_mut().is_some_and(|b| {
            b.teach(phrase, app.as_str(), &lines, check, now_secs())
                .is_ok()
        })
    }

    /// Имена элементов последнего экрана по номерам: `#1` это первое. Пусто: экран устарел.
    pub fn screen_names(&self) -> Vec<String> {
        (1..)
            .map_while(|n| self.exec.resolve_screen_ref(n).ok())
            .collect()
    }

    /// Забыть способ, который на задании дал неверный итог.
    pub fn forget_way(&mut self, app: &AppId, phrase: &str) -> bool {
        let book = self.smart.book.as_mut();
        book.is_some_and(|b| b.forget_phrase(phrase, app.as_str()).unwrap_or(false))
    }

    /// Строки, которыми навык исполнил бы эту просьбу в программе впереди. Ничего не исполняет.
    pub fn skill_way(&mut self, text: &str) -> Option<Vec<String>> {
        let app = self.exec.foreground_app()?;
        let hit = self.smart.book.as_mut()?.lookup(text, app.as_str());
        hit.map(|h| h.lines).or_else(|| self.exec.known_way(text))
    }

    /// Экран для оборванного дела: впереди список уже сделанного. Он с подписями окон, поэтому
    /// чужой, как и сам экран; мозгу без права на экран достаётся только предупреждение.
    pub fn screen_context_resume(&mut self, resume: &crate::Resume) -> ScreenBuilt {
        // Начало просьбы сделано, пока хозяин говорил: на экране ищут то, о чём остаток.
        let begun = self.smart.begun.as_ref();
        let wish = begun.and_then(|b| b.left_to_say(&resume.words));
        let wish = wish.unwrap_or(&resume.words).to_owned();
        // Сайт впереди мог открыть уже сам Альфред: разрешение хозяина от этого не расширяется.
        let mut built = self.deed_screen(&wish);
        built.full.insert_str(0, &resume.screen_block);
        built.redacted.insert_str(0, &resume.blind_block);
        for foreign in [&resume.screen_block, &resume.seen] {
            if !foreign.is_empty() {
                self.smart.showed(foreign, None);
            }
        }
        self.smart.saw.picture |= resume.pictured;
        self.smart.read_before |= resume.foreign;
        if resume.letters {
            self.exec.letters_were_seen();
        }
        self.exec.hide_mine(&mut built);
        built
    }

    /// Экран для следующего круга того же дела: впереди итоги сделанных шагов. Слова прошлых
    /// экранов остаются чужими до конца дела. `None`: хозяин занял окно, его экран не читаем и
    /// дело не продолжаем.
    pub fn screen_context_round(&mut self, wish: &str, rounds: &Rounds) -> Option<ScreenBuilt> {
        let mut built = self.next_screen(wish, rounds)?;
        self.exec.hide_mine(&mut built);
        Some(built)
    }

    fn next_screen(&mut self, wish: &str, rounds: &Rounds) -> Option<ScreenBuilt> {
        // Прочитанный документ есть чем показать и тогда, когда окно личное или занято хозяином.
        let apart = rounds.on_site() || rounds.on_pdf() && !self.may_go_on();
        if !apart {
            return self.next_window(wish, rounds);
        }
        // Одним ответом мозг попросил и документ, и страницу впереди: показывается то и другое.
        let both = rounds.on_pdf() && (rounds.reads() || rounds.acted()) && self.may_go_on();
        let window = both.then(|| self.next_window(wish, rounds)).flatten();
        let mut built = self.site_context(wish, rounds);
        self.leaf_screen(&mut built, !self.exec.on_site());
        self.smart.showed(&built.full, None);
        self.smart.marks.push((
            Stage::ScreenBuilt,
            u64::try_from(built.took.as_micros()).unwrap_or(u64::MAX),
        ));
        if let Some(mut window) = window {
            window.full.insert_str(0, &built.full);
            window.redacted.insert_str(0, &built.redacted);
            return Some(window);
        }
        // Просил страницу впереди, а она закрыта: ниже один файл, и за её текст он сойти не должен.
        if rounds.on_pdf() && rounds.reads() {
            built.full.insert_str(0, PAGE_CLOSED);
            built.redacted.insert_str(0, PAGE_CLOSED);
        }
        rounds.preface(&mut built);
        Some(built)
    }

    /// Окно впереди для следующего круга.
    fn next_window(&mut self, wish: &str, rounds: &Rounds) -> Option<ScreenBuilt> {
        // `look` мозг спросил сам: больше элементов, слова после него отбирают нужное.
        let about = rounds.about();
        // Страница уже прочитана: мозг просит другие её места, окно для этого не нужно. После его
        // шага на ней прежний текст уже не годится.
        let place = !about.is_empty() && !rounds.acted() && !rounds.reads();
        let long = self.smart.long.as_mut().filter(|_| place);
        if let Some(mut built) = long.and_then(|page| page.look(about)) {
            self.smart.showed(&built.full, None);
            rounds.preface(&mut built);
            return Some(built);
        }
        // Хозяин занят своим, а делу его окна не нужны: мозг идёт дальше по итогам своих шагов.
        let ours = self.exec.still_ours();
        if !(ours || rounds.goes_blind() && self.exec.outside_windows()) {
            return None;
        }
        let plain = self.plain_front();
        self.lend_named();
        let shown = || {
            self.exec
                .front_browser()
                .or_else(|| self.exec.front_words())
        };
        let before = plain.or_else(shown).filter(|_| ours);
        // В длинной странице показаны места по словам мозга, а не назвал их, то по просьбе.
        let sought = if about.is_empty() { wish } else { about };
        let page = (ours && rounds.reads())
            .then(|| self.exec.page_in_deed(sought))
            .flatten();
        // Страница понадобилась мозгу, а не хозяину: почему её не прочитать, узнаёт мозг, и дело идёт
        // дальше по именам, файлам и вкладкам (большие дела 25.12).
        let unread =
            matches!(page, Some(FrontPage::Refused(why)) if !self.exec.he_waits_for_page(why));
        if let Some(page) = page.filter(|_| !unread) {
            let (mut built, asked) = self.page_alone(page);
            self.smart.page = Some(asked);
            self.smart.pictured(&built);
            self.leaf_screen(&mut built, true);
            self.smart.showed(&built.full, None);
            rounds.preface(&mut built);
            return Some(built);
        }
        let mut built = if !rounds.looked() {
            self.exec.round_screen(wish)
        } else if about.is_empty() {
            self.exec.look_for(wish, "")
        } else {
            self.exec.look_for(about, about)
        };
        // До переписки дошли по ходу дела, а просили только прочитать.
        if ours && self.smart.page.is_none() && self.exec.only_reading() {
            self.smart.page = Some(PageAsked::Letters);
        }
        // Между шагом и снимком хозяин мог перейти в почту: тогда только счётчики. Чья страница в
        // браузере, экран проверил сам: из его окна в пакет идёт лишь то, что лежит на ней.
        let after = self.plain_front().or_else(shown);
        if before.is_none() || before != after {
            built.full.clone_from(&built.redacted);
        } else if plain.is_some() || self.exec.may_picture() {
            // Снимок окна по просьбе мозга (`look image`) уходит только в том же случае, когда
            // уходит полный экран: окно то же, и его слова мозгу открыты. Подписочным мозгам, см.
            // `for_trust`. Без просьбы страница и папка снимаются, только если шаг там не вышел: слов
            // о них хватает и так.
            if rounds.by_eye() {
                self.exec.look_drawn(false);
            } else if rounds.stumbled() || plain.is_some() && built.elements < FEW_CONTROLS {
                self.exec.look_unasked(wish, rounds.looked());
            }
            self.exec.show_shot(&mut built);
        }
        self.smart.pictured(&built);
        self.leaf_screen(&mut built, self.smart.page.is_some());
        self.show_brain(&built.full);
        self.smart.marks.push((
            Stage::ScreenBuilt,
            u64::try_from(built.took.as_micros()).unwrap_or(u64::MAX),
        ));
        if about.is_empty() {
            self.add_open_windows(&mut built);
        } else {
            // «Look покупки»: мозг сам спросил, что сейчас в своём окне.
            self.add_own_windows(about, &mut built);
        }
        if unread {
            built.full.insert_str(0, PAGE_CLOSED);
            built.redacted.insert_str(0, PAGE_CLOSED);
        }
        rounds.preface(&mut built);
        self.add_clock(wish, false, &mut built);
        Some(built)
    }

    /// Дата, время и сведения о компьютере мозгу: «на завтра», «сколько места на диске» без
    /// поиска. В учтённый экран (`seen`) они не идут: по нему видно, сдвинулось ли дело.
    fn add_clock(&mut self, wish: &str, first: bool, built: &mut ScreenBuilt) {
        if let Some(line) = about_machine(wish)
            .then(|| self.exec.machine_line())
            .flatten()
        {
            for text in [&mut built.full, &mut built.redacted] {
                text.push_str("\nкомпьютер: ");
                text.push_str(&line);
            }
        }
        let (volume, brightness) = about_level(wish);
        if (volume || brightness)
            && let Some(line) = self.exec.level_line(volume, brightness)
        {
            for text in [&mut built.full, &mut built.redacted] {
                text.push_str("\nсейчас стоит: ");
                text.push_str(&line);
            }
        }
        if let Some(line) = self.exec.clock_line() {
            for text in [&mut built.full, &mut built.redacted] {
                text.push_str("\nсейчас: ");
                text.push_str(&line);
            }
        }
        // «Двадцать минут восьмого» мозг считает от восьми.
        if let Some(clock) = alfred_intent::clock_said(wish) {
            for text in [&mut built.full, &mut built.redacted] {
                text.push_str("\nчас в его просьбе: ");
                text.push_str(&clock);
            }
        }
        // Пока хозяин говорит, `later` ещё от прошлой просьбы: срок виден только в нынешней.
        let early = first && !self.check_task.contains(wish);
        let has_time = if early {
            let timed = crate::later::Later::of(wish, &mut self.parser).is_any();
            self.smart.told_time = timed.then(|| wish.into());
            timed
        } else {
            first && self.later.tells()
        };
        if has_time {
            for text in [&mut built.full, &mut built.redacted] {
                text.push_str(HAS_TIME);
            }
        }
        self.add_agenda(wish, first, built);
    }

    /// Дело кончено, следующего круга не будет. Звать после последнего [`Self::run_round`].
    pub fn end_rounds(&self) {
        self.exec.forget_ahead();
        self.exec.end_rounds();
        // Снимок окна дела не переживает его.
        self.exec.end_task();
        // Судья и проверяющий, поднятые для круга, которого не будет.
        if let Some(judge) = &self.judge {
            judge
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .end();
        }
        if let Some(check) = &self.check {
            check
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .end();
        }
    }

    /// Исполнить готовый способ: его строки уже проверены делом, поэтому обычный потолок одного
    /// ответа мозга его не режет.
    pub fn run_known<I>(&mut self, lines: I, cancel: &CancelToken) -> PlanReply
    where
        I: IntoIterator<Item = String>,
    {
        self.run_way(lines, Replay::Known, cancel)
    }

    fn run_way<I>(&mut self, lines: I, way: Replay, cancel: &CancelToken) -> PlanReply
    where
        I: IntoIterator<Item = String>,
    {
        self.smart.replay = way;
        let plan = self.run_plan(lines, false, cancel);
        self.smart.replay = Replay::No;
        plan
    }

    /// Исполнить выученный навык для фразы. Ищет по похожести в программе впереди; нашёл — исполняет
    /// строки тем же путём, что план мозга (защита, журнал, доказательства), без модели.
    ///
    /// Сбой навыка понижает его (после первого сбоя новый навык удаляется) и возвращает
    /// [`SkillRun::Failed`]: вызывающий отдаёт фразу мозгу в том же ходу.
    pub fn run_skill(&mut self, text: &str, cancel: &CancelToken) -> SkillRun {
        self.run_skill_from(
            text,
            alfred_domain::Origin::Owner {
                channel: alfred_domain::Channel::Text,
            },
            cancel,
        )
    }

    /// То же, но с источником фразы: задание для проверок ставится только от хозяина (как в
    /// `handle`), чужая фраза навык не запускает.
    pub fn run_skill_from(
        &mut self,
        text: &str,
        origin: alfred_domain::Origin,
        cancel: &CancelToken,
    ) -> SkillRun {
        self.smart.tried = None;
        self.smart.broken = None;
        if self.smart.book.is_none() || !Self::is_owner(origin) || self.amend_waits() {
            return SkillRun::Miss;
        }
        let t0 = Instant::now();
        self.set_check_task(text, origin);
        self.smart.asked_at = None;
        self.smart.ctx_app = self.exec.foreground_app();
        let Some(hit) = self.known_hit(text) else {
            return self.run_lesson(text, cancel);
        };
        // На пустом листе такой способ менял только напечатанное. Здесь он взялся бы и за текст
        // хозяина, а проверка итога этого не заметила бы: решает мозг, он видит документ.
        let whole = takes_whole_sheet(&hit.lines, hit.taught)
            || sets_the_sheet(&hit, |name| self.exec.names_the_sheet(name));
        if whole && !self.exec.sheet_is_clean() {
            return SkillRun::Miss;
        }
        self.smart.marks.push((Stage::SkillLookup, micros(t0)));
        let front = self.smart.ctx_app.clone();
        self.deed_begins(front.as_ref());
        // Навык исполняет код: экрана мозгу никто не показывал.
        self.smart.forget_screen();
        self.smart.saw.page = false;
        self.note_way(text, &hit.lines);
        let chunks: Vec<String> = hit.lines.iter().map(|l| format!("{l}\n")).collect();
        let sheet = hit.check.as_ref().and_then(|_| self.exec.sheet_in_focus());
        let began = self.exec.clock().now();
        let way = if hit.fresh {
            Replay::First
        } else {
            Replay::Known
        };
        let mut plan = self.run_way(chunks, way, cancel);
        self.deed_done(&plan);
        let result = verdict(&plan);
        // Все шаги вышли, а итога в окне нет: навык подвёл. Мозг сразу не зовётся, он сделал бы
        // дело второй раз поверх сделанного; хозяин слышит правду.
        // `None`: у способа нет проверки; `Some(None)`: итог не прочитать, выводов нет.
        let seen = hit
            .check
            .as_ref()
            .filter(|_| matches!(result, Verdict::Good) && !cancel.is_cancelled())
            .map(|c| self.exec.result_holds(c, sheet.as_ref()));
        let missing = seen == Some(Some(false));
        if !matches!(result, Verdict::Blocked) {
            let ok = matches!(result, Verdict::Good) && seen.is_none_or(|s| s == Some(true));
            plan.events.push(self.rung_event(Rung::Learned, began, ok));
        }
        match result {
            Verdict::Good if missing => {
                if let Some(b) = self.smart.book.as_mut() {
                    let _ = b.record_failure(&hit);
                }
                self.smart.last = None;
                RESULT_MISSING.clone_into(&mut plan.text);
                SkillRun::Done(plan)
            }
            // Ни удача, ни сбой: счёт способа не меняется.
            Verdict::Good if seen == Some(None) => {
                self.smart.last = Some((text.to_owned(), hit.app().to_owned()));
                RESULT_UNREAD.clone_into(&mut plan.text);
                SkillRun::Done(plan)
            }
            Verdict::Good => {
                self.skill_succeeded(&hit, text);
                self.note_replay(text, &plan);
                SkillRun::Done(plan)
            }
            Verdict::Blocked => SkillRun::Done(plan),
            // Хозяин остановил или занял окно: навык не виноват, и мозг дальше не зовём.
            Verdict::Bad if cancel.is_cancelled() || self.exec.owner_took_over() => {
                SkillRun::Done(plan)
            }
            Verdict::Bad => {
                if let Some(b) = self.smart.book.as_mut() {
                    let _ = b.record_failure(&hit);
                }
                self.smart.last = None;
                self.note_tried(text, &plan);
                SkillRun::Failed(plan)
            }
        }
    }

    /// Есть ли выученный навык для фразы (без исполнения). Нужен, чтобы не запускать мозг
    /// наперёд по фразе, которую знает код.
    pub fn skill_matches(&mut self, text: &str) -> bool {
        if self.smart.book.is_none() {
            return false;
        }
        self.smart.ctx_app = self.exec.foreground_app();
        self.known_hit(text).is_some() || self.exec.may_know_way(text)
    }

    /// Начинается ли так просьба, которую Альфред уже умеет целиком: её дослушивают, и мозг не нужен.
    pub fn skill_begins(&self, text: &str) -> bool {
        let longer = |known: &str| rest_after(known, text).is_some_and(|rest| !rest.is_empty());
        let book = self.smart.book.as_ref();
        book.is_some_and(|b| b.all_phrases().any(longer))
    }

    /// Начало просьбы `whole` мозг сделал, пока хозяин говорил, остаток это `plan`: способ составляют оба,
    /// от окна, с которого дело началось.
    pub fn learn_whole(&mut self, whole: &str, plan: &PlanReply) {
        let Some((from, mut all)) = self.smart.first.take() else {
            return;
        };
        all.join(plan.clone());
        let front = std::mem::replace(&mut self.smart.ctx_app, from);
        self.learn_done(false, whole, &all);
        self.smart.ctx_app = front;
    }

    /// Навык для фразы в программе впереди. Если он сам откроет другую и станет писать в её лист или
    /// поле, решает мозг: что там уже стоит, до открытия не видно.
    fn known_hit(&mut self, text: &str) -> Option<Hit> {
        let front = self.smart.app_key().to_owned();
        let hit = self.smart.book.as_mut()?.lookup(text, &front)?;
        (!writes_unseen(&hit, &front, self.parser.catalog())).then_some(hit)
    }

    /// Умение, освоенное на уроке в этой программе, если просьба ровно о нём.
    fn run_lesson(&mut self, text: &str, cancel: &CancelToken) -> SkillRun {
        let Some(lines) = self.exec.known_way(text) else {
            return SkillRun::Miss;
        };
        self.smart.forget_screen();
        self.smart.saw.page = false;
        let front = self.smart.ctx_app.clone();
        self.deed_begins(front.as_ref());
        let chunks: Vec<String> = lines.iter().map(|l| format!("{l}\n")).collect();
        let began = self.exec.clock().now();
        let mut plan = self.run_known(chunks, cancel);
        self.deed_done(&plan);
        let result = verdict(&plan);
        if !matches!(result, Verdict::Blocked) {
            let ok = matches!(result, Verdict::Good);
            plan.events.push(self.rung_event(Rung::Learned, began, ok));
        }
        match result {
            Verdict::Bad if !cancel.is_cancelled() && !self.exec.owner_took_over() => {
                self.note_tried(text, &plan);
                SkillRun::Failed(plan)
            }
            Verdict::Good => {
                self.note_replay(text, &plan);
                SkillRun::Done(plan)
            }
            _ => SkillRun::Done(plan),
        }
    }

    /// Способ сорвался: мозг в этом же ходу узнает, что уже сделано.
    fn note_tried(&mut self, text: &str, plan: &PlanReply) {
        self.smart.broken = (!plan.lines.is_empty()).then(|| text.to_owned());
        self.smart.tried = (!plan.lines.is_empty()).then(|| (text.to_owned(), tried_steps(plan)));
    }

    /// Доделывал ли мозг просьбу после сорвавшегося способа.
    pub(crate) fn only_tail(&self, text: &str) -> bool {
        self.smart.broken.as_deref() == Some(text)
    }

    fn skill_succeeded(&mut self, hit: &Hit, text: &str) {
        if let Some(b) = self.smart.book.as_mut() {
            let _ = b.record_success(hit, now_secs());
        }
        self.smart.last = Some((text.to_owned(), hit.app().to_owned()));
    }

    /// Можно ли хранить строки плана: текст в них сказал сам хозяин, а если мозг видел страницу
    /// браузера, то и имена. Имя с неё это сосед по переписке или чужая закладка, а не кнопка
    /// программы.
    pub(crate) fn may_keep(&self, phrase: &str, plan: &PlanReply) -> bool {
        in_owners_words(phrase, plan) && (!self.smart.saw.page || names_said(phrase, plan))
    }

    /// Выучить удачный план мозга для фразы. Учится только то, что исполнено целиком с
    /// доказательствами, обратимо, не требовало «да», не читало чужие тексты, не сочиняло
    /// свободный текст и кончилось само, а не вопросом хозяину и не рассказом ему. Контекст — программа, которая была впереди при сборке экрана; план,
    /// который сам открывает свою, годится при любом окне.
    pub fn learn_plan(&mut self, text: &str, plan: &PlanReply) -> Option<Learned> {
        if self.smart.book.is_none()
            || self.only_tail(text)
            || !plan_is_learnable(plan)
            || left_open(&plan.text)
            || wants_words(text) && !end_was_read(plan)
            || !self.may_keep(text, plan)
        {
            return None;
        }
        let lines: Vec<&str> = plan.lines.iter().map(AsRef::as_ref).collect();
        let (front, catalog) = (self.smart.app_key(), self.parser.catalog());
        let names = |app: &AppId| alfred_intent::names_app(text, app, catalog);
        let place = place_of(plan, text, front, names)?;
        let app = match place {
            Place::App(app) => app.as_str(),
            Place::Front | Place::Elsewhere => front,
        }
        .to_owned();
        let (read, now) = (end_was_read(plan), now_secs());
        let book = self.smart.book.as_mut()?;
        let learned = if matches!(place, Place::Front) {
            book.learn_read(text, &app, &lines, read, now)
        } else {
            book.learn_anywhere(text, &app, &lines, read, now)
        }
        .ok()?;
        self.smart.last = Some((text.to_owned(), app));
        Some(learned)
    }

    /// Команды хозяина про навыки: «забудь этот навык», «что ты умеешь в <программа>».
    pub(crate) fn skill_command(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        if self.smart.book.is_none() || !input.origin.speaks_for_owner() {
            return None;
        }
        let text = if is_forget_skill(input.text) {
            self.forget_last_skill()
        } else if is_forget_diary(input.text) {
            match self.forget_deeds(None) {
                _ if !self.leaves_clear() => {
                    "Заметки о программах стереть не получилось.".to_owned()
                }
                Some(0) => "Дневник опыта и так пуст.".to_owned(),
                Some(_) => "Стёр весь дневник опыта. Выученные навыки остались.".to_owned(),
                None => "Дневник опыта стереть не получилось.".to_owned(),
            }
        } else {
            let words = app_words_after_in(input.text)?;
            self.skills_in(&words)?
        };
        let turn = self.ids.turn();
        Some(TurnReply {
            text,
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        })
    }

    fn forget_last_skill(&mut self) -> String {
        let Some((phrase, app)) = self.smart.last.take() else {
            return "Я пока не выучил навыков, которые можно забыть.".to_owned();
        };
        let forgotten = self
            .smart
            .book
            .as_mut()
            .is_some_and(|b| b.forget_phrase(&phrase, &app).unwrap_or(false));
        // И подсказка из дневника вернула бы тот же путь.
        self.forget_deeds(Some((&app, &phrase)));
        if forgotten {
            format!("Забыл навык «{phrase}».")
        } else {
            "Этого навыка у меня уже нет.".to_owned()
        }
    }

    /// Программа по словам хозяина («блокноте», «этой программе»).
    pub(crate) fn app_by_words(&mut self, words: &str) -> Option<AppId> {
        if matches!(words, "этой программе" | "этом окне" | "этом приложении")
        {
            return self.exec.foreground_app();
        }
        if let Some(app) = self.parser.catalog().resolve(words) {
            return Some(app);
        }
        // Падежи каталог не знает: разбор «открой …» понимает их нечётко.
        match self.parser.parse(&format!("открой {words}"))?.kind {
            ActionKind::OpenApp { app } => Some(app),
            _ => None,
        }
    }

    /// `None`: такой программы нет, фразу разберёт мозг.
    fn skills_in(&mut self, words: &str) -> Option<String> {
        let app = self.app_by_words(words)?;
        let phrases = self
            .smart
            .book
            .as_ref()
            .map_or_else(Vec::new, |b| b.phrases_for(app.as_str(), 8));
        if phrases.is_empty() {
            return Some(format!(
                "В «{words}» я пока ничего не выучил, делаю через мозг."
            ));
        }
        let list: Vec<String> = phrases.iter().map(|p| format!("«{p}»")).collect();
        Some(format!("В «{words}» я выучил: {}.", list.join(", ")))
    }
}
