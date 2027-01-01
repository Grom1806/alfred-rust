//! Изучение программы: раскрыть меню, прочитать вкладки и дописать карту.
//!
//! Это единственное место, где карта строится не по одному взгляду на окно, а действиями над ним,
//! поэтому правила жёсткие: только раскрыть, свернуть и выбрать вкладку (сам обход в
//! `alfred-desktop`), только когда хозяин не работает, на батарее и в играх никогда, не дольше
//! [`EXPLORE_BUDGET`] за сеанс, и с первым касанием клавиатуры или мыши всё возвращается как было.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use alfred_desktop::{ExploreLimits, Stop, UiExplore};
use alfred_domain::{AppId, WindowRef};

use crate::learn::merge_explored;
use crate::model::{MAX_DEPTH, MAX_NODES};
use crate::{MapError, MapStore};

/// Сколько на одно изучение за один сеанс.
pub const EXPLORE_BUDGET: Duration = Duration::from_secs(10);
/// Сколько секунд хозяин не трогает ввод, прежде чем изучение разрешено.
pub const MIN_IDLE_SECS: u64 = 20;

/// Раскрывать меню может одно изучение на весь процесс: два сразу мешали бы друг другу.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Право раскрывать меню: одно на процесс, возвращается само. Взявший его знает, что изучение
/// и правда начнётся, а не откажет потом молча.
#[derive(Debug)]
pub struct ExploreTurn(());

impl ExploreTurn {
    /// Занять; `None` — меню уже раскрывает другой.
    #[must_use]
    pub fn take() -> Option<Self> {
        (!BUSY.swap(true, Ordering::AcqRel)).then_some(Self(()))
    }

    /// Занять, подождав прежнего не дольше `limit`: фоновое изучение, которое остановили слова
    /// хозяина, ещё сворачивает раскрытое.
    #[must_use]
    pub fn wait(limit: Duration) -> Option<Self> {
        let until = Instant::now() + limit;
        loop {
            let turn = Self::take();
            if turn.is_some() || Instant::now() >= until {
                return turn;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for ExploreTurn {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// Что вышло из изучения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreReport {
    /// Узлов в карте теперь.
    pub nodes: usize,
    /// Сколько добавило раскрытие и вкладки в этот раз.
    pub revealed: usize,
    /// Разделов в окне, изученных до конца.
    pub sections: usize,
    /// Из них пропущено как не менявшиеся.
    pub skipped: usize,
    /// Чем оборвано; `None` — изучено всё.
    pub stop: Option<Stop>,
    /// Сколько заняло.
    pub elapsed: Duration,
}

/// Можно ли сейчас изучать: хозяин не трогал ввод достаточно давно, питание не от батареи
/// (неизвестное питание считается сетью: на настольном компьютере батареи нет), впереди не игра.
pub fn may_explore(idle_secs: Option<u64>, on_ac: Option<bool>, fullscreen: bool) -> bool {
    idle_secs.is_some_and(|s| s >= MIN_IDLE_SECS) && on_ac != Some(false) && !fullscreen
}

/// Вкладки браузера — страницы хозяина: выбор вкладки загрузил бы или перерисовал страницу.
/// Их не переключаем, меню читаем как обычно.
pub fn tabs_allowed(app: &AppId) -> bool {
    !alfred_domain::is_browser(app.as_str())
}

/// Изучить окно `window` программы `app` и сохранить карту. Разделы, не менявшиеся с прошлого
/// раза (та же версия программы и тот же отпечаток), заново не раскрываются.
/// `watch_input`: останавливаться, когда хозяин тронул ввод; `abort` — внешняя остановка.
#[allow(clippy::too_many_arguments)]
pub fn explore_app(
    store: &MapStore,
    app: &AppId,
    version_hint: &str,
    window: WindowRef,
    explorer: &impl UiExplore,
    watch_input: bool,
    now: u64,
    abort: &(dyn Fn() -> bool + Sync),
) -> Result<ExploreReport, MapError> {
    let turn = ExploreTurn::take().ok_or(MapError::Busy)?;
    explore_in_turn(
        &turn,
        store,
        app,
        version_hint,
        window,
        explorer,
        watch_input,
        now,
        abort,
    )
}

/// То же, что [`explore_app`], когда право уже занято вызывающим.
#[allow(clippy::too_many_arguments)]
pub fn explore_in_turn(
    _turn: &ExploreTurn,
    store: &MapStore,
    app: &AppId,
    version_hint: &str,
    window: WindowRef,
    explorer: &impl UiExplore,
    watch_input: bool,
    now: u64,
    abort: &(dyn Fn() -> bool + Sync),
) -> Result<ExploreReport, MapError> {
    let started = Instant::now();
    let old = store
        .load(app)
        .ok()
        .flatten()
        .filter(|m| *m.version_hint == *version_hint);
    let known = old.as_ref().map_or_else(Vec::new, |m| m.sections.clone());
    let limits = ExploreLimits {
        max_nodes: MAX_NODES,
        max_depth: MAX_DEPTH,
        budget: EXPLORE_BUDGET,
        tabs: tabs_allowed(app),
        watch_input,
    };
    let found = explorer.explore(window, limits, &known, abort)?;
    let map = merge_explored(old, &found, app, version_hint, now);
    store.save(&map)?;
    Ok(ExploreReport {
        nodes: map.nodes.len(),
        revealed: found.revealed,
        sections: map.sections.len(),
        skipped: found.skipped,
        stop: found.stop,
        elapsed: started.elapsed(),
    })
}
