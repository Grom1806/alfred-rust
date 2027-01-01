//! Руки в память: `MemoryHands` поверх `alfred_memory::Memory`.
//!
//! Хранилище открывается один раз и делится между руками и подсказкой мозгу
//! ([`SharedMemory`]): два открытия одной папки писали бы в одни файлы вперемешку.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alfred_exec::{DiaryLine, Forgotten, HandsError, MemoryHands, Past, PastDeed, Stored};
use alfred_memory::{Memory, MemoryError, Options, Outcome, RecalledKind, Subject, SystemClock};
use alfred_voice_records::Bank;

/// Сколько символов вспоминаем за раз.
const RECALL_CHARS: usize = 400;
/// Сколько фактов называем хозяину.
const RECALL_FACTS: usize = 3;
/// Сколько фактов называем, когда хозяин спросил обо всём сразу: больше на слух не удержать.
const ABOUT_FACTS: usize = 5;

/// Память, открытая один раз на весь процесс.
pub(crate) type SharedMemory = Arc<Mutex<Memory>>;

/// Открыть память в `dir`; сбой — одна строка в stderr и `None` (работаем без памяти).
pub(crate) fn open_shared(dir: &Path) -> Option<SharedMemory> {
    let opts = Options {
        utc_offset: |at| {
            let at = i64::try_from(at).unwrap_or(0);
            crate::commands::tasks::utc_offset_minutes(at)
        },
        ..Options::default()
    };
    match Memory::open_with(dir, opts, Box::new(SystemClock)) {
        Ok(m) => Some(Arc::new(Mutex::new(m))),
        Err(e) => {
            eprintln!("память не открылась: {e}");
            None
        }
    }
}

/// Замок памяти; отравленный не роняет процесс.
pub(crate) fn lock(m: &SharedMemory) -> MutexGuard<'_, Memory> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Имена людей из памяти хозяина: слова для словаря горячих слов слуха («позвони Маше»).
/// Только имена, не тексты фактов.
#[cfg_attr(not(all(windows, feature = "voice")), allow(dead_code))]
pub(crate) fn person_names(m: &SharedMemory) -> Vec<String> {
    lock(m)
        .list(None)
        .iter()
        .filter_map(|f| match &f.subject {
            Subject::Person(n) => Some(n.to_string()),
            _ => None,
        })
        .collect()
}

fn map_err(e: &MemoryError) -> HandsError {
    match e {
        MemoryError::Empty => HandsError::Failed("нечего запоминать"),
        MemoryError::Sensitive => HandsError::Failed("секретное не запоминаю"),
        MemoryError::NotFound => HandsError::NotFound,
        MemoryError::Io(_) | MemoryError::Encode(_) => HandsError::Failed("память не записалась"),
    }
}

/// Записи голоса, где могли остаться слова, которые велено забыть.
pub(crate) enum Recordings {
    /// Их нет (симуляция, проверки).
    Absent,
    /// Банк ведёт этот процесс: забытое удаляется и оттуда.
    Live(Arc<Bank>),
    /// Папка банка, которым владеет голосовой режим: отсюда только посмотреть.
    Elsewhere(PathBuf),
}

/// Просьба ли это запомнить, вспомнить или забыть: глагол среди первых слов («Альфред, ты запомни»),
/// но не «не забудь позвонить».
fn about_memory(text: &str) -> bool {
    const VERBS: &[&str] = &[
        "запомни",
        "запомните",
        "вспомни",
        "вспомните",
        "забудь",
        "забудьте",
    ];
    let low = text.to_lowercase();
    let words = low.split(|c: char| !c.is_alphanumeric());
    let lead: Vec<&str> = words.filter(|w| !w.is_empty()).take(4).collect();
    let verb = lead.iter().position(|w| VERBS.contains(w));
    verb.is_some_and(|i| i == 0 || lead[i - 1] != "не")
}

