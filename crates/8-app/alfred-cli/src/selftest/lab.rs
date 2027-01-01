//! Лаборатория проверок: временная папка с файлами, память и дела в ней, движок хода на подделках.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use alfred_desktop::{FakeUiHands, UiElement, UiRole, UiScript};
use alfred_domain::{Channel, Origin, ProtectionLevel};
use alfred_exec::{FakeWeb, FileHands, MemoryHands};
use alfred_files::{BuildOptions, Guard, IndexService, KnownFolder};
use alfred_turn::{
    CancelToken, FakeSettings, SystemClock, TurnConfig, TurnEngine, TurnInput, TurnReply,
};

use crate::commands::tasks::{Deliver, Tasks, new_link};
use crate::hands::Kit;
use crate::hands::files::{FsHands, QuietShell};
use crate::hands::memory::{MemHands, SharedMemory, open_shared};
use crate::hands::tasks::TaskAdapter;
use crate::setup::desktop::CliDesktop;
use crate::setup::engine::{CliEngine, step_factory};
use crate::setup::log::CliLog;

/// Страница, которую читает поддельный Chrome.
pub(super) const PAGE: &str = "Пример страницы. Здесь есть ссылка Войти и немного текста.";

/// Файлы, которые лежат в «Документах» лаборатории. Имена разные, чтобы поиск был однозначным.
const SEED: [&str; 6] = [
    "отчёт.txt",
    "договор.txt",
    "заметка.txt",
    "черновик.txt",
    "мусор.txt",
    "рецепт.txt",
];

/// Всё, что нужно проверкам.
pub(super) struct Lab {
    pub(super) root: PathBuf,
    pub(super) docs: PathBuf,
    pub(super) downloads: PathBuf,
    pub(super) engine: CliEngine,
    pub(super) web: Arc<FakeWeb>,
    pub(super) files: Arc<FsHands<QuietShell>>,
    pub(super) settings: Arc<FakeSettings>,
    pub(super) ui: Arc<FakeUiHands>,
    pub(super) memory: SharedMemory,
    pub(super) kit: Kit,
    /// Исполнитель дел; снимается раньше папки.
    pub(super) tasks: Option<Tasks>,
    /// Всё, что исполнитель дел сказал хозяину.
    pub(super) notices: Receiver<String>,
}

fn button(id: i32, name: &str, role: UiRole) -> UiElement {
    UiElement::new(vec![7, id].into_boxed_slice(), name, role, true)
}

/// Новая временная папка: `<temp>/alfred-selftest/<процесс>-<наносекунды>`.
pub(super) fn fresh_root() -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir()
        .join("alfred-selftest")
        .join(format!("{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&root).map_err(|e| format!("нет временной папки: {:?}", e.kind()))?;
    Ok(root)
}

impl Lab {
    /// Собрать лабораторию. Любая неудача возвращает короткую причину; папка при этом убирается.
    pub(super) fn new() -> Result<Self, String> {
        let root = fresh_root()?;
        Self::build(root.clone()).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&root);
        })
    }

    fn build(root: PathBuf) -> Result<Self, String> {
        let io = |what: &'static str| move |e: std::io::Error| format!("{what}: {:?}", e.kind());
        let (docs, downloads, desktop) = (
            root.join("Documents"),
            root.join("Downloads"),
            root.join("Desktop"),
        );
        for d in [&docs, &downloads, &desktop, &root.join("data")] {
            std::fs::create_dir_all(d).map_err(io("папка лаборатории"))?;
        }
        for name in SEED {
            std::fs::write(docs.join(name), "проверка").map_err(io("файл лаборатории"))?;
        }
        let roots = vec![docs.clone(), downloads.clone(), desktop.clone()];
        let folders = vec![
            (KnownFolder::Documents, docs.clone()),
            (KnownFolder::Downloads, downloads.clone()),
            (KnownFolder::Desktop, desktop),
        ];
        let guard = Guard::from_env(&roots);
        let index = IndexService::spawn(roots, None, BuildOptions::default())
            .map_err(|e| format!("индекс: {e}"))?;
        let files = Arc::new(FsHands::new(
            guard,
            QuietShell::new(root.join("trash")),
            index,
            folders,
        ));
        files.settle();
        let memory = open_shared(&root.join("data").join("memory")).ok_or("память не открылась")?;
        let web = Arc::new(FakeWeb::new().with_page(PAGE));
        let link = new_link();
        let kit = Kit {
            packages: None,
            web: Arc::<FakeWeb>::clone(&web),
            files: Some(Arc::<FsHands<QuietShell>>::clone(&files) as Arc<dyn FileHands>),
            memory: Some(Arc::new(MemHands::new(Arc::clone(&memory))) as Arc<dyn MemoryHands>),
            senses: None,
            tasks: Arc::new(TaskAdapter::new(Arc::clone(&link))),
            system: Arc::new(alfred_exec::FakeSystem::new()),
            draw: None,
            pocket: None,
            crashes: None,
            shared_memory: Some(Arc::clone(&memory)),
            link,
        };
        let (tx, notices) = channel::<String>();
        let deliver: Deliver = Arc::new(move |t| {
            let _ = tx.send(t.to_owned());
        });
        let tasks = crate::commands::tasks::start(
            &root.join("data").join("tasks"),
            &deliver,
            &kit.link,
            step_factory(false, kit.clone()),
        )
        .ok_or("дела не запустились")?;
        let settings = Arc::new(FakeSettings::new());
        let ui = Arc::new(FakeUiHands::new());
        ui.add(button(1, "Сохранить", UiRole::Button), UiScript::Done)
            .add(button(2, "Файл", UiRole::MenuItem), UiScript::Done);
        let cfg = TurnConfig {
            // Проверяем работу, а не вопросы о согласии: защита отдельно проверена в крейте хода.
            protection: ProtectionLevel::Free,
            early_start: false,
            speculate: false,
            marks: false,
            ..TurnConfig::default()
        };
        let engine = TurnEngine::new(
            CliDesktop::fake(),
            SystemClock::new(),
            CliLog::Memory(alfred_turn::MemoryIntentLog::new()),
            cfg,
        )
        .with_settings(Arc::<FakeSettings>::clone(&settings))
        .with_hands(Arc::<FakeUiHands>::clone(&ui));
        let engine = kit.attach(engine);
        Ok(Self {
            root,
            docs,
            downloads,
            engine,
            web,
            files,
            settings,
            ui,
            memory,
            kit,
            tasks: Some(tasks),
            notices,
        })
    }

    /// Фраза хозяина с текстового канала.
    pub(super) fn say(&mut self, phrase: &str) -> TurnReply {
        self.engine.handle(
            TurnInput {
                text: phrase,
                origin: Origin::Owner {
                    channel: Channel::Text,
                },
            },
            &CancelToken::new(),
        )
    }

    /// Дождаться, пока индекс файлов подхватит правку.
    pub(super) fn settle(&self) {
        self.files.settle();
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        // Исполнитель дел пишет в папку данных: сначала он, потом папка.
        drop(self.tasks.take());
        let _ = std::fs::remove_dir_all(&self.root);
        if let Some(parent) = self.root.parent() {
            // Пустая общая папка уходит тоже; чужие прогоны её не теряют: remove_dir не трогает непустую.
            let _ = std::fs::remove_dir(parent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_is_created_seeded_and_removed() {
        let lab = Lab::new().unwrap();
        let root = lab.root.clone();
        assert!(root.join("Documents").join("отчёт.txt").is_file());
        drop(lab);
        assert!(!root.exists());
    }
}
