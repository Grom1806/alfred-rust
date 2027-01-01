//! Какие окна просили, что из них на экране и что сказать процессу. Самого процесса здесь нет: его
//! ответы и его конец приносит `process.rs`, поэтому всё это проверяется без окон.

mod deeds;
mod fall;

use std::collections::VecDeque;
use std::mem;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::known::{Answer, Known};
use super::line::{self, Inside, Pane, Said};
use super::news::Pressed;
use super::secret::Secret;

/// Столько раз за [`FORGOTTEN`] поднимаем, дальше сдаёмся.
const MAX_FALLS: usize = 3;
/// Пауза перед подъёмом: падающий сразу процесс не должен грузить компьютер.
const PAUSE: Duration = Duration::from_secs(1);
/// Падения старше этого уже не в счёт.
const FORGOTTEN: Duration = Duration::from_mins(10);
/// Дольше окно не открывается: процесс завис. Запас нужен первому запуску, когда программу проверяет
/// защитник Windows.
const OPENS: Duration = Duration::from_secs(30);

/// Что хозяин слышит, когда не вышло.
pub(super) const NO_WINDOWS: &str = "Окна сейчас не открываются.";
pub(super) const NOT_OPENED: &str = "Это окно не открылось.";
pub(super) const NOT_SO: &str = "С окном так не вышло.";

/// Просьба к окнам.
pub(super) enum Order {
    Player(Secret),
    /// Карточка с кодами, номера её строк у зовущего и её собственный номер.
    Code(Secret, Vec<usize>, u64),
    HideCode,
    /// Показать звонок, а `None`: он погашен.
    Ring(Option<Secret>),
    Mine(Known),
    /// Собрать своё окно с этим именем.
    Own(String, Secret),
    /// Показать своё окно с этим именем таким, каким его оставили.
    Show(String),
    /// Подкрутить открытый плеер.
    Turn(Secret),
    /// Ответ окну «Мои данные».
    Answer(Answer),
    /// Вид окна. Его помнит сам процесс, открывать окно для этого не нужно.
    Look(Pane, Secret),
    /// Сделать в открытом окне то, что хозяин сделал бы рукой.
    Do(Pane, Secret),
    /// Закрыть это окно, а без него все.
    Close(Option<Pane>),
}

/// Как кончился процесс.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    /// Ушёл сам: закрыто последнее окно или так просили мы.
    Left,
    Fell,
    /// Не запустился, завис или сам сказал, что работать не может.
    Refused,
}

/// Чем открыть окно заново, если процесс упал.
enum Again {
    /// Ничем: код второй раз не показывают, а закрываемое окно уже не нужно.
    Never,
    Line(Arc<Secret>),
    Mine(Known),
}

/// Видно ли окно.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Ещё нет.
    New,
    Shown,
    /// Было на экране, пока процесс не упал. Вернётся молча: для хозяина оно и не закрывалось.
    Lost,
}

struct Window {
    id: u32,
    pane: Pane,
    again: Again,
    sight: Sight,
}

/// На что процесс ответит.
enum Ask {
    /// Открыть окно с этим номером.
    Open(u32),
    /// Сменить вид этого окна. Строка здесь же: процесс мог уйти, не прочитав её.
    Look(Pane, Arc<Secret>),
    /// Дела в этом окне. Строки здесь нет: второй раз их не просят.
    Do(Pane),
}

impl Ask {
    const fn opens(&self, id: u32) -> bool {
        matches!(self, Self::Open(other) if *other == id)
    }
}

/// Строка, которую процесс ещё не получил.
struct Line {
    text: Arc<Secret>,
    /// `None`: ответа на неё не ждём.
    ask: Option<Ask>,
}

impl Line {
    fn opens(&self, id: u32) -> bool {
        self.ask.as_ref().is_some_and(|ask| ask.opens(id))
    }
}

/// О чём процесс ещё не ответил и когда его просили. Отвечает он по порядку.
type Asked = VecDeque<(Ask, Instant)>;

#[derive(Default)]
pub(super) struct Room {
    windows: Vec<Window>,
    queue: VecDeque<Line>,
    asked: Asked,
    /// Номера строк карточки у зовущего. `None`: о ней уже не ждут ни нажатия, ни конца.
    codes: Option<Vec<usize>>,
    card: u64,
    pressed: Vec<Pressed>,
    last_id: u32,
    playing: bool,
    /// Этот процесс уже показал хоть одно окно.
    useful: bool,
    /// Хозяин сейчас в одном из окон.
    is_inside: bool,
    started: Option<Instant>,
    falls: Vec<Instant>,
    /// Раньше этого процесс не поднимать.
    raise_at: Option<Instant>,
}

