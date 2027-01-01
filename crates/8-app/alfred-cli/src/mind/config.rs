//! Какие мозги подключены: порядок из флага `--brain-order` и переменных окружения.
//!
//! Ключи и адреса читаются только из окружения, в коде и журнале их нет; из файлов ничего
//! не читается (ни `~/.codex`, ни конфиги Claude). Нет программы или переменной - мозг молча
//! пропускается, а в конце одна строка говорит, кто в строю.

use std::ffi::OsStr;

use std::sync::atomic::{AtomicBool, Ordering};

use alfred_brains::{
    AnthropicApi, AnthropicConfig, Brain, BrainRouter, ClaudeCli, ClaudeCliConfig, CodexCli,
    CodexConfig, OpenAiCompatible, OpenAiConfig, RaceBrain, TieredBrain, Trust,
};

use super::own_claude;
pub(crate) use super::own_claude::Job;

/// Переменная с ключом платного API Anthropic (только окружение).
pub(crate) const ANTHROPIC_KEY_ENV: &str = "ALFRED_ANTHROPIC_KEY";
/// Необязательная переменная с ключом OpenAI-совместимого облака.
pub(crate) const OPENAI_KEY_ENV: &str = "ALFRED_OPENAI_KEY";
/// Модель Anthropic по умолчанию: быстрая и дешёвая, мозгу хватает.
const ANTHROPIC_MODEL: &str = "claude-haiku-5-5";

/// Псевдоним быстрой модели Claude CLI (`--model haiku`, документация Claude Code, model-config).
const FAST_CLAUDE_MODEL: &str = "haiku";

/// Флаг `--brain-race`: ставится разбором командной строки, читается при сборке мозга.
static RACE_FLAG: AtomicBool = AtomicBool::new(false);

/// Включает гонку подписок (флаг `--brain-race`).
pub(crate) fn set_race(on: bool) {
    RACE_FLAG.store(on, Ordering::Relaxed);
}

/// Вид мозга в порядке `--brain-order`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Backend {
    /// Подписка Claude через CLI, инструменты Claude Code выключены.
    Claude,
    /// Подписка `ChatGPT` через Codex CLI.
    Codex,
    /// OpenAI-совместимый сервер: бесплатное облако или локальный (LM Studio, Ollama).
    OpenAi,
    /// Платный ключ Anthropic API.
    Anthropic,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
        }
    }
}

/// Разобрать `claude,codex,openai,anthropic`. Повторы схлопываются, платный ключ уходит в конец.
/// `None` - пустой список или неизвестное имя.
pub(crate) fn parse_order(list: &str) -> Option<Vec<Backend>> {
    let mut out: Vec<Backend> = Vec::with_capacity(4);
    for part in list.split(',') {
        let b = match part.trim().to_ascii_lowercase().as_str() {
            "claude" => Backend::Claude,
            "codex" => Backend::Codex,
            "openai" => Backend::OpenAi,
            "anthropic" => Backend::Anthropic,
            _ => return None,
        };
        if !out.contains(&b) {
            out.push(b);
        }
    }
    if let Some(i) = out.iter().position(|b| *b == Backend::Anthropic) {
        let paid = out.remove(i);
        out.push(paid);
    }
    (!out.is_empty()).then_some(out)
}

/// Окружение, от которого зависит состав мозгов (читается один раз, в тестах подменяется).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default, Clone)]
pub(crate) struct Env {
    pub(crate) openai_url: Option<String>,
    pub(crate) openai_model: Option<String>,
    pub(crate) openai_key_set: bool,
    pub(crate) anthropic_key_set: bool,
    pub(crate) anthropic_model: Option<String>,
    /// Быстрый ярус только с `ALFRED_FAST=1`: замер 21.12 на подписке выигрыша не дал.
    pub(crate) fast_off: bool,
    /// `ALFRED_FAST_MODEL`: другой псевдоним быстрой модели Claude (по умолчанию `haiku`).
    pub(crate) fast_model: Option<String>,
    /// `ALFRED_MAIN_MODEL`: псевдоним модели главного мозга Claude (для замера скорости).
    /// Не задан: модель по умолчанию самого `claude`, как было.
    pub(crate) main_model: Option<String>,
    /// `ALFRED_CODEX_FAST_MODEL`: малая модель Codex для быстрого яруса, если Claude нет.
    /// Имя не угадывается: в документации Codex сказан только флаг `-m`.
    pub(crate) codex_fast_model: Option<String>,
    /// Гонка Claude и Codex: `--brain-race` или `ALFRED_BRAIN_RACE=1`.
    pub(crate) race: bool,
    /// Мозг на одну беседу: дольше пяти минут она не молчит, и часовой кэш Claude ей не нужен.
    pub(crate) brief: bool,
    /// Своя программа `claude`, если она есть и эта работа ей доверена.
    pub(crate) own_claude: Option<ClaudeCliConfig>,
    pub(crate) path: Option<std::ffi::OsString>,
}