impl Recordings {
    /// Забыть записи самой просьбы запомнить `query` и те, где сказан один из забытых фактов
    /// `facts`. Другие просьбы с теми же словами («забудь код» и «открой код») не трогаются.
    /// Сколько удалено и сколько таких других.
    fn forget(&self, query: &str, facts: Vec<String>) -> Result<(usize, usize), HandsError> {
        let words = query.to_owned();
        let same = move |text: &str| {
            alfred_memory::mentions(text, &words) && about_memory(text)
                || facts.iter().any(|f| alfred_memory::restates(text, f))
        };
        let words = query.to_owned();
        let other = move |text: &str| alfred_memory::mentions(text, &words);
        match self {
            Self::Absent => Ok((0, 0)),
            Self::Live(bank) => {
                let kept = Arc::new(AtomicUsize::new(0));
                let seen = Arc::clone(&kept);
                let gone = bank
                    .forget(move |text| {
                        let gone = same(text);
                        if !gone && other(text) {
                            seen.fetch_add(1, Ordering::Relaxed);
                        }
                        gone
                    })
                    .map_err(|_| {
                        HandsError::Failed(
                            "из памяти убрал, а запись голоса с этими словами не удалилась",
                        )
                    })?;
                Ok((gone, kept.load(Ordering::Relaxed)))
            }
            Self::Elsewhere(dir) => match alfred_voice_records::count_records(dir, &same) {
                Ok(0) => Ok((
                    0,
                    alfred_voice_records::count_records(dir, &other).unwrap_or(0),
                )),
                Ok(_) | Err(_) => Err(HandsError::Failed(
                    "из памяти убрал, а запись голоса с этими словами осталась, \
                     чтобы удалить и её, скажите мне то же самое голосом",
                )),
            },
        }
    }
}

/// Руки в память хозяина.
pub(crate) struct MemHands(SharedMemory, Recordings);

impl MemHands {
    /// Руки над общей памятью.
    pub(crate) const fn new(memory: SharedMemory) -> Self {
        Self(memory, Recordings::Absent)
    }

    /// Забывать и в записях голоса.
    pub(crate) fn with_recordings(mut self, recordings: Recordings) -> Self {
        self.1 = recordings;
        self
    }
}

/// «Забудь это», «забудь то, что я сказал»: тема не названа, речь о последнем.
fn last_said(query: &str) -> bool {
    const LAST: &[&str] = &[
        "это",
        "этом",
        "то",
        "что",
        "я",
        "мы",
        "ты",
        "сказал",
        "сказала",
        "говорил",
        "говорила",
        "сейчас",
        "только",
        "последнее",
        "последнюю",
        "эту",
        "просьбу",
        "фразу",
        "пожалуйста",
    ];
    let low = query.to_lowercase();
    let mut words = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    words.clone().any(|w| {
        matches!(
            w,
            "это" | "сказал" | "сказала" | "последнее" | "последнюю" | "эту"
        )
    }) && words.all(|w| LAST.contains(&w))
}

impl MemoryHands for MemHands {
    fn keep_in_mind(&self, on: bool) {
        lock(&self.0).keep_in_mind(on);
    }

    fn diary(&self, most: usize) -> Vec<DiaryLine> {
        let lines = lock(&self.0).diary(most).into_iter();
        lines
            .map(|line| DiaryLine {
                when: line.when,
                said: line.said,
                end: line.end,
            })
            .collect()
    }

    fn past(&self, phrase: &str) -> Option<Past> {
        let recap = lock(&self.0).recap(phrase)?;
        let deeds = recap.deeds.into_iter().map(|d| PastDeed {
            said: d.said,
            when: d.when,
            failed: d.failed,
        });
        Some(Past {
            left_off: recap.left_off,
            when: recap.when,
            till_now: recap.till_now,
            total: recap.total,
            hours: recap.hours,
            deeds: deeds.collect(),
        })
    }

    fn remember(&self, text: &str) -> Result<Stored, HandsError> {
        let r = lock(&self.0).remember_said(text).map_err(|e| map_err(&e))?;
        Ok(match r.outcome {
            Outcome::Created | Outcome::Updated => Stored::Saved,
            Outcome::Merged => Stored::Already,
        })
    }

