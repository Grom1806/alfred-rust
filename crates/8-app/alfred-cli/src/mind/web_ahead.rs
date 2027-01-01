//! Ответ из интернета, начатый, пока мозг ещё думает.
//!
//! Строку `lookup` мозг пишет через 1,0-1,9 с после фразы, и столько же потом уходило на поиск и
//! ответ. Вопрос о мире понятен и без мозга (`about_world` в `alfred_exec`), поэтому он ищется сразу,
//! словами хозяина. Готовое берут, только если мозг спросил о том же ([`same_question`]): свои слова он
//! мог взять из прошлого разговора, и тогда ищут заново, его словами. `ALFRED_WEB_AHEAD=0` выключает.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use alfred_domain::CancelToken;
use alfred_fuzzy::{lower_yo, same_name, same_word};

use super::{quick_facts, web_answer, web_find};
use crate::commands::ahead::day;

/// Столько от конца своей фразы хозяин ждёт ответа молча: «смотрю в интернете» звучит дольше. На его
/// ПК поиск с ответом занимает 1,6-1,9 с.
const SOON: Duration = Duration::from_millis(2000);
/// Как часто смотреть, не остановил ли хозяин.
const TICK: Duration = Duration::from_millis(50);
/// Дни, которые хозяин называет словом, и сколько до них от сегодня.
const DAYS: &[(&str, i64)] = &[
    ("позавчера", -2),
    ("вчера", -1),
    ("сегодня", 0),
    ("завтра", 1),
    ("послезавтра", 2),
];
/// Слова мозга, которые вопроса не меняют: чем заменяют «сколько» и «когда», мера, связки и «сейчас».
const SAME_ASK: &str = "цена стоимость время дата возраст грамм сколько когда кто что где как какой \
какая какое какие для после или при про это сегодня сейчас";
/// Слово такой длины узнаётся и там, где на странице оно стоит через дефис или пробел:
/// «Deutschlandticket» и «Deutschland-Ticket».
const LONG: usize = 8;

/// Что пришло от начатой работы.
enum Step {
    /// Страницы, которые нашла служба.
    Found(String),
    /// Ответ по ним.
    Said(String),
}

struct Running {
    phrase: String,
    began: Instant,
    stop: CancelToken,
    steps: Receiver<Step>,
    found: Option<String>,
    said: Option<String>,
}

