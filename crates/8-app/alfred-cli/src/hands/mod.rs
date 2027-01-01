//! Настоящие руки в мир: сайты, файлы, память и дела для движка хода.
//!
//! Движок говорит с ними малыми типажами из `alfred-exec`; здесь они собираются над настоящими
//! службами. Набор один на процесс: память открывается один раз и делится с подсказкой мозгу,
//! а исполнитель дел получает те же руки для шагов плана.

pub(crate) mod file_manager;
pub(crate) mod files;
pub(crate) mod memory;
pub(crate) mod packages;
pub(crate) mod sim;
mod system;
pub(crate) mod tasks;
pub(crate) mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use alfred_exec::{FakeWeb, FileHands, MemoryHands, TaskHands, WebHands};
use alfred_files::{BuildOptions, Guard, IndexService, KnownFolder, default_cache_path};
use alfred_turn::{Clock, IntentLog, TurnEngine};

use self::files::FsHands;
use self::memory::{MemHands, Recordings, SharedMemory};
use self::tasks::TaskAdapter;
use self::web::ChromeHands;
use crate::commands::tasks::TaskLink;

/// Страница, которую «читает» поддельный Chrome без `--real`.
const FAKE_PAGE: &str = "Поддельная страница для проверки чтения.";

/// Руки в мир одного сеанса.
#[derive(Clone)]
pub(crate) struct Kit {
    pub(crate) web: Arc<dyn WebHands>,
    pub(crate) files: Option<Arc<dyn FileHands>>,
    pub(crate) memory: Option<Arc<dyn MemoryHands>>,
    pub(crate) tasks: Arc<dyn TaskHands>,
    /// Страницы настроек, Корзина, блокировка, выключение. Без `--real` подделка.
    pub(crate) system: Arc<dyn alfred_exec::SystemHands>,
    /// Каталог программ; у симуляции его нет.
    pub(crate) packages: Option<Arc<dyn alfred_exec::PackageHands>>,
    /// Рисование в Paint и векторные программы: только настоящие руки на Windows с мозгом.
    pub(crate) draw: Option<Arc<dyn alfred_exec::DrawHands>>,
    /// Карман с кодами входа: только у настоящих рук на Windows.
    pub(crate) pocket: Option<Arc<std::sync::Mutex<alfred_pocket::Pocket>>>,
    /// Журнал падений Windows; у симуляции его нет.
    pub(crate) crashes: Option<Arc<dyn alfred_exec::CrashLog>>,
    /// Та же память, что у рук: для подсказки мозгу.
    #[cfg_attr(not(feature = "brain"), allow(dead_code))]
    pub(crate) shared_memory: Option<SharedMemory>,
    /// Связка с исполнителем дел; заполняется при его запуске.
    pub(crate) link: TaskLink,
    /// Глаза ожиданий («скажи, когда скачается»); у симуляции их нет.
    pub(crate) senses: Option<Arc<dyn crate::waits::Senses>>,
}

/// Известные папки хозяина, которые есть на этом компьютере.
fn known_folders() -> Vec<(KnownFolder, PathBuf)> {
    KnownFolder::ALL
        .into_iter()
        .filter_map(|f| f.resolve().filter(|p| p.is_dir()).map(|p| (f, p)))
        .collect()
}

/// Папка, открытая сейчас в Проводнике.
fn open_folder() -> Result<PathBuf, alfred_exec::HandsError> {
    #[cfg(windows)]
    let mut open = alfred_windows::explorer_folders();
    #[cfg(not(windows))]
    let mut open: Vec<PathBuf> = Vec::new();
    match open.as_mut_slice() {
        [] => Err(files::NO_FOLDER),
        [one] => Ok(std::mem::take(one)),
        many => Err(alfred_exec::HandsError::Ambiguous(many.len())),
    }
}

/// Папка Проводника, если он впереди.
fn front_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    return alfred_windows::explorer_front();
    #[cfg(not(windows))]
    None
}

