//! Темы: пять цветов на всю презентацию. Текст на каждом читается (проверяет тест).

use serde::Deserialize;

/// Готовая тема.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Theme {
    /// Тёмно-синяя.
    Midnight,
    /// Светлая.
    #[default]
    Paper,
    /// Тёмно-зелёная.
    Forest,
    /// Тёплая светлая.
    Sand,
}

/// Цвета темы.
pub(crate) struct Palette {
    pub(crate) back: &'static str,
    pub(crate) card: &'static str,
    pub(crate) text: &'static str,
    pub(crate) muted: &'static str,
    pub(crate) accent: &'static str,
    /// Текст поверх акцента.
    pub(crate) on_accent: &'static str,
}

impl Theme {
    pub(crate) const fn palette(self) -> &'static Palette {
        match self {
            Self::Midnight => &Palette {
                back: "#0B1026",
                card: "#1A2340",
                text: "#F8FAFC",
                muted: "#B6C2D9",
                accent: "#F59E0B",
                on_accent: "#0B1026",
            },
            Self::Paper => &Palette {
                back: "#FFFFFF",
                card: "#F1F5F9",
                text: "#0F172A",
                muted: "#475569",
                accent: "#1D4ED8",
                on_accent: "#FFFFFF",
            },
            Self::Forest => &Palette {
                back: "#0F2A22",
                card: "#1B3D32",
                text: "#F0FDF4",
                muted: "#BBD7C9",
                accent: "#6EE7B7",
                on_accent: "#0F2A22",
            },
            Self::Sand => &Palette {
                back: "#FBF7F0",
                card: "#F1E8D8",
                text: "#2A2118",
                muted: "#5F5142",
                accent: "#9A3412",
                on_accent: "#FFFFFF",
            },
        }
    }
}
