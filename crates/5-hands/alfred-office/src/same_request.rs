//! Можно ли строить по словам хозяина вместо темы, которую по ним написал первый мозг.

use alfred_fuzzy::{edge_fold, same_word};

use crate::ops::cell_ref;
use crate::places::{Places, Touched};
use crate::{App, wants_new};

/// Столько букв в слове, по которому узнают имя.
const TELLING: usize = 4;

/// Числа, названные сами по себе, дробная часть после точки. Адреса ячеек («C2») это место, а не
/// новое данное.
fn numbers(text: &str) -> Vec<String> {
    let digit = |c: char| c.is_ascii_digit();
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | ','))
        .filter(|w| w.starts_with(digit))
        .map(|w| {
            let end = w
                .find(|c: char| !digit(c) && !matches!(c, '.' | ','))
                .unwrap_or(w.len());
            let number = w[..end].trim_end_matches(['.', ',']);
            match number.split_once([',', '.']) {
                // «200,000» по-английски двести тысяч.
                Some((whole, part)) if part.len() == 3 && whole != "0" => format!("{whole}{part}"),
                Some((whole, part)) => format!("{whole}.{}", part.trim_end_matches('0')),
                None => number.to_owned(),
            }
        })
        .collect()
}

/// Есть ли в тексте это слово, в любом падеже и числе.
fn within(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphabetic())
        .any(|w| !w.is_empty() && same_word(&edge_fold(w), word))
}

/// Слова имени, по которым его узнают: «по» и «для» есть везде.
fn telling(name: &[String]) -> impl Iterator<Item = &String> {
    name.iter().filter(|word| word.chars().count() >= TELLING)
}

/// Имена в теме: всё, что в кавычках, и слова с большой буквы посреди фразы. «SUM» это формула.
fn names(topic: &str) -> Vec<Vec<String>> {
    let mut names: Vec<Vec<String>> = Vec::new();
    let (mut quoted, mut begun) = (None, false);
    for part in topic.split_inclusive(|c: char| !c.is_alphabetic()) {
        let word = part.trim_end_matches(|c: char| !c.is_alphabetic());
        let capital = word.starts_with(char::is_uppercase) && word.contains(char::is_lowercase);
        if !word.is_empty() {
            match &mut quoted {
                Some(words) => Vec::push(words, edge_fold(word)),
                None if begun && capital => names.push(vec![edge_fold(word)]),
                None => {}
            }
            begun = true;
        }
        match part.chars().last() {
            Some('«' | '“' | '"') if quoted.is_none() => quoted = Some(Vec::new()),
            Some('»' | '”' | '"') => names.extend(quoted.take()),
            Some('.' | '!' | '?' | ':') => begun = false,
            Some(c) if c.is_ascii_digit() => begun = true,
            _ => {}
        }
    }
    names
}

/// Тема говорит о том же деле, что фраза: не о другом документе и не подробнее вдвое.
///
/// # Errors
/// Чем тема отличается, словами для отчёта.
pub fn same_request(phrase: &str, topic: &str) -> Result<(), &'static str> {
    if wants_new(phrase) != wants_new(topic) {
        return Err("новый документ или открытый");
    }
    if says_more(phrase, topic) {
        return Err("тема подробнее просьбы");
    }
    Ok(())
}

/// Тема подробнее просьбы вдвое: первый мозг решил в ней за хозяина.
fn says_more(phrase: &str, topic: &str) -> bool {
    let words = |t: &str| t.split_whitespace().count();
    words(topic) > words(phrase) * 2 + 6
}

/// С чего мозг макета начал, не дожидаясь первого.
#[derive(Debug, Clone)]
pub struct Begun {
    /// Программа, в которой документ.
    pub app: App,
    /// Слова хозяина.
    pub phrase: String,
    /// Документ будет новый: что стало с открытым, неважно.
    pub new: bool,
    /// Прочитанные файлы, какими он их получил.
    pub source: String,
}

