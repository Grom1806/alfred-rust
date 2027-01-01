//! Привязка: те же роли на другой таблице.

use serde_json::{Map, Value};

use super::{Col, Method, Miss, Node, Piece, Row, Step, Turn};
use crate::phrase::{Fill, LIMITS, MAX_OWN, Spot, Word, column, parses, same, slice, words};
use crate::table::{Column, Table, letters};
use crate::vocabulary::common;

/// Валюты: знак в формате и слова, которыми её называют в просьбе и в шапке.
const MONEY: [(&str, &[&str]); 5] = [
    ("₽", &["₽", "руб", "рубль", "рубли", "rub"]),
    ("$", &["$", "доллар", "usd", "dollar"]),
    ("€", &["€", "евро", "eur", "euro"]),
    ("£", &["£", "фунт", "gbp", "pound"]),
    ("¥", &["¥", "юань", "иена", "cny", "jpy"]),
];

/// Валюта, названная в этих словах.
pub(super) fn money(said: &[Word]) -> Option<&'static str> {
    let names = |list: &[&str]| said.iter().any(|w| list.iter().any(|m| same(m, &w.low)));
    MONEY.iter().find(|(_, list)| names(list)).map(|m| m.0)
}

/// Валюта, которую ставит формат чисел. `[$-419]` это язык, а не доллар.
pub(super) fn money_of(format: &str) -> Option<&'static str> {
    let format = format.replace("[$-", "[").replace("[$", "[").to_lowercase();
    let named = |m: &&(&'static str, &[&str])| {
        format.contains(m.0) || format.contains(m.1[1].trim_end_matches('ь'))
    };
    MONEY.iter().find(named).map(|m| m.0)
}

/// Число просьбы, превращённое в число операции.
pub(super) fn turned(said: &str, turn: Turn) -> Option<f64> {
    let n: f64 = said.parse().ok()?;
    Some(match turn {
        Turn::Same => n,
        Turn::Share => n / 100.0,
        Turn::More => 1.0 + n / 100.0,
        Turn::Less => 1.0 - n / 100.0,
    })
}

