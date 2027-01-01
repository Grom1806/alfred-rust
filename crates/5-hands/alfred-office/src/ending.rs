//! Что делать, когда мозг дописал ответ: всё годно, что-то исправить, начать заново или закончить
//! тем, что есть. Чистая логика без программы и мозга.
//!
//! Счёт идёт в единицах ответа: операция для `ops`, целый слайд для `slides`. В них же мозг
//! получает номера неверных.

use crate::{Op, Stream};

/// Единица ответа: одна операция или все операции одного слайда.
pub type Unit = Vec<Op>;

/// Операции по единицам ответа.
#[must_use]
pub fn units(ops: Vec<Op>, by_slides: bool) -> Vec<Unit> {
    if !by_slides {
        return ops.into_iter().map(|op| vec![op]).collect();
    }
    ops.split_inclusive(|op| matches!(op, Op::SlideDone {}))
        .map(<[Op]>::to_vec)
        .collect()
}

/// Первый ответ, в котором часть единиц не прошла проверку.
#[derive(Debug)]
pub struct Pending {
    /// Ответ целиком: его мозг и исправляет.
    pub reply: String,
    /// Неверные единицы: номер в ответе и причина.
    pub rejected: Vec<(usize, String)>,
    /// Сколько годных единиц уже выполняется (до первой неверной).
    pub live: usize,
    /// Годные единицы после первой неверной: ждут исправления, чтобы порядок не нарушился.
    pub held: Vec<Unit>,
    /// Единица ответа это слайд.
    pub by_slides: bool,
    /// Разбор исправлений: с той же темой презентации.
    pub fixes: Stream,
}

/// Чем кончился ответ мозга.
#[derive(Debug)]
pub enum End {
    /// Всё годно; осталось выполнить это.
    Whole(Vec<Op>),
    /// Мозг исправляет неверные единицы.
    Fix(Box<Pending>),
    /// Ничего ещё не выполнено: просить заново, назвав причину.
    Again(String),
    /// Ответ оборван, а дело уже идёт: доделать годное и сказать, что вышло не всё.
    Cut(Vec<Op>),
}

/// Разобрать конец ответа. `reply` — `None`, если мозг замолчал; `live` операций уже выполняется,
/// `held` ждут.
#[must_use]
pub fn end(stream: Stream, reply: Option<String>, live: &[Op], mut held: Vec<Op>) -> End {
    let by_slides = stream.by_slides();
    let rejected = stream.rejected().to_vec();
    let fixes = stream.for_fixes();
    let finished = match reply {
        Some(reply) => (stream.finish().map(|rest| (reply, rest))).map_err(|e| e.to_string()),
        None => Err("no reply".to_owned()),
    };
    match finished {
        Ok((_, rest)) if rejected.is_empty() => End::Whole(rest),
        Ok((reply, rest)) => {
            held.extend(rest);
            End::Fix(Box::new(Pending {
                reply,
                rejected,
                live: units(live.to_vec(), by_slides).len(),
                held: units(held, by_slides),
                by_slides,
                fixes,
            }))
        }
        Err(why) if live.is_empty() => End::Again(why),
        Err(_) => End::Cut(held),
    }
}

/// Исправления по местам: `None` там, где мозг снова ошибся.
#[must_use]
pub fn slots<T>(fixed: Vec<T>, wrong_at: &[usize]) -> Vec<Option<T>> {
    let total = fixed.len() + wrong_at.len();
    let mut fixed = fixed.into_iter();
    (0..total)
        .map(|n| {
            if wrong_at.contains(&n) {
                None
            } else {
                fixed.next()
            }
        })
        .collect()
}

/// Неверные единицы, которые мозг так и не исправил.
#[must_use]
pub fn still_wrong<T>(rejected: &[(usize, String)], slots: &[Option<T>]) -> Vec<(usize, String)> {
    (rejected.iter().enumerate())
        .filter(|(i, _)| slots.get(*i).is_none_or(Option::is_none))
        .map(|(_, r)| r.clone())
        .collect()
}

