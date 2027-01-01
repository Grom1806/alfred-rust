//! Провайдер `ClaudeCli`: подписка Claude через тёплый процесс `claude`, но БЕЗ инструментов
//! Claude Code. Руки у Альфреда свои (строки плана), мозг только пишет текст.
//!
//! Подтверждено документацией (code.claude.com/docs/en/cli-reference):
//! `--tools ""` отключает все встроенные инструменты; `--disallowedTools "*"` убирает из контекста
//! все инструменты (`"mcp__*"` убирает MCP); `--strict-mcp-config` без `--mcp-config` не грузит
//! MCP-серверы; `--disable-slash-commands` отключает скиллы и команды; `--no-session-persistence`
//! не пишет сессию на диск; `--max-turns`; `--system-prompt` заменяет промпт целиком;
//! `--permission-mode dontAsk`.

use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use alfred_claude::{BrainError, BrainEvent, CliConfig, CliSession, TurnStats};
use alfred_domain::{PAGE_MARK, SITE_MARK};

use crate::brain::{
    ABOUT_MORE, ABOUT_NOTE, Brain, BrainRequest, ModelInfo, SCREEN_CLOSE, Trust, with_about,
};
use crate::error::ModelError;

/// Настройки адаптера.
#[derive(Debug, Clone)]
pub struct ClaudeCliConfig {
    /// Программа `claude`: имя у той, что стоит у хозяина, полный путь у своей копии Альфреда.
    pub program: PathBuf,
    /// Модель `--model` (например `haiku` для скорости).
    pub model: Option<String>,
    /// Уровень усилия `--effort`: у мозга-плана нет работы для рассуждений, поэтому `low`.
    /// Другой уровень для замера: `ALFRED_BRAIN_EFFORT`.
    /// `None` - флаг не передаётся (модель, которая такого уровня не знает).
    pub effort: Option<String>,
    /// `--safe-mode`: не грузить хуки, `CLAUDE.md`, скиллы и плагины хозяина.
    pub safe_mode: bool,
    /// Разрешить один встроенный инструмент, поиск в интернете: для ответа на вопрос хозяина.
    /// Остальные инструменты Claude Code выключены и тогда.
    pub web_search: bool,
    /// Разговор кончится через минуты (снимок, один вопрос): его кэш живёт 5 минут, а не час.
    /// Запись на час стоит 2 цены входа, на 5 минут 1,25, а перечитать такой разговор через час
    /// некому. Мозгу-плану час нужен: просьбы хозяина идут с перерывами.
    pub brief: bool,
    /// Последние строки системного промпта: [`direct`] или пусто.
    pub closing: &'static str,
}

const DIRECT: &str = "\nAnswer directly without deliberating. Once you have answered something, treat \
that answer as done. On later turns, focus your thinking on what the user is asking now, and don't \
go back over an earlier answer unless the user asks about it or points out a problem with it.";

/// Слова из руководства «Prompting Claude Sonnet 5.6», раздел «Reduce thinking»: эта модель думает
/// всегда, выключить это нельзя, а прежние слова писались для другой.
const MINIMAL: &str = "\nUse absolutely minimal thinking, however long or hard the request is. Go on \
instinct and reply immediately. Even one line of thinking is a noticeable delay. The one exception is \
arithmetic that takes several steps: always work that out in your thinking, using only numbers. Your \
reply should still be complete. If you're missing information, look it up before you reply.";

/// Меньше молчаливых раздумий до первого слова: усилие `low` уже стоит, а мозг всё равно думает и
/// заново перебирает прошлую просьбу. Слова из руководства Anthropic «Prompting Claude Opus 5.5».
/// Стоит только там, где это мерили на ПК (24.12): мозг-план и проверяющий. Верных столько же,
/// самое долгое первое слово 1,7 с вместо 4,4 с. Для замера: `ALFRED_BRAIN_DIRECT=0` убирает,
/// `minimal` ставит слова для Sonnet 5.6.
#[must_use]
pub fn direct() -> &'static str {
    match std::env::var("ALFRED_BRAIN_DIRECT").as_deref() {
        Ok("0") => "",
        Ok("minimal") => MINIMAL,
        _ => DIRECT,
    }
}

impl Default for ClaudeCliConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::from("claude"),
            model: None,
            effort: Some(std::env::var("ALFRED_BRAIN_EFFORT").unwrap_or_else(|_| "low".into())),
            safe_mode: std::env::var_os("ALFRED_BRAIN_SAFE").is_none_or(|v| v != "0"),
            web_search: false,
            brief: false,
            closing: "",
        }
    }
}

/// Срок кэша разговора у CLI. Без неё на подписке это час.
const CACHE_TTL_ENV: &str = "CLAUDE_CODE_PROMPT_CACHE_TTL";

/// Сколько ждать конец отпущенного хода перед новым, мс. Дольше - процесс считается зависшим.
const SETTLE_MS: u64 = 3000;
/// Шаг ожидания при этом.
const SETTLE_STEP: Duration = Duration::from_millis(50);

