//! Сигнал отмены.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Дешёвый клонируемый флаг отмены: все копии видят одно состояние.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Новый сигнал, отмены нет.
    pub fn new() -> Self {
        Self::default()
    }

    /// Отменить. Необратимо: отмена не снимается.
    pub fn cancel(&self) {
        // Release/Acquire: после отмены читатель видит и всё, что писали до неё.
        self.0.store(true, Ordering::Release);
    }

    /// Была ли подана отмена.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_state() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
    }
}