impl Begun {
    /// Годится ли начатое для задания `topic` в программе `app`, перед которым прочитано `source`.
    /// Возвращает то, что задание называет сверх слов хозяина и файлов: в готовом ответе оно обязано
    /// быть. `his`: задание это сами его слова, `Some(true)` для нового документа. `said`: числа,
    /// которые он назвал словами; `it`: сказал «его», «это».
    ///
    /// # Errors
    /// Почему не годится, словами для отчёта.
    pub fn suits(
        &self,
        app: App,
        (topic, his): (&str, Option<bool>),
        source: &str,
        (said, it): (&[String], bool),
    ) -> Result<Added, &'static str> {
        if self.app != app {
            return Err("другая программа");
        }
        if self.source != source {
            return Err("прочитано уже другое");
        }
        if let Some(new) = his {
            return if new == self.new {
                Ok(Added::default())
            } else {
                Err("новый документ или открытый")
            };
        }
        let known = format!("{}\n{source}", self.phrase);
        let added = Added::to(&known, said, topic);
        if self.new {
            // Карты у нового документа нет, и сверить добавленное не с чем.
            return if says_more(&self.phrase, topic) || !added.is_empty() {
                Err("первый мозг добавил своё")
            } else {
                Ok(added)
            };
        }
        same_request(&self.phrase, topic)?;
        Ok(if it {
            added.of_it(&known, topic)
        } else {
            added
        })
    }
}

/// Что первый мозг назвал сверх слов хозяина: числа, ячейки и имена. Они могли прийти из прошлого
/// разговора, из памяти или с сайта, и мозг макета обязан был понять то же самое сам.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Added {
    numbers: Vec<String>,
    /// Столбец и строка.
    cells: Vec<(u32, u32)>,
    /// Слова каждого имени.
    names: Vec<Vec<String>>,
    /// Прочие слова темы, когда хозяин сказал лишь «его»: «удали строку секатор».
    loose: Vec<String>,
}

impl Added {
    /// `said` — числа фразы, сказанные словами, уже цифрами.
    #[must_use]
    pub fn to(phrase: &str, said: &[String], topic: &str) -> Self {
        let digits = numbers(phrase);
        let mut added = Self {
            numbers: numbers(topic),
            cells: Vec::new(),
            names: names(topic),
            loose: Vec::new(),
        };
        added
            .numbers
            .retain(|n| !digits.contains(n) && !said.contains(n));
        added
            .names
            .retain(|name| telling(name).any(|word| !within(phrase, word)));
        // «=B2*C2» читает эти ячейки, а не правит.
        if !topic.contains('=') {
            let cells = topic.split(|c: char| !c.is_alphanumeric());
            added.cells = cells.filter_map(cell_ref).collect();
        }
        added
    }

    /// Хозяин сказал «его», «это»: что это, видно по любому слову темы, а не только по имени в
    /// кавычках или с большой буквы.
    #[must_use]
    pub fn of_it(mut self, phrase: &str, topic: &str) -> Self {
        let words = topic.split(|c: char| !c.is_alphabetic()).map(edge_fold);
        let telling = words.filter(|w| w.chars().count() >= TELLING);
        self.loose = telling.filter(|w| !within(phrase, w)).collect();
        self
    }