/// С такого разговора процесс меняется на свежий. Каждый ход несёт экран (до пары тысяч токенов),
/// и без смены разговор рос бы весь день: ходы медленнее, лимит подписки тратится на старые экраны,
/// а у предела CLI сжимает историю посреди фразы хозяина.
const RENEW_TOKENS: u64 = 40_000;
/// Посреди дела процесс меняется только здесь, у самого предела: новый не видел ни экранов, ни
/// итогов прошлых кругов и начал бы дело заново.
const DEED_TOKENS: u64 = 120_000;
/// Сколько последних ходов новый процесс получает для связи («а теперь закрой его»).
const KEEP_TURNS: usize = 10;
/// Столько последних помнятся подробно, от прежних остаётся начало просьбы и плана.
const KEEP_FULL: usize = 4;
/// Знаков просьбы и плана от прежних.
const KEEP_START: usize = 120;
/// Сколько знаков фразы и плана помнить от каждого.
const KEEP_CHARS: usize = 400;
/// Пояснение перед ними.
const CARRY_NOTE: &str = "[Недавний разговор, только для связи: эти фразы уже обработаны, \
не выполняй их снова.]";

/// Последние ходы без экранов: фраза и план.
#[derive(Default)]
struct Recent {
    turns: VecDeque<(String, String)>,
    /// Нынешний процесс уже закончил хоть один ход. Сами `turns` смену процесса переживают.
    here: bool,
    /// Идущий ход: фраза и накопленный план.
    now: Option<(String, String)>,
    /// Мозг видит страницу сайта: его ответ может её пересказывать и не запоминается.
    mute: bool,
    /// Имена со страницы браузера, которые мозг видел в этом деле, строчными буквами: из плана
    /// запоминаются только ответы хозяину, где таких имён нет.
    names: Option<HashSet<String>>,
}

/// Имена из куска экрана со страницей: то, что стоит в кавычках, а в строке без кавычек между ` | `
/// (и после двоеточия: «на странице: Имя | Имя»). Из «2. Имя (сайт)» и «Имя - Сайт» берётся и само
/// имя. Короткое слово не в счёт: такое есть в любом ответе.
fn page_names(page: &str) -> impl Iterator<Item = String> {
    page.lines()
        .flat_map(|line| match line.split_once('«') {
            // До кавычки стоит вид элемента, а не имя: «#3 ссылка «Имя»».
            Some((_, names)) => [names, ""],
            None => [line, line.split_once(": ").map_or("", |(_, names)| names)],
        })
        .flat_map(|names| names.split(['«', '»']).flat_map(|name| name.split(" | ")))
        .flat_map(|name| {
            let bare = match name.split_once(". ") {
                Some((n, found)) if n.parse::<u8>().is_ok() => {
                    found.rsplit_once(" (").map_or(found, |(found, _)| found)
                }
                _ => name,
            };
            std::iter::once(name).chain(bare.split(" - ").flat_map(|part| part.split(" — ")))
        })
        .map(|name| name.trim().trim_end_matches('…'))
        .filter(|name| {
            let len = name.chars().count();
            (3..=80).contains(&len) && (len >= 8 || name.contains(' '))
        })
        .map(str::to_lowercase)
}

/// Ответы хозяину (`say`) из плана, в которых нет имён со страницы.
fn answers(plan: &str, names: &HashSet<String>) -> String {
    let kept: Vec<&str> = (plan.lines().map(str::trim))
        .filter(|line| {
            let line = line.to_lowercase();
            line.starts_with("say ") && !names.iter().any(|name| line.contains(name.as_str()))
        })
        .collect();
    kept.join("\n").chars().take(KEEP_CHARS).collect()
}

impl Recent {
    fn begin(&mut self, user: &str, same_deed: bool) {
        // Виденное в деле мозг помнит до его конца, даже когда браузер уже закрыт.
        if !same_deed {
            (self.mute, self.names) = (false, None);
        }
        self.mute |= user.contains(SITE_MARK);
        if let Some((_, page)) = user.split_once(PAGE_MARK) {
            let page = page.split(SCREEN_CLOSE).next().unwrap_or(page);
            self.names.get_or_insert_default().extend(page_names(page));
        }
        // Экран в новый процесс не переносится: он устарел и велик.
        let said = user.rsplit(SCREEN_CLOSE).next().unwrap_or(user).trim();
        let skip = said.chars().count().saturating_sub(KEEP_CHARS);
        self.now = Some((said.chars().skip(skip).collect(), String::new()));
    }

    fn text(&mut self, delta: &str) {
        if self.mute {
            return;
        }
        if let Some((_, plan)) = self.now.as_mut() {
            // Имя со страницы ищут в целой строке: такой план режется только после отбора.
            let room = if self.names.is_some() {
                usize::MAX
            } else {
                KEEP_CHARS.saturating_sub(plan.chars().count())
            };
            plan.extend(delta.chars().take(room));
        }
    }

