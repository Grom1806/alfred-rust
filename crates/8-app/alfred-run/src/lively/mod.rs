//! Живые ответы: слова кода каждый раз звучат по-другому.
//!
//! Код отвечает готовой фразой, и на сотый раз она надоедает. Здесь она узнаётся по своему виду
//! («Открыл {name}.»), и вместо неё звучит вариант, который давно не звучал. Варианты сочиняет
//! заранее, пока Альфред молчит, Claude: ему уходят только слова из самого кода, без имён, чисел и
//! прочего, что стояло на местах. Каждый вариант проверяет [`check`]. Нет запаса: звучит фраза
//! кода, ждать здесь нечего.
//!
//! В истории хода, журнале и для мозга остаётся фраза кода; «повтори» говорит то, что прозвучало.

mod check;
mod shape;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use shape::{Shape, find};

/// Служебные реплики самого цикла.
const OWN: [&str; 7] = [
    "Молчу.",
    "Слушаю.",
    "До встречи.",
    "Я вас слушаю.",
    "Делаю.",
    "Ещё думаю.",
    "Простите, я отвлёкся. Повторите, пожалуйста.",
];

/// Запас первого дня: «= фраза кода», под ней варианты. Живёт, пока не сочинено свежее. Он написан
/// и вычитан заранее, поэтому смысл по словам в нём не сверяется: проверка строже, чем нужно ему.
const FIRST_DAY: &str = include_str!("first.txt");
static STOCK: LazyLock<HashMap<&'static str, Vec<&'static str>>> =
    LazyLock::new(|| stock(FIRST_DAY));

static SHAPES: LazyLock<Vec<Shape>> = LazyLock::new(|| {
    let all = alfred_turn::REPLY_SHAPES.iter().chain(&OWN);
    // Осторожные фразы тоже узнаются: иначе их приняли бы за похожую, но обычную.
    all.filter_map(|s| Shape::of(s)).collect()
});

/// Слова кода посреди дела мозга. Всё прочее там говорит мозг, его слов не менять.
const AMID: [&str; 3] = ["Делаю.", "Готово.", "Смотрю в интернете."];

pub(crate) fn is_stock(text: &str) -> bool {
    AMID.contains(&text)
}

/// Вариантов на фразу.
const VARIANTS: usize = 8;
/// Фраз за один разговор с сочинителем.
const AT_ONCE: usize = 40;
/// Столько раз фраза звучит сама, прежде чем ей сочиняют варианты.
const FIRST: u32 = 1;
/// Столько раз звучит каждый вариант, прежде чем он износился.
const WEAR: u32 = 3;
/// Не сочинилось: снова просить, когда фраза прозвучит ещё столько раз.
const AGAIN: u32 = 10;

/// Что сказано сочинителю раз и навсегда.
pub const LIVELY_SYSTEM: &str = "Ты пишешь реплики голосового помощника, спокойного и вежливого, на \
живом русском языке. Тебе дают его фразы под номерами. К каждой придумай 8 других способов сказать \
ровно то же самое, непохожих друг на друга. Правила: смысл тот же, сделанное остаётся сделанным, а \
несделанное несделанным; ничего не добавляй: ни обещаний, ни сомнений, ни вопросов, ни советов. \
Места в фигурных скобках перепиши буква в букву, каждое один раз и в том же порядке; слово перед \
местом тоже не меняй. {name} это название программы: не склоняй его и не согласуй с ним слова по \
роду. Слова, на которых держится смысл (открыл, закрыл, громче, вперёд, выключен), оставь теми же. \
Слова в кавычках «» и латиницу не меняй. К хозяину только на «вы». Коротко: не длиннее исходной \
больше чем в полтора раза. Без тире, смайликов и разметки. Ответ: по строке на вариант, номер \
фразы, вертикальная черта, вариант. Больше ничего.";

