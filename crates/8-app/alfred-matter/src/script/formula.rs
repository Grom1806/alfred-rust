//! Формулы: разобрать строку вида `x^2 - 2x`, посчитать её и записать красиво.
//!
//! Мозг пишет формулы обычными знаками, без особого языка. Что разобрать нельзя, остаётся на листе
//! простым текстом.

/// Длиннее этого формул не бывает.
const LONGEST: usize = 160;

/// Разобранная формула.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Число, как написано.
    Number(Box<str>),
    /// Буква или слово.
    Name(Box<str>),
    /// В скобках.
    Group(Box<Self>),
    /// С минусом впереди.
    Minus(Box<Self>),
    /// Сумма, разность, произведение, дробь, степень, нижний знак.
    Pair(Sign, Box<Self>, Box<Self>),
    /// Функция.
    Call(Function, Box<Self>),
    /// Знак после числа: градус, процент.
    After(Box<Self>, char),
    /// Равно, меньше, стремится; перечисление через запятую.
    Chain(&'static str, Box<Self>, Box<Self>),
}

/// Что стоит между двумя частями формулы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// Сложить.
    Plus,
    /// Вычесть.
    Minus,
    /// Умножить: точка написана или множители просто стоят рядом.
    Times {
        /// Написана ли точка.
        dot: bool,
    },
    /// Разделить: пишется дробью.
    Over,
    /// Возвести в степень.
    Power,
    /// Нижний знак: `x_1`.
    Index,
}

/// Функция, которую умеем считать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Function {
    Sin,
    Cos,
    Tan,
    Ln,
    Log,
    Exp,
    Abs,
    Root,
}

impl Function {
    fn named(word: &str) -> Option<Self> {
        Some(match word {
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "ln" => Self::Ln,
            "log" => Self::Log,
            "exp" => Self::Exp,
            "abs" => Self::Abs,
            "sqrt" => Self::Root,
            _ => return None,
        })
    }

    /// Как она пишется перед скобкой. У модуля и корня вместо имени свой знак.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
            Self::Ln => "ln",
            Self::Log => "log",
            Self::Exp => "exp",
            Self::Abs | Self::Root => "",
        }
    }

    fn of(self, x: f64) -> f64 {
        match self {
            Self::Sin => x.sin(),
            Self::Cos => x.cos(),
            Self::Tan => x.tan(),
            Self::Ln => x.ln(),
            Self::Log => x.log10(),
            Self::Exp => x.exp(),
            Self::Abs => x.abs(),
            Self::Root => x.sqrt(),
        }
    }
}

/// Буквы, у которых есть имя.
const NAMED: [(&str, &str); 12] = [
    ("pi", "π"),
    ("alpha", "α"),
    ("beta", "β"),
    ("gamma", "γ"),
    ("delta", "δ"),
    ("lambda", "λ"),
    ("mu", "μ"),
    ("phi", "φ"),
    ("omega", "ω"),
    ("sigma", "σ"),
    ("Delta", "Δ"),
    ("inf", "∞"),
];

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(Box<str>),
    Name(Box<str>),
    Function(Function),
    Sign(char),
    Relation(&'static str),
}

/// Слова строки. Незнакомый знак значит, что это не формула.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let marks: Vec<char> = text.chars().collect();
    if marks.len() > LONGEST {
        return None;
    }
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&mark) = marks.get(at) {
        let next = marks.get(at + 1).copied();
        let run = |fits: fn(char) -> bool| marks[at..].iter().take_while(|c| fits(**c)).count();
        match mark {
            c if c.is_whitespace() => at += 1,
            c if c.is_ascii_digit() => {
                let mut long = run(|c| c.is_ascii_digit());
                let point = matches!(marks.get(at + long), Some('.' | ','));
                let after = marks.get(at + long + 1);
                if point && after.is_some_and(char::is_ascii_digit) {
                    let tail = marks[at + long + 1..].iter();
                    long += 1 + tail.take_while(|c| c.is_ascii_digit()).count();
                }
                found.push(Token::Number(marks[at..at + long].iter().collect()));
                at += long;
            }
            c if c.is_alphabetic() => {
                let long = run(char::is_alphabetic);
                let word: String = marks[at..at + long].iter().collect();
                let named = NAMED.iter().find(|(name, _)| *name == word);
                if let Some(function) = Function::named(&word) {
                    found.push(Token::Function(function));
                } else if let Some((_, letter)) = named {
                    found.push(Token::Name((*letter).into()));
                } else if word.is_ascii() {
                    // `ab` это a на b, а не слово.
                    let letters = word.chars().map(|c| Token::Name(c.to_string().into()));
                    found.extend(letters);
                } else {
                    found.push(Token::Name(word.into()));
                }
                at += long;
            }
            _ => {
                let pair = match (mark, next) {
                    ('<', Some('=')) => Some("≤"),
                    ('>', Some('=')) => Some("≥"),
                    ('!', Some('=')) => Some("≠"),
                    ('-', Some('>')) => Some("→"),
                    _ => None,
                };
                if let Some(pair) = pair {
                    found.push(Token::Relation(pair));
                    at += 2;
                    continue;
                }
                match mark {
                    '=' => found.push(Token::Relation("=")),
                    '<' => found.push(Token::Relation("<")),
                    '>' => found.push(Token::Relation(">")),
                    '²' => found.extend([Token::Sign('^'), Token::Number("2".into())]),
                    '³' => found.extend([Token::Sign('^'), Token::Number("3".into())]),
                    '×' | '·' => found.push(Token::Sign('*')),
                    ':' => found.push(Token::Sign('/')),
                    '−' => found.push(Token::Sign('-')),
                    '+' | '-' | '*' | '/' | '^' | '_' | '(' | ')' | ',' | ';' | '|' | '°' | '%'
                    | '√' => found.push(Token::Sign(mark)),
                    _ => return None,
                }
                at += 1;
            }
        }
    }
    Some(found)
}

