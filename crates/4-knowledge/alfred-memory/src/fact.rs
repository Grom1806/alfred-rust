//! Факт о хозяине и его принадлежность (тема, источник, область видимости).

use std::fmt;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// О чём факт.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    /// Сам хозяин.
    Owner,
    /// Человек из окружения хозяина.
    Person(Box<str>),
    /// Место.
    Place,
    /// Предпочтение.
    Preference,
    /// Проект.
    Project,
    /// Привычный порядок дел.
    Routine,
}

impl Subject {
    /// Строка для диска: `owner`, `person:Маша`, ...
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Owner => "owner".into(),
            Self::Person(n) => format!("person:{n}"),
            Self::Place => "place".into(),
            Self::Preference => "preference".into(),
            Self::Project => "project".into(),
            Self::Routine => "routine".into(),
        }
    }

    /// Обратный разбор строки диска.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "owner" => Self::Owner,
            "place" => Self::Place,
            "preference" => Self::Preference,
            "project" => Self::Project,
            "routine" => Self::Routine,
            _ => Self::Person(s.strip_prefix("person:").filter(|n| !n.is_empty())?.into()),
        })
    }

    /// Область по умолчанию: личное остаётся на машине, проекты можно в облако.
    #[must_use]
    pub const fn default_scope(&self) -> MemoryScope {
        match self {
            Self::Project => MemoryScope::CloudAllowed,
            _ => MemoryScope::Local,
        }
    }
}

impl fmt::Debug for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

impl Serialize for Subject {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.label())
    }
}

impl<'de> Deserialize<'de> for Subject {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).ok_or_else(|| de::Error::custom("неизвестная тема факта"))
    }
}

/// Откуда факт.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Хозяин сказал прямо.
    OwnerSaid,
    /// Альфред увидел сам.
    Observed,
    /// Мозг предположил.
    Inferred,
}

impl Source {
    /// Вес доверия: сильнее источник - выше число.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::OwnerSaid => 2,
            Self::Observed => 1,
            Self::Inferred => 0,
        }
    }
}

/// Куда факту можно уходить.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    /// Только на этой машине и в локальные модели.
    Local,
    /// Можно показывать и облачным моделям.
    CloudAllowed,
}

/// Насколько доверяем модели, которой отдаём память.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelTrust {
    /// Локальная модель: видит всё.
    OnDevice,
    /// Платный облачный сервис с договорённостями о данных: видит всё.
    TrustedCloud,
    /// Бесплатное или неизвестное облако: личное не видит никогда.
    UntrustedCloud,
}

impl ModelTrust {
    /// Можно ли показать область этой модели.
    #[must_use]
    pub const fn allows(self, scope: MemoryScope) -> bool {
        matches!(
            (self, scope),
            (Self::OnDevice | Self::TrustedCloud, _)
                | (Self::UntrustedCloud, MemoryScope::CloudAllowed)
        )
    }
}

/// Факт. В `Debug` печатаются только id и тема: текст личный.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    /// Номер, не переиспользуется.
    pub id: u64,
    /// О чём.
    pub subject: Subject,
    /// Текст факта.
    pub text: String,
    /// Откуда известно.
    pub source: Source,
    /// Уверенность `0..=1`.
    pub confidence: f32,
    /// Создан (секунды Unix).
    pub created: u64,
    /// Обновлён.
    pub updated: u64,
    /// Забыть после этого момента.
    pub expires: Option<u64>,
    /// Закреплён: поиск ценит выше.
    pub pinned: bool,
    /// Область видимости.
    pub scope: MemoryScope,
}

impl fmt::Debug for Fact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fact#{}[{}]", self.id, self.subject.label())
    }
}

/// Новый факт для `remember_with` / `propose`.
#[derive(Clone)]
pub struct NewFact {
    /// О чём.
    pub subject: Subject,
    /// Текст.
    pub text: String,
    /// Источник.
    pub source: Source,
    /// Уверенность `0..=1`.
    pub confidence: f32,
    /// Срок жизни.
    pub expires: Option<u64>,
    /// Закрепить.
    pub pinned: bool,
    /// Область; `None` - по умолчанию для темы.
    pub scope: Option<MemoryScope>,
}

impl NewFact {
    /// Факт со слов хозяина.
    #[must_use]
    pub fn owner_said(subject: Subject, text: impl Into<String>) -> Self {
        Self {
            subject,
            text: text.into(),
            source: Source::OwnerSaid,
            confidence: 1.0,
            expires: None,
            pinned: false,
            scope: None,
        }
    }
}

impl fmt::Debug for NewFact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NewFact[{}]", self.subject.label())
    }
}

/// Чем закончилась запись факта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Создан новый.
    Created,
    /// Такой уже был.
    Merged,
    /// Такой уже был, теперь в нём новое: подробность или «не».
    Updated,
}

/// Результат `remember`: какой факт и что с ним случилось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remembered {
    /// Номер факта.
    pub id: u64,
    /// Что с ним стало.
    pub outcome: Outcome,
}