/// Выделенное в Проводнике, если он впереди.
fn selected_files() -> Vec<PathBuf> {
    #[cfg(windows)]
    return alfred_windows::explorer_selected();
    #[cfg(not(windows))]
    Vec::new()
}

/// PDF разбирает отдельный процесс: битый файл не уронит Альфреда.
fn pdf_work(job: &alfred_pdf::Job, stop: &dyn Fn() -> bool) -> Option<alfred_pdf::Answer> {
    match std::env::current_exe() {
        Ok(exe) => alfred_pdf::worker::run(&exe, job, stop),
        Err(_) => Some(alfred_pdf::Answer::Failed {
            at: 0,
            why: alfred_pdf::PdfError::Failed,
        }),
    }
}

/// Файловая служба по известным папкам хозяина; индекс строится в фоне.
fn open_files() -> Option<Arc<dyn FileHands>> {
    let folders = known_folders();
    let mut roots: Vec<PathBuf> = folders.iter().map(|(_, p)| p.clone()).collect();
    roots.dedup();
    let guard = Guard::from_env(&roots);
    let index = match IndexService::spawn(roots, default_cache_path(), BuildOptions::default()) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("индекс файлов не запустился: {e}");
            return None;
        }
    };
    let manager = file_manager::detect();
    #[cfg(windows)]
    let shell = files::FrontShell::new(manager);
    #[cfg(not(windows))]
    let shell = alfred_files::SysShell::default().with_file_manager(manager);
    let hands = FsHands::new(guard, shell, index, folders)
        .with_open_folder(open_folder, front_folder)
        .with_pdf(selected_files, pdf_work);
    // Рядом с каталогом имён: папка данных Альфреда.
    let data = default_cache_path().and_then(|p| Some(p.parent()?.join("each")));
    Some(Arc::new(match data {
        Some(dir) => hands.with_each_log(dir),
        None => hands,
    }))
}

/// Руки рисования: настоящий стол, Windows и мозг; иначе их нет и просьба отвечает отказом.
fn open_draw(real: bool) -> Option<Arc<dyn alfred_exec::DrawHands>> {
    #[cfg(all(windows, feature = "brain"))]
    if real {
        return Some(crate::commands::draw::LiveDraw::shared(
            crate::setup::apps::draw_desktop(),
        ));
    }
    let _ = real;
    None
}

/// Карман с кодами входа. Полка Windows не ответила: «достань код» ответит, что его нет.
fn open_pocket(real: bool) -> Option<Arc<std::sync::Mutex<alfred_pocket::Pocket>>> {
    #[cfg(windows)]
    if real {
        let shelf = Box::new(alfred_windows::WindowsShelf::owner());
        return match alfred_pocket::Pocket::open(shelf) {
            Ok(pocket) => Some(Arc::new(std::sync::Mutex::new(pocket))),
            Err(e) => {
                eprintln!("карман не открылся: {e}");
                None
            }
        };
    }
    let _ = real;
    None
}

