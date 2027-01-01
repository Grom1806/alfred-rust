//! Общие руки для тренировки и настоящей работы: положить значение в поле, отправить, дождаться
//! ответа сайта и понять, получилось ли. Одно место, чтобы выученное на площадке и делаемое по
//! просьбе хозяина работало одинаково.

use std::thread::sleep;
use std::time::{Duration, Instant};

use alfred_domain::Reversibility;
use alfred_web::Browser;

use crate::guard::origin_of as canon;
use crate::kinds::{Kind, kind_of};
use crate::model::{Field, Form, NoticeKind, Page};
use crate::recipe::{Dispatch, Fill};
use crate::vocab::{Act, classify, safe_in_sandbox};

/// Сколько ждём ответа сайта на просьбу хозяина. Ответ виден сразу: ждёт только молчание.
pub const REPLY_WAIT: Duration = Duration::from_secs(6);
/// То же на своей учебной площадке: она рядом, а неудачных проб много.
pub const DRILL_WAIT: Duration = Duration::from_millis(1500);
/// Шаг опроса ответа.
pub const REPLY_STEP: Duration = Duration::from_millis(60);

/// Положить значение в поле выбранным способом.
pub fn put<B: Browser + ?Sized>(b: &mut B, how: Fill, f: &Field, value: &str) -> bool {
    match how {
        Fill::Label => b.fill_field(&f.n, value).is_ok(),
        Fill::Selector => b.type_into(&f.s, value, false).is_ok(),
    }
}

/// Форма, с которой работаем: та, где больше полей, которые можно заполнять.
#[must_use]
pub fn pick_form(page: &Page) -> Option<&Form> {
    // Форма, которая отправляет данные на чужой сайт, не заполняется никогда.
    page.forms
        .iter()
        .filter(|f| !f.act.starts_with("ext:") && f.f.iter().any(|x| x.x == 0))
        .max_by_key(|f| f.f.len())
}

/// Кнопки отправки формы: свои или (у форм без тега) кнопки рядом с полями.
fn submits<'a>(page: &'a Page, form: &'a Form) -> Vec<&'a str> {
    let own: Vec<&str> = form.s.iter().map(|s| s.n.as_ref()).collect();
    if own.is_empty() {
        page.buttons
            .iter()
            .filter(|b| b.d == 0 && b.g.as_ref() != "nav")
            .map(|b| b.n.as_ref())
            .collect()
    } else {
        own
    }
}

/// Подпись кнопки, которую можно нажать БЕЗ слова хозяина: только «сохранить» и «создать».
/// Неизвестная подпись («Cancel», «Reset all data») не годится: она может быть чем угодно.
#[must_use]
pub fn submit_label(page: &Page, form: &Form) -> Option<String> {
    submits(page, form)
        .into_iter()
        .filter(|l| safe_in_sandbox(l, false))
        .filter_map(|l| match classify(l) {
            Some(Act::Save) => Some((0, l)),
            Some(Act::Create) => Some((1, l)),
            _ => None,
        })
        .min_by_key(|x| x.0)
        .map(|x| x.1.to_owned())
}

/// Можно ли отправлять форму из поля, как по Enter: кнопка при этом не видна, поэтому нужно, чтобы
/// ВСЕ кнопки отправки были безопасными и среди них было «сохранить» или «создать».
#[must_use]
pub fn enter_ok(page: &Page, form: &Form) -> bool {
    let all = submits(page, form);
    !all.is_empty()
        && all.iter().all(|l| safe_in_sandbox(l, false))
        && all
            .iter()
            .any(|l| matches!(classify(l), Some(Act::Save | Act::Create)))
}

/// Отправить: нажать кнопку или отправить форму из поля. Кнопка идёт через общую защиту
/// (`Reversibility::Reversible` — опаснее найденная подпись не нажмётся).
pub fn send<B: Browser + ?Sized>(
    b: &mut B,
    how: Dispatch,
    label: Option<&str>,
    field: Option<(&Field, &str)>,
) -> bool {
    match how {
        Dispatch::Button => {
            label.is_some_and(|l| b.click_text(l, Reversibility::Reversible).is_ok())
        }
        Dispatch::Enter => field.is_some_and(|(f, v)| b.type_into(&f.s, v, true).is_ok()),
    }
}

