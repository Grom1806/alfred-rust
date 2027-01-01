//! Таблица защиты ([`Safety`]): где лежит и какими словами хозяин её меняет.
//!
//! «Не спрашивай перед удалением», «закрой доступ к почте», «какая у тебя защита». Слушаются только
//! слова самого хозяина и файл; строки мозга сюда не приходят. С телефона защиту можно только
//! усилить: пропавший телефон не должен её снимать. Всё сразу снимает «Полный доступ»: его
//! включает нажатие хозяина в красном окне, см. [`alfred_exec::Alarm`].

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use alfred_desktop::Desktop;
use alfred_domain::{Channel, Guard, Origin, Safety, Stand, TurnEvent};
use alfred_exec::{Clock, FullAsked, IntentLog};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};
use crate::own_name::is_own_name;
use crate::safety_about;

/// Файл таблицы и его время при последнем чтении.
#[derive(Debug, Default)]
pub(crate) struct Table {
    file: Option<PathBuf>,
    read: Option<SystemTime>,
    /// Что выбрал хозяин. При «Полном доступе» действует не она, см. [`alfred_exec::Alarm`].
    chosen: Safety,
}

/// Чем грозит «делай сам».
const fn cost(guard: Guard) -> &'static str {
    match guard {
        Guard::Chats => "Прочитанное по вашей просьбе уходит в облако, к модели.",
        Guard::Bank => "Счета и суммы с экрана уйдут в облако, к модели.",
        Guard::Secrets => "Пароли и коды с экрана уйдут в облако, а с ними можно войти за вас.",
        Guard::Pay => "Если я ошибусь или ослышусь, деньги уйдут без вопроса.",
        Guard::Delete => "Если я ошибусь или ослышусь, удалённое уже не вернуть.",
        Guard::Lose => "Если я ошибусь или ослышусь, несохранённая работа пропадёт.",
        Guard::Send => "Если я ошибусь, люди получат не то, и отозвать это нельзя.",
        Guard::Run => "Если в скачанном файле вирус, он запустится без вопроса.",
        // О ней отвечает `safety_about`.
        Guard::About => "",
    }
}

/// Пункты о делах: их вместе усиливает «всё». Чтение банка и паролей одним словом не открывается.
const DEEDS: [Guard; 5] = [
    Guard::Pay,
    Guard::Delete,
    Guard::Lose,
    Guard::Send,
    Guard::Run,
];

/// При «спрашивает» отправка из чата и письма закрыта: остановиться и спросить там Альфред не умеет.
const SEND_BY_HAND: &str = "В чатах и почте отправляете пока вы.";
/// Что «сам» у установщиков не обещает.
const BY_NUMBER: &str = "О программах из каталога всё равно спрошу, если вы не назвали полный \
номер пакета, например Mozilla.Firefox.";
const FULL_ASKED: &str = "Открыл красное окно: прочитайте и нажмите «Включить» сами, мышью. Без \
вашего нажатия всё остаётся как есть.";
const FULL_ON: &str = "Полный доступ включён. Выключить можно словами «верни защиту».";
const FULL_OFF: &str = "Полный доступ выключил.";
const FULL_WAS_OFF: &str = "Полный доступ и так выключен.";
const FULL_REMOTE: &str = "Полный доступ включается только у компьютера, нажатием мыши.";
const ONE_BY_ONE: &str = "Полный доступ включается только в красном окне, а показать его сейчас не \
могу. Назовите, о чём не спрашивать, \
например: «Альфред, не спрашивай перед удалением».";
const NAME_ME: &str = "Это ослабит защиту, а сказать так мог и телевизор. Повторите ту же фразу с \
моим именем: «Альфред, …».";