/// Чтение слева направо; `None` значит, что строка не сложилась в формулу.
struct Reader {
    tokens: Vec<Token>,
    at: usize,
}

impl Reader {
    fn next_is(&self, sign: char) -> bool {
        self.tokens.get(self.at) == Some(&Token::Sign(sign))
    }

    fn take(&mut self, sign: char) -> bool {
        let is = self.next_is(sign);
        self.at += usize::from(is);
        is
    }

    /// Равенства и сравнения, между которыми стоят запятые.
    fn all(&mut self) -> Option<Node> {
        let mut left = self.relation()?;
        loop {
            let comma = if self.take(',') {
                ","
            } else if self.take(';') {
                ";"
            } else {
                return Some(left);
            };
            left = Node::Chain(comma, left.into(), self.relation()?.into());
        }
    }

    fn relation(&mut self) -> Option<Node> {
        let mut left = self.sum()?;
        while let Some(Token::Relation(sign)) = self.tokens.get(self.at) {
            let sign = *sign;
            self.at += 1;
            left = Node::Chain(sign, left.into(), self.sum()?.into());
        }
        Some(left)
    }

    fn sum(&mut self) -> Option<Node> {
        let mut left = if self.take('-') {
            Node::Minus(self.product()?.into())
        } else {
            self.take('+');
            self.product()?
        };
        loop {
            let sign = if self.take('+') {
                Sign::Plus
            } else if self.take('-') {
                Sign::Minus
            } else {
                return Some(left);
            };
            left = Node::Pair(sign, left.into(), self.product()?.into());
        }
    }

    fn product(&mut self) -> Option<Node> {
        let mut left = self.power()?;
        loop {
            let sign = if self.take('*') {
                Sign::Times { dot: true }
            } else if self.take('/') {
                Sign::Over
            } else {
                match self.tokens.get(self.at) {
                    Some(
                        Token::Number(_)
                        | Token::Name(_)
                        | Token::Function(_)
                        | Token::Sign('(' | '√'),
                    ) => {}
                    _ => return Some(left),
                }
                Sign::Times { dot: false }
            };
            left = Node::Pair(sign, left.into(), self.power()?.into());
        }
    }

    fn power(&mut self) -> Option<Node> {
        let mut left = self.atom()?;
        loop {
            left = if self.take('^') {
                let less = self.take('-');
                let up = self.atom()?;
                let up = if less { Node::Minus(up.into()) } else { up };
                Node::Pair(Sign::Power, left.into(), up.into())
            } else if self.take('_') {
                Node::Pair(Sign::Index, left.into(), self.atom()?.into())
            } else if self.take('°') {
                Node::After(left.into(), '°')
            } else if self.take('%') {
                Node::After(left.into(), '%')
            } else {
                return Some(left);
            };
        }
    }

    fn atom(&mut self) -> Option<Node> {
        let token = self.tokens.get(self.at)?.clone();
        self.at += 1;
        Some(match token {
            Token::Number(number) => Node::Number(number),
            Token::Name(name) => Node::Name(name),
            Token::Function(function) if self.take('(') => {
                let inside = self.relation()?;
                self.take(')');
                Node::Call(function, inside.into())
            }
            Token::Function(function) => Node::Call(function, self.power()?.into()),
            Token::Sign('√') => Node::Call(Function::Root, self.atom()?.into()),
            Token::Sign('(') => {
                let inside = self.relation()?;
                self.take(')');
                Node::Group(inside.into())
            }
            Token::Sign('|') => {
                let inside = self.relation()?;
                self.take('|');
                Node::Call(Function::Abs, inside.into())
            }
            Token::Sign(_) | Token::Relation(_) => return None,
        })
    }
}

