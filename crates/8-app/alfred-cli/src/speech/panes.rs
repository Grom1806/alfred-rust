//! Окна Альфреда: плеер, код из почты, «Мои данные» и свои окна хозяина.
//!
//! Живут они в отдельном процессе, `alfred-matter --panes`. Он поднимается с первым окном и уходит
//! с последним. Руки Альфреда ждут ответа окна сами (`player.rs`, `own.rs`, `deeds.rs`), прочие
//! просьбы возвращаются сразу, а нажатое хозяином приносят [`Panes::phrase`] и [`Panes::take_code`].
//!
//! Код и данные хозяина идут только этой трубой: в журнал, в `Debug`, в слова запуска и на диск они
//! не попадают, а память под ними затирается.

mod brief;
mod deeds;
mod known;
mod line;
mod mine;
mod news;
mod own;
mod player;
mod process;
mod ring;
mod room;
mod secret;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SendError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use alfred_domain::{PlayerTurn, Shelf};
use alfred_pocket::Pocket;

pub(crate) use self::brief::told;
use self::line::Pane;
pub(crate) use self::line::{CodeAsk, CodeRow};
use self::mine::Mine;
pub(crate) use self::news::Pressed;
use self::news::{Heard, Hearing};
use self::process::{Host, Post};
use self::room::{NO_WINDOWS, Order};

/// Последняя ручка пропала: процессу пора уходить.
struct Door(Sender<Post>);

impl Drop for Door {
    fn drop(&mut self) {
        let _ = self.0.send(Post::Leave);
    }
}

/// Ручка окон: дешёвая копия, любой вызов возвращается сразу.
#[derive(Clone)]
pub(crate) struct Panes {
    door: Arc<Door>,
    heard: Arc<Heard>,
    mine: Mine,
}

impl Panes {
    /// Программа та же, что у лица (`face::beside()`); без неё каждая просьба открыть окно кончится
    /// честным отказом. `data`: память Альфреда. `home`: папка, в которой лежат разделы плеера.
    /// `pocket`: где лежат данные хозяина.
    pub(crate) fn new(
        exe: Option<PathBuf>,
        data: Option<&Path>,
        home: Option<&Path>,
        pocket: Option<Arc<Mutex<Pocket>>>,
    ) -> Self {
        let mine = Mine::new(pocket);
        let (tx, rx) = channel();
        let heard = Arc::new(Heard::default());
        if let Some(exe) = exe {
            let mut args = vec![OsString::from("--panes")];
            for (key, folder) in [("--data", data), ("--home", home)] {
                args.extend(folder.map(|_| key.into()));
                args.extend(folder.map(|folder| folder.as_os_str().to_owned()));
            }
            let host = Host::new(exe, args, tx.clone(), mine.clone());
            let tells = Arc::clone(&heard);
            let was = data.map(Path::to_owned);
            // Поток не завёлся: труба без читателя сама ответит отказом.
            let _ = std::thread::Builder::new()
                .name("alfred-panes".to_owned())
                .spawn(move || {
                    let was = was.map_or_default(|data| own::from_disk(&data));
                    tells.news().own.remember(was);
                    host.run(&rx, &tells);
                });
        }
        Self {
            door: Arc::new(Door(tx)),
            heard,
            mine,
        }
    }

    /// Открыть плеер или вывести его вперёд. Без раздела и без слов он продолжит с того места, где
    /// остановился. `find`: что найти, `play`: сразу играть.
    pub(crate) fn open_player(&self, from: Option<Shelf>, find: &str, play: bool) {
        self.ask(Order::Player(line::player(from, find, play)));
    }

    /// Подкрутить открытый плеер. Он закрыт: придёт `Closed(Pane::Player)`.
    fn turn_player(&self, turn: PlayerTurn) {
        self.ask(Order::Turn(line::turn(turn)));
    }

    /// Спросить, вставить ли код. `code_of` получает номер письма и отдаёт его код прямо в строку
    /// для окна; ничего не отдал, и такой строки не будет.
    ///
    /// Ответ придёт один: `Code(номер)`, `CodeClosed` или `CodeLost`. Забирает его `take_code`.
    pub(crate) fn code(&self, ask: &CodeAsk, code_of: impl FnMut(usize, &mut dyn FnMut(&str))) {
        let (line, rows) = line::code(ask, code_of);
        if rows.is_empty() {
            self.hide_code();
            return self.heard.news().pressed.push_back(Pressed::CodeLost);
        }
        let card = self.heard.next_card();
        self.ask(Order::Code(line, rows, card));
    }

    /// Код больше не нужен: карточка уходит, и ответа о ней не будет, даже если на ней уже нажали.
    pub(crate) fn hide_code(&self) {
        self.heard.next_card();
        self.ask(Order::HideCode);
    }

    /// Только ответ о коде.
    pub(crate) fn take_code(&self) -> Option<Pressed> {
        self.heard.news().take_code()
    }

    /// Разобрать то, что касается голоса: вернуть фразу нажатой кнопки, а чего не вышло, отдать в
    /// `say`. Ответы о коде остаются в очереди тому, кто их просил.
    pub(crate) fn phrase(&self, say: impl Fn(&str)) -> Option<String> {
        loop {
            let mut news = self.heard.news();
            let at = news.pressed.iter().position(|p| !p.is_about_code())?;
            let pressed = news.pressed.remove(at)?;
            drop(news);
            match pressed {
                Pressed::Ask(phrase) => return Some(phrase),
                Pressed::Failed(_, why) => say(why),
                Pressed::Rang(name) => say(&format!("Время вышло: {name}.")),
                Pressed::NothingFound(what) => say(&format!("Не нашёл: {what}.")),
                _ => {}
            }
        }
    }

    /// Открыто ли это окно. О карточке с кодом здесь не знают.
    fn is_open(&self, pane: &Pane) -> bool {
        self.heard.news().own.is_open(pane)
    }

    /// Слушать ответы об этом окне, пока о нём просят. Без окна ждут, пока закроются все.
    fn hear(&self, pane: Option<Pane>, within: Duration) -> Hearing<'_> {
        self.heard.hear(pane, within)
    }

    fn ask(&self, order: Order) {
        let Err(SendError(Post::Do(order))) = self.door.0.send(Post::Do(order)) else {
            return;
        };
        // Окон нет совсем, и сказать об этом больше некому.
        let failed = Pressed::Failed(None, NO_WINDOWS);
        let answers = match order {
            Order::Turn(_) => vec![Pressed::Closed(Pane::Player)],
            Order::Code(..) => vec![Pressed::CodeLost, failed],
            Order::HideCode | Order::Answer(_) | Order::Close(_) | Order::Ring(_) => Vec::new(),
            _ => vec![failed],
        };
        let mut news = self.heard.news();
        for answer in answers {
            news.add(answer);
        }
    }
}