impl Running {
    /// Дождаться того, что отдаёт `part`. `None`: работа кончилась без него, вышел срок или хозяин
    /// остановил.
    fn wait<'a>(
        &'a mut self,
        part: fn(&Self) -> &Option<String>,
        until: Option<Instant>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<&'a str> {
        while part(self).is_none() {
            // Срок мог выйти раньше, чем спросили: готовое берётся и тогда.
            let late = until.is_some_and(|t| Instant::now() >= t);
            match self
                .steps
                .recv_timeout(if late { Duration::ZERO } else { TICK })
            {
                Ok(Step::Found(text)) => self.found = Some(text),
                Ok(Step::Said(text)) => self.said = Some(text),
                Err(RecvTimeoutError::Timeout) if !late && !cancelled() => {}
                Err(_) => return None,
            }
        }
        part(self).as_deref()
    }

    /// Ответ, если мозг спросил о том же.
    fn answer(
        &mut self,
        asked: &str,
        until: Option<Instant>,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<&str> {
        // Погоду и курс узнаёт служба: страниц ждать незачем.
        if quick_facts::knows(asked) {
            return None;
        }
        let own = words(&self.phrase);
        let found = self.wait(|r| &r.found, until, cancelled)?;
        if !same_question(&own, &words(asked), found) {
            return None;
        }
        self.wait(|r| &r.said, until, cancelled)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// Начатый ответ этого хода: один или никакого.
#[derive(Default)]
pub(crate) struct WebAhead(Mutex<Option<Running>>);

impl WebAhead {
    /// Искать ответ на вопрос хозяина. Наружу уходят только его слова, те же, что ушли бы по строке
    /// мозга.
    pub(crate) fn start(&self, phrase: &str) {
        let off = std::env::var_os("ALFRED_WEB_AHEAD").is_some_and(|v| v == "0");
        let services = web_find::services();
        let asked = alfred_turn::unnamed(phrase);
        let asked = asked
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_owned();
        let closed = off || web_answer::is_off() || alfred_memory::is_sensitive(&asked);
        if closed || services.is_empty() {
            return;
        }
        self.begin(asked.clone(), move |steps, stop| {
            let cancelled = || stop.is_cancelled();
            let find = || {
                let found = web_find::find(&services, &with_dates(&asked), &cancelled)?;
                let _ = steps.send(Step::Found(found.clone()));
                Some(found)
            };
            if let Some(said) = web_answer::by_found(&asked, find, &cancelled) {
                let _ = steps.send(Step::Said(said));
            }
        });
    }

    fn begin(
        &self,
        phrase: String,
        work: impl FnOnce(&Sender<Step>, &CancelToken) + Send + 'static,
    ) {
        let (to, steps) = mpsc::channel();
        let stop = CancelToken::new();
        let theirs = stop.clone();
        let thread = std::thread::Builder::new().name("web-ahead".into());
        let started = thread.spawn(move || work(&to, &theirs)).is_ok();
        *self.slot() = started.then_some(Running {
            phrase,
            began: Instant::now(),
            stop,
            steps,
            found: None,
            said: None,
        });
    }

    /// Готов ли ответ на строку мозга или будет вот-вот.
    pub(crate) fn ready(&self, asked: &str) -> bool {
        let mut slot = self.slot();
        slot.as_mut().is_some_and(|run| {
            let until = Some(run.began + SOON);
            run.answer(asked, until, &|| false).is_some()
        })
    }

    /// Забрать ответ. `None`: спросили о другом или ответа нет, искать надо заново.
    pub(crate) fn take(&self, asked: &str, cancelled: &dyn Fn() -> bool) -> Option<String> {
        let mut run = self.slot().take()?;
        let waited = Instant::now();
        let said = run.answer(asked, None, cancelled)?.to_owned();
        eprintln!(
            "(ответ искали, пока мозг думал: ждали ещё {} мс)",
            waited.elapsed().as_millis()
        );
        Some(said)
    }

    /// Новая просьба или конец хода: начатое бросить.
    pub(crate) fn forget(&self) {
        *self.slot() = None;
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Running>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// «Во сколько завтра 25.12.2026 восход в казани»: служба сегодняшнего числа не знает.
fn with_dates(phrase: &str) -> String {
    let dated = phrase.split_whitespace().map(|word| {
        let low = lower_yo(word);
        let named = DAYS.iter().find(|(name, _)| *name == low);
        named.map_or_else(
            || word.to_owned(),
            |(_, days)| format!("{word} {}", day(*days)),
        )
    });
    dated.collect::<Vec<_>>().join(" ")
}

/// Числа и месяцы сегодняшнего дня и дней, которые назвал хозяин: мозг дописывает их сам.
fn dates(own: &[String]) -> Vec<String> {
    let named = DAYS
        .iter()
        .filter(|(name, _)| own.iter().any(|w| w == name));
    let days = std::iter::once(0).chain(named.map(|(_, days)| *days));
    let each = days.flat_map(|days| {
        let mut date = words(&day(days));
        let number = date.get(1).and_then(|m| m.parse().ok());
        date.extend(number.and_then(quick_facts::month).map(str::to_owned));
        date
    });
    each.collect()
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .map(|w| lower_yo(w.trim_start_matches('0')))
        .filter(|w| !w.is_empty())
        .collect()
}

/// То же слово; имена латиницей узнаются и по-русски.
fn has(among: &[String], word: &str) -> bool {
    let same = |w: &String| {
        let latin = w.is_ascii() || word.is_ascii();
        same_word(w, word) || latin && same_name(w, word, true)
    };
    among.iter().any(same)
}

/// Слова вопроса, от которых зависит ответ: числа, имена и предметы.
fn subject(question: &[String]) -> impl Iterator<Item = &String> {
    question.iter().filter(|w| {
        let number = w.bytes().all(|b| b.is_ascii_digit());
        let known = SAME_ASK.split_whitespace().any(|s| same_word(s, w));
        (number || w.chars().count() > 2) && !known
    })
}

/// О том же ли спросил мозг. Слова он меняет свободно: «цена iPhone 18 Pro» вместо «сколько стоит
/// айфон восемнадцать про». Но всё, чего хозяин не говорил, кроме сегодняшнего числа, должно стоять
/// хотя бы на половине страниц, найденных по его словам: тогда и служба поняла вопрос так же. «Билет
/// на поезд Берлин Мюнхен» вместо «сколько стоит билет на поезд» не пройдёт: город мозг знает из
/// разговора.
fn same_question(own: &[String], line: &[String], found: &str) -> bool {
    let pages: Vec<(Vec<String>, String)> = found
        .split("\n[")
        .map(|page| {
            let words = words(page);
            let solid = words.concat();
            (words, solid)
        })
        .collect();
    let dates = dates(own);
    let on_pages = |w: &String| {
        let long = w.chars().count() >= LONG;
        let on = |(words, solid): &&(Vec<String>, String)| {
            has(words, w) || long && solid.contains(w.as_str())
        };
        pages.iter().filter(on).count() * 2 >= pages.len()
    };
    let mut asked = subject(line).peekable();
    asked.peek().is_some() && asked.all(|w| has(own, w) || has(&dates, w) || on_pages(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Пять страниц, на каждой эти слова.
    fn pages(text: &str) -> String {
        (1..=5).fold(String::new(), |all, i| {
            all + &format!("[{i}] Страница (example.org, 2026-12-20)\n{text}\n")
        })
    }

    #[test]
    fn the_brain_may_reword_the_question_and_not_change_it() {
        let year = day(0).split('.').nth(2).map(str::to_owned);
        let year = year.unwrap_or_default();
        let sun = pages("Восход солнца в Казани в 8:12.");
        let food = pages("Калорийность хачапури 270 ккал на 100 г.");
        let cup = pages("Испания выиграла чемпионат мира по футболу.");
        let rail = pages("Билет на поезд стоит от 20 евро.");
        let phone = pages("Apple iPhone 18 Pro 256 GB, цена от 1299 евро.");
        let pass = pages("Проездной Deutschland-Ticket стоит 63 евро в месяц.");
        let league = pages("Победитель Лиги чемпионов УЕФА: «Пари Сен-Жермен».");
        for (phrase, asked, found, same) in [
            (
                "во сколько завтра восход в казани",
                format!("восход солнца в Казани {}", day(1)),
                &sun,
                true,
            ),
            (
                "сколько калорий в хачапури",
                "калорийность хачапури на 100 грамм".to_owned(),
                &food,
                true,
            ),
            (
                "кто выиграл последний чемпионат мира по футболу",
                format!("кто выиграл чемпионат мира по футболу {year}"),
                &cup,
                true,
            ),
            // Так мозг переписывает вопросы на самом деле (проба на ПК 24.12).
            (
                "сколько стоит айфон восемнадцать про",
                "цена iPhone 18 Pro".to_owned(),
                &phone,
                true,
            ),
            (
                "сколько стоит дойчланд тикет",
                "цена Deutschlandticket сейчас".to_owned(),
                &pass,
                true,
            ),
            (
                "кто выиграл лигу чемпионов в этом году",
                format!("победитель Лиги чемпионов УЕФА {year}"),
                &league,
                true,
            ),
            // Остальное мозг взял из разговора: ответ по словам хозяина был бы о другом.
            (
                "кто выиграл чемпионат мира",
                "кто выиграл чемпионат мира по хоккею".to_owned(),
                &cup,
                false,
            ),
            (
                "кто выиграл чемпионат мира по футболу",
                "кто выиграл чемпионат мира по футболу 1998".to_owned(),
                &cup,
                false,
            ),
            (
                "сколько стоит билет на поезд",
                "цена билета на поезд Берлин Мюнхен".to_owned(),
                &rail,
                false,
            ),
            (
                "во сколько восход в казани",
                format!("восход солнца в Казани {}", day(2)),
                &sun,
                false,
            ),
            (
                "сколько лет илону маску",
                "weather Казань tomorrow".to_owned(),
                &sun,
                false,
            ),
        ] {
            let taken = same_question(&words(phrase), &words(&asked), found);
            assert_eq!(taken, same, "{phrase} => {asked}");
        }
    }

    #[test]
    fn the_early_answer_is_taken_once_and_only_for_the_same_question() {
        let begun = |said: Option<&'static str>| {
            let ahead = WebAhead::default();
            ahead.begin(
                "сколько лет илону маску".to_owned(),
                move |steps, _| {
                    let _ = steps.send(Step::Found(pages("Илону Маску 55 лет.")));
                    if let Some(said) = said {
                        let _ = steps.send(Step::Said(said.to_owned()));
                    }
                },
            );
            ahead
        };
        let go = || false;
        let ahead = begun(Some("55 лет."));
        // Мозг думал дольше срока, а ответ давно готов.
        std::thread::sleep(TICK);
        if let Some(run) = ahead.slot().as_mut() {
            run.began -= SOON;
        }
        assert!(ahead.ready("сколько лет Илону Маску"));
        assert_eq!(
            ahead.take("возраст Илона Маска", &go).as_deref(),
            Some("55 лет.")
        );
        assert_eq!(ahead.take("возраст Илона Маска", &go), None);
        assert_eq!(begun(Some("55 лет.")).take("население Казани", &go), None);
        // Служба нашла, а ответа в найденном нет: ждать нечего.
        assert!(!begun(None).ready("сколько лет Илону Маску"));
    }

    #[test]
    fn a_new_phrase_stops_what_was_begun() {
        let ahead = WebAhead::default();
        let (told, heard) = mpsc::channel();
        ahead.begin(
            "сколько лет илону маску".to_owned(),
            move |_, stop| {
                while !stop.is_cancelled() {
                    std::thread::sleep(TICK);
                }
                let _ = told.send(());
            },
        );
        // Мозгу нужна погода: ждать страниц о другом незачем.
        assert!(!ahead.ready("weather Казань tomorrow"));
        ahead.forget();
        assert!(heard.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn the_service_hears_the_date_behind_the_word() {
        let want = format!("во сколько завтра {} восход в казани", day(1));
        assert_eq!(with_dates("во сколько завтра восход в казани"), want);
    }
}