/// Хвост в первоначальном порядке: годные единицы, что ждали, и исправленные на месте неверных.
/// `live` годных уже выполнено. Неисправленные места пропускаются.
#[must_use]
pub fn merged_tail<T>(
    live: usize,
    held: Vec<T>,
    rejected: &[(usize, String)],
    fixed: Vec<Option<T>>,
) -> Vec<T> {
    let total = live + held.len() + rejected.len();
    let mut held = held.into_iter();
    let mut fixed = fixed.into_iter();
    let (mut seen_ok, mut tail) = (0, Vec::with_capacity(total));
    for n in 0..total {
        if rejected.iter().any(|(r, _)| *r == n) {
            tail.extend(fixed.next().flatten());
        } else {
            seen_ok += 1;
            if seen_ok > live {
                tail.extend(held.next());
            }
        }
    }
    // Лишние исправления (мозг дописал свои) идут в конец.
    tail.extend(fixed.flatten());
    tail
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    fn bad(ns: &[usize]) -> Vec<(usize, String)> {
        ns.iter().map(|n| (*n, "x".to_owned())).collect()
    }

    fn slide(title: &str) -> String {
        format!(r#"{{"layout":"title","title":"{title}"}}"#)
    }

    /// Прочитать ответ целиком, как поток: до первой неверной единицы сразу, остальные ждут.
    fn read(app: App, reply: &str) -> End {
        let mut stream = Stream::new(app);
        let (mut live, mut held) = (Vec::new(), Vec::new());
        for chunk in reply.split_inclusive('}') {
            let ops = stream.push(chunk).unwrap();
            if stream.rejected().is_empty() && held.is_empty() {
                live.extend(ops);
            } else {
                held.extend(ops);
            }
        }
        end(stream, Some(reply.to_owned()), &live, held)
    }

    #[test]
    fn a_corrected_slide_returns_whole_to_its_place_in_the_same_theme() {
        let deck = |slides: &[String]| {
            format!(
                r#"{{"name":"д","theme":"dark","slides":[{}]}}"#,
                slides.join(",")
            )
        };
        let good: Vec<String> = ["S0", "S1", "S2", "S3"].map(slide).to_vec();
        let End::Whole(rest) = read(App::PowerPoint, &deck(&good)) else {
            panic!("годный ответ")
        };
        assert_eq!(rest, []);
        let mut broken = good.clone();
        broken[2] = r#"{"layout":"нет такого"}"#.to_owned();
        let End::Fix(mut p) = read(App::PowerPoint, &deck(&broken)) else {
            panic!("один слайд неверен")
        };
        assert_eq!((p.live, p.held.len()), (2, 1));
        // Тему мозг в исправлении не повторил.
        let fix = format!(r#"{{"name":"д","slides":[{}]}}"#, good[2]);
        let fixed = units(p.fixes.push(&fix).unwrap(), p.fixes.by_slides());
        let tail = merged_tail(p.live, p.held, &p.rejected, slots(fixed, &[])).concat();

        let mut whole = Stream::new(App::PowerPoint);
        let all = units(whole.push(&deck(&good)).unwrap(), true);
        assert_eq!(tail, all[2..].concat());
    }

    #[test]
    fn a_reply_cut_off_midway_is_never_whole_and_keeps_what_was_waiting() {
        let ok = r#"{"op":"freeze","rows":1}"#;
        let wrong = r#"{"op":"нет такой"}"#;
        let cut = format!(r#"{{"name":"т","ops":[{ok},{wrong},{ok},{{"op":"ra"#);
        let End::Cut(held) = read(App::Excel, &cut) else {
            panic!("оборванный ответ не готов")
        };
        assert_eq!(held.len(), 1);
        // Не хватило только последней скобки: это целый ответ.
        assert!(matches!(
            read(App::Excel, &format!(r#"{{"name":"т","ops":[{ok}]"#)),
            End::Whole(_)
        ));
        // Ничего ещё не делалось: можно попросить заново.
        let cut = format!(r#"{{"name":"т","ops":[{wrong},{ok},"#);
        assert!(matches!(read(App::Excel, &cut), End::Again(_)));
    }

    #[test]
    fn corrected_operations_return_to_their_places() {
        // Исходно: 0 ок (уже идёт), 1 неверна, 2 и 3 ок (ждали), 4 неверна, 5 ок.
        let held = vec!["o2", "o3", "o5"];
        let both = slots(vec!["f1", "f4"], &[]);
        assert_eq!(
            merged_tail(1, held.clone(), &bad(&[1, 4]), both),
            ["f1", "o2", "o3", "f4", "o5"]
        );
        // Первую мозг снова написал неверно: вторая не занимает её место, не вышла одна.
        let second = slots(vec!["f4"], &[0]);
        assert_eq!(still_wrong(&bad(&[1, 4]), &second), bad(&[1]));
        assert_eq!(
            merged_tail(1, held, &bad(&[1, 4]), second),
            ["o2", "o3", "f4", "o5"]
        );
        // Лишнее исправление идёт в конец.
        assert_eq!(
            merged_tail(0, vec!["o1"], &bad(&[0]), slots(vec!["f0", "more"], &[])),
            ["f0", "o1", "more"]
        );
    }
}