#[derive(Debug, Default, Clone)]
struct Entry {
    /// Сколько раз фраза звучала, любым вариантом.
    said: u32,
    /// Когда `said` дойдёт сюда, нужны новые варианты.
    due: u32,
    /// Сочинённое по ходу жизни, важнее запаса первого дня.
    variants: Vec<Box<str>>,
}

impl Entry {
    /// Чем заменить фразу: сначала свежее, оставшиеся места занимает запас первого дня.
    fn others(&self, source: &str) -> Vec<&str> {
        let fresh = self.variants.iter().map(AsRef::as_ref);
        let stock = STOCK.get(source).into_iter().flatten().copied();
        let stock = stock.filter(|s| !self.variants.iter().any(|v| **v == **s));
        fresh.chain(stock).take(VARIANTS).collect()
    }
}

#[derive(Debug)]
struct Kept {
    /// Хозяин просил отвечать одинаково.
    same: bool,
    entries: HashMap<&'static str, Entry>,
    last: Option<Instant>,
    /// С какого места круга начали: после перезапуска первым звучит не всегда одно и то же.
    start: usize,
}

impl Kept {
    /// Фраза кода целиком: какой вариант звучит сейчас. `None`: не узнана или меняться не должна.
    fn other(&mut self, text: &str) -> Option<String> {
        let (at, fills) = find(&SHAPES, text)?;
        let shape = &SHAPES[at];
        if !check::varies(&shape.shown) {
            return None;
        }
        let entry = self.entries.entry(shape.source).or_insert_with(|| Entry {
            due: FIRST,
            ..Entry::default()
        });
        entry.said = entry.said.saturating_add(1);
        // По кругу: фраза кода и все её варианты, поэтому звучит самый давний.
        let others = entry.others(shape.source);
        let turn = (entry.said as usize + self.start) % (others.len() + 1);
        let Some(variant) = turn.checked_sub(1).and_then(|n| others.get(n)) else {
            return Some(text.to_owned());
        };
        Some(shape.fill(variant, &fills))
    }
}

/// Запас вариантов. Копии общие: цикл из него говорит, а фон пополняет.
#[derive(Debug, Clone)]
pub struct Lively {
    kept: Arc<Mutex<Kept>>,
    file: Arc<PathBuf>,
}

/// Просьба к сочинителю и о каких фразах она.
#[derive(Debug)]
pub struct Ask {
    /// Что отправить: только слова из кода.
    pub text: String,
    shapes: Vec<&'static Shape>,
}

/// Вариант сочинителя: к какой фразе и почему не взят (`None`: годен).
#[derive(Debug)]
pub struct Came<'a> {
    at: usize,
    /// Фраза кода.
    pub phrase: &'static str,
    /// Что пришло вместо неё.
    pub variant: &'a str,
    /// Почему не взят.
    pub fault: Option<&'static str>,
}

impl Ask {
    /// Просьба о `count` самых частых фразах, для пробы сочинителя без хозяина.
    #[must_use]
    pub fn sample(count: usize) -> Self {
        let sources = FIRST_DAY.lines().filter_map(|l| l.strip_prefix("= "));
        let shapes = sources.filter_map(|s| SHAPES.iter().find(|shape| shape.shown == s));
        let shapes = shapes.filter(|shape| check::composed(&shape.shown));
        let shapes: Vec<_> = shapes.take(count).collect();
        let mut text = String::new();
        for (n, shape) in shapes.iter().enumerate() {
            let _ = writeln!(text, "{}| {}", n + 1, shape.shown);
        }
        Self { text, shapes }
    }

    /// Разбор ответа: каждый пришедший вариант с приговором проверки.
    #[must_use]
    pub fn judge<'a>(&self, reply: &'a str) -> Vec<Came<'a>> {
        let lines = reply.lines().filter_map(|line| {
            let (n, variant) = line.split_once('|')?;
            let at = n.trim().parse::<usize>().ok()?.checked_sub(1)?;
            let shape = self.shapes.get(at)?;
            let variant = variant.trim();
            Some(Came {
                at,
                phrase: shape.source,
                variant,
                fault: check::fault(&shape.shown, variant),
            })
        });
        lines.collect()
    }
}

