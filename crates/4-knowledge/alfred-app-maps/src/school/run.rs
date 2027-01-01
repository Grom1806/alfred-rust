//! Сама школа: состояние на диске, суточный предел, вопросы мозгу параллельно.

use super::*;

/// Что сделано: счётчик суток и версии, по которым пакет уже составляли.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct State {
    pub(super) day: u64,
    pub(super) used: u32,
    pub(super) done: BTreeMap<String, String>,
    /// Программы, у которых мозг ответил ещё не на все разделы.
    #[serde(default)]
    pub(super) open: BTreeMap<String, Open>,
}

/// Начатое знакомство: отвеченные разделы второй раз не спрашиваются.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct Open {
    version: String,
    /// Сутки последней попытки: за сутки она одна.
    day: u64,
    /// Попыток подряд без нового ответа.
    tries: u32,
    /// Раздел и ответ мозга на него, старые впереди. Карта той же версии растёт, и текст раздела
    /// с ней: ответ на прежний текст остаётся выученным, а раздел спрашивается снова.
    replies: Vec<(String, String)>,
}

impl Open {
    fn answered(&self, section: &str) -> bool {
        self.replies.iter().any(|(s, _)| s == section)
    }

    fn learned(&self) -> Vec<String> {
        self.replies.iter().map(|(_, r)| r.clone()).collect()
    }
}

/// Столько попыток подряд раздел может молчать, потом программа считается разобранной без него.
const MAX_TRIES: u32 = 3;

/// Почему школа не занималась программой или чем кончила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lesson {
    /// Пакет составлен и записан.
    Learned(SchoolReport),
    /// Мозг ничего годного не добавил: остались команды из карты.
    Empty(SchoolReport),
    /// Нет карты или в ней нечего показать.
    NoMap,
    /// Программа с личными данными.
    Private,
    /// Эту версию уже разбирали.
    AlreadyDone,
    /// Дневной предел мозга: записаны только команды из карты.
    DailyLimit(SchoolReport),
    /// Мозг не ответил или остановлен: записаны только команды из карты.
    NoBrain(SchoolReport),
    /// Диск не записал.
    Failed,
}

/// Школа над папкой карт и папкой выученных пакетов.
#[derive(Debug)]
pub struct School<'a> {
    /// Карты.
    pub maps: &'a MapStore,
    /// Выученные пакеты.
    pub learned: &'a Learned,
    /// Файл состояния (счётчик суток, версии).
    pub state: PathBuf,
}

fn ask_text(map: &AppMap, n: usize, list: &str) -> String {
    let extra = if n == 0 { ASK_ALIASES } else { "" };
    let (app, version) = (&map.app, &map.version_hint);
    format!("Программа: {app}\nВерсия: {version}\n{extra}Подписи:\n{list}")
}