impl Room {
    pub(super) fn order(&mut self, order: Order) {
        match order {
            Order::Player(line) => {
                let line = Arc::new(line);
                self.open(Pane::Player, &line, Again::Line(Arc::clone(&line)));
            }
            Order::Code(line, rows, card) => {
                self.codes = Some(rows);
                self.card = card;
                self.open(Pane::Code, &Arc::new(line), Again::Never);
            }
            Order::HideCode => {
                self.codes = None;
                self.close(Some(&Pane::Code));
            }
            Order::Ring(Some(line)) => {
                let line = Arc::new(line);
                self.open(Pane::Ring, &line, Again::Line(Arc::clone(&line)));
            }
            Order::Ring(None) => self.hushed(),
            Order::Mine(known) => {
                let line = Arc::new(known.line());
                self.open(Pane::Mine, &line, Again::Mine(known));
            }
            Order::Own(name, line) => {
                let line = Arc::new(line);
                self.open(Pane::Own(name), &line, Again::Line(Arc::clone(&line)));
            }
            Order::Show(name) => {
                let line = Arc::new(line::own(&name));
                let pane = Pane::Own(name);
                // Что в нём было, известно лучше, чем записано на диске.
                let again = self
                    .find(&pane)
                    .map(|window| mem::replace(&mut window.again, Again::Never));
                let again = again.filter(|again| matches!(again, Again::Line(_)));
                let again = again.unwrap_or_else(|| Again::Line(Arc::clone(&line)));
                self.open(pane, &line, again);
            }
            Order::Turn(line) if self.find(&Pane::Player).is_some() => self.tell(line),
            Order::Turn(_) => self.pressed.push(Pressed::Closed(Pane::Player)),
            Order::Answer(answer) => self.answer(&answer),
            Order::Look(pane, line) => self.look(pane, line),
            Order::Do(pane, line) => self.act(pane, line),
            Order::Close(pane) => self.close(pane.as_ref()),
        }
    }

    pub(super) fn said(&mut self, said: Said) {
        let pressed = match said {
            Said::Opened(pane) => return self.opened(pane),
            Said::Closed(pane) => return self.closed(&pane),
            Said::Dressed(pane) => return self.dressed(pane),
            Said::Did(did) => return self.did(did),
            Said::Front(pane) => return self.entered(pane),
            Said::Listed(inside) => Pressed::Listed(inside),
            Said::Put(row) => return self.put(row),
            Said::Bad => return self.refused(),
            // Рассказывать об этом некому: ответ окну даст карман.
            Said::Keep { part, text } => {
                if let Some(known) = self.known() {
                    known.typed(&part, &text);
                }
                return;
            }
            Said::Forget(_) | Said::Heard => return,
            Said::Ask(phrase) => Pressed::Ask(phrase),
            Said::Rang(name) => Pressed::Rang(name),
            Said::NothingFound(what) => Pressed::NothingFound(what),
            Said::NoSound(why) => Pressed::NoSound(why),
            Said::Turned(is_done) => Pressed::Turned(is_done),
            Said::Skipped { name, parts } => Pressed::Skipped { name, parts },
            Said::Inside { name, blocks } => {
                self.renew(&name, &blocks);
                Pressed::Inside { name, blocks }
            }
            Said::Playing {
                title,
                author,
                section,
                secs,
            } => {
                self.playing = true;
                Pressed::Playing {
                    title,
                    author,
                    section,
                    secs,
                }
            }
            Said::Paused => {
                self.playing = false;
                Pressed::Paused
            }
            Said::Ended => {
                self.playing = false;
                Pressed::Ended
            }
        };
        self.pressed.push(pressed);
    }

    /// Когда нужен процесс, если его нет.
    pub(super) fn raise_at(&self, now: Instant) -> Option<Instant> {
        (!self.queue.is_empty()).then(|| self.raise_at.unwrap_or(now))
    }

    pub(super) const fn started(&mut self, now: Instant) {
        self.started = Some(now);
        self.raise_at = None;
    }

    /// Забрать строки для живого процесса: с этой минуты за них отвечает он.
    pub(super) fn send(&mut self, now: Instant) -> Vec<Arc<Secret>> {
        let lines = self.queue.drain(..).map(|line| {
            self.asked.extend(line.ask.map(|ask| (ask, now)));
            line.text
        });
        lines.collect()
    }