/// Число без хвоста двоичных знаков.
fn written(n: f64) -> String {
    let s = format!("{n:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Таблица и роли при повторе.
struct Bound<'a> {
    table: &'a Table,
    fill: Fill,
    each: u32,
}

impl Bound<'_> {
    fn col(&self, col: Col) -> Option<u32> {
        match col {
            Col::Said(n) => self.fill.columns.get(n).copied(),
            Col::First => Some(self.table.left()),
            Col::Last => Some(self.table.right()),
            Col::Next(n) => Some(self.table.right() + n),
            Col::Each => Some(self.each),
        }
    }

    fn row(&self, row: Row) -> Result<u32, Miss> {
        let t = self.table;
        Ok(match row {
            Row::Head => t.head,
            Row::First => t.first,
            Row::Last => t.last,
            Row::Below(n) if t.end == t.last => t.end + n,
            Row::Below(_) => return Err(Miss::Table),
        })
    }

    fn number(&self, n: usize, turn: Turn) -> Result<f64, Miss> {
        self.fill
            .numbers
            .get(n)
            .and_then(|said| turned(said, turn))
            .filter(|n| n.is_finite())
            .ok_or(Miss::Value)
    }

    fn piece(&self, piece: &Piece, out: &mut String) -> Result<(), Miss> {
        match piece {
            Piece::Raw(s) => out.push_str(s),
            Piece::Cell(at) => {
                if at.fixed_col {
                    out.push('$');
                }
                out.push_str(&letters(self.col(at.col).ok_or(Miss::Table)?));
                if at.fixed_row {
                    out.push('$');
                }
                out.push_str(&self.row(at.row)?.to_string());
            }
            Piece::Title(col) => {
                let at = self.col(*col).and_then(|c| self.table.at(c));
                let name = &at.ok_or(Miss::Table)?.name;
                // Операция находит столбец по шапке: двух одинаковых быть не должно.
                self.table.titled(name).ok_or(Miss::Ambiguous)?;
                // Шапка это чужой текст: формулой в ячейке она стать не может.
                if name.starts_with(['=', '+', '-', '@']) {
                    return Err(Miss::Value);
                }
                out.push_str(name);
            }
            Piece::Number(n, turn) => out.push_str(&written(self.number(*n, *turn)?)),
            Piece::Own(n, big) => {
                let own = self.fill.own.get(*n).ok_or(Miss::Value)?;
                // Слова хозяина это данные: формулой или концом строки стать не могут.
                if own.starts_with(['=', '+', '-', '@'])
                    || own.contains(['"', '\\'])
                    || own.chars().any(char::is_control)
                {
                    return Err(Miss::Value);
                }
                let mut chars = own.chars();
                match chars.next() {
                    Some(c) if *big => {
                        out.extend(c.to_uppercase());
                        out.push_str(chars.as_str());
                    }
                    _ => out.push_str(own),
                }
            }
        }
        Ok(())
    }

    fn node(&self, node: &Node) -> Result<Value, Miss> {
        Ok(match node {
            Node::Keep(v) => v.clone(),
            Node::Text(pieces) => {
                let mut out = String::new();
                for p in pieces {
                    self.piece(p, &mut out)?;
                }
                Value::from(out)
            }
            Node::Number(n, turn) => {
                let n = self.number(*n, *turn)?;
                // Целое пишется целым, как его пишет мозг.
                serde_json::from_str(&written(n)).map_err(|_| Miss::Value)?
            }
            Node::Row(row) => Value::from(self.row(*row)?),
            Node::List(list) => list
                .iter()
                .map(|n| self.node(n))
                .collect::<Result<Vec<_>, _>>()?
                .into(),
            Node::Numbers => self
                .table
                .numbers()
                .ok_or(Miss::Kind)?
                .iter()
                .map(|c| Value::from(&*c.name))
                .collect::<Vec<_>>()
                .into(),
            Node::Plot(n) => {
                let column = self.col(Col::Said(*n)).ok_or(Miss::Table)?;
                self.table.plotted(column).ok_or(Miss::Kind)?.into()
            }
            Node::Beside => Value::from(self.table.right() * 70 + 20),
        })
    }

    /// Названные вместе столбцы обязаны стоять подряд и там: иначе в диапазон попадёт чужой.
    fn beside(&self, pairs: &[(usize, usize)]) -> bool {
        pairs.iter().all(|(a, b)| {
            let at = |n: usize| self.fill.columns.get(n);
            matches!((at(*a), at(*b)), (Some(a), Some(b)) if a + 1 == *b)
        })
    }
}

/// Операции ответа без его имени: в имени лежат слова просьбы.
fn operations(reply: &str) -> Option<Value> {
    serde_json::from_str::<Value>(reply)
        .ok()
        .map(|v| v["ops"].clone())
}

/// Кусок формулы для показа, без адресов.
fn shown(piece: &Piece) -> String {
    let col = |c: Col| match c {
        Col::Said(n) => format!("<столбец {}>", n + 1),
        _ => "·".to_owned(),
    };
    match piece {
        Piece::Raw(s) => s.clone(),
        Piece::Cell(at) => col(at.col),
        Piece::Title(c) => col(*c),
        Piece::Number(n, turn) => match turn {
            Turn::Same => format!("<число {}>", n + 1),
            Turn::Share => format!("<число {}>%", n + 1),
            Turn::More => format!("(1+<число {}>%)", n + 1),
            Turn::Less => format!("(1-<число {}>%)", n + 1),
        },
        Piece::Own(n, _) => format!("<название {}>", n + 1),
    }
}

/// Диапазоны от одного названного столбца до другого.
fn pairs(step: &Step) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (_, node) in &step.fields {
        let Node::Text(pieces) = node else { continue };
        for w in pieces.windows(3) {
            if let [Piece::Cell(a), Piece::Raw(colon), Piece::Cell(b)] = w
                && colon == ":"
                && let (Col::Said(a), Col::Said(b)) = (a.col, b.col)
                && a != b
            {
                out.push((a, b));
            }
        }
    }
    out
}

/// Чем заполнены роли одной просьбы: столбцы по шапкам, числа и свои слова.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Roles {
    columns: Vec<String>,
    numbers: Vec<String>,
    own: Vec<String>,
}

