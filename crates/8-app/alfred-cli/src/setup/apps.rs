//! Программы из индекса установленных: отдать столу (запуск и окна) и движку (слова и названия).
//! Только Windows.

use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use alfred_domain::AppId;
use alfred_intent::AppCatalog;
use alfred_turn::AppListing;
use alfred_windows::{AppIndex, AppTable, WindowsDesktop};

/// Сколько ждать первый индекс (обычно это кэш с диска, доли секунды) перед первым ходом.
const FIRST_WAIT: Duration = Duration::from_millis(400);

/// Дольше этого пересборку индекса не ждём.
const REBUILD_WAIT: Duration = Duration::from_secs(20);

/// Программы для движка: первые (если успели) и обновления на границах следующих ходов.
pub(crate) struct Apps {
    /// Индекс, пришедший за [`FIRST_WAIT`] (пусто, если не успел).
    pub(crate) first: Vec<AppListing>,
    /// Следующие индексы: свежая пересборка, а при медленном кэше и первый.
    pub(crate) updates: Receiver<Vec<AppListing>>,
}

/// Стол рук рисования: ему нужна та же таблица программ, чтобы найти окно «в Word».
pub(crate) fn draw_desktop() -> WindowsDesktop {
    static DESKTOP: LazyLock<WindowsDesktop> = LazyLock::new(WindowsDesktop::new);
    DESKTOP.clone()
}

/// Название программы для хозяина: встроенные по-русски, остальные как в меню «Пуск».
pub(crate) fn name_of(app: &AppId) -> Option<Box<str>> {
    static BUILTIN: LazyLock<AppCatalog> = LazyLock::new(AppCatalog::builtin);
    let own = BUILTIN.display(app).map(Box::from);
    own.or_else(|| draw_desktop().app_name(app))
}

/// Где лежит значок программы: путь только для лица, хозяину его не показывают.
pub(crate) fn icon_of(app: &AppId) -> Option<Box<str>> {
    draw_desktop().app_icon(app)
}

/// Дождаться программы в индексе: только что положенного ярлыка в кэше ещё нет, его принесёт
/// пересборка. Сборка уже запущена через [`start`].
pub(crate) fn wait_for(app: &AppId) -> bool {
    let until = Instant::now() + REBUILD_WAIT;
    while !draw_desktop().knows_app(app) {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(FIRST_WAIT);
    }
    true
}

/// Индекс отдан столу; для движка остаётся список слов и названий.
fn publish(desktop: &WindowsDesktop, index: &AppIndex) -> Vec<AppListing> {
    let table = AppTable::from_index(index);
    let listings = table.listings();
    desktop.set_apps(table);
    draw_desktop().set_apps(AppTable::from_index(index));
    listings
}

/// Запустить сборку индекса в фоне и подключить результат к столу.
///
/// Кэш на диске приходит почти мгновенно и применяется синхронно; пересборка идёт своим
/// потоком, подменяет таблицу стола сразу, а движку список передаётся каналом и
/// применяется на границе хода.
pub(crate) fn start(desktop: &WindowsDesktop) -> Apps {
    let from_disk = AppIndex::spawn();
    let first = match from_disk.recv_timeout(FIRST_WAIT) {
        Ok(index) => publish(desktop, &index),
        Err(_) => Vec::new(),
    };
    #[cfg(feature = "brain")]
    crate::mind::programs::remember(&first);
    let (tx, updates) = mpsc::channel();
    let desktop = desktop.clone();
    // Не удалось создать поток — остаются встроенные программы и то, что уже пришло.
    let _ = std::thread::Builder::new()
        .name("app-index-feed".into())
        .spawn(move || {
            for index in from_disk {
                if tx.send(publish(&desktop, &index)).is_err() {
                    break;
                }
            }
        });
    Apps { first, updates }
}
