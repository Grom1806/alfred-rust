//! Не ходит ли дело по кругу: те же шаги с тем же итогом на том же экране.
//!
//! [`Guards`](super::guards::Guards) видят дело, которое стоит на месте. Здесь другое: мозг
//! открывает одно окно, закрывает, открывает снова. Работа на разных файлах или строках списка
//! кругом не считается, экран у неё каждый раз другой. Хранятся только отпечатки.

use std::hash::{DefaultHasher, Hash, Hasher};

/// Который раз дело пришло туда же.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Walked {
    #[default]
    New,
    /// Второй раз: мозгу об этом говорится.
    Again,
    /// Третий и дальше.
    Circle,
}

/// Пройденное одним делом.
#[derive(Debug, Default)]
pub(super) struct Trail {
    been: Vec<u64>,
    last: Walked,
}

impl Trail {
    /// Круг кончился. `screen` это экран, с которого он начался; `None`: мозг экрана не видел или
    /// ждал программу, и повтор ничего не значит.
    pub(super) fn close<'a>(
        &mut self,
        screen: Option<u64>,
        steps: impl Iterator<Item = &'a str>,
        about: &str,
    ) -> Walked {
        self.last = Walked::New;
        if let Some(screen) = screen {
            let mut h = DefaultHasher::new();
            screen.hash(&mut h);
            steps.for_each(|s| s.hash(&mut h));
            about.hash(&mut h);
            let here = h.finish();
            self.last = match self.been.iter().filter(|b| **b == here).count() {
                0 => Walked::New,
                1 => Walked::Again,
                _ => Walked::Circle,
            };
            self.been.push(here);
        }
        self.last
    }

    /// Прошлый круг прошёл уже пройденное.
    pub(super) fn came_back(&self) -> bool {
        self.last != Walked::New
    }
}
