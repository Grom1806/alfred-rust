//! Универсальные руки в живой фразе: «включи флажок …», «выбери вкладку …», «раскрой ветку …»,
//! «впиши в поле …: …», «прочитай поле …», «прокрути вниз в …».
//!
//! Глагол берётся точным совпадением, без «по звучанию»: эти действия меняют состояние чужих
//! программ. Обязательное слово-существительное после глагола («флажок», «вкладку», «поле»)
//! отличает просьбу к окну от просьбы к мозгу: «выбери мне фильм» сюда не попадает.
//! Текст и имя элемента — слова хозяина, они целиком уходят в [`Target`].

use alfred_domain::{ActionKind, AppId, Target, ValueSpec, WebScroll};

use super::Parser;
use crate::Parsed;
use crate::command::strip_polite;
use crate::normalize::{eq_fold, split_word, trim_edges};

/// Имя элемента длиннее этого — скорее целая фраза.
const MAX_NAME_WORDS: usize = 6;
/// Предел записываемого текста.
const MAX_TEXT_CHARS: usize = 500;

/// Какое действие просит глагол.
#[derive(Clone, Copy)]
enum Act {
    Toggle(Option<bool>),
    Select,
    Expand(bool),
    Read,
    Write,
    Scroll,
}

const VERBS: &[(&[&str], Act)] = &[
    (&["включи", "отметь", "поставь"], Act::Toggle(Some(true))),
    (&["выключи", "сними", "убери"], Act::Toggle(Some(false))),
    (&["переключи", "переключить"], Act::Toggle(None)),
    (&["выбери", "выбрать", "выделите"], Act::Select),
    (&["раскрой", "раскрыть"], Act::Expand(true)),
    (&["схлопни", "свёрни", "сверни"], Act::Expand(false)),
    (&["прочитай", "прочти", "зачитай"], Act::Read),
    (&["впиши", "введи", "запиши", "задай"], Act::Write),
    (&["прокрути", "пролистай"], Act::Scroll),
];

const TOGGLE_NOUNS: &[&str] = &[
    "флажок",
    "галочку",
    "галку",
    "переключатель",
    "тумблер",
    "опцию",
    "чекбокс",
];
const SELECT_NOUNS: &[&str] = &["вкладку", "пункт", "элемент", "строку", "вариант", "запись"];
const EXPAND_NOUNS: &[&str] = &["ветку", "список", "дерево", "папку"];
const READ_NOUNS: &[&str] = &["поле", "значение", "надпись", "подпись", "статус", "строку"];
const FIELD_NOUNS: &[&str] = &["поле", "поля", "строку", "строке", "поле:"];
/// Слова между глаголом и существительным, имени не часть.
const GLUE: &[&str] = &["на", "в", "во", "у", "этот", "эту", "эту:"];

fn is_in(w: &str, list: &[&str]) -> bool {
    list.iter().any(|x| eq_fold(trim_edges(w), x))
}

/// Остаток после слова-существительного из `nouns` (до него можно пропустить слова-связки).
fn after_noun<'a>(rest: &'a str, nouns: &[&str]) -> Option<&'a str> {
    let mut rest = trim_edges(rest);
    // Не больше двух связок: «включи на странице флажок …» не разбираем.
    for _ in 0..3 {
        let (w, tail) = split_word(rest);
        if w.is_empty() {
            return None;
        }
        if is_in(w, nouns) {
            let tail = trim_edges(tail);
            return (!tail.is_empty()).then_some(tail);
        }
        if !is_in(w, GLUE) {
            return None;
        }
        rest = trim_edges(tail);
    }
    None
}

