//! Дело из нескольких приёмов: просьба режется на части, каждая узнаётся отдельно.
//!
//! «Добавь столбец оборот: выручка на штук, отсортируй по обороту и закрепи шапку» это три
//! приёма, показанных когда-то порознь. План целиком строится до первого действия (так быстрее,
//! чем думать перед каждым: `OSExpert`, arXiv 2603.07978), а исполняется по одной части: таблица
//! читается заново, итог сверяется, и только потом идёт следующая ([`Walk`]).
//!
//! Резать опаснее, чем не резать: оговорка в конце может касаться начала («…, но сначала», «хотя
//! нет», «только на втором листе»). Поэтому всякое слово, которое способно изменить соседнюю
//! часть и не входит в узнанный приём, отдаёт мозгу просьбу целиком.

use std::fmt::Write as _;

use crate::book::Book;
use crate::phrase::{LIMITS, Word, column, words};
use crate::table::{Column, Kind, Table};

/// Больше дел в одной просьбе не раскладываем.
const MAX_PARTS: usize = 6;

/// Чем начинаются дела по-русски: основа, а сама форма обязана быть повелительной.
const VERBS: &str = "\
добав созда сдела поста посчит подсчит рассчит вычисл слож сумм просумм умнож раздел подел отним \
вычт прибав отсорт сортир упоряд расстав распол разлож отфильтр отбер покаж остав спряч скрой убер \
выдел подсвет подсвеч раскрас закрас покрас окрас залей закреп заморо подгон подбер оформ перенес \
перестав передвин подвин помен подним увелич уменьш сниз повыс опуст групп сгрупп запиш вывед напиш \
нарис постро начерт приготов подготов нумер пронумер переимен назов удал сотр очист замен встав \
объедин скопир отправ сохран распечат напечат обвед провед навед накин защит разбей отмет помет \
округл введ впиш задай включ выключ откро закро примен сожм растян выровн повер";
/// Они же по-английски: там повелительная форма это само слово.
const PLAIN_VERBS: &str = "\
add sort make set put show hide highlight freeze draw build format create count sum calculate move \
delete remove filter color colour fill rename insert merge print raise increase decrease group";
/// На «-ть» кончается и неопределённая форма: «надо добавить» делом не начинается.
const INFINITIVES: [&str; 5] = ["ить", "ать", "ять", "нуть", "оть"];
/// Слова между делами.
const JOINTS: &str = "\
и а потом затем еще также далее следом плюс после этого так слушай then and also next";
/// Слова, которые меняют порядок, отменяют или поправляют сказанное.
const TURNS: &str = "\
сначала сперва прежде раньше хотя лучше наоборот отмени забудь верни отставить передумал погоди \
постой стоп ладно точнее вернее или когда пока перед до кроме зато тоже первым заодно \
first before instead actually or when until unless wait cancel undo rather too";
/// Слова, с которыми незнакомая часть может касаться и соседних: «сделай всё это на копии».
const SCOPES: &str = "\
это этом этого этим все всем всех везде оба обе обоих каждый каждой каждого каждом туда там \
both all every everywhere there";
const SCOPE_STEMS: &str = "лист файл книг вкладк копи отдельн sheet file workbook copy";
/// «Его» вместо столбца, который только что появился.
const IT: [&str; 4] = ["его", "нему", "ним", "него"];

/// Просьба узнать приёмы в частях одной просьбы.
pub const CHOOSE_PARTS_SYSTEM: &str = "\
A voice assistant has learned some methods for spreadsheets. The user's request asks for several \
deeds; some of them, listed under `parts`, were not recognised and may ask for a method in other \
words. Each method is named by the words it was learned with, and by its formula if it writes one; \
<...> are the parts that change. Answer with one line for each listed part and nothing else: its \
letter, a colon, the method number, then one value for each different <...> in the order they first \
appear, separated by ` | `, for example `b: 3 | Price | 10`. If one part asks for several deeds, give a \
line with the same letter for each deed, in the order they must be done, and `none` for a deed no \
method does; never leave a deed out. Write a column exactly as in the list of columns; write a number or a name exactly as in the part. If the part leaves out the column or says \
\"it\", take the column of the deed before it.\n\
Choose a method only if doing it, with these values, is the whole part: the same action, direction, \
place, colour and kind, nothing missing and nothing extra. Otherwise, or if you are not sure, or if \
some words of the request change what the part means, answer `none` for it, for example `c: none`. \
A wrong choice changes the user's document; `none` costs nothing.";

