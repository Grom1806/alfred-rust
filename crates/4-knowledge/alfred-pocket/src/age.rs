//! Возраст письма по тому, как его пишет почта: «14:32», «5 минут назад», «23 дек.».

use std::time::Duration;

/// Старше любого кода: письмо со вчерашней или прошлой датой.
const LONG_AGO: Duration = Duration::from_hours(24);

/// Как давно пришло письмо, у которого в списке написано `shown`. `clock`: часы и минуты на ПК.
/// `None`: по написанному не понять, тогда хозяину об этом говорит вопрос.
#[must_use]
pub fn letter_age(shown: &str, clock: (u8, u8)) -> Option<Duration> {
    let low = shown.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric() && c != ':')
        .filter(|w| !w.is_empty())
        .collect();
    let starts = |list: &[&str]| words.iter().any(|w| list.iter().any(|s| w.starts_with(s)));
    if let Some(minutes) = words.windows(2).find_map(|w| {
        let unit = ["мин", "min"].iter().any(|s| w[1].starts_with(s));
        w[0].parse::<u64>().ok().filter(|n| unit && *n < 60)
    }) {
        return Some(Duration::from_mins(minutes));
    }
    if starts(&["вчера", "yesterday", "gestern"]) {
        return Some(LONG_AGO);
    }
    if ["сейчас", "только что", "just now", "gerade eben", "jetzt"].contains(&low.trim())
    {
        return Some(Duration::ZERO);
    }
    let times: Vec<(u32, u32)> = words
        .iter()
        .filter_map(|w| w.split_once(':'))
        .filter_map(|(h, m)| Some((h.parse().ok()?, m.get(..2)?.parse().ok()?)))
        .collect();
    let [(hour, minute)] = times[..] else {
        // Дата без времени: сегодняшние письма почта подписывает временем.
        let dated = times.is_empty() && low.contains(|c: char| c.is_ascii_digit());
        return dated.then_some(LONG_AGO);
    };
    let known = [
        "am",
        "pm",
        "a",
        "p",
        "m",
        "сегодня",
        "today",
        "heute",
        "uhr",
        "в",
        "at",
        "um",
    ];
    if words.iter().any(|w| !w.contains(':') && !known.contains(w)) {
        return None;
    }
    let half = |w: &str| starts(&[w]);
    let hour = match hour {
        12 if half("a") && !half("at") => 0,
        1..=11 if half("p") => hour + 12,
        _ => hour,
    };
    let came = hour * 60 + minute;
    let now = u32::from(clock.0) * 60 + u32::from(clock.1);
    // Время впереди часов значит вчера; минута разницы между почтой и ПК не в счёт.
    let ago = if came > now + 1 {
        24 * 60
    } else {
        now.saturating_sub(came)
    };
    Some(Duration::from_mins(u64::from(ago)))
}

#[cfg(test)]
mod tests {
    use super::letter_age;

    #[test]
    fn reads_the_time_as_mail_programs_write_it() {
        for (shown, want) in [
            ("14:32", Some(3)),
            ("14:36", Some(0)),
            ("23:10", Some(1440)),
            ("2:32 PM", Some(3)),
            ("12:32 am", Some(843)),
            ("Heute um 14:30 Uhr", Some(5)),
            ("14:32 (5 минут назад)", Some(5)),
            ("vor 5 Minuten", Some(5)),
            ("только что", Some(0)),
            ("Вчера, 14:32", Some(1440)),
            ("23 дек.", Some(1440)),
            ("2 ч назад", Some(1440)),
            ("чт, 24 дек. 2026 г., 14:32", None),
            ("", None),
        ] {
            let got = letter_age(shown, (14, 35)).map(|d| d.as_secs() / 60);
            assert_eq!(got, want, "{shown}");
        }
    }
}