impl Parser {
    /// Разбирает универсальные руки. `None` — фраза не про них.
    pub(super) fn ui<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let mut words = text.split_whitespace().map(trim_edges);
        let mut first = words.next()?;
        // Обращение и вежливое слово перед глаголом.
        let mut skipped = 0;
        while skipped < 2 && self.is_noise(first) {
            first = words.next()?;
            skipped += 1;
        }
        let act = VERBS
            .iter()
            .find(|(forms, _)| forms.iter().any(|f| eq_fold(first, f)))
            .map(|(_, a)| *a)?;
        let at = first.as_ptr() as usize - text.as_ptr() as usize + first.len();
        let rest = &text[at..];
        match act {
            Act::Toggle(on) => {
                let tail = after_noun(rest, TOGGLE_NOUNS)?;
                self.element(tail, |app, target| ActionKind::Toggle { app, target, on })
            }
            Act::Select => {
                let tail = after_noun(rest, SELECT_NOUNS)?;
                self.element(tail, |app, target| ActionKind::Select { app, target })
            }
            Act::Expand(open) => {
                let tail = after_noun(rest, EXPAND_NOUNS)?;
                self.element(tail, |app, target| ActionKind::Expand { app, target, open })
            }
            Act::Read => {
                let tail = after_noun(rest, READ_NOUNS)?;
                self.element(tail, |app, target| ActionKind::ReadValue { app, target })
            }
            Act::Write => self.write(rest),
            Act::Scroll => self.scroll(rest),
        }
    }

    /// Имя элемента и необязательное «в <программе>», затем действие.
    fn element<'a>(
        &mut self,
        tail: &'a str,
        make: impl FnOnce(Option<AppId>, Target) -> ActionKind,
    ) -> Option<Parsed<'a>> {
        let (body, rest) = self.split_clause(tail, true);
        let (name, app) = self.split_app(body);
        let name = strip_polite(name);
        let count = name.split_whitespace().count();
        if count == 0 || count > MAX_NAME_WORDS {
            return None;
        }
        Some(Parsed {
            kind: make(app, Target::new(name)),
            tail: rest,
            confidence: 1.0,
        })
    }

    /// «впиши в поле поиска: привет»: двоеточие или слово «равно» отделяют имя от текста.
    /// Без разделителя фраза остаётся обычным вводом текста («введи привет»).
    fn write<'a>(&mut self, rest: &'a str) -> Option<Parsed<'a>> {
        let tail = after_noun(rest, FIELD_NOUNS)?;
        let (head, value) = split_value(tail)?;
        let (name, app) = self.split_app(trim_edges(head));
        let name = trim_edges(name);
        let count = name.split_whitespace().count();
        if count == 0 || count > MAX_NAME_WORDS {
            return None;
        }
        let (body, rest) = self.split_clause(trim_edges(value), true);
        let text = strip_polite(body);
        if text.is_empty() || text.chars().count() > MAX_TEXT_CHARS {
            return None;
        }
        Some(Parsed {
            kind: ActionKind::SetValue {
                app,
                spec: Box::new(ValueSpec {
                    target: Target::new(name),
                    text: Target::new(text),
                }),
            },
            tail: rest,
            confidence: 1.0,
        })
    }

    /// «прокрути вниз в блокноте» / «прокрути список вниз в …». Без названной программы это
    /// прокрутка страницы Chrome (она разбирается позже), поэтому здесь программа обязательна,
    /// кроме самого Chrome: у него своя, быстрая прокрутка.
    fn scroll<'a>(&mut self, rest: &'a str) -> Option<Parsed<'a>> {
        let (body, tail) = self.split_clause(trim_edges(rest), true);
        let (what, app) = self.split_app(body);
        let app = app.filter(|a| a.as_str() != "chrome")?;
        let mut dir = None;
        let mut name_words: Vec<&str> = Vec::new();
        for w in what.split_whitespace().map(trim_edges) {
            match scroll_dir(w) {
                Some(d) if dir.is_none() => dir = Some(d),
                Some(_) => return None,
                None if is_in(
                    w,
                    &[
                        "список",
                        "окно",
                        "страницу",
                        "вкладку",
                        "немного",
                        "ещё",
                        "еще",
                    ],
                ) => {}
                None => name_words.push(w),
            }
        }
        if name_words.len() > MAX_NAME_WORDS {
            return None;
        }
        let name = name_words.join(" ");
        Some(Parsed {
            kind: ActionKind::Scroll {
                app: Some(app),
                target: (!name.is_empty()).then(|| Target::new(&name)),
                dir: dir?,
            },
            tail,
            confidence: 1.0,
        })
    }
}

fn scroll_dir(w: &str) -> Option<WebScroll> {
    [
        (WebScroll::Down, &["вниз", "ниже", "дальше"][..]),
        (WebScroll::Up, &["вверх", "выше"][..]),
        (WebScroll::Top, &["наверх", "начало", "начала"][..]),
        (WebScroll::Bottom, &["конец", "конца", "низ"][..]),
    ]
    .into_iter()
    .find(|(_, forms)| is_in(w, forms))
    .map(|(d, _)| d)
}