    /// Дальше ход не читают: его последняя строка могла оборваться посреди имени со страницы.
    fn cut(&mut self) {
        if self.names.is_some()
            && let Some((_, plan)) = self.now.as_mut()
        {
            plan.truncate(plan.rfind('\n').unwrap_or(0));
        }
    }

    fn end(&mut self, ok: bool) {
        let Some((said, mut plan)) = self.now.take().filter(|_| ok) else {
            return;
        };
        self.here = true;
        if let Some(names) = &self.names {
            plan = answers(&plan, names);
        }
        // Круги одного дела несут одну и ту же фразу: они сливаются в один ход, иначе пять кругов
        // вытеснили бы из памяти всё, что хозяин говорил до них («сделай то же для второго слайда»).
        if let Some(last) = self.turns.back_mut().filter(|(was, _)| *was == said) {
            if !plan.is_empty() {
                last.1.push('\n');
                last.1.push_str(&plan);
            }
            let skip = last.1.chars().count().saturating_sub(2 * KEEP_CHARS);
            last.1 = last.1.chars().skip(skip).collect();
            return;
        }
        if self.turns.len() >= KEEP_TURNS {
            self.turns.pop_front();
        }
        self.turns.push_back((said, plan));
        let older = self.turns.len().saturating_sub(KEEP_FULL);
        if let Some((said, plan)) = self.turns.iter_mut().take(older).next_back() {
            // Ответы словами давно прозвучали и могли пересказывать чужое: остаётся сделанное.
            let deeds: Vec<&str> = plan.lines().filter(|l| !l.starts_with("say ")).collect();
            *plan = deeds.join("\n");
            for text in [said, plan] {
                if let Some((end, _)) = text.char_indices().nth(KEEP_START) {
                    text.truncate(end);
                    text.push('…');
                }
            }
        }
    }

    /// Первая реплика нового процесса: недавние ходы, если они были, затем обычный запрос.
    fn carry(&self, user: &str) -> String {
        if self.turns.is_empty() {
            return user.to_owned();
        }
        let mut out = String::from(CARRY_NOTE);
        for (said, plan) in &self.turns {
            out.push_str("\nХозяин: ");
            out.push_str(said);
            out.push_str("\nПлан: ");
            out.push_str(&plan.trim().replace('\n', "; "));
        }
        out.push_str("\n\n");
        out.push_str(user);
        out
    }
}

/// Адаптер `CliSession` под [`Brain`].
// Четыре независимых признака состояния хода; общий перечень их не упростит.
#[allow(clippy::struct_excessive_bools)]
pub struct ClaudeCli {
    cfg: ClaudeCliConfig,
    /// Тёплая сессия и системный промпт, с которым она запущена.
    session: Option<(String, CliSession)>,
    /// Свежий процесс на смену: поднимается, пока старый ведёт свой последний ход или дело, после
    /// которого его закроют.
    spare: Option<(String, CliSession)>,
    /// Сколько токенов в разговоре процесса.
    context: u64,
    /// Версия CLI: журнал называет её вместе с моделью, иначе после обновления замеры не сравнить.
    version: String,
    recent: Recent,
    /// Ход отправлен, а его `Done` ещё не прочитан.
    in_flight: bool,
    /// Ход отпущен (`release`): план больше не читают, его `Done` заберёт следующий ход.
    detached: bool,
    /// Мозг дописал текст этого хода, `Done` придёт сам.
    written: bool,
    /// Сколько последний `start` ждал конец отпущенного хода (для замеров), если ждал.
    last_settle: Option<Duration>,
    /// В разговоре этого процесса есть чужое: картинка окна, страница сайта или имена из браузера.
    /// Из контекста его не убрать, поэтому процесс кончается вместе с делом, а следующую просьбу
    /// берёт новый.
    pictured: bool,
    /// Листок «о хозяине», который этот процесс уже слышал.
    about: String,
}

/// Запущен ли процесс с таким системным промптом.
fn fits(slot: Option<&(String, CliSession)>, system: &str) -> bool {
    slot.is_some_and(|(sys, _)| sys == system)
}

impl ClaudeCli {
    /// Создаёт адаптер; процесс запускается при первом `start`.
    #[must_use]
    pub fn new(cfg: ClaudeCliConfig) -> Self {
        Self {
            cfg,
            session: None,
            spare: None,
            context: 0,
            version: String::new(),
            recent: Recent::default(),
            in_flight: false,
            detached: false,
            written: false,
            last_settle: None,
            pictured: false,
            about: String::new(),
        }
    }

    /// Сколько последний `start` ждал дочитывания отпущенного хода; `None`, если не ждал.
    #[must_use]
    pub const fn last_settle_wait(&self) -> Option<Duration> {
        self.last_settle
    }

