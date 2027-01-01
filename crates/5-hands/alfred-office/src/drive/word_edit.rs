//! Правка открытого документа Word по номерам абзацев из карты. Номера в задании всё время те
//! же, что в карте: редактор сам помнит, где абзац стоит теперь. Перед каждой операцией документ
//! перечитывается, и тронутый хозяином абзац не меняется; после неё сверяется прочитанное.

use std::ops::Range;

use super::word_map::{Par, Pin, paragraphs, print};
use super::{Com, ComError, Res, Session, Val};

mod blocks;
mod text;
mod write;
pub(super) use text::restart_numbers;
use text::{difference, occurrences, raised, spliced, with_space};

const CHANGED: &str = "документ изменился, пока я работал";
const NO_SUCH: &str = "такого абзаца в карте нет";
const WRONG: &str = "в документе вышло не то, что просили";
const CUT: &str = "абзац виден не целиком, не переписываю";
const OBJECT: &str = "в абзаце картинка, ссылка или поле, текст не трогаю";
const IN_TABLE: &str = "внутри таблицы так не меняю";
const NO_TEXT: &str = "такого текста в документе нет";
const TRACKED: &str = "включена запись исправлений";
/// Вид абзаца, который он может перенять у удалённого соседа.
const SHAPE: [(&str, &str); 11] = [
    ("ParagraphFormat", "Alignment"),
    ("ParagraphFormat", "LineSpacing"),
    ("ParagraphFormat", "FirstLineIndent"),
    ("ParagraphFormat", "LeftIndent"),
    ("ParagraphFormat", "SpaceBefore"),
    ("ParagraphFormat", "SpaceAfter"),
    // Возврат стиля может снять с абзаца и его собственный шрифт.
    ("Font", "Size"),
    ("Font", "Bold"),
    ("Font", "Italic"),
    ("Font", "Underline"),
    ("Font", "Color"),
];
/// Так программа отвечает, когда в куске свойство разное.
const MIXED: f64 = 9_999_999.0;
/// wdOutlineLevelBodyText.
const BODY_LEVEL: f64 = 10.0;

fn fail(why: &str) -> ComError {
    ComError::Failed(why.to_owned())
}

fn int(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Длина в знаках Word: он считает их по UTF-16.
fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Перенос строки внутри абзаца у Word свой; новый абзац текстом не сделать.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\u{b}").replace(['\r', '\n'], "\u{b}")
}

#[derive(Debug, Clone)]
struct Line {
    /// Номер в карте; 0 — появился в этом деле.
    number: usize,
    /// Вставлен после этого абзаца карты (`None` — не вставлен).
    behind: Option<usize>,
    body: String,
    table: usize,
    /// Показан мозгу целиком.
    seen: bool,
    /// Тот же, что в карте или сделан этим делом.
    ours: bool,
}

impl Line {
    fn new(behind: Option<usize>, body: String) -> Self {
        Self {
            number: 0,
            behind,
            body,
            table: 0,
            seen: true,
            ours: true,
        }
    }
}

/// Замена куска абзаца: от и до в знаках Word, чем.
type Piece = (usize, usize, String);

pub(super) struct Editor<O> {
    document: O,
    lines: Vec<Line>,
    /// В конец дописали блоки: хвост дочитать.
    pub(super) grown: bool,
    refuses: Option<&'static str>,
}

impl<O: Clone> Editor<O> {
    pub(super) fn new<C: Com<Obj = O>>(s: &Session<'_, C>, document: &O, pin: &Pin) -> Res<Self> {
        let now = paragraphs(s, document)?;
        // С записью исправлений удалённое остаётся в тексте: ни сверить, ни вернуть.
        let tracked = matches!(
            s.call(document, "TrackRevisions", &[]),
            Ok(Val::Bool(true) | Val::Int(-1))
        );
        let refuses = if tracked {
            Some(TRACKED)
        } else if now.len() == pin.lines.len() {
            None
        } else {
            Some(CHANGED)
        };
        let lines = (1..)
            .zip(now.into_iter().zip(&pin.lines))
            .map(|(number, (par, known))| Line {
                number,
                behind: None,
                ours: print(&par.body) == known.print,
                body: par.body,
                table: known.table,
                seen: known.seen,
            })
            .collect();
        Ok(Self {
            document: document.clone(),
            lines,
            grown: false,
            refuses,
        })
    }