/// Часть просьбы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Слова хозяина.
    pub said: String,
    /// То же дело само по себе: «его» заменено столбцом, чужие слова словами приёма. С этими
    /// словами часть исполняется, сверяется и учится.
    pub request: String,
    /// Есть ли на неё приём. По итогу соседних частей это может измениться, поэтому перед самим
    /// делом [`Walk::next`] спрашивает книгу ещё раз.
    pub known: bool,
}

/// Просьба, разложенная на части по порядку исполнения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Просьба целиком.
    pub request: String,
    /// Части; соседние незнакомые уже слиты в одну.
    pub parts: Vec<Part>,
}

/// Что делать сейчас.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Повторить приём: операции, как от мозга.
    Replay {
        /// Слова части: с ними же звать [`Book::worked`] и [`Book::failed`].
        request: String,
        /// Операции для листа, каким он стал.
        ops: String,
    },
    /// Приёма нет: просьба мозгу только об этой части. После сверки её можно выучить.
    Brain {
        /// Слова части, с ними её и учить.
        request: String,
        /// Что сказать мозгу.
        ask: String,
    },
    /// Всё сделано и сверено.
    Done,
    /// Часть не сошлась со сверкой: дальше по плану не идти.
    Stopped {
        /// Что ещё не сделано, начиная с неудавшегося: это решает мозг.
        left: Vec<String>,
    },
}

/// Исполнение плана по одной части. Следующая не выдаётся, пока о прежней не сказано, вышла ли
/// она ([`Walk::checked`]).
#[derive(Debug, Clone)]
pub struct Walk {
    plan: Plan,
    at: usize,
    /// Часть выдана, но ещё не сверена.
    open: bool,
    failed: bool,
    /// Строки данных до повтора: приём строк не добавляет, после него они обязаны быть те же.
    rows: Option<(u32, u32)>,
}