impl Roles {
    /// Сказано ли всё это словами `said`. Столбец `it` (о нём было прошлое дело) можно не
    /// называть. Слова, ставшие ролями, отмечаются в `covered`.
    pub(crate) fn said_in(
        &self,
        said: &[Word],
        table: &Table,
        it: Option<&str>,
        covered: &mut [bool],
    ) -> bool {
        let mut mark = |found: Vec<(usize, usize)>| {
            for (from, len) in &found {
                covered[*from..from + len].fill(true);
            }
            !found.is_empty()
        };
        let all = |len: usize, fits: &dyn Fn(&[Word]) -> bool| -> Vec<(usize, usize)> {
            let at = said.windows(len.max(1)).enumerate();
            at.filter(|(_, w)| fits(w)).map(|(n, _)| (n, len)).collect()
        };
        let mut whole = true;
        for name in &self.columns {
            let Some(index) = table.titled(name).map(|c| c.index) else {
                return false;
            };
            let mut found = Vec::new();
            for len in 1..=4 {
                found.extend(all(len, &|w| column(w, table) == Some(index)));
            }
            whole &= mark(found) || it == Some(name);
        }
        for number in &self.numbers {
            whole &= mark(all(1, &|w| w[0].number() == Some(number)));
        }
        for own in &self.own {
            let own = words(own);
            let same = |w: &[Word]| w.iter().zip(&own).all(|(a, b)| a.low == b.low);
            whole &= !own.is_empty() && mark(all(own.len(), &same));
        }
        whole
    }
}

impl Method {
    /// Похожа ли просьба на этот приём. Таблица не нужна: ответ нужен до первого мозга, решает
    /// [`Method::bind`].
    #[must_use]
    pub fn asks(&self, request: &str) -> bool {
        !parses(&self.spots, request, None).is_empty()
    }

    /// Просьба, по которой приём узнают, с номерами ролей, и формулы, если приём их пишет:
    /// «столбец 1 на столбец 2» без формулы можно понять и как умножить, и как разделить.
    #[must_use]
    pub fn title(&self) -> String {
        let role = |s: &Spot| match s {
            Spot::Word(w) => w.clone(),
            Spot::Column(n) => format!("<столбец {}>", n + 1),
            Spot::Number(n) => format!("<число {}>", n + 1),
            Spot::Own(n, _) => format!("<название {}>", n + 1),
        };
        let mut out = self.spots.iter().map(role).collect::<Vec<_>>().join(" ");
        for (_, node) in self.steps.iter().flat_map(|s| &s.fields) {
            if let Node::Text(pieces) = node
                && matches!(pieces.first(), Some(Piece::Raw(s)) if s.starts_with('='))
            {
                out.push_str(" : ");
                out.extend(pieces.iter().map(shown));
            }
        }
        out
    }

    /// Делает ли приём то же самое, как бы его ни просили.
    pub(crate) fn twin(&self, other: &Self) -> bool {
        self.steps == other.steps
    }

    /// Все слова образца обычные: имён и непонятых условий в памяти не остаётся.
    pub(super) fn ordinary(&self) -> bool {
        let known = |s: &Spot| !matches!(s, Spot::Word(w) if !common(w));
        self.spots.iter().all(known)
    }

    /// Сколько слов просьбы есть в образце.
    pub(crate) fn common(&self, said: &[Word]) -> usize {
        let has = |w: &Word| {
            let known = |s: &Spot| matches!(s, Spot::Word(x) if same(x, &w.low));
            self.spots.iter().any(known)
        };
        said.iter().filter(|w| has(w)).count()
    }

    /// Просьба словами приёма: роли заполнены по порядку появления. `None`: их не столько.
    pub(crate) fn worded(&self, roles: &[&str]) -> Option<String> {
        let (mut out, mut at) = (Vec::new(), roles.iter());
        let mut filled: Vec<(&Spot, &str)> = Vec::new();
        for spot in &self.spots {
            let old = filled.iter().find(|(s, _)| *s == spot).map(|f| f.1);
            out.push(match (spot, old) {
                (Spot::Word(w), _) => &**w,
                (_, Some(value)) => value,
                (_, None) => {
                    let value = *at.next()?;
                    filled.push((spot, value));
                    value
                }
            });
        }
        at.next().is_none().then(|| out.join(" "))
    }

    /// Операции для `known`: это просьба `request` словами приёма, так её пересказал мозг. Всё,
    /// что она заполняет, хозяин обязан был назвать сам, и всё названное им (столбцы, числа,
    /// оговорки) обязано войти; иначе `None`.
    /// Столбец `it` (о нём было прошлое дело) можно не называть.
    pub(crate) fn retold(
        &self,
        request: &str,
        known: &str,
        table: &Table,
        it: Option<&str>,
    ) -> Option<String> {
        let it = it.and_then(|name| table.titled(name));
        self.seen_in(request, known, table, it.map(|c| c.index))?;
        self.bind(known, table).ok()
    }

