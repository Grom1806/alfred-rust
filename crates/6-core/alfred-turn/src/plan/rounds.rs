//! Дело по кругам: шаги, свежий экран, следующие шаги.
//!
//! План одним ответом хорош, пока мозг знает окно. В незнакомой программе имена новых кнопок
//! видны только после первых шагов, поэтому мозг пишет `look`, получает новый экран с итогами
//! сделанного и продолжает. Так же продолжается дело, если элемент не нашёлся.
//!
//! На сайте, который назвал хозяин, круги идут по своим правилам, см. [`super::walk`].
//!
//! Сами, без слова хозяина, круги идут только в обычных программах: в браузере, почте, банке и
//! переписке ([`Executor::capture_allowed`]) новый экран это новый чужой текст, и дело там
//! кончается первым планом. Прочитанная страница, отказ защиты и вопрос «да» тоже его кончают.
//!
//! [`Executor::capture_allowed`]: alfred_exec::Executor::capture_allowed

use std::borrow::Cow;
use std::fmt::Write as _;
use std::time::Duration;

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, EndedBy, FailReason, MouseDo, Origin, PdfOp, Proof, TurnEvent,
    WaitOp, WebAppOp,
};
use alfred_exec::{
    ASKS_FIRST, CancelToken, Clock, IntentLog, NICKNAME, NO_END, NO_SOURCE, NOT_PLAIN, NOT_WORDS,
    OnShot, SAVES_NOTHING, SENT_BEFORE, ScreenBuilt,
};

use super::answer::asks;
use super::debts::{Debts, SAVE_AS, saves_as};
use super::guards::Guards;
use super::pace::{Pace, Why};
use super::step::in_own_window;
use super::steps::{Heard, Steps};
use super::trail::{Trail, Walked};
use super::verdict::Verdict;
use super::{Flow, MAX_PLAN_ACTIONS, Run};
use crate::TurnEngine;
use crate::check::in_front_window;
use crate::provenance::{from_owner, own_words};
use crate::reply;

/// Перемен в файлах, сайтов и запусков программ за одно дело. Было двадцать пять вместе с чтением, и дело
/// из сорока файлов обрывалось посреди работы. «Верни» помнит их все ([`alfred_exec::UNDO_DEPTH`]).
const MAX_WORLD: usize = 100;
const _: () = assert!(MAX_WORLD <= alfred_exec::UNDO_DEPTH);
/// Документов за одно дело. Весь их текст для мозга ограничен, и на каждый остаётся около тысячи букв.
const MAX_PAPERS: usize = 24;
/// Кругов на сайте: каждый читает страницу целиком.
const SITE_ROUNDS: u32 = 7;
/// Итог первого шага сверх потолка одного ответа.
const OVER_LIMIT: &str =
    "not executed: too many steps in one reply; look at the screen and go on from this step";
/// То же, когда выбран потолок всего дела: круг остаётся, чтобы об этом сказать.
const WORLD_FULL: &str = "not executed: one request changes at most 100 things outside one window, and \
     they are used up; tell him with `say` what is done and what is left, he can ask to go on";
/// То же, когда документов больше, чем читается за одно дело.
const NOT_ALL_READ: &str = "not read: too many files for one request; answer by those that were read; \
     the owner will hear how many were not";
/// Итог набора, которому некуда лечь.
const NO_PLACE: &str = "not executed: the step to its window or field failed";
/// Итог набора, которого в поле не видно. «Не вышло» мозг понимал как «набери ещё раз».
const NOT_SEEN: &str =
    "sent, but the field does not show it: do NOT type it again, check the screen first";
/// Тот же набор ещё раз, а текст уже нашёлся.
const ALREADY_TYPED: &str = "done: this text is already in the field, it was not typed again";
/// Тот же набор ещё раз, а текста по-прежнему не видно.
const NOT_TWICE: &str = "not typed: this text was already sent and the field still does not show \
     it; if you see it on the screen, go on, if not, put the cursor in the field, then type it";
const NOT_DRAWN: &str = "failed: `draw` makes a picture, it does not save; to save the open text: \
     `write_file <name> > <folder> | [open]`, in a drawing program: `key ctrl+s`";
const READ_FIRST: &str = "failed: nothing made: `draw` never saw the text this is made from and must not make it up; \
     first `read_file <name>` (or `look` for a page), then in the next round `draw` again, what was read goes with it";
const WRITE_IT: &str = "failed: the program in front saves its own kind of file only; for a plain \
     text file write its words yourself: `write_file <name> > <folder> | <text>`";
const DRAW_IT: &str = "failed: nothing written: a document or a table is not plain text; `draw` makes it and \
     saves it when its words name the file and the folder; one that is saved already is there, never save it twice";
const MAKE_FOLDER: &str = "failed: nothing moved: by this word alone it would go into his Pictures library, not \
     into a folder of this name. If he wants a folder of his own: `create_folder <name> > <the folder his files \
     are in>`, then this line again with `<that folder>/<name>`; if he means the library, say `pictures`";
/// Команды, которой у программы нет: «нет такой кнопки» о ней ничего не говорит.
const NO_COMMAND: &str = "failed: this program has no such command, nothing done; its own ones are \
     in the screen block, any program has save, undo, redo, copy, paste, cut, find, select_all; to \
     save the open text under a name or into a folder: `write_file <name> > <folder> | [open]`";
const GO_TO_END: &str = "failed: the whole text cannot be read here, nothing is written; go there \
     by a key: `key ctrl+end`, then `type \\n<text>`, and `look` at it";
/// Сколько раз за дело взгляд может вернуть его мозгу.
const MAX_RETURNS: u8 = 2;
/// Итог дела, где на экране не то, что должны были дать шаги, и поправка не помогла.
/// Сделанное может стоять в другом месте или под другим именем: сначала найти его, а не делать второе.
pub(super) const WRONG: &str = "not right: a second look at the window says the result is not what \
     the request needs; first find what your steps have already made and change that, do not make \
     it a second time; check the values and states, put right only what is wrong, by another way \
     than before";
/// Итог дела, где просимого на экране нет.
pub(super) const UNFINISHED: &str =
    "not finished: the screen still lacks a part of the request, do only that part";
/// Итог `wait`, который кончился раньше срока.
const READY: &str =
    "ended early: the window has changed and stands still; if it is not ready yet, `wait` again";
/// Память о таком не знает. 24.12 мозг на этом спросил хозяина о расписании, а оно лежало файлом.
const NOT_REMEMBERED: &str = "failed: memory has nothing about it; such things often lie in a file: \
     `read_file` the one its answer names, or `find_file <one main word>`, before you ask the owner";
/// Итог `look`, когда впереди личное окно хозяина.
const HIDDEN: &str = "not shown: the window in front is private to the owner; \
     bring your program to the front with open, or tell the owner what is missing";
/// Итог `look image` в окне, снимок которого мозгу не отдают.
const NO_PICTURE: &str =
    "no picture of this window is given, its text and buttons are below instead";
/// Щелчок по голому месту страницы: имени у него нет, и что там, проверить нечем.
const NAMELESS_PLACE: &str = "not executed: on a page only what has a number on the picture or a name \
     is pressed, a bare place is not: take its number or `press <name>`; not in view: `scroll down` \
     and `look image`";
/// Двойной щелчок, правая кнопка и протяжка по снимку папки или консоли.
const NOT_BY_MOUSE: &str = "not executed: by the picture of a folder or a console the mouse only \
     clicks, hovers and scrolls: `open <name>` opens a file or folder, move, copy, rename and delete \
     have their own lines";
/// Мозг взялся за кнопку согласия в окне другого ИИ.
const HIS_CONSENT: &str = "not executed: this button gives another AI permission, only the owner \
     presses it; tell him in one phrase what it asks for and that he can say «нажми <its name>»";
/// Итог `read` на странице хозяина.
const PAGE_BELOW: &str = "the text of the page in front is below, answer from it; only names below mean that the page has changed: write `read` again";
/// `look` со словами на странице, текста которой мозг ещё не просил: по словам он искал его шесть
/// кругов подряд и не нашёл (проба 25.12).
const ONLY_NAMES: &str =
    "only names of buttons and links are below; the text of the page in front comes by `read`";