impl Lively {
    /// Запас из файла. Файла нет или в нём чужое: пусто.
    #[must_use]
    pub fn kept_in(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let mut kept = read(&text);
        kept.start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.subsec_millis() as usize);
        Self {
            kept: Arc::new(Mutex::new(kept)),
            file: Arc::new(file),
        }
    }

    /// Чем сказать `text` на этот раз. `None`: как есть.
    pub(crate) fn say(&self, text: &str) -> Option<String> {
        // Запас занят фоном: голос не ждёт.
        let mut kept = self.kept.try_lock().ok()?;
        kept.last = Some(Instant::now());
        if kept.same || !check::may_vary(text) {
            return None;
        }
        if let Some(said) = kept.other(text) {
            return Some(said);
        }
        // Дел было несколько: «Открыл Блокнот. Громкость 30.»
        let ends = text.match_indices(". ").map(|(at, _)| at + 1);
        let (mut from, mut said) = (0, Vec::new());
        for to in ends.chain([text.len()]) {
            let part = text[from..to].trim();
            said.push(kept.other(part).unwrap_or_else(|| part.to_owned()));
            from = to;
        }
        (said.len() > 1).then(|| said.join(" "))
    }

    /// Отвечать одинаково или по-разному; выбор переживает перезапуск.
    pub(crate) fn keep_same(&self, same: bool) {
        self.lock().same = same;
        self.save();
    }

    /// Что пора сочинить. `None`: нечего, хозяин просил отвечать одинаково или Альфред говорил
    /// меньше `quiet` назад.
    #[must_use]
    pub fn ask(&self, quiet: Duration) -> Option<Ask> {
        let mut shapes: Vec<(u32, &'static Shape)> = Vec::new();
        let mut text = String::new();
        {
            let mut kept = self.lock();
            if kept.same || kept.last.is_none_or(|t| t.elapsed() < quiet) {
                return None;
            }
            for shape in SHAPES.iter() {
                let entry = kept.entries.get(shape.source);
                let entry = entry.filter(|_| check::composed(&shape.shown));
                if let Some(e) = entry.filter(|e| e.said >= e.due) {
                    shapes.push((e.said, shape));
                }
            }
            shapes.sort_by_key(|(said, _)| std::cmp::Reverse(*said));
            shapes.truncate(AT_ONCE);
            for (n, (_, shape)) in shapes.iter().enumerate() {
                let _ = writeln!(text, "{}| {}", n + 1, shape.shown);
                if let Some(e) = kept.entries.get_mut(shape.source) {
                    e.due = e.said.saturating_add(AGAIN);
                    if !e.variants.is_empty() {
                        let _ = writeln!(text, "(уже надоели: {})", e.variants.join(" "));
                    }
                }
            }
        }
        if shapes.is_empty() {
            return None;
        }
        self.save();
        Some(Ask {
            text,
            shapes: shapes.into_iter().map(|(_, s)| s).collect(),
        })
    }

    /// Взять в запас годное из ответа сочинителя. Сколько вариантов взято и сколько пришло.
    pub fn learn(&self, ask: &Ask, reply: &str) -> (usize, usize) {
        let mut fresh: Vec<Vec<Box<str>>> = vec![Vec::new(); ask.shapes.len()];
        let all = ask.judge(reply);
        for one in all.iter().filter(|c| c.fault.is_none()) {
            let taken = &mut fresh[one.at];
            if taken.len() < VARIANTS && !taken.iter().any(|t| **t == *one.variant) {
                taken.push(one.variant.into());
            }
        }
        let mut took = 0;
        {
            let mut kept = self.lock();
            for (shape, fresh) in ask.shapes.iter().zip(fresh) {
                let entry = kept.entries.entry(shape.source).or_default();
                // Ничего годного: прежние варианты лучше, чем одна и та же фраза.
                if fresh.is_empty() {
                    continue;
                }
                took += fresh.len();
                let round = u32::try_from(fresh.len() + 1).unwrap_or(u32::MAX);
                entry.due = entry.said.saturating_add(round.saturating_mul(WEAR));
                entry.variants = fresh;
            }
        }
        self.save();
        (took, all.len())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self) {
        let text = write(&self.lock());
        let part = self.file.with_extension("part");
        // Не записалось: до перезапуска запас всё равно в памяти.
        let _ = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &*self.file));
    }
}

