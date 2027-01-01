//! Контрольные точки долгого дела.
//!
//! Дело мозга по кругам («шаг, посмотрел, следующий шаг») может быть длинным: больше
//! [`MAX_PLAN_ACTIONS`] действий или так сказал сам мозг. Если оно оборвалось (сбой, «стоп»,
//! перезапуск), прежние строки не повторяются: это могло бы нажать то же дважды. Вместо этого
//! после слова «продолжи» мозгу показывают свежий экран и список уже сделанного, и он решает сам,
//! что осталось. Сам Альфред ничего не продолжает.
//!
//! Точка пишется в файл, чтобы пережить падение: при обычном выходе файл стирается, после сбоя он
//! остаётся до срока (два часа). В ней слова хозяина и подписи с экрана, поэтому
//! файл лежит только в папке данных хозяина, а при возобновлении список шагов идёт мозгу как
//! часть экрана (чужой текст, не приказ).

use std::path::PathBuf;

use alfred_desktop::Desktop;
use alfred_domain::PAGE_MARK;
use alfred_exec::{Clock, IntentLog};

use crate::TurnEngine;
use crate::plan::{MAX_PLAN_ACTIONS, PAPER_BELOW, PlanReply, Rounds};
use crate::trial_log::TrialLog;

/// Заголовок файла: версия записи.
const MAGIC: &str = "alfred-checkpoint-1";
/// Длиннее запрос хозяина в точке не хранится, знаков. Конец длинной просьбы это как раз то, что
/// ещё не сделано: обрезать его нельзя, предел только от разросшегося текста.
const MAX_REQUEST: usize = 4000;
/// Столько знаков просьбы пишется в файл. После сбоя он лежит на диске до следующего запуска,
/// и продиктованному целиком тексту там не место; что просьба обрезана, мозг знает.
const MAX_ON_DISK: usize = 500;
/// Знак обрезанной просьбы в конце строки файла.
const CUT: char = '…';
/// Мозгу после сбоя: конец длинной просьбы не сохранился.
const CUT_NOTE: &str = "The end of the owner's request was lost in the crash. Do not guess it: \
    when the known part is done, ask with `say` what else is left.\n";
/// Слова возобновления не длиннее этого, слов.
const MAX_RESUME_WORDS: usize = 5;

/// Как долго точка годна, секунды: дольше экран и дело уже другие.
const TTL_SECS: u64 = 2 * 60 * 60;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Что осталось от оборванного дела.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checkpoint {
    /// Когда записана, секунды Unix.
    at: u64,
    /// Исходная просьба хозяина.
    request: String,
    /// Итоги шагов: «строка — результат», по одной на строку.
    steps: String,
}

/// Оборванное дело, которое хозяин попросил продолжить.
///
/// Просьба и список сделанного отдаются мозгу разными каналами: просьба слова хозяина, список
/// часть экрана (чужой текст, подписи с окон), в просьбу он не склеивается.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resume {
    /// Исходная просьба хозяина.
    pub request: String,
    /// Что уже сделано, готовый блок для канала экрана.
    pub screen_block: String,
    /// То же для мозга, которому подписи с экрана не показывают.
    pub blind_block: String,
    /// Только слова хозяина, без пояснений мозгу: по ним сверяется, что он просил, и их берёт
    /// память.
    pub words: String,
    /// Чужие слова прежних экранов: мозг их помнит, и его шаги сверяются и с ними.
    pub seen: String,
    /// Мозг видел и картинку: слов с неё в `seen` нет, и своими они после «да» не становятся.
    pub pictured: bool,
    /// Мозг видел переписку: перед нажатием по словам чужого письма хозяина спрашивают и дальше.
    pub letters: bool,
    /// Мозг прочитал чужой текст: и дальше он делает только то, о чём просил сам хозяин.
    pub foreign: bool,
}

/// Продолжение дела для мозга, которому подписи с экрана не показывают.
const BLIND_NOTE: &str =
    "Interrupted task, some steps are already done. If unsure what is left, ask with `say`.\n";

/// Строка экрана перед списком: предупреждение, что дело оборвано и повторять нельзя.
const SCREEN_NOTE: &str = "Interrupted task. These steps are ALREADY DONE, do not repeat them; \
    look at the screen and do only what is left:\n";