fn listed(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// Повелительная форма: с такого слова начинается дело.
pub(crate) fn orders(word: &str) -> bool {
    let word = word.strip_suffix("те").unwrap_or(word);
    let form = word.ends_with(['и', 'й', 'ь']) && !INFINITIVES.iter().any(|e| word.ends_with(e));
    listed(PLAIN_VERBS, word)
        || (form && VERBS.split_whitespace().any(|v| word.starts_with(v)))
        // «Проранжируй», «транспонируй»: так кончаются только глаголы.
        || (word.ends_with("ируй") && word.chars().count() > 5)
}

/// Дела просьбы: с какого слова по какое. `None`: дело одно или начинается не с дела.
fn deeds(request: &str, words: &[Word]) -> Option<Vec<(usize, usize)>> {
    let joint = |w: &Word| listed(JOINTS, &w.low);
    let first = words.iter().position(|w| !joint(w))?;
    if !orders(&words[first].low) {
        return None;
    }
    let mut out = vec![(first, words.len())];
    for at in first + 1..words.len() {
        let mut end = at;
        while end > first && joint(&words[end - 1]) {
            end -= 1;
        }
        let gap = &request[words[end - 1].to..words[at].from];
        let apart = end < at || gap.contains([',', ';', '.']);
        if apart && orders(&words[at].low) {
            if let Some(last) = out.last_mut() {
                last.1 = end;
            }
            out.push((at, words.len()));
        }
    }
    (2..=MAX_PARTS).contains(&out.len()).then_some(out)
}

/// Таблица после операций: новые столбцы и строка итогов. Остальное покажет настоящий лист.
fn after(table: &Table, ops: &str) -> (Table, Option<String>) {
    let (mut next, mut new) = (table.clone(), None);
    let ops: serde_json::Value = serde_json::from_str(ops).unwrap_or_default();
    for op in ops["ops"].as_array().into_iter().flatten() {
        let head = format!("{}{}", crate::table::letters(next.right() + 1), next.head);
        match op["op"].as_str() {
            Some("range") if op["at"].as_str() == Some(&*head) => {
                if let Some(name) = op["values"][0][0].as_str() {
                    next.columns.push(Column {
                        index: next.right() + 1,
                        name: name.to_owned(),
                        kind: Kind::Number,
                    });
                    new = Some(name.to_owned());
                }
            }
            Some("total") => next.end = next.end.max(next.last + 1),
            _ => {}
        }
    }
    (next, new)
}

/// «Его» словами столбца `it`; `None`: заменять нечего.
fn instead(request: &str, part: &[Word], it: &str) -> Option<String> {
    let from = part.first()?.from;
    let to = part.last()?.to;
    let mut all = part.iter().filter(|w| IT.contains(&&*w.low));
    let one = all.next()?;
    all.next().is_none().then(|| {
        let (before, rest) = (&request[from..one.from], &request[one.to..to]);
        format!("{before}{it}{rest}")
    })
}

/// Слово, из-за которого резать просьбу нельзя.
fn turns(word: &str) -> bool {
    LIMITS.contains(&word) || listed(TURNS, word)
}

/// Есть ли в незнакомой части слово, которое может касаться соседних.
fn far(part: &[Word], table: &Table) -> bool {
    part.iter().enumerate().any(|(n, w)| {
        // «Все расходы»: слово об этом столбце, а не о соседних делах.
        let next = part.get(n + 1).map(std::slice::from_ref);
        let own = w.low.starts_with("вс") && next.is_some_and(|w| column(w, table).is_some());
        turns(&w.low) || (reaches_out(&w.low) && !own)
    })
}

fn reaches_out(word: &str) -> bool {
    listed(SCOPES, word) || SCOPE_STEMS.split_whitespace().any(|s| word.starts_with(s))
}

impl Book {
    /// Просьба из нескольких дел, хотя бы одно из которых выучено. `None`: дело одно, знакомых
    /// нет, незнакомые стоят вразброс (один ответ мозга на всё быстрее) или резать опасно; тогда
    /// просьба идёт обычным путём целиком.
    ///
    /// Незнакомые части ещё может узнать короткий вопрос ([`Self::parts_question`]).
    #[must_use]
    pub fn plan(&self, request: &str, table: &Table) -> Option<Plan> {
        Self::settled(self.cut(request, table)?)
    }

    /// Стоит ли читать таблицу ради [`Self::plan`]: просьба из нескольких дел, и на какое-то по
    /// словам есть приём.
    #[must_use]
    pub fn asks_parts(&self, request: &str) -> bool {
        let words = words(request);
        deeds(request, &words).is_some_and(|cuts| {
            cuts.iter()
                .any(|(a, b)| self.asks(&request[words[*a].from..words[*b - 1].to]))
        })
    }

    /// Части как есть, без слияния незнакомых.
    fn cut(&self, request: &str, table: &Table) -> Option<Plan> {
        let words = words(request);
        let cuts = deeds(request, &words)?;
        let mut parts: Vec<Part> = Vec::new();
        let mut table = table.clone();
        let mut new: Option<String> = None;
        let mut at = 0;
        while at < cuts.len() {
            let from = cuts[at].0;
            // Два глагола одного приёма («сделай жирной и залей синим») сильнее, чем порознь.
            let found = (at..cuts.len()).rev().find_map(|last| {
                let part = &words[from..cuts[last].1];
                let said = &request[part[0].from..part[part.len() - 1].to];
                let whole = new.as_ref().and_then(|it| instead(request, part, it));
                let whole = whole.unwrap_or_else(|| said.to_owned());
                let ops = self.recall(&whole, &table)?;
                Some((last, said, whole, ops))
            });
            if let Some((last, said, whole, ops)) = found {
                (table, new) = after(&table, &ops);
                parts.push(Part {
                    said: said.to_owned(),
                    request: whole,
                    known: true,
                });
                at = last + 1;
            } else {
                let part = &words[from..cuts[at].1];
                if far(part, &table) {
                    return None;
                }
                let said = &request[part[0].from..part[part.len() - 1].to];
                parts.push(Part {
                    said: said.to_owned(),
                    request: said.to_owned(),
                    known: false,
                });
                new = None;
                at += 1;
            }
        }
        // Приём на всю просьбу разом: это не несколько дел.
        (parts.len() > 1).then(|| Plan {
            request: request.to_owned(),
            parts,
        })
    }

    /// Слить соседние незнакомые части. `None`: такой план не быстрее обычного пути.
    fn settled(plan: Plan) -> Option<Plan> {
        if !plan.parts.iter().any(|p| p.known) {
            return None;
        }
        let mut parts: Vec<Part> = Vec::new();
        for part in plan.parts {
            match parts.last_mut() {
                Some(last) if !last.known && !part.known => {
                    last.said = format!("{}, {}", last.said, part.said);
                    last.request.clone_from(&last.said);
                }
                _ => parts.push(part),
            }
        }
        let strange = parts.iter().filter(|p| !p.known).count();
        (strange <= 1 && parts.len() > 1).then_some(Plan {
            request: plan.request,
            parts,
        })
    }

    /// Части для вопроса. Просьбу, которую код разрезать не умеет («а расход пусть будет в
    /// рублях»), режет мозг: она одна часть, и дел в ней несколько.
    fn cut_or_whole(&self, request: &str, table: &Table) -> Option<Plan> {
        let words = words(request);
        if deeds(request, &words).is_some() {
            return self.cut(request, table);
        }
        let several = words.windows(2).any(|w| {
            listed(JOINTS, &w[1].low) || request[w[0].to..w[1].from].contains([',', ';', '.'])
        });
        if !several || far(&words, table) || self.recall(request, table).is_some() {
            return None;
        }
        let part = Part {
            said: request.trim().to_owned(),
            request: request.trim().to_owned(),
            known: false,
        };
        Some(Plan {
            request: request.to_owned(),
            parts: vec![part],
        })
    }

    /// Один короткий вопрос о всех незнакомых частях, вместе с [`CHOOSE_PARTS_SYSTEM`]. `None`:
    /// спрашивать не о чем.
    #[must_use]
    pub fn parts_question(&self, request: &str, table: &Table) -> Option<String> {
        let plan = self.cut_or_whole(request, table)?;
        if plan.parts.iter().all(|p| p.known) {
            return None;
        }
        let mut out = self.listing(request, table)?;
        out.push_str("\nparts:");
        for (letter, part) in ('a'..).zip(&plan.parts) {
            if !part.known {
                let said: Vec<&str> = part.said.split_whitespace().collect();
                let _ = write!(out, "\n{letter}. {}", said.join(" "));
            }
        }
        Some(out)
    }

    /// План с тем, что мозг узнал в незнакомых частях. Каждое значение обязано быть сказано в
    /// самой части; только пропущенный столбец берётся у дела прямо перед ней. Книга между
    /// вопросом и ответом меняться не должна.
    #[must_use]
    pub fn parts_answered(&self, request: &str, reply: &str, table: &Table) -> Option<Plan> {
        let plan = self.cut_or_whole(request, table)?;
        let mut parts: Vec<Part> = Vec::new();
        let mut table = table.clone();
        let mut subject: Option<String> = None;
        for (letter, part) in ('a'..).zip(plan.parts) {
            let found = if part.known {
                None
            } else {
                let lines = reply.lines().filter_map(|l| {
                    let (name, rest) = l.trim().trim_matches('`').split_once(':')?;
                    (name.trim() == letter.to_string()).then_some(rest)
                });
                self.told(
                    request,
                    &part.said,
                    &lines.collect::<Vec<_>>(),
                    &table,
                    subject.as_deref(),
                )
            };
            let made = found.unwrap_or_else(|| vec![part]);
            for part in &made {
                (table, subject) = self.goes(part, &table);
            }
            parts.extend(made);
        }
        Self::settled(Plan {
            request: plan.request,
            parts,
        })
    }

    /// Таблица после части и столбец, о котором она была.
    fn goes(&self, part: &Part, table: &Table) -> (Table, Option<String>) {
        let ops = part.known.then(|| self.recall(&part.request, table));
        let Some(ops) = ops.flatten() else {
            return (table.clone(), None);
        };
        let (next, new) = after(table, &ops);
        (next, new.or_else(|| self.subject(&part.request, table)))
    }

    /// Дела, которые мозг увидел в части `said`. Всё, что он заполнил, хозяин обязан был назвать,
    /// и всё названное обязано войти в какое-то из дел; иначе `None`.
    fn told(
        &self,
        request: &str,
        said: &str,
        lines: &[&str],
        table: &Table,
        it: Option<&str>,
    ) -> Option<Vec<Part>> {
        let part = |known: String| Part {
            said: said.to_owned(),
            request: known,
            known: true,
        };
        if let [line] = lines {
            // Одно дело на просьбу, которую не разрезали: другое потерялось.
            let whole = said == request.trim();
            let one = self.chosen(request, said, line, table, it);
            return one.filter(|_| !whole).map(|c| vec![part(c.known)]);
        }
        if lines.is_empty() || lines.len() > MAX_PARTS {
            return None;
        }
        let words = words(said);
        let orders_in = |w: &[Word]| w.iter().filter(|w| orders(&w.low)).count();
        let (mut table, mut it) = (table.clone(), it.map(str::to_owned));
        let (mut out, mut covered, mut verbs) = (Vec::new(), vec![false; words.len()], 0);
        for line in lines {
            let known = self.worded(request, line)?;
            let made = Part {
                // Где чьи слова, известно только мозгу.
                said: known.clone(),
                ..part(known)
            };
            self.recall(&made.request, &table)?;
            let roles = self.roles(&made.request, &table)?;
            if !roles.said_in(&words, &table, it.as_deref(), &mut covered) {
                return None;
            }
            verbs += orders_in(&crate::phrase::words(&made.request));
            let (next, subject) = self.goes(&made, &table);
            (table, it) = (next, subject);
            out.push(made);
        }
        // Число или столбец ни в одно дело не вошли, или глаголов больше, чем дел.
        let lost = words.iter().zip(&covered).enumerate().any(|(n, (w, c))| {
            !c && (w.number().is_some() || column(&words[n..=n], &table).is_some())
        });
        (!lost && verbs >= orders_in(&words)).then_some(out)
    }
}

impl Walk {
    /// Начать с первой части.
    #[must_use]
    pub fn new(plan: Plan) -> Self {
        Self {
            plan,
            at: 0,
            open: false,
            failed: false,
            rows: None,
        }
    }

    /// Что делать с листом, прочитанным только что. `None`: прежняя часть ещё не сверена.
    #[must_use]
    pub fn next(&mut self, book: &Book, table: Option<&Table>) -> Option<Step> {
        if self.open {
            return None;
        }
        let Some(part) = self.plan.parts.get(self.at) else {
            return Some(Step::Done);
        };
        // Итог под первым столбцом остаётся без подписи, и при новом чтении он похож на данные:
        // сортировка унесла бы его внутрь таблицы.
        let rows = table.map(|t| (t.first, t.last));
        if self.failed || (self.rows.is_some() && self.rows != rows) {
            let left = &self.plan.parts[self.at..];
            return Some(Step::Stopped {
                left: left.iter().map(|p| p.said.clone()).collect(),
            });
        }
        self.open = true;
        let request = part.request.clone();
        let ops = table.and_then(|t| book.recall(&request, t));
        self.rows = rows.filter(|_| ops.is_some());
        Some(match ops {
            Some(ops) => Step::Replay { request, ops },
            None => Step::Brain {
                ask: self.ask(),
                request,
            },
        })
    }

    /// Вышла ли выданная часть, по чтению листа.
    pub fn checked(&mut self, right: bool) {
        if self.open {
            self.open = false;
            self.failed = !right;
            self.at += usize::from(right);
        }
    }

    /// Просьба мозгу об одной части. Вся просьба рядом нужна для смысла: «по нему», «там же».
    fn ask(&self) -> String {
        let said = |parts: &[Part]| {
            let all: Vec<&str> = parts.iter().map(|p| &*p.said).collect();
            all.join("; ")
        };
        let part = &self.plan.parts[self.at];
        let mut out = format!("{}\n(Это часть просьбы «{}».", part.said, self.plan.request);
        let (before, rest) = (
            said(&self.plan.parts[..self.at]),
            said(&self.plan.parts[self.at + 1..]),
        );
        if !before.is_empty() {
            let _ = write!(out, " Уже сделано: {before}.");
        }
        if !rest.is_empty() {
            let _ = write!(out, " Сделают после: {rest}.");
        }
        out.push_str(" Сделай только эту часть.)");
        out
    }
}

#[cfg(test)]
mod tests;