impl Kit {
    /// «Стоп»: снять выключение, о котором уже предупредили. Назначенное на потом одно слово
    /// «стоп» не трогает: им чаще просят замолчать. Что сказать хозяину, если
    /// было что снимать.
    pub(crate) fn call_off_power(&self) -> Option<&'static str> {
        let planned = self.tasks.cancel_waits(&alfred_domain::WaitPick::PowerNow);
        let last = self.system.call_off();
        match planned {
            _ if last => Some("Выключение отменил."),
            Err(alfred_exec::HandsError::Failed(_)) => {
                Some("Не смог отменить выключение, повторите.")
            }
            Ok(gone) if !gone.is_empty() => Some("Выключение отменил."),
            _ => None,
        }
    }

    /// Собрать руки. `real` включает настоящие Chrome, файлы и память. Без него сайты отвечают
    /// подделкой, как и рабочий стол, а файлы, их индекс, корзина и память живут в отдельной
    /// папке симуляции ([`sim::Profile`]). Память при `real` лежит в `data` (нет папки - без неё).
    pub(crate) fn open(real: bool, data: Option<&Path>) -> Self {
        let web: Arc<dyn WebHands> = if real {
            let hands = ChromeHands::live();
            let hands = match data {
                Some(d) => hands.with_app_dir(d.join("webapp")),
                None => hands,
            };
            // Необязательно: `ALFRED_PRELAUNCH_BROWSER=1` поднимает браузер в фоне при старте,
            // и первая просьба про сайт не ждёт его запуска.
            if std::env::var_os("ALFRED_PRELAUNCH_BROWSER").is_some_and(|v| v == "1") {
                hands.prelaunch();
            }
            Arc::new(hands)
        } else {
            Arc::new(FakeWeb::new().with_page(FAKE_PAGE))
        };
        let profile = (!real).then(|| sim::Profile::new(data));
        let memory_dir = match &profile {
            Some(p) => Some(p.memory()),
            None => data.map(|d| d.join("memory")),
        };
        let shared_memory = memory_dir.and_then(|d| memory::open_shared(&d));
        let link = crate::commands::tasks::new_link();
        let senses = real.then(crate::waits::system);
        Self {
            web,
            files: match &profile {
                Some(p) => p.open_files(),
                None => open_files(),
            },
            memory: shared_memory.as_ref().map(|m| {
                let voice = data.filter(|_| real).map(|d| d.join("voicebank"));
                let voice = voice.map_or(Recordings::Absent, Recordings::Elsewhere);
                Arc::new(MemHands::new(Arc::clone(m)).with_recordings(voice)) as _
            }),
            tasks: Arc::new(TaskAdapter::new(Arc::clone(&link)).with_senses(senses.clone())),
            system: if real {
                Arc::new(system::ShellSystem)
            } else {
                Arc::new(alfred_exec::FakeSystem::new())
            },
            packages: real.then(|| Arc::new(packages::PackHands::new(Arc::clone(&link))) as Arc<_>),
            draw: open_draw(real),
            pocket: open_pocket(real),
            crashes: real.then(|| Arc::new(alfred_health::EventLog) as _),
            shared_memory,
            link,
            senses,
        }
    }

    /// Банк голоса ведёт этот процесс: «забудь» убирает слова хозяина и из записей.
    #[cfg_attr(not(all(windows, feature = "voice")), allow(dead_code))]
    pub(crate) fn own_recordings(&mut self, bank: Arc<alfred_voice_records::Bank>) {
        self.memory = self.shared_memory.as_ref().map(|m| {
            let hands = MemHands::new(Arc::clone(m)).with_recordings(Recordings::Live(bank));
            Arc::new(hands) as _
        });
    }

    /// Подключить руки к движку хода.
    pub(crate) fn attach<D, C, L>(&self, engine: TurnEngine<D, C, L>) -> TurnEngine<D, C, L>
    where
        D: alfred_desktop::Desktop,
        C: Clock,
        L: IntentLog,
    {
        let mut e = engine
            .with_web(Arc::clone(&self.web))
            .with_tasks(Arc::clone(&self.tasks))
            .with_system(Arc::clone(&self.system));
        if let Some(f) = &self.files {
            e = e.with_files(Arc::clone(f));
        }
        if let Some(m) = &self.memory {
            e = e.with_memory(Arc::clone(m));
        }
        if let Some(p) = &self.packages {
            e = e.with_packages(Arc::clone(p));
        }
        if let Some(d) = &self.draw {
            e = e.with_draw(Arc::clone(d));
        }
        if let Some(p) = &self.pocket {
            e = e.with_pocket(Arc::clone(p));
        }
        if let Some(c) = &self.crashes {
            e = e.with_crashes(Arc::clone(c));
        }
        e
    }
}