/// Начала слов, которые называют пункт.
const NAMES: &[(Guard, &[&str])] = &[
    (Guard::Chats, &["переписк", "чат", "почт"]),
    (Guard::Bank, &["банк"]),
    (Guard::Secrets, &["парол"]),
    (
        Guard::Pay,
        &[
            "оплатой",
            "оплату",
            "оплата",
            "оплате",
            "оплачив",
            "платеж",
            "покупк",
        ],
    ),
    (Guard::Delete, &["удален", "удаля"]),
    (
        Guard::Lose,
        &["несохран", "потер", "выключен", "перезагрузк"],
    ),
    (Guard::Send, &["отправк", "отправля"]),
    (Guard::Run, &["установщик", "скачан"]),
];

/// Слова, без которых фраза о пункте значит разовое дело: «отправь без вопросов» не настройка.
const LASTING: &[&str] = &[
    "спрашива",
    "вопрос",
    "подтвержд",
    "защит",
    "доступ",
    "всегда",
    "закрыт",
];

/// Не меняют смысла.
const FILLER: &[&str] = &[
    "чем",
    "альфред",
    "пожалуйста",
    "меня",
    "мне",
    "ты",
    "у",
    "перед",
    "о",
    "об",
    "на",
    "при",
    "про",
    "с",
    "и",
    "а",
    "в",
    "к",
    "по",
    "насчет",
    "для",
    "больше",
    "теперь",
    "всегда",
    "навсегда",
    "каждый",
    "раз",
    "пусть",
    "будет",
    "делай",
    "делать",
    "читать",
    "сообщений",
    "сообщениях",
    "писем",
    "людям",
    "запуском",
    "запуска",
    "запуске",
    "запуск",
    "файлов",
    "данных",
    "работы",
    "компьютера",
    "кодам",
    "коды",
    "кодов",
    "не",
    "без",
];

const OWN: &[&str] = &["сам", "разреши", "разрешаю", "открой", "открыт", "открыта"];
const CLOSED: &[&str] = &[
    "закрой",
    "закрыт",
    "закрыто",
    "закрыта",
    "запрети",
    "запрещаю",
];

/// Что хозяин выбрал.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Set(Vec<(Guard, Stand)>),
    /// Взять таблицу целиком: обычную («Спросит о главном») или строгую.
    Whole(Safety),
    /// Рассказать, что выбрано.
    Tell,
    /// «Дай полный доступ», «ни о чём не спрашивай»: решает нажатие в красном окне.
    Everything,
    /// «Выключи полный доступ».
    NotEverything,
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !is_own_name(w))
        .map(str::to_owned)
        .collect()
}

fn starts(word: &str, list: &[&str]) -> bool {
    list.iter().any(|s| word.starts_with(s))
}

/// Говорит ли слово о правиле, а не о разовом деле: «отправка сам».
fn lasts(word: &str) -> bool {
    word == "сам" || starts(word, LASTING)
}

/// Узнаётся только фраза, где каждое слово о защите: «удали всё без вопросов» это разовое дело.
fn choice(text: &str) -> Option<Choice> {
    let words = words(text);
    if let Some(stand) = safety_about::choice(&words, text.contains('?')) {
        return Some(Choice::Set(vec![(Guard::About, stand)]));
    }
    let whole = whole(&words).or_else(|| full(&words));
    // Вопрос ничего не меняет, и без знака тоже: «ты удаляешь без вопросов».
    let asks = text.contains('?')
        || words
            .iter()
            .any(|w| w.ends_with("ешь") || w.ends_with("ишь"));
    if whole.is_some() || asks {
        return whole.filter(|w| !asks || *w == Choice::Tell);
    }
    // «Банк спрашивает, отправка сам»: у каждой части своё значение.
    let parts: Vec<_> = text
        .split([',', ';'])
        .map(self::words)
        .filter(|p| !p.is_empty())
        .collect();
    let sets = parts
        .iter()
        .map(|p| set(p))
        .collect::<Option<Vec<_>>>()
        .map(|sets| sets.concat())
        .filter(|sets| !sets.is_empty())
        .or_else(|| set(&words))?;
    let own = |g: &Guard| sets.contains(&(*g, Stand::Own));
    Some(if names(&words).is_empty() && DEEDS.iter().all(own) {
        Choice::Everything
    } else {
        Choice::Set(sets)
    })
}

