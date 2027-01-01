//! Разбор контура из SVG: строка `d` становится ломаными.

use std::f32::consts::TAU;

use super::outline::V2;

/// Дальше этого контур не читается: длинный рисунок здесь означает ошибку, а не замысел.
const MOST_POINTS: usize = 1500;
/// То же с координатами: рисуют и в сотнях, и в тысячах, но не в миллионах.
const FARTHEST: f32 = 100_000.0;

/// Контуры из строки `d`. Понимает все команды SVG, большие и малые; пустое, незаконченное и
/// слишком длинное отвечает `None`.
pub fn outline_from_svg(d: &str) -> Option<Vec<Vec<[f32; 2]>>> {
    let mut pen = Pen::default();
    let mut tokens = Tokens(d.trim_start());
    let mut command = None;
    while !tokens.is_empty() {
        if let Some(letter) = tokens.letter() {
            command = Some(letter);
            if letter.eq_ignore_ascii_case(&'z') {
                (pen.at, pen.closed) = (pen.start, true);
                command = None;
                continue;
            }
        }
        command = Some(pen.draw(command?, &mut tokens)?);
        if pen.points() > MOST_POINTS {
            return None;
        }
    }
    pen.lines.retain(|line| line.len() > 2);
    (!pen.lines.is_empty()).then_some(pen.lines)
}

struct Tokens<'a>(&'a str);

impl Tokens<'_> {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn skip(&mut self, bytes: usize) {
        self.0 = self.0[bytes..].trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }

    fn letter(&mut self) -> Option<char> {
        let letter = self.0.chars().next().filter(char::is_ascii_alphabetic)?;
        self.skip(1);
        Some(letter)
    }

    fn number(&mut self) -> Option<f32> {
        let bytes = self.0.as_bytes();
        let mut end = 0;
        let mut dotted = false;
        while let Some(&byte) = bytes.get(end) {
            let sign = matches!(byte, b'-' | b'+');
            let after_power = end > 0 && matches!(bytes[end - 1], b'e' | b'E');
            let fits = byte.is_ascii_digit()
                || (sign && (end == 0 || after_power))
                || (byte == b'.' && !dotted)
                || (matches!(byte, b'e' | b'E') && end > 0 && !after_power);
            if !fits {
                break;
            }
            dotted |= matches!(byte, b'.' | b'e' | b'E');
            end += 1;
        }
        let value = self.0[..end]
            .parse::<f32>()
            .ok()
            .filter(|v| v.abs() <= FARTHEST)?;
        self.skip(end);
        Some(value)
    }

    /// Ноль или единица у дуги. Их пишут и слитно со следующим числом: `a5 5 0 0110 0`.
    fn flag(&mut self) -> Option<bool> {
        let on = match self.0.as_bytes().first()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.skip(1);
        Some(on)
    }

    fn pair(&mut self, from: V2) -> Option<V2> {
        Some([self.number()? + from[0], self.number()? + from[1]])
    }
}

#[derive(Default)]
struct Pen {
    lines: Vec<Vec<V2>>,
    at: V2,
    start: V2,
    /// После `Z` следующая линия начинает новый контур с того же места.
    closed: bool,
    /// Отражение последней опоры кривой: с неё начинается `S`, а у квадратной `T`.
    mirror: V2,
    bounce: V2,
}

/// Длина отрезка, на которые режутся кривые.
const STEP: f32 = 4.0;

impl Pen {
    fn points(&self) -> usize {
        self.lines.iter().map(Vec::len).sum()
    }

    fn line_to(&mut self, to: V2) {
        if std::mem::take(&mut self.closed) {
            self.lines.push(vec![self.start]);
        }
        (self.at, self.mirror, self.bounce) = (to, to, to);
        if let Some(line) = self.lines.last_mut() {
            line.push(to);
        }
    }