/// Что сайт ответил на отправку.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Ошибка: уведомление об ошибке или поле, которое браузер считает неверным.
    pub failed: bool,
    /// Сайт сообщил об успехе, ушёл на другую страницу или очистил форму.
    pub succeeded: bool,
    /// Сайт увёл на вход или на другой сайт: нужен вход хозяина.
    pub kicked_out: bool,
    /// Что сайт написал в ответ. Плашка, висевшая до отправки, сюда не попадает.
    pub said: Option<Box<str>>,
}

/// Форма очистилась: считается, только если значения читались и до отправки поля были заполнены.
/// Иначе «пусто» ничего не доказывает (значения не видны) и нужен ответ сайта.
fn cleared(p: &Page, filled_before: bool) -> bool {
    p.vals
        && filled_before
        && pick_form(p).is_none_or(|f| {
            f.f.iter()
                .filter(|x| x.x == 0)
                .all(|x| x.v.as_deref().is_none_or(str::is_empty))
        })
}

/// Вернулась ли та же форма: в ней не меньше половины прежних подписей. К подписи сайт мог
/// дописать причину отказа.
fn same_form(p: &Page, before: &Page) -> bool {
    let (Some(new), Some(old)) = (pick_form(p), pick_form(before)) else {
        return false;
    };
    let kept = old
        .f
        .iter()
        .filter(|o| new.f.iter().any(|n| n.n.starts_with(o.n.as_ref())))
        .count();
    kept * 2 >= old.f.len()
}

/// Новая плашка страницы: сначала ошибка, затем успех, затем прочее.
fn answer_of(p: &Page, before: &Page) -> Option<Box<str>> {
    p.notices
        .iter()
        .filter(|n| !before.notices.iter().any(|o| o.k == n.k && o.t == n.t))
        .min_by_key(|n| match n.k {
            NoticeKind::Err => 0,
            NoticeKind::Ok => 1,
            NoticeKind::Info => 2,
        })
        .map(|n| n.t.clone())
}

