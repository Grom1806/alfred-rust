//! Комната окон: один поток, который спит, пока ничего не движется.
//!
//! Сюда сходятся слова Альфреда, мышь и клавиши, новости от звука. Кадр рисуется только окну,
//! которому он нужен, и ровно тогда, когда экран готов его взять.

mod deeds;
mod flying;
mod pane;
mod playing;
mod ringing;
mod room;
mod trial;

use std::cell::RefCell;
use std::io::BufRead as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use crate::sys;
use room::{Rest, Room};

/// С чем запустить окна.
#[derive(Clone, Debug)]
pub struct Options {
    /// Папка данных Альфреда: здесь окна помнят своё.
    pub data: PathBuf,
    /// Папка с разделами «Нашиды», «Коран», «Лекции».
    pub home: PathBuf,
    /// Проба: складывать кадры сюда и слушаться строк пробы, см. `trial`.
    pub shots: Option<PathBuf>,
}

/// Почему окна не смогли работать.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct RunError(String);

impl From<sys::SysError> for RunError {
    fn from(why: sys::SysError) -> Self {
        Self(why.to_string())
    }
}

thread_local! {
    /// Комната одна на поток. Windows может позвать рисовать изнутри своего круга, пока тянут край
    /// окна, поэтому берут её каждый раз заново.
    static ROOM: RefCell<Option<Room>> = const { RefCell::new(None) };
}

/// Показывать окна, пока Альфред не закроет ввод.
///
/// # Errors
/// Windows не дала ни видеокарты, ни окна.
pub fn run(options: Options) -> Result<(), RunError> {
    let _com = sys::prepare();
    let bell = sys::Bell::new()?;
    let lines = listen(&bell);
    let room = Room::new(options, bell.clone(), lines)?;
    ROOM.with(|place| place.replace(Some(room)));
    while sys::pump() {
        let Some(rest) = turn() else { break };
        if rest.over {
            break;
        }
        let woke = sys::wait(&bell, &rest.turns, rest.limit);
        if let Some(n) = woke {
            ROOM.with(|place| {
                if let Some(room) = place.borrow_mut().as_mut() {
                    room.ready(n);
                }
            });
        }
    }
    // Закрыть окна, пока цел поток: у каждого есть что записать.
    if let Some(mut room) = ROOM.with(RefCell::take) {
        room.leave();
    }
    Ok(())
}

/// Один оборот: разобрать новости и нарисовать, кому пора.
fn turn() -> Option<Rest> {
    ROOM.with(|place| {
        let mut place = place.try_borrow_mut().ok()?;
        place.as_mut().map(|room| room.turn(turn_inside))
    })
}

/// То же изнутри круга самой Windows, пока окно тянут.
fn turn_inside() {
    turn();
}

/// Слова Альфреда приходят в своём потоке. `None` в конце: ввод закрыт.
fn listen(bell: &sys::Bell) -> Receiver<Option<String>> {
    let (tx, rx) = channel();
    let bell = bell.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(Some(line)).is_err() {
                return;
            }
            bell.ring();
        }
        let _ = tx.send(None);
        bell.ring();
    });
    rx
}