/// Спросить разделы, не больше [`PARALLEL`] сразу; ответы под номерами разделов.
pub(super) fn ask_all(
    asks: &[String],
    brain: &(dyn Fn(&str, &str) -> Option<String> + Sync),
) -> BTreeMap<usize, String> {
    let next = AtomicUsize::new(0);
    let replies: Mutex<BTreeMap<usize, String>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..PARALLEL.min(asks.len()) {
            scope.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(ask) = asks.get(n) else { break };
                    if let Some(reply) = brain(SYSTEM, ask) {
                        replies
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .insert(n, reply);
                    }
                }
            });
        }
    });
    replies.into_inner().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn millis(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl State {
    /// Начатое знакомство с этой версией программы; нет такого: пустое.
    fn opened(&self, app: &AppId, version: &str) -> Open {
        let known = self.open.get(app.as_str());
        known
            .filter(|o| o.version == version)
            .cloned()
            .unwrap_or_else(|| Open {
                version: version.to_owned(),
                ..Open::default()
            })
    }
}

impl School<'_> {
    /// Живая проба решила судьбу некоторых клавиш раньше, чем пришли новые ответы: удалённое не
    /// возвращается, проверенное остаётся проверенным. `old` это ответы, вошедшие в пакет на диске.
    fn keep_settled(&self, map: &AppMap, old: &[String], pack: &str) -> Option<String> {
        let ids = |json: &str| -> Option<Value> { serde_json::from_str(json).ok() };
        let before = build_pack(map, old).0.and_then(|p| ids(&p));
        let was = |id: &Value| {
            let all = before.as_ref().and_then(|b| b["commands"].as_array());
            all.is_some_and(|all| all.iter().any(|c| c["id"] == *id))
        };
        let mut new = ids(pack)?;
        new["commands"].as_array_mut()?.retain_mut(|c| {
            if c["unverified"] != true || !was(&c["id"]) {
                return true;
            }
            let id = c["id"].as_str().unwrap_or_default();
            let kept = self.learned.command(map.app.as_str(), id);
            c["unverified"] = kept.as_ref().is_some_and(|k| k.unverified).into();
            kept.is_some()
        });
        Some(new.to_string())
    }

    pub(super) fn read_state(&self) -> State {
        fs::read(&self.state)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Команды из карты; `save` — записать пакет.
    fn map_pass(&self, map: &AppMap, save: bool) -> Result<SchoolReport, Lesson> {
        let began = Instant::now();
        let (pack, mut report) = build_pack(map, &[]);
        let Some(pack) = pack else {
            return Err(Lesson::NoMap);
        };
        if save && self.learned.save(&pack).is_err() {
            return Err(Lesson::Failed);
        }
        report.instant_ms = millis(began);
        Ok(report)
    }

    /// Только мгновенный проход, без мозга и без предела: для новой версии карты.
    pub fn instant(&self, app: &AppId) -> Lesson {
        if !teachable(app) {
            return Lesson::Private;
        }
        let Ok(Some(map)) = self.maps.load(app) else {
            return Lesson::NoMap;
        };
        let state = self.read_state();
        if state.done.get(app.as_str()).map(String::as_str) == Some(&*map.version_hint) {
            return Lesson::AlreadyDone;
        }
        // Пакет с частью ответов мозга голой картой не затираем.
        let begun = !state.opened(app, &map.version_hint).replies.is_empty();
        self.map_pass(&map, !begun)
            .map_or_else(|e| e, Lesson::Learned)
    }

    /// Составить пакет программы: сперва из карты, потом синонимы и цепочки от мозга.
    /// `brain(система, запрос)` — подписочный мозг, зовётся из нескольких потоков. `force`
    /// (ручной запуск) не смотрит на версию и дневной предел. `now` — секунды Unix.
    pub fn teach(
        &self,
        app: &AppId,
        now: u64,
        force: bool,
        brain: &(dyn Fn(&str, &str) -> Option<String> + Sync),
        stopped: &dyn Fn() -> bool,
    ) -> Lesson {
        if !teachable(app) {
            return Lesson::Private;
        }
        let Ok(Some(map)) = self.maps.load(app) else {
            return Lesson::NoMap;
        };
        let mut state = self.read_state();
        let day = now / 86_400;
        if state.day != day {
            (state.day, state.used) = (day, 0);
        }
        let version = map.version_hint.to_string();
        let done = state.done.get(app.as_str()) == Some(&version);
        if done && !force {
            return Lesson::AlreadyDone;
        }
        // Ручной запуск у разобранной программы спрашивает всё заново.
        let mut open = if done {
            Open::default()
        } else {
            state.opened(app, &version)
        };
        // Уже дополненный пакет той же версии голым не затираем.
        let report = match self.map_pass(&map, !done && open.replies.is_empty()) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if !force && (state.used >= DAILY_APPS || (open.tries > 0 && open.day == day)) {
            return Lesson::DailyLimit(report);
        }
        let sections = sections(&map);
        let old = open.learned();
        let before = (open.day, open.tries);
        (open.day, open.tries) = (day, open.tries + 1);
        open.version.clone_from(&version);
        // Счётчик растёт до запроса: сбой или перезапуск не открывают предел заново.
        if !self.update_state(|s| {
            if s.day != day {
                (s.day, s.used) = (day, 0);
            }
            s.used = s.used.saturating_add(1);
            if !done {
                s.open.insert(app.as_str().to_owned(), open.clone());
            }
        }) {
            return Lesson::Failed;
        }
        let left: Vec<(usize, &String)> = sections
            .iter()
            .enumerate()
            .filter(|(_, list)| !open.answered(list))
            .collect();
        let asks: Vec<String> = left
            .iter()
            .map(|&(n, list)| ask_text(&map, n, list))
            .collect();
        let began = Instant::now();
        let replies = ask_all(&asks, brain);
        let timed = |mut r: SchoolReport| {
            r.instant_ms = report.instant_ms;
            r.sections = asks.len();
            r.brain_ms = millis(began);
            r
        };
        let stopped = stopped();
        if stopped {
            // Прерванный хозяином урок и дневного предела не тратит: иначе другим его не достанется.
            self.update_state(|s| s.used = s.used.saturating_sub(u32::from(s.day == day)));
        }
        // Повторный разбор с дырами хуже прежнего: выученное остаётся.
        let holes = done && replies.len() < left.len();
        if holes || (replies.is_empty() && !left.is_empty()) {
            if !done {
                // Хозяин вернулся и прервал: это не молчание мозга, попытка не в счёт.
                (open.day, open.tries) = if stopped { before } else { (day, open.tries) };
                self.unheard(app, open);
            }
            return Lesson::NoBrain(timed(report));
        }
        open.tries = u32::from(!stopped);
        for (n, reply) in replies {
            open.replies.push((left[n].1.clone(), reply));
        }
        let all = open.learned();
        let (pack, merged) = build_pack(&map, &all);
        let pack = pack.and_then(|p| self.keep_settled(&map, &old, &p));
        let merged = timed(merged);
        // Пакет пишем раньше отметки «готово»: сбой диска не должен оставить отметку без пакета.
        match pack {
            Some(p) if self.learned.save(&p).is_ok() => {}
            _ => return Lesson::Failed,
        }
        let noted = if done || sections.iter().all(|s| open.answered(s)) {
            self.close(app, &version)
        } else {
            self.update_state(|s| {
                s.open.insert(app.as_str().to_owned(), open);
            })
        };
        if !noted {
            return Lesson::Failed;
        }
        if merged.verified + merged.unverified == 0 {
            Lesson::Empty(merged)
        } else {
            Lesson::Learned(merged)
        }
    }

    /// Мозг не ответил ничего нового.
    fn unheard(&self, app: &AppId, open: Open) {
        if !open.replies.is_empty() && open.tries >= MAX_TRIES {
            // Последний раздел молчит который день: хватит и того, что есть.
            self.close(app, &open.version);
        } else {
            self.update_state(|s| {
                s.open.insert(app.as_str().to_owned(), open);
            });
        }
    }

    /// Эта версия разобрана.
    fn close(&self, app: &AppId, version: &str) -> bool {
        self.update_state(|s| {
            s.open.remove(app.as_str());
            s.done.insert(app.as_str().to_owned(), version.to_owned());
        })
    }

    /// Прочитать состояние заново, поправить и записать целиком (временный файл и переименование).
    /// Замок не даёт двум потокам школы затереть правки друг друга.
    pub(super) fn update_state(&self, change: impl FnOnce(&mut State)) -> bool {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.read_state();
        change(&mut state);
        if let Some(dir) = self.state.parent() {
            let _ = fs::create_dir_all(dir);
        }
        serde_json::to_vec(&state)
            .is_ok_and(|b| alfred_app_commands::write_atomic(&self.state, &b).is_ok())
    }
}