    /// Процесс больше не нужен.
    pub(super) fn is_idle(&self) -> bool {
        self.windows.is_empty() && self.queue.is_empty()
    }

    /// Окно не открывается слишком долго.
    pub(super) fn is_stuck(&self, now: Instant) -> bool {
        let first = self.asked.front();
        first.is_some_and(|(_, at)| now.saturating_duration_since(*at) > OPENS)
    }

    /// О какой карточке все ответы.
    pub(super) const fn card(&self) -> u64 {
        self.card
    }

    pub(super) fn take(&mut self) -> Vec<Pressed> {
        mem::take(&mut self.pressed)
    }

    fn open(&mut self, pane: Pane, line: &Arc<Secret>, again: Again) {
        let id = if let Some(at) = self.windows.iter().position(|w| w.pane.is(&pane)) {
            if self.windows[at].sight == Sight::Lost {
                // Возвращать прежнее уже незачем, об этом «открой» скажут как о новом.
                self.windows[at].sight = Sight::New;
                self.tell_closed(pane);
            }
            self.windows[at].again = again;
            self.windows[at].id
        } else {
            self.add(pane, again, Sight::New)
        };
        // Показать нужно последнее: прежняя просьба, если её ещё не отдали, уже не нужна.
        self.queue.retain(|line| !line.opens(id));
        self.queue.push_back(Line {
            text: Arc::clone(line),
            ask: Some(Ask::Open(id)),
        });
    }

    fn add(&mut self, pane: Pane, again: Again, sight: Sight) -> u32 {
        self.last_id += 1;
        self.windows.push(Window {
            id: self.last_id,
            pane,
            again,
            sight,
        });
        self.last_id
    }

    fn tell(&mut self, line: Secret) {
        self.queue.push_back(Line {
            text: Arc::new(line),
            ask: None,
        });
    }

    fn close(&mut self, pane: Option<&Pane>) {
        for mut window in mem::take(&mut self.windows) {
            if pane.is_none_or(|pane| pane.is(&window.pane)) {
                window.again = Again::Never;
                self.queue.retain(|line| !line.opens(window.id));
                let was_asked = self.asked.iter().any(|(ask, _)| ask.opens(window.id));
                if window.sight != Sight::Shown && !was_asked {
                    // Нынешний процесс о нём и не слышал: закрывать нечего.
                    self.gone(&window);
                    continue;
                }
                self.tell(line::close(&window.pane));
            }
            self.windows.push(window);
        }
    }

    /// После падения своё окно вернётся таким, каким было, а не каким его описали вначале.
    fn renew(&mut self, name: &str, blocks: &Inside) {
        let pane = Pane::Own(name.to_owned());
        if let Some(window) = self.find(&pane)
            && matches!(window.again, Again::Line(_))
        {
            window.again = Again::Line(Arc::new(line::own_again(name, blocks)));
        }
    }

    fn answer(&mut self, answer: &Answer) {
        let Some(known) = self.known() else {
            return;
        };
        known.answered(answer);
        self.tell(match answer {
            Answer::Kept(part) => line::kept(part),
            Answer::Gone(part) => line::gone(part),
            Answer::Refused(part, why) => line::refused(part, why),
        });
    }

    fn known(&mut self) -> Option<&mut Known> {
        self.windows.iter_mut().find_map(|w| match &mut w.again {
            Again::Mine(known) => Some(known),
            _ => None,
        })
    }

