//! Приёмы для окон: те же роли, но вместо столбцов подписи программы.
//!
//! «Сделай текст красным» выучено нажатием «Красный». Рядом в той же палитре лежит «Синий», и
//! просьбу «сделай текст синим» приём делает сам. Число и слова в кавычках тоже роли. Всё
//! остальное в строках плана (меню, вкладки, клавиши) хозяин не называл: оно постоянное и обязано
//! быть в программе и при повторе.
//!
//! Подписи берутся из карты программы ([`Scene`]), без значений полей. Строки на входе и выходе
//! те же, что пишет мозг, поэтому проверка опасного остаётся у исполнителя.

use serde::{Deserialize, Serialize};

use crate::phrase::{Word, same, words};
use crate::vocabulary::common_in_window;

/// Больше строк в приёме не держим.
const MAX_LINES: usize = 12;
const MAX_WORDS: usize = 40;
/// Больше приёмов не держим: уходит давно не нужный.
const MAX_WAYS: usize = 500;
/// Длиннее подпись хозяин не произносит.
const MAX_LABEL: usize = 6;
const MAX_FITS: usize = 16;

/// Подпись программы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// Как в программе.
    pub name: String,
    /// Соседи одного вида: у них общий предок и одинаковая роль. Число любое, лишь бы общее.
    pub group: u64,
    /// У кнопки есть состояние, как у «Жирный»: простое нажатие выключило бы уже включённое,
    /// поэтому приём берёт только `toggle … = on` и `on`.
    pub toggles: bool,
}

/// Подписи одной программы.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scene {
    /// Порядок не важен.
    pub labels: Vec<Label>,
}

impl Scene {
    fn has(&self, name: &str) -> bool {
        self.labels.iter().any(|l| l.name == name)
    }

    fn toggles(&self, name: &str) -> bool {
        self.labels.iter().any(|l| l.name == name && l.toggles)
    }

    /// Группа подписи; `None`: такой нет или она встречается в разных местах.
    fn group(&self, name: &str) -> Option<u64> {
        let mut all = self.labels.iter().filter(|l| l.name == name);
        let first = all.next()?.group;
        all.next().is_none().then_some(first)
    }

    /// Подпись, которую хозяин назвал этими словами целиком, среди соседей `peer`.
    fn named(&self, said: &[&str], peer: &str) -> Option<&str> {
        let group = self.group(peer)?;
        let mut all = self
            .labels
            .iter()
            .filter(|l| l.group == group && spoken(&l.name, said));
        let one = &*all.next()?.name;
        // Та же подпись в другом месте окна: какую нажмёт исполнитель, неизвестно.
        (all.next().is_none() && self.group(one).is_some()).then_some(one)
    }
}

/// Сказана ли подпись этими словами целиком, в любом падеже.
fn spoken(label: &str, said: &[&str]) -> bool {
    let name = words(label);
    name.len() == said.len() && name.iter().zip(said).all(|(a, b)| same(&a.low, b))
}

/// Почему дело с окном не стало приёмом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// Просьба пуста или слишком длинна, строк нет или слишком много.
    Size,
    /// Строка не про подписи, поля, клавиши и набор текста, или итог зависит от того, что было
    /// включено до неё.
    Line,
    /// Значение, которого хозяин не называл: могло прийти с экрана.
    Unsaid,
    /// Слово просьбы не из обычных: условие, которого в деле нет, или чьё-то имя.
    Word,
    /// Число или слова в кавычках, которые в деле не понадобились.
    Unused,
    /// Ролей нет: дело повторяется только дословно.
    Fixed,
}

/// Кусок просьбы.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Number(String),
    /// Слова в кавычках, как есть.
    Quoted(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Spot {
    Word(String),
    /// Подпись: номер роли и показанный образец, по нему находятся соседи.
    Item(usize, String),
    /// Число и его разделители: где показали целое, дробь или дату вписывать нельзя.
    Number(usize, String),
    Quoted(usize),
}

/// Часть строки плана.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Bit {
    /// Команда, клавиши, знаки между частями.
    Raw(String),
    /// Постоянная подпись: обязана быть в программе.
    Label(String),
    Item(usize),
    Number(usize),
    Quoted(usize),
}

