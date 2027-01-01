//! Показ строками: что Альфред говорит и что в это время показывают точки.
//!
//! Мозг пишет показ по строке, и каждая дописанная строка сразу становится шагом: показывать
//! начинают, пока он ещё думает. Имена частей разбираются здесь, дальше шаги знают только номера.
//! Непонятая строка пропускается: одна ошибка не должна стоить всего показа.

mod chart;
mod formula;

pub use chart::Spot;
use chart::{Bar, Chart, Kind, MOST_BARS};
#[cfg(any(windows, test))]
pub(crate) use formula::raised;
pub use formula::{Function, Node, Sign, formula, in_line};

use crate::math::sub;
use crate::scene::{Row, RowKind};
use crate::sketch::{Drawn, Sketch, Things, numbers};

/// Дальше этого части не ездят и не поворачиваются.
const FARTHEST: f32 = 900.0;
/// Больше строк за один раз на лист не ложится.
const MOST_ROWS: usize = 16;

/// Шаг показа. Всё после фразы происходит, пока она звучит.
#[derive(Clone, Debug)]
pub enum Step {
    /// Сказать фразу.
    Say(Box<str>),
    /// Прежняя картина больше не нужна, дальше идут части новой.
    Picture,
    /// Следующая часть картины.
    Part(Box<Drawn>),
    /// Подписать часть.
    Label {
        /// Номер части.
        part: usize,
        /// Что написать.
        text: Box<str>,
        /// Где.
        spot: Spot,
    },
    /// Плавно сдвинуть и повернуть часть.
    Go {
        /// Номер части.
        part: usize,
        /// Сдвиг, поворот и величина от её места: 1 значит прежняя.
        way: [f32; 7],
    },
    /// Открыть дверцу, крышку, дужку.
    Open {
        /// Номер вещи.
        part: usize,
        /// Насколько: от закрытой 0 до открытой 1.
        open: f32,
    },
    /// Оставить яркой одну часть; `None` возвращает все.
    Light(Option<usize>),
    /// Убрать вещь.
    Drop(usize),
    /// Повернуть картину другим боком, в градусах.
    Turn(f32),
    /// Крупная надпись; пустая убирает прежнюю.
    Big(Box<str>),
    /// Новый лист.
    Page {
        /// Заголовок.
        title: Box<str>,
        /// Строки.
        rows: Vec<Row>,
    },
    /// Дописать строки на лист.
    Add(Vec<Row>),
}

/// Чтение одного показа.
#[derive(Default)]
pub struct Script {
    sketch: Option<Sketch>,
    /// Сколько частей этой картины уже отдано.
    sent: usize,
    block: Option<Block>,
    has_page: bool,
    salt: Box<str>,
}

/// То, что собирается из нескольких строк подряд.
enum Block {
    /// Лист; без заголовка это продолжение прежнего.
    Sheet {
        title: Option<Box<str>>,
        rows: Vec<Row>,
    },
    Chart {
        kind: Kind,
        title: Box<str>,
        bars: Vec<Bar>,
    },
}

impl Script {
    /// Новый показ. `salt` меняет цвета: повторённый показ приходит в других.
    pub fn new(salt: &str) -> Self {
        Self {
            salt: salt.into(),
            ..Self::default()
        }
    }

    /// Прочитать строку и отдать шаги, которые она дала.
    pub fn line(&mut self, text: &str, things: &mut Things) -> Vec<Step> {
        let mut steps = Vec::new();
        let Some((word, rest)) = first_word(text) else {
            return steps;
        };
        if self.goes_on(&word, rest) {
            return steps;
        }
        self.close_block(things, &mut steps);
        if let Some(kind) = RowKind::named(&word) {
            self.close_part(&mut steps);
            // Ряд таблицы без листа ничего не значит: это остаток непонятого графика.
            if !rest.is_empty() && (self.has_page || kind != RowKind::Cells) {
                let title = (!self.has_page).then(Box::default);
                let rows = vec![row(kind, rest)];
                self.block = Some(Block::Sheet { title, rows });
                self.has_page = true;
            }
            return steps;
        }
        if Sketch::knows(&word) {
            if self.sketch.is_none() {
                self.start(&mut steps);
            }
            if let Some(sketch) = &mut self.sketch {
                let words: Vec<&str> = rest.split_whitespace().collect();
                sketch.line(&[&[&*word], &*words].concat(), things);
            }
            self.send(&mut steps);
            return steps;
        }
        self.close_part(&mut steps);
        self.command(&word, rest, things, &mut steps);
        steps
    }