    fn find(&mut self, pane: &Pane) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.pane.is(pane))
    }

    /// Просят ли показать это окно прямо сейчас.
    fn waits(&self, id: u32, asked: &Asked) -> bool {
        asked.iter().any(|(ask, _)| ask.opens(id)) || self.queue.iter().any(|line| line.opens(id))
    }

    /// Какое из окон открылось. Имя своего окна процесс пишет чуть иначе, чем мозг: если такого имени
    /// не просили, то это первое из тех, о которых он ещё не ответил.
    fn which(&self, pane: &Pane) -> Option<u32> {
        let named = self.windows.iter().find(|w| w.pane.is(pane));
        let is_own = |id: u32| {
            let mut windows = self.windows.iter();
            windows.any(|w| w.id == id && matches!((&w.pane, pane), (Pane::Own(_), Pane::Own(_))))
        };
        let first = || {
            self.asked.iter().find_map(|(ask, _)| match ask {
                Ask::Open(id) if is_own(*id) => Some(*id),
                _ => None,
            })
        };
        named.map(|w| w.id).or_else(first)
    }

    fn opened(&mut self, pane: Pane) {
        self.useful = true;
        let mut was = Sight::New;
        let id = self.which(&pane);
        if let Some(window) = self.windows.iter_mut().find(|w| Some(w.id) == id) {
            was = mem::replace(&mut window.sight, Sight::Shown);
            window.pane = pane.clone();
            let id = window.id;
            if let Some(at) = self.asked.iter().position(|(ask, _)| ask.opens(id)) {
                self.asked.remove(at);
            }
        } else {
            // Чужой отказ записали на него, а оно открылось.
            self.add(pane.clone(), Again::Never, Sight::Shown);
        }
        // О спрятанной карточке с кодом уже никто не ждёт.
        if was != Sight::Lost && (pane != Pane::Code || self.codes.is_some()) {
            self.pressed.push(Pressed::Opened(pane));
        }
    }

    fn closed(&mut self, pane: &Pane) {
        self.undone(pane);
        let asked = mem::take(&mut self.asked);
        self.closed_one(pane, &asked);
        self.asked = asked;
    }

    /// Это окно ушло с экрана.
    fn closed_one(&mut self, pane: &Pane, asked: &Asked) {
        let shown = |w: &Window| w.pane.is(pane) && w.sight == Sight::Shown;
        let Some(at) = self.windows.iter().position(shown) else {
            return;
        };
        if self.waits(self.windows[at].id, asked) {
            // Его уже просят снова. О прежней карточке с кодом рассказывать нечего.
            self.windows[at].sight = Sight::New;
            if *pane != Pane::Code {
                self.tell_closed(pane.clone());
            }
        } else {
            let window = self.windows.remove(at);
            self.gone(&window);
        }
    }

    /// Окна больше нет: сказать об этом тому, кто его просил.
    fn gone(&mut self, window: &Window) {
        if window.pane == Pane::Code {
            // После нажатия и после «убери» о карточке уже не ждут.
            if self.codes.take().is_some() {
                self.pressed.push(if window.sight == Sight::Shown {
                    Pressed::CodeClosed
                } else {
                    Pressed::CodeLost
                });
            }
        } else if window.sight != Sight::New {
            self.tell_closed(window.pane.clone());
        }
    }

    fn tell_closed(&mut self, pane: Pane) {
        self.playing &= pane != Pane::Player;
        self.pressed.push(Pressed::Closed(pane));
    }

    fn put(&mut self, row: usize) {
        // Нажато на прежней карточке, а новая уже в пути: строка в ней другая.
        let mut cards = self.windows.iter().filter(|w| w.pane == Pane::Code);
        if cards.any(|w| self.waits(w.id, &self.asked)) {
            return;
        }
        let rows = self.codes.take_if(|rows| row < rows.len());
        self.pressed
            .extend(rows.map(|rows| Pressed::Code(rows[row])));
    }

    /// Процесс не понял строку. Какую, он не говорит: скорее всего первую, что ещё без ответа.
    fn refused(&mut self) {
        let id = match self.asked.pop_front() {
            Some((Ask::Open(id), _)) => id,
            Some((Ask::Look(pane, _) | Ask::Do(pane), _)) => return self.fail(Some(pane), NOT_SO),
            None => return self.fail(None, NOT_SO),
        };
        let Some(at) = self.windows.iter().position(|w| w.id == id) else {
            return self.fail(None, NOT_SO);
        };
        let pane = self.windows[at].pane.clone();
        if pane == Pane::Code {
            // На экране могла остаться прежняя карточка, и нажатие на ней вставило бы не то.
            if self.codes.take().is_some() {
                self.pressed.push(Pressed::CodeLost);
            }
            self.close(Some(&Pane::Code));
        } else if self.windows[at].sight != Sight::Shown && !self.waits(id, &self.asked) {
            let window = self.windows.remove(at);
            self.gone(&window);
        }
        self.fail(Some(pane), NOT_OPENED);
    }

    /// Карточку звонка хозяин не просил и говорить о ней нечего: звонок он слышит и так.
    fn fail(&mut self, pane: Option<Pane>, why: &'static str) {
        if pane != Some(Pane::Ring) {
            self.pressed.push(Pressed::Failed(pane, why));
        }
    }
}
