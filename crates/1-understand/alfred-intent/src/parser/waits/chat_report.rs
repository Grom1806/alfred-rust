//! Отчёт о переписке: «каждое утро в 8 расскажи, что мне написали в телеграме и ватсапе»,
//! «присылай мне утренний отчёт по телеграму», «сделай сейчас отчёт по мессенджеру телеграм».
//!
//! Какие программы читать, называет только хозяин: без имён отчёт не ставится.

use alfred_domain::{AppId, RemindDay, Target, WaitOp, WaitPick, WaitPlan, WaitThen, WaitUntil};

use super::{Waiting, Word, any, found, index};
use crate::parser::day::{Named, dated, without_repeat};
use crate::parser::{MIN_CONFIDENCE_CLOSE, Parser};

/// «Каждое утро» без часа.
const MORNING: u16 = 8 * 60;

/// Просят рассказать, а не сделать что-то ещё.
const TELL: &[&str] = &[
    "расскаж",
    "рассказыв",
    "скажи",
    "говори",
    "доклад",
    "сообща",
    "сообщи",
    "перескаж",
    "пересказ",
    "читай",
    "прочита",
    "присыла",
    "пришли",
    "давай",
    "дай",
    "делай",
    "сделай",
    "готовь",
    "подготов",
    "отчит",
    "хочу",
];
/// Из них те, что просят повторять: «присылай», а не «пришли».
const OFTEN: &[&str] = &[
    "рассказыв",
    "говори",
    "докладыв",
    "сообща",
    "пересказ",
    "читай",
    "присыла",
    "давай",
    "делай",
    "готовь",
    "отчитыва",
];
/// Начала слов «мне написали».
const WROTE: &[&str] = &["написал", "писал", "пишут", "пришл", "прислал"];
const REPORT: &[&str] = &["отчет"];
/// Слова между «написали» и именами программ.
const AROUND: &[&str] = &[
    "в",
    "во",
    "из",
    "с",
    "по",
    "о",
    "об",
    "и",
    "а",
    "также",
    "мне",
    "нам",
    "мои",
    "моих",
    "моим",
    "нового",
    "за",
    "ночь",
    "новых",
    "сообщениях",
    "сообщениям",
    "мессенджере",
    "мессенджеру",
    "пожалуйста",
    "сейчас",
];
/// После «утренний отчёт» без слов о переписке: «утренний отчёт в экселе» это таблица.
const ON_CHATS: &[&str] = &["по", "из", "о", "об", "мне", "пожалуйста", "сейчас"];
/// Начало просьбы, которой отчёт исполняется в свой срок.
const WISH: &str = "сделай утренний отчёт по сообщениям в ";
/// С этих слов идёт уже не список программ: «…, кто писал и что важно».
const CLAUSE: &[&str] = &["что", "кто", "коротко", "кратко", "какие", "самое"];

/// Отказ: «не надо», «без отчёта», «хватит».
const NO: &[&str] = &["не", "без", "хватит", "перестань", "прекрати"];
const CANCEL: &[&str] = &["отмени", "отмените", "отменить", "убери", "сними", "удали"];
/// Отказ и от следующих отчётов.
const FOR_GOOD: &[&str] = &[
    "больше",
    "хватит",
    "перестань",
    "прекрати",
    "совсем",
    "каждый",
    "каждое",
];
/// Остальные слова отказа.
const OFF_REST: &[&str] = &[
    "надо",
    "нужен",
    "нужно",
    "нужны",
    "этот",
    "этого",
    "мой",
    "все",
    "сегодня",
    "на",
    "день",
];
const OFF_STEMS: &[&str] = &["утр", "мессендж", "расписани"];

fn starts(word: &Word<'_>, stems: &[&str]) -> bool {
    stems.iter().any(|s| word.folded.starts_with(s))
}