/// Приём для окна одной программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    spots: Vec<Spot>,
    lines: Vec<Vec<Bit>>,
    /// Что прочитать в конце, если это объяснилось словами просьбы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check: Option<Vec<Bit>>,
}

/// Готовое дело для окна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// Строки плана, как от мозга.
    pub lines: Vec<String>,
    /// Проверка итога, если она есть.
    pub check: Option<String>,
    /// Приём уже повторяли, и итог сошёлся. Нет, значит, сказать «сделано» можно только после
    /// чтения итога.
    pub proven: bool,
}

/// Чем заполнились роли.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Fill {
    items: Vec<String>,
    numbers: Vec<String>,
    quoted: Vec<String>,
}

fn tokens(request: &str) -> Vec<Token> {
    let plain = |text: &str, out: &mut Vec<Token>| {
        out.extend(words(text).into_iter().map(|w: Word| match w.figure(text) {
            Some(n) => Token::Number(n),
            None => Token::Word(w.low),
        }));
    };
    let (mut out, mut rest) = (Vec::new(), request);
    while let Some(at) = rest.find(['«', '"', '“', '„']) {
        let open = rest[at..].chars().next().unwrap_or('"');
        let close: &[char] = match open {
            '«' => &['»'],
            '"' => &['"'],
            _ => &['”', '“'],
        };
        let inside = &rest[at + open.len_utf8()..];
        let Some(end) = inside.find(close) else { break };
        plain(&rest[..at], &mut out);
        out.push(Token::Quoted(inside[..end].trim().to_owned()));
        let last = inside[end..].chars().next().map_or(0, char::len_utf8);
        rest = &inside[end + last..];
    }
    plain(rest, &mut out);
    out
}

/// Разделители числа: «1,5» и «01.05.2026» разного вида.
fn marks(number: &str) -> String {
    number.chars().filter(|c| matches!(c, '.' | ',')).collect()
}

/// Строка плана на части: команда, подписи, значение.
struct Parsed<'a> {
    verb: &'a str,
    labels: Vec<&'a str>,
    value: Option<&'a str>,
}

fn parsed(line: &str) -> Option<Parsed<'_>> {
    let (verb, rest) = line.trim().split_once(' ')?;
    let rest = rest.trim();
    // Другое окно и вложенный перевод строки приёму не нужны.
    if rest.is_empty() || rest.contains(" @ ") || rest.contains(char::is_control) {
        return None;
    }
    let (labels, value) = match verb {
        "press" | "select" | "expand" | "on" | "off" => (vec![rest], None),
        "menu" => (rest.split(" > ").map(str::trim).collect(), None),
        "toggle" => match rest.split_once(" = ") {
            Some((name, state)) if ["on", "off"].contains(&state) => (vec![name], Some(state)),
            _ => return None,
        },
        "set" | "field" => {
            let (name, value) = rest.split_once(" = ")?;
            (vec![name], Some(value))
        }
        "text" | "shown" => (Vec::new(), Some(rest.strip_prefix("= ")?)),
        "type" | "key" => (Vec::new(), Some(rest)),
        _ => return None,
    };
    Some(Parsed {
        verb,
        labels,
        value,
    })
}

/// Вывод ролей из просьбы и строк.
struct Study<'a> {
    said: &'a [Token],
    scene: &'a Scene,
    /// Подписи-роли: имя и место в просьбе.
    items: Vec<(String, usize, usize)>,
}

