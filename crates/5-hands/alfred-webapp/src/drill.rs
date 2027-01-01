//! Тренировка умения «заполнить и сохранить форму» на странице учебной площадки. Это `Drill` общего
//! механизма мастерства: способы пробуются по очереди, итог читается со страницы и оценивается
//! числом, лучший способ повторяется и записывается в книгу.
//!
//! Оценка (0..100) складывается из проверяемого, а не из «шаги выполнены»:
//! дошли до формы (15), поля прочитались обратно теми значениями (30), форму отправили без ошибки
//! (20), сайт ответил успехом (15), и пробная запись видна на сайте (20).

use std::thread::sleep;
use std::time::{Duration, Instant};

use alfred_domain::Reversibility;
use alfred_lessons::practice::{Drill, Trial};
use alfred_web::{Browser, OpenReport, TabId};

use crate::act::{DRILL_WAIT, enter_ok, pick_form, put, send, submit_label, wait_reply};
use crate::guard::origin_of as canon;
use crate::kinds::{Kind, template_key};
use crate::model::{Field, Form, Page};
use crate::platform::Platforms;
use crate::recipe::{Dispatch, Route, Way};
use crate::site::{Note, Site};
use crate::view::snapshot;
use crate::vocab::Act;

/// Сколько полей заполняем за одну пробу.
const MAX_FIELDS: usize = 8;
/// Шаг опроса при ожидании страницы.
const POLL_STEP: Duration = Duration::from_millis(60);
/// Сколько ждём страницу после перехода по меню.
const NAV_WAIT: Duration = Duration::from_millis(2000);
/// Предел текста страницы при проверке записи.
const READ_CHARS: usize = 30_000;

/// Пробное значение для поля, или `None`, если поле не трогаем (пароль, файл, флажок, дата).
fn sample(f: &Field, n: u32, first_text: bool) -> Option<String> {
    if f.x != 0 {
        return None;
    }
    match f.t.as_ref() {
        "email" => Some("alfred@example.test".into()),
        "url" => Some("https://example.test/alfred".into()),
        "number" | "range" => Some("7".into()),
        "tel" => Some("5550100".into()),
        "select-one" | "select" | "combobox" => {
            f.o.iter()
                .find(|o| {
                    let l = o.to_lowercase();
                    !l.is_empty()
                        && !l.starts_with(['-', '—', '–'])
                        && !l.starts_with("select")
                        && !l.starts_with("выб")
                })
                .map(ToString::to_string)
        }
        "textarea" | "editor" | "textbox" => Some(format!("Alfred text {n}")),
        "text" | "search" | "" => Some(if first_text {
            format!("Alfred {n}")
        } else {
            "Alfred test".into()
        }),
        _ => None,
    }
}

/// Нужно ли поле пробе: обязательные всегда, остальные пока есть место.
fn chosen(form: &Form) -> Vec<&Field> {
    let mut v: Vec<&Field> = form.f.iter().filter(|f| f.x == 0 && f.r == 1).collect();
    for f in form.f.iter().filter(|f| f.x == 0 && f.r == 0) {
        if v.len() >= MAX_FIELDS {
            break;
        }
        v.push(f);
    }
    // Порядок страницы.
    v.sort_by_key(|f| form.f.iter().position(|x| std::ptr::eq(x, *f)));
    v
}

/// Тренировка формы.
pub struct FormDrill<'a, B: Browser + ?Sized> {
    browser: &'a mut B,
    plats: &'a Platforms,
    site: &'a Site,
    note: &'a Note,
    entry: String,
    origin: String,
    tab: Option<TabId>,
    serial: u32,
    stop: &'a dyn Fn() -> bool,
}

impl<'a, B: Browser + ?Sized> FormDrill<'a, B> {
    /// Тренировка страницы `note` сайта `site`. `origin` — `http://хост:порт`, `stop` — не пора ли
    /// прекратить.
    pub fn new(
        browser: &'a mut B,
        plats: &'a Platforms,
        site: &'a Site,
        note: &'a Note,
        origin: &str,
        stop: &'a dyn Fn() -> bool,
    ) -> Self {
        let entry = site
            .pages
            .first()
            .map_or_else(|| "/".into(), |n| n.href.to_string());
        Self {
            browser,
            plats,
            site,
            note,
            entry: format!("{origin}{entry}"),
            origin: origin.to_owned(),
            tab: None,
            serial: 0,
            stop,
        }
    }

    fn see(&mut self, values: bool) -> Option<Page> {
        let tab = self.tab.clone()?;
        snapshot(self.browser, &tab, self.plats, values).ok()
    }

    fn opened(&mut self, r: &OpenReport) {
        self.tab = Some(r.tab.clone());
    }