    fn recall(&self, query: &str) -> Result<Vec<Box<str>>, HandsError> {
        if about_owner(query) {
            let memory = lock(&self.0);
            let facts = memory.list(None);
            let named = facts.iter().rev().take(ABOUT_FACTS);
            let mut told: Vec<Box<str>> = named.map(|f| f.text.as_str().into()).collect();
            if let Some(rest) = facts.len().checked_sub(ABOUT_FACTS).filter(|n| *n > 0) {
                told.push(format!("и ещё {rest}").into());
            }
            return Ok(told);
        }
        // Говорим хозяину только факты, не куски прошлых бесед и не сводки дней.
        Ok(lock(&self.0)
            .recall(query, RECALL_CHARS)
            .into_iter()
            .filter(|r| matches!(r.kind, RecalledKind::Fact(_)))
            .take(RECALL_FACTS)
            .map(|r| r.text.into_boxed_str())
            .collect())
    }

    fn forget(&self, query: &str) -> Result<Forgotten, HandsError> {
        // Забытое не должно вернуться из прошлых разговоров.
        let mut memory = lock(&self.0);
        if last_said(query) {
            let gone = memory.forget_last().map_err(|e| map_err(&e))?;
            drop(memory);
            let count = gone.len();
            // В записях ищется само забытое, а не слово «это».
            let Some(what) = gone.first().cloned() else {
                return Ok(Forgotten {
                    count: 0,
                    facts: 0,
                    kept: 0,
                });
            };
            let (voice, kept) = self.1.forget(&what, gone)?;
            return Ok(Forgotten {
                count: count.max(voice),
                facts: 0,
                kept,
            });
        }
        let texts: Vec<String> = memory
            .list(None)
            .iter()
            .filter(|f| alfred_memory::mentions(&f.text, query))
            .map(|f| f.text.clone())
            .collect();
        let facts = memory.forget(query).map_err(|e| map_err(&e))?.len();
        let said = memory.forget_conversation(query).map_err(|e| map_err(&e))?;
        drop(memory);
        let (voice, kept) = self.1.forget(query, texts)?;
        // Одна и та же просьба лежит и фактом, и записью: дважды её не считаем.
        let count = if facts + said == 0 {
            voice
        } else {
            facts + said
        };
        Ok(Forgotten { count, facts, kept })
    }
}

