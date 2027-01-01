//! Что из просьбы хозяин велел сделать потом: «закрой хром, а комп выключи через час».
//!
//! Отложенное раньше срока не делает ни код, ни мозг. А то, что просили сейчас, из-за чужого срока
//! отказа не слышит, и фраза, в которой код срока не понял, уходит мозгу, а не кончается отказом.

use std::cell::Cell;
use std::mem::discriminant;

use alfred_domain::{ActionKind, Reversibility};
use alfred_intent::{Due, Parser, put_off, shares};

use crate::provenance::speaks_of;

/// Дела просьбы, в которой хоть одно отложено.
#[derive(Default)]
pub(crate) struct Later {
    deeds: Vec<Deed>,
    /// Мозг уже знает, что в просьбе назван срок.
    told: Cell<bool>,
    /// Мозг уже знает, что день напоминания показался коду другим.
    day: Cell<bool>,
}

struct Deed {
    due: Due,
    said: String,
    /// Пусто, если код этого дела не понял.
    kind: Option<ActionKind>,
}

impl Later {
    pub(crate) fn of(text: &str, parser: &mut Parser) -> Self {
        let deeds = shares(text).into_iter().map(|share| Deed {
            due: share.due,
            kind: parser.parse(&share.deed).map(|p| p.kind),
            said: share.deed,
        });
        let mut deeds: Vec<Deed> = deeds.collect();
        // «Приберись, а архивы потом»: срок есть, а дел по словам не видно. Чей он, неизвестно.
        if deeds.is_empty() && put_off(text) {
            deeds.push(Deed {
                due: Due::Later,
                said: text.to_owned(),
                kind: None,
            });
        }
        Self {
            deeds,
            told: Cell::new(false),
            day: Cell::new(false),
        }
    }

    /// Сказать ли мозгу о сроке сразу, вместе с экраном. Знает о нём с первой строки, значит вопрос
    /// [`Self::returns`] уже не стоит лишнего круга: 25.12 он вернул четыре строки, и все четыре зря.
    pub(crate) fn tells(&self) -> bool {
        self.told.set(self.is_any() || self.told.get());
        self.is_any()
    }

    /// Отложено ли в просьбе хоть что-то.
    pub(crate) fn is_any(&self) -> bool {
        self.deeds.iter().any(|deed| deed.due != Due::Now)
    }

    /// Вернуть ли строку мозгу: в просьбе назван срок, а чей он, видит он лучше кода. «Завтра в дорогу,
    /// сделай всё по списку» (25.12) отказывало во всём списке. Один раз за просьбу; написанная снова,
    /// строка исполняется. Необратимое так не проходит.
    pub(crate) fn returns(&self, kind: &ActionKind) -> bool {
        kind.reversibility() == Reversibility::Reversible && !self.told.replace(true)
    }

    /// Вернуть ли мозгу напоминание не на тот день: один раз за просьбу.
    pub(crate) fn doubts_day(&self) -> bool {
        !self.day.replace(true)
    }

    /// Мозг о дне уже подумал: дальше решает он.
    pub(crate) fn day_is_settled(&self) -> bool {
        self.day.get()
    }

    /// Рано ли делать `kind`. Где по словам не видно, чей это срок, решает мозг; код (`by_code`) такого
    /// сам не делает.
    pub(crate) fn forbids(&self, kind: &ActionKind, by_code: bool) -> bool {
        if self.deeds.is_empty() || !kind.too_early() {
            return false;
        }
        let known = self.told.get() && kind.reversibility() == Reversibility::Reversible;
        if known && !by_code {
            return false;
        }
        let is_now = |due| due == Due::Now || due == Due::Unsure && !by_code;
        let (now, later): (Vec<_>, Vec<_>) = self.deeds.iter().partition(|deed| is_now(deed.due));
        let same = |deed: &&Deed| deed.kind.as_ref() == Some(kind);
        if now.iter().any(same) {
            return false;
        }
        let akin = |deed: &&Deed| {
            let kind = discriminant(kind);
            deed.kind.as_ref().is_some_and(|d| discriminant(d) == kind)
        };
        if later.iter().any(akin) {
            return true;
        }
        let unknown = |deed: &&Deed| deed.kind.is_none();
        let clear = !later.iter().any(unknown);
        if now.iter().any(akin) {
            // «Удали файл отчёт 1, а отчёт 2 завтра»: отложенного код не понял, и лишнее видно только по
            // имени. Оно должно подходить к делу для этой минуты не хуже, чем к отложенному.
            return !clear
                && named(kind).is_some_and(|name| {
                    let best = |deeds: &mut dyn Iterator<Item = &&Deed>| {
                        deeds.map(|d| shared(name, &d.said)).max().unwrap_or(0)
                    };
                    let asked = best(&mut now.iter().filter(|d| akin(d)));
                    asked == 0 || asked < best(&mut later.iter())
                });
        }
        // Дело для этой минуты код не узнал: это может быть оно, если всё отложенное он узнал.
        !(clear && now.iter().any(unknown))
    }
}

