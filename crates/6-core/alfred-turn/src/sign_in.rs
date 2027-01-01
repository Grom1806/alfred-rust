//! «Войди в мой аккаунт на гитхабе», «залогинься»: вход без модели. Пароль подставляет браузер
//! хозяина, Альфред его не видит, см. `alfred-exec/src/screen/page/sign_in.rs`.
//!
//! Просит только хозяин своей фразой за этим ПК: мозг читает чужие страницы, и команды для него нет.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionRequest, Channel, Origin, PolicyDecision, Target, TurnEvent,
};
use alfred_exec::{CancelToken, Clock, IntentLog, SignedIn};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};
use crate::own_name::is_own_name;

const REMOTE: &str = "Входить в аккаунты могу, только когда вы за компьютером.";

/// Вежливые слова: просьбы они не меняют.
const POLITE: &[&str] = &["пожалуйста", "please", "bitte", "давай", "можешь", "теперь"];
/// «Войди»: просьба о входе и без слова «аккаунт».
const ENTER: &[&str] = &[
    "войди",
    "войти",
    "залогинься",
    "залогиниться",
    "авторизуйся",
];
/// «Зайди» говорят и о простом «открой».
const COME: &[&str] = &["зайди", "зайти", "заходи"];
const ACCOUNT: &[&str] = &[
    "аккаунт",
    "акаунт",
    "аккаунте",
    "аккаунта",
    "учетку",
    "учетную",
    "кабинет",
    "профиль",
];
const JOINT: &[&str] = &[
    "в",
    "во",
    "на",
    "к",
    "от",
    "мой",
    "свой",
    "мою",
    "свою",
    "личный",
    "запись",
    "сайт",
    "сайте",
    "под",
    "моим",
    "своим",
    "аккаунтом",
];

/// Куда войти: на странице впереди или на названном сайте (словами хозяина, потом адресом).
#[derive(Debug, PartialEq, Eq)]
enum Wish {
    Here,
    Site(String),
}

/// Слова просьбы без знаков, вежливости и имени Альфреда.
pub(crate) fn said(low: &str) -> Vec<&str> {
    low.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && !POLITE.contains(w) && !is_own_name(w))
        .collect()
}

/// Просьба ли это о входе и ни о чём больше.
fn wish(text: &str) -> Option<Wish> {
    let low = text.to_lowercase().replace('ё', "е");
    let words = said(&low);
    let (first, rest) = words.split_first()?;
    let account = rest
        .iter()
        .any(|w| ACCOUNT.contains(w) || *w == "аккаунтом");
    if !(ENTER.contains(first) || COME.contains(first) && account) {
        return None;
    }
    // «Войди и скажи, сколько …»: это уже дело для мозга.
    if rest.iter().any(|w| ["и", "потом", "затем"].contains(w)) {
        return None;
    }
    let site: Vec<&str> = rest
        .iter()
        .copied()
        .filter(|w| !JOINT.contains(w) && !ACCOUNT.contains(w))
        .collect();
    Some(match site[..] {
        [] => Wish::Here,
        _ => Wish::Site(site.join(" ")),
    })
}

const fn told(end: SignedIn) -> &'static str {
    match end {
        SignedIn::In => "Вошёл.",
        SignedIn::NothingToDo => "Входа здесь не вижу. Похоже, вы уже вошли.",
        SignedIn::Code => "Сайт просит код.",
        SignedIn::PickAccount => {
            "Выберите аккаунт в подсказке браузера и скажите «войди», дальше я сам."
        }
        SignedIn::Stayed => {
            "Нажал «Войти», но сайт не впустил. Возможно, браузер не помнит этот \
             пароль. Войдите один раз сами и дайте браузеру его сохранить."
        }
        SignedIn::NewPassword => "Здесь заводят или меняют пароль, это оставляю вам.",
        SignedIn::Risky => {
            "Поле пароля вижу, но это не похоже на обычный вход. Ничего не нажал, посмотрите сами."
        }
        SignedIn::Bank => "Вход в банк и платежи оставляю вам.",
        SignedIn::PrivateWindow => {
            "Это частное окно, сохранённых паролей в нём нет. Откройте сайт в обычном."
        }
        SignedIn::Owner => "Вижу, вы взялись сами. Не мешаю.",
        SignedIn::Cancelled => "Остановил.",
        SignedIn::NoBrowser => "Впереди не браузер. Скажите, на какой сайт войти.",
        SignedIn::NotOpened => "Не смог открыть: браузер не принял адрес.",
        SignedIn::NoFocus => "Не смог поставить курсор в поле. Щёлкните по нему и нажмите Enter.",
        SignedIn::Unseen => {
            "Сделал, что мог, но пустили ли нас, по странице не понимаю. Посмотрите на экран."
        }
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Куда просят войти, с адресом сайта. Незнакомое место это не наша просьба.
    fn sign_in_place(&mut self, text: &str) -> Option<Wish> {
        match wish(text)? {
            Wish::Here => Some(Wish::Here),
            Wish::Site(name) => match self.parser.parse(&format!("открой сайт {name}"))?.kind
            {
                ActionKind::OpenSite { site } => Some(Wish::Site(site.as_str().to_owned())),
                _ => None,
            },
        }
    }

    /// Войдёт ли код по этой фразе сам: тогда мозгу её заранее не отправляют.
    pub(crate) fn asks_sign_in(&mut self, text: &str) -> bool {
        self.sign_in_place(text).is_some()
    }

    /// Просьба войти в аккаунт. `None`: не она, дальше обычный ход.
    pub(crate) fn sign_in_command(
        &mut self,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> Option<TurnReply> {
        let Origin::Owner { channel } = input.origin else {
            return None;
        };
        let site = match self.sign_in_place(input.text)? {
            Wish::Here => None,
            Wish::Site(url) => Some(url),
        };
        let text = if channel == Channel::Remote {
            REMOTE
        } else {
            if let Some(site) = &site {
                let req = ActionRequest {
                    id: self.ids.action(),
                    turn: self.ids.turn(),
                    kind: ActionKind::OpenSite {
                        site: Target::new(site),
                    },
                    origin: input.origin,
                };
                if self.decide(&req) != PolicyDecision::Allow {
                    return None;
                }
            }
            self.exec.turn_events(true);
            let end = self.exec.sign_in(site.as_deref(), cancel);
            let code = (end == SignedIn::Code).then(|| self.code_after_login(cancel));
            self.exec.turn_events(false);
            self.exec.end_task();
            if code.is_some() {
                return code;
            }
            told(end)
        };
        Some(self.told_reply(text.to_owned()))
    }

    /// Ответ кода, за которым мозг не нужен.
    pub(crate) fn told_reply(&mut self, text: String) -> TurnReply {
        let turn = self.ids.turn();
        TurnReply {
            text,
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_is_told_from_opening_and_from_a_longer_task() {
        let site = |s: &str| Some(Wish::Site(s.to_owned()));
        for (text, want) in [
            ("Альфред, войди в мой аккаунт", Some(Wish::Here)),
            ("залогинься, пожалуйста", Some(Wish::Here)),
            ("зайди в мой аккаунт на гитхабе", site("гитхабе")),
            ("войди на github.com", site("github.com")),
            ("зайди на гитхаб в мой аккаунт", site("гитхаб")),
            ("зайди на гитхаб", None),
            ("войди на гитхаб и скажи, сколько звёзд", None),
            ("открой мой аккаунт", None),
        ] {
            assert_eq!(wish(text), want, "{text}");
        }
    }
}
