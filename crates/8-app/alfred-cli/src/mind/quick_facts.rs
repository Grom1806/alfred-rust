//! Погода, восход с закатом и курс валют сразу, без мозга: открытые службы без ключа отвечают за доли
//! секунды.
//!
//! Мозг сам приводит просьбу к виду `weather Казань tomorrow`, `sun Казань today` и
//! `rate EUR RUB 100`. Наружу уходит только город или код валюты. Погода и солнце: Open-Meteo
//! (CC BY 4.0, бесплатно для личного использования). Курсы: Exchange Rate API
//! (<https://www.exchangerate-api.com>), раз в сутки.

use std::fmt::Write as _;
use std::time::Duration;

use alfred_brains::fetch;
use alfred_exec::Fact;
use serde_json::Value;

/// Дольше этого ждать одну службу нет смысла: дальше ищет мозг.
const WAIT: Duration = Duration::from_secs(4);
/// Дней прогноза: ближе двух недель.
const DAYS: usize = 14;
const WEEK: usize = 7;

/// Длина дня, секунд: меньше и больше бывает только за полярным кругом.
const NIGHT: f64 = 1.0;
const FULL_DAY: f64 = 86_399.0;

/// Слова, которыми о погоде, солнце и курсе спрашивают прямо. С любым другим («зонт», «выгодно»)
/// хозяин ждёт вывода, и отвечает ему мозг.
const OF_WEATHER: &str = "погода прогноз температура градус";
const OF_SUN: &str = "восход рассвет закат солнце взойдет встанет встает зайдет сядет садится";
const OF_DAYS: &str = "будет сейчас сегодня завтра послезавтра неделя выходные понедельник вторник \
    среда четверг пятница суббота воскресенье";
const OF_RATE: &str = "курс стоит будет сейчас сегодня";

