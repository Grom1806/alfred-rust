//! Живая часть окна: что она умеет и чем делится с окном.

use serde_json::Value;

use super::Offset;
use super::plan::Block;
use crate::deed::{Deed, Did};
use crate::kit::{Id, Ink, Rect, Style, Ui};
use crate::line::Say;

/// Доля высоты цифр, на которой стоит их нижний край.
const BASE: f32 = 0.835;
/// Больше имён внутри одной части не бывает.
const NAMES: usize = 100_000;

/// То, чем часть делится с окном, пока рисуется или ждёт.
pub(super) struct Desk {
    /// Что сказать Альфреду.
    pub(super) says: Vec<Say>,
    /// Хозяин что-то сделал: это надо запомнить.
    pub(super) touched: bool,
    /// Он дописал, и содержимого стало больше.
    pub(super) grown: bool,
    /// Место, которое должно быть видно: туда пишут.
    pub(super) seek: Option<Rect>,
    /// Имя окна.
    pub(super) name: String,
    /// Насколько здешнее время впереди Гринвича.
    pub(super) offset: Offset,
}

/// Пустой стол окна с таким именем: части пробуют на нём без окна.
#[cfg(test)]
pub(super) fn desk(name: &str) -> Desk {
    Desk {
        says: Vec::new(),
        touched: false,
        grown: false,
        seek: None,
        name: name.to_owned(),
        offset: || 0.0,
    }
}

/// Сколько свободной высоты окна нужно части.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spare {
    /// Нисколько: ей хватает своей.
    No,
    /// Не больше этого.
    Some(f32),
    /// Вся, сколько есть.
    All,
}

/// В чём соседи по ряду уступают друг другу: цифры у них одного размера и стоят на одной линии.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tie {
    /// Крупнее цифры не бывают.
    pub(super) most: f32,
    /// Над кем-то стоит имя: остальные оставляют под него место.
    pub(super) named: bool,
}

impl Tie {
    pub(super) fn meet(self, other: Self) -> Self {
        Self {
            most: self.most.min(other.most),
            named: self.named || other.named,
        }
    }
}

/// Имя над частью.
pub(super) struct Caption {
    pub(super) text: String,
    /// Имени нет, но место под него занято: у соседа оно есть.
    is_kept: bool,
}

impl Caption {
    const HIGH: f32 = 25.0;

    pub(super) fn new(text: String) -> Self {
        Self {
            text,
            is_kept: false,
        }
    }

    pub(super) fn asks(&self, most: f32) -> Tie {
        Tie {
            most,
            named: !self.text.is_empty(),
        }
    }

    pub(super) fn tie(&mut self, tie: Tie) {
        self.is_kept = tie.named;
    }

    pub(super) fn high(&self, ui: &Ui<'_>) -> f32 {
        if self.is_kept || !self.text.is_empty() {
            Self::HIGH * ui.look.text
        } else {
            0.0
        }
    }

    /// Нарисовать; отвечает местом под ним.
    pub(super) fn draw(&self, ui: &mut Ui<'_>, place: Rect) -> Rect {
        let (line, rest) = place.cut_top(self.high(ui));
        let soft = ui.look.soft;
        ui.words(&self.text, Style::new(15.0), line, soft);
        rest
    }
}

/// Часть окна.
pub(super) trait Piece: Send {
    /// Сколько высоты ей нужно при такой ширине.
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32;

    /// Нарисовать на этом месте и ответить руке.
    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk);

    /// Чего она просит у соседей по ряду, если её цифры не крупнее `most`.
    fn asks(&self, _ui: &mut Ui<'_>, _wide: f32, most: f32) -> Tie {
        Tie { most, named: false }
    }

    /// О чём ряд договорился.
    fn tie(&mut self, _tie: Tie) {}

    /// Сколько свободной высоты окна она возьмёт себе.
    fn spare(&self) -> Spare {
        Spare::No
    }

    /// Уже этого рядом с другими она не встаёт.
    fn least(&self) -> f32 {
        150.0
    }

    /// Ширина, в которой она выглядит лучше всего.
    fn likes(&self) -> f32 {
        400.0
    }

    /// Разобрать то, что случилось само: вышло время, сменилась минута. `true`: нужен кадр.
    fn turn(&mut self, _now: f64, _desk: &mut Desk) -> bool {
        false
    }

    /// Когда разбирать снова.
    fn next_turn(&self, _now: f64) -> Option<f64> {
        None
    }

    /// Что сделал хозяин.
    fn kept(&self, _now: f64) -> Value {
        Value::Null
    }

    /// Вспомнить это. `now`: окно не закрывали, и время идёт дальше; иначе оно стоит.
    fn recall(&mut self, _kept: &Value, _now: Option<f64>) {}

    /// То же описание прислали ещё раз.
    fn again(&mut self) {}

    /// Вписать в описание части то, что в ней сейчас.
    fn live(&self, _block: &mut Block, _now: f64) {}

    /// Умеет ли она такое.
    fn takes(&self, _deed: &Deed) -> bool {
        false
    }

    /// Имена того, что в ней можно нажать, отметить или убрать этим делом.
    fn names(&self, _deed: &Deed) -> Vec<String> {
        Vec::new()
    }

    /// Сделать то, что сделала бы рука. Зовут, только если она это умеет.
    fn does(&mut self, _deed: &Deed, _now: f64, _desk: &mut Desk) -> Did {
        Did::No
    }

    /// Она идёт сама: если дело умеют несколько частей, речь о ней.
    fn is_going(&self) -> bool {
        false
    }

    /// В ней вышло время, и об этом звенит.
    fn rings(&self) -> bool {
        false
    }

    /// Звонок погашен.
    fn hushed(&mut self) {}

    /// Мозг видел часть такой и правил уже это, а не то, что описал когда-то сам.
    fn hear(&mut self, _block: &Block) {}

    /// Пара слов для панели задач: сколько осталось.
    fn brief(&self, _now: f64) -> Option<String> {
        None
    }

    /// Клавиши и буквы, которые никто не забрал раньше.
    fn keys(&mut self, _ui: &mut Ui<'_>, _desk: &mut Desk) {}
}

/// Имя вещи `i` внутри части `n`.
pub(super) fn id(name: &'static str, n: usize, i: usize) -> Id {
    Id(name, n * NAMES + i % NAMES)
}

/// Высота строки с цифрами такого размера: под ними пусто, и это место занимать незачем.
pub(super) fn digits_high(size: f32) -> f32 {
    size * 0.9
}

/// Размер цифр, при котором они займут не больше этой ширины.
pub(super) fn digits_fit(ui: &Ui<'_>, text: &str, wide: f32, most: f32) -> f32 {
    const PROBE: f32 = 100.0;
    let full = ui.digits_wide(text, PROBE);
    (wide / full.max(1.0) * PROBE).min(most).max(18.0)
}

/// Слова рядом с цифрами: стоят на той же нижней линии. `top` и `size` это верх и размер цифр.
/// Отвечает шириной.
pub(super) fn beside(
    ui: &mut Ui<'_>,
    text: &str,
    style: Style,
    (x, top, size): (f32, f32, f32),
    wide: f32,
    ink: Ink,
) -> f32 {
    let scale = ui.look.text;
    let line = style.size * scale * (style.lead / 2.0 + 0.35);
    let y = top + size * scale * BASE - line;
    let place = Rect::new(x, y, wide, style.size * scale * style.lead);
    ui.words(text, style, place, ink)[0]
}
