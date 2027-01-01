//! Поддельное дерево для проверки обхода без настоящих окон.

use super::{DesktopError, ExploreLimits, Explored, Mutex, PoisonError, UiExplore, WindowRef};

/// Поддельное изучение для тестов: отдаёт заданный итог и запоминает, что у него спросили.
#[derive(Debug)]
pub struct FakeExplore {
    state: Mutex<FakeState>,
}

#[derive(Debug)]
pub(super) struct FakeState {
    out: Result<Explored, DesktopError>,
    calls: usize,
    known: Vec<(u32, u64)>,
}

impl FakeExplore {
    /// Каждый вызов отдаёт `out`.
    pub fn new(out: Result<Explored, DesktopError>) -> Self {
        Self {
            state: Mutex::new(FakeState {
                out,
                calls: 0,
                known: Vec::new(),
            }),
        }
    }

    /// Сколько раз изучали.
    pub fn calls(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .calls
    }

    /// Какие разделы были названы известными при последнем вызове.
    pub fn last_known(&self) -> Vec<(u32, u64)> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .known
            .clone()
    }
}

impl UiExplore for FakeExplore {
    fn can_explore(&self, _window: WindowRef) -> bool {
        true
    }

    fn explore(
        &self,
        _window: WindowRef,
        _limits: ExploreLimits,
        known: &[(u32, u64)],
        _abort: &(dyn Fn() -> bool + Sync),
    ) -> Result<Explored, DesktopError> {
        let mut g = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        g.calls += 1;
        g.known = known.to_vec();
        g.out.clone()
    }
}