/// Слова «продолжи», «доделай то, что начал»: просьба вернуться к оборванному делу.
#[must_use]
pub fn is_resume_phrase(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('ё', "е"))
        .collect();
    let [first, ..] = words.as_slice() else {
        return false;
    };
    let name = |w: &str| w == "альфред" || w == "пожалуйста" || w == "давай";
    let lead = words.iter().find(|w| !name(w)).unwrap_or(first);
    words.len() <= MAX_RESUME_WORDS + 2
        && (lead.starts_with("продолж") || lead.starts_with("доделай") || lead == "дальше")
}

/// «Доделай», «дострой», «допиши таблицу»: просьба дописать недостающее в таблице. Уже, чем
/// [`is_resume_phrase`]: «продолжи» остаётся контрольной точке, а «допиши письмо» мозгу.
#[must_use]
pub fn is_finish_phrase(text: &str) -> bool {
    const AROUND: [&str; 9] = [
        "альфред",
        "пожалуйста",
        "давай",
        "таблицу",
        "ее",
        "это",
        "остальное",
        "теперь",
        "все",
    ];
    let mut verb = false;
    let only = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('ё', "е"))
        .all(|w| {
            let is_verb = ["доделай", "дострой", "допиши"]
                .iter()
                .any(|v| w.starts_with(v));
            verb |= is_verb;
            is_verb || AROUND.contains(&w.as_str())
        });
    only && verb
}

/// Долгое ли дело: больше потолка одного плана или отброшены лишние действия.
fn is_long(plan: &PlanReply) -> bool {
    plan.ignored > 0 || plan.lines.len() > MAX_PLAN_ACTIONS
}

/// Хранилище точки: в памяти и, если задан путь, в файле.
#[derive(Debug, Default)]
pub(crate) struct Store {
    path: Option<PathBuf>,
    current: Option<Checkpoint>,
    /// Дело, которое закрыла последняя просьба.
    closed: Option<Checkpoint>,
    /// Последней просьбой хозяин звал умение кода, а не начинал новое дело.
    misheard: bool,
    /// Шаги, сделанные до «продолжи», по строке: они входят в каждую новую запись, иначе второе
    /// «продолжи» забыло бы начало дела.
    carried: Vec<String>,
    /// Просьба хозяина, по которой идёт дело.
    request: String,
    /// Этот запуск сам писал файл: только такой запуск стирает его при выходе.
    wrote: bool,
    /// Запись пробы; у хозяина её нет.
    trial: Option<TrialLog>,
}

impl Store {
    /// Хранилище в папке файла `base`. Каждый запуск пишет и стирает только свой файл (номер
    /// процесса в имени), как копия для отмены в Excel: второй запуск не трогает точку первого.
    /// При старте берётся самая свежая живая точка любого запуска (после сбоя это точка упавшего),
    /// старше срока файлы убираются.
    pub(crate) fn at(base: &std::path::Path) -> Self {
        let dir = base.parent().map_or_else(PathBuf::new, PathBuf::from);
        let stem = base
            .file_stem()
            .map_or_else(|| "checkpoint".into(), |s| s.to_string_lossy().into_owned());
        let own = dir.join(format!("{stem}-{}.txt", std::process::id()));
        let prefix = format!("{stem}-");
        let mut best: Option<(Checkpoint, PathBuf)> = None;
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with(&prefix)
                && std::path::Path::new(&name)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("txt")))
            {
                continue;
            }
            // Файл убираем только по возрасту: недописанный чужой файл читается обрезанным, и
            // по одному этому его стирать нельзя.
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > TTL_SECS);
            if old {
                let _ = std::fs::remove_file(entry.path());
                continue;
            }
            let found = std::fs::read_to_string(entry.path())
                .ok()
                .and_then(|text| parse(&text))
                .filter(fresh);
            if let Some(p) = found
                && best.as_ref().is_none_or(|(b, _)| p.at > b.at)
            {
                best = Some((p, entry.path()));
            }
        }
        // Взятую точку делаем своей: файл переименован в свой, и после «продолжи» и конца дела
        // следующий запуск её уже не предложит.
        let (current, wrote) = match best {
            Some((p, from)) if from == own => (Some(p), true),
            Some((p, from)) => {
                let wrote = std::fs::rename(&from, &own).is_ok();
                (Some(p), wrote)
            }
            None => (None, false),
        };
        Self {
            path: Some(own),
            current,
            closed: None,
            misheard: false,
            carried: Vec::new(),
            request: String::new(),
            wrote,
            trial: TrialLog::of_run(&dir),
        }
    }

    /// Живая точка: не старше срока.
    fn live(&self) -> Option<&Checkpoint> {
        self.current.as_ref().filter(|p| fresh(p))
    }

    fn put(&mut self, point: Checkpoint) {
        if let Some(path) = &self.path {
            let _ = std::fs::write(path, render(&point));
        }
        self.current = Some(point);
        self.wrote = true;
    }

    /// Начать продолжение: прежние шаги переходят в запись каждого следующего круга.
    fn carry_over(&mut self) {
        self.carried = self.live().map_or_else(Vec::new, |p| step_lines(&p.steps));
    }

    pub(crate) fn clear(&mut self) {
        self.carried.clear();
        // Стираем только свой файл; взятая у другого запуска точка живёт в его файле.
        if self.current.take().is_some()
            && self.wrote
            && let Some(path) = &self.path
        {
            let _ = std::fs::remove_file(path);
            self.wrote = false;
        }
    }
}

