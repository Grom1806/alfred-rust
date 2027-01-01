//! Поддельный стол `alfred --think`: окна, файлы и страницы, которые ведут себя как на ПК.
//!
//! Мозг судят по тому, что он сделал, поэтому сделанное здесь видно: вкладки закрываются, программы
//! встают рядом, файлы лежат в своей временной папке и правда переезжают. На настоящем экране ничего
//! не открывается, и настоящих файлов стол не видит. Чего он не умеет, он называет
//! ([`Desk::lacks`]): такая просьба в счёт не идёт.

mod deeds;
mod document;
mod folders;
mod formula;
mod panes;
mod scene;
mod sheet;
mod stage;
#[cfg(test)]
mod tests;
mod words;

use std::sync::Arc;

use alfred_exec::{FakeMemory, FakeSystem, FakeWeb, FileHands};
use alfred_turn::{
    FakeSettings, MemoryIntentLog, OwnPlayer, OwnWindows, SystemClock, TurnConfig, TurnEngine,
};

use self::deeds::Deeds;
#[cfg_attr(not(windows), allow(unused_imports))] // зовёт `--think`, он только для Windows
pub(super) use self::document::Document;
use self::folders::Folders;
#[cfg_attr(not(windows), allow(unused_imports))] // зовёт `--think`, он только для Windows
pub(super) use self::folders::store;
use self::panes::DeskPanes;
pub(super) use self::scene::{Scene, read};
#[cfg_attr(not(windows), allow(unused_imports))] // зовёт `--think`, он только для Windows
pub(super) use self::sheet::{Sheet, UNKNOWN};
pub(super) use self::stage::{Stage, listed};
pub(super) use self::words::words;
use crate::mind::brain::Engine;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;

/// Что написано на любом сайте, куда мозг пойдёт читать.
const PAGE: &str = "Главное на странице. Три свежих заголовка: «Новый мост открыли раньше срока», \
«Учёные измерили глубину озера: 1642 метра», «Расписание поездов изменится в январе».";

/// Прогноз поддельной службы погоды и слова, которыми о нём спрашивают прямо.
const WEATHER: &str = "Казань: от минус 6 до 1 градуса, снег, вероятность осадков 80 процентов.";
const OF_WEATHER: &str = "погода прогноз температура градус будет завтра выходные Казань";

/// Дела на страницах, у которых на столе нет видимого конца.
const UNSEEN: [(&str, &str); 7] = [
    ("click ", "нажать на странице"),
    ("follow ", "перейти по ссылке на странице"),
    ("site_search ", "искать на самом сайте"),
    ("form ", "заполнить форму на сайте"),
    ("table ", "править таблицу на сайте"),
    ("learn ", "изучить сайт"),
    ("tab ", "переключить вкладку, когда браузер не впереди"),
];

/// Стол одной просьбы. Порядок полей важен: папка с файлами уходит последней.
pub(super) struct Desk {
    /// Окна.
    pub(super) stage: Stage,
    web: Arc<FakeWeb>,
    panes: Arc<DeskPanes>,
    deeds: Option<Deeds>,
    files: Option<Folders>,
}

impl Desk {
    /// Разложить сцену.
    pub(super) fn lay(scene: &Scene) -> Self {
        let stage = Stage::new();
        let files = Folders::new(scene, &stage);
        if files.is_none() {
            stage.cannot("завести свою папку с файлами");
        }
        let deeds = Deeds::new();
        if deeds.is_none() {
            stage.cannot("завести свой список дел");
        }
        stage.lay(scene, files.as_ref());
        let shows = stage.clone();
        let web = FakeWeb::new()
            // Своя страница Альфреда не открыта, пока он сам куда-нибудь не пошёл: иначе чтение не того
            // браузера сошло бы за чтение страницы хозяина.
            .with_found(stage::OPENED)
            .with_any_address(PAGE)
            .with_weather(WEATHER, OF_WEATHER)
            .on_show(move |url, title| shows.open_page(url, title));
        Self {
            web: Arc::new(web),
            panes: Arc::new(DeskPanes::new(&stage, &scene.panes)),
            stage,
            deeds,
            files,
        }
    }

    /// Где у этого стола известная папка.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn known(&self, place: alfred_files::KnownFolder) -> Option<std::path::PathBuf> {
        Some(self.files.as_ref()?.path(place))
    }

    /// Движок хода за этим столом. Все руки поддельные: просьба из файла не откроет сайт и не
    /// выключит компьютер. Рисования и судьи здесь нет: за ними стоит настоящий мозг.
    pub(super) fn engine(&self) -> Engine {
        self.engine_as(TurnConfig::default(), MemoryIntentLog::new())
    }

    /// То же с этими настройками; сделанное пишется в `log`.
    pub(super) fn engine_as(&self, cfg: TurnConfig, log: MemoryIntentLog) -> Engine {
        let engine = TurnEngine::new(
            CliDesktop::Fake(self.stage.desk()),
            SystemClock::new(),
            CliLog::Memory(log),
            cfg,
        )
        .with_web(Arc::clone(&self.web) as Arc<dyn alfred_exec::WebHands>)
        .with_memory(Arc::new(FakeMemory::new()))
        .with_system(Arc::new(FakeSystem::new()))
        .with_settings(Arc::new(FakeSettings::new()))
        .with_hands(self.stage.room())
        .with_own_windows(Arc::clone(&self.panes) as Arc<dyn OwnWindows>)
        .with_own_player(Arc::clone(&self.panes) as Arc<dyn OwnPlayer>);
        let mut engine = match self.files.as_ref().and_then(Folders::hands) {
            Some(files) => engine.with_files(files as Arc<dyn FileHands>),
            None => engine,
        };
        if let Some(deeds) = &self.deeds {
            engine = engine.with_tasks(deeds.hands());
        }
        engine.extend_apps(listed());
        engine
    }

    /// Какими остались свои окна Альфреда.
    pub(super) fn windows(&self) -> Vec<String> {
        self.panes.left()
    }

    /// Что после просьбы стоит в списке дел.
    pub(super) fn deeds(&self) -> Vec<Box<str>> {
        self.deeds.as_ref().map_or_default(Deeds::listed)
    }

    /// Какие файлы и папки после просьбы появились, пропали и изменились.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn changes(&self) -> Vec<String> {
        self.files.as_ref().map_or_default(Folders::changes)
    }

    /// Чего этот ход просил, а стол не умеет. `lines`: исполненные строки плана.
    pub(super) fn lacks(&self, lines: &[Box<str>]) -> Vec<String> {
        let mut lacks = self.stage.lacks();
        let calls = self.web.calls();
        for (word, what) in UNSEEN {
            if calls.iter().any(|call| call.starts_with(word)) {
                lacks.push(what.to_owned());
            }
        }
        let is_read = lines.iter().any(|l| l.starts_with("read_file"));
        let closed = self.files.as_ref().map_or(&[][..], |f| &f.unreadable);
        if is_read && !closed.is_empty() {
            lacks.push(format!("отдать текст из {}", closed.join(", ")));
        }
        lacks
    }
}
