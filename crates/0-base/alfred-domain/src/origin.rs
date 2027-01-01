use serde::{Deserialize, Serialize};

/// Канал, по которому пришла просьба хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Голос у компьютера.
    Voice,
    /// Окно Альфреда у компьютера.
    Text,
    /// Удалённо: Телеграм, мини-приложение.
    Remote,
}

/// Откуда взялась просьба о действии.
///
/// Это главный вход защиты: только [`Origin::Owner`] может что-то разрешить.
/// Текст страницы, письма, окна или ответ модели, повторяющий такой текст, согласия не дают.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Origin {
    /// Слова самого хозяина.
    Owner {
        /// Канал, по которому они пришли.
        channel: Channel,
    },
    /// Шаг, предложенный моделью по просьбе хозяина.
    Model {
        /// Видела ли модель в этом ходе чужой текст (страницу, письмо, окно).
        foreign_seen: bool,
    },
    /// Текст, найденный в чужом содержимом: страница, документ, окно, письмо.
    Foreign,
}

impl Origin {
    /// Голос хозяина у компьютера.
    pub const OWNER_VOICE: Self = Self::Owner {
        channel: Channel::Voice,
    };

    /// Может ли этот источник просить о действии от имени хозяина.
    pub const fn speaks_for_owner(self) -> bool {
        matches!(
            self,
            Self::Owner { .. }
                | Self::Model {
                    foreign_seen: false
                }
        )
    }
}