/// Не старше срока (и часы не ушли назад).
fn fresh(p: &Checkpoint) -> bool {
    let now = now_secs();
    p.at <= now && now - p.at <= TTL_SECS
}

/// Точка стирается при обычном выходе; после сбоя файл остаётся для «продолжи» (до срока).
impl Drop for Store {
    fn drop(&mut self) {
        // Чужой файл (точку другого запуска) не стираем: второй разговорный запуск не должен
        // лишить первый его точки.
        if self.wrote {
            self.clear();
        }
    }
}

/// Сколько шагов хранит точка: старые выпадают, чтобы файл не рос.
const MAX_STEPS: usize = 60;

/// Строки шагов из блока «Steps so far:».
fn step_lines(block: &str) -> Vec<String> {
    block
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("Steps so far"))
        .map(str::to_owned)
        .collect()
}

/// Есть ли в блоке хоть один шаг.
pub(crate) fn has_steps(block: &str) -> bool {
    !step_lines(block).is_empty()
}

/// Блок шагов: уже сделанные до продолжения и шаги нового круга.
fn merged(carried: &[String], block: &str) -> String {
    let mut all: Vec<String> = carried.to_vec();
    all.extend(step_lines(block));
    let from = all.len().saturating_sub(MAX_STEPS);
    let mut s = String::from("Steps so far:\n");
    for l in &all[from..] {
        s.push_str(l);
        s.push('\n');
    }
    s
}

fn render(p: &Checkpoint) -> String {
    let mut request = p.request.replace('\n', " ");
    if let Some((end, _)) = request.char_indices().nth(MAX_ON_DISK) {
        request.truncate(end);
        request.push(CUT);
    }
    format!("{MAGIC}\n{}\n{request}\n{}", p.at, p.steps)
}

/// Просьба прочитана из файла обрезанной.
fn is_cut(request: &str) -> bool {
    request.ends_with(CUT) && request.chars().count() == MAX_ON_DISK + 1
}