/// То же, когда хозяин о странице не спрашивал.
const NOT_ASKED: &str = "not executed: the owner did not ask about this page, its text is not given; go on by the names on the screen";
/// Мозг ещё не видел чужого текста.
pub(super) const BEFORE_TEXT: Origin = Origin::Model {
    foreign_seen: false,
};
/// Строка того же ответа, которой пришлось пропустить текст вперёд.
const NOT_YET: &str =
    "not executed yet: the text you asked for had to come first; write this line again now";
/// Ответ мозга оборван на последнем шаге: что стояло дальше, не исполнено. Свои строки мозг помнит и без
/// этих слов считал бы их сделанными (25.12).
const CUT: &str = "Your last answer was cut at the last step above: the lines after it, if you wrote \
     any, were not executed. Write again those still needed.\n";
/// `read` ещё раз там, где страница закрыта.
const PAGE_SHUT: &str = "not executed: this page is closed to you and the owner has heard why; do the rest of the request";
/// `read` в документе: текст лежит на следующем экране.
const DOCUMENT_BELOW: &str = "the text of the document in front is below, answer from it";
/// `read`, когда впереди ни страницы, ни документа. 25.12 мозг просил так папку, а «нет такой кнопки в
/// окне» ничего ему не подсказало.
const NOTHING_TO_READ: &str = "not executed: neither a web page nor a document is in front; a tab of \
     his browser: `focus` the browser, then `read`; a folder or a file: `open_folder`, `find_file` or \
     `read_file <name>`; any other window: `look`";
/// Вопрос интернету держался на словах с экрана.
const STARVED: &str = "not executed: words that are only on the screen do not go to the internet, \
     and without them there is no question left; the answer may be right here: `read` the page or \
     `look`; or ask it again in general words";
/// Кругов вслепую за одно дело: файлы и напоминания делаются и тогда, когда впереди личное окно.
const MAX_BLIND: u8 = 8;
/// Перед последним ответом: мозг успевает договорить.
const LAST_REPLY: &str =
    "This is your last reply for this request: finish it, or `say` what is left.\n";
/// Шаги трёх кругов подряд ничего не дали.
const NOTHING_HELPS: &str = "Your last steps changed nothing and found nothing, no more of them will \
    run. This is your last reply: `say` in one sentence what you looked for or tried and what you need \
    from him, then `done`.\n";
/// Дело второй раз прошло то же самое.
const BEEN_HERE: &str = "You did exactly these steps on this very screen before and came back to \
     it. If the program is busy, `wait`; if this is the next item of a list, go on; otherwise take \
     another way or `say` what is in the way.\n";
/// Шаги прошли, а экран для мозга прежний: «done» значит только, что нажатие принято.
const NO_TRACE: &str = "The names and states below are the same as before your last steps. That is \
     normal after typing or drawing; if a button had to open or switch something, it did not work, \
     take another way.\n";
/// Тот же промах второй раз подряд.
const MISSED_AGAIN: &str = "; the same line failed twice: do not write it again, take another way \
     or `say` what is in the way";
/// Столько раз подряд одна и та же строка может не выйти.
const MAX_MISSES: u8 = 3;
/// Вкладки с такими словами нет: названия открытых, кроме личных, приходят следом ответом руки.
const NO_TAB: &str = "failed: no open tab has all these words in its title, nothing done; if the open \
     ones are listed, take the one he means by its title, else try one sure word of his; none fits: \
     `say` so now, reading the page in front will not find it, or open the page anew";
/// Окно не снять: «нет такой кнопки» о снимке ничего не говорило.
const NO_IMAGE: &str = "failed: no picture of this window now: it is busy, private or has a password \
     field; go on by the names and keys, or `wait 2` and `look image` again";
/// Щелчок, после которого окно прежнее: клетка была уже выбрана или место не то.
const SAME_WINDOW: &str = "done, but the window shows no change: fine if this place was already \
     active, else take a better point by the new picture";
/// Мышь отработала, а окно прежнее: «может, и случилось» мозг понимал как «сделано».
const NO_ANSWER: &str = "the mouse did it, but the window shows no change: look at the picture; if \
     nothing came of it, take a better point or another way, not the same line again";

/// Команда ушла клавишами, и никто ещё не смотрел, что из неё вышло. «Проверь экран» заставляло мозг
/// сохранять второй раз, а «окно не изменилось» открывать вторую вкладку.
const COMMAND_SENT: &str = "the keys of this command went to the program; nobody has looked yet \
     what came of it, the fresh screen tells: do not send it again unless that screen lacks what \
     the command shows; `save` shows nothing, take it as done";

/// По чему мозг работает в этом деле.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// По именам и словам на экране.
    #[default]
    Words,
    /// По картинке: у программы нет имён, и что вышло, видно только на снимке. Каждый следующий круг
    /// мозг получает его сам, без отдельной просьбы и лишнего круга.
    Picture,
}

/// Что сделано за прошлые круги одного дела.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default)]
pub struct Rounds {
    /// Начатых кругов.
    round: u32,
    /// Действий всего.
    total: usize,
    /// Из них перемен вне окна впереди (файлы, сайты, запуск программ): потолок один на всё дело.
    world: usize,
    /// Прочитанных документов.
    papers: usize,
    /// Мозг уже знает, что один из этих потолков выбран.
    told_full: bool,
    /// Шаги с итогами.
    steps: Steps,
    /// Последний не вышедший шаг и сколько раз подряд он не вышел.
    missed: (Box<str>, u8),
    /// Пределы дела.
    pace: Pace,
    /// Пройденные круги.
    trail: Trail,
    /// Хозяину пора услышать, что дело ещё идёт.
    slow: bool,
    /// Шаги, которые пропали.
    pub(super) debts: Debts,
    /// Настоящие названия программ: появляются после первого незнакомого имени.
    pub(super) names: Box<str>,
    /// Сколько раз взгляд возвращал дело мозгу.
    returned: u8,
    /// Что искать на следующем экране (слова после `look`).
    about: Box<str>,
    /// Мозг в этом деле сам просил экран: открытый документ ему дальше виден.
    looked: bool,
    /// По словам или по картинке.
    sight: Sight,
    /// Мозгу для ответа нужен текст страницы впереди: он придёт следующим экраном.
    reads: bool,
    /// Её текст мозгу не дали, и причину хозяин слышал.
    page_shut: bool,
    /// Прочитав страницу, мозг один раз уже просил показать окно ещё.
    looked_off: bool,
    /// Прошлый ответ мозга не дослушан.
    cut: bool,
    /// Дела, которые мозг написал до попрошенного текста, а код отложил: повтор тоже не из текста.
    held: Vec<ActionKind>,
    /// Круг, чей последний шаг в окне сорвался или итог не принят (0 - нет такого): мозгу покажут
    /// снимок окна.
    stumbled: u32,
    /// Шаги без сдвига, повторы, неясные исходы.
    guards: Guards,
    /// Шаги, которые остались без проверки.
    verdict: Verdict,
    /// Круг, который последним ввёл или выбрал просимое, и с тех пор ничего не срывалось (0 - нет
    /// такого): похоже, что дело кончено.
    filled: u32,
    /// Круг, который идёт вслепую: окно впереди личное, мозгу показаны только итоги шагов.
    blind: u32,
    /// Сколько кругов дела уже шло вслепую.
    blinds: u8,
    /// Сколько действий было в деле, когда ожидание кончилось раньше срока.
    hurried: Option<usize>,
    /// Дело на сайте.
    pub(super) walk: super::walk::Walk,
    /// Круг, в котором мозгу вернули вопрос интернету, оставшийся без слов с экрана (0 - нет такого).
    starved: u32,
    /// Просьба мозга рассказать с картиной.
    pub(super) show: super::show::Asked,
    /// Удавшиеся шаги, о которых хозяину не сказано.
    pub(super) hush: super::hush::Hush,
    /// Какое умение кода выбрал мозг.
    pub(super) own: super::own::Own,
    /// Начал ли мозг беседу.
    pub(super) talk: super::talk::Begun,
    /// Вопрос хозяину, на котором дело остановилось.
    pub(super) question: super::question::Question,
    /// Что ответили руки.
    pub(super) answers: super::answer::Answers,
    /// Чем мозг обещал доказать «готово».
    pub(super) needs: super::need::Needs,
    /// Спрашивали ли мозг, всё ли сделано.
    pub(super) doubt: super::doubt::Doubt,
}