/// Названные пункты.
fn names(words: &[String]) -> Vec<Guard> {
    words
        .iter()
        .filter_map(|w| NAMES.iter().find(|(_, list)| starts(w, list)))
        .map(|(guard, _)| *guard)
        .collect()
}

/// Просьба о полном доступе: только целая фраза, «полный доступ к папке» не о том.
fn full(words: &[String]) -> Option<Choice> {
    const ON: &[&str] = &["дай", "даю", "включи", "открой", "хочу"];
    const OFF: &[&str] = &["выключи", "отключи", "убери", "забери", "сними", "закрой"];
    const REST: &[&str] = &[
        "полный",
        "доступ",
        "мне",
        "тебе",
        "себе",
        "ко",
        "к",
        "всему",
        "режим",
        "пожалуйста",
    ];
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let known = |w: &String| [ON, OFF, REST].iter().any(|l| l.contains(&w.as_str()));
    if !has(&["полный"]) || !has(&["доступ"]) || !words.iter().all(known) {
        return None;
    }
    match (has(ON), has(OFF)) {
        (true, false) => Some(Choice::Everything),
        (false, true) => Some(Choice::NotEverything),
        _ => None,
    }
}

/// Просьба о таблице целиком.
fn whole(words: &[String]) -> Option<Choice> {
    if !words.iter().any(|w| starts(w, &["защит"])) {
        return None;
    }
    let of = |heads: &[&str], rest: &[&str]| {
        let known = |w: &String| {
            starts(w, &["защит"]) || heads.contains(&w.as_str()) || rest.contains(&w.as_str())
        };
        words.iter().any(|w| heads.contains(&w.as_str())) && words.iter().all(known)
    };
    if of(
        &["строгую", "строгий", "строгая"],
        &["поставь", "включи", "сделай", "режим"],
    ) {
        Some(Choice::Whole(Safety::STRICT))
    } else if of(
        &["верни", "сбрось", "поставь"],
        &["обычную", "по", "умолчанию", "как", "была", "было"],
    ) {
        Some(Choice::Whole(Safety::STANDARD))
    } else if of(
        &["какая", "какую", "покажи", "расскажи", "скажи"],
        &["у", "тебя", "меня", "сейчас", "стоит", "про", "о", "мне"],
    ) {
        Some(Choice::Tell)
    } else {
        None
    }
}

/// Одно значение для названных пунктов.
fn set(words: &[String]) -> Option<Vec<(Guard, Stand)>> {
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let any = |list: &[&str]| words.iter().any(|w| starts(w, list));
    // «Закрой чат» и «открой почту» говорят об окне.
    if !words.iter().any(|w| lasts(w)) || (has(&["открой", "закрой"]) && !any(&["доступ"]))
    {
        return None;
    }
    let mut guards = names(words);
    let mut all = false;
    for w in words {
        if NAMES.iter().any(|(_, list)| starts(w, list)) {
            continue;
        }
        if ["все", "ничего", "ни"].contains(&w.as_str()) {
            all = true;
        } else if !(FILLER.contains(&w.as_str())
            || OWN.contains(&w.as_str())
            || CLOSED.contains(&w.as_str())
            || lasts(w))
        {
            return None;
        }
    }
    if all && guards.is_empty() {
        guards = DEEDS.to_vec();
    }
    if guards.is_empty() {
        return None;
    }
    let stand = stand(words)?;
    Some(guards.into_iter().map(|g| (g, stand)).collect())
}