    /// Ничего сверх слов хозяина: макет годится сразу.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Есть ли всё это в готовом ответе мозга макета или в тех местах документа, которые он
    /// правит. `map` — карта, по которой он писал.
    #[must_use]
    pub fn is_in(&self, reply: &str, map: &str) -> bool {
        let (places, touched) = (Places::read(map), Touched::by(reply));
        // Запятая делит и дробь, и доводы формулы: «DATE(2026,12,23)».
        let mut digits = numbers(&touched.written);
        digits.extend(numbers(&touched.written.replace(',', " ")));
        digits.extend(places.texts(&touched).flat_map(numbers));
        let is_row = |n: u32| {
            // Итог встаёт строкой ниже таблицы.
            touched.rows.contains(&n) || (touched.table && n <= places.last() + 1)
        };
        let is_number = |n: &str| digits.iter().any(|d| d == n) || n.parse().is_ok_and(is_row);
        // Дату формула пишет по частям.
        let is_date = |n: &str| {
            let mut parts = n.split('.').map(|part| part.trim_start_matches('0'));
            n.matches('.').count() == 2 && parts.all(is_number)
        };
        // Столбец назван по имени, а не адресом.
        let by_name = touched.table || (touched.rows.is_empty() && touched.columns.is_empty());
        let is_cell = |(column, row): &(u32, u32)| {
            by_name || (touched.columns.contains(column) && touched.rows.contains(row))
        };
        // В первой строке карты имя листа: его не правят, а только называют.
        let head = map.lines().next().unwrap_or_default();
        let is_name = |name: &Vec<String>| {
            telling(name).all(|word| within(&touched.written, word))
                || places
                    .texts(&touched)
                    .chain([head])
                    .any(|text| name.iter().all(|word| within(text, word)))
        };
        // Слово, которое в документе есть, называет место; «удали» и «строку» не называют ничего.
        let elsewhere = |word: &String| {
            places.any_row(|text| within(text, word))
                && !within(&touched.written, word)
                && !places.texts(&touched).any(|text| within(text, word))
        };
        !self.loose.iter().any(elsewhere)
            && self.numbers.iter().all(|n| is_number(n) || is_date(n))
            && self.cells.iter().all(is_cell)
            && (places.is_empty() || self.names.iter().all(is_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = "OPEN SHEET \"Склад\", used A1:C5.\nTABLE A1:C5, header in row 1, data rows 2-5.\n\
        Columns:\nA \"Товар\" text\nB \"Цена\" number\nC \"Кто привёз\" text\nRows:\n\
        2: Грабли | 700 | Осипов\n3: Лейка | 450 | Дроздова\n4: Секатор | 900 | Осипов\n5: Лопата | 800 | Чижов\n";
    const TEXT: &str = "Document: 4 paragraphs, 20 words.\n1 [Заголовок 1] \"Как сушат яблоки\"\n\
        2 \"Яблоки режут тонко.\"\n3 [Заголовок 2] \"Хранение\"\n4 \"Держат их в банке 8 месяцев.\"\n";

    #[test]
    fn another_document_and_a_longer_task_are_another_request() {
        let phrase = "добавь столбец сумма";
        for (topic, same) in [
            ("add a column «Сумма» = Цена * Количество", true),
            ("новая таблица со столбцом сумма", false),
            (
                "добавить столбец «Сумма», залить шапку синим, выделить лучшие строки, поставить \
                 диаграмму по месяцам и подписать её названием отдела",
                false,
            ),
        ] {
            assert_eq!(same_request(phrase, topic).is_ok(), same, "{topic}");
        }
    }

    /// Слова хозяина целиком сверять не с чем, а к своему заданию первый мозг мог что-то добавить.
    #[test]
    fn a_draft_begun_early_serves_only_the_same_task() {
        let begun = |new, source: &str| Begun {
            app: App::Excel,
            phrase: "сделай таблицу по записям о рыбалке".to_owned(),
            new,
            source: source.to_owned(),
        };
        let read = "\n<source>щук шесть, окуней девять, ловил Пахомов</source>";
        for (begun, topic, his, source, serves) in [
            (begun(true, read), "", Some(true), read, true),
            (begun(true, read), "", Some(false), read, false),
            (begun(true, read), "", Some(true), "", false),
            (begun(false, ""), "", Some(false), "", true),
            // Сказанное иначе, но без нового, и новое, которого в начатом быть не может.
            (
                begun(true, read),
                "таблица улова: кто и сколько",
                None,
                read,
                true,
            ),
            (
                begun(true, read),
                "таблица улова «Пахомов»",
                None,
                read,
                true,
            ),
            (
                begun(true, read),
                "таблица улова, поездка 14.08",
                None,
                read,
                false,
            ),
            (
                begun(true, read),
                "таблица улова «Соловьёв»",
                None,
                read,
                false,
            ),
        ] {
            let fits = begun.suits(App::Excel, (topic, his), source, (&[], false));
            assert_eq!(fits.is_ok(), serves, "{topic} {his:?} {fits:?}");
            let elsewhere = begun.suits(App::Word, (topic, his), source, (&[], false));
            assert!(elsewhere.is_err());
        }
    }

    #[test]
    fn what_the_owner_said_is_not_added() {
        let said = ["30", "1.3", "200000"].map(str::to_owned);
        for (phrase, topic) in [
            ("наценка", "add 30% markup = price * 1.30"),
            ("наценка", "loan of 200,000."),
            ("убери секатор", "Удали строку «Секатор»"),
            ("убери секатор", "Удали строку Секатора"),
            ("посчитай сумму", "записать =SUM(B2:B5) в B6"),
        ] {
            assert!(Added::to(phrase, &said, topic).is_empty(), "{topic}");
        }
        for topic in [
            "price * 1.35",
            "Удали строку «Секатор»",
            "Удали строку Секатора",
            "исправь B4",
        ] {
            assert!(!Added::to("убери его", &said, topic).is_empty(), "{topic}");
        }
    }

    /// Первый мозг назвал место, и макет годится, только если правит его.
    #[test]
    fn a_draft_about_another_place_is_not_taken() {
        let cell = |at: &str| {
            format!(
                r#"{{"name":"Цена","ops":[{{"op":"range","at":"{at}","values":[[950]],"replace":true}}]}}"#
            )
        };
        let paragraph = |n: u32| {
            format!(
                r#"{{"name":"Хранение","ops":[{{"op":"edit_paragraph","n":{n},"look":{{"bold":true}}}}]}}"#
            )
        };
        let reply = str::to_owned;
        for (map, topic, right, wrong) in [
            (SHEET, "у «Секатор» цена 950", cell("B4"), cell("B3")),
            (SHEET, "в B4 поставь 950", cell("B4"), cell("B5")),
            (
                SHEET,
                "в строке 4 замени 900 на 950",
                cell("B4"),
                cell("B2"),
            ),
            (SHEET, "для Чижова в «Кто привёз»", cell("C5"), cell("B5")),
            (TEXT, "сделай жирным «Хранение»", paragraph(3), paragraph(1)),
            (TEXT, "абзац 4 жирным", paragraph(4), paragraph(3)),
            // Чего в документе нет, обязано быть в самом ответе.
            (
                SHEET,
                "добавь строку «Тяпка» 23.12.2026",
                reply(
                    r#"{"ops":[{"op":"range","at":"A6","values":[["Тяпка","=DATE(2026,12,23)"]]}]}"#,
                ),
                reply(
                    r#"{"ops":[{"op":"range","at":"A6","values":[["Мотыга","=DATE(2026,12,23)"]]}]}"#,
                ),
            ),
            // Место сортировки вся таблица, а столбец она называет словом.
            (
                SHEET,
                "отсортируй строки 2-5 по «Цена»",
                reply(r#"{"ops":[{"op":"on_sheet"},{"op":"sort","by":"Цена"}]}"#),
                reply(r#"{"ops":[{"op":"on_sheet"},{"op":"sort","by":"Товар"}]}"#),
            ),
            (
                SHEET,
                "удали строки, где «Кто привёз» Осипов",
                reply(r#"{"ops":[{"op":"delete_rows","column":"Кто привёз","value":"Осипов"}]}"#),
                reply(r#"{"ops":[{"op":"delete_rows","column":"Кто привёз","value":"Чижов"}]}"#),
            ),
        ] {
            let added = Added::to("а теперь это", &[], topic);
            assert!(added.is_in(&right, map), "{topic}: {right}");
            assert!(!added.is_in(&wrong, map), "{topic}: {wrong}");
        }
        // «Его» первый мозг назвал просто словом, без кавычек.
        let topic = "удали строку секатор";
        let added = Added::to("убери его", &[], topic).of_it("убери его", topic);
        let gone = |row: u32| format!(r#"{{"ops":[{{"op":"delete_rows","row":{row}}}]}}"#);
        assert!(added.is_in(&gone(4), SHEET));
        assert!(!added.is_in(&gone(3), SHEET));
        // В пустом документе путать нечего: заголовки придумывает любой из них.
        let added = Added::to("сделай тут список покупок", &[], "столбцы «Товар» и «Цена»");
        assert!(added.is_in(&cell("A1"), "OPEN SHEET \"Лист1\", EMPTY"));
    }
}