impl Study<'_> {
    /// Где в просьбе названа эта подпись; одно место, и рядом с ней есть соседи.
    fn place(&self, label: &str) -> Option<(usize, usize)> {
        let group = self.scene.group(label)?;
        if self
            .scene
            .labels
            .iter()
            .filter(|l| l.group == group)
            .count()
            < 2
        {
            return None;
        }
        let len = words(label).len();
        if len == 0 || len > MAX_LABEL {
            return None;
        }
        let mut found = (0..=self.said.len().checked_sub(len)?).filter(|at| {
            let said: Option<Vec<&str>> = self.said[*at..at + len]
                .iter()
                .map(|t| match t {
                    Token::Word(w) => Some(&**w),
                    _ => None,
                })
                .collect();
            said.is_some_and(|s| self.scene.named(&s, label) == Some(label))
        });
        let at = found.next()?;
        found.next().is_none().then_some((at, len))
    }

    fn label(&mut self, label: &str) -> Bit {
        if let Some(n) = self.items.iter().position(|i| i.0 == label) {
            return Bit::Item(n);
        }
        let free = |(at, len): &(usize, usize)| {
            let crosses = |i: &(String, usize, usize)| *at < i.1 + i.2 && i.1 < at + len;
            !self.items.iter().any(crosses)
        };
        match self.place(label).filter(free) {
            Some((at, len)) => {
                self.items.push((label.to_owned(), at, len));
                Bit::Item(self.items.len() - 1)
            }
            None => Bit::Label(label.to_owned()),
        }
    }

    /// Значение целиком из просьбы: число или слова в кавычках.
    fn value(&self, value: &str) -> Option<Bit> {
        let quoted = self.said.iter().filter_map(|t| match t {
            Token::Quoted(q) => Some(q),
            _ => None,
        });
        if let Some(n) = quoted.clone().position(|q| q == value) {
            return Some(Bit::Quoted(n));
        }
        let mut numbers = self.said.iter().filter_map(|t| match t {
            Token::Number(n) => Some(n),
            _ => None,
        });
        // Два одинаковых числа: которое из них, не узнать.
        let same = numbers.clone().filter(|n| *n == value).count();
        (same == 1)
            .then(|| numbers.position(|n| n == value).map(Bit::Number))
            .flatten()
    }

    fn line(&mut self, line: &str) -> Result<Vec<Bit>, Unfit> {
        let p = parsed(line).ok_or(Unfit::Line)?;
        let mut out = vec![Bit::Raw(format!("{} ", p.verb))];
        for (n, label) in p.labels.iter().enumerate() {
            if n > 0 {
                out.push(Bit::Raw(" > ".to_owned()));
            }
            if p.verb == "press" && self.scene.toggles(label) {
                return Err(Unfit::Line);
            }
            let bit = self.label(label);
            // Чего нет в карте программы, то пришло из документа: повторить нельзя, хранить тоже.
            if matches!(&bit, Bit::Label(l) if !self.scene.has(l)) {
                return Err(Unfit::Unsaid);
            }
            out.push(bit);
        }
        if let Some(value) = p.value {
            match p.verb {
                "set" | "toggle" | "field" => out.push(Bit::Raw(" = ".to_owned())),
                "text" | "shown" => out.push(Bit::Raw("= ".to_owned())),
                _ => {}
            }
            let fixed = matches!(p.verb, "key" | "toggle");
            out.push(match self.value(value) {
                Some(bit) => bit,
                // Клавиши и «включить» это часть способа, но не с числом из просьбы внутри.
                None if fixed && !self.hides_number(value) => Bit::Raw(value.to_owned()),
                None => return Err(Unfit::Unsaid),
            });
        }
        let hidden = |b: &Bit| matches!(b, Bit::Label(l) if self.hides_number(l));
        if out.iter().any(hidden) {
            return Err(Unfit::Unsaid);
        }
        Ok(out)
    }

    /// Внутри постоянной части стоит число из просьбы: для другого числа она была бы другой.
    fn hides_number(&self, text: &str) -> bool {
        let inside = words(text);
        self.said
            .iter()
            .any(|t| matches!(t, Token::Number(n) if inside.iter().any(|w| w.low == *n)))
    }
}