/// Запас первого дня по фразам кода. Негодное и чужое пропускается, как и в файле хозяина.
fn stock(text: &'static str) -> HashMap<&'static str, Vec<&'static str>> {
    let mut all: HashMap<_, Vec<_>> = HashMap::new();
    let mut now: Option<&Shape> = None;
    for line in text.lines() {
        if let Some(shown) = line.strip_prefix("= ") {
            now = SHAPES.iter().find(|s| s.shown == shown);
        } else if let Some(shape) = now.filter(|s| check::misshapen(&s.shown, line).is_none()) {
            all.entry(shape.source).or_default().push(line);
        }
    }
    all
}

/// Файл запаса: «= сколько звучала, когда просить, фраза», под ней варианты.
fn write(kept: &Kept) -> String {
    let mut out = String::new();
    if kept.same {
        out.push_str("same\n");
    }
    for (source, e) in &kept.entries {
        let _ = writeln!(out, "= {} {} {source}", e.said, e.due);
        for v in &e.variants {
            let _ = writeln!(out, "{v}");
        }
    }
    out
}

fn read(text: &str) -> Kept {
    let mut kept = Kept {
        same: false,
        entries: HashMap::new(),
        last: None,
        start: 0,
    };
    let mut now: Option<&Shape> = None;
    for line in text.lines() {
        if line == "same" {
            kept.same = true;
        } else if let Some(head) = line.strip_prefix("= ") {
            // Фразы, которой в коде больше нет, нет и в запасе.
            let mut parts = head.splitn(3, ' ');
            let mut number = || parts.next().and_then(|n| n.parse::<u32>().ok());
            let (said, due) = (number(), number());
            let source = parts.next().unwrap_or_default();
            now = SHAPES.iter().find(|s| s.source == source);
            if let (Some(shape), Some(said), Some(due)) = (now, said, due) {
                let variants = Vec::new();
                kept.entries.insert(
                    shape.source,
                    Entry {
                        said,
                        due,
                        variants,
                    },
                );
            }
        } else if let Some(shape) = now.filter(|s| check::fault(&s.shown, line).is_none())
            && let Some(e) = kept.entries.get_mut(shape.source)
        {
            e.variants.push(line.into());
        }
    }
    kept
}

/// «Отвечай коротко и одинаково» (`Some(true)`), «отвечай по-разному» (`Some(false)`).
pub(crate) fn asked(text: &str) -> Option<bool> {
    let text = text.to_lowercase().replace('ё', "е");
    let (mut speaks, mut same) = (false, None);
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '-') {
        match word {
            ""
            | "альфред"
            | "alfred"
            | "пожалуйста"
            | "мне"
            | "всегда"
            | "снова"
            | "опять"
            | "и"
            | "коротко"
            | "лучше"
            | "по" => {}
            "отвечай" | "говори" | "разговаривай" => speaks = true,
            "одинаково" => same = Some(true),
            "по-разному" | "разному" | "разными" => same = Some(false),
            "словами" if same == Some(false) => {}
            _ => return None,
        }
    }
    same.filter(|_| speaks)
}

/// Что ответить на такую просьбу.
pub(crate) const fn answer(same: bool) -> &'static str {
    if same {
        "Хорошо, буду отвечать одинаково."
    } else {
        "Хорошо, буду отвечать по-разному."
    }
}
