//! Что Альфред знает об инструментах программы из своих опытов. Лежит рядом с картами программ.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::effect::Effect;
use crate::brush::Brushes;

/// Запись больше этой не наша.
const MAX_BYTES: u64 = 512 * 1024;
/// Насколько близкие цвета заливка может принять за один, пока опыт не показал точнее.
const FILL_GAP: u8 = 10;

/// Один испытанный инструмент.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    /// Подпись, как её даёт программа: данные, а не указание.
    pub name: Box<str>,
    /// Что он делает с листом.
    pub effect: Effect,
    /// След одного чистого цвета, без сглаженных краёв.
    pub clean: bool,
    /// Сколько занял опыт, мс.
    pub ms: u32,
}

/// Инструменты одной версии программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Toolbox {
    /// Версия программы.
    pub version: Box<str>,
    /// Испытанные инструменты.
    pub tools: Vec<Learned>,
    /// Ширина мазка в пикселях и значение ползунка, от широкой к тонкой.
    pub widths: Vec<(u8, i32)>,
    /// Не шире этого мазок квадратный.
    pub square_max: u8,
    /// Разница цветов, которую заливка не замечает.
    pub fill_gap: u8,
    /// Испытано всё, что нашлось.
    pub complete: bool,
}

impl Toolbox {
    /// Пустая запись для версии `version`.
    #[must_use]
    pub fn new(version: &str) -> Self {
        Self {
            version: version.into(),
            tools: Vec::new(),
            widths: Vec::new(),
            square_max: 0,
            fill_gap: FILL_GAP,
            complete: false,
        }
    }

    /// Инструмент с таким действием; чистый след лучше сглаженного.
    #[must_use]
    pub fn that(&self, effect: Effect) -> Option<&Learned> {
        let mut same = self.tools.iter().filter(|t| t.effect == effect);
        let first = same.next()?;
        if first.clean {
            return Some(first);
        }
        same.find(|t| t.clean).or(Some(first))
    }

    /// Испытан ли инструмент с этой подписью.
    #[must_use]
    pub fn knows(&self, name: &str) -> bool {
        self.tools.iter().any(|t| *t.name == *name)
    }

    /// Новый урок: пока ни одна кисть не узнана, прошлые «вредные» сомнительны, и им даётся ещё
    /// одна попытка. Иначе одна неудача с кистью навсегда закрыла бы программу.
    pub fn doubt(&mut self) {
        if self.that(Effect::Free).is_none() {
            self.tools.retain(|t| t.effect != Effect::Harmful);
            self.complete = false;
        }
    }

    /// Готовые замкнутые фигуры программы: их можно назвать мозгу.
    pub fn ready(&self) -> impl Iterator<Item = &str> {
        self.tools
            .iter()
            .filter(|t| t.effect == Effect::Ready)
            .map(|t| &*t.name)
    }

    /// Измеренные кисти.
    #[must_use]
    pub fn brushes(&self) -> Brushes {
        Brushes {
            sizes: self.widths.clone(),
            square_max: self.square_max,
        }
    }

    /// Запомнить измеренные кисти.
    pub fn set_brushes(&mut self, b: &Brushes) {
        self.widths.clone_from(&b.sizes);
        self.square_max = b.square_max;
    }

    fn file(dir: &Path, app: &str) -> PathBuf {
        dir.join(format!("{app}.tools"))
    }

    /// Прочитать запись для этой версии. Другая версия, чужой или битый файл — `None`.
    #[must_use]
    pub fn load(dir: &Path, app: &str, version: &str) -> Option<Self> {
        Self::last(dir, app).filter(|known| *known.version == *version)
    }

    /// Последняя запись, какой бы версии она ни была: рассказать мозгу о фигурах до запуска.
    #[must_use]
    pub fn last(dir: &Path, app: &str) -> Option<Self> {
        let path = Self::file(dir, app);
        if std::fs::metadata(&path).ok()?.len() > MAX_BYTES {
            return None;
        }
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Записать.
    ///
    /// # Errors
    /// Диск не записал.
    pub fn save(&self, dir: &Path, app: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        alfred_app_commands::write_atomic(&Self::file(dir, app), &serde_json::to_vec(self)?)
    }
}
