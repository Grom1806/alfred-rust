//! «Достань код из почты» и ответ на «Вставить?». Код лежит в кармане, здесь его нет ни в одном
//! виде; вопрос со словами отправителя слышит только хозяин, см. `alfred-exec`, `mail_code.rs`.

use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_domain::{Channel, Origin};
use alfred_exec::{CancelToken, Clock, ForeignText, IntentLog, MailCode};
use alfred_pocket::CodeOffer;

use crate::engine::{TurnEngine, is_consent_answer, is_yes};
use crate::input::{TurnInput, TurnReply};
use crate::sign_in::said;

/// Столько вопрос о коде ждёт: письмо и страницу хозяин ещё сверяет глазами.
const CODE_TTL: Duration = Duration::from_secs(60);
/// После отправки пароля письму нужно время дойти.
const LETTER_COMES: Duration = Duration::from_secs(5);

/// Что показать в окне вопроса о коде. Самого кода здесь нет, см. [`TurnEngine::show_code`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeCard {
    /// Куда код встанет: «github.com», «steam».
    pub place: Box<str>,
    /// От кого коды, новые первыми. Обычно один.
    pub rows: Vec<CodeRow>,
    /// До этой минуты ждём ответа. По ней же новый вопрос отличается от прежнего.
    pub until: Instant,
}

/// Код одного отправителя.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRow {
    /// Имя, которое написал сам отправитель: только показать хозяину.
    pub from: Box<str>,
    /// Как давно пришло письмо, если видно.
    pub ago: Option<Duration>,
    /// Похоже, что прислало то самое место, куда вставляем.
    pub ours: bool,
}

/// Что хозяин нажал в окне вопроса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeClick {
    /// Вставить код из этой строки, счёт с нуля.
    Put(usize),
    /// Закрыть, ничего не вставляя.
    Close,
}

const VERBS: &[&str] = &[
    "достань",
    "возьми",
    "забери",
    "найди",
    "вставь",
    "введи",
    "впиши",
    "подставь",
    "вставить",
];
const CODE: &[&str] = &["код", "кода"];
const LETTER: &[&str] = &["почты", "почте", "почту", "письма", "письме"];
const JOINT: &[&str] = &[
    "из",
    "в",
    "на",
    "с",
    "мне",
    "сюда",
    "туда",
    "поле",
    "для",
    "входа",
];

/// `Some(true)`: названа и почта. «Вставь код» говорят и о программе, поэтому без почты нужна ещё
/// страница, которая просит код.
fn wish(text: &str) -> Option<bool> {
    let low = text.to_lowercase();
    let words = said(&low);
    let any = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let ours = |w: &&str| [VERBS, CODE, LETTER, JOINT].iter().any(|l| l.contains(w));
    (any(VERBS) && any(CODE) && words.iter().all(ours)).then(|| any(LETTER))
}

/// Какой код из нескольких назвал хозяин: «код от стима», «второй», «последний».
fn chosen(text: &str, all: &[CodeOffer]) -> Option<usize> {
    const NTH: &[&[&str]] = &[
        &["первый", "последний", "верхний", "новый"],
        &["второй"],
        &["третий"],
    ];
    const AROUND: &[&str] = &["от", "из", "код", "вставь", "давай", "тот", "который"];
    let low = text.to_lowercase();
    let words: Vec<&str> = said(&low)
        .into_iter()
        .filter(|w| !AROUND.contains(w))
        .collect();
    let [_, ..] = words[..] else {
        return None;
    };
    if let [one] = words[..]
        && let Some(i) = NTH.iter().position(|n| n.contains(&one))
    {
        return (i < all.len()).then_some(i);
    }
    let named = |offer: &CodeOffer| {
        let sender: Vec<Vec<String>> = offer
            .sender()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut ways = alfred_fuzzy::spoken(w);
                ways.push(w.to_lowercase());
                ways
            })
            .collect();
        let same = |w: &str| {
            let ways = sender.iter().flatten();
            ways.into_iter()
                .any(|s| alfred_fuzzy::same_name(w, s, true))
        };
        // Все слова ответа об отправителе: «дискорд закрой» это новая просьба.
        words.iter().all(|w| same(w))
    };
    let mut fits = (0..all.len()).filter(|i| named(&all[*i]));
    fits.next().filter(|_| fits.next().is_none())
}