impl Rounds {
    /// Начать круг; `seen` это накопленный текст экранов дела, `shot` отпечаток снимка, который
    /// ушёл мозгу с последним из них, `now` часы движка.
    pub(super) fn begin(&mut self, seen: &str, shot: Option<u64>, now: Duration) {
        self.round += 1;
        if self.round == 1 {
            self.needs.start(seen);
        }
        self.verdict.new_round();
        self.answers.new_round();
        self.about = Box::default();
        self.reads = false;
        self.cut = false;
        self.steps.new_round();
        self.debts.new_round();
        self.paper_seen();
        self.walk.rounds += u32::from(self.on_site());
        self.slow = self.pace.begin(self.round, now);
        let stalled = self.guards.begin(seen, shot);
        if stalled {
            self.pace.close_at(self.round, Why::Circle);
        }
    }

    /// Дело стоит: шагов больше не будет, мозг договаривает словами.
    pub(super) const fn stalled(&self) -> bool {
        self.guards.stalled()
    }

    /// Круг кончился: не прошло ли дело то же самое в третий раз.
    pub(super) fn close(&mut self) {
        let screen = self.guards.screen();
        let steps = self.steps.of_round();
        if self.trail.close(screen, steps, &self.about) == Walked::Circle {
            self.pace.close_at(self.round + 1, Why::Circle);
        }
    }

    /// Мозг попросил подождать программу, и ожидание `line` заняло `time`; `early`: окно было
    /// готово раньше срока.
    fn waited(&mut self, line: &str, time: Duration, early: bool) {
        self.pace.waits(time);
        self.guards.waits();
        self.hurried = early.then_some(self.total);
        if early {
            self.note(line, READY);
        }
    }

    /// Ввёл ли круг что-то (`None`: мозг только смотрел) и сорвалось ли в нём хоть что-нибудь.
    /// Истина: похоже, что дело кончено.
    pub(super) fn ripens(&mut self, filled: Option<bool>, failed: bool) -> bool {
        if failed || filled == Some(false) {
            self.filled = 0;
        } else if filled.is_some() {
            self.filled = self.round;
        }
        self.filled > 0
    }

    /// Прошлое ожидание кончилось раньше срока, а мозг, ничего не сделав, ждёт ещё.
    fn waits_again(&self) -> bool {
        self.hurried == Some(self.total)
    }

    /// Дело идёт уже долго, а хозяин об этом ещё не слышал.
    pub(super) const fn is_slow(&self) -> bool {
        self.slow
    }

    /// Программа, которую мозг открыл в этом деле.
    pub(super) const fn place(&self) -> Option<&alfred_domain::AppId> {
        self.guards.place()
    }

    pub(super) const fn verdict(&mut self) -> &mut Verdict {
        &mut self.verdict
    }

    /// Дело стоит сверить с просьбой: шло больше одного круга или в нём несколько шагов.
    pub(super) fn is_long(&self) -> bool {
        self.round >= 2 || self.verdict.is_long()
    }

    /// Шаг, который не стоит исполнять, и причина для мозга; записывается в итоги.
    pub(super) fn blocked(&mut self, kind: &ActionKind, line: &str) -> bool {
        let Some(why) = self.guards.blocked(kind, line) else {
            return false;
        };
        self.note(line, why);
        true
    }

    /// Который это круг.
    pub(super) const fn number(&self) -> u32 {
        self.round
    }

    /// Мог ли на ответ мозга повлиять чужой текст, который вернула рука.
    pub(super) const fn after_foreign(&self) -> bool {
        self.answers.after_foreign(self.round)
    }

    /// Слова к итогу последнего шага этого круга.
    pub(super) fn answer(&mut self, heard: Option<Heard>) {
        self.steps.answer(heard);
    }

    /// Слова после `look`; пусто - нужен весь экран.
    pub(crate) fn about(&self) -> &str {
        &self.about
    }

    pub(crate) const fn looked(&self) -> bool {
        self.looked
    }

    /// Следующий экран это текст страницы впереди.
    pub(crate) const fn reads(&self) -> bool {
        self.reads
    }

    /// Повторяет ли мозг дело, отложенное ради текста.
    pub(super) fn holds(&self, kind: &ActionKind) -> bool {
        self.held.contains(kind)
    }

    /// Страница впереди закрыта, хозяину сказано почему.
    pub(super) const fn page_shut(&mut self) {
        self.page_shut = true;
    }

    /// Показать мозгу текст страницы впереди.
    pub(super) const fn reads_page(&mut self) {
        self.reads = true;
        self.answers.reads();
    }

    /// Сделано ли что-нибудь после прочитанной страницы: тогда и смотрят не на неё.
    pub(crate) const fn acted(&self) -> bool {
        self.answers.acted()
    }

    /// Следующий круг мозг идёт по одним итогам шагов, экрана он не увидит.
    pub(crate) const fn goes_blind(&self) -> bool {
        self.blind > self.round
    }

    pub(crate) const fn stumbled(&self) -> bool {
        self.stumbled > 0 && self.stumbled == self.round
    }

    /// Мозг в этом деле смотрел на снимок или работал по нему мышью.
    pub(crate) const fn by_eye(&self) -> bool {
        matches!(self.sight, Sight::Picture)
    }

    /// Мозг не видел окна впереди: до открытия своей программы в этом круге нельзя ничего.
    pub(super) const fn blind(&self) -> bool {
        self.blind > 0 && self.blind == self.round
    }

    /// Следующий круг вслепую, если их ещё не слишком много.
    fn go_blind(&mut self) -> bool {
        let allowed = !self.is_last() && self.blinds < MAX_BLIND;
        if allowed {
            self.blinds += 1;
            self.blind = self.round + 1;
        }
        allowed
    }

    pub(super) const fn is_first(&self) -> bool {
        self.round <= 1
    }

    pub(super) fn is_last(&self) -> bool {
        self.ends_at(self.round)
    }

    fn ends_at(&self, round: u32) -> bool {
        let more = round.saturating_sub(self.round);
        self.pace.closed(round).is_some()
            || self.on_site() && self.walk.rounds + more >= SITE_ROUNDS
    }