/// Какое значение названо. Два разных в одной фразе или непонятное «не» ничего не меняют.
fn stand(words: &[String]) -> Option<Stand> {
    const ASKING: &[&str] = &["спрашива", "вопрос", "подтвержд"];
    let mut before = "";
    let (mut own, mut ask, mut closed, mut quiet) = (false, false, false, false);
    // «Не» перед любым словом, кроме «спрашивай», и перед словом о разрешении.
    let (mut denied, mut refused) = (false, false);
    for w in words {
        let permits = OWN.contains(&w.as_str());
        if before == "не" && !w.starts_with("спрашива") {
            denied = true;
            refused |= permits && w != "сам";
        } else if starts(w, ASKING) {
            if matches!(before, "не" | "без") {
                quiet = true;
            } else {
                ask = true;
            }
        } else {
            own |= permits;
            closed |= CLOSED.contains(&w.as_str());
        }
        before = w;
    }
    match (own || quiet, ask, closed) {
        // «Не удаляй без вопроса»: значит, спрашивай.
        (_, _, false) if denied && !own && (quiet != ask) => Some(Stand::Ask),
        (false, false, false) if refused => Some(Stand::Closed),
        _ if denied => None,
        (true, false, false) => Some(Stand::Own),
        (false, true, false) => Some(Stand::Ask),
        (_, false, true) if !own => Some(Stand::Closed),
        _ => None,
    }
}

/// Вся таблица одной фразой.
fn tell(table: Safety) -> String {
    let group = |stand: Stand| {
        titles((Guard::ALL.into_iter()).filter(|g| *g != Guard::About && table.of(*g) == stand))
    };
    let mut out = [
        ("Делаю сам", Stand::Own),
        ("Спрашиваю", Stand::Ask),
        ("Закрыто", Stand::Closed),
    ]
    .into_iter()
    .map(|(head, stand)| (head, group(stand)))
    .filter(|(_, list)| !list.is_empty())
    .map(|(head, list)| format!("{head}: {list}."))
    .collect::<Vec<_>>()
    .join(" ");
    if table.of(Guard::Send) == Stand::Ask {
        let _ = write!(out, " {SEND_BY_HAND}");
    }
    if table.of(Guard::Run) == Stand::Own {
        let _ = write!(out, " {BY_NUMBER}");
    }
    let _ = write!(out, " {}", safety_about::tell(table));
    out
}

fn titles(guards: impl Iterator<Item = Guard>) -> String {
    guards.map(Guard::title).collect::<Vec<_>>().join(", ")
}

/// Что ответить на перемену: что стало и, где стало слабее, чем это грозит.
fn changed(old: Safety, new: Safety, sets: &[(Guard, Stand)]) -> String {
    let mut out = String::from("Хорошо.");
    for (stand, done) in [
        (Stand::Own, "теперь делаю сам, без вопроса"),
        (Stand::Ask, "теперь сначала спрашиваю"),
        (Stand::Closed, "теперь закрыто"),
    ] {
        let names = titles(
            sets.iter()
                .filter(|(g, _)| new.of(*g) == stand)
                .map(|(g, _)| *g),
        );
        if !names.is_empty() {
            let _ = write!(out, " {names}: {done}.");
        }
    }
    if sets.iter().any(|(g, s)| g.reads() && *s == Stand::Ask) {
        out.push_str(" Спрашивать перед чтением я пока не умею, поэтому это закрыл совсем.");
    }
    let costs: Vec<_> = sets
        .iter()
        .filter(|(g, s)| *s == Stand::Own && new.of(*g) < old.of(*g))
        .map(|(g, _)| cost(*g))
        .collect();
    match costs[..] {
        [] => {}
        [one] => {
            let _ = write!(out, " {one}");
        }
        _ => out.push_str(
            " Если я ошибусь или ослышусь, вернуть это будет нельзя: ни деньги, ни файлы, ни отправленное.",
        ),
    }
    if sets
        .iter()
        .any(|(g, _)| *g == Guard::Send && new.of(*g) == Stand::Ask)
    {
        let _ = write!(out, " {SEND_BY_HAND}");
    }
    if sets.contains(&(Guard::Run, Stand::Own)) {
        let _ = write!(out, " {BY_NUMBER}");
    }
    out
}