/// Вопрос хозяину: в нём имена отправителей, мозгу его не отдавать.
fn question(all: &[CodeOffer]) -> String {
    if let [one] = all {
        return one.question();
    }
    let names: Vec<String> = all.iter().map(|o| format!("«{}»", o.sender())).collect();
    let place = all.first().map_or("", CodeOffer::place);
    format!(
        "Пришли коды от {}. Какой из них для {place}, по письмам не видно. От кого вставить?",
        names.join(", ")
    )
}

/// Названы ли код и почта: такую фразу разбирает код.
pub(crate) fn names_mail(text: &str) -> bool {
    wish(text) == Some(true)
}

fn told(end: &MailCode) -> String {
    let text = match end {
        // Сам вопрос идёт отдельно, см. `code_command`.
        MailCode::Ask(_) => "Код нашёл.",
        MailCode::NoCode(why) => {
            let why = why.to_string();
            let mut rest = why.chars();
            let first = rest.next().map(|c| c.to_uppercase().to_string());
            return format!("{}{}.", first.unwrap_or_default(), rest.as_str());
        }
        MailCode::NoField => "Не вижу впереди поля для кода.",
        MailCode::Closed => "Сюда код вводите сами.",
        MailCode::NotOpened => "Не смог открыть почту.",
        MailCode::MailLogin => "Сначала войдите в почту, она открыта. Потом скажите ещё раз.",
        MailCode::Used => {
            "Последний код уже вставлен, нового письма пока нет. Попросите сайт прислать ещё один."
        }
        MailCode::NoLetter => {
            "Свежего письма пока нет. Подождите немного и скажите ещё раз «достань код из почты»."
        }
        MailCode::Away => "Код нашёл. Откройте страницу входа и скажите «вставь код».",
        MailCode::Owner => "Вижу, вы взялись сами. Не мешаю.",
        MailCode::Cancelled => "Остановил.",
        MailCode::NoPocket => "Коды из почты в этой сборке ещё не работают.",
    };
    text.to_owned()
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Хозяин за этим ПК: издалека, от мозга и из чужого текста код не ставится.
    pub(crate) fn at_the_desk(input: TurnInput<'_>) -> bool {
        matches!(input.origin, Origin::Owner { channel } if channel != Channel::Remote)
    }

    /// Ответ на «Вставить?» или «От кого вставить?». Любая другая фраза снимает вопрос.
    pub(crate) fn code_answer(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        let (all, until) = self.code.take()?;
        if !Self::at_the_desk(input) {
            return None;
        }
        let low = input.text.to_lowercase();
        let yes = is_yes(input.text) || matches!(said(&low)[..], ["вставь" | "вставляй"]);
        // «Нет» и «да» раньше имён: отправителя могут звать «Net».
        let named = chosen(input.text, &all).filter(|_| !is_consent_answer(input.text));
        let click = match named {
            Some(i) => CodeClick::Put(i),
            None if yes && all.len() == 1 => CodeClick::Put(0),
            // «Да» на вопрос «от кого?»: наугад не выбираем и вопрос не снимаем.
            None if yes => {
                self.code = Some((all, until));
                return Some(
                    self.told_reply("Назовите, от кого, или скажите «первый».".to_owned()),
                );
            }
            None if is_consent_answer(input.text) => CodeClick::Close,
            None => return None,
        };
        Some(self.code_done(all, until, click))
    }

    fn code_done(&mut self, all: Vec<CodeOffer>, until: Instant, click: CodeClick) -> TurnReply {
        let offer = match click {
            CodeClick::Put(i) => all.into_iter().nth(i),
            CodeClick::Close => return self.told_reply("Хорошо, не вставляю.".to_owned()),
        };
        let text = match offer.filter(|_| Instant::now() <= until) {
            None => crate::engine::QUESTION_STALE.to_owned(),
            Some(offer) => match self.exec.put_code(offer) {
                Ok(()) => "Вставил. Если дальше само не пошло, нажмите Enter.".to_owned(),
                Err(why) => format!("Не вставил: {why}."),
            },
        };
        self.told_reply(text)
    }

    /// Ответ ли это на вопрос, который сейчас ждёт: «да», «нет» или, от кого взять код.
    pub fn answers_question(&self, text: &str) -> bool {
        let code = self.code.as_ref();
        self.awaiting_consent() && is_consent_answer(text)
            || code.is_some_and(|(all, _)| chosen(text, all).is_some())
    }

    /// Окно вопроса о коде. `None`: вопроса нет, окно убрать.
    pub fn code_card(&self) -> Option<CodeCard> {
        let (all, until) = self.code.as_ref()?;
        let now = Instant::now();
        if now > *until {
            return None;
        }
        let row = |o: &CodeOffer| CodeRow {
            from: o.sender().into(),
            ago: o.came().map(|at| now.saturating_duration_since(at)),
            ours: o.suits(),
        };
        Some(CodeCard {
            place: all.first()?.place().into(),
            rows: all.iter().map(row).collect(),
            until: *until,
        })
    }

    /// Нарисовать хозяину код строки `row` окна вопроса. Значение не хранить, не журналировать, не
    /// класть в буфер обмена; снимок окна мозгу не давать. `false`: показывать нечего.
    pub fn show_code(&self, row: usize, window: impl FnOnce(&str)) -> bool {
        let offer = self.code.as_ref().and_then(|(all, _)| all.get(row));
        offer.is_some_and(|o| self.exec.show_code(o, window))
    }

    /// Хозяин нажал кнопку в окне вопроса. Только на настоящее нажатие в окне Альфреда.
    pub fn code_click(&mut self, click: CodeClick) -> TurnReply {
        match self.code.take() {
            Some((all, until)) => self.code_done(all, until, click),
            None => self.told_reply(crate::engine::QUESTION_STALE.to_owned()),
        }
    }

    /// Просьба достать код. `None`: не она, дальше обычный ход.
    pub(crate) fn code_command(
        &mut self,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> Option<TurnReply> {
        let mail = wish(input.text).filter(|_| Self::at_the_desk(input))?;
        self.exec.turn_events(true);
        let end = self.exec.mail_code(mail, cancel);
        self.exec.turn_events(false);
        self.exec.end_task();
        if !mail && matches!(end, MailCode::NoField | MailCode::NoPocket) {
            return None;
        }
        Some(self.code_found(end))
    }

    /// Вход, который хозяин просил, дошёл до кода: письмо ищем сразу, без новой просьбы.
    pub(crate) fn code_after_login(&mut self, cancel: &CancelToken) -> TurnReply {
        let end = self.exec.code_after_login(LETTER_COMES, cancel);
        let mut reply = self.code_found(end);
        reply.text.insert_str(0, "Сайт просит код. ");
        reply
    }

    fn code_found(&mut self, end: MailCode) -> TurnReply {
        let mut reply = self.told_reply(told(&end));
        if let MailCode::Ask(all) = end {
            // Имя отправителя пишет кто угодно: хозяин его слышит, в историю для мозга оно не идёт.
            reply.page = Some(ForeignText::new(question(&all)));
            self.code = Some((all, Instant::now() + CODE_TTL));
        }
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::wish;

    #[test]
    fn a_login_code_is_told_from_program_code() {
        for (text, want) in [
            ("Альфред, достань код из почты", Some(true)),
            ("вставь код", Some(false)),
            ("вставь код в программу", None),
            ("найди код ошибки", None),
            ("проверь почту", None),
        ] {
            assert_eq!(wish(text), want, "{text}");
        }
    }
}