    fn curve(&mut self, a: V2, b: V2, to: V2) {
        let from = self.at;
        let gap = |p: V2, q: V2| (p[0] - q[0]).hypot(p[1] - q[1]);
        let long = gap(from, a) + gap(a, b) + gap(b, to);
        let steps = ((long / STEP).ceil() as usize).clamp(2, 400);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            self.line_to(std::array::from_fn(|k| {
                w[0] * from[k] + w[1] * a[k] + w[2] * b[k] + w[3] * to[k]
            }));
        }
        self.mirror = mirrored(b, to);
    }

    /// Квадратная кривая: та же кубическая, у которой обе опоры на пути к одной.
    fn bow(&mut self, mid: V2, to: V2) {
        let toward = |p: V2| std::array::from_fn(|k| p[k] + (mid[k] - p[k]) * 2.0 / 3.0);
        self.curve(toward(self.at), toward(to), to);
        (self.mirror, self.bounce) = (to, mirrored(mid, to));
    }

    /// Дуга эллипса через две точки, как её описывает SVG: середина ищется по радиусам и признакам
    /// «длинная» и «в сторону роста угла». Слишком малые радиусы растут, пока дуга не дотянется.
    fn arc(&mut self, radii: V2, tilt: f32, long: bool, onward: bool, to: V2) {
        let from = self.at;
        let half = [(from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0];
        let [mut a, mut b] = radii.map(f32::abs);
        if a.min(b) < 1e-3 || half[0].hypot(half[1]) < 1e-3 {
            return self.line_to(to);
        }
        let (sin, cos) = tilt.to_radians().sin_cos();
        // Повёрнуто и сжато так, что эллипс стал кругом радиуса 1.
        let spot = [
            (cos * half[0] + sin * half[1]) / a,
            (cos * half[1] - sin * half[0]) / b,
        ];
        let far = spot[0].hypot(spot[1]);
        let grow = far.max(1.0);
        (a, b) = (a * grow, b * grow);
        let spot = spot.map(|v| v / grow);
        let far = far / grow;
        let side = if long == onward { -1.0 } else { 1.0 };
        let off = side * (1.0 - far * far).max(0.0).sqrt() / far;
        let middle = [off * spot[1], -off * spot[0]];
        let start = (spot[1] - middle[1]).atan2(spot[0] - middle[0]);
        let end = (-spot[1] - middle[1]).atan2(-spot[0] - middle[0]);
        let turn = match end - start {
            turn if onward && turn < 0.0 => turn + TAU,
            turn if !onward && turn > 0.0 => turn - TAU,
            turn => turn,
        };
        let steps = (turn.abs() * (a.max(b) / STEP).max(5.0)).ceil();
        let steps = (steps as usize).clamp(2, 400);
        for i in 1..steps {
            let (up, along) = (start + turn * i as f32 / steps as f32).sin_cos();
            let (x, y) = ((middle[0] + along) * a, (middle[1] + up) * b);
            self.line_to([
                cos * x - sin * y + f32::midpoint(from[0], to[0]),
                sin * x + cos * y + f32::midpoint(from[1], to[1]),
            ]);
        }
        self.line_to(to);
    }

    /// Выполнить команду и сказать, какая подразумевается за ней.
    fn draw(&mut self, command: char, tokens: &mut Tokens) -> Option<char> {
        let from = if command.is_ascii_lowercase() {
            self.at
        } else {
            [0.0; 2]
        };
        match command.to_ascii_uppercase() {
            'M' => {
                let to = tokens.pair(from)?;
                self.closed = false;
                self.lines.push(Vec::new());
                self.line_to(to);
                self.start = to;
                return Some(if command == 'm' { 'l' } else { 'L' });
            }
            'L' => {
                let to = tokens.pair(from)?;
                self.line_to(to);
            }
            'H' => {
                let x = tokens.number()? + from[0];
                self.line_to([x, self.at[1]]);
            }
            'V' => {
                let y = tokens.number()? + from[1];
                self.line_to([self.at[0], y]);
            }
            'C' => {
                let (a, b, to) = (tokens.pair(from)?, tokens.pair(from)?, tokens.pair(from)?);
                self.curve(a, b, to);
            }
            'S' => {
                let (b, to) = (tokens.pair(from)?, tokens.pair(from)?);
                self.curve(self.mirror, b, to);
            }
            'Q' => {
                let (mid, to) = (tokens.pair(from)?, tokens.pair(from)?);
                self.bow(mid, to);
            }
            'T' => {
                let to = tokens.pair(from)?;
                self.bow(self.bounce, to);
            }
            'A' => {
                let radii = tokens.pair([0.0; 2])?;
                let tilt = tokens.number()?;
                let (long, clockwise) = (tokens.flag()?, tokens.flag()?);
                let to = tokens.pair(from)?;
                // У нас y смотрит вверх, а у SVG вниз. Признак значит то же, что видит глаз:
                // единица рисует слева направо купол, а не чашу.
                self.arc(radii, -tilt, long, !clockwise, to);
            }
            _ => return None,
        }
        Some(command)
    }
}

/// `p`, отражённая через `at`.
fn mirrored(p: V2, at: V2) -> V2 {
    [2.0 * at[0] - p[0], 2.0 * at[1] - p[1]]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::outline::{Rows, polygon_distance};
    use super::*;

    #[test]
    fn svg_outline_reads_shorthand_and_refuses_rubbish() {
        let square = outline_from_svg("M0 0h10v10H0Z").unwrap();
        assert_eq!(square[0].len(), 4);
        assert!(polygon_distance(&square, [5.0, 5.0]) < -4.9);
        assert!(polygon_distance(&square, [15.0, 5.0]) > 4.9);
        // После `Z` начинается второй контур, а не хвост первого.
        assert_eq!(outline_from_svg("M0 0h9v9zl-9 0v-9z").unwrap().len(), 2);
        // Числа без пробелов, как их пишут редакторы.
        assert!(outline_from_svg("M-1.5.5L10-3 4e0,20z").is_some());
        let far = "M0 0 L3e38 0 L0 9";
        for bad in [
            "",
            "M1",
            "L0 0",
            "M0 0 L1 1",
            "M0 0 A1 1 0 2 0 1 1",
            "я",
            far,
        ] {
            assert!(outline_from_svg(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn arcs_go_the_way_svg_says() {
        let area = |drawn: &str| {
            let lines = outline_from_svg(drawn).unwrap();
            let heights = || lines.iter().flatten().map(|p| p[1]);
            let (low, high) = (heights().fold(0.0, f32::min), heights().fold(0.0, f32::max));
            Rows::new(&lines, low, high).area()
        };
        // Круг из двух половин; короткий и длинный кусок того же круга; слитные признаки.
        for (drawn, expected) in [
            ("M-10 0A10 10 0 0 1 10 0A10 10 0 0 1-10 0Z", 314.2),
            ("M0 0A10 10 0 0 1 10 10Z", 28.5),
            ("M0 0a10 10 0 1110 10Z", 285.6),
            // Радиус мал и растёт до половины расстояния; лежачий эллипс, повёрнутый стоя.
            ("M-10 0A1 1 0 0 0 10 0Z", 157.1),
            ("M0-20A20 5 90 0 1 0 20A20 5 90 0 1 0-20Z", 314.2),
        ] {
            let found = area(drawn);
            assert!((found / expected - 1.0).abs() < 0.02, "{drawn}: {found}");
        }
        let dome = outline_from_svg("M-10 0A10 10 0 0 1 10 0Z").unwrap();
        assert!(dome[0].iter().all(|p| p[1] > -1e-3));
    }
}