    /// Настройки процесса: инструменты Claude Code выключены.
    #[must_use]
    pub fn cli_config(&self, system: &str) -> CliConfig {
        // `--tools` с именами это полный список: чего в нём нет, того нет и у процесса.
        let [tools, rule, named, turns] = if self.cfg.web_search {
            ["WebSearch", "--allowedTools", "WebSearch", "4"]
        } else {
            ["", "--disallowedTools", "*", "1"]
        };
        let mut extra: Vec<String> = [
            "--tools",
            tools,
            rule,
            named,
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--permission-mode",
            "dontAsk",
            "--max-turns",
            turns,
        ]
        .map(String::from)
        .into();
        // Без хуков, CLAUDE.md и плагинов хозяина: мозгу они не нужны, а каждый запрос с ними
        // дольше и тяжелее. Решение хозяина (21.12.2026); `ALFRED_BRAIN_SAFE=0` выключает.
        if self.cfg.safe_mode {
            extra.push("--safe-mode".into());
        }
        if let Some(level) = &self.cfg.effort {
            extra.push("--effort".into());
            extra.push(level.clone());
        }
        // Документированный способ выключить размышления там, где они отключаемы
        // (code.claude.com/docs/en/env-vars); у моделей, что думают всегда, работает `--effort`.
        let mut env = vec![("MAX_THINKING_TOKENS".into(), "0".into())];
        if self.cfg.brief {
            // code.claude.com/docs/en/prompt-caching, «Choose the TTL yourself»; CLI от 2.1.242.
            env.push((CACHE_TTL_ENV.into(), "5m".into()));
        }
        if self.cfg.program.is_absolute() {
            // Своя копия, обновляя себя, поставила бы новую программу хозяину
            // (code.claude.com/docs/en/env-vars).
            env.push(("DISABLE_AUTOUPDATER".into(), "1".into()));
        }
        CliConfig {
            program: self.cfg.program.clone(),
            model: self.cfg.model.clone(),
            system_prompt: Some(format!("{system}{}", self.cfg.closing)),
            extra_args: extra,
            include_partial: true,
            env,
        }
    }

    /// Ход закончен. План отпущенного хода исполнен до места, где остановился, и помнится, даже если
    /// хвост ответа прерван.
    fn note_done(&mut self, s: &TurnStats) {
        let released = std::mem::take(&mut self.detached);
        self.recent.end(released || !s.is_error);
        self.in_flight = false;
    }

    /// Реплика с листком «о хозяине»: новому процессу весь, живому только то, чего он не слышал.
    fn introduce<'a>(&mut self, opens: bool, about: &str, user: &'a str) -> Cow<'a, str> {
        if opens {
            about.clone_into(&mut self.about);
            return with_about(ABOUT_NOTE, about, user);
        }
        let mut more = String::new();
        for line in about.lines() {
            if !self.about.lines().any(|l| l == line) {
                more.push_str(line);
                more.push('\n');
            }
        }
        self.about.push_str(&more);
        with_about(ABOUT_MORE, &more, user)
    }

    /// Закрывает процесс, который видел чужое, и держит наготове новый.
    fn retire(&mut self) {
        if let Some((system, _)) = self.close() {
            self.raise_spare(&system);
        }
    }

    /// Отпускает процесс. Хвост отпущенного хода не дочитывается: план уже получен. Суть недавних
    /// ходов следующий процесс получит текстом (`Recent::carry`).
    fn close(&mut self) -> Option<(String, CliSession)> {
        if std::mem::take(&mut self.in_flight) {
            self.recent.end(self.detached);
        }
        (self.pictured, self.detached) = (false, false);
        self.session.take()
    }

    /// Поднимает процесс на смену заранее, если готового с таким промптом ещё нет.
    fn raise_spare(&mut self, system: &str) {
        if !fits(self.spare.as_ref(), system) {
            self.spare = CliSession::spawn(&self.cli_config(system))
                .ok()
                .map(|s| (system.to_owned(), s));
        }
    }

    /// Дочитывает отпущенный ход до `Done`; завис - убивает процесс (следующий `start` поднимет новый).
    fn settle(&mut self) {
        self.last_settle = None;
        if !self.in_flight {
            return;
        }
        let began = Instant::now();
        let deadline = began + Duration::from_millis(SETTLE_MS);
        let Some((_, s)) = self.session.as_mut() else {
            (self.in_flight, self.detached) = (false, false);
            return;
        };
        while Instant::now() < deadline {
            match s.recv_timeout(SETTLE_STEP) {
                Ok(BrainEvent::Done(stats)) => {
                    self.note_done(&stats);
                    self.last_settle = Some(began.elapsed());
                    return;
                }
                Ok(BrainEvent::Closed) | Err(BrainError::ProcessExited { .. }) => break,
                _ => {}
            }
        }
        (self.session, self.pictured) = (None, false);
        (self.in_flight, self.detached) = (false, false);
    }
}