fn parse(text: &str) -> Option<Checkpoint> {
    let mut lines = text.splitn(4, '\n');
    (lines.next()? == MAGIC).then_some(())?;
    let at = lines.next()?.parse().ok()?;
    let request = lines.next()?.to_owned();
    let steps = lines.next().unwrap_or("").to_owned();
    (!request.is_empty()).then_some(Checkpoint { at, request, steps })
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Хранилище под замком: шаги пишутся и посреди ответа мозга, когда движок только читается.
    fn with_store<T>(&self, f: impl FnOnce(&mut Store) -> T) -> Option<T> {
        self.checkpoint.lock().ok().map(|mut s| f(&mut s))
    }

    /// Новая просьба хозяина: прежнее дело закрыто, а эта просьба название следующего. «Да/нет» и
    /// «продолжи» дело не закрывают.
    pub(crate) fn checkpoint_new_request(&self, text: &str) {
        self.with_store(|s| {
            s.closed = s.live().cloned();
            s.clear();
            s.request = text.chars().take(MAX_REQUEST).collect();
        });
    }

    /// Мозг узнал в прошлой фразе умение кода: новой просьбой она не была, и дело, которое она
    /// закрыла, откроется вместе с фразой умения.
    pub(crate) fn checkpoint_misheard(&self) {
        self.with_store(|s| s.misheard = true);
    }

    /// Начинается фраза умения: вернуть дело, закрытое словами, которых код не понял.
    pub(crate) fn checkpoint_reopen(&self) {
        self.with_store(|s| {
            if std::mem::take(&mut s.misheard)
                && s.live().is_none()
                && let Some(point) = s.closed.take()
            {
                s.put(point);
            }
        });
    }

    /// Сделанное в деле до перерыва и в кругах `rounds`.
    pub(crate) fn checkpoint_steps(&self, rounds: &Rounds) -> String {
        let block = rounds.steps_block();
        self.with_store(|s| merged(&s.carried, &block))
            .unwrap_or(block)
    }

    /// Дело `request` идёт дальше: сделанное до перерыва войдёт в каждую следующую запись.
    pub(crate) fn checkpoint_carry(&self, request: &str, steps: &str) {
        self.with_store(|s| {
            s.request = request.chars().take(MAX_REQUEST).collect();
            s.carried = step_lines(steps);
        });
    }

    /// Дело сделано, и продолжать в нём нечего.
    pub(crate) fn checkpoint_done(&self) {
        self.with_store(Store::clear);
    }

    /// Записать точку по шагам `rounds`, если дело долгое или точка уже есть. Личное окно впереди
    /// (браузер, почта, банк, переписка) или его отсутствие: на диск ничего не пишем, старую точку
    /// стираем.
    fn checkpoint_save(&self, rounds: &Rounds, long: bool) {
        // Подписи ссылок сайта на диск тоже не идут.
        let private = rounds.read_text() || self.plain_front().is_none();
        let block = rounds.steps_block();
        self.with_store(|s| {
            if private {
                // Сделанное до перерыва на диске не лежит, и мозгу оно ещё нужно: чтобы не повторить.
                let carried = std::mem::take(&mut s.carried);
                s.clear();
                s.carried = carried;
                return;
            }
            let steps = merged(&s.carried, &block);
            let count = step_lines(&steps).len();
            if s.request.is_empty() || !(long || count >= MAX_PLAN_ACTIONS || s.live().is_some()) {
                return;
            }
            let request = s.request.clone();
            s.put(Checkpoint {
                at: now_secs(),
                request,
                steps,
            });
        });
    }

    /// Шаг сделан: записать точку сразу, не дожидаясь конца ответа мозга. Если программа упадёт
    /// посреди ответа, этот шаг не пропадёт. Зовётся из плана после каждого итога шага.
    pub(crate) fn checkpoint_progress(&self, rounds: &Rounds) {
        self.checkpoint_save(rounds, false);
    }

    /// Записать итог круга долгого дела. Вызывать после каждого ответа мозга: `finished` — дело
    /// закончено (точка стирается). Короткое незаконченное дело точки не заводит.
    pub fn checkpoint_round(
        &mut self,
        request: &str,
        rounds: &Rounds,
        plan: &PlanReply,
        finished: bool,
    ) {
        self.remember_steps(rounds, plan);
        self.deed_done(plan);
        self.note_trial(request, rounds, finished);
        if finished {
            self.note_brain_word(request, plan);
            self.correction_done(plan);
            self.leaf_done(request, plan);
            let steps = rounds.unread().map(|_| self.checkpoint_steps(rounds));
            self.with_store(|s| {
                let request = std::mem::take(&mut s.request);
                s.clear();
                // Остальные документы ждут слова «продолжай». На диск их имена не идут.
                s.current = steps
                    .filter(|_| !request.is_empty())
                    .map(|steps| Checkpoint {
                        at: now_secs(),
                        steps: steps.replace(PAPER_BELOW, "done"),
                        request: request.clone(),
                    });
                s.request = request;
            });
            return;
        }
        let name: String = request.chars().take(MAX_REQUEST).collect();
        self.with_store(|s| {
            if s.request.is_empty() {
                s.request = name;
            }
        });
        self.checkpoint_save(rounds, is_long(plan));
    }

    /// Запись пробы, если она идёт.
    pub(crate) fn in_trial(&self, note: impl FnOnce(&mut TrialLog)) {
        self.with_store(|s| s.trial.as_mut().map(note));
    }

    fn note_trial(&self, request: &str, rounds: &Rounds, finished: bool) {
        self.with_store(|s| {
            if let Some(trial) = &mut s.trial {
                trial.round(request, &step_lines(&rounds.steps_block()));
                if finished {
                    trial.end();
                }
            }
        });
    }

    /// Просьба оборванного дела, которое можно продолжить.
    pub(crate) fn unfinished(&self) -> Option<String> {
        self.with_store(|s| s.live().map(|p| p.request.clone()))
            .flatten()
    }

    /// Есть оборванное дело, которое можно продолжить словом «продолжи».
    #[must_use]
    pub fn has_checkpoint(&self) -> bool {
        self.with_store(|s| s.live().is_some()).unwrap_or(false)
    }

    /// Продолжает ли последняя фраза начатое дело: это поправка к сделанному, «продолжи» оборванное,
    /// «да» посреди дела или выученный способ сорвался на полпути. Такая фраза и посреди беседы
    /// остаётся делом.
    #[must_use]
    pub fn carries_on(&self, said: &str) -> bool {
        self.amend_waits()
            || self.agreed.is_some()
            || self.smart.broken.is_some()
            || is_resume_phrase(said) && self.has_checkpoint()
    }

    /// Последняя фраза была не делом, а беседой. Ни «продолжи», ни «нет, не так» её слов не вспомнят,
    /// значит, ни мозгу с руками, ни в файл они не попадут.
    pub fn deed_was_talk(&mut self) {
        self.with_store(|s| {
            s.clear();
            s.request.clear();
        });
        self.amend_reset();
        self.amend.last = None;
        self.amend.brain = None;
        self.answered = None;
        self.smart.begun = None;
        self.check_task.clear();
        self.exec.set_told(None, false);
        // Пока ждём «да», имя из прежней просьбы по-прежнему должно совпасть целиком.
        if !self.awaiting_consent() {
            self.exec.set_exact_in(None);
        }
    }

    /// Хозяин поправил сделанное, сказал «продолжи» или «да» посреди дела: прежнее дело для мозга.
    /// `None`, если слов возобновления нет или оборванного дела нет. Точка остаётся, пока дело не
    /// закончится или хозяин не начнёт другое.
    #[must_use]
    pub fn checkpoint_resume(&mut self, said: &str) -> Option<Resume> {
        if let Some(agreed) = self.agreed.take() {
            return Some(agreed);
        }
        if let Some(amended) = self.take_amended() {
            self.start_amended(&amended);
            return Some(amended);
        }
        self.interrupted(said).or_else(|| {
            let word = self.take_last_word(said)?;
            self.start_amended(&word);
            Some(word)
        })
    }

    /// Оборванное дело, если `said` просит к нему вернуться.
    fn interrupted(&self, said: &str) -> Option<Resume> {
        if !is_resume_phrase(said) {
            return None;
        }
        self.with_store(|s| {
            s.live()?;
            // Сделанное до этого «продолжи» войдёт в каждую следующую запись.
            s.carry_over();
            let p = s.live()?;
            let cut = if is_cut(&p.request) { CUT_NOTE } else { "" };
            let resume = Resume {
                request: p.request.clone(),
                // Среди подписей могли быть имена со страницы браузера.
                screen_block: format!("{cut}{SCREEN_NOTE}{PAGE_MARK}\n{}", p.steps),
                blind_block: format!("{cut}{BLIND_NOTE}"),
                words: p.request.clone(),
                seen: String::new(),
                pictured: false,
                letters: false,
                foreign: false,
            };
            s.request.clone_from(&resume.request);
            Some(resume)
        })
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn finishing_a_table_is_narrower_than_resuming() {
        for yes in ["доделай", "Альфред, допиши таблицу", "дострой её"]
        {
            assert!(super::is_finish_phrase(yes), "{yes}");
        }
        for no in ["продолжи", "дальше", "допиши письмо маме", "пожалуйста"]
        {
            assert!(!super::is_finish_phrase(no), "{no}");
        }
    }

    #[test]
    fn resume_words_are_short_and_about_continuing() {
        for t in [
            "продолжи",
            "Альфред, продолжай",
            "доделай, что начал",
            "давай дальше",
        ] {
            assert!(is_resume_phrase(t), "{t}");
        }
        for t in [
            "открой блокнот",
            "продолжи рассказывать мне про устройство вселенной и всё остальное",
            "",
        ] {
            assert!(!is_resume_phrase(t), "{t}");
        }
    }

    #[test]
    fn second_resume_keeps_the_start_of_the_task() {
        let mut store = Store::default();
        let first = merged(&[], "Steps so far:\npress Файл - ok\n");
        store.put(Checkpoint {
            at: now_secs(),
            request: "дело".into(),
            steps: first,
        });
        // Первое «продолжи»: новый круг записывает свои шаги поверх прежних.
        store.carry_over();
        let second = merged(&store.carried, "Steps so far:\npress Сохранить - ok\n");
        store.put(Checkpoint {
            at: now_secs(),
            request: "дело".into(),
            steps: second,
        });
        // Второе «продолжи» видит оба шага и добавляет третий.
        store.carry_over();
        let third = merged(&store.carried, "Steps so far:\npress Закрыть - ok\n");
        let lines = step_lines(&third);
        assert_eq!(
            lines,
            [
                "press Файл - ok",
                "press Сохранить - ok",
                "press Закрыть - ok"
            ]
        );
    }

    #[test]
    fn point_survives_a_restart_and_is_cleared_when_done() {
        let dir = std::env::temp_dir().join(format!("alfred-cp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("папка");
        let base = dir.join("cp.txt");
        let path = dir.join(format!("cp-{}.txt", std::process::id()));
        let mut store = Store::at(&base);
        assert!(store.current.is_none());
        store.put(Checkpoint {
            at: now_secs(),
            request: "сделай длинное дело".into(),
            steps: "Steps so far:\nopen x - ok\n".into(),
        });
        let mut again = Store::at(&base);
        assert_eq!(again.current, store.current);
        // Обычный выход стирает файл, поэтому проверяем только чтение, не drop.
        std::mem::forget(std::mem::take(&mut again));
        assert!(store.live().is_some());
        store.put(Checkpoint {
            at: now_secs() - TTL_SECS - 5,
            request: "старое".into(),
            steps: String::new(),
        });
        assert!(store.live().is_none(), "старая точка не живая");
        store.clear();
        assert!(!path.exists());
        assert!(Store::at(&base).current.is_none());
    }

    /// Продиктованный длинный текст не остаётся на диске целиком, и обрезка не молчит.
    #[test]
    fn a_long_request_is_cut_on_disk_and_says_so() {
        let point = Checkpoint {
            at: now_secs(),
            request: "слово ".repeat(300),
            steps: String::new(),
        };
        let back = parse(&render(&point)).expect("точка");
        assert!(is_cut(&back.request) && !is_cut(&point.request));
        // Повторная запись прочитанной точки ничего не меняет.
        assert_eq!(parse(&render(&back)), Some(back));
    }

    #[test]
    fn another_run_keeps_its_own_point() {
        let dir = std::env::temp_dir().join(format!("alfred-cp2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("папка");
        let base = dir.join("cp.txt");
        let other = dir.join("cp-1.txt");
        let first = Checkpoint {
            at: now_secs(),
            request: "дело первого".into(),
            steps: "Steps so far:\nx - ok\n".into(),
        };
        std::fs::write(&other, render(&first)).expect("файл другого запуска");
        // Недописанный файл другого запуска читается обрезанным, но не удаляется.
        let broken = dir.join("cp-2.txt");
        std::fs::write(&broken, MAGIC).expect("недописанный файл");
        // Второй запуск берёт точку первого себе (файл переименован в свой): после конца дела
        // она стирается и третий запуск её не предложит.
        let mut second = Store::at(&base);
        assert_eq!(second.current, Some(first));
        assert!(!other.exists());
        assert!(broken.exists());
        second.clear();
        assert!(Store::at(&base).current.is_none());
        std::fs::remove_dir_all(&dir).expect("убрать за собой");
    }
}
