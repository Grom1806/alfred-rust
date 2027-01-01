//! Фраза кода с пустыми местами: «Открыл {name}.». Что стоит на местах, остаётся на этом компьютере.

/// Кусок фразы.
#[derive(Debug)]
enum Piece {
    Text(&'static str),
    Blank,
}

/// Фраза кода.
#[derive(Debug)]
pub(super) struct Shape {
    /// Как она написана в коде; по этой строке её помнит запас.
    pub(super) source: &'static str,
    /// Она же для сочинителя: у каждого места своё имя.
    pub(super) shown: String,
    /// Места в `shown` по порядку: «{name}».
    blanks: Vec<String>,
    pieces: Vec<Piece>,
    /// Букв и цифр вне мест.
    letters: usize,
}

/// Короче этого фраза с местами состоит почти из них, и узнать её по словам нельзя.
const LETTERS: usize = 5;

impl Shape {
    /// `None`: фразу не узнать или заполнить обратно однозначно нельзя.
    pub(super) fn of(source: &'static str) -> Option<Self> {
        let mut shape = Self {
            source,
            shown: String::new(),
            blanks: Vec::new(),
            pieces: Vec::new(),
            letters: 0,
        };
        let mut rest = source;
        while !rest.is_empty() {
            let open = rest.find('{').unwrap_or(rest.len());
            let (text, tail) = rest.split_at(open);
            if !text.is_empty() {
                shape.letters += text.chars().filter(|c| c.is_alphanumeric()).count();
                shape.shown.push_str(text);
                shape.pieces.push(Piece::Text(text));
            }
            if tail.is_empty() {
                break;
            }
            let (inside, after) = tail.get(1..)?.split_once('}')?;
            let name = inside.split(':').next().unwrap_or_default();
            let blank = if name.is_empty() {
                format!("{{{}}}", shape.blanks.len() + 1)
            } else {
                format!("{{{name}}}")
            };
            // Два места подряд не разделить, а одно имя дважды не различить.
            if matches!(shape.pieces.last(), Some(Piece::Blank)) || shape.blanks.contains(&blank) {
                return None;
            }
            shape.shown.push_str(&blank);
            shape.blanks.push(blank);
            shape.pieces.push(Piece::Blank);
            rest = after;
        }
        (shape.blanks.is_empty() || shape.letters >= LETTERS).then_some(shape)
    }

    /// Сказана ли `text` этой фразой, и что стоит на её местах.
    fn fills<'t>(&self, text: &'t str) -> Option<Vec<&'t str>> {
        let (mut rest, mut fills) = (text, Vec::new());
        let mut open = false;
        for (at, piece) in self.pieces.iter().enumerate() {
            let Piece::Text(want) = piece else {
                open = true;
                continue;
            };
            let found = if !open {
                rest.starts_with(want).then_some(0)
            } else if at + 1 == self.pieces.len() {
                rest.len()
                    .checked_sub(want.len())
                    .filter(|&i| rest.is_char_boundary(i) && rest.ends_with(want))
            } else {
                rest.find(want)
            }?;
            if open {
                fills.push(&rest[..found]);
            }
            rest = &rest[found + want.len()..];
            open = false;
        }
        if open {
            fills.push(rest);
            rest = "";
        }
        // Предложение на месте имени: это уже другая, сложенная из двух, фраза.
        let plain =
            |f: &&str| !f.trim().is_empty() && !f.contains(['?', '\n']) && !f.contains(". ");
        (rest.is_empty() && fills.iter().all(plain)).then_some(fills)
    }

    /// Вариант `variant` с тем, что стояло на местах.
    pub(super) fn fill(&self, variant: &str, fills: &[&str]) -> String {
        let mut said = String::with_capacity(variant.len() * 2);
        let mut rest = variant;
        // Места в варианте идут в том же порядке: это проверено, когда его брали в запас.
        for (blank, fill) in self.blanks.iter().zip(fills) {
            let Some((before, after)) = rest.split_once(blank.as_str()) else {
                break;
            };
            said.push_str(before);
            said.push_str(fill);
            rest = after;
        }
        said.push_str(rest);
        let mut chars = said.chars();
        match chars.next() {
            Some(first) if first.is_lowercase() => first.to_uppercase().chain(chars).collect(),
            _ => said,
        }
    }
}

/// Какой из `shapes` сказана `text`: подходит несколько, берётся та, где своих слов больше.
pub(super) fn find<'t>(shapes: &[Shape], text: &'t str) -> Option<(usize, Vec<&'t str>)> {
    let fits = shapes.iter().enumerate();
    fits.filter_map(|(at, s)| Some((s.letters, at, s.fills(text)?)))
        .max_by_key(|(letters, ..)| *letters)
        .map(|(_, at, fills)| (at, fills))
}
