//! Почему умение не далось: только код, без подписей и текста окна.

use serde::{Deserialize, Serialize};

/// Код причины неудачи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// Нужного элемента в окне нет.
    NoElement,
    /// Под именем несколько элементов.
    Ambiguous,
    /// Программа задала вопрос.
    Question,
    /// Окно зависло.
    Hang,
    /// Всё исполнилось, а на листе ничего не осталось.
    NoTrace,
    /// Лист не очистился.
    NotCleared,
    /// Вернулся хозяин или впереди другое окно.
    Interrupted,
    /// Личные данные: не учусь.
    Private,
    /// Команда, которой на уроке нельзя.
    Forbidden,
    /// Всё остальное.
    Other,
}

impl Cause {
    const fn words(self) -> &'static str {
        match self {
            Self::NoElement => "нет элемента",
            Self::Ambiguous => "неоднозначно",
            Self::Question => "открылся вопрос",
            Self::Hang => "зависание",
            Self::NoTrace => "нет следа",
            Self::NotCleared => "лист не очистился",
            Self::Interrupted => "прервано",
            Self::Private => "личное",
            Self::Forbidden => "запрещено на уроке",
            Self::Other => "другое",
        }
    }
}

/// Строка сводки: сколько раз какая причина, в порядке первого появления. `None`: неудач не было.
#[must_use]
pub fn summary(causes: &[Cause]) -> Option<String> {
    let mut counts: Vec<(Cause, usize)> = Vec::new();
    for c in causes {
        match counts.iter_mut().find(|(known, _)| known == c) {
            Some((_, n)) => *n += 1,
            None => counts.push((*c, 1)),
        }
    }
    let parts: Vec<String> = counts
        .iter()
        .map(|(c, n)| format!("{} {n}", c.words()))
        .collect();
    (!parts.is_empty()).then(|| format!("причины неудач: {}", parts.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_counts_each_cause() {
        let causes = [Cause::NoTrace, Cause::Question, Cause::NoTrace];
        assert_eq!(
            summary(&causes).as_deref(),
            Some("причины неудач: нет следа 2, открылся вопрос 1")
        );
        assert_eq!(summary(&[]), None);
    }
}
