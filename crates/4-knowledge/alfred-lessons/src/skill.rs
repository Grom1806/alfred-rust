//! Что программа умеет и чему в ней учиться.

/// Черта программы, видная по подписям её карты.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trait {
    /// Есть кисти или карандаш: по холсту ведут мышью.
    Brush,
    /// Выбирается цвет.
    Color,
    /// Вставляются фигуры.
    Shapes,
    /// Размер или положение задаются полями.
    Numbers,
    /// Оформляется текст.
    Text,
    /// Есть слои.
    Layers,
    /// Есть ячейки и формулы.
    Cells,
    /// Есть шкала времени.
    Timeline,
    /// Есть отмена.
    Undo,
}

/// Подписи (основы слов, нижний регистр), по которым видна черта.
const SIGNS: &[(Trait, &[&str])] = &[
    (
        Trait::Brush,
        &["кист", "карандаш", "brush", "pencil", "pinsel", "bleistift"],
    ),
    (
        Trait::Color,
        &["цвет", "заливк", "color", "colour", "fill", "farb", "füll"],
    ),
    (
        Trait::Shapes,
        &[
            "фигур",
            "автофигур",
            "прямоугольник",
            "shape",
            "rectangle",
            "formen",
            "rechteck",
        ],
    ),
    (
        Trait::Numbers,
        &[
            "ширина",
            "высота",
            "положение",
            "width",
            "height",
            "position",
            "breite",
            "höhe",
        ],
    ),
    (
        Trait::Text,
        &["шрифт", "полужирн", "font", "bold", "schriftart", "fett"],
    ),
    (Trait::Layers, &["слои", "слой", "layer", "ebene"]),
    (
        Trait::Cells,
        &["формул", "ячейк", "formula", "cell", "formel", "zelle"],
    ),
    (
        Trait::Timeline,
        &[
            "шкала времени",
            "дорожк",
            "таймлайн",
            "timeline",
            "track",
            "zeitachse",
            "tonspur",
        ],
    ),
    (Trait::Undo, &["отменить", "undo", "rückgängig"]),
];

/// Есть ли в подписи слово с таким началом: «player» это не слой («layer»).
fn starts_word(label: &str, sign: &str) -> bool {
    label
        .match_indices(sign)
        .any(|(at, _)| !label[..at].ends_with(char::is_alphanumeric))
}

/// Работают ли в программе на листе или холсте: фигуры, кисть, слои или ячейки. Одного шрифта
/// мало: он есть и в редакторе реестра.
#[must_use]
pub fn has_sheet(traits: &[Trait]) -> bool {
    traits.iter().any(|t| {
        matches!(
            t,
            Trait::Brush | Trait::Shapes | Trait::Layers | Trait::Cells
        )
    })
}

/// Черты программы по подписям её карты.
#[must_use]
pub fn traits<'a>(labels: impl IntoIterator<Item = &'a str>) -> Vec<Trait> {
    let mut found = Vec::new();
    for label in labels {
        let low = label.to_lowercase();
        for (t, signs) in SIGNS {
            if !found.contains(t) && signs.iter().any(|s| starts_word(&low, s)) {
                found.push(*t);
            }
        }
        if found.len() == SIGNS.len() {
            break;
        }
    }
    found
}

/// Умение: одно на все программы, где есть нужные черты.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skill {
    /// Короткое имя для книги.
    pub id: &'static str,
    /// Слова, которыми об этом просят, для поиска в банке знаний.
    pub words: &'static str,
    /// Черты, без которых учиться нечему.
    pub needs: &'static [Trait],
    /// Умения, которые должны выйти раньше.
    pub after: &'static [&'static str],
    /// Что сделать на чистом листе, для просьбы к мозгу. Пусто: короткому плану
    /// не по силам, на уроке не учится.
    pub task: &'static str,
    /// Что должно быть в программе после удачи, точно. Пусто: судим только по следу на листе.
    pub expect: &'static [Expect],
    /// Другие числа для подтверждающей пробы: что в способе и итоге на что заменить. Повтор того же
    /// примера не отличил бы умение от заученного. Пусто: повтор тот же.
    pub swap: &'static [(&'static str, &'static str)],
    /// Оценка, с которой умение считается освоенным, 0..100.
    pub goal: f32,
}