    /// Что услышит хозяин, когда дело упёрлось в предел.
    fn why_stopped(&self) -> &'static str {
        if self.on_site() {
            self.too_long()
        } else if self.pace.closed(self.round) == Some(Why::Circle) {
            reply::IN_CIRCLE
        } else {
            reply::TOO_LONG
        }
    }

    /// Взгляд недоволен итогом: продолжать ли. Проверяющий тоже ошибается, поэтому не больше
    /// [`MAX_RETURNS`] раз за дело.
    pub(super) fn go_on(&mut self, allowed: bool, why: &str, heard: Option<Heard>) -> bool {
        if !allowed || self.returned >= MAX_RETURNS || self.is_last() {
            return false;
        }
        self.returned += 1;
        self.verdict.verified();
        self.steps.push("done", why, heard);
        // Чего не хватает, видно на окне: снимок уходит сразу, а не после отдельной просьбы мозга.
        self.stumbled = self.round;
        true
    }

    /// Мозг сам посмотрит, что дали его шаги; `picture`: слов для этого мало, нужен и снимок.
    pub(super) fn shows_itself(&mut self, picture: bool) {
        self.verdict.settle();
        if picture {
            self.stumbled = self.round;
        }
    }

    pub(super) fn note(&mut self, line: &str, result: &str) {
        self.steps.push(line, result, None);
    }

    pub(super) fn note_heard(&mut self, line: &str, result: &str, heard: Option<Heard>) {
        self.steps.push(line, result, heard);
    }

    /// Слова из окна, которые мозг прочитает в итогах прошлого круга.
    pub(super) fn heard(&self) -> String {
        self.steps.heard()
    }

    /// Чужое, дописанное к экранам дела после [`Self::begin`]: новым экраном оно не считается.
    pub(super) const fn read_up_to(&mut self, seen: usize) {
        self.guards.read_up_to(seen);
    }

    /// Строка не вышла: сколько раз подряд это уже случилось.
    fn miss(&mut self, line: &str) -> u8 {
        if *self.missed.0 != *line {
            self.missed = (line.into(), 0);
        }
        self.missed.1 = self.missed.1.saturating_add(1);
        self.missed.1
    }

    /// Что мозгу знать до шагов: последний ли это ответ и не ходит ли дело по кругу. В сами
    /// [`Self::steps_block`] это не входит: они хранятся и для «продолжай».
    fn advice(&self, next: &str) -> &'static str {
        if self.guards.stalls(next) {
            NOTHING_HELPS
        } else if self.ends_at(self.round + 1) {
            LAST_REPLY
        } else if self.trail.came_back() {
            BEEN_HERE
        } else {
            ""
        }
    }

    /// Итоги ложатся перед экраном следующего круга; мозгам, которым подписи показывать нельзя,
    /// только их число.
    pub(crate) fn preface(&self, screen: &mut ScreenBuilt) {
        let next = crate::smart::as_seen(&screen.full);
        let advice = self.advice(&next);
        // Где имён нет, слова на экране не меняются никогда: о сделанном говорит снимок.
        let words = !(self.by_eye() && screen.image.is_some());
        // Рядом с вопросом, всё ли сделано, «не сработало, зайди иначе» велело бы переделать сделанное.
        let trace = if words && !self.asks() && self.guards.no_trace(&next) {
            NO_TRACE
        } else {
            ""
        };
        let cut = if self.cut { CUT } else { "" };
        let full = format!("{advice}{}{cut}{trace}", self.block(true));
        let redacted = format!("{advice}Steps so far: {}\n", self.steps.len());
        screen.full.insert_str(0, &full);
        screen.redacted.insert_str(0, &redacted);
    }

    /// Итоги шагов для записи на диск и для замера: без слов из окна.
    #[must_use]
    pub fn steps_block(&self) -> String {
        self.block(false)
    }

    /// Итоги шагов; строки могут нести подписи с экрана, поэтому это часть экрана.
    fn block(&self, heard: bool) -> String {
        let mut s = String::from("Steps so far:\n");
        self.steps.write(&mut s, heard);
        if !self.names.is_empty() {
            let _ = writeln!(s, "Installed programs: {}", self.names);
        }
        s
    }
}

/// Дело в стороне от окон: страница, которую мозг попросил прочитать, останется впереди.
fn aside(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::SetSetting(_)
        | ActionKind::Timer { .. }
        | ActionKind::Timers { .. }
        | ActionKind::Remind { .. }
        | ActionKind::RemindAt { .. }
        | ActionKind::Remember { .. }
        | ActionKind::Wait { .. }
        | ActionKind::OwnPlayer { .. } => true,
        ActionKind::OpenFile { .. } | ActionKind::Pdf { .. } => false,
        _ => by_name(kind),
    }
}

/// Меняет ли шаг что-то вне окна впереди.
fn changes_world(kind: &ActionKind) -> bool {
    !in_own_window(kind) && !asks(kind, None)
}

/// Чтение документа.
fn reads_paper(kind: &ActionKind) -> bool {
    matches!(kind, ActionKind::Pdf { op } if matches!(**op, PdfOp::Read { .. }))
}

/// Не в счёт потолка одного ответа: чтение и раскладка файлов по местам. На девятом файле ответ мозга
/// обрывался, и хозяин ждал лишний круг (проба 25.12). На всё дело их не больше [`MAX_WORLD`], и «верни»
/// возвращает все.
fn is_light(kind: &ActionKind) -> bool {
    asks(kind, None)
        || matches!(
            kind,
            ActionKind::MoveFile { .. }
                | ActionKind::CopyFile { .. }
                | ActionKind::RenameFile { .. }
        )
}

impl Run<'_> {
    /// Ждёт ли дело текста, который мозг в этом ответе уже попросил: второе чтение или шаг, после
    /// которого впереди была бы уже не та страница.
    pub(super) fn text_first(&self, kind: &ActionKind) -> bool {
        let mut rounds = self.rounds.iter();
        // Документ страницы впереди не меняет: мозг получит то и другое одним кругом.
        let paper = rounds.any(|r| r.on_site() && r.on_pdf() && !r.reads());
        self.before_text.is_some()
            && (matches!(kind, ActionKind::LookImage)
                || matches!(kind, ActionKind::ReadPage) && !paper
                || self.page_ahead && !aside(kind))
    }

    /// Дело идёт дальше, а ответ мозга оборван, и `left` из него не исполнено: следующим кругом он об
    /// этом узнаёт. После `look` мозг обычно ничего не пишет, а после сорванного шага остальное могло ещё
    /// не дойти.
    pub(super) fn cut_short(&mut self, left: &[Box<str>]) {
        let steps = |line: &str| !matches!(line.trim(), "" | "done");
        let cut = !self.by_look || left.iter().any(|line| steps(line));
        if let Some(r) = self.rounds.as_mut() {
            r.cut = cut;
            r.debts.stood_beside(self.lines.iter().chain(left));
        }
    }

    /// Действий за всё дело.
    pub(super) fn total(&self) -> usize {
        self.rounds.as_ref().map_or(self.actions, |r| r.total)
    }

    /// Обычный потолок выбран: на один ответ мозга, а вне окна впереди на всё дело.
    pub(super) fn full(&self, kind: &ActionKind) -> bool {
        // Чтение ничего не меняет: десять документов мозг просит одним ответом.
        let light = self.rounds.is_some() && is_light(kind);
        self.actions - self.light >= MAX_PLAN_ACTIONS && !light || self.world_full(kind)
    }

    /// Документов или перемен вне окна впереди за всё дело уже столько, сколько можно.
    fn world_full(&self, kind: &ActionKind) -> bool {
        let full = |r: &Rounds| match kind {
            _ if reads_paper(kind) => r.papers >= MAX_PAPERS,
            _ => changes_world(kind) && r.world >= MAX_WORLD,
        };
        self.rounds.as_ref().is_some_and(|r| full(r))
    }

    /// Дело дальше не идёт: хозяин слышит почему.
    fn say_stopped(&mut self) {
        let why = self
            .rounds
            .as_ref()
            .map_or(reply::TOO_LONG, |r| r.why_stopped());
        self.say(why);
    }

    /// До части документов дело не дошло, или файл не дался, а мозг о нём промолчал: ответ
    /// по прочитанным не должен звучать как ответ по всем.
    pub(super) fn tell_unread(&mut self) {
        let left = self.rounds.as_ref().and_then(|r| r.unread());
        if let Some((read, all)) = left {
            self.say(&reply::not_all_read(read, all));
        }
        let hushed = self.rounds.as_ref().map(|r| r.hushed(&self.text));
        if let Some(names) = hushed.filter(|names| !names.is_empty()) {
            let told = reply::would_not_read(&names);
            self.say(&told);
        }
    }

    pub(super) fn count(&mut self, kind: &ActionKind) {
        self.actions += 1;
        if let Some(r) = self.rounds.as_mut() {
            self.light += usize::from(is_light(kind));
            r.total += 1;
            r.world += usize::from(changes_world(kind));
            r.papers += usize::from(reads_paper(kind));
        }
    }
}

/// Действие внутри программы или её запуск: только такое имеет смысл искать на новом экране.
/// Файл и сайт по другому имени это уже догадка.
fn in_program(kind: &ActionKind) -> bool {
    in_front_window(kind)
        || matches!(
            kind,
            ActionKind::OpenApp { .. }
                | ActionKind::Press { .. }
                | ActionKind::MenuSelect { .. }
                | ActionKind::SetValue { .. }
                | ActionKind::Toggle { .. }
                | ActionKind::Select { .. }
                | ActionKind::Expand { .. }
                | ActionKind::Scroll { .. }
                | ActionKind::ClickPoint { .. }
                | ActionKind::ClickNumber { .. }
                | ActionKind::Drag { .. }
                | ActionKind::ReadValue { .. }
                | ActionKind::AppCommand { .. }
        )
}

/// Действие в окне программы, своей или названной: его итог виден на снимке.
pub(super) fn in_a_window(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::OpenApp { .. } => false,
        ActionKind::AppCommand { .. } => true,
        _ => in_program(kind) || in_own_window(kind),
    }
}