fn write(path: &Path, table: Safety) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let next = path.with_extension("new");
    std::fs::write(&next, table.to_text())?;
    std::fs::rename(&next, path)
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Хранить таблицу защиты в файле, который хозяин может править и сам.
    #[must_use]
    pub fn with_safety_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.safety.file = Some(path.into());
        self.sync_safety();
        self
    }

    /// Перечитать файл, если его меняли, и поставить таблицу, которая действует сейчас.
    pub(crate) fn sync_safety(&mut self) {
        self.read_safety();
        let table = self.exec.table(self.safety.chosen);
        self.policy_mut().set_safety(table);
        self.share_about();
    }

    /// Стёрт или не читается: остаётся прежняя таблица.
    fn read_safety(&mut self) {
        let Some(path) = &self.safety.file else {
            return;
        };
        let stamp = match std::fs::metadata(path) {
            Ok(m) => m.modified().ok(),
            Err(_) => return,
        };
        if stamp == self.safety.read {
            return;
        }
        let table = match std::fs::read_to_string(path) {
            Ok(text) => Safety::parse(&text),
            Err(_) => return,
        };
        self.safety.read = stamp;
        self.safety.chosen = table;
    }

    /// Слово хозяина о защите. `None`: фраза не об этом.
    pub(crate) fn safety_command(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        let Origin::Owner { channel } = input.origin else {
            return None;
        };
        let choice = choice(input.text)?;
        // Память о хозяине не разрешение на дела: полный доступ она не трогает.
        let apart = match &choice {
            Choice::Tell => true,
            Choice::Set(sets) => matches!(sets[..], [(Guard::About, _)]),
            _ => false,
        };
        let old = self.safety.chosen;
        let full = self.exec.has_full();
        let (new, text) = match choice {
            Choice::Tell if full => (old, FULL_ON.to_owned()),
            Choice::Tell => (old, tell(old)),
            Choice::Everything if channel == Channel::Remote => (old, FULL_REMOTE.to_owned()),
            Choice::Everything => {
                let said = match self.exec.ask_full() {
                    FullAsked::Asked => FULL_ASKED,
                    FullAsked::Already => FULL_ON,
                    FullAsked::NoAlarm => ONE_BY_ONE,
                };
                (old, said.to_owned())
            }
            // «Верни защиту» при полном доступе возвращает то, что хозяин выбрал раньше.
            Choice::NotEverything | Choice::Whole(Safety::STANDARD) if full => (old, tell(old)),
            Choice::NotEverything => (old, FULL_WAS_OFF.to_owned()),
            Choice::Whole(new) => {
                let new = safety_about::kept(new, old);
                (new, format!("Хорошо. {}", tell(new)))
            }
            Choice::Set(sets) if let [(Guard::About, stand)] = sets[..] => (
                old.with(Guard::About, stand),
                safety_about::changed(stand).to_owned(),
            ),
            Choice::Set(sets) => {
                let new = sets.iter().fold(old, |t, (g, s)| t.with(*g, *s));
                // Всё уже открыто: пункт «сам» ничего не добавит.
                if full && sets.iter().all(|(_, s)| *s == Stand::Own) {
                    (old, FULL_ON.to_owned())
                } else {
                    (new, changed(old, new, &sets))
                }
            }
        };
        let keeps = matches!(text.as_str(), FULL_ON | FULL_ASKED | FULL_REMOTE);
        // Любое усиление выключает полный доступ, и открытое окно больше ничего не включит.
        let off = !keeps && !apart && self.exec.drop_full();
        let weaker = Guard::ALL.into_iter().any(|g| new.of(g) < old.of(g));
        let named = input
            .text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(is_own_name);
        let text = if weaker && channel == Channel::Remote {
            "С телефона защиту можно только усилить. Ослабить её можно у компьютера.".to_owned()
        } else if weaker && channel == Channel::Voice && !named {
            // Так могли сказать и не мне: гость, телевизор.
            NAME_ME.to_owned()
        } else if new == old {
            text
        } else {
            self.safety.chosen = new;
            let saved = match &self.safety.file {
                Some(path) => write(path, new),
                None => Ok(()),
            };
            if saved.is_ok() {
                text
            } else {
                format!("{text} Записать это не смог: после перезапуска будет по-старому.")
            }
        };
        let text = if off {
            format!("{FULL_OFF} {text}")
        } else {
            text
        };
        self.sync_safety();
        let turn = self.ids.turn();
        Some(TurnReply {
            text,
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, choice};
    use alfred_domain::{Guard, Safety, Stand};

    #[test]
    fn only_a_whole_phrase_about_protection_changes_the_table() {
        let set = |g, s| Some(Choice::Set(vec![(g, s)]));
        for (text, want) in [
            (
                "Альфред, не спрашивай перед удалением",
                set(Guard::Delete, Stand::Own),
            ),
            ("оплачивай без вопросов", set(Guard::Pay, Stand::Own)),
            (
                "всегда спрашивай перед отправкой сообщений",
                set(Guard::Send, Stand::Ask),
            ),
            ("закрой доступ к почте", set(Guard::Chats, Stand::Closed)),
            ("открой доступ к банку", set(Guard::Bank, Stand::Own)),
            (
                "Альфред, не помни обо мне в каждом разговоре",
                set(Guard::About, Stand::Closed),
            ),
            (
                "снова помни обо мне в каждом разговоре",
                set(Guard::About, Stand::Own),
            ),
            ("помнишь обо мне в каждом разговоре", None),
            ("ни о чём не спрашивай", Some(Choice::Everything)),
            ("всё сам", Some(Choice::Everything)),
            ("Альфред, дай полный доступ", Some(Choice::Everything)),
            ("выключи полный доступ", Some(Choice::NotEverything)),
            ("дай полный доступ к папке", None),
            ("включить полный доступ?", None),
            // «Не» перед другим словом смысл не переворачивает.
            ("не удаляй без вопроса", set(Guard::Delete, Stand::Ask)),
            (
                "не отправляй без подтверждения",
                set(Guard::Send, Stand::Ask),
            ),
            ("не делай оплату без вопроса", set(Guard::Pay, Stand::Ask)),
            (
                "не разрешаю доступ к паролям",
                set(Guard::Secrets, Stand::Closed),
            ),
            // Вопрос ничего не меняет.
            ("ты удаляешь без вопросов?", None),
            ("ты не спрашиваешь перед удалением", None),
            ("ты сам оплачиваешь?", None),
            ("не спрашивать перед удалением?", None),
            // Два значения без запятой: кому какое, непонятно.
            ("банк спрашивает отправка сам", None),
            (
                "банк спрашивает, отправка сам",
                Some(Choice::Set(vec![
                    (Guard::Bank, Stand::Ask),
                    (Guard::Send, Stand::Own),
                ])),
            ),
            ("какая у тебя защита?", Some(Choice::Tell)),
            (
                "верни защиту как была",
                Some(Choice::Whole(Safety::STANDARD)),
            ),
            (
                "поставь строгую защиту",
                Some(Choice::Whole(Safety::STRICT)),
            ),
            // Разовые дела, а не настройки.
            ("удали всё без вопросов", None),
            ("отправь письмо без подтверждения", None),
            ("закрой чат", None),
            ("открой почту", None),
            ("открой банк и не спрашивай", None),
            ("открой защиту от вирусов", None),
            ("не спрашивай", None),
        ] {
            assert_eq!(choice(text), want, "{text}");
        }
    }
}
