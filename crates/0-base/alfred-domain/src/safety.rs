//! Защита, которую выбирает хозяин: одна таблица, по ней решают все проверки.
//!
//! Меняют её только слова хозяина у компьютера или он сам в файле. Ни мозг, ни чужой текст до неё
//! не достают: у действий ([`crate::ActionKind`]) такого вида нет.

use std::fmt::Write as _;

/// О чём спрашивает защита.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    /// Читать переписку и почту.
    Chats,
    /// Читать банк.
    Bank,
    /// Читать пароли и коды.
    Secrets,
    /// Платить.
    Pay,
    /// Удалять навсегда.
    Delete,
    /// Терять несохранённую работу: выключение, выход, «не сохранять».
    Lose,
    /// Отправлять людям и публиковать.
    Send,
    /// Запускать скачанный установщик.
    Run,
    /// Рассказывать модели о хозяине, и о здоровье тоже, в начале каждого разговора.
    About,
}

/// Что делать. По возрастанию строгости: из нескольких пунктов действует самый строгий.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stand {
    /// Альфред делает сам, как только хозяин попросит.
    Own,
    /// Спрашивает «да».
    Ask,
    /// Не делает вовсе.
    Closed,
}

impl Guard {
    /// Все пункты в порядке таблицы.
    pub const ALL: [Self; 9] = [
        Self::Chats,
        Self::Bank,
        Self::Secrets,
        Self::Pay,
        Self::Delete,
        Self::Lose,
        Self::Send,
        Self::Run,
        Self::About,
    ];

    /// Пункт о том, что видит модель. Остановиться и спросить здесь пока негде, поэтому
    /// «спрашивает» здесь записывается как «закрыто».
    #[must_use]
    pub const fn reads(self) -> bool {
        matches!(self, Self::Chats | Self::Bank | Self::Secrets | Self::About)
    }

    /// Название для файла и для ответа.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Chats => "переписка и почта",
            Self::Bank => "банк",
            Self::Secrets => "пароли и коды",
            Self::Pay => "оплата",
            Self::Delete => "удаление навсегда",
            Self::Lose => "потеря несохранённого",
            Self::Send => "отправка людям",
            Self::Run => "запуск скачанных установщиков",
            Self::About => "помнить обо мне в каждом разговоре",
        }
    }
}

impl Stand {
    /// Слово для файла и для ответа.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Own => "сам",
            Self::Ask => "спрашивает",
            Self::Closed => "закрыто",
        }
    }
}

/// Таблица защиты.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Safety([Stand; 9]);

impl Default for Safety {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl Safety {
    /// «Спросит о главном»: выбор хозяина 23.12, действует, пока он не сказал другое.
    pub const STANDARD: Self = Self([
        Stand::Own,
        Stand::Closed,
        Stand::Closed,
        Stand::Ask,
        Stand::Ask,
        Stand::Ask,
        Stand::Ask,
        Stand::Ask,
        Stand::Own,
    ]);

    /// «Строгий»: чужое не читает, необратимое оставляет хозяину.
    pub const STRICT: Self = Self([
        Stand::Closed,
        Stand::Closed,
        Stand::Closed,
        Stand::Ask,
        Stand::Closed,
        Stand::Closed,
        Stand::Closed,
        Stand::Closed,
        Stand::Closed,
    ]);

    /// Что выбрано для пункта.
    #[must_use]
    pub const fn of(&self, guard: Guard) -> Stand {
        let [chats, bank, secrets, pay, delete, lose, send, run, about] = self.0;
        match guard {
            Guard::Chats => chats,
            Guard::Bank => bank,
            Guard::Secrets => secrets,
            Guard::Pay => pay,
            Guard::Delete => delete,
            Guard::Lose => lose,
            Guard::Send => send,
            Guard::Run => run,
            Guard::About => about,
        }
    }

    /// Та же таблица с другим значением пункта.
    #[must_use]
    pub fn with(mut self, guard: Guard, stand: Stand) -> Self {
        let stand = if guard.reads() && stand == Stand::Ask {
            Stand::Closed
        } else {
            stand
        };
        for (g, s) in Guard::ALL.into_iter().zip(&mut self.0) {
            if g == guard {
                *s = stand;
            }
        }
        self
    }

    /// Самое строгое из выбранного для этих пунктов. `None`: пунктов нет.
    #[must_use]
    pub fn strictest(&self, guards: &[Guard]) -> Option<Stand> {
        guards.iter().map(|g| self.of(*g)).max()
    }

    /// Прочитать файл. Пропавшая или непонятная строка значит обычное значение пункта.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let plain = |s: &str| s.trim().to_lowercase().replace('ё', "е");
        let mut table = Self::STANDARD;
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}');
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let (name, value) = (plain(name), plain(value));
            let guard = Guard::ALL.into_iter().find(|g| plain(g.title()) == name);
            let stand = [Stand::Own, Stand::Ask, Stand::Closed]
                .into_iter()
                .find(|s| s.title() == value);
            if let (Some(guard), Some(stand)) = (guard, stand) {
                table = table.with(guard, stand);
            }
        }
        table
    }

    /// Текст файла.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::from(
            "# Защита Альфреда. Справа одно слово: сам, спрашивает или закрыто.\n\
             # Меняете только вы: здесь или словами, например «не спрашивай перед удалением».\n\
             # Программу из каталога («установи …») ставлю без вопроса, только если установщики «сам» и вы\n\
             # назвали полный номер пакета, например Mozilla.Firefox.\n\
             # У переписки, банка, паролей и памяти о вас только сам или закрыто.\n",
        );
        for guard in Guard::ALL {
            let _ = writeln!(out, "{} = {}", guard.title(), self.of(guard).title());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{Guard, Safety, Stand};

    #[test]
    fn the_file_keeps_the_choice_and_a_broken_line_changes_nothing() {
        let table = Safety::STANDARD
            .with(Guard::Lose, Stand::Own)
            .with(Guard::Chats, Stand::Closed);
        assert_eq!(Safety::parse(&table.to_text()), table);
        assert_eq!(
            Safety::parse("\u{feff}Оплата = САМ\r\nбанк = да\nчто-то = сам\nмусор"),
            Safety::STANDARD.with(Guard::Pay, Stand::Own)
        );
    }
}