    /// Дойти до страницы формы выбранным путём.
    fn reach(&mut self, route: Route) -> bool {
        match route {
            Route::Direct => {
                let url = format!("{}{}", self.origin, self.note.href);
                self.browser.open(&url).map(|r| self.opened(&r)).is_ok()
            }
            Route::Menu => {
                if self
                    .browser
                    .open(&self.entry.clone())
                    .map(|r| self.opened(&r))
                    .is_err()
                {
                    return false;
                }
                for hop in self.note.path.clone() {
                    if self
                        .browser
                        .click_text(&hop.label, Reversibility::Reversible)
                        .is_err()
                    {
                        return false;
                    }
                    // Меню раскрывается и страница меняется не мгновенно.
                    let want = template_key(&hop.href);
                    let began = Instant::now();
                    loop {
                        if self
                            .see(false)
                            .is_some_and(|p| template_key(&p.url) == want)
                        {
                            break;
                        }
                        if began.elapsed() > NAV_WAIT {
                            return false;
                        }
                        sleep(POLL_STEP);
                    }
                }
                true
            }
        }
    }

    /// Видна ли пробная запись: на этой же странице или на одной из списков сайта.
    fn persisted(&mut self, marker: &str) -> bool {
        if self
            .browser
            .read_page(READ_CHARS)
            .is_ok_and(|p| p.text.expose().contains(marker))
        {
            return true;
        }
        let lists: Vec<String> = self
            .site
            .of_kind(Kind::List)
            .take(3)
            .map(|n| format!("{}{}", self.origin, n.href))
            .collect();
        for url in lists {
            if self.browser.open(&url).is_ok()
                && self
                    .browser
                    .read_page(READ_CHARS)
                    .is_ok_and(|p| p.text.expose().contains(marker))
            {
                return true;
            }
        }
        false
    }
}

impl<B: Browser + ?Sized> Drill for FormDrill<'_, B> {
    type Way = Way;

    fn reset(&mut self) -> bool {
        // Чистая форма: страница открывается заново, а сам путь пробует `attempt`.
        self.browser
            .open(&self.entry.clone())
            .map(|r| self.opened(&r))
            .is_ok()
    }

    fn interrupted(&mut self) -> bool {
        (self.stop)()
    }

    fn attempt(&mut self, way: &Way) -> Option<Trial> {
        let began = Instant::now();
        self.serial += 1;
        let mut score = 0.0_f32;
        if !self.reach(way.reach) {
            return Some(done(score, began));
        }
        let page = self.see(true)?;
        // Прямой адрес или меню могли увести с площадки: до заполнения сверяем, где мы.
        if canon(&page.origin) != canon(&self.origin) {
            return Some(done(score, began));
        }
        let form = pick_form(&page)?.clone();
        let fields = chosen(&form);
        score += 15.0 * self.recognised(&fields);
        let (expect, marker) = self.fill_all(*way, &fields);
        // Читаем обратно: что в полях на самом деле.
        let after = self.see(true)?;
        let form_after = pick_form(&after)?;
        let wanted = fields
            .iter()
            .filter(|f| sample(f, self.serial, false).is_some())
            .count()
            .max(1);
        let matched = readback(form_after, &expect);
        #[allow(clippy::cast_precision_loss)]
        {
            score += 30.0 * (matched as f32 / wanted as f32).min(1.0);
        }
        if matched == 0 {
            return Some(done(score, began));
        }
        let label = submit_label(&after, form_after);
        let text_field = fields
            .iter()
            .find(|f| matches!(f.t.as_ref(), "text" | "search" | "email" | ""))
            .and_then(|f| {
                expect
                    .iter()
                    .find(|(s, _)| *s == f.s)
                    .map(|(_, v)| (*f, v.as_str()))
            });
        // Без кнопки (Enter) отправляем, только если все кнопки формы безопасны.
        let text_field = text_field.filter(|_| enter_ok(&after, form_after));
        // Enter запрещён (рядом опасная кнопка), а безопасная кнопка известна: нажимаем её.
        let how = if way.send == Dispatch::Enter && text_field.is_none() && label.is_some() {
            Dispatch::Button
        } else {
            way.send
        };
        if !send(self.browser, how, label.as_deref(), text_field) {
            return Some(done(score, began));
        }
        let tab = self.tab.clone()?;
        let verdict = {
            let (b, plats) = (&mut *self.browser, self.plats);
            wait_reply(
                || snapshot(b, &tab, plats, true).ok(),
                &after,
                matched > 0,
                DRILL_WAIT,
            )
        };
        let Some(v) = verdict else {
            return Some(done(score, began));
        };
        if !v.failed {
            score += 20.0;
        }
        if v.succeeded {
            score += 15.0;
        }
        if v.succeeded && !marker.is_empty() && self.persisted(&marker) {
            score += 20.0;
        }
        Some(done(score, began))
    }
}