/// Главный мозг Claude: своя программа Альфреда, а за ней хозяйская с моделью из
/// `ALFRED_MAIN_MODEL`, если задана.
fn claudes(env: &Env) -> impl Iterator<Item = ClaudeCli> {
    let theirs = on_path("claude", env.path.as_deref()).then(|| ClaudeCliConfig {
        model: env.main_model.clone(),
        ..ClaudeCliConfig::default()
    });
    env.own_claude.clone().into_iter().chain(theirs).map(|c| {
        ClaudeCli::new(ClaudeCliConfig {
            brief: env.brief,
            closing: alfred_brains::direct(),
            ..c
        })
    })
}

fn boxed(claude: ClaudeCli) -> Box<dyn Brain> {
    Box::new(claude)
}

fn nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

impl Env {
    /// Прочитать переменные окружения процесса. Значения ключей не сохраняются, только «задан».
    pub(crate) fn from_process() -> Self {
        let main_model = nonempty("ALFRED_MAIN_MODEL");
        Self {
            openai_url: nonempty("ALFRED_OPENAI_URL"),
            openai_model: nonempty("ALFRED_OPENAI_MODEL"),
            openai_key_set: nonempty(OPENAI_KEY_ENV).is_some(),
            anthropic_key_set: nonempty(ANTHROPIC_KEY_ENV).is_some(),
            anthropic_model: nonempty("ALFRED_ANTHROPIC_MODEL"),
            fast_off: nonempty("ALFRED_FAST").is_none_or(|v| v != "1"),
            fast_model: nonempty("ALFRED_FAST_MODEL"),
            own_claude: own_claude::config(Job::Other, main_model.clone()),
            main_model,
            codex_fast_model: nonempty("ALFRED_CODEX_FAST_MODEL"),
            race: RACE_FLAG.load(Ordering::Relaxed)
                || nonempty("ALFRED_BRAIN_RACE").is_some_and(|v| v == "1"),
            brief: false,
            path: std::env::var_os("PATH"),
        }
    }

    /// То же для мозга, который ведёт ход.
    pub(crate) fn for_the_turn() -> Self {
        Self::from_process().given(Job::Plan)
    }

    /// То же для работы `job`: своя программа берёт не всякую.
    pub(crate) fn given(self, job: Job) -> Self {
        Self {
            own_claude: own_claude::config(job, self.main_model.clone()),
            ..self
        }
    }
}

/// Есть ли программа в `PATH` (без запуска и без чтения чужих файлов).
pub(crate) fn on_path(program: &str, path: Option<&OsStr>) -> bool {
    let Some(path) = path else {
        return false;
    };
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(path).any(|dir| {
        exts.iter()
            .any(|e| dir.join(format!("{program}{e}")).is_file())
    })
}

/// Адрес указывает на эту машину или домашнюю сеть: данные облаку не уходят.
pub(crate) fn is_local_url(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        rest.split([':', '/']).next().unwrap_or("")
    };
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || host == "::1"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || (host.starts_with("172.")
            && host
                .split('.')
                .nth(1)
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (16..=31).contains(&n)))
}

/// Итог выбора: кто в строю (в порядке опроса) и кто пропущен.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) active: Vec<Backend>,
    pub(crate) skipped: Vec<Backend>,
}