/// «Что ты обо мне помнишь»: спрошено обо всём, а не о слове.
fn about_owner(query: &str) -> bool {
    let words = query.trim().to_lowercase();
    ["мне", "меня", "обо мне", "про меня"].contains(&words.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("alfred-mh-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn memory_understands_the_phrases_of_its_own_skill() {
        let dir = tmp("own");
        let hands = MemHands::new(open_shared(&dir).unwrap());
        for (skill, phrase) in alfred_plan::OwnSkill::phrases() {
            if skill.starts_with("did ") {
                assert!(hands.past(phrase).is_some(), "{phrase}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn person_names_lists_names_only() {
        let dir = tmp("names");
        let shared = open_shared(&dir).unwrap();
        {
            let mut m = lock(&shared);
            m.remember("любит чай", Subject::Person("Маша".into()))
                .unwrap();
            m.remember("ключи в ящике", Subject::Place).unwrap();
        }
        let names = person_names(&shared);
        assert_eq!(names, ["Маша"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remember_recall_forget_roundtrip_on_one_shared_store() {
        let dir = tmp("a");
        let shared = open_shared(&dir).unwrap();
        let hands = MemHands::new(Arc::clone(&shared));
        assert_eq!(
            hands.remember("ключи лежат в ящике").unwrap(),
            Stored::Saved
        );
        // Тот же факт повторно не плодится.
        assert_eq!(
            hands.remember("ключи лежат в ящике").unwrap(),
            Stored::Already
        );
        let facts = hands.recall("где ключи").unwrap();
        assert_eq!(facts.len(), 1);
        assert!(facts[0].contains("ящике"));
        assert!(hands.recall("паспорт").unwrap().is_empty());
        // Та же память видна и «снаружи» (подсказке мозгу): открытие одно.
        assert_eq!(lock(&shared).list(None).len(), 1);
        assert_eq!(hands.forget("ключи").unwrap().count, 1);
        assert_eq!(hands.forget("ключи").unwrap().count, 0);
        assert!(hands.recall("ключи").unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forgetting_reaches_the_voice_recordings() {
        use alfred_voice_records::{Bank, Caps, Save, Source};
        let dir = tmp("voice");
        let shared = open_shared(&dir.join("memory")).unwrap();
        let at = dir.join("voicebank");
        let bank = Arc::new(Bank::open(&at, Caps::default()).unwrap());
        for text in [
            "запомни день рождения лены 5 мая",
            "у лены 5 мая день рождения",
            "закажи торт на день рождения лены",
        ] {
            bank.save(Save {
                audio: vec![50; 16_000].into(),
                text: text.into(),
                source: Source::Code,
            });
        }
        bank.flush();
        let hands = |r| MemHands::new(Arc::clone(&shared)).with_recordings(r);
        let (birthday, query) = ("день рождения Лены 5 мая", "день рождения Лены");
        // Банком владеет другой процесс: «забыл» было бы неправдой.
        let other = hands(Recordings::Elsewhere(at));
        other.remember(birthday).unwrap();
        assert!(matches!(other.forget(query), Err(HandsError::Failed(_))));
        assert!(other.recall(query).unwrap().is_empty());
        let own = hands(Recordings::Live(Arc::clone(&bank)));
        own.remember(birthday).unwrap();
        // Другая просьба с теми же словами остаётся, и о ней сказано.
        let gone = own.forget(query).unwrap();
        assert_eq!((gone.count, gone.facts, gone.kept), (1, 1, 1));
        assert_eq!(bank.stats().total(), 1);
        assert_eq!(other.forget(query).unwrap().count, 0);
        drop((own, other, bank));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn asked_about_himself_the_owner_hears_the_newest_facts() {
        let dir = tmp("about");
        let hands = MemHands::new(open_shared(&dir).unwrap());
        assert!(hands.recall("обо мне").unwrap().is_empty());
        for n in 1..=7 {
            hands
                .remember(&format!("мой код проекта номер {n}"))
                .unwrap();
        }
        let told = hands.recall("мне").unwrap();
        assert_eq!(told.len(), 6, "{told:?}");
        assert_eq!(&*told[0], "мой код проекта номер 7");
        assert_eq!(&*told[5], "и ещё 2");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_text_is_a_short_error() {
        let dir = tmp("b");
        let hands = MemHands::new(open_shared(&dir).unwrap());
        assert_eq!(
            hands.remember("   ").unwrap_err(),
            HandsError::Failed("нечего запоминать")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn facts_survive_reopen() {
        let dir = tmp("c");
        MemHands::new(open_shared(&dir).unwrap())
            .remember("любимый цвет синий")
            .unwrap();
        let again = MemHands::new(open_shared(&dir).unwrap());
        assert_eq!(again.recall("цвет").unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Слово хозяина доходит до листка для мозга, держится после перезапуска, а в файле его можно
    /// вернуть.
    #[test]
    fn the_owner_decides_whether_the_brain_is_told_about_them() {
        use alfred_domain::Origin;
        use alfred_turn::{CancelToken, TurnConfig, TurnEngine, TurnInput};
        let dir = tmp("about");
        let shared = open_shared(&dir).unwrap();
        lock(&shared)
            .remember_said("у меня аллергия на орехи")
            .unwrap();
        let file = dir.join("safety.txt");
        let engine = || {
            TurnEngine::new(
                alfred_desktop::FakeDesktop::new(),
                alfred_exec::ManualClock::new(),
                alfred_exec::MemoryIntentLog::new(),
                TurnConfig::default(),
            )
        };
        let told = || !lock(&shared).about_owner(400).is_empty();
        let hands = || Arc::new(MemHands::new(shared.clone()));
        let mut e = engine().with_memory(hands()).with_safety_file(&file);
        assert!(told());
        let reply = e.handle(
            TurnInput {
                text: "не помни обо мне в каждом разговоре",
                origin: Origin::OWNER_VOICE,
            },
            &CancelToken::new(),
        );
        assert!(!told() && !reply.needs_brain, "{}", reply.text);

        // Перезапуск: память сперва не знает о выборе, порядок сборки не важен.
        lock(&shared).keep_in_mind(true);
        drop(engine().with_safety_file(&file).with_memory(hands()));
        assert!(!told());

        let text = std::fs::read_to_string(&file).unwrap();
        let line = "помнить обо мне в каждом разговоре = ";
        let text = text.replace(&format!("{line}закрыто"), &format!("{line}сам"));
        std::fs::write(&file, text).unwrap();
        drop(engine().with_memory(hands()).with_safety_file(&file));
        assert!(told());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