impl Brain for ClaudeCli {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        if self.pictured && !req.same_deed {
            self.retire();
        }
        let known = |line: &str| req.about.lines().any(|l| l == line);
        if !req.same_deed && !self.about.lines().all(known) {
            // Факт исправлен или забыт, а из живого разговора его не вынуть.
            self.retire();
        }
        self.settle();
        // Процесса нет: новый берётся как замена и получает недавний разговор.
        self.warm(&req.system);
        let warm = fits(self.session.as_ref(), &req.system);
        self.spare = (self.spare.take()).filter(|s| fits(Some(s), &req.system));
        let mut user = Cow::Borrowed(req.user.as_str());
        let mut opens = !warm;
        let room = if req.same_deed {
            DEED_TOKENS
        } else {
            RENEW_TOKENS
        };
        if self.spare.is_some() && (self.context >= room || !warm) {
            user = self.recent.carry(&req.user).into();
            self.session = self.spare.take();
            (self.pictured, self.context, self.recent.here) = (false, 0, false);
            opens = true;
        } else if !warm {
            // Промпт сменился (другие руки): старый процесс убивается при Drop.
            self.session = None;
            (self.pictured, self.context, self.recent.here) = (false, 0, false);
            let s = CliSession::spawn(&self.cli_config(&req.system))?;
            self.session = Some((req.system.clone(), s));
        }
        let user = self.introduce(opens, &req.about, &user);
        let Some((_, s)) = self.session.as_mut() else {
            return Err(ModelError::Brain(BrainError::Timeout));
        };
        let r = match &req.image {
            Some(jpeg) => s.send_jpeg(&user, jpeg),
            None => s.send(&user),
        };
        if r.is_err() {
            self.session = None;
            self.pictured = false;
        } else {
            self.recent.begin(&req.user, req.same_deed);
            (self.in_flight, self.written) = (true, false);
            self.pictured |=
                req.image.is_some() || [SITE_MARK, PAGE_MARK].iter().any(|m| req.user.contains(m));
            if self.pictured || self.context >= RENEW_TOKENS {
                // Смена поднимается, пока мозг думает над этим ходом: следующая просьба не ждёт
                // холодного старта.
                self.raise_spare(&req.system);
            }
        }
        Ok(r?)
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        let (_, s) = self.session.as_mut()?;
        match s.recv_timeout(timeout) {
            Ok(mut ev) => {
                match &mut ev {
                    BrainEvent::Ready { version, .. } => self.version.clone_from(version),
                    BrainEvent::Started {
                        model,
                        context_tokens,
                        ..
                    } => {
                        self.context = *context_tokens;
                        if !self.version.is_empty() {
                            model.push_str(", CLI ");
                            model.push_str(&self.version);
                        }
                    }
                    BrainEvent::TextDelta(t) => self.recent.text(t),
                    BrainEvent::Text(_) => self.written = true,
                    BrainEvent::Closed => {
                        self.session = None;
                        self.pictured = false;
                        self.in_flight = false;
                    }
                    BrainEvent::Done(stats) => self.note_done(stats),
                    _ => {}
                }
                Some(ev)
            }
            Err(BrainError::Timeout) => None,
            Err(_) => {
                self.session = None;
                self.pictured = false;
                self.in_flight = false;
                Some(BrainEvent::Closed)
            }
        }
    }

    fn warm(&mut self, system: &str) {
        if self.session.is_none() {
            self.raise_spare(system);
        }
    }

    fn release(&mut self) {
        self.detached = self.in_flight;
        self.recent.cut();
        // План остановился на полуслове, а мозг пишет дальше. Дописывал бы он секунды, и следующий
        // круг стоял бы: прерванный ход кончается сразу (замер 23.12: 10 мс), процесс остаётся тёплым.
        if self.in_flight
            && !self.written
            && let Some((_, s)) = self.session.as_mut()
        {
            let _ = s.interrupt();
        }
    }

    fn deed_over(&mut self) {
        if self.pictured {
            self.retire();
        }
    }

    fn rest(&mut self) {
        drop((self.close(), self.spare.take()));
    }

    /// Смена, которая готова взять следующий ход, от разговора получит только его остаток.
    fn recalls(&self) -> bool {
        let leaves = self.pictured || (self.context >= RENEW_TOKENS && self.spare.is_some());
        self.session.is_some() && !leaves && (self.recent.here || self.detached)
    }

    fn forget_talk(&mut self) {
        // Замена ещё ничего не слышала, она и примет следующую просьбу.
        self.retire();
        self.recent = Recent::default();
    }

    fn interrupt(&mut self) {
        if self.detached || !self.in_flight {
            // Хода нет или он отпущен и сам вот-вот закончится: прерывание сбило бы тёплую сессию.
            return;
        }
        if let Some((_, s)) = self.session.as_mut() {
            let _ = s.interrupt();
        }
    }

    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: format!(
                "claude-cli:{}",
                self.cfg.model.as_deref().unwrap_or("default")
            )
            .into(),
            trust: Trust::Subscription,
            ctx_tokens: 200_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_has_tools_off_flags_and_stays_one_element_each() {
        let cli = ClaudeCli::new(ClaudeCliConfig::default());
        let a = cli.cli_config("sys; rm -rf /").argv();
        let pos = |k: &str| a.iter().position(|x| x == k);
        let i = pos("--tools").unwrap_or(usize::MAX);
        assert_eq!(a.get(i + 1).map(String::as_str), Some(""));
        let j = pos("--disallowedTools").unwrap_or(usize::MAX);
        assert_eq!(a.get(j + 1).map(String::as_str), Some("*"));
        assert!(pos("--strict-mcp-config").is_some());
        assert!(pos("--disable-slash-commands").is_some());
        assert!(pos("--no-session-persistence").is_some());
        assert!(a.contains(&"--include-partial-messages".to_string()));
        let k = pos("--system-prompt").unwrap_or(usize::MAX);
        assert_eq!(a.get(k + 1).map(String::as_str), Some("sys; rm -rf /"));
    }

    #[test]
    fn thinking_is_off_and_effort_is_low_by_default() {
        let cli = ClaudeCli::new(ClaudeCliConfig::default());
        let cfg = cli.cli_config("s");
        let a = cfg.argv();
        let i = a.iter().position(|x| x == "--effort").unwrap_or(usize::MAX);
        assert_eq!(a.get(i + 1).map(String::as_str), Some("low"));
        assert!(
            cfg.env
                .contains(&("MAX_THINKING_TOKENS".into(), "0".into()))
        );
        assert_eq!(cfg.system_prompt.as_deref(), Some("s"));
        let none = ClaudeCli::new(ClaudeCliConfig {
            effort: None,
            closing: DIRECT,
            ..ClaudeCliConfig::default()
        });
        let none = none.cli_config("s");
        assert!(!none.argv().contains(&"--effort".to_string()));
        assert_eq!(none.system_prompt, Some(format!("s{DIRECT}")));
    }

    #[test]
    fn owner_customizations_are_off_unless_switched_on() {
        let argv = |safe_mode| {
            ClaudeCli::new(ClaudeCliConfig {
                safe_mode,
                ..ClaudeCliConfig::default()
            })
            .cli_config("s")
            .argv()
        };
        assert!(argv(true).contains(&"--safe-mode".to_string()));
        assert!(!argv(false).contains(&"--safe-mode".to_string()));
    }

    #[test]
    fn only_a_brief_talk_keeps_its_cache_for_five_minutes() {
        let ttl = |brief| {
            let cfg = ClaudeCli::new(ClaudeCliConfig {
                brief,
                ..ClaudeCliConfig::default()
            })
            .cli_config("s");
            cfg.env.into_iter().find(|(k, _)| k == CACHE_TTL_ENV)
        };
        assert_eq!(ttl(true).map(|(_, v)| v).as_deref(), Some("5m"));
        // Мозг-план ждёт следующей просьбы дольше пяти минут: у него срок CLI, час.
        assert_eq!(ttl(false), None);
    }

    #[test]
    fn only_an_own_copy_is_told_not_to_update() {
        let told = |program: &str| {
            let cfg = ClaudeCli::new(ClaudeCliConfig {
                program: PathBuf::from(program),
                ..ClaudeCliConfig::default()
            })
            .cli_config("s");
            cfg.env.iter().any(|(k, _)| k == "DISABLE_AUTOUPDATER")
        };
        let own = std::env::temp_dir().join("claude.exe");
        assert!(told(&own.to_string_lossy()));
        assert!(!told("claude"));
    }

    #[test]
    fn trust_is_subscription() {
        let cli = ClaudeCli::new(ClaudeCliConfig::default());
        assert_eq!(cli.info().trust, Trust::Subscription);
    }

    #[test]
    fn missing_program_is_spawn_error() {
        let mut c = ClaudeCli::new(ClaudeCliConfig {
            program: PathBuf::from("/nonexistent/claude-fake"),
            model: None,
            effort: None,
            safe_mode: true,
            web_search: false,
            brief: false,
            closing: "",
        });
        assert!(c.start(&BrainRequest::new("s", "u")).is_err());
        assert!(c.next_event(Duration::from_millis(1)).is_none());
    }

    /// Поддельный `claude`: на каждую реплику отвечает «reply N» и сразу заканчивает ход, а на
    /// «говори без конца» пишет одну строку и молчит, пока не прервут.
    #[cfg(unix)]
    #[allow(clippy::unwrap_used)]
    fn fake_claude() -> ClaudeCli {
        use std::os::unix::fs::PermissionsExt;
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../alfred-claude/tests/fixtures/fake_claude.sh");
        let mut perm = std::fs::metadata(&script).unwrap().permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&script, perm).unwrap();
        ClaudeCli::new(ClaudeCliConfig {
            program: script,
            ..ClaudeCliConfig::default()
        })
    }

    /// Чужое (картинка окна, страница сайта, имена из браузера) остаётся в разговоре до конца дела
    /// и ни ходом дольше: круги идут в том же процессе, а следующую просьбу берёт новый, уже
    /// поднятый, поэтому холодного старта не ждёт никто.
    #[cfg(unix)]
    #[test]
    fn picture_turn_retires_the_session_and_warms_a_new_one() {
        let pid = |s: &Option<(String, CliSession)>| s.as_ref().map(|(_, s)| s.pid());
        let finish = |cli: &mut ClaudeCli| {
            let end = Instant::now() + Duration::from_secs(10);
            while cli.in_flight && Instant::now() < end {
                cli.next_event(Duration::from_millis(200));
            }
            assert!(!cli.in_flight, "ход не закончился");
        };
        let mut cli = fake_claude();
        let mut picture =
            BrainRequest::new("sys", "посмотри").with_screen(crate::brain::ScreenText {
                full: "#1 Сохранить".into(),
                redacted: "кнопок 1".into(),
                image: Some(std::sync::Arc::from(vec![1_u8, 2, 3])),
            });
        assert!(
            cli.start(&picture.for_trust(Trust::Subscription)).is_ok() && cli.pictured,
            "ход с картинкой не помечен"
        );
        // Замена поднимается сразу, пока мозг ещё отвечает.
        let (first, spare) = (pid(&cli.session), pid(&cli.spare));
        assert!(first.is_some() && spare.is_some() && first != spare);
        finish(&mut cli);
        // Круг того же дела: процесс тот же, вторая замена не нужна.
        picture.same_deed = true;
        assert!(cli.start(&picture.for_trust(Trust::Subscription)).is_ok());
        finish(&mut cli);
        assert_eq!((pid(&cli.session), pid(&cli.spare)), (first, spare));
        // Следующая просьба берёт поднятый процесс и не несёт картинки.
        assert!(cli.start(&BrainRequest::new("sys", "дальше")).is_ok());
        assert_eq!((pid(&cli.session), pid(&cli.spare)), (spare, None));
        assert!(!cli.pictured);
        // Страница сайта метит процесс так же, а пересказ ответа в новый не переносится.
        let site = format!("{SITE_MARK}\nтекст");
        assert!(cli.start(&BrainRequest::new("sys", site)).is_ok());
        assert!(cli.pictured && cli.recent.mute);
        // Имена из браузера: план дописан, хвост хода ещё идёт, а дело кончено. Процесс закрыт сразу.
        let page = format!("{PAGE_MARK}\n«Иван Петров»");
        assert!(cli.start(&BrainRequest::new("sys", page)).is_ok());
        assert!(cli.pictured && !cli.recent.mute);
        let ready = pid(&cli.spare);
        cli.release();
        cli.deed_over();
        assert!(cli.session.is_none() && !cli.in_flight && !cli.pictured);
        assert!(ready.is_some() && pid(&cli.spare) == ready);
        // Готовый процесс не дублируется, а разговор без чужого конец дела не рвёт.
        cli.warm("sys");
        assert!(cli.start(&BrainRequest::new("sys", "ещё")).is_ok());
        cli.deed_over();
        assert_eq!((pid(&cli.session), pid(&cli.spare)), (ready, None));
    }

    /// Листок «о хозяине» процесс слышит один раз, новый факт дописывается в живой разговор, а
    /// забытый факт уходит вместе с процессом.
    #[cfg(unix)]
    #[test]
    fn the_owners_sheet_is_told_once_and_a_forgotten_fact_ends_the_process() {
        let pid = |cli: &ClaudeCli| cli.session.as_ref().map(|(_, s)| s.pid());
        let mut cli = fake_claude();
        let mut req = BrainRequest::new("sys", "рецепт пирога");
        req.about = "- у меня аллергия на орехи\n".into();
        assert!(cli.introduce(true, &req.about, &req.user).contains("орехи"));
        assert_eq!(cli.introduce(false, &req.about, "ещё"), "ещё");
        assert!(cli.start(&req).is_ok());
        let first = pid(&cli);

        req.about.push_str("- я люблю чай\n");
        let more = cli.introduce(false, &req.about, "ещё").into_owned();
        assert!(more.contains("чай") && !more.contains("орехи"), "{more}");
        assert!(cli.start(&req).is_ok());
        assert_eq!(pid(&cli), first);

        req.about = "- я люблю чай\n".into();
        assert!(cli.start(&req).is_ok());
        assert!(pid(&cli).is_some() && pid(&cli) != first);
        assert_eq!(cli.about, req.about);
        // Бесплатное облако листка не видит.
        assert_eq!(req.for_trust(Trust::FreeCloud).about, "");
        assert!(req.for_trust(Trust::PaidKey).opening().contains("чай"));
    }

    /// План остановился на полуслове: мозг замолкает сразу, следующий круг не ждёт и идёт в том же
    /// процессе. Он же ведёт дело до конца, даже когда разговор вырос; меняет его новая просьба.
    #[cfg(unix)]
    #[test]
    fn a_dropped_answer_is_cut_short_and_the_deed_keeps_its_process() {
        let pid = |cli: &ClaudeCli| cli.session.as_ref().map(|(_, s)| s.pid());
        let mut cli = fake_claude();
        assert!(
            cli.start(&BrainRequest::new("sys", "говори без конца"))
                .is_ok()
        );
        let first = pid(&cli);
        let end = Instant::now() + Duration::from_secs(10);
        while !matches!(
            cli.next_event(Duration::from_millis(200)),
            Some(BrainEvent::TextDelta(_))
        ) && Instant::now() < end
        {}
        cli.release();
        cli.context = RENEW_TOKENS;
        let mut round = BrainRequest::new("sys", "дальше");
        round.same_deed = true;
        let began = Instant::now();
        assert!(cli.start(&round).is_ok());
        assert!(began.elapsed() < Duration::from_millis(SETTLE_MS / 2));
        assert!(first.is_some() && pid(&cli) == first);
        // Сделанное до обрыва помнится, замена на следующую просьбу уже поднята.
        assert!(cli.recent.carry("").contains("press 1"));
        let spare = cli.spare.as_ref().map(|(_, s)| s.pid());
        assert!(
            cli.start(&BrainRequest::new("sys", "новая просьба"))
                .is_ok()
        );
        assert!(spare.is_some() && pid(&cli) == spare);
    }

    /// Разговор помнит тот процесс, который его слышал: поднятому заново его надо пересказать.
    #[cfg(unix)]
    #[test]
    fn a_new_process_does_not_recall_the_talk() {
        let mut cli = fake_claude();
        cli.warm("sys");
        assert!(!cli.recalls());
        assert!(cli.start(&BrainRequest::new("sys", "раз")).is_ok() && !cli.recalls());
        // План дописан, а хвост хода ещё идёт.
        cli.release();
        assert!(cli.recalls());
        assert!(cli.start(&BrainRequest::new("sys", "два")).is_ok() && cli.recalls());
        cli.session = None;
        cli.warm("sys");
        assert!(!cli.recalls());
    }

    /// Имена из браузера не переходят в новый процесс: из плана остаются ответы хозяину, и те без
    /// имён со страницы. «А подробнее про второе» после этого понятно и при открытом браузере.
    #[test]
    fn page_names_stay_out_of_the_carry_and_plain_answers_do_not() {
        let page = format!(
            "<<<экран\nпрограмма: chrome\n{PAGE_MARK}\nвкладка браузера: «Иван Петров - Почта» \
https://mail.example/7\nна странице: Выписка за май | Мои карты\nрезультаты поиска: 1. Лампа \
настольная (shop.example)\n#1 ссылка «Сбербанк Онлайн»\nэкран>>>\n\nчто там нового"
        );
        let mut r = Recent::default();
        r.begin(&page, false);
        // Куски ответа рвутся где угодно, и на имени тоже.
        for part in [
            "press Сбербанк Онлайн\nsay В СБЕРБАНК ",
            "Онлайн две карты\nsay Письмо прислал Иван Петров\n",
            "say Открыл выписка за май\nsay Нашёл: лампа настольная\n",
            "say На странице два варианта: первый дешевле, второй тише\ndone\n",
        ] {
            r.text(part);
        }
        r.end(true);
        // Круг того же дела уже без браузера, но разговор имена помнит. Ход отпущен на полуслове.
        r.begin("что там нового", true);
        r.text("say Закрыл мои карты\nsay Готово\nsay Открыл Сбербанк Онл");
        r.cut();
        r.end(true);
        let carry = r.carry("а подробнее про второе").to_lowercase();
        assert!(
            carry.contains("второй тише") && carry.contains("say готово"),
            "{carry}"
        );
        for name in ["сбербанк", "петров", "выписка", "лампа", "мои карты"]
        {
            assert!(!carry.contains(name), "{name} в {carry}");
        }
        // Следующее дело без браузера помнится целиком.
        r.begin("открой блокнот", false);
        r.text("open notepad\ndone");
        r.end(true);
        assert!(r.carry("").contains("open notepad"));
    }

    /// Круги одного дела не вытесняют прошлый разговор: после замены процесса новый получает и
    /// «что просили раньше», и фразу этого дела с планами всех кругов.
    #[test]
    fn rounds_of_one_task_keep_the_earlier_conversation_in_the_carry() {
        let mut r = Recent::default();
        assert_eq!(r.carry("привет"), "привет", "говорить ещё не о чем");
        r.begin("создай слайд про осень", false);
        r.text("open powerpoint");
        r.end(true);
        for round in 1..=6 {
            r.begin(
                &format!("<<<экран\nитоги {round}\nэкран>>>\n\nсделай то же для второго слайда"),
                round > 1,
            );
            r.text(&format!("press шаг{round}"));
            r.end(true);
        }
        let carry = r.carry("<<<экран\nитоги 7\nэкран>>>\n\nсделай то же для второго слайда");
        assert!(carry.contains("создай слайд про осень"), "{carry}");
        assert!(
            carry.contains("press шаг1") && carry.contains("press шаг6"),
            "{carry}"
        );
        assert_eq!(
            carry.matches("сделай то же для второго слайда").count(),
            2,
            "{carry}"
        );
        assert!(carry.contains("итоги 7"));
    }
}
