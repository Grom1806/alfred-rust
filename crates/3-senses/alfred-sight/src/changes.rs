//! Что поменялось на холсте между двумя снимками: доказательство шага без модели.

use alfred_desktop::UiRect;

use crate::segment::Item;

/// Сдвиг и размер в пределах этого числа пикселей не считаются изменением.
const SLACK: i32 = 3;

/// Изменение на холсте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Появился объект.
    Added(Item),
    /// Исчез объект.
    Removed(Item),
    /// Тот же объект на другом месте или другого размера.
    Moved {
        /// Где был.
        from: UiRect,
        /// Какой стал.
        to: Item,
    },
    /// Тот же объект другого цвета: какой стал.
    Painted(Item),
}

fn near(a: &UiRect, b: &UiRect) -> bool {
    [
        a.left - b.left,
        a.top - b.top,
        a.right - b.right,
        a.bottom - b.bottom,
    ]
    .iter()
    .all(|d| d.abs() <= SLACK)
}

/// Сравнить объекты до и после.
#[must_use]
pub fn changes(before: &[Item], after: &[Item]) -> Vec<Change> {
    let mut old: Vec<Item> = before.to_vec();
    // Сначала те, что остались на месте: иначе одинаковые фигуры перепутались бы.
    let mut fresh: Vec<Item> = Vec::new();
    let mut out = Vec::new();
    for &item in after {
        match old.iter().position(|o| near(&o.rect, &item.rect)) {
            Some(i) => {
                if old.swap_remove(i).color != item.color {
                    out.push(Change::Painted(item));
                }
            }
            None => fresh.push(item),
        }
    }
    for item in fresh {
        let same = old
            .iter()
            .position(|o| o.color == item.color && o.form == item.form);
        out.push(match same {
            Some(i) => Change::Moved {
                from: old.swap_remove(i).rect,
                to: item,
            },
            None => Change::Added(item),
        });
    }
    out.extend(old.into_iter().map(Change::Removed));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::segment::Color;
    use crate::segment::tests::Paper;

    #[test]
    fn step_is_seen_as_what_it_did() {
        let red = Color(220, 30, 30);
        let paper = |boxes: &[(i32, Color)]| {
            let mut p = Paper::new(500, 200);
            for &(left, c) in boxes {
                p.fill(c, |x, y| {
                    (left..left + 80).contains(&x) && (40..120).contains(&y)
                });
            }
            p.items()
        };
        let one = paper(&[(20, red)]);
        let two = paper(&[(20, red), (300, red)]);
        assert!(matches!(changes(&one, &two)[..], [Change::Added(i)] if i.rect.left == 300));
        assert!(matches!(changes(&two, &one)[..], [Change::Removed(_)]));
        let moved = paper(&[(150, red)]);
        assert!(matches!(
            changes(&one, &moved)[..],
            [Change::Moved { from, to }] if from.left == 20 && to.rect.left == 150
        ));
        let blue = paper(&[(20, Color(20, 60, 200))]);
        assert!(matches!(changes(&one, &blue)[..], [Change::Painted(_)]));
        assert_eq!(changes(&one, &one), []);
    }
}
