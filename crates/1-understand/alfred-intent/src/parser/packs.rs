//! Команды программ из пакетов (`alfred-app-commands`): «сохрани», «в премьере разрежь здесь»,
//! «перейди на строку 120». Только полное совпадение фразы с фразой пакета: частичное сходство
//! здесь не годится, потому что клавиша уходит в чужую программу. Разбор без выделений памяти,
//! кроме результата, и без модели.

use alfred_domain::{ActionKind, AppCmd, Target};

use super::Parser;
use crate::Parsed;

impl Parser {
    /// Разбирает команду пакета. `None` — фраза не про пакеты. Какая программа впереди и есть ли у
    /// неё эта команда, решает исполнитель в момент действия.
    pub(super) fn pack_command(text: &str) -> Option<Parsed<'_>> {
        let hit = alfred_app_commands::builtin().resolve_phrase(text)?;
        Some(Parsed {
            kind: ActionKind::AppCommand {
                cmd: Box::new(AppCmd {
                    app: hit.app,
                    command: hit.command,
                    arg: hit.arg.map(|a| Target::new(&a)),
                    risk: alfred_domain::Reversibility::default(),
                }),
            },
            tail: None,
            confidence: 1.0,
        })
    }
}
