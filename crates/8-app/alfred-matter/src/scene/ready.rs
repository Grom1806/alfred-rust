//! Готовые фигуры. Это обычные описания, такие же пишет мозг; ничего особого в них нет.

use std::sync::Arc;

use super::{Library, SceneError, figure_from_json};

const FIGURES: [(&str, &str); 23] = [
    ("перо", include_str!("../../scenes/quill.json")),
    ("человечек", include_str!("../../scenes/sitman.json")),
    ("девочка", include_str!("../../scenes/girl.json")),
    ("кот", include_str!("../../scenes/cat.json")),
    ("ракета", include_str!("../../scenes/rocket.json")),
    ("кит", include_str!("../../scenes/whale.json")),
    ("колокольчик", include_str!("../../scenes/bell.json")),
    ("галочка", include_str!("../../scenes/check.json")),
    ("клубок", include_str!("../../scenes/yarn.json")),
    ("лупа", include_str!("../../scenes/lens.json")),
    ("счёты", include_str!("../../scenes/abacus.json")),
    ("дверь", include_str!("../../scenes/door.json")),
    ("папки", include_str!("../../scenes/files.json")),
    ("столбцы", include_str!("../../scenes/bars.json")),
    ("экран", include_str!("../../scenes/slide.json")),
    ("доска", include_str!("../../scenes/board.json")),
    ("часы", include_str!("../../scenes/glass.json")),
    ("весы", include_str!("../../scenes/scale.json")),
    ("нить", include_str!("../../scenes/torn.json")),
    ("узел", include_str!("../../scenes/knot.json")),
    ("компас", include_str!("../../scenes/compass.json")),
    ("мольберт", include_str!("../../scenes/easel.json")),
    ("волчок", include_str!("../../scenes/top.json")),
];

/// Все готовые фигуры по именам.
pub fn ready_figures() -> Result<Library, SceneError> {
    FIGURES
        .into_iter()
        .map(|(name, text)| Ok((name.to_owned(), Arc::new(figure_from_json(text)?))))
        .collect()
}