    /// Больше строк пока не будет: начатое дописано.
    pub fn end(&mut self, things: &mut Things) -> Vec<Step> {
        let mut steps = Vec::new();
        self.close_part(&mut steps);
        self.close_block(things, &mut steps);
        steps
    }

    /// Строка продолжает начатый лист или график.
    fn goes_on(&mut self, word: &str, rest: &str) -> bool {
        match &mut self.block {
            Some(Block::Sheet { rows, .. }) => {
                let Some(kind) = RowKind::named(word) else {
                    return false;
                };
                if !rest.is_empty() && rows.len() < MOST_ROWS {
                    rows.push(row(kind, rest));
                }
                true
            }
            Some(Block::Chart { bars, .. }) if word == "row" => {
                if let Some(bar) = Bar::read(rest).filter(|_| bars.len() < MOST_BARS) {
                    bars.push(bar);
                }
                true
            }
            _ => false,
        }
    }

    /// Всё, что не рисует и не пишет на лист.
    fn command(&mut self, word: &str, rest: &str, things: &mut Things, steps: &mut Vec<Step>) {
        let (name, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let part = self.sketch.as_ref().and_then(|sketch| sketch.find(name));
        match (word, part) {
            ("say", _) => {
                let text = rest.trim_matches(['"', '«', '»']);
                // Кавычки внутри фразы остаются, если они не обнимают её целиком.
                let text = if text.contains(['«', '»']) {
                    rest
                } else {
                    text
                };
                if !text.is_empty() {
                    steps.push(Step::Say(cut(text, 260)));
                }
            }
            ("draw", _) => self.start(steps),
            ("label", Some(part)) => steps.push(Step::Label {
                part,
                text: cut(tail, 40),
                spot: Spot::Beside,
            }),
            ("go", Some(part)) => {
                let words: Vec<&str> = tail.split_whitespace().collect();
                let given = numbers(&words, FARTHEST);
                let mut way = std::array::from_fn(|i| given.get(i).copied().unwrap_or(0.0));
                let size = words.last().and_then(|word| word.strip_prefix('x'));
                let size = size.and_then(|size| size.parse().ok());
                way[6] = size.map_or(1.0, |size: f32| size.clamp(0.001, 4.0));
                steps.push(Step::Go { part, way });
            }
            ("open", Some(part)) => {
                let share = tail.trim_end_matches('%').parse().unwrap_or(100.0_f32);
                let open = share.clamp(0.0, 100.0) / 100.0;
                steps.push(Step::Open { part, open });
            }
            ("light", part) => steps.push(Step::Light(part)),
            ("drop", Some(part)) => steps.push(Step::Drop(part)),
            ("turn", _) => {
                let turn: Option<f32> = name.parse().ok();
                let turn = turn.filter(|turn| turn.is_finite());
                steps.extend(turn.map(|turn| Step::Turn(turn.clamp(-360.0, 360.0))));
            }
            ("big", _) => steps.push(Step::Big(cut(&in_line(rest), 18))),
            ("page", _) => {
                self.has_page = true;
                self.block = Some(Block::Sheet {
                    title: Some(cut(rest, 80)),
                    rows: Vec::new(),
                });
            }
            ("chart", _) => {
                let (kind, title) = Kind::read(rest);
                self.block = Some(Block::Chart {
                    kind,
                    title: cut(title, 60),
                    bars: Vec::new(),
                });
            }
            ("plot", _) => {
                let plot = chart::plot_line(rest);
                if let Some(plot) = plot {
                    self.build(&plot, things, steps);
                }
            }
            _ => {}
        }
    }

    /// Чистое место под новую картину.
    fn start(&mut self, steps: &mut Vec<Step>) {
        self.sketch = Some(Sketch::new(&self.salt));
        self.sent = 0;
        steps.push(Step::Picture);
    }

    /// Отдать части, которые уже дописаны.
    fn send(&mut self, steps: &mut Vec<Step>) {
        let Some(sketch) = &self.sketch else {
            return;
        };
        let ready = (self.sent..sketch.ready()).filter_map(|part| sketch.drawn(part));
        steps.extend(ready.cloned().map(Box::new).map(Step::Part));
        self.sent = sketch.ready();
    }

    fn close_part(&mut self, steps: &mut Vec<Step>) {
        if let Some(sketch) = &mut self.sketch {
            sketch.close();
        }
        self.send(steps);
    }

    fn close_block(&mut self, things: &mut Things, steps: &mut Vec<Step>) {
        match self.block.take() {
            Some(Block::Sheet { title, rows }) => steps.push(match title {
                Some(title) => Step::Page { title, rows },
                None => Step::Add(rows),
            }),
            Some(Block::Chart { kind, title, bars }) => {
                if let Some(chart) = chart::chart(kind, &title, &bars) {
                    self.build(&chart, things, steps);
                }
            }
            None => {}
        }
    }

    /// График лепится теми же строками, что и любая картина.
    fn build(&mut self, chart: &Chart, things: &mut Things, steps: &mut Vec<Step>) {
        self.start(steps);
        if let Some(sketch) = &mut self.sketch {
            for line in &chart.lines {
                let words: Vec<&str> = line.split_whitespace().collect();
                sketch.line(&words, things);
            }
        }
        self.close_part(steps);
        for (name, text, spot) in &chart.labels {
            let sketch = self.sketch.as_ref();
            let Some(part) = sketch.and_then(|sketch| sketch.find(name)) else {
                continue;
            };
            let home = sketch.and_then(|sketch| sketch.drawn(part));
            let home = home.map_or([0.0; 3], |drawn| drawn.part.place.point([0.0; 3]));
            let spot = match *spot {
                Spot::At(at) => Spot::At(sub(at, home)),
                spot => spot,
            };
            let text = text.as_str().into();
            steps.push(Step::Label { part, text, spot });
        }
        steps.extend(chart.big.iter().map(|big| Step::Big(big.as_str().into())));
    }
}

/// Первое слово строки и остальное. Мозг иногда начинает строку знаком списка или кавычкой кода.
fn first_word(text: &str) -> Option<(String, &str)> {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || "`>*•-".contains(c));
    let text = text.trim_end_matches(|c: char| c.is_whitespace() || c == '`');
    let end = text.find(|c: char| !c.is_ascii_alphabetic());
    let (word, rest) = text.split_at(end.unwrap_or(text.len()));
    let goes_on = rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    if word.is_empty() || goes_on {
        return None;
    }
    let rest = rest.strip_prefix(':').unwrap_or(rest).trim();
    Some((word.to_ascii_lowercase(), rest))
}

