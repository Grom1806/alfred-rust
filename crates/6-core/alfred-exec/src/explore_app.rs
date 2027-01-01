//! «Изучи программу»: фоновое изучение окна по просьбе хозяина.
//!
//! Ход не ждёт: изучение занимает до десяти секунд и идёт в своём потоке с низким приоритетом.
//! Правила те же, что у фонового: только раскрыть и свернуть, с первым касанием ввода всё
//! возвращается как было.

use std::sync::Arc;
use std::time::Duration;

use alfred_app_maps::ExploreTurn;
use alfred_desktop::{Desktop, UiExplore};
use alfred_domain::AppId;

use crate::hands::resolve_window;
use crate::{Clock, Executor, IntentLog};

/// Сколько ждать, пока прошлое изучение свернёт раскрытое и отдаст право.
const HANDOVER: Duration = Duration::from_millis(1500);

/// Как началось изучение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExploreStart {
    /// Идёт в фоне.
    Started,
    /// Уже идёт другое изучение.
    Busy,
    /// У программы нет открытого окна.
    NotRunning,
    /// Окон несколько, и неясно, какое: пусть хозяин выведет нужное вперёд.
    Ambiguous,
    /// Окно открыто от имени администратора или своё: читать его нельзя.
    Closed,
    /// Не подключены карты или изучение.
    Unavailable,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Подключить изучение интерфейса (раскрытие меню, вкладки) для просьбы «изучи программу».
    #[must_use]
    pub fn with_explorer(mut self, explorer: Arc<dyn UiExplore>) -> Self {
        self.explorer = Some(explorer);
        self
    }

    /// Начать изучение программы `app` в фоне; ответ сразу.
    pub fn start_explore(&self, app: &AppId) -> ExploreStart {
        let (Some(explorer), Some(maps)) = (self.explorer.as_ref(), self.maps.as_ref()) else {
            return ExploreStart::Unavailable;
        };
        let window = match resolve_window(self, Some(app)) {
            Ok(w) => w,
            Err(alfred_domain::ActionOutcome::Ambiguous { .. }) => return ExploreStart::Ambiguous,
            Err(_) => return ExploreStart::NotRunning,
        };
        if !explorer.can_explore(window) {
            return ExploreStart::Closed;
        }
        // Право занимается до ответа: фоновое изучение и уроки держат то же самое, и сказать
        // «изучаю», когда поток потом молча откажется, нельзя.
        let Some(turn) = ExploreTurn::wait(HANDOVER) else {
            return ExploreStart::Busy;
        };
        let (explorer, store, app, version) = (
            Arc::clone(explorer),
            maps.store().clone(),
            app.clone(),
            self.desktop.version_hint(window),
        );
        let spawned = std::thread::Builder::new()
            .name("alfred-explore-now".into())
            .spawn(move || {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let _ = alfred_app_maps::explore_in_turn(
                    &turn,
                    &store,
                    &app,
                    &version,
                    window,
                    &explorer,
                    true,
                    now,
                    &|| false,
                );
            });
        if spawned.is_err() {
            return ExploreStart::Unavailable;
        }
        ExploreStart::Started
    }
}