/// Сколько слов имени сказано в деле.
fn shared(name: &str, said: &str) -> usize {
    let said_word = |w: &&str| {
        let number = w.chars().all(|c| c.is_ascii_digit());
        if number {
            said.split_whitespace().any(|s| s == *w)
        } else {
            speaks_of(w, said)
        }
    };
    name.split_whitespace().filter(said_word).count()
}

/// Имя того, что пропадёт или изменится.
fn named(kind: &ActionKind) -> Option<&str> {
    match kind {
        ActionKind::DeleteFile { query }
        | ActionKind::MoveFile { query, .. }
        | ActionKind::RenameFile { query, .. }
        | ActionKind::Press { target: query, .. }
        | ActionKind::Toggle { target: query, .. }
        | ActionKind::Forget { query } => Some(query.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use alfred_domain::{ActionKind, Target};
    use alfred_intent::{AppCatalog, Parser};

    use super::Later;

    #[test]
    fn what_was_put_off_is_not_deleted_now() {
        for (text, name, early) in [
            ("удали файл отчёт 1, а отчёт 2 завтра", "отчёт 2", true),
            ("удали файл отчёт 1, а отчёт 2 завтра", "отчёт 1", false),
            ("удали файл отчёт, а остальные завтра", "отчёт", false),
            ("удали файл отчёт, а нет, лучше завтра", "отчёт", true),
            ("приберись, а архивы потом", "архивы", true),
        ] {
            let later = Later::of(text, &mut Parser::new(AppCatalog::default()));
            let query = Target::new(name);
            let kind = ActionKind::DeleteFile { query };
            assert_eq!(later.forbids(&kind, false), early, "{text}: {name}");
        }
    }

    /// Один раз срок возвращает строку мозгу, дальше решает он. Код и необратимое по-прежнему ждут.
    #[test]
    fn the_brain_decides_whose_time_it_is() {
        let of = |text| Later::of(text, &mut Parser::new(AppCatalog::default()));
        let later = of("завтра в дорогу. в файле поездка четыре дела, займись всеми");
        let (query, dest) = (Target::new("билеты"), Target::new("desktop"));
        let copy = ActionKind::CopyFile { query, dest };
        assert!(later.forbids(&copy, false));
        assert!(later.returns(&copy) && !later.returns(&copy));
        assert!(!later.forbids(&copy, false) && later.forbids(&copy, true));
        let query = Target::new("отпуск");
        let forget = ActionKind::Forget { query };
        let later = of("завтра забудь про отпуск");
        assert!(later.forbids(&forget, false) && !later.returns(&forget));
        // О сроке мозг узнал вместе с экраном: спрашивать его ещё раз не о чем.
        let (query, dest) = (Target::new("билеты"), Target::new("desktop"));
        let copy = ActionKind::CopyFile { query, dest };
        let later = of("завтра в дорогу. в файле поездка четыре дела, займись всеми");
        assert!(later.tells() && !later.forbids(&copy, false) && later.forbids(&copy, true));
        let later = of("завтра забудь про отпуск");
        assert!(later.tells() && later.forbids(&forget, false));
        assert!(!of("положи билеты на рабочий стол").tells());
    }
}
