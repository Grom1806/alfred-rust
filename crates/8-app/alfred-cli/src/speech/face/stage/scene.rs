//! Сцена дела на экране: встают ли под неё слова и сколько они там стоят.

use std::time::Duration;

use super::Thing;

/// Сколько стоит сцена конченного дела, прежде чем станет видно, что мозг думает дальше, и сколько
/// ещё потом: короткий ответ встанет под ней.
pub(super) const SCENE: Duration = Duration::from_secs(2);
pub(super) const MUSES: Duration = Duration::from_secs(8);
/// Чтение вслух: на символ.
pub(in super::super) const PER_CHAR: Duration = Duration::from_millis(70);
/// Без голоса слова читают глазами: сперва их замечают, а читают чуть медленнее, чем слушают.
const NOTICED: Duration = Duration::from_millis(1800);
const READ_CHAR: Duration = Duration::from_millis(90);
/// Сколько слова стоят, когда уже прозвучали. Лист дочитывают, а сцену досмотрели, пока он говорил.
const ON_SHEET: Duration = Duration::from_secs(4);
const UNDER_SCENE: Duration = Duration::from_secs(2);
/// Длиннее этого «Материя» кладёт слова на отдельный лист, и сцены при них уже нет.
const BRIEF: u32 = 170;

/// Сколько читают глазами `chars` символов.
pub(in super::super) fn reading(chars: u32) -> Duration {
    NOTICED + READ_CHAR * chars
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Scene {
    /// Имя дела.
    what: &'static str,
    /// Стоит ли она в углу: тогда слова и знак раздумья встают под неё.
    is_aside: bool,
}

impl Scene {
    /// Дело началось. У незнакомого своей сцены нет.
    pub(super) fn new(what: &'static str) -> Self {
        let is_aside = what != "other";
        Self { what, is_aside }
    }

    /// Как её назвать, когда хозяин просит её не показывать.
    pub(super) const fn thing(self) -> Thing {
        Thing::Deed(self.what)
    }

    /// Дело везёт окно, и вместо сцены в углу точки обнимают его.
    pub(super) const fn rides(mut self) -> Self {
        self.is_aside = false;
        self
    }

    /// Под ней уже столько символов. Не поместились: вернётся она только со следующим делом.
    pub(super) const fn hears(mut self, chars: u32) -> Self {
        self.is_aside &= chars <= BRIEF;
        self
    }

    /// Стоит ли сейчас сцена, под которую встают слова.
    pub(super) fn is_under(scene: Option<Self>) -> bool {
        scene.is_some_and(|scene| scene.is_aside)
    }

    /// Сколько при ней стоят слова, когда уже прозвучали.
    pub(super) fn after_speech(scene: Option<Self>) -> Duration {
        if Self::is_under(scene) {
            UNDER_SCENE
        } else {
            ON_SHEET
        }
    }
}