/// Показал ли последний шаг этого круга своё действие: после нажатий и клавиш его ещё ждут.
fn step_showed(run: &Run<'_>) -> bool {
    let last = run.events.iter().rev().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    });
    matches!(last, Some(ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence })
        if !matches!(evidence.proof, Proof::Invoked | Proof::Dispatched | Proof::Typed | Proof::KeysSent))
}

/// Место выбрано по картинке, а не по имени.
const fn by_picture(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::ClickPoint { .. } | ActionKind::ClickNumber { .. } | ActionKind::Mouse { .. }
    )
}

/// Дело, где вещь названа именем, а не видна на экране: файл, папка, напоминание, память. Не нашлось
/// или подошло несколько: мозг называет её точнее или спрашивает хозяина.
fn by_name(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::FindFile { .. }
        | ActionKind::OpenFile { .. }
        | ActionKind::CopyFile { .. }
        | ActionKind::MoveFile { .. }
        | ActionKind::RenameFile { .. }
        | ActionKind::DeleteFile { .. }
        | ActionKind::RestoreFile { .. }
        | ActionKind::CreateFolder { .. }
        | ActionKind::SortFiles { .. }
        | ActionKind::EachFile { .. }
        | ActionKind::AskFolder { .. }
        | ActionKind::WriteFile { .. }
        | ActionKind::Pdf { .. }
        | ActionKind::Recall { .. } => true,
        ActionKind::Wait { op } => matches!(**op, WaitOp::Cancel(_)),
        _ => false,
    }
}

/// Имя или слова не подошли: ни одного места или несколько. `None`: дело не в них.
fn misnamed(kind: &ActionKind, outcome: &ActionOutcome) -> Option<Cow<'static, str>> {
    // Сам открытый текст или строки с местами идут следом ответом руки.
    let edit = matches!(kind, ActionKind::EditText { .. });
    if !edit && !by_name(kind) {
        return None;
    }
    Some(match outcome {
        ActionOutcome::Failed(FailReason::NotFound) => Cow::Borrowed(match kind {
            ActionKind::Recall { .. } => NOT_REMEMBERED,
            _ if edit => {
                "failed: no such words in the open text, nothing changed; take them from the text itself"
            }
            _ => {
                "failed: nothing is found by this name; if its answer names other files, look among them; else try other words or another folder, or tell the owner"
            }
        }),
        ActionOutcome::Ambiguous { .. } if edit => Cow::Borrowed(
            "failed: these words stand in several places, nothing changed; write the line again with the `#N` he means, or ask him which",
        ),
        ActionOutcome::Ambiguous { candidates }
            if matches!(kind, ActionKind::DeleteFile { .. }) =>
        {
            Cow::Owned(format!(
                "failed: {candidates} match, nothing done; if his words tell which of them, write the line again with its whole name, else ask him which, naming them"
            ))
        }
        ActionOutcome::Ambiguous { candidates } => Cow::Owned(format!(
            "failed: {candidates} match, nothing done; take the one the owner means and write the line again with its whole place, or ask him which"
        )),
        _ => return None,
    })
}

/// Искал ли мозг в окне «Сохранить как».
fn wants_save_as(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::Press { target, .. } => saves_as(target.as_str()),
        ActionKind::MenuSelect { path, .. } => saves_as(path.as_str()),
        _ => false,
    }
}

