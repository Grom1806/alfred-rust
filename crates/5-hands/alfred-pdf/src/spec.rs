//! Какие страницы: «2-5,8», «last», «3-last».

/// Отобранные страницы, как их назвал план.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSpec(Vec<(Edge, Edge)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    At(usize),
    Last,
}

impl Edge {
    fn parse(word: &str) -> Option<Self> {
        let word = word.trim();
        if word.eq_ignore_ascii_case("last") {
            return Some(Self::Last);
        }
        word.parse().ok().filter(|n| *n > 0).map(Self::At)
    }

    const fn of(self, count: usize) -> usize {
        match self {
            Self::At(n) => n,
            Self::Last => count,
        }
    }
}

impl PageSpec {
    /// Разобрать. Непонятное не угадывается: лишняя страница в чужих руках хуже отказа.
    pub fn parse(text: &str) -> Option<Self> {
        let parts = text
            .split(',')
            .map(|part| {
                let (from, to) = part.split_once(['-', '–']).unwrap_or((part, part));
                Some((Edge::parse(from)?, Edge::parse(to)?))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self(parts))
    }

    /// Номера страниц в том порядке, как названы, без повторов. `None`: какой-то из них в файле
    /// нет.
    pub fn numbers(&self, count: usize) -> Option<Vec<usize>> {
        let mut out = Vec::new();
        for (from, to) in &self.0 {
            let (from, to) = (from.of(count), to.of(count));
            if from == 0 || from > to || to > count {
                return None;
            }
            for n in from..=to {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        Some(out)
    }
}