    /// Последний абзац пуст: дописывать можно прямо в него.
    pub(super) fn ends_empty<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>) -> bool {
        self.sync(s).is_ok()
            && self
                .lines
                .last()
                .is_some_and(|l| l.body.is_empty() && l.table == 0)
    }

    /// Сверить память с документом.
    fn sync<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>) -> Res<()> {
        if let Some(why) = self.refuses {
            return Err(fail(why));
        }
        let now: Vec<Par> = paragraphs(s, &self.document)?;
        if self.grown && now.len() >= self.lines.len() {
            let from = self.lines.len();
            self.lines
                .extend(now[from..].iter().map(|p| Line::new(None, p.body.clone())));
        }
        self.grown = false;
        if now.len() != self.lines.len() {
            return Err(fail(CHANGED));
        }
        for (line, par) in self.lines.iter_mut().zip(now) {
            if line.body != par.body {
                line.body = par.body;
                line.ours = false;
            }
        }
        Ok(())
    }

    /// Прочитанное после операции: всё тронутое легло как надо.
    fn settle<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, touched: &[usize]) -> Res<()> {
        self.sync(s).map_err(|_| fail(WRONG))?;
        if touched.iter().all(|&i| self.lines[i].ours) {
            Ok(())
        } else {
            Err(fail(WRONG))
        }
    }

    fn at(&self, number: u32) -> Res<usize> {
        let number = usize::try_from(number).unwrap_or(0);
        self.lines
            .iter()
            .position(|l| number > 0 && l.number == number)
            .ok_or_else(|| fail(NO_SUCH))
    }

    /// Где теперь абзацы карты с `from` по `to`.
    fn places(&self, from: u32, to: Option<u32>) -> Res<Vec<usize>> {
        let mut found = Vec::new();
        for number in from..=to.unwrap_or(from) {
            found.push(self.at(number)?);
        }
        if found.iter().any(|&i| !self.lines[i].ours) {
            return Err(fail(CHANGED));
        }
        found.sort_unstable();
        Ok(found)
    }

    /// То же, но сплошным куском вне таблиц и показанным мозгу целиком.
    fn block(&self, from: u32, to: Option<u32>) -> Res<Range<usize>> {
        let found = self.places(from, to)?;
        let (Some(&a), Some(&z)) = (found.first(), found.last()) else {
            return Err(fail(NO_SUCH));
        };
        if z - a + 1 != found.len() {
            return Err(fail(NO_SUCH));
        }
        if self.lines[a..=z].iter().any(|l| l.table > 0) {
            return Err(fail(IN_TABLE));
        }
        if self.lines[a..=z].iter().any(|l| !l.seen) {
            return Err(fail(CUT));
        }
        Ok(a..z + 1)
    }

    fn paragraph<C: Com<Obj = O>>(&self, s: &Session<'_, C>, i: usize) -> Res<O> {
        s.item(&self.document, "Paragraphs", int(i + 1))
    }

    /// Начало и конец абзаца в знаках документа.
    fn edges<C: Com<Obj = O>>(&self, s: &Session<'_, C>, i: usize) -> Res<(i32, i32)> {
        let range = s.obj(&self.paragraph(s, i)?, "Range", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let edge = |name| s.number(&range, name).map(|n| n as i32);
        Ok((edge("Start")?, edge("End")?))
    }

    fn between<C: Com<Obj = O>>(&self, s: &Session<'_, C>, from: i32, to: i32) -> Res<O> {
        s.obj(&self.document, "Range", &[Val::Int(from), Val::Int(to)])
    }

    /// Абзацы `span` целиком, со знаком последнего.
    fn whole<C: Com<Obj = O>>(&self, s: &Session<'_, C>, span: &Range<usize>) -> Res<O> {
        let from = self.edges(s, span.start)?.0;
        let to = self.edges(s, span.end - 1)?.1;
        self.between(s, from, to)
    }
}
