//! Что живёт в окне.
//!
//! Комната не знает ни плеера, ни кода из почты: она открывает окно, даёт ему руку и кадры и
//! передаёт слова Альфреда. Остальное решает содержимое, и новое окно это ещё один [`Body`].

use std::path::PathBuf;

use crate::deed::{Deeds, Did, Outcome};
use crate::kit::{Rect, Ui};
use crate::line::{Order, Say};
use crate::look::{Look, Palette};
use crate::store::Store;

/// Как окно держится на экране.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    /// Размер, с которым оно открывается.
    pub size: [f32; 2],
    /// Меньше не сжимается.
    pub least: [f32; 2],
    /// Тихое: пришло само с вопросом. Стоит в углу поверх остальных, клавиатуру не берёт, даже
    /// когда его нажимают, и на панели задач его нет.
    pub quiet: bool,
    /// Личное: снимок такого окна Claude не получает.
    pub private: bool,
}

/// Содержимое окна.
pub trait Body {
    /// Как окно держится на экране. Тихое окно может менять размер, пока открыто.
    fn manner(&self) -> Manner;

    /// Название в строке окна.
    fn name(&self) -> &str;

    /// Название на панели задач. Его читают и другие программы: ничего личного.
    fn title(&self) -> String {
        self.name().to_owned()
    }

    /// Краски.
    fn paint(&self) -> Palette;

    /// Нарисовать знак слева от названия.
    fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]);

    /// Описать кадр под строкой с названием.
    fn draw(&mut self, ui: &mut Ui<'_>, body: Rect);

    /// Просьба Альфреда к этому окну: открыть заново с другим содержимым, пауза и так далее.
    fn take(&mut self, order: Order);

    /// Сделать словами то, что хозяин сделал бы рукой. Дела с самим окном делает комната, их здесь
    /// пропускают. Окно, в котором словами ничего не сделать, так и отвечает.
    fn does(&mut self, deeds: &Deeds, _now: f64) -> Outcome {
        let mut outcome = Outcome::default();
        for deed in deeds.all.iter().filter(|deed| !deed.is_outer()) {
            outcome.add(deed, Did::No);
        }
        outcome
    }

    /// Что сказать Альфреду с прошлого раза.
    fn says(&mut self) -> Vec<Say>;

    /// Вид, если окно умеет его менять.
    fn look(&self) -> Option<&Look> {
        None
    }

    /// Сменить вид.
    fn wear(&mut self, _look: Look) {}

    /// Открыть или закрыть карточку «Вид».
    fn flip_look(&mut self) {}

    /// На окно бросили файлы.
    fn dropped(&mut self, _files: Vec<PathBuf>) {}

    /// Разобрать новости. `true`: на экране что-то сменилось.
    fn turn(&mut self, _now: f64, _store: &Store) -> bool {
        false
    }

    /// Когда снова разбирать новости, даже если никто не позвонит. Окно, в котором движется
    /// рисунок, об этом не беспокоится: кадры просит сам рисунок.
    fn next_turn(&self, _now: f64) -> Option<f64> {
        None
    }

    /// Хозяин вернулся к окну: пока его не было, на диске могло появиться то, чего оно ждёт. `true`:
    /// на экране что-то сменилось.
    fn entered(&mut self) -> bool {
        false
    }

    /// Хозяин закрыл окно рукой. Когда его закрывает Альфред, этого не зовут.
    fn dismissed(&mut self) {}

    /// Звонок погашен или отзвенел: что двигалось вместе с ним, успокаивается.
    fn hushed(&mut self) {}

    /// Дело сделано, окну пора уйти самому.
    fn is_done(&self) -> bool {
        false
    }

    /// Окно закрывают: замолчать и запомнить своё.
    fn leave(&mut self, _now: f64, _store: &Store) {}
}