/// Разобрать формулу.
pub fn formula(text: &str) -> Option<Node> {
    let mut reader = Reader {
        tokens: tokens(text)?,
        at: 0,
    };
    let node = reader.all()?;
    (reader.at == reader.tokens.len()).then_some(node)
}

impl Node {
    /// Значение при таком `x`; `NaN`, если в формуле есть другие буквы.
    pub fn at(&self, x: f64) -> f64 {
        match self {
            Self::Number(number) => number.replace(',', ".").parse().unwrap_or(f64::NAN),
            Self::Name(name) => match &**name {
                // Русская х на клавиатуре под рукой, а на вид та же.
                "x" | "х" => x,
                "π" => std::f64::consts::PI,
                "e" => std::f64::consts::E,
                _ => f64::NAN,
            },
            Self::Group(inside) => inside.at(x),
            Self::Minus(inside) => -inside.at(x),
            Self::Pair(sign, a, b) => {
                let (a, b) = (a.at(x), b.at(x));
                match sign {
                    Sign::Plus => a + b,
                    Sign::Minus => a - b,
                    Sign::Times { .. } => a * b,
                    Sign::Over => a / b,
                    Sign::Power => a.powf(b),
                    Sign::Index => f64::NAN,
                }
            }
            Self::Call(function, inside) => function.of(inside.at(x)),
            Self::After(..) => f64::NAN,
            Self::Chain(_, _, right) => right.at(x),
        }
    }

    /// Без внешних скобок: в дроби, в степени и под корнем они лишние.
    pub fn bare(&self) -> &Self {
        match self {
            Self::Group(inside) => inside,
            node => node,
        }
    }
}

/// Записать формулу одной строкой: степени поднятыми цифрами, минус настоящий.
pub fn in_line(text: &str) -> String {
    let text = text.replace("sqrt", "√").replace('*', "·");
    let marks: Vec<char> = raised(&text).chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < marks.len() {
        let letter = |mark: Option<&char>| mark.is_some_and(|c| c.is_alphanumeric());
        let alone = !letter(at.checked_sub(1).and_then(|at| marks.get(at)));
        if marks[at..].starts_with(&['p', 'i']) && alone && !letter(marks.get(at + 2)) {
            out.push('π');
            at += 2;
            continue;
        }
        out.push(if marks[at] == '-' { '−' } else { marks[at] });
        at += 1;
    }
    out
}

/// Поднять степени вида `^2` и `^-3`: дальше это обычные знаки.
pub(crate) fn raised(text: &str) -> String {
    const RAISED: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let mut pieces = text.split('^');
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let (less, rest) = match piece.strip_prefix('-') {
            Some(rest) => ("⁻", rest),
            None => ("", piece),
        };
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            out.push('^');
            out.push_str(piece);
            continue;
        }
        out.push_str(less);
        let up = rest[..digits].bytes();
        out.extend(up.filter_map(|digit| RAISED.get(usize::from(digit - b'0'))));
        out.push_str(&rest[digits..]);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_is_read_the_way_people_write_it() {
        let at = |text: &str, x: f64| formula(text).unwrap().at(x);
        assert!((at("x^2-2x", 3.0) - 3.0).abs() < 1e-9);
        assert!((at("y = 2(x + 1)/4", 3.0) - 2.0).abs() < 1e-9);
        assert!((at("-x² + 3", 2.0) + 1.0).abs() < 1e-9);
        assert!((at("2 sin(pi/2) · 3", 0.0) - 6.0).abs() < 1e-9);
        assert!((at("sqrt(16) + |0 - 3|", 0.0) - 7.0).abs() < 1e-9);
        assert!((at("0,5x", 4.0) - 2.0).abs() < 1e-9);
        assert!(at("a + b", 1.0).is_nan());
        for text in ["", "(", "x +", "= 3", "2 * * 3", "Готово!", "x_"] {
            assert_eq!(formula(text), None, "{text}");
        }
        // Скобки глубже, чем бывает, не роняют программу.
        assert!(formula(&"(".repeat(LONGEST)).is_none());
    }

    #[test]
    fn a_formula_fits_in_one_line() {
        assert_eq!(in_line("x^2-3x+10^-6"), "x²−3x+10⁻⁶");
        assert_eq!(in_line("2*pi*r, spirit"), "2·π·r, spirit");
    }
}