    /// Чем заполнены роли этой просьбы.
    pub(crate) fn roles(&self, request: &str, table: &Table) -> Option<Roles> {
        self.bind(request, table).ok()?;
        let mut fills = parses(&self.spots, request, Some(table)).into_iter();
        let (Some(fill), None) = (fills.next(), fills.next()) else {
            return None;
        };
        let name = |c: &u32| table.at(*c).map(|c| c.name.clone());
        Some(Roles {
            columns: fill.columns.iter().map(name).collect::<Option<_>>()?,
            numbers: fill.numbers,
            own: fill.own,
        })
    }

    /// Единственный столбец, названный в просьбе.
    pub(crate) fn subject(&self, request: &str, table: &Table) -> Option<String> {
        let mut columns = self.roles(request, table)?.columns.into_iter();
        let one = columns.next()?;
        columns.next().is_none().then_some(one)
    }

    /// Приём с названиями любой длины: в ответе на короткий вопрос они отделены, и гадать, где
    /// название кончается, не нужно.
    pub(crate) fn roomy(&self) -> Self {
        let mut wide = self.clone();
        for spot in &mut wide.spots {
            if let Spot::Own(_, most) = spot {
                *most = MAX_OWN;
            }
        }
        wide
    }

    /// Тот же приём для той же просьбы другими словами, при тех же условиях.
    pub(crate) fn reworded(&self, request: &str, known: &str, table: &Table) -> Option<Self> {
        let (spots, fill) = self.seen_in(request, known, table, None)?;
        let made = self.bind(known, table).ok()?;
        let method = Self {
            spots,
            ..self.clone()
        };
        // Роли нумеруются по порядку появления; в другом порядке дело учится заново.
        let method = method
            .numbered(&fill)
            .or_else(|| super::learn(request, table, &made).ok())?;
        if !method.ordinary() {
            return None;
        }
        (operations(&method.bind(request, table).ok()?)? == operations(&made)?).then_some(method)
    }

    /// Просьба хозяина образцом с ролями из `known`. `None`: роль им не названа или названо
    /// лишнее.
    fn seen_in(
        &self,
        request: &str,
        known: &str,
        table: &Table,
        it: Option<u32>,
    ) -> Option<(Vec<Spot>, Fill)> {
        let fills = parses(&self.spots, known, Some(table));
        let [fill] = fills.as_slice() else {
            return None;
        };
        let own: Vec<Vec<String>> = fill
            .own
            .iter()
            .map(|o| words(o).into_iter().map(|w| w.low).collect())
            .collect();
        let said = words(request);
        let limits = |w: &str| {
            LIMITS.contains(&w)
                && !self
                    .spots
                    .iter()
                    .any(|s| matches!(s, Spot::Word(x) if x == w))
        };
        if said.iter().any(|w| limits(&w.low)) {
            return None;
        }
        let mut spots = Vec::new();
        let mut at = 0;
        while at < said.len() {
            let rest = &said[at..];
            let name = own.iter().position(|o| {
                !o.is_empty()
                    && rest.len() >= o.len()
                    && o.iter().zip(rest).all(|(a, b)| *a == b.low)
            });
            let named = || {
                (1..=rest.len().min(4))
                    .rev()
                    .find_map(|n| Some((n, column(&rest[..n], table)?)))
            };
            let (spot, taken) = if let Some(n) = name {
                (Spot::Own(n, own[n].len()), own[n].len())
            } else if let Some(value) = rest[0].number() {
                let n = fill.numbers.iter().position(|x| x == value)?;
                (Spot::Number(n), 1)
            } else if let Some((taken, c)) = named() {
                (
                    Spot::Column(fill.columns.iter().position(|x| *x == c)?),
                    taken,
                )
            } else {
                (Spot::Word(rest[0].low.clone()), 1)
            };
            spots.push(spot);
            at += taken;
        }
        let has = |spot: &dyn Fn(&Spot) -> bool| spots.iter().any(spot);
        let all = (0..fill.columns.len())
            .all(|n| has(&|s| *s == Spot::Column(n)) || it == Some(fill.columns[n]))
            && (0..fill.numbers.len()).all(|n| has(&|s| *s == Spot::Number(n)))
            && (0..own.len()).all(|n| has(&|s| matches!(s, Spot::Own(x, _) if *x == n)));
        all.then(|| (spots, fill.clone()))
    }

