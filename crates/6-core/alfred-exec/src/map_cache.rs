//! Карты программ в исполнителе: ленивая загрузка по программе и поиск горячей клавиши.
//!
//! Карта строится в фоне (`alfred-app-maps`); здесь она только читается. Нажатие «в программе
//! с картой» сперва ищет в ней узел с горячей клавишей: сочетание клавиш — самый быстрый путь.
//! Берём лишь точное совпадение имени (после нормализации) и только если все такие узлы
//! называют одно и то же сочетание: «Сохранить» не должно превратиться в «Ctrl+Shift+S»
//! от «Сохранить как».

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_app_maps::{AppMap, FileCommands, MapFinder, MapStore, PackBook};
use alfred_desktop::{UiRole, Via, normalize};
use alfred_domain::AppId;

/// Как долго загруженная карта считается свежей: фон мог её обновить.
const TTL: Duration = Duration::from_secs(300);
/// Карты ещё нет: фон дочитает новую программу через секунды, поэтому спрашиваем снова скоро.
const MISSING_TTL: Duration = Duration::from_secs(5);

/// Сколько карт держим в памяти: у остальных следующая загрузка с диска (миллисекунды).
const MAX_LOADED: usize = 8;
/// Путь берём только из уверенного совпадения имени.
const PATH_MIN_SCORE: f32 = 0.85;

/// Один шаг пути по меню или вкладкам.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    /// Подпись как в программе.
    pub name: Box<str>,
    /// Вид элемента.
    pub role: UiRole,
    /// Как этот шаг становится виден: сразу, после раскрытия или после выбора вкладки предыдущего.
    pub via: Via,
    /// `AutomationId`, если есть: по нему элемент берётся напрямую.
    pub auto_id: Option<Box<str>>,
}

/// Путь к пункту: шаги от первого видимого предка до самого пункта.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapPath {
    pub steps: Vec<Step>,
    /// Горячая клавиша пункта: если есть, путь не нужен.
    pub shortcut: Option<Box<str>>,
}

/// Виды узлов, которые можно «нажать» словом «нажми» (как в `hands`, без списков и ссылок).
/// Какие пункты можно нажать по пути из карты.
const PRESSABLE_PATH: &[UiRole] = &[
    UiRole::Button,
    UiRole::MenuItem,
    UiRole::Tab,
    UiRole::CheckBox,
    UiRole::ListItem,
];

const PRESSABLE: &[UiRole] = &[
    UiRole::Button,
    UiRole::MenuItem,
    UiRole::Tab,
    UiRole::CheckBox,
];

struct Loaded {
    at: Duration,
    map: Option<AppMap>,
    /// В программе работают на листе или холсте.
    sheet: bool,
    /// Что известно из файла программы: клавиши команд, у которых в окне нет кнопки.
    file: Option<FileCommands>,
}

struct Inner {
    loaded: HashMap<AppId, Loaded>,
    finder: MapFinder,
}

/// Хранилище карт с памятью о загруженных.
pub(crate) struct MapCache {
    store: MapStore,
    /// Пакеты команд программ: встроенные и пакеты хозяина, прочитанные один раз при старте.
    packs: PackBook,
    inner: Mutex<Inner>,
}

impl MapCache {
    pub(crate) fn new(store: MapStore) -> Self {
        Self {
            packs: store.load_packs(),
            store,
            inner: Mutex::new(Inner {
                loaded: HashMap::new(),
                finder: MapFinder::new(),
            }),
        }
    }

    /// Хранилище карт.
    pub(crate) const fn store(&self) -> &MapStore {
        &self.store
    }

    /// Пакеты команд программ.
    pub(crate) const fn packs(&self) -> &PackBook {
        &self.packs
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Загрузить карту, если она устарела или ещё не читалась.
    fn refresh(&self, inner: &mut Inner, app: &AppId, now: Duration) {
        let stale = inner.loaded.get(app).is_none_or(|l| {
            let ttl = if l.map.is_some() { TTL } else { MISSING_TTL };
            now.saturating_sub(l.at) >= ttl
        });
        if stale {
            if inner.loaded.len() >= MAX_LOADED
                && let Some(old) = inner
                    .loaded
                    .iter()
                    .min_by_key(|(_, l)| l.at)
                    .map(|(k, _)| k.clone())
            {
                inner.loaded.remove(&old);
            }
            // Битую или отсутствующую карту не лечим: действие пойдёт обычным путём.
            let map = self.store.load(app).ok().flatten();
            let sheet = map.as_ref().is_some_and(|m| {
                alfred_lessons::has_sheet(&alfred_lessons::traits(alfred_app_maps::command_labels(
                    m,
                )))
            });
            inner.loaded.insert(
                app.clone(),
                Loaded {
                    at: now,
                    map,
                    sheet,
                    file: self.store.file_commands(app),
                },
            );
        }
    }

    /// Подпись команды `path` (`Вкладка > Кнопка`), как она стоит в карте, и версия программы.
    /// `None`: такой команды в карте нет или показывать её нельзя.
    pub(crate) fn command(
        &self,
        app: &AppId,
        path: &str,
        now: Duration,
    ) -> Option<(String, Box<str>)> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        let map = inner.loaded.get(app)?.map.as_ref()?;
        Some((
            alfred_app_maps::command_path(map, path)?,
            map.version_hint.clone(),
        ))
    }