/// Делит «имя: текст» или «имя равно текст».
fn split_value(s: &str) -> Option<(&str, &str)> {
    if let Some(i) = s.find(':') {
        return Some((&s[..i], &s[i + 1..]));
    }
    for w in s.split_whitespace() {
        let start = w.as_ptr() as usize - s.as_ptr() as usize;
        if eq_fold(trim_edges(w), "равно") {
            return Some((&s[..start], &s[start + w.len()..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(t: &str) -> Option<ActionKind> {
        Parser::default().parse(t).map(|p| p.kind)
    }

    fn app(n: &str) -> AppId {
        AppId::new(n).unwrap_or_else(|| unreachable!("имя верное"))
    }

    fn t(s: &str) -> Target {
        Target::new(s)
    }

    #[test]
    fn toggle_phrases() {
        assert_eq!(
            parse("включи флажок Запоминать меня"),
            Some(ActionKind::Toggle {
                app: None,
                target: t("Запоминать меня"),
                on: Some(true)
            })
        );
        assert_eq!(
            parse("Альфред, сними галочку Автозапуск в блокноте"),
            Some(ActionKind::Toggle {
                app: Some(app("notepad")),
                target: t("Автозапуск"),
                on: Some(false)
            })
        );
        assert_eq!(
            parse("переключи переключатель Звук в хроме"),
            Some(ActionKind::Toggle {
                app: Some(app("chrome")),
                target: t("Звук"),
                on: None
            })
        );
    }

    #[test]
    fn select_expand_read_phrases() {
        assert_eq!(
            parse("выбери вкладку Почта в хроме"),
            Some(ActionKind::Select {
                app: Some(app("chrome")),
                target: t("Почта")
            })
        );
        assert_eq!(
            parse("раскрой ветку Папки"),
            Some(ActionKind::Expand {
                app: None,
                target: t("Папки"),
                open: true
            })
        );
        assert_eq!(
            parse("схлопни список Папки"),
            Some(ActionKind::Expand {
                app: None,
                target: t("Папки"),
                open: false
            })
        );
        assert_eq!(
            parse("прочитай поле Адрес в хроме"),
            Some(ActionKind::ReadValue {
                app: Some(app("chrome")),
                target: t("Адрес")
            })
        );
    }

    #[test]
    fn write_needs_a_separator_and_keeps_plain_typing_alone() {
        assert_eq!(
            parse("впиши в поле Поиск: кошки и собаки"),
            Some(ActionKind::SetValue {
                app: None,
                spec: Box::new(ValueSpec {
                    target: t("Поиск"),
                    text: t("кошки и собаки")
                })
            })
        );
        assert_eq!(
            parse("введи в поле Адрес в хроме равно example.com"),
            Some(ActionKind::SetValue {
                app: Some(app("chrome")),
                spec: Box::new(ValueSpec {
                    target: t("Адрес"),
                    text: t("example.com")
                })
            })
        );
        // Без разделителя это обычный ввод текста там, где курсор.
        assert_eq!(
            parse("введи привет"),
            Some(ActionKind::TypeText {
                text: t("привет")
            })
        );
    }

    #[test]
    fn scroll_needs_a_program_other_than_chrome() {
        assert_eq!(
            parse("прокрути список Письма вниз в блокноте"),
            Some(ActionKind::Scroll {
                app: Some(app("notepad")),
                target: Some(t("Письма")),
                dir: WebScroll::Down
            })
        );
        assert_eq!(
            parse("прокрути вверх в блокноте"),
            Some(ActionKind::Scroll {
                app: Some(app("notepad")),
                target: None,
                dir: WebScroll::Up
            })
        );
        // Страница Chrome и прокрутка без программы остаются прокруткой страницы.
        assert_eq!(
            parse("прокрути вниз"),
            Some(ActionKind::WebScroll {
                dir: WebScroll::Down
            })
        );
        assert!(!matches!(
            parse("прокрути вниз в хроме"),
            Some(ActionKind::Scroll { .. })
        ));
    }

    #[test]
    fn requests_for_the_brain_and_settings_are_not_swallowed() {
        for phrase in [
            "выбери мне фильм на вечер",
            "включи музыку",
            "включи тёмную тему",
            "выключи звук",
            "прочитай страницу",
            "прочитай мне книгу",
            "поставь будильник на семь",
            "убери мусор из комнаты",
        ] {
            let k = parse(phrase);
            assert!(
                !matches!(
                    k,
                    Some(
                        ActionKind::Toggle { .. }
                            | ActionKind::Select { .. }
                            | ActionKind::Expand { .. }
                            | ActionKind::ReadValue { .. }
                            | ActionKind::SetValue { .. }
                            | ActionKind::Scroll { .. }
                    )
                ),
                "{phrase}: {k:?}"
            );
        }
    }

    #[test]
    fn owner_text_is_not_in_debug() {
        let k = parse("впиши в поле Поиск: секретный запрос").unwrap_or(ActionKind::UndoLast);
        assert!(!format!("{k:?}").contains("секретный"));
    }
}
