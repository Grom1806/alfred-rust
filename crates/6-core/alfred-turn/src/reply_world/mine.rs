//! Ответы о данных хозяина на странице: что вписано, чего о нём не знаю и что осталось ему.

use alfred_exec::{FormDone, FormEnd, Halt};
use alfred_pocket::{Mine, Part};

/// Чем кончилась просьба вписать данные.
pub(crate) fn form_told(end: &FormEnd) -> String {
    match end {
        FormEnd::Done(done) => return done_told(done),
        FormEnd::Empty => {
            "О себе вы ещё ничего не вписали. Скажите «открой мои данные», откроется окно."
        }
        FormEnd::NoForm => "Не вижу, в какое поле. Щёлкните по нему и скажите ещё раз.",
        FormEnd::NoPage => "Ваши данные пока вписываю только на страницах сайтов.",
        FormEnd::Bank => "В банк и платежи данные вписываете вы сами.",
        FormEnd::PrivateWindow => "Это частное окно, в него ничего не вписываю.",
        FormEnd::Unsafe => {
            "Страница без https: вписанное на ней могут прочитать посторонние. Не вписываю."
        }
        FormEnd::Moved => "Впереди уже другой сайт, ничего не вписал.",
        FormEnd::Owner => "Вижу, вы взялись сами. Не мешаю.",
        FormEnd::Cancelled => "Остановил.",
        FormEnd::Message => "В переписку свои данные вписываете вы сами.",
        FormEnd::NoFocus => "Курсор в поле не встал, ничего не вписал.",
        FormEnd::NoPocket => "Ваших данных в этой сборке ещё нет.",
    }
    .to_owned()
}

fn done_told(done: &FormDone) -> String {
    let mut said: Vec<String> = Vec::new();
    let what = named(done.put.iter().copied());
    if !what.is_empty() {
        said.push(format!("Вписал {what}."));
    }
    let doubt = named(done.doubt.iter().copied());
    if !doubt.is_empty() {
        said.push(format!("Сайт показал по-своему {doubt}, посмотрите."));
    }
    let half = named(done.half.into_iter());
    if !half.is_empty() {
        said.push(format!("Не допечатал {half}, проверьте поле."));
    }
    if !done.unknown.is_empty() {
        let missing = parts(done.unknown.iter().copied());
        said.push(format!("О себе вы ещё не вписали {missing}."));
        said.push("Скажите «открой мои данные», там и впишете.".to_owned());
    } else if done.put.is_empty() && half.is_empty() {
        said.push("Всё, что я о вас знаю, там уже стоит.".to_owned());
    }
    // Одно поле он видит сам.
    let last = match done.stopped {
        Some(Halt::Owner) => "Дальше вы сами.",
        Some(Halt::Said) => "Остановился.",
        Some(Halt::Broken) => "Скажите ещё раз, и я продолжу.",
        None if !done.left.is_empty() => "Остальное за вами.",
        None if done.put.len() > 1 => "Гляньте, всё ли верно, дальше вы сами.",
        None => return said.join(" "),
    };
    said.push(last.to_owned());
    said.join(" ")
}

/// Данные по-русски после «вписал»: «имя, адрес и почту».
pub(crate) fn named(all: impl Iterator<Item = Mine>) -> String {
    parts(all.flat_map(Mine::parts))
}

fn parts(all: impl Iterator<Item = Part>) -> String {
    let mut unique: Vec<Part> = Vec::new();
    for part in all {
        if !unique.contains(&part) {
            unique.push(part);
        }
    }
    let place = |p: &Part| matches!(p, Part::PostCode | Part::City);
    let address = unique.contains(&Part::Street) && unique.iter().any(place);
    let mut words: Vec<&str> = Vec::new();
    for part in unique {
        let word = match part {
            Part::Street | Part::House | Part::PostCode | Part::City | Part::Country if address => {
                "адрес"
            }
            Part::FirstName => "имя",
            Part::LastName => "фамилию",
            Part::Street => "улицу",
            Part::House => "номер дома",
            Part::PostCode => "индекс",
            Part::City => "город",
            Part::Country => "страну",
            Part::Phone => "телефон",
            Part::Email => "почту",
            Part::BirthDate => "дату рождения",
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    match words.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} и {last}", before.join(", ")),
        Some((only, _)) => (*only).to_owned(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_filled_is_told_shortly() {
        let full = FormDone {
            put: vec![
                Mine::FullName,
                Mine::StreetHouse,
                Mine::One(Part::PostCode),
                Mine::One(Part::City),
                Mine::One(Part::Email),
            ],
            unknown: vec![Part::Phone, Part::BirthDate],
            left: vec!["Wunschtermin".into()],
            ..FormDone::default()
        };
        let one = FormDone {
            put: vec![Mine::One(Part::Email)],
            ..FormDone::default()
        };
        let kept = FormDone {
            kept: 3,
            ..FormDone::default()
        };
        let half = |by| FormDone {
            half: Some(Mine::One(Part::Email)),
            stopped: Some(by),
            ..FormDone::default()
        };
        for (done, want) in [
            (
                half(Halt::Owner),
                "Не допечатал почту, проверьте поле. Дальше вы сами.",
            ),
            (
                half(Halt::Broken),
                "Не допечатал почту, проверьте поле. Скажите ещё раз, и я продолжу.",
            ),
            (
                full,
                "Вписал имя, фамилию, адрес и почту. О себе вы ещё не вписали телефон и дату \
                 рождения. Скажите «открой мои данные», там и впишете. Остальное за вами.",
            ),
            (one, "Вписал почту."),
            (kept, "Всё, что я о вас знаю, там уже стоит."),
        ] {
            assert_eq!(form_told(&FormEnd::Done(done)), want);
        }
    }
}