impl<B: Browser + ?Sized> FormDrill<'_, B> {
    /// Какая часть полей, виденных при обходе, нашлась на странице (0..1).
    fn recognised(&self, fields: &[&Field]) -> f32 {
        let known = self.note.labels.len().max(1);
        let seen = self
            .note
            .labels
            .iter()
            .filter(|l| fields.iter().any(|f| f.n == **l))
            .count();
        #[allow(clippy::cast_precision_loss)]
        {
            (seen as f32 / known as f32).min(1.0)
        }
    }

    /// Заполнить поля; вернуть, что положили (селектор и значение), и пробную метку записи.
    fn fill_all(&mut self, way: Way, fields: &[&Field]) -> (Vec<(Box<str>, String)>, String) {
        let mut first_text = true;
        let (mut expect, mut marker) = (Vec::new(), String::new());
        for f in fields {
            let Some(v) = sample(f, self.serial, first_text) else {
                continue;
            };
            let plain = matches!(f.t.as_ref(), "text" | "search" | "");
            if plain && first_text {
                marker.clone_from(&v);
            }
            first_text &= !plain;
            if put(self.browser, way.fill, f, &v) {
                expect.push((f.s.clone(), v));
            }
        }
        (expect, marker)
    }
}

/// Сколько из положенных значений на самом деле стоит в полях.
fn readback(form: &Form, expect: &[(Box<str>, String)]) -> usize {
    expect
        .iter()
        .filter(|(sel, v)| {
            form.f.iter().any(|f| {
                f.s == *sel
                    && f.v.as_deref().is_some_and(|x| {
                        let (x, v) = (x.to_lowercase(), v.to_lowercase());
                        x == v || (f.t.as_ref() == "select-one" && x.contains(&v))
                    })
            })
        })
        .count()
}

fn done(score: f32, began: Instant) -> Trial {
    Trial {
        score,
        cost: u32::try_from(began.elapsed().as_millis()).unwrap_or(u32::MAX),
    }
}

/// Какую страницу учить: форма или редактор, где есть что заполнить и есть чем отправить.
#[must_use]
pub fn teachable(note: &Note) -> bool {
    matches!(note.kind, Kind::Form | Kind::Editor)
        && note.know.fields > 0
        && note
            .know
            .acts
            .iter()
            .any(|a| matches!(a, Act::Save | Act::Create))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Submit;

    fn field(n: &str, t: &str, r: u8) -> Field {
        Field {
            n: n.into(),
            t: t.into(),
            s: format!("#{n}").into(),
            r,
            ..Field::default()
        }
    }

    #[test]
    fn samples_never_touch_secrets_and_pick_real_select_option() {
        let mut pw = field("Pass", "password", 1);
        pw.x = 1;
        assert_eq!(sample(&pw, 1, true), None);
        assert_eq!(sample(&field("F", "file", 0), 1, true), None);
        assert_eq!(sample(&field("C", "checkbox", 0), 1, true), None);
        let mut sel = field("Cat", "select-one", 0);
        sel.o = vec!["— Select —".into(), "News".into()];
        assert_eq!(sample(&sel, 1, false).as_deref(), Some("News"));
        assert_eq!(
            sample(&field("T", "text", 0), 3, true).as_deref(),
            Some("Alfred 3")
        );
        assert_eq!(
            sample(&field("T", "text", 0), 3, false).as_deref(),
            Some("Alfred test")
        );
    }

    #[test]
    fn required_fields_always_chosen_dangerous_buttons_never() {
        let form = Form {
            f: (0..12)
                .map(|i| field(&format!("f{i}"), "text", u8::from(i == 11)))
                .collect(),
            s: vec![
                Submit {
                    n: "Publish".into(),
                    s: "#p".into(),
                },
                Submit {
                    n: "Save draft".into(),
                    s: "#d".into(),
                },
            ],
            ..Form::default()
        };
        let c = chosen(&form);
        assert_eq!(c.len(), MAX_FIELDS);
        assert!(c.iter().any(|f| f.n.as_ref() == "f11"));
        let page = Page {
            forms: vec![form.clone()],
            ..Page::default()
        };
        assert_eq!(submit_label(&page, &form).as_deref(), Some("Save draft"));
        let only_publish = Form {
            s: vec![Submit {
                n: "Publish".into(),
                s: "#p".into(),
            }],
            ..form
        };
        assert_eq!(submit_label(&Page::default(), &only_publish), None);
    }
}