/// Вопрос из тех, на которые отвечает служба.
#[derive(Debug, PartialEq)]
enum Asked<'a> {
    Weather { city: String, day: Day<'a> },
    Sun { city: String, day: Day<'a> },
    Rate { from: String, to: String, sum: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day<'a> {
    Today,
    Tomorrow,
    Week,
    Date(&'a str),
}

/// Из этих ли вопрос.
pub(super) fn knows(question: &str) -> bool {
    parse(question).is_some()
}

/// Готовый ответ. `None`: вопрос другой или служба молчит.
pub(crate) fn ask(question: &str, cancelled: &dyn Fn() -> bool) -> Option<Fact> {
    let asked = parse(question)?;
    let said = match &asked {
        Asked::Weather { city, day } => {
            let (forecast, name) = forecast(city, cancelled)?;
            weather_line(&forecast, &name, *day)?
        }
        Asked::Sun { city, day } => {
            let (forecast, name) = forecast(city, cancelled)?;
            sun_line(&forecast, &name, *day)?
        }
        Asked::Rate { from, to, sum } => {
            let url = format!("https://open.er-api.com/v6/latest/{from}");
            rate_line(&json(&url, cancelled)?, from, to, *sum)?
        }
    };
    Some(Fact {
        said: said.into(),
        about: asked.about().into(),
    })
}

impl Asked<'_> {
    /// Слова, которыми спрашивают прямо об этом.
    fn about(&self) -> String {
        match self {
            Self::Weather { city, .. } => format!("{OF_WEATHER} {OF_DAYS} {city}"),
            Self::Sun { city, .. } => format!("{OF_SUN} {OF_DAYS} {city}"),
            Self::Rate { from, to, .. } => {
                format!("{OF_RATE} {} {}", money(from).1, money(to).1)
            }
        }
    }
}

fn parse(question: &str) -> Option<Asked<'_>> {
    let (word, rest) = question.trim().split_once(char::is_whitespace)?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    match word.to_ascii_lowercase().as_str() {
        "weather" => place(words).map(|(city, day)| Asked::Weather { city, day }),
        "sun" => place(words).map(|(city, day)| Asked::Sun { city, day }),
        "rate" => {
            let code = |w: &&str| w.len() == 3 && w.bytes().all(|b| b.is_ascii_alphabetic());
            let (from, to) = (
                words.first().filter(|w| code(w))?,
                words.get(1).filter(|w| code(w))?,
            );
            let sum = match words.get(2) {
                // «10,000» и «10 000» это десять тысяч, а не десять: гадать нельзя, ищет мозг.
                Some(s) if words.len() > 3 || s.split_once(',').is_some_and(|x| x.1.len() == 3) => {
                    return None;
                }
                Some(s) => s.replace(',', ".").parse().ok()?,
                None => 1.0,
            };
            (sum > 0.0 && sum < 1e12).then(|| Asked::Rate {
                from: from.to_ascii_uppercase(),
                to: to.to_ascii_uppercase(),
                sum,
            })
        }
        _ => None,
    }
}

/// «Нижний Новгород tomorrow»: город и день, без дня сегодня.
fn place(mut words: Vec<&str>) -> Option<(String, Day<'_>)> {
    let day = match words.last()?.to_ascii_lowercase().as_str() {
        "today" => Some(Day::Today),
        "tomorrow" => Some(Day::Tomorrow),
        "week" => Some(Day::Week),
        _ => words.last().copied().filter(|w| is_date(w)).map(Day::Date),
    };
    if day.is_some() {
        words.pop();
    }
    let city = words.join(" ");
    let named = city.chars().any(char::is_alphabetic) && city.chars().count() <= 60;
    named.then(|| (city, day.unwrap_or(Day::Today)))
}

fn is_date(word: &str) -> bool {
    word.len() == 10
        && word.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

fn json(url: &str, cancelled: &dyn Fn() -> bool) -> Option<Value> {
    serde_json::from_str(&fetch(url, WAIT, cancelled).ok()?).ok()
}

/// Текст в адресе: всё, кроме букв и цифр ASCII, процентами.
fn in_url(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// Прогноз для города и его имя.
fn forecast(city: &str, cancelled: &dyn Fn() -> bool) -> Option<(Value, String)> {
    let found = json(
        &format!(
            "https://geocoding-api.open-meteo.com/v1/search?count=1&language=ru&name={}",
            in_url(city)
        ),
        cancelled,
    )?;
    let place = found.pointer("/results/0")?;
    let (lat, lon) = (place["latitude"].as_f64()?, place["longitude"].as_f64()?);
    let forecast = json(
        &format!(
            "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&timezone=auto\
             &forecast_days={DAYS}&current=temperature_2m,weather_code\
             &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,\
             sunrise,sunset,daylight_duration"
        ),
        cancelled,
    )?;
    let name = place["name"].as_str().filter(|n| is_name(n));
    let name = name.unwrap_or(city).to_owned();
    Some((forecast, name))
}

/// Похоже ли это на имя места. Имена в службу вписывают люди, а ответ идёт хозяину как наш.
fn is_name(name: &str) -> bool {
    let plain = |c: char| c.is_alphabetic() || " -'’.()".contains(c);
    name.chars().count() <= 40 && name.chars().all(plain)
}

/// «Казань, завтра: от −3 до 2 градусов, снег, вероятность осадков 70 процентов.»
fn weather_line(v: &Value, name: &str, day: Day<'_>) -> Option<String> {
    let daily = |field: &str, i: usize| v["daily"][field][i].as_f64();
    let (low, high) = ("temperature_2m_min", "temperature_2m_max");
    if day == Day::Week {
        let pick = |field, best: fn(f64, f64) -> f64| {
            (0..WEEK).filter_map(|i| daily(field, i)).reduce(best)
        };
        let wet = (0..WEEK)
            .filter(|&i| daily("weather_code", i).is_some_and(|c| c >= 51.0))
            .count();
        let (low, high) = (pick(low, f64::min)?, pick(high, f64::max)?);
        let wet = if wet == 0 {
            "без осадков".to_owned()
        } else {
            format!("дней с осадками: {wet}")
        };
        return Some(format!(
            "{name}, ближайшая неделя: {}, {wet}.",
            span(low, high)
        ));
    }
    let (at, when) = one_day(v, day)?;
    let mut line = format!("{name}, {when}: ");
    if day == Day::Today
        && let Some(now) = v["current"]["temperature_2m"].as_f64()
    {
        let _ = write!(line, "сейчас {}, днём ", degrees(now));
    }
    line.push_str(&span(daily(low, at)?, daily(high, at)?));
    if let Some(sky) = daily("weather_code", at).and_then(sky) {
        let _ = write!(line, ", {sky}");
    }
    if let Some(p) = daily("precipitation_probability_max", at).filter(|p| *p >= 20.0) {
        let _ = write!(line, ", вероятность осадков {p:.0} %");
    }
    line.push('.');
    Some(line)
}

/// «Казань, завтра: восход в 8:19, закат в 15:12.»
fn sun_line(v: &Value, name: &str, day: Day<'_>) -> Option<String> {
    let (at, when) = one_day(v, day)?;
    let daily = |field: &str| &v["daily"][field][at];
    let date = daily("time").as_str()?;
    let clock = |field: &str| {
        let time = daily(field).as_str()?.strip_prefix(date)?;
        let (hour, minute) = time.strip_prefix('T')?.split_once(':')?;
        Some(format!("{}:{minute}", hour.parse::<u8>().ok()?))
    };
    let sun = match daily("daylight_duration").as_f64()? {
        light if light < NIGHT => "полярная ночь, солнце не взойдёт".to_owned(),
        light if light > FULL_DAY => "полярный день, солнце не зайдёт".to_owned(),
        _ => format!(
            "восход в {}, закат в {}",
            clock("sunrise")?,
            clock("sunset")?
        ),
    };
    Some(format!("{name}, {when}: {sun}."))
}

/// Какой это день прогноза и как он называется вслух. Неделя одним днём не бывает.
fn one_day(v: &Value, day: Day<'_>) -> Option<(usize, String)> {
    let (at, when) = match day {
        Day::Today => (0, "сегодня"),
        Day::Tomorrow => (1, "завтра"),
        Day::Date(date) => {
            let days = v["daily"]["time"].as_array()?;
            (days.iter().position(|d| d == date)?, date)
        }
        Day::Week => return None,
    };
    Some((at, spoken_date(when)))
}

/// `2026-12-25` вслух: «25 декабря».
fn spoken_date(when: &str) -> String {
    let mut parts = when.split('-').skip(1).map(str::parse::<usize>);
    let (month_no, day) = (parts.next(), parts.next());
    match (month_no.and_then(Result::ok).and_then(month), day) {
        (Some(month), Some(Ok(day))) => format!("{day} {month}"),
        _ => when.to_owned(),
    }
}

/// Месяц по номеру: «декабря».
pub(crate) fn month(number: usize) -> Option<&'static str> {
    const MONTHS: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    MONTHS.get(number.checked_sub(1)?).copied()
}

fn span(low: f64, high: f64) -> String {
    let (low, high) = (whole(low), whole(high));
    if low == high {
        return degrees(f64::from(low));
    }
    // «От 1 градуса до 3»: после «до» всегда родительный.
    let word = if high.abs() % 10 == 1 && high.abs() % 100 != 11 {
        "градуса"
    } else {
        "градусов"
    };
    format!("от {} до {} {word}", signed(low), signed(high))
}

fn degrees(t: f64) -> String {
    let t = whole(t);
    let word = match (t.unsigned_abs() % 10, t.unsigned_abs() % 100) {
        (_, 11..=14) => "градусов",
        (1, _) => "градус",
        (2..=4, _) => "градуса",
        _ => "градусов",
    };
    format!("{} {word}", signed(t))
}

/// Знак словом: синтезатор речи черту глотает.
fn signed(t: i32) -> String {
    let minus = if t < 0 { "минус " } else { "" };
    format!("{minus}{}", t.unsigned_abs())
}

/// Целые градусы: в прогнозе они в пределах сотни.
#[allow(clippy::cast_possible_truncation)]
fn whole(t: f64) -> i32 {
    t.round().clamp(-200.0, 200.0) as i32
}

/// Код погоды ВМО словами.
fn sky(code: f64) -> Option<&'static str> {
    Some(match whole(code) {
        0 => "ясно",
        1 | 2 => "переменная облачность",
        3 => "пасмурно",
        45 | 48 => "туман",
        51..=57 => "морось",
        61 | 63 | 80 | 81 => "дождь",
        65 | 82 => "сильный дождь",
        66 | 67 => "ледяной дождь",
        71 | 73 | 77 | 85 => "снег",
        75 | 86 => "сильный снег",
        95..=99 => "гроза",
        _ => return None,
    })
}

/// «1 EUR = 91,2 RUB, курс на сегодня.»
fn rate_line(v: &Value, from: &str, to: &str, sum: f64) -> Option<String> {
    let rate = v["rates"][to].as_f64().filter(|r| *r > 0.0)?;
    let total = sum * rate;
    // Мелкому курсу нужны знаки после запятой, крупной сумме нет.
    let digits = match total {
        t if t >= 1000.0 => 0,
        t if t >= 1.0 => 2,
        _ => 4,
    };
    let sum = format!("{sum}").replace('.', ",");
    let total = format!("{total:.digits$}").replace('.', ",");
    Some(format!(
        "{sum} {} это {total} {}, курс обновляется раз в сутки.",
        money(from).0,
        money(to).0
    ))
}

/// Код валюты вслух и слово, которым её называет хозяин; незнакомый остаётся кодом.
fn money(code: &str) -> (&str, &str) {
    match code {
        "EUR" => ("евро", "евро"),
        "USD" => ("долл. США", "доллар"),
        "RUB" => ("руб.", "рубль"),
        "UAH" => ("грн", "гривна"),
        "KZT" => ("тенге", "тенге"),
        "TRY" => ("турецких лир", "лира"),
        "GBP" => ("фунтов", "фунт"),
        "PLN" => ("злотых", "злотый"),
        "CHF" => ("франков", "франк"),
        "CNY" => ("юаней", "юань"),
        other => (other, other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_becomes_a_request_to_a_service() {
        assert_eq!(
            parse("weather Нижний Новгород tomorrow"),
            Some(Asked::Weather {
                city: "Нижний Новгород".to_owned(),
                day: Day::Tomorrow
            })
        );
        assert!(matches!(
            parse("weather Berlin 2026-12-25"),
            Some(Asked::Weather {
                day: Day::Date("2026-12-25"),
                ..
            })
        ));
        assert!(matches!(
            parse("rate eur rub 100"),
            Some(Asked::Rate { sum: 100.0, .. })
        ));
        assert_eq!(
            parse("sun Казань tomorrow"),
            Some(Asked::Sun {
                city: "Казань".to_owned(),
                day: Day::Tomorrow
            })
        );
        for other in [
            "weather tomorrow",
            "rate биткоин usd",
            "rate EUR RUB 10,000",
            "rate EUR RUB 10 000",
            "кто канцлер германии",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    /// Просьбы и строки мозга настоящие, из журналов проб 23.12.
    #[test]
    fn only_a_plain_question_is_answered_by_the_line_itself() {
        let plain =
            |task: &str, line: &str| alfred_intent::asks_only(task, &parse(line).unwrap().about());
        for (task, line) in [
            ("какая погода завтра в берлине", "weather Берлин tomorrow"),
            (
                "скажи пожалуйста погоду на выходные",
                "weather Гейдельберг 2026-12-26",
            ),
            (
                "сколько будет сто пятьдесят долларов в евро",
                "rate USD EUR 150",
            ),
            (
                "сколько в долларах двадцать тысяч рублей",
                "rate RUB USD 20000",
            ),
            ("какой сейчас курс юаня", "rate CNY RUB"),
            ("какой сегодня курс евро к рублю", "rate EUR RUB"),
            ("во сколько завтра восход в казани", "sun Казань 2026-12-24"),
            (
                "скажи когда сегодня закат солнца в мурманске",
                "sun Мурманск today",
            ),
        ] {
            assert!(plain(task, line), "{task}");
        }
        for (task, line) in [
            (
                "нужен ли завтра зонт в екатеринбурге",
                "weather Екатеринбург tomorrow",
            ),
            ("что надеть завтра в берлине", "weather Берлин tomorrow"),
            (
                "во сколько завтра восход в казани",
                "weather Казань 2026-12-24",
            ),
            ("какая погода в казани и в уфе", "weather Казань today"),
            (
                "хватит ли ста евро на билет за девять тысяч рублей",
                "rate EUR RUB 100",
            ),
            ("успею ли я погулять до заката", "sun Гейдельберг today"),
        ] {
            assert!(!plain(task, line), "{task}");
        }
    }

    #[test]
    fn the_answer_sounds_like_speech() {
        let v: Value = serde_json::from_str(
            r#"{"current":{"temperature_2m":1.2,"weather_code":3},"daily":{
                "time":["2026-12-23","2026-12-24"],"weather_code":[3,71],
                "temperature_2m_max":[4.4,1.0],"temperature_2m_min":[-0.4,-5.6],
                "precipitation_probability_max":[5,70]}}"#,
        )
        .unwrap();
        assert_eq!(
            weather_line(&v, "Казань", Day::Today).unwrap(),
            "Казань, сегодня: сейчас 1 градус, днём от 0 до 4 градусов, пасмурно."
        );
        assert_eq!(
            weather_line(&v, "Казань", Day::Date("2026-12-24")).unwrap(),
            "Казань, 24 декабря: от минус 6 до 1 градуса, снег, вероятность осадков 70 %."
        );
        assert_eq!(weather_line(&v, "Казань", Day::Date("2027-02-01")), None);
        let v: Value = serde_json::from_str(
            r#"{"daily":{"time":["2026-12-23","2026-12-24"],"daylight_duration":[0.0,24780.5],
                "sunrise":["1970-01-01T00:00","2026-12-24T08:19"],
                "sunset":["1970-01-01T00:00","2026-12-24T15:12"]}}"#,
        )
        .unwrap();
        assert_eq!(
            sun_line(&v, "Казань", Day::Tomorrow).unwrap(),
            "Казань, завтра: восход в 8:19, закат в 15:12."
        );
        assert_eq!(
            sun_line(&v, "Мурманск", Day::Today).unwrap(),
            "Мурманск, сегодня: полярная ночь, солнце не взойдёт."
        );
        assert_eq!(sun_line(&v, "Казань", Day::Week), None);
        let v: Value = serde_json::from_str(r#"{"rates":{"RUB":91.234}}"#).unwrap();
        assert_eq!(
            rate_line(&v, "EUR", "RUB", 100.0).unwrap(),
            "100 евро это 9123 руб., курс обновляется раз в сутки."
        );
    }
}