impl Plan {
    /// Решить по окружению, какие мозги из `order` доступны.
    pub(crate) fn decide(order: &[Backend], env: &Env) -> Self {
        let mut p = Self::default();
        for &b in order {
            let ok = match b {
                Backend::Claude => {
                    env.own_claude.is_some() || on_path("claude", env.path.as_deref())
                }
                Backend::Codex => on_path("codex", env.path.as_deref()),
                Backend::OpenAi => env.openai_url.is_some() && env.openai_model.is_some(),
                Backend::Anthropic => env.anthropic_key_set,
            };
            if ok {
                p.active.push(b);
            } else {
                p.skipped.push(b);
            }
        }
        p
    }

    /// Строка для хозяина: кто в строю, остальные пропущены молча.
    pub(crate) fn describe(&self) -> String {
        let names = |v: &[Backend]| v.iter().map(|b| b.name()).collect::<Vec<_>>().join(", ");
        if self.active.is_empty() {
            return format!(
                "мозг: нет ни одного ({}) - проверьте установку и окружение",
                names(&self.skipped)
            );
        }
        if self.skipped.is_empty() {
            format!("мозг: {}", names(&self.active))
        } else {
            format!(
                "мозг: {} (пропущены: {})",
                names(&self.active),
                names(&self.skipped)
            )
        }
    }

    /// Есть ли в строю бесплатное облако: ради него личное из памяти фильтруется.
    pub(crate) fn has_free_cloud(&self, env: &Env) -> bool {
        self.active.contains(&Backend::OpenAi)
            && env.openai_url.as_deref().is_some_and(|u| !is_local_url(u))
    }

    /// Гонка идёт, если она включена и в строю обе подписки (платный ключ в неё не входит).
    pub(crate) fn races(&self, env: &Env) -> bool {
        env.race && self.active.contains(&Backend::Claude) && self.active.contains(&Backend::Codex)
    }

    /// Собрать мозги в порядке опроса. При гонке Claude и Codex сливаются в один `RaceBrain`
    /// на месте первого из них.
    pub(crate) fn build(&self, env: &Env) -> Vec<Box<dyn Brain>> {
        let mut out: Vec<Box<dyn Brain>> = Vec::with_capacity(self.active.len());
        let race = self.races(env);
        for &b in &self.active {
            match b {
                Backend::Claude | Backend::Codex if race => {
                    if b == self.first_subscription()
                        && let Some(claude) = claudes(env).next()
                    {
                        let codex = Box::new(CodexCli::new(CodexConfig::default()));
                        match RaceBrain::new(Box::new(claude), codex) {
                            Ok(r) => out.push(Box::new(r)),
                            // Недостижимо: обе подписки. Без гонки хотя бы Claude остаётся.
                            Err(_) => out.extend(claudes(env).map(boxed)),
                        }
                    }
                }
                Backend::Claude => out.extend(claudes(env).map(boxed)),
                Backend::Codex => out.push(Box::new(CodexCli::new(CodexConfig::default()))),
                Backend::OpenAi => {
                    if let Some(c) = openai_config(env) {
                        out.push(Box::new(OpenAiCompatible::new(c)));
                    }
                }
                Backend::Anthropic => {
                    let model = env.anthropic_model.as_deref().unwrap_or(ANTHROPIC_MODEL);
                    let mut c = AnthropicConfig::new(model);
                    c.api_key_env = ANTHROPIC_KEY_ENV.into();
                    out.push(Box::new(AnthropicApi::new(c)));
                }
            }
        }
        out
    }
}

impl Plan {
    /// Кто из двух подписок стоит в порядке раньше: на его месте встанет гонка.
    fn first_subscription(&self) -> Backend {
        self.active
            .iter()
            .copied()
            .find(|b| matches!(b, Backend::Claude | Backend::Codex))
            .unwrap_or(Backend::Claude)
    }

    /// Быстрая модель яруса: Claude `--model haiku`; без Claude - малая модель Codex, если
    /// её имя задано. Платные и бесплатные облака сюда не идут.
    pub(crate) fn fast(&self, env: &Env) -> Option<Box<dyn Brain>> {
        if env.fast_off {
            return None;
        }
        if self.active.contains(&Backend::Claude) {
            let model = env.fast_model.as_deref().unwrap_or(FAST_CLAUDE_MODEL);
            return Some(Box::new(ClaudeCli::new(ClaudeCliConfig {
                model: Some(model.to_owned()),
                ..ClaudeCliConfig::default()
            })));
        }
        let model = env.codex_fast_model.as_ref()?;
        self.active.contains(&Backend::Codex).then(|| {
            Box::new(CodexCli::new(CodexConfig {
                model: Some(model.clone()),
                ..CodexConfig::default()
            })) as Box<dyn Brain>
        })
    }