fn row(kind: RowKind, text: &str) -> Row {
    Row {
        kind,
        text: cut(text, 400),
    }
}

/// Не больше `most` знаков, и все в одной строке: лист или подпись из сотен строк не поместились бы
/// в память видеокарты.
pub(crate) fn cut(text: &str, most: usize) -> Box<str> {
    let is_plain = |mark: char| !mark.is_control() && !breaks(mark);
    let line = text.chars().take(most);
    let line: String = line.map(|c| if is_plain(c) { c } else { ' ' }).collect();
    line.trim_end().into()
}

/// Рвёт ли этот знак строку, как бы её перевод ни записали.
pub(crate) fn breaks(mark: char) -> bool {
    let feeds = [
        '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    feeds.contains(&mark)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(show: &str) -> Vec<Step> {
        let (mut script, mut things) = (Script::new(""), Things::default());
        let lines = show.lines();
        let mut steps: Vec<Step> = lines
            .flat_map(|line| script.line(line, &mut things))
            .collect();
        steps.extend(script.end(&mut things));
        steps
    }

    #[test]
    fn a_show_becomes_steps_in_the_order_it_was_written() {
        let steps = read(
            "say «Чай остывает быстро.»\n\
             draw чай\n\
             use table\n\
             - use cup on table\n\
             label cup пар\n\
             open cup 40\n\
             что-то непонятное\n\
             page Почему\n\
             item 18:00 ужин\n\
             math Q = m * c\n\
             say Вот и всё.\n\
             row a | b\n",
        );
        let kinds: Vec<&str> = steps
            .iter()
            .map(|step| match step {
                Step::Say(text) if &**text == "Чай остывает быстро." => "фраза",
                Step::Say(_) => "ещё фраза",
                Step::Picture => "картина",
                Step::Part(drawn) if drawn.of.is_none() => "вещь",
                Step::Part(_) => "её часть",
                Step::Label { .. } => "подпись",
                Step::Open { open, .. } if (open - 0.4).abs() < 0.01 => "открыть",
                Step::Page { rows, .. } if rows.len() == 2 => "лист",
                Step::Add(rows) if rows.len() == 1 => "строка",
                _ => "лишнее",
            })
            .filter(|kind| *kind != "её часть")
            .collect();
        let right = "фраза картина вещь вещь подпись открыть лист ещё фраза строка";
        assert_eq!(kinds.join(" "), right);
    }

    #[test]
    fn recorded_shows_lose_nothing() {
        let shows = [
            include_str!("../../scenes/shows/fox.show"),
            include_str!("../../scenes/shows/fridge.show"),
            include_str!("../../scenes/shows/engine.show"),
            include_str!("../../scenes/shows/parabola.show"),
            include_str!("../../scenes/shows/cities.show"),
            include_str!("../../scenes/shows/day.show"),
        ];
        for show in shows {
            let steps = read(show);
            let written = |words: &[&str]| {
                let named = |line: &&str| words.contains(&line.split(' ').next().unwrap());
                show.lines().filter(named).count()
            };
            let made = |is: fn(&Step) -> bool| steps.iter().filter(|step| is(step)).count();
            let chart = written(&["plot", "chart"]) > 0;
            assert_eq!(made(|step| matches!(step, Step::Say(_))), written(&["say"]));
            let things = made(|step| matches!(step, Step::Part(drawn) if drawn.of.is_none()));
            assert!(chart || things == written(&["use", "part", "flow", "waves"]));
            let labels = made(|step| matches!(step, Step::Label { .. }));
            assert!(chart || labels == written(&["label"]));
            let sheets = made(|step| matches!(step, Step::Page { .. } | Step::Add(_)));
            assert_eq!(sheets, written(&["page"]));
        }
    }

    #[test]
    fn a_chart_and_a_plot_are_drawn_by_the_code() {
        let steps = read("chart bars Города\nrow Берлин | 3,8 млн\nrow Прага | 1.3\nrow ? | нет");
        let labels = steps
            .iter()
            .filter(|step| matches!(step, Step::Label { .. }));
        assert_eq!(labels.count(), 5, "число и имя у двух столбцов и название");
        let steps = read("plot 1/(x-1) -2 4");
        let parts = steps.iter().filter(|step| matches!(step, Step::Part(_)));
        assert!(parts.count() >= 3, "оси и кривая, разорванная у единицы");
        assert!(read("plot y+z 0 1\nchart pie\nrow пусто").is_empty());
    }
}