/// Итог шага словами для мозга: что случилось и чего теперь ждать от окна.
fn result(kind: &ActionKind, outcome: &ActionOutcome) -> Cow<'static, str> {
    if let Some(told) = misnamed(kind, outcome) {
        return told;
    }
    let by_picture = by_picture(kind);
    let typing = matches!(
        kind,
        ActionKind::TypeText { .. } | ActionKind::EditText { .. }
    );
    Cow::Borrowed(match outcome {
        ActionOutcome::AlreadyDone { .. } if typing => ALREADY_TYPED,
        ActionOutcome::Unknown if typing => NOT_SEEN,
        ActionOutcome::Unknown if matches!(kind, ActionKind::Mouse { .. }) => NO_ANSWER,
        ActionOutcome::Unknown if matches!(kind, ActionKind::AppCommand { .. }) => COMMAND_SENT,
        ActionOutcome::Done { evidence }
            if evidence.proof == Proof::KeysSent
                && matches!(kind, ActionKind::AppCommand { .. }) =>
        {
            COMMAND_SENT
        }
        ActionOutcome::Done { evidence }
            if evidence.proof == Proof::Dispatched
                && matches!(kind, ActionKind::Mouse { act } if act.act == MouseDo::Click) =>
        {
            SAME_WINDOW
        }
        // Иначе мозг примет чужой старый документ за новый лист.
        ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence }
            if matches!(kind, ActionKind::OpenApp { .. })
                && (evidence.proof == Proof::Shown
                    || matches!(outcome, ActionOutcome::AlreadyDone { .. })) =>
        {
            "done: it was already open, this is its existing window, maybe with the owner's document, not a new one"
        }
        ActionOutcome::Done { evidence }
            if matches!(kind, ActionKind::OpenApp { .. })
                && evidence.proof == Proof::DialogOpened =>
        {
            "done, but instead of its usual window the program shows a message or a question: read it first"
        }
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Focused => {
            "done: the cursor is in this text field, its text is untouched; in a document the cursor stays where it was, move it with keys"
        }
        ActionOutcome::Done { evidence } if evidence.proof == Proof::PartBack => {
            "done in part: some of it is back as it was, but another step of the same request does not undo by itself and stays: tell the owner what stays"
        }
        o if o.is_success() => "done",
        ActionOutcome::Failed(why) => match why {
            FailReason::NotFound if by_picture => {
                "failed: nothing pressed, the picture is outdated or this place has no readable name; if you see on the picture what it is, say it: `click #N <what>` or `click <x> <y> <what>`; else try a key or another control, or `say` which button is needed and ask the owner to press it"
            }
            FailReason::NotFound if matches!(kind, ActionKind::LookImage) => NO_IMAGE,
            FailReason::NotFound if matches!(kind, ActionKind::ReadPage) => NOTHING_TO_READ,
            FailReason::NotFound if matches!(kind, ActionKind::WebTab { .. }) => NO_TAB,
            FailReason::NotFound if wants_save_as(kind) => SAVE_AS,
            FailReason::NotFound if matches!(kind, ActionKind::AppCommand { .. }) => NO_COMMAND,
            FailReason::NotFound => {
                "failed: not found, no such control in the window, nothing pressed; take the closest one from the list of what is there, or tell him it is not there"
            }
            FailReason::StillStarting => "still starting",
            FailReason::Timeout => "failed: the window did not change in time, check the screen",
            FailReason::NotRunning => "failed: the program is not running",
            FailReason::NotInstalled => {
                "failed: there is no such program; a folder: `open_folder <name>`, a file: `open_file <name>`"
            }
            FailReason::WrongTarget { .. } => "failed: another program opened",
            FailReason::WaitingForOwner => {
                "failed: the program is asking the owner a question, leave it to the owner"
            }
            FailReason::LaunchFailed { detail } if detail == SENT_BEFORE => NOT_TWICE,
            FailReason::LaunchFailed { detail } if detail == SAVES_NOTHING => NOT_DRAWN,
            FailReason::LaunchFailed { detail } if detail == NO_SOURCE => READ_FIRST,
            FailReason::LaunchFailed { detail } if detail == NOT_PLAIN => WRITE_IT,
            FailReason::LaunchFailed { detail } if detail == NOT_WORDS => DRAW_IT,
            FailReason::LaunchFailed { detail } if detail == NICKNAME => MAKE_FOLDER,
            FailReason::LaunchFailed { detail } if detail == NO_END => GO_TO_END,
            FailReason::LaunchFailed { detail } if detail == ASKS_FIRST => {
                "failed: this program is already running and waits for an answer in the window in front; answer it or close it (its button or `key escape`), then `open` the program again"
            }
            FailReason::LaunchFailed { detail } => {
                return Cow::Owned(format!("failed: {detail}"));
            }
        },
        ActionOutcome::Ambiguous { candidates } if matches!(kind, ActionKind::WebTab { .. }) => {
            return Cow::Owned(format!(
                "failed: {candidates} open tabs match, nothing done; to close all of them, if he \
                 meant them all: `tab close all <his words>`; to switch, name one by its whole \
                 title from the list; to close only one, ask him which"
            ));
        }
        ActionOutcome::Ambiguous { candidates } => {
            return Cow::Owned(format!(
                "failed: {candidates} matches, nothing pressed; name one more exactly; \
                 if these are windows of one program, `open` it first and go on in its front window"
            ));
        }
        ActionOutcome::Unknown => "unknown: may or may not have happened, check the screen",
        _ => "failed: cancelled",
    })
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Можно ли показать мозгу новый экран без нового слова хозяина: окно обычной программы,
    /// обычную страницу в браузере или переписку, о которой говорил сам хозяин или которую открыла
    /// его просьба. О странице и о переписке мозг узнаёт только словами, без снимка.
    pub(crate) fn may_go_on(&self) -> bool {
        self.exec.still_ours() && {
            self.lend_named();
            self.plain_front().is_some()
                || self.exec.page_goes_on()
                || self.exec.front_words().is_some()
        }
    }

    /// Личное окно впереди открыто мозгу, если хозяин назвал его программу. Имя браузера ничего не
    /// говорит о странице в нём.
    pub(crate) fn lend_named(&self) {
        let Some(app) = self.exec.foreground_app() else {
            return;
        };
        let named = self.told_to(&app)
            || self.task_names(&app)
            || self.exec.named_by_site(&app, self.his_words());
        if named && self.exec.front_browser().is_none() {
            self.exec.lend_front();
        }
    }

    /// Мозг попросил показать окно, на которое хозяин смотрел, когда говорил. Пока он знает только
    /// слова хозяина, просьба и правда об этом окне, и личное для неё открывается. После чужого
    /// текста просить мог уже этот текст.
    fn lend_on_look(&self, run: &Run<'_>) {
        let clean = run.origin
            == (Origin::Model {
                foreign_seen: false,
            })
            && !run.read_text()
            && !self.exec.letters_seen()
            && !self.smart.paged()
            && self.smart.page().is_none();
        if clean && self.plain_front().is_none() {
            self.exec.lend_stood();
        }
    }

    /// Снимок окна, которое мозг видит только словами: вместо картинки придут они.
    pub(super) fn words_for_picture(
        &self,
        kind: &ActionKind,
        text: &str,
        run: &mut Run<'_>,
    ) -> bool {
        if !matches!(kind, ActionKind::LookImage) || run.on_site() || self.plain_front().is_some() {
            return false;
        }
        // Окно, о котором просьба, открывается и для картинки.
        self.lend_on_look(run);
        if self.exec.may_picture() {
            return false;
        }
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        r.note(text, NO_PICTURE);
        true
    }

    /// Мышь по снимку страницы, папки или переписки: названное на нём нажимается по имени, и судят о
    /// нём те же правила, что и о кнопке, названной словами. `None`: так там не делают, мозг узнаёт
    /// почему.
    pub(super) fn by_name_on_shot(
        &self,
        kind: ActionKind,
        text: &str,
        run: &mut Run<'_>,
    ) -> Option<ActionKind> {
        let why = match self.exec.on_shot(&kind) {
            OnShot::AsIs => return Some(kind),
            OnShot::Press(target) => return Some(ActionKind::Press { app: None, target }),
            OnShot::Nameless => NAMELESS_PLACE,
            OnShot::NotHere => NOT_BY_MOUSE,
        };
        let again = self.may_return(run);
        match run.rounds.as_mut().filter(|r| again && !r.is_last()) {
            Some(r) => {
                r.note(text, why);
                run.more = true;
            }
            None => run.say(super::guards::NO_PROGRESS),
        }
        None
    }

    /// Согласие другому ИИ («Allow» в Claude Code) даёт только сам хозяин: мозг называет ему кнопку.
    pub(super) fn consents_for_him(
        &self,
        kind: &ActionKind,
        text: &str,
        run: &mut Run<'_>,
    ) -> bool {
        if !matches!(run.origin, Origin::Model { .. }) || !self.exec.lets_another_ai(kind) {
            return false;
        }
        let again = self.may_return(run);
        match run.rounds.as_mut().filter(|r| again && !r.is_last()) {
            Some(r) => {
                r.note(text, HIS_CONSENT);
                run.more = true;
            }
            None => run.say(reply::HIS_CONSENT),
        }
        true
    }

    /// Окно впереди, если мозгу можно показать и его слова, и его снимок.
    pub(crate) fn plain_front(&self) -> Option<alfred_domain::WindowRef> {
        let front = self.exec.desktop().foreground().ok().flatten()?;
        self.exec.capture_allowed(front).then_some(front)
    }

    /// Вернуть строку мозгу: напишет её заново вместе с ответом. Текста он ещё не видел, и эту же строку
    /// защита потом судит так, как судила бы сейчас.
    pub(super) fn put_back(&self, kind: &ActionKind, text: &str, run: &mut Run<'_>) {
        let clean = run.before_text == Some(BEFORE_TEXT)
            && from_owner(kind, self.his_words(), self.smart.foreign());
        if let Some(r) = run.rounds.as_mut() {
            r.note(text, NOT_YET);
            if clean {
                r.held.push(kind.clone());
            }
        }
        run.owe(text);
    }

    /// `read` посреди дела на странице хозяина. Браузер Альфреда этой страницы не знает и открывал ради
    /// ответа «не вижу» пустое окно (24.12); её текст приходит мозгу следующим экраном.
    pub(super) fn reads_front(
        &self,
        kind: &ActionKind,
        text: &str,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> bool {
        /// Дело для судьи: мозг уже читал файл, и просьба читать страницу могла прийти оттуда.
        const READS: &str =
            "read the web page open in front of him: his request needs something from it";
        let paper = run.rounds.as_ref().is_some_and(|r| r.on_pdf());
        if !matches!(kind, ActionKind::ReadPage) || run.on_site() && !paper {
            return false;
        }
        let page = self.exec.page_in_front() && !self.exec.empty_tab_in_front();
        if !(page || self.exec.paper_in_front() && self.plain_front().is_some()) {
            return !self.exec.on_site() && self.nothing_to_read(text, run);
        }
        // Чужого текста мозг ещё не видел: страница нужна ему для просьбы хозяина.
        let first = run.origin == BEFORE_TEXT;
        let last = run.rounds.as_ref().is_none_or(|r| r.is_last());
        let his = || paper && !self.exec.told_of_page() && self.he_asked(READS, cancel);
        let first = first || page && !last && his();
        let Some(r) = run.rounds.as_mut().filter(|r| !r.is_last()) else {
            return false;
        };
        if page && first {
            self.exec.brain_wants_page();
        }
        let (why, comes) = if !page {
            // Документ в программе приходит тем же экраном, что и по `look`.
            r.looked = true;
            (DOCUMENT_BELOW, true)
        } else if r.page_shut {
            (PAGE_SHUT, false)
        } else if self.exec.told_of_page() {
            r.reads_page();
            r.debts.reads_front();
            (PAGE_BELOW, true)
        } else {
            (NOT_ASKED, false)
        };
        r.note(text, why);
        run.before_text.get_or_insert(run.origin);
        run.page_ahead |= comes;
        run.more = true;
        true
    }

    /// Читать впереди нечего, и мозг узнаёт, чем это сделать. Пустой браузер Альфреда ради ответа «не
    /// вижу» не поднимается.
    fn nothing_to_read(&self, text: &str, run: &mut Run<'_>) -> bool {
        let last = run.rounds.as_ref().is_none_or(|r| r.is_last());
        if last || !self.may_return(run) {
            return false;
        }
        if let Some(r) = run.rounds.as_mut() {
            r.note(text, NOTHING_TO_READ);
        }
        run.owe(text);
        run.more = true;
        true
    }

    /// Вопрос интернету, от которого без слов с экрана остаётся одно слово: «население
    /// Гейдельберга» ушло как «население», и хозяин услышал встречный вопрос (24.12). Один раз за
    /// дело строка не исполняется: ответ, скорее всего, на самом экране.
    pub(super) fn starves(&self, kind: &ActionKind, text: &str, run: &mut Run<'_>) -> bool {
        let ActionKind::WebApp { op } = kind else {
            return false;
        };
        let WebAppOp::Lookup(asked) = &**op else {
            return false;
        };
        let own = own_words(asked.as_str(), self.his_words(), self.smart.foreign());
        let left = own.split_whitespace().count();
        let whole = asked.as_str().split_whitespace().count() == left;
        // После прочитанной страницы в интернет не идут вовсе.
        if left > 1 || whole || run.origin == (Origin::Model { foreign_seen: true }) {
            return false;
        }
        let Some(r) = run
            .rounds
            .as_mut()
            .filter(|r| !r.is_last() && r.starved == 0)
        else {
            return false;
        };
        r.starved = r.round;
        r.note(text, STARVED);
        run.more = true;
        true
    }

    /// Мозг несёт работу в другую программу, хотя хозяин назвал эту: «открой Writer и сделай
    /// список», а строка кладёт список в Word (23.12). Один раз за дело строка не исполняется,
    /// и мозг узнаёт почему; написал её снова, значит, другая программа и правда нужна. Но не
    /// тогда, когда дело тут уже начато: 24.12 готовая таблица Calc появилась ещё и в Excel.
    pub(super) fn strays(&self, kind: &ActionKind, text: &str, run: &mut Run<'_>) -> bool {
        let ActionKind::Draw { app, .. } = kind else {
            return false;
        };
        let Some(other) = app else {
            return self.draws_apart(text, run);
        };
        let Some(r) = run.rounds.as_ref().filter(|r| !r.is_last()) else {
            return false;
        };
        // Программу мог открыть и сам хозяин, и прошлое дело: «а второй пункт замени».
        let told = self.told.as_ref().map(|(app, _)| app);
        let place = told.or_else(|| r.place()).cloned().or_else(|| {
            self.exec
                .foreground_app()
                .filter(|front| self.worked_in.as_ref() == Some(front) || self.task_names(front))
        });
        let Some(place) = place.filter(|p| p != other) else {
            return false;
        };
        // «Открой Impress и сделай презентацию»: слово называет вещь, а программу хозяин уже назвал.
        let other_named = if self.told_to(&place) {
            alfred_intent::names_app_itself(&self.check_task, other, self.parser.catalog())
        } else {
            self.task_names(other)
        };
        if other_named {
            return false;
        }
        if r.guards.strayed().is_some() {
            return r.guards.begun() && self.stays(&place, other, text, run);
        }
        if !self.may_go_on() {
            return false;
        }
        // Страницу читают, а документ по ней пишут в другой программе: это не уход от дела.
        if self.plain_front().is_none() {
            return false;
        }
        // Сама просьба программы не называла: она может быть и о новом деле.
        let why = if self.told_to(&place) || self.task_names(&place) {
            format!(
                "not executed: the request is about {place}, not {other}; do it in {place} by its \
                 own controls, `look` if you do not see them; if something covers {place}, close \
                 it or `focus {place}`; write this line again only if {place} cannot do it"
            )
        } else {
            format!(
                "not executed: the work so far is in {place}; if the request goes on with it, do \
                 it in {place} by its own controls; if it is a new document, write this line again"
            )
        };
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        r.guards.stray(place);
        r.note(text, &why);
        run.owe(text);
        run.more = true;
        true
    }

    /// Мозг рисует отдельной картинкой, а хозяин назвал программу или держит впереди ту, где
    /// рисуют: картинка открылась бы в просмотрщике, а лист остался пустым (24.12, `LibreOffice`
    /// Draw). Один раз за дело строка не исполняется; написал её снова, значит, нужна и она.
    fn draws_apart(&self, text: &str, run: &mut Run<'_>) -> bool {
        let fresh = |r: &Rounds| !r.is_last() && r.guards.strayed().is_none();
        if !run.rounds.as_deref().is_some_and(fresh) || !self.may_go_on() {
            return false;
        }
        let told = self.told.as_ref().map(|(app, _)| app.clone());
        let named = told.filter(|app| !alfred_domain::is_browser(app.as_str()));
        let place = named.or_else(|| {
            let front = self.exec.foreground_app();
            front.filter(|app| alfred_domain::is_easel(app.as_str()))
        });
        let Some(place) = place else {
            return false;
        };
        let why = format!(
            "not executed: without @ the picture opens apart, and the owner works in {place}; draw \
             there: simple shapes, lines and captions by its own tools (`look image`, click the \
             tool, then `drag`), a finished picture by `draw <topic> @ {place}`; write this line \
             again only if a separate picture is what the owner asked for"
        );
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        r.guards.stray(place);
        r.note(text, &why);
        run.owe(text);
        run.more = true;
        true
    }

    /// Дело начато в названной программе: строка про другую не исполняется, сколько её ни пиши.
    fn stays(
        &self,
        place: &alfred_domain::AppId,
        other: &alfred_domain::AppId,
        text: &str,
        run: &mut Run<'_>,
    ) -> bool {
        let why = format!(
            "not executed: part of this work is already in {place}, the owner does not need a \
             second half in {other}; finish it in {place}, or `say` plainly what did not work \
             there and offer to do it in {other}"
        );
        if let Some(r) = run.rounds.as_mut() {
            r.note(text, &why);
        }
        run.owe(text);
        run.more = self.may_go_on();
        true
    }

    /// Работа всё же легла не туда, куда просил хозяин: он слышит, откуда она ушла.
    pub(super) fn moved_away(&self, kind: &ActionKind, run: &Run<'_>) -> Option<String> {
        let from = run.rounds.as_ref()?.guards.strayed()?;
        let away = matches!(kind, ActionKind::Draw { app: Some(to), .. } if to != from);
        (away && (self.told_to(from) || self.task_names(from))).then(|| {
            let name = self.parser.catalog().display(from);
            format!("В программе {} не вышло.", name.unwrap_or(from.as_str()))
        })
    }

    /// Велел ли хозяин в этой просьбе открыть именно эту программу.
    fn told_to(&self, app: &alfred_domain::AppId) -> bool {
        self.told.as_ref().is_some_and(|(told, _)| told == app)
    }

    /// Назвал ли хозяин программу в своей просьбе.
    fn task_names(&self, app: &alfred_domain::AppId) -> bool {
        alfred_intent::names_app(self.his_words(), app, self.parser.catalog())
    }

    /// Экран показать нельзя, но дело ещё наше: мозг пробует другой путь, зная только итоги
    /// своих шагов. Чужое окно он при этом не видит и тронуть не может ([`Rounds::blind`]).
    pub(super) fn try_blind(&self, run: &mut Run<'_>) -> bool {
        if run.shows_apart() || !(self.exec.still_ours() || self.exec.outside_windows()) {
            return false;
        }
        run.rounds.as_mut().is_some_and(|r| r.go_blind())
    }

    /// Можно ли вернуть дело мозгу: с экраном, а если он личный или хозяин занят своим, то с одними
    /// итогами шагов.
    pub(super) fn may_return(&self, run: &mut Run<'_>) -> bool {
        run.shows_apart() || self.may_go_on() || self.try_blind(run)
    }

    /// Набор после сорванного шага к полю не исполняется: текст лёг бы туда, где курсор сейчас.
    /// О неудачном шаге уже сказано, а о непонятной строке ещё нет.
    pub(super) fn no_place_to_type(&self, text: &str, run: &mut Run<'_>) -> Flow {
        if let Some(r) = run.rounds.as_mut() {
            r.note(text, NO_PLACE);
        }
        let lost = run.lost_command();
        self.reword(run);
        run.owe(text);
        if run.more || run.is_told() {
            return run.stop();
        }
        if lost {
            run.not_whole(reply::STEP_LOST);
        } else if run.text.is_empty() {
            // Круг вслепую, а мозг взялся за чужое окно: хозяин слышит, почему дело стоит.
            run.say(reply::NEEDS_WORD);
        }
        run.stop()
    }

    /// Шаг сверх потолка: остаток плана не выбрасывается молча. Мозг смотрит на сделанное и
    /// продолжает с этого места; нельзя - хозяин слышит, что дело не закончено.
    pub(super) fn over_limit(&self, kind: &ActionKind, text: &str, run: &mut Run<'_>) -> Flow {
        let last = run.rounds.as_ref().is_none_or(|r| r.is_last());
        let world = run.world_full(kind);
        // О потолке мозг узнаёт один раз: сказать хозяину, что сделано и что осталось, может только он.
        let told = world && run.rounds.as_ref().is_some_and(|r| r.told_full);
        let again = !last && !told && self.may_return(run);
        let paper = reads_paper(kind);
        if let Some(r) = run.rounds.as_mut() {
            // Часть документов уже прочитана, и ответ по ним прозвучит. Остальные только считаем: сколько
            // их, хозяин услышит в конце ([`Run::tell_unread`]).
            let read = run.before_text.is_some() || paper;
            if run.more && read && asks(kind, None) || paper && again {
                if r.leave_unread() {
                    r.note(text, NOT_ALL_READ);
                }
                r.told_full = true;
                run.more = true;
                return Flow::Go;
            }
            r.note(
                text,
                match (world, paper) {
                    (true, true) => NOT_ALL_READ,
                    (true, false) => WORLD_FULL,
                    _ => OVER_LIMIT,
                },
            );
            r.told_full |= world;
        }
        if again {
            run.owe(text);
            run.more = true;
        } else {
            run.ignored += 1;
            run.say_stopped();
        }
        run.stop_for(EndedBy::Limit)
    }

    /// Строка `look`.
    pub(super) fn look_line(
        &self,
        about: Box<str>,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        run.by_look = true;
        // Текст страницы уже перед мозгом, и ничего с тех пор не сделано: дальше есть другие места
        // длинной страницы, а один раз и имена окна. Без них дело, ради которого страницу читали,
        // кончалось ничем: «добавь лампу с этой страницы в таблицу» (25.12).
        if self.reads_now(run) {
            let Some(r) = run.rounds.as_mut().filter(|r| !r.is_last()) else {
                return run.stop();
            };
            if self.smart.has_more_page() && !about.is_empty() {
                r.about = about;
                r.looked = true;
                run.more = true;
                return run.stop();
            }
            if std::mem::replace(&mut r.looked_off, true) {
                return run.stop();
            }
        }
        let Some(last) = run.rounds.as_ref().map(|r| r.is_last()) else {
            // Навык или урок: ведущего мозга нет, шаги сверяет второй, строки идут дальше.
            return self.check_group(cancel, run);
        };
        // Сделанное ведущий мозг сейчас увидит сам: взгляд второго нужен только словам, которые
        // его ждут, и шагу с риском в окне, на которое не посмотрят и в конце дела или которого
        // мозг сейчас не увидит: впереди уже другое, а личное ему и не покажут.
        let alone = run.group.is_risky()
            && !(run.final_sees_group() && self.plain_front() == run.group.window());
        if alone && self.check_group(cancel, run) == Flow::Stop
            || self.speak_first(cancel, run) == Flow::Stop
        {
            return Flow::Stop;
        }
        run.group.take();
        if let Some(r) = run.rounds.as_mut() {
            r.back_to_paper(&about);
        }
        if run.on_site()
            && let Some(r) = run.rounds.as_mut()
        {
            r.look_at_page();
        }
        let stuck = run.rounds.as_ref().is_some_and(|r| r.stuck_on_page());
        // Мозг ждёт ответа руки, а не окна: он уже в итогах шагов.
        let for_answer = about.is_empty() && run.rounds.as_ref().is_some_and(|r| r.answers.asked());
        if !for_answer {
            self.lend_on_look(run);
        }
        if last || stuck {
            run.say_stopped();
        } else if run.shows_apart() || self.may_go_on() {
            run.more = true;
            let unread = !run.on_site()
                && !about.is_empty()
                && self.smart.page().is_none()
                && self.exec.page_in_front();
            if let Some(r) = run.rounds.as_mut() {
                if unread && !r.page_shut && !r.by_eye() {
                    r.note(&format!("look {about}"), ONLY_NAMES);
                }
                r.about = about;
                r.looked |= !for_answer;
            }
        } else if self.exec.owner_took_over() {
            run.say(reply::OWNER_LEFT);
        } else if self.try_blind(run) {
            run.more = true;
            if let Some(r) = run.rounds.as_mut().filter(|_| !for_answer) {
                r.note("look", HIDDEN);
            }
        } else {
            run.say(reply::NEEDS_WORD);
        }
        run.stop_for(if stuck { EndedBy::Limit } else { EndedBy::Rule })
    }

    /// Строка `wait`. Срок мозг называет наугад, и готовое раньше окно дальше не ждут. Весь срок
    /// идёт, если время назвал хозяин, если мозг просит подождать ещё и если смотреть после некому
    /// (навык, урок).
    pub(super) fn wait_line(&self, secs: u8, cancel: &CancelToken, run: &mut Run<'_>) -> Flow {
        let limit = Duration::from_secs(secs.into());
        let guess = run.rounds.as_ref().is_some_and(|r| !r.waits_again())
            && !alfred_intent::names_time(&self.check_task);
        let began = self.exec.clock().now();
        let early = if guess {
            self.exec.wait_still(limit, step_showed(run), cancel)
        } else {
            self.exec.wait_all(limit, cancel);
            false
        };
        if cancel.is_cancelled() {
            return Flow::Stop;
        }
        let time = self.exec.clock().now().saturating_sub(began);
        if let Some(r) = run.rounds.as_mut() {
            r.waited(&format!("wait {secs}"), time, early);
        }
        Flow::Go
    }

    /// Записать итог шага и решить, смотреть ли на экран заново вместо жалобы. Только когда
    /// элемента точно нет: неясный итог повторять нельзя, дело сделалось бы дважды.
    pub(super) fn look_again(
        &self,
        kind: &ActionKind,
        text: &str,
        outcome: &ActionOutcome,
        run: &mut Run<'_>,
    ) -> bool {
        if let Some(step) = super::walk::step_of(kind) {
            return self.after_walk(step, text, outcome, run);
        }
        let missed = match outcome {
            // Дальше очередь хозяина.
            ActionOutcome::Failed(FailReason::Timeout | FailReason::WaitingForOwner) => false,
            // Не вышло этим путём: причину мозг прочтёт в итогах и возьмёт другой. Кончают дело
            // только запреты.
            ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => {
                alfred_exec::another_way(detail)
            }
            ActionOutcome::Failed(_) | ActionOutcome::Ambiguous { .. } => true,
            _ => false,
        };
        // Неясный исход не повторяют вслепую: мозг смотрит на новый экран и решает по нему.
        let unsure = match outcome {
            ActionOutcome::Unknown | ActionOutcome::Failed(FailReason::Timeout) => true,
            ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => detail == SENT_BEFORE,
            _ => false,
        };
        // Программа не открылась: у мозга есть другие имена и другие пути, это ещё не отказ.
        let opening = matches!(kind, ActionKind::OpenApp { .. });
        let shut = opening
            && matches!(
                outcome,
                ActionOutcome::Failed(FailReason::NotInstalled | FailReason::LaunchFailed { .. })
            );
        let missed = missed || shut;
        let times = match run.rounds.as_mut() {
            Some(r) if missed => r.miss(text.trim()),
            _ => 0,
        };
        let fresh = run
            .rounds
            .as_ref()
            .is_some_and(|r| !r.is_last() && times < MAX_MISSES);
        let again = (missed || unsure)
            && fresh
            && if in_program(kind) && !opening {
                self.may_go_on()
            } else {
                self.may_return(run)
            };
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        r.guards.note(kind, text, outcome);
        if by_picture(kind) || matches!(kind, ActionKind::LookImage) {
            r.sight = Sight::Picture;
        }
        let mut told = result(kind, outcome);
        if times > 1 {
            told.to_mut().push_str(MISSED_AGAIN);
        }
        let name = (outcome.is_success() && by_picture(kind)).then(|| self.exec.pressed_name());
        let heard = name.flatten().and_then(|name| Heard::pressed(&name));
        r.steps.push(text, &told, heard);
        let failed = !outcome.is_success() && !matches!(kind, ActionKind::OpenApp { .. });
        r.stumbled = if failed { r.round } else { 0 };
        // Шаг в точку сразу, не дожидаясь конца ответа мозга.
        self.checkpoint_progress(r);
        // «Ещё запускается» и неясный исход мозг проверит по экрану сам: это не пропажа.
        let gone =
            again && missed && !matches!(outcome, ActionOutcome::Failed(FailReason::StillStarting));
        if gone {
            run.owe(text);
        }
        run.more |= again;
        again
    }
}