    /// Готовый мозг: маршрутизатор, а при быстрой модели ещё ярусная обёртка над ним.
    pub(crate) fn assemble(&self, env: &Env) -> Box<dyn Brain> {
        let router: Box<dyn Brain> = Box::new(BrainRouter::new(self.build(env)));
        match self.fast(env) {
            Some(fast) => Box::new(TieredBrain::new(fast, router)),
            None => router,
        }
    }

    /// Вторая строка для хозяина: ярус и гонка (пусто, если ничего не включено).
    pub(crate) fn describe_extras(&self, env: &Env) -> Option<String> {
        let mut parts = Vec::new();
        if self.fast(env).is_some() {
            parts.push("быстрая модель для простого, сложное главной".to_owned());
        }
        if self.races(env) {
            parts.push("гонка claude и codex".to_owned());
        }
        (!parts.is_empty()).then(|| format!("мозг: {}", parts.join(", ")))
    }
}

fn openai_config(env: &Env) -> Option<OpenAiConfig> {
    let url = env.openai_url.as_deref()?;
    let model = env.openai_model.as_deref()?;
    let local = is_local_url(url);
    let mut c = OpenAiConfig::local(url, model);
    if !local {
        c.name = format!("openai:{model}");
        c.trust = Trust::FreeCloud;
    }
    if env.openai_key_set {
        c.api_key_env = Some(OPENAI_KEY_ENV.into());
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_order_parses_and_keeps_paid_key_last() {
        assert_eq!(
            parse_order(crate::DEFAULT_BRAIN_ORDER),
            Some(vec![
                Backend::Claude,
                Backend::Codex,
                Backend::OpenAi,
                Backend::Anthropic
            ])
        );
        assert_eq!(
            parse_order("anthropic, Codex,codex,claude"),
            Some(vec![Backend::Codex, Backend::Claude, Backend::Anthropic])
        );
    }

    #[test]
    fn bad_order_is_rejected() {
        assert_eq!(parse_order(""), None);
        assert_eq!(parse_order("claude,gpt"), None);
        assert_eq!(parse_order("claude,,codex"), None);
    }

    #[test]
    fn plan_skips_missing_backends_and_describes_sources() {
        let dir = std::env::temp_dir().join(format!("alfred-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        };
        std::fs::write(dir.join(exe), b"").unwrap();
        let env = Env {
            openai_url: Some("https://free.example/v1".into()),
            openai_model: Some("m".into()),
            path: Some(dir.clone().into_os_string()),
            ..Env::default()
        };
        let order = parse_order(crate::DEFAULT_BRAIN_ORDER).unwrap();
        let p = Plan::decide(&order, &env);
        assert_eq!(p.active, [Backend::Claude, Backend::OpenAi]);
        assert_eq!(p.skipped, [Backend::Codex, Backend::Anthropic]);
        assert_eq!(
            p.describe(),
            "мозг: claude, openai (пропущены: codex, anthropic)"
        );
        assert!(p.has_free_cloud(&env));
        assert_eq!(p.build(&env).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn own_claude_goes_first_and_works_without_the_owners() {
        let (mut env, dir) = env_with(&["claude"], "own");
        let names = |env: &Env| -> Vec<String> {
            let order = [Backend::Claude];
            let brains = Plan::decide(&order, env).build(env);
            brains.iter().map(|b| b.info().name.to_string()).collect()
        };
        assert_eq!(names(&env), ["claude-cli:default"]);
        env.own_claude = Some(ClaudeCliConfig {
            model: Some("new".into()),
            ..ClaudeCliConfig::default()
        });
        assert_eq!(names(&env), ["claude-cli:new", "claude-cli:default"]);
        env.path = None;
        assert_eq!(names(&env), ["claude-cli:new"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn openai_needs_url_and_model_and_anthropic_needs_key() {
        let order = parse_order(crate::DEFAULT_BRAIN_ORDER).unwrap();
        let env = Env {
            openai_url: Some("http://localhost:1234/v1".into()),
            ..Env::default()
        };
        assert_eq!(Plan::decide(&order, &env).active.len(), 0);
        let env = Env {
            anthropic_key_set: true,
            ..Env::default()
        };
        let p = Plan::decide(&order, &env);
        assert_eq!(p.active, [Backend::Anthropic]);
        assert!(p.describe().starts_with("мозг: anthropic"));
        let none = Plan::decide(&order, &Env::default());
        assert!(none.describe().starts_with("мозг: нет ни одного"));
    }

    #[test]
    fn local_urls_are_not_free_cloud() {
        for u in [
            "http://localhost:1234/v1",
            "http://127.0.0.1:11434",
            "http://[::1]:8080",
            "http://192.168.1.5:1234/v1",
            "http://172.20.0.2/v1",
            "http://10.0.0.7",
        ] {
            assert!(is_local_url(u), "{u}");
        }
        for u in [
            "https://openrouter.ai/api/v1",
            "https://172.32.0.1",
            "http://localhost.evil.example",
        ] {
            assert!(!is_local_url(u), "{u}");
        }
        let env = Env {
            openai_url: Some("http://localhost:1234/v1".into()),
            openai_model: Some("m".into()),
            ..Env::default()
        };
        let p = Plan::decide(&[Backend::OpenAi], &env);
        assert!(!p.has_free_cloud(&env));
    }

    fn env_with(programs: &[&str], tag: &str) -> (Env, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("alfred-cfg-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for p in programs {
            let exe = if cfg!(windows) {
                format!("{p}.exe")
            } else {
                (*p).to_owned()
            };
            std::fs::write(dir.join(exe), b"").unwrap();
        }
        let env = Env {
            path: Some(dir.clone().into_os_string()),
            ..Env::default()
        };
        (env, dir)
    }

    #[test]
    fn fast_tier_is_claude_haiku_and_can_be_switched_off() {
        let (mut env, dir) = env_with(&["claude", "codex"], "fast");
        let order = parse_order(crate::DEFAULT_BRAIN_ORDER).unwrap();
        let p = Plan::decide(&order, &env);
        let fast = p.fast(&env).unwrap();
        assert_eq!(&*fast.info().name, "claude-cli:haiku");
        assert!(
            p.describe_extras(&env)
                .is_some_and(|s| s.contains("быстрая"))
        );
        env.fast_model = Some("sonnet".into());
        assert_eq!(&*p.fast(&env).unwrap().info().name, "claude-cli:sonnet");
        env.fast_off = true;
        assert!(p.fast(&env).is_none());
        assert_eq!(p.describe_extras(&env), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn codex_is_fast_only_with_an_explicit_model() {
        let (mut env, dir) = env_with(&["codex"], "codexfast");
        let order = parse_order(crate::DEFAULT_BRAIN_ORDER).unwrap();
        let p = Plan::decide(&order, &env);
        assert!(p.fast(&env).is_none());
        env.codex_fast_model = Some("small".into());
        assert_eq!(&*p.fast(&env).unwrap().info().name, "codex-cli:small");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn race_merges_the_two_subscriptions_and_never_touches_the_paid_key() {
        let (mut env, dir) = env_with(&["claude", "codex"], "race");
        env.anthropic_key_set = true;
        let order = parse_order(crate::DEFAULT_BRAIN_ORDER).unwrap();
        let p = Plan::decide(&order, &env);
        assert_eq!(p.build(&env).len(), 3);
        env.race = true;
        assert!(p.races(&env));
        let brains = p.build(&env);
        // Гонка вместо двух подписок, платный ключ отдельно и последним.
        assert_eq!(brains.len(), 2);
        assert!(brains[0].info().name.starts_with("race("));
        assert_eq!(brains[0].info().trust, Trust::Subscription);
        assert_eq!(brains[1].info().trust, Trust::PaidKey);
        // Без одной из подписок гонки нет.
        let (mut env, dir2) = env_with(&["claude"], "race1");
        env.race = true;
        let p = Plan::decide(&order, &env);
        assert!(!p.races(&env));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&dir2).unwrap();
    }
}