/// Где кончаются слова о переписке: дальше имена программ. `None`: просят не об этом.
fn about(words: &[Word<'_>]) -> Option<usize> {
    let tells = words.iter().position(|w| starts(w, TELL));
    let to_me = |i: usize| {
        let near = &words[i.saturating_sub(2)..words.len().min(i + 2)];
        near.iter().any(|w| any(w, &["мне", "нам"]))
    };
    let wrote = words
        .iter()
        .enumerate()
        .position(|(i, w)| starts(w, WROTE) && !starts(w, &["пришли"]) && to_me(i));
    if let Some(at) = wrote {
        // «Скажи, что мне написали …», а не «что мне написали …» само по себе.
        return tells.filter(|t| *t < at).map(|_| at + 1);
    }
    let report = words.iter().position(|w| starts(w, REPORT))?;
    let morning = report > 0
        && words[report - 1].folded.starts_with("утренн")
        && words.get(report + 1).is_none_or(|w| any(w, ON_CHATS));
    let chats = |w: &Word<'_>| starts(w, &["мессендж", "сообщен", "переписк", "чат"]);
    (tells.is_some() || report <= 1)
        .then_some(report + 1)
        .filter(|_| morning || words.iter().any(chats))
}

impl Parser {
    /// Программы, названные после `words[..from]`: имя и программа за ним.
    /// Непонятное имя не пропускается молча: тогда список пуст.
    fn named_chats(&mut self, words: &[Word<'_>], from: usize) -> Vec<(Box<str>, AppId)> {
        let mut chats: Vec<(Box<str>, AppId)> = Vec::new();
        let mut i = from;
        while i < words.len() && !any(&words[i], CLAUSE) {
            if any(&words[i], AROUND) {
                i += 1;
                continue;
            }
            let hit = [2, 1].into_iter().find_map(|n| {
                let name: Vec<&str> = words.get(i..i + n)?.iter().map(|w| w.said).collect();
                let app = self.app_named(&name, MIN_CONFIDENCE_CLOSE)?;
                let name = self.report_name(&app, &name.join(" "));
                Some((n, app, name))
            });
            let Some((n, app, name)) = hit else {
                return Vec::new();
            };
            if chats.iter().all(|(_, had)| *had != app) {
                chats.push((name.into(), app));
            }
            i += n;
        }
        chats
    }

    /// Имя программы в расписании. В срок оно разбирается заново: «Microsoft Teams (work or school)»
    /// так не прочтётся, тогда остаётся сказанное хозяином.
    fn report_name(&mut self, app: &AppId, said: &str) -> String {
        let shown = self.catalog.display(app).map(str::to_owned);
        let shown = shown.filter(|shown| {
            let words: Vec<&str> = index(shown).iter().map(|w| w.said).collect();
            words.len() <= 2 && self.app_named(&words, MIN_CONFIDENCE_CLOSE).as_ref() == Some(app)
        });
        shown.unwrap_or_else(|| said.to_lowercase())
    }

    /// Просьба об отчёте или отказ от него. Со сроком она ставится в расписание, без срока её исполняет мозг.
    pub(super) fn chat_report<'a>(&mut self, text: &str, words: &[Word<'_>]) -> Waiting<'a> {
        if let Some(off) = self.report_off(text) {
            if off.today {
                // Пропустить один день расписание не умеет, а снять все хозяин не просил.
                return Waiting::Unclear;
            }
            let about = format!("отчёт о сообщениях {}", off.chats.join(" "));
            let about = Target::new(about.trim());
            let pick = WaitPick::Planned { about, all: false };
            return found(WaitOp::Cancel(pick), None);
        }
        if about(words).is_none() || words.iter().any(|w| any(w, &["не", "если", "когда"]))
        {
            return Waiting::Absent;
        }
        let morning = words
            .iter()
            .any(|w| any(w, &["утро", "утрам"]) || w.folded.starts_with("утренн"));
        let often = words.iter().any(|w| starts(w, OFTEN));
        let daily = RemindDay::Every(RemindDay::ALL);
        let (minute, day, body) = match dated(text) {
            Named::Found(on) => (on.minute, on.day, on.text),
            // «Каждое утро …» без часа; «каждый месяц» расписание не умеет.
            Named::Unclear => match without_repeat(text) {
                Some(body) if morning && !names_hour(text) => (MORNING, daily, body),
                _ => return Waiting::Unclear,
            },
            Named::Absent if often && morning && !names_hour(text) => {
                (MORNING, daily, text.to_owned())
            }
            Named::Absent => {
                return if self.report_now(text).is_some() {
                    Waiting::Unclear
                } else {
                    Waiting::Absent
                };
            }
        };
        let body = index(&body);
        let Some(from) = about(&body) else {
            return Waiting::Unclear;
        };
        let chats = self.named_chats(&body, from);
        let names: Vec<&str> = chats.iter().map(|(said, _)| &**said).collect();
        found(
            WaitOp::Start(WaitPlan {
                until: WaitUntil::Day { minute, day },
                say: None,
                then: Some(WaitThen::ChatReport(Target::new(&names.join(" и ")))),
            }),
            None,
        )
    }

    /// Отчёт нужен сейчас: программы, которые назвал хозяин. Другие слова о переписке («что мне
    /// написали в телеграме») сюда не относятся: их мозг исполняет сам, шаг за шагом.
    ///
    /// Пусто: это просьба из расписания, а программ за её именами сейчас нет. Обычным делом она не
    /// становится: хозяина рядом может не быть, а у мозга были бы все руки.
    pub fn report_now(&mut self, text: &str) -> Option<Vec<(Box<str>, AppId)>> {
        let words = index(text);
        if !words.iter().any(|w| starts(w, REPORT)) {
            return None;
        }
        let from = about(&words)?;
        Some(self.named_chats(&words, from))
            .filter(|chats| !chats.is_empty() || text.starts_with(WISH))
    }

    /// Отказ ли это от отчёта о сообщениях. Чужое слово («не надо отчёт о продажах») значит, что
    /// речь о другом.
    pub fn report_off(&mut self, text: &str) -> Option<ReportOff> {
        let words = index(text);
        let lead = |w: &&Word<'_>| crate::spoken::is_lead(&w.folded);
        let words = &words[words.iter().take_while(lead).count()..];
        let has = |list: &[&str]| words.iter().any(|w| any(w, list));
        let planned = words.iter().any(|w| starts(w, &["расписани"]));
        let report = words.iter().any(|w| starts(w, REPORT));
        let cancels = words.first().is_some_and(|w| any(w, CANCEL));
        let about = if cancels {
            // «Убери отчёт» без других слов может быть и о файле, а «отмени всё расписание»
            // касается и отчёта.
            planned || report && words.iter().any(|w| starts(w, &["утренн", "сообщен"]))
        } else {
            report && has(NO)
        };
        if !about {
            return None;
        }
        let mut chats: Vec<Box<str>> = Vec::new();
        for w in words {
            let known = [NO, CANCEL, FOR_GOOD, OFF_REST, AROUND]
                .iter()
                .any(|l| any(w, l))
                || [OFF_STEMS, REPORT, TELL].iter().any(|l| starts(w, l));
            if !known {
                let app = self.app_named(&[w.said], MIN_CONFIDENCE_CLOSE)?;
                chats.push(self.report_name(&app, w.said).into());
            }
        }
        let today = has(&["сегодня"]);
        Some(ReportOff {
            today,
            for_good: !today && (planned || cancels || has(FOR_GOOD)),
            chats,
        })
    }
}

/// Отказ от отчёта о сообщениях.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportOff {
    /// «Больше не присылай отчёт», «убери отчёт из расписания»: и от следующих, а не только от
    /// того, что вот-вот прозвучит.
    pub for_good: bool,
    /// «Не надо сегодня отчёт»: только от сегодняшнего.
    pub today: bool,
    /// Названные программы; пусто, если не названы.
    pub chats: Vec<Box<str>>,
}

/// Просьба, которой отчёт по расписанию исполняется в свой срок. `chats`: имена программ.
#[must_use]
pub fn report_wish(chats: &str) -> String {
    format!("{WISH}{chats}")
}

/// Назван ли час: «в 8», «к девяти», «в 7:30».
fn names_hour(text: &str) -> bool {
    let words = index(text);
    words.iter().enumerate().any(|(i, w)| {
        any(w, &["в", "к", "на"])
            && words.get(i + 1).is_some_and(|n| {
                crate::parser::number_token(n.said).is_some() || n.said.contains(':')
            })
    })
}