/// Дождаться ответа сайта (новое уведомление, смена адреса или очистка формы) и оценить его.
/// Уведомление, которое висело до отправки, ответом не считается. Уход на вход в учётную запись
/// или на другой сайт это неудача: сеанс истёк или страницу подменили.
pub fn wait_reply(
    mut see: impl FnMut() -> Option<Page>,
    before: &Page,
    filled_before: bool,
    wait: Duration,
) -> Option<Verdict> {
    let fresh = |p: &Page, k: NoticeKind| {
        p.notices
            .iter()
            .any(|n| n.k == k && !before.notices.iter().any(|o| o.k == n.k && o.t == n.t))
    };
    let since = Instant::now();
    let mut stuck = false;
    while since.elapsed() < wait {
        sleep(REPLY_STEP);
        let Some(p) = see() else { continue };
        let moved = p.url != before.url || canon(&p.origin) != canon(&before.origin);
        let said = fresh(&p, NoticeKind::Ok) || fresh(&p, NoticeKind::Err);
        let clear = cleared(&p, filled_before);
        let kicked_out = kind_of(&p) == Kind::Login || canon(&p.origin) != canon(&before.origin);
        let refused = p.born != before.born && p.code >= 400;
        // Та же форма по новому адресу ещё не успех: так сайты возвращают и отказ.
        let left = moved && !same_form(&p, before);
        if !(said || left || clear || kicked_out || refused) {
            // Браузер сам не пустил форму: поле пустое или неверное.
            stuck = !moved
                && p.born == before.born
                && pick_form(&p).is_some_and(|f| f.f.iter().any(|x| x.i == 1 && x.x == 0));
            continue;
        }
        // Пустые обязательные поля новой или очищенной формы тоже «неверные»: это не отказ.
        let failed = kicked_out || refused || fresh(&p, NoticeKind::Err);
        let succeeded = !failed && (fresh(&p, NoticeKind::Ok) || left || clear);
        return Some(Verdict {
            failed,
            succeeded,
            kicked_out,
            said: answer_of(&p, before),
        });
    }
    stuck.then_some(Verdict {
        failed: true,
        succeeded: false,
        kicked_out: false,
        said: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Submit;

    fn form(labels: &[&str]) -> Form {
        Form {
            f: vec![Field {
                n: "T".into(),
                t: "text".into(),
                ..Field::default()
            }],
            s: labels
                .iter()
                .map(|l| Submit {
                    n: (*l).into(),
                    s: String::new().into(),
                })
                .collect(),
            ..Form::default()
        }
    }

    #[test]
    fn only_save_or_create_is_pressed_unknown_labels_never() {
        let none = Page::default();
        assert_eq!(submit_label(&none, &form(&["Publish", "Cancel"])), None);
        assert_eq!(submit_label(&none, &form(&["Reset all data"])), None);
        assert_eq!(
            submit_label(&none, &form(&["Cancel", "Save draft"])).as_deref(),
            Some("Save draft")
        );
    }

    #[test]
    fn enter_needs_every_button_safe_and_a_save() {
        let none = Page::default();
        assert!(enter_ok(&none, &form(&["Save"])));
        assert!(!enter_ok(&none, &form(&["Save", "Publish"])));
        assert!(!enter_ok(&none, &form(&["Cancel"])));
        assert!(!enter_ok(&none, &form(&[])));
    }

    #[test]
    fn empty_form_proves_nothing_unless_values_were_read_and_filled() {
        let mut p = Page {
            forms: vec![form(&["Save"])],
            ..Page::default()
        };
        assert!(!cleared(&p, true), "значения не читались");
        p.vals = true;
        assert!(!cleared(&p, false), "до отправки пусто было и так");
        assert!(cleared(&p, true));
    }

    fn replied(before: &Page, f: impl FnOnce(&mut Page)) -> Verdict {
        let mut next = before.clone();
        f(&mut next);
        wait_reply(|| Some(next.clone()), before, true, REPLY_STEP * 3).unwrap()
    }

    #[test]
    fn old_notice_is_not_an_answer_and_login_redirect_is_failure() {
        use crate::model::Notice;
        let old = Notice {
            k: NoticeKind::Ok,
            t: "Saved".into(),
        };
        let before = Page {
            notices: vec![old],
            url: "/new".into(),
            origin: "http://h:80".into(),
            ..Page::default()
        };
        // та же плашка, адрес тот же: доказательства нет
        assert!(wait_reply(|| Some(before.clone()), &before, true, REPLY_STEP * 3).is_none());
        let fresh = replied(&before, |p| {
            p.notices.push(Notice {
                k: NoticeKind::Ok,
                t: "Saved again".into(),
            });
        });
        assert!(fresh.succeeded);
        assert_eq!(fresh.said.as_deref(), Some("Saved again"));
        // Сохранил и открыл чистую форму: её пустое обязательное поле не отказ.
        let next_form = replied(&before, |p| {
            p.url = "/new?saved=1".into();
            p.notices.push(Notice {
                k: NoticeKind::Ok,
                t: "Created".into(),
            });
            p.forms = vec![form(&["Save"])];
            p.forms[0].f[0].i = 1;
        });
        assert!(next_form.succeeded && !next_form.failed);
        let login = replied(&before, |p| {
            p.url = "/login".into();
            p.forms = vec![Form {
                f: vec![Field {
                    n: "P".into(),
                    t: "password".into(),
                    x: 1,
                    ..Field::default()
                }],
                ..Form::default()
            }];
        });
        assert!(login.failed && login.kicked_out && !login.succeeded);
        let away = replied(&before, |p| p.origin = "https://evil.example".into());
        assert!(away.kicked_out);
    }
}
