//! Каналы управления программой и выбор среди них.
//!
//! Одно и то же умение можно сделать по-разному: кнопками окна ([`Channel::Window`]), через
//! объектную модель программы ([`Channel::Object`]), через открытый протокол оболочки
//! ([`Channel::Protocol`]), правкой файла ([`Channel::File`]) или командной строкой
//! ([`Channel::Command`]). Каналы различаются ценой и риском, а годность в каждой программе
//! разная. [`Router`] пробует их по цене, запоминает, что сработало и что нет, и в следующий раз
//! не тратит время на канал, который здесь уже подводил. Окно кнопками остаётся запасным для всего.
//!
//! Все каналы меняют документ, поэтому идут только на своём листе, который открыл урок; после
//! неудачи лист возвращается в исходное, иначе следующий канал не пробуется. Порядок «объектная
//! модель раньше кнопок» здесь лишь механизм: какие каналы предлагать, решает вызывающий.

use std::collections::BTreeMap;

/// Канал управления.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    /// Объектная модель и библиотека типов программы: один вызов вместо десятков кликов.
    Object,
    /// Правка файла формата программы по его открытой спецификации.
    File,
    /// Командная строка или безголовый режим.
    Command,
    /// Отладочный протокол оболочки (веб-окно внутри программы).
    Protocol,
    /// Карта окна и кнопки: работает везде, дороже всех.
    Window,
}

impl Channel {
    /// Меняет ли канал документ, а не только читает его.
    #[must_use]
    pub fn writes(self) -> bool {
        // Кнопки окна тоже меняют документ, поэтому и им нужен свой лист.
        true
    }

    /// Цена в миллисекундах по умолчанию до первого опыта; сравнивать можно только между собой.
    #[must_use]
    pub fn default_cost(self) -> u32 {
        match self {
            Self::Object => 150,
            Self::File => 200,
            Self::Command => 600,
            Self::Protocol => 400,
            Self::Window => 3000,
        }
    }
}

/// Итог попытки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// Умение сделано, итог подтверждён по состоянию.
    Yes,
    /// Канал здесь не работает: нет объектной модели, программа закрыта для отладки и т. п.
    No,
}

/// Исполнитель канала. Настоящий ходит в программу, поддельный нужен для замера.
pub trait Runner {
    /// Какие каналы вообще есть у программы, по данным проверки (реестр, ресурсы, запуск).
    fn offers(&self, app: &str) -> Vec<Channel>;
    /// Попытка умения через канал; возвращает итог и потраченные миллисекунды.
    fn run(&mut self, app: &str, skill: &str, channel: Channel) -> (Done, u32);
    /// Вернуть лист в исходное (отмена или новый лист) после неудачной попытки. `false`: не
    /// вышло, тогда следующий канал не пробуется, чтобы не сделать дело дважды.
    fn reset_sheet(&mut self, app: &str) -> bool;
}

#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    ok: u32,
    fail: u32,
}

/// Выбор канала с памятью: что в какой программе помогало.
#[derive(Debug, Default)]
pub struct Router {
    seen: BTreeMap<(String, String, Channel), Seen>,
}

/// Итог умения через [`Router::run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Result {
    /// Канал, которым вышло; `None`: не вышло никак.
    pub by: Option<Channel>,
    /// Потрачено, миллисекунд.
    pub spent: u32,
    /// Сколько каналов пробовалось.
    pub tried: u8,
}

impl Router {
    /// Порядок каналов: проверенные удачей раньше, дважды подводившие позже, остальные по цене.
    fn order(&self, app: &str, skill: &str, mut offers: Vec<Channel>) -> Vec<Channel> {
        let get = |c: Channel| {
            self.seen
                .get(&(app.to_owned(), skill.to_owned(), c))
                .copied()
                .unwrap_or_default()
        };
        // Окно всегда последний запасной.
        offers.retain(|c| *c != Channel::Window);
        offers.sort_by_key(|c| {
            let s = get(*c);
            // Подведший без единой удачи уходит в конец; удачливый получает скидку.
            let bad = u32::from(s.fail > 0 && s.ok == 0) * 1_000_000;
            let cost = c.default_cost() / (1 + s.ok);
            bad + cost
        });
        // Не вышло дважды (всего) и ни разу не вышло: не пробуем, пока `app` не сменится. Версию
        // программы вызывающий включает в `app` (например «имя@версия»).
        offers.retain(|c| {
            let s = get(*c);
            !(s.fail >= 2 && s.ok == 0)
        });
        offers.push(Channel::Window);
        offers
    }

    /// Сделать умение: каналы по очереди, запись о каждом итоге. Записывающий канал пробуется,
    /// только если лист свой (`own_sheet`).
    pub fn run(
        &mut self,
        runner: &mut impl Runner,
        app: &str,
        skill: &str,
        own_sheet: bool,
    ) -> Result {
        let (mut spent, mut tried) = (0_u32, 0_u8);
        for c in self.order(app, skill, runner.offers(app)) {
            if c.writes() && !own_sheet {
                continue;
            }
            let (done, ms) = runner.run(app, skill, c);
            spent = spent.saturating_add(ms);
            tried = tried.saturating_add(1);
            let e = self
                .seen
                .entry((app.to_owned(), skill.to_owned(), c))
                .or_default();
            if done == Done::Yes {
                e.ok += 1;
                return Result {
                    by: Some(c),
                    spent,
                    tried,
                };
            }
            e.fail += 1;
            if !runner.reset_sheet(app) {
                break;
            }
        }
        Result {
            by: None,
            spent,
            tried,
        }
    }
}

#[cfg(test)]
mod tests;