impl Way {
    /// Вывести приём из одного удачного дела. `check`: что прочитали в конце; не объяснилось
    /// словами просьбы, значит, в приём не идёт.
    ///
    /// # Errors
    /// [`Unfit`]: дело не обобщается.
    pub fn learn(
        request: &str,
        scene: &Scene,
        lines: &[&str],
        check: Option<&str>,
    ) -> Result<Self, Unfit> {
        let said = tokens(request);
        if said.is_empty() || said.len() > MAX_WORDS || lines.is_empty() || lines.len() > MAX_LINES
        {
            return Err(Unfit::Size);
        }
        let mut study = Study {
            said: &said,
            scene,
            items: Vec::new(),
        };
        let made = lines
            .iter()
            .map(|l| study.line(l))
            .collect::<Result<Vec<_>, _>>()?;
        let known = study.items.len();
        let check = check.and_then(|c| study.line(c).ok());
        // Роль нужна делу, а не только проверке.
        study.items.truncate(known);
        let check = check.filter(|c| !c.iter().any(|b| matches!(b, Bit::Item(n) if *n >= known)));

        let mut spots = Vec::new();
        let (mut at, mut numbers, mut quoted) = (0, 0, 0);
        let used = |bit: &Bit| made.iter().flatten().any(|b| b == bit);
        while at < said.len() {
            if let Some(n) = study.items.iter().position(|i| i.1 == at) {
                spots.push(Spot::Item(n, study.items[n].0.clone()));
                at += study.items[n].2;
                continue;
            }
            spots.push(match &said[at] {
                Token::Word(w) => {
                    // Слово с карты программы имени не выдаст: карта и так хранится.
                    let shown = |l: &Label| words(&l.name).iter().any(|x| same(&x.low, w));
                    if !common_in_window(w) && !scene.labels.iter().any(shown) {
                        return Err(Unfit::Word);
                    }
                    Spot::Word(w.clone())
                }
                Token::Number(n) => {
                    numbers += 1;
                    Spot::Number(numbers - 1, marks(n))
                }
                Token::Quoted(_) => {
                    quoted += 1;
                    Spot::Quoted(quoted - 1)
                }
            });
            at += 1;
        }
        if !((0..numbers).all(|n| used(&Bit::Number(n)))
            && (0..quoted).all(|n| used(&Bit::Quoted(n))))
        {
            return Err(Unfit::Unused);
        }
        if spots.iter().all(|s| matches!(s, Spot::Word(_))) {
            return Err(Unfit::Fixed);
        }
        Ok(Self {
            spots,
            lines: made,
            check,
        })
    }

    /// Строки для другой просьбы того же вида. `None`: просьба не та, подписи нет или понять
    /// можно по-разному.
    #[must_use]
    pub fn bind(&self, request: &str, scene: &Scene) -> Option<Done> {
        let said = tokens(request);
        if said.len() > MAX_WORDS {
            return None;
        }
        let mut fills = Vec::new();
        fit(&self.spots, &said, scene, &mut Fill::default(), &mut fills);
        let [fill] = fills.as_slice() else {
            return None;
        };
        let line = |bits: &Vec<Bit>| written(bits, fill, scene);
        let lines: Vec<String> = self.lines.iter().map(line).collect::<Option<_>>()?;
        let flips = |l: &String| l.strip_prefix("press ").is_some_and(|b| scene.toggles(b));
        if lines.iter().any(flips) {
            return None;
        }
        Some(Done {
            lines,
            proven: false,
            check: match &self.check {
                Some(c) => Some(line(c)?),
                None => None,
            },
        })
    }
}

fn written(bits: &[Bit], fill: &Fill, scene: &Scene) -> Option<String> {
    let mut out = String::new();
    for bit in bits {
        out.push_str(match bit {
            Bit::Raw(s) => s,
            Bit::Label(l) => scene.has(l).then_some(l)?,
            Bit::Item(n) => fill.items.get(*n)?,
            Bit::Number(n) => fill.numbers.get(*n)?,
            Bit::Quoted(n) => {
                let text = fill.quoted.get(*n)?;
                // Перевод строки стал бы второй командой, « = » и « @ » частью чужой.
                let plain = !text.contains(char::is_control)
                    && !text.contains(" @ ")
                    && !text.contains(" = ");
                (plain && !text.is_empty()).then_some(text)?
            }
        });
    }
    Some(out)
}