/// Точный итог умения, который программа может назвать сама.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// Переключатель с этим понятием включён для сделанного.
    On(&'static str),
    /// На листе появилось это значение: итог посчитала сама программа.
    Shown(&'static str),
    /// Поле с этим понятием показывает это число, единицы любые.
    Field(&'static str, &'static str),
}

impl Expect {
    /// Тот же итог с другими числами.
    pub(crate) fn swapped(self, swap: &[(&'static str, &'static str)]) -> Self {
        let other = |v| swap.iter().find(|(from, _)| *from == v).map_or(v, |s| s.1);
        match self {
            Self::On(_) => self,
            Self::Shown(v) => Self::Shown(other(v)),
            Self::Field(c, v) => Self::Field(c, other(v)),
        }
    }
}

/// Совпадает ли число поля с нужным: программа дописывает единицы и дробную часть.
#[must_use]
pub fn same_number(shown: &str, want: &str) -> bool {
    matches!((leading_number(shown), leading_number(want)), (Some(a), Some(b)) if (a - b).abs() < 0.5)
}

/// Число в начале значения: «84 пт» это 84.
pub(crate) fn leading_number(s: &str) -> Option<f64> {
    let digits: String = s
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    digits.parse().ok()
}

/// Цель умения из кнопок: все шаги исполнены и след на листе виден.
pub(crate) const DONE: f32 = 95.0;

/// Умения от простого к сложному.
pub const SKILLS: &[Skill] = &[
    Skill {
        id: "text",
        words: "текст слова надпись жирный шрифт text word bold schrift",
        needs: &[Trait::Text],
        after: &[],
        task: "put the words `Alfred 123` on the sheet and make them bold",
        expect: &[Expect::On("bold")],
        swap: &[],
        goal: DONE,
    },
    Skill {
        id: "shape",
        words: "фигура прямоугольник вставить shape rectangle form rechteck",
        needs: &[Trait::Shapes],
        after: &[],
        task: "insert one rectangle on the sheet",
        expect: &[],
        swap: &[],
        goal: DONE,
    },
    Skill {
        id: "place",
        words: "размер положение место ширина высота подвинуть size position width height größe",
        needs: &[Trait::Shapes, Trait::Numbers],
        after: &["shape"],
        // Числа годятся и для сантиметров: 200 см программа молча урежет.
        task: "insert one rectangle and with number fields set its width to 20, its height to 12, \
               its horizontal position to 4 and its vertical position to 6",
        expect: &[Expect::Field("width", "20"), Expect::Field("height", "12")],
        swap: &[("20", "15"), ("12", "9"), ("4", "3"), ("6", "5")],
        goal: DONE,
    },
    Skill {
        id: "fill",
        words: "заливка залить цвет красный покрасить fill colour color farbe",
        needs: &[Trait::Shapes, Trait::Color],
        after: &["shape"],
        task: "insert one rectangle and change its fill colour to red",
        expect: &[],
        swap: &[],
        goal: DONE,
    },
    Skill {
        id: "cell",
        words: "ячейка формула сумма посчитать число cell formula sum zelle formel",
        needs: &[Trait::Cells],
        after: &[],
        // Замена числа отличает формулу от набранного ответа: 5 можно и просто напечатать.
        task: "write 2, 3 and a formula that adds them into three cells, then replace the 2 with 8 \
               so that the formula recalculates",
        expect: &[Expect::Shown("11")],
        swap: &[("2", "7"), ("3", "9"), ("8", "4"), ("11", "13")],
        goal: DONE,
    },
    Skill {
        id: "layer",
        words: "слой layer ebene",
        needs: &[Trait::Layers],
        after: &[],
        task: "add one new layer",
        expect: &[],
        swap: &[],
        goal: DONE,
    },
    Skill {
        id: "layout",
        words: "макет блоки рядом колонки layout columns blocks",
        needs: &[Trait::Shapes, Trait::Numbers, Trait::Text],
        after: &["place", "text"],
        task: "insert two rectangles side by side, sized and placed with number fields, with a \
               short word in each",
        expect: &[],
        swap: &[],
        goal: DONE,
    },
    Skill {
        id: "stroke",
        words: "линия кисть карандаш рисовать мазок line brush pencil draw linie pinsel",
        needs: &[Trait::Brush],
        after: &[],
        task: "pick the brush or pencil tool and draw one visible line across the sheet",
        expect: &[],
        swap: &[],
        goal: DONE,
    },
    Skill {
        id: "painting",
        words: "картина рисунок нарисовать picture painting draw bild",
        needs: &[Trait::Brush, Trait::Color],
        after: &["stroke"],
        task: "",
        expect: &[],
        swap: &[],
        goal: 90.0,
    },
];

/// Есть ли в программе хоть одно знакомое умение, освоенное или нет.
#[must_use]
pub fn teaches(has: &[Trait]) -> bool {
    SKILLS
        .iter()
        .any(|s| !s.task.is_empty() && s.needs.iter().all(|t| has.contains(t)))
}

/// Чему учиться сейчас: программа это может, а опорные умения уже освоены.
#[must_use]
pub fn curriculum(has: &[Trait], mastered: impl Fn(&str) -> bool) -> Vec<Skill> {
    SKILLS
        .iter()
        .filter(|s| {
            s.needs.iter().all(|t| has.contains(t))
                && !mastered(s.id)
                && s.after.iter().all(|a| mastered(a))
        })
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_program_gets_lessons_from_its_own_labels() {
        let has = traits(["Фигуры", "Ширина фигуры", "Отменить", "Файл"]);
        assert_eq!(has, [Trait::Shapes, Trait::Numbers, Trait::Undo]);
        let ids = |done: &[&str]| -> Vec<&str> {
            curriculum(&has, |id| done.contains(&id))
                .iter()
                .map(|s| s.id)
                .collect()
        };
        assert_eq!(ids(&[]), ["shape"]);
        assert_eq!(ids(&["shape"]), ["place"]);
        assert_eq!(ids(&["shape", "place"]), <[&str; 0]>::default());
    }

    #[test]
    fn players_and_system_tools_have_no_sheet() {
        assert!(has_sheet(&traits(["Файл", "Новый слой"])));
        assert!(!has_sheet(&traits([
            "Media player",
            "Cancelled",
            "Шрифт..."
        ])));
    }

    #[test]
    fn every_dependency_exists_and_stands_earlier() {
        for (i, s) in SKILLS.iter().enumerate() {
            for a in s.after {
                assert!(SKILLS[..i].iter().any(|p| p.id == *a), "{} {a}", s.id);
            }
        }
    }

    #[test]
    fn a_field_number_is_compared_without_units() {
        assert!(same_number("200 px", "200") && same_number("199,9 pt", "200"));
        assert!(!same_number("20", "200") && !same_number("", "200"));
    }
}