    /// Все роли стоят в образце, и впервые по порядку; иначе `None`.
    fn numbered(self, fill: &Fill) -> Option<Self> {
        let in_order = |list: Vec<usize>, all: usize| {
            let mut seen = 0;
            for n in list {
                if n > seen {
                    return false;
                }
                seen = seen.max(n + 1);
            }
            seen == all
        };
        let of = |pick: fn(&Spot) -> Option<usize>| self.spots.iter().filter_map(pick).collect();
        let fits = in_order(
            of(|s| match s {
                Spot::Column(n) => Some(*n),
                _ => None,
            }),
            fill.columns.len(),
        ) && in_order(
            of(|s| match s {
                Spot::Number(n) => Some(*n),
                _ => None,
            }),
            fill.numbers.len(),
        ) && in_order(
            of(|s| match s {
                Spot::Own(n, _) => Some(*n),
                _ => None,
            }),
            fill.own.len(),
        );
        fits.then_some(self)
    }

    /// Те же операции для другой просьбы и таблицы, в том виде, в каком их пишет мозг.
    ///
    /// # Errors
    /// [`Miss`]: просьба другая, понята двояко или таблица не подходит.
    pub fn bind(&self, request: &str, table: &Table) -> Result<String, Miss> {
        if !table.sound() {
            return Err(Miss::Table);
        }
        let mut made: Option<Vec<Value>> = None;
        let mut why = Miss::Request;
        for fill in parses(&self.spots, request, Some(table)) {
            match self.fill(fill, table) {
                Ok(ops) if made.as_ref().is_some_and(|m| *m != ops) => {
                    return Err(Miss::Ambiguous);
                }
                Ok(ops) => made = Some(ops),
                Err(miss) => why = miss,
            }
        }
        let ops = made.ok_or(why)?;
        let said = words(request);
        let mut name = slice(request, &said);
        if let Some((at, _)) = name.char_indices().nth(70) {
            name.truncate(at);
        }
        Ok(serde_json::json!({ "name": name, "ops": ops }).to_string())
    }

    fn fill(&self, fill: Fill, table: &Table) -> Result<Vec<Value>, Miss> {
        let fits =
            fill.columns.len() == self.kinds.len()
                && fill.columns.iter().zip(&self.kinds).all(|(c, kind)| {
                    kind.is_none_or(|k| table.at(*c).is_some_and(|c| c.kind == k))
                });
        if !fits {
            return Err(Miss::Kind);
        }
        // Два имени в просьбе это два разных столбца.
        let mut seen = fill.columns.clone();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != fill.columns.len() {
            return Err(Miss::Ambiguous);
        }
        // Рубли в столбец с долларами не ставятся.
        let other = |c: &Column| {
            let touched = fill.columns.is_empty() || fill.columns.contains(&c.index);
            let head = money(&words(&c.name));
            touched && head.is_some_and(|m| self.money.as_deref().is_some_and(|own| own != m))
        };
        if table.columns.iter().any(other) {
            return Err(Miss::Table);
        }
        // Новый столбец с именем старого запутал бы и хозяина, и следующие операции.
        if fill.own.iter().any(|own| table.titled(own).is_some()) {
            return Err(Miss::Ambiguous);
        }
        let mut bound = Bound {
            table,
            fill,
            each: 0,
        };
        let mut ops = Vec::new();
        for step in &self.steps {
            if !bound.beside(&pairs(step)) {
                return Err(Miss::Table);
            }
            let each: Vec<u32> = if step.each {
                let all = table.numbers().ok_or(Miss::Kind)?;
                all.iter().map(|c| c.index).collect()
            } else {
                vec![0]
            };
            if each.is_empty() {
                return Err(Miss::Kind);
            }
            for column in each {
                bound.each = column;
                let mut op = Map::new();
                for (name, node) in &step.fields {
                    op.insert(name.clone(), bound.node(node)?);
                }
                ops.push(Value::Object(op));
            }
        }
        Ok(ops)
    }
}