/// Все разборы просьбы по образцу.
fn fit(spots: &[Spot], said: &[Token], scene: &Scene, fill: &mut Fill, out: &mut Vec<Fill>) {
    if out.len() >= MAX_FITS {
        return;
    }
    let Some((spot, rest)) = spots.split_first() else {
        if said.is_empty() && !out.contains(fill) {
            out.push(fill.clone());
        }
        return;
    };
    match (spot, said.first()) {
        (Spot::Word(w), Some(Token::Word(x))) if same(w, x) => {
            fit(rest, &said[1..], scene, fill, out);
        }
        (Spot::Number(_, shown), Some(Token::Number(n))) if marks(n) == *shown => {
            fill.numbers.push(n.clone());
            fit(rest, &said[1..], scene, fill, out);
            fill.numbers.pop();
        }
        (Spot::Quoted(_), Some(Token::Quoted(q))) => {
            fill.quoted.push(q.clone());
            fit(rest, &said[1..], scene, fill, out);
            fill.quoted.pop();
        }
        (Spot::Item(n, shown), Some(Token::Word(_))) => {
            for len in 1..=said.len().min(MAX_LABEL) {
                let Token::Word(_) = &said[len - 1] else {
                    break;
                };
                let slice: Vec<&str> = said[..len]
                    .iter()
                    .filter_map(|t| match t {
                        Token::Word(w) => Some(&**w),
                        _ => None,
                    })
                    .collect();
                let Some(name) = scene.named(&slice, shown) else {
                    continue;
                };
                // Роли в строках названы номером, а в просьбе стоят по-своему.
                let old = fill.items.clone();
                if fill.items.len() <= *n {
                    fill.items.resize(n + 1, String::new());
                }
                name.clone_into(&mut fill.items[*n]);
                fit(rest, &said[len..], scene, fill, out);
                fill.items = old;
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    way: Way,
    used: u64,
    #[serde(default)]
    proven: bool,
}

/// Приёмы одной программы. Хранение на стороне вызывающего: книга сериализуется целиком.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ways {
    kept: Vec<Kept>,
    clock: u64,
}

impl Ways {
    /// Сколько приёмов.
    #[must_use]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Пуста ли книга.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Запомнить дело, итог которого прочитан и верен. Та же просьба, сделанная иначе, заменяет
    /// прежний приём.
    ///
    /// # Errors
    /// [`Unfit`]: дело не обобщается.
    pub fn learn(
        &mut self,
        request: &str,
        scene: &Scene,
        lines: &[&str],
        check: Option<&str>,
    ) -> Result<(), Unfit> {
        let way = Way::learn(request, scene, lines, check)?;
        self.clock += 1;
        let used = self.clock;
        self.kept.retain(|k| k.way.spots != way.spots);
        if self.kept.len() >= MAX_WAYS
            && let Some(old) = (0..self.kept.len()).min_by_key(|i| self.kept[*i].used)
        {
            self.kept.swap_remove(old);
        }
        self.kept.push(Kept {
            way,
            used,
            proven: false,
        });
        Ok(())
    }

    /// Строки для просьбы без мозга. Приёмы дали разное: ничего, решает мозг.
    #[must_use]
    pub fn recall(&self, request: &str, scene: &Scene) -> Option<Done> {
        let mut all = self.kept.iter().filter_map(|k| {
            let done = k.way.bind(request, scene)?;
            Some(Done {
                proven: k.proven,
                ..done
            })
        });
        let first = all.next()?;
        all.all(|d| d.lines == first.lines).then_some(first)
    }

    /// Повтор сверен.
    pub fn worked(&mut self, request: &str, scene: &Scene) {
        self.clock += 1;
        for k in &mut self.kept {
            if k.way.bind(request, scene).is_some() {
                k.used = self.clock;
                k.proven = true;
            }
        }
    }

    /// Повтор не сошёлся: приём забыт. Возвращает, сколько забыто.
    pub fn failed(&mut self, request: &str, scene: &Scene) -> usize {
        let before = self.kept.len();
        self.kept.retain(|k| k.way.bind(request, scene).is_none());
        before - self.kept.len()
    }
}

#[cfg(test)]
mod tests;