    /// Работают ли в программе на листе или холсте. Личная программа и программа без карты: нет.
    pub(crate) fn has_sheet(&self, app: &AppId, now: Duration) -> bool {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        inner.loaded.get(app).is_some_and(|l| l.sheet)
    }

    /// Главное из карты программы для плана мозга ([`alfred_app_maps::essentials`]).
    pub(crate) fn essentials(&self, app: &AppId, now: Duration, max: usize) -> Option<String> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        alfred_app_maps::essentials(inner.loaded.get(app)?.map.as_ref()?, max)
    }

    /// Справка о программе, которой ещё не учились: где в ней известные понятия, поля и клавиши.
    pub(crate) fn brief(&self, app: &AppId, now: Duration, max: usize) -> Option<String> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        let map = inner.loaded.get(app)?.map.as_ref()?;
        let lex = alfred_lessons::Lexicon::default();
        // Команды из файла программы мозг получает отдельной строкой, см. `file_hint`.
        Some(alfred_lessons::brief::brief(map, &lex, &[], max)).filter(|b| !b.is_empty())
    }

    /// `AutomationId` элемента `name` подходящего вида в программе `app`: по нему элемент
    /// берётся напрямую, без обхода дерева. `None` — карты нет или ответ неоднозначен.
    pub(crate) fn direct_id(
        &self,
        app: &AppId,
        name: &str,
        roles: &[UiRole],
        now: Duration,
    ) -> Option<Box<str>> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        let map = inner.loaded.get(app)?.map.as_ref()?;
        inner.finder.direct_id(map, name, roles).map(Into::into)
    }

    /// Горячая клавиша кнопки `name` в программе `app`. `now` — часы исполнителя.
    /// `None` — карты нет, имя не найдено точно, неоднозначно или у узла нет клавиши.
    pub(crate) fn shortcut(&self, app: &AppId, name: &str, now: Duration) -> Option<Box<str>> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        let loaded = inner.loaded.get(app)?;
        let from_file = || loaded.file.as_ref()?.chord(name).map(Into::into);
        let Some(map) = loaded.map.as_ref() else {
            return from_file();
        };
        let want = normalize(name);
        let mut key: Option<&str> = None;
        let mut any = false;
        for n in inner.finder.find(map, name) {
            if !PRESSABLE.contains(&n.role) || normalize(&n.name) != want {
                continue;
            }
            any = true;
            let sc = n.shortcut.as_deref()?;
            match key {
                Some(k) if !k.eq_ignore_ascii_case(sc) => return None,
                _ => key = Some(sc),
            }
        }
        // Окно программы главнее её файла: он нужен, только если в окне такой команды не видели.
        if any {
            key.map(Into::into)
        } else {
            from_file()
        }
    }

    /// Команды из файла программы, похожие на просьбу: имена для мозга.
    pub(crate) fn file_hint(&self, app: &AppId, wish: &str, now: Duration, max: usize) -> String {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        inner
            .loaded
            .get(app)
            .and_then(|l| l.file.as_ref())
            .map_or_else(String::new, |f| f.hint(wish, max))
    }

    /// Есть ли в окнах программы пункт с такой клавишей (`AcceleratorKey`). Не зависит от
    /// языка подписей: так клавиша пакета подтверждается самой программой.
    pub(crate) fn has_chord(&self, app: &AppId, chord: &str, now: Duration) -> bool {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        let Some(map) = inner.loaded.get(app).and_then(|l| l.map.as_ref()) else {
            return false;
        };
        let plain = |s: &str| {
            s.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_lowercase()
        };
        let want = plain(chord);
        map.nodes
            .iter()
            .any(|n| n.shortcut.as_deref().is_some_and(|s| plain(s) == want))
    }

    /// Путь к пункту `name` в программе `app`: цепочка шагов («Файл», «Экспорт», «PDF») и горячая
    /// клавиша пункта. Только уверенный и единственный ответ: два одинаково хороших пункта с
    /// разными именами — это «неоднозначно», путь не отдаётся.
    pub(crate) fn path(&self, app: &AppId, name: &str, now: Duration) -> Option<MapPath> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        self.refresh(inner, app, now);
        let map = inner.loaded.get(app)?.map.as_ref()?;
        let hits: Vec<(f32, usize)> = inner
            .finder
            .find_at(map, name)
            .into_iter()
            .filter(|(_, i)| PRESSABLE_PATH.contains(&map.nodes[*i].role))
            .collect();
        let &(score, best) = hits.first()?;
        let same = |i: usize| normalize(&map.nodes[i].name) == normalize(&map.nodes[best].name);
        if score < PATH_MIN_SCORE
            || hits
                .iter()
                .skip(1)
                .any(|&(s, i)| (s - score).abs() < f32::EPSILON && !same(i))
        {
            return None;
        }
        let steps = map
            .trail(best)
            .into_iter()
            .map(|i| {
                let n = &map.nodes[i];
                Step {
                    name: n.name.clone(),
                    role: n.role,
                    via: n.via,
                    auto_id: n.auto_id.clone(),
                }
            })
            .collect();
        Some(MapPath {
            steps,
            shortcut: map.nodes[best].shortcut.clone(),
        })
    }
}
