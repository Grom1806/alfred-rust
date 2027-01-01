//! Книга согласий: «да» хозяина, привязанное к одному отпечатку, разовое и с сроком.

use std::fmt;
use std::time::{Duration, Instant};

use alfred_domain::{Fingerprint, Origin};

/// Почему согласие не записано.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentError {
    /// Согласие дал не хозяин: чужой текст и модель «да» за хозяина не говорят.
    NotOwner,
}

impl fmt::Display for ConsentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOwner => f.write_str("согласие может дать только хозяин"),
        }
    }
}

impl std::error::Error for ConsentError {}

/// Одно согласие: на какой отпечаток и до какого момента.
#[derive(Debug)]
struct Grant {
    fingerprint: Fingerprint,
    expires_at: Instant,
}

/// Книга согласий. Записей единицы, поэтому линейный поиск по `Vec` дешевле хеш-таблицы.
#[derive(Debug, Default)]
pub struct ConsentBook {
    grants: Vec<Grant>,
}

impl ConsentBook {
    /// Пустая книга.
    pub const fn new() -> Self {
        Self { grants: Vec::new() }
    }

    /// Записать согласие. Только от хозяина; срок считается от `now`.
    ///
    /// Повторное согласие на тот же отпечаток продлевает старое, а не копит дубли.
    ///
    /// # Errors
    /// [`ConsentError::NotOwner`], если `granted_by` не [`Origin::Owner`].
    pub fn grant(
        &mut self,
        fingerprint: Fingerprint,
        granted_by: Origin,
        now: Instant,
        ttl: Duration,
    ) -> Result<(), ConsentError> {
        if !matches!(granted_by, Origin::Owner { .. }) {
            return Err(ConsentError::NotOwner);
        }
        self.prune(now);
        // Если срок не представим, согласие считается уже истёкшим: безопаснее отказать.
        let Some(expires_at) = now.checked_add(ttl) else {
            return Ok(());
        };
        if let Some(g) = self
            .grants
            .iter_mut()
            .find(|g| g.fingerprint == fingerprint)
        {
            g.expires_at = expires_at;
        } else {
            self.grants.push(Grant {
                fingerprint,
                expires_at,
            });
        }
        Ok(())
    }

    /// Есть ли живое согласие на отпечаток. Не расходует его.
    pub fn is_valid(&self, fingerprint: &Fingerprint, now: Instant) -> bool {
        self.grants
            .iter()
            .any(|g| g.expires_at > now && g.fingerprint == *fingerprint)
    }

    /// Расходует согласие, если оно есть и не истекло.
    pub fn take(&mut self, fingerprint: &Fingerprint, now: Instant) -> bool {
        self.prune(now);
        match self
            .grants
            .iter()
            .position(|g| g.fingerprint == *fingerprint)
        {
            Some(i) => {
                self.grants.swap_remove(i);
                true
            }
            None => false,
        }
    }

    /// Выбросить истёкшие записи.
    fn prune(&mut self, now: Instant) {
        self.grants.retain(|g| g.expires_at > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::{ActionKind, AppId};

    fn fp(name: &str) -> Fingerprint {
        let app = AppId::new(name).unwrap_or_else(|| unreachable!());
        ActionKind::OpenApp { app }.fingerprint()
    }

    const TTL: Duration = Duration::from_secs(30);

    #[test]
    fn grant_then_take_once() {
        let now = Instant::now();
        let mut b = ConsentBook::new();
        assert_eq!(b.grant(fp("a"), Origin::OWNER_VOICE, now, TTL), Ok(()));
        assert!(b.is_valid(&fp("a"), now));
        assert!(b.take(&fp("a"), now));
        assert!(!b.take(&fp("a"), now));
    }

    #[test]
    fn expires() {
        let now = Instant::now();
        let mut b = ConsentBook::new();
        assert_eq!(b.grant(fp("a"), Origin::OWNER_VOICE, now, TTL), Ok(()));
        let later = now + TTL;
        assert!(!b.is_valid(&fp("a"), later));
        assert!(!b.take(&fp("a"), later));
        assert_eq!(b.grants.len(), 0, "согласий не осталось");
    }

    #[test]
    fn only_owner_grants() {
        let now = Instant::now();
        let mut b = ConsentBook::new();
        for o in [
            Origin::Foreign,
            Origin::Model {
                foreign_seen: false,
            },
            Origin::Model { foreign_seen: true },
        ] {
            assert_eq!(b.grant(fp("a"), o, now, TTL), Err(ConsentError::NotOwner));
        }
        assert!(!b.is_valid(&fp("a"), now));
    }

    #[test]
    fn other_target_never_matches_and_regrant_does_not_duplicate() {
        let now = Instant::now();
        let mut b = ConsentBook::new();
        assert_eq!(b.grant(fp("a"), Origin::OWNER_VOICE, now, TTL), Ok(()));
        assert_eq!(b.grant(fp("a"), Origin::OWNER_VOICE, now, TTL), Ok(()));
        assert_eq!(b.grants.len(), 1);
        assert!(!b.take(&fp("b"), now));
    }

    #[test]
    fn error_displays() {
        assert_ne!(ConsentError::NotOwner.to_string(), "");
    }
}
