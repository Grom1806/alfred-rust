//! Провайдер `CodexCli`: подписка `ChatGPT` через официальный `codex exec --json`.
//!
//! Подтверждено документацией (learn.chatgpt.com/docs/non-interactive-mode, прежде
//! developers.openai.com/codex/noninteractive): `--json` даёт JSONL с событиями `thread.started`,
//! `turn.started`, `item.started`/`item.completed` (элемент `agent_message` с полем `text`,
//! также `command_execution` и др.), `turn.completed` (`usage`: `input_tokens`,
//! `cached_input_tokens`, `output_tokens`), `turn.failed`, `error`; флаги `--sandbox`
//! (по умолчанию read-only), `--skip-git-repo-check`, `--ephemeral`, `-o/--output-last-message`.
//! ПРЕДПОЛОЖЕНО (в документации не найдено): `-m <model>`, чтение промпта из stdin по `-`,
//! значение `--sandbox read-only`. Оболочку ограничивает read-only песочница и пустая
//! рабочая папка; отключить shell-инструмент отдельным флагом нельзя, поэтому план строится
//! по `agent_message`, а `command_execution` игнорируется и никогда не исполняется Альфредом.
//! Ответ приходит целым сообщением (`Text`), без дельт: первая строка плана задерживается.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use alfred_claude::{BrainEvent, ErrorKind, TurnStats};
use serde_json::Value;

use crate::brain::{Brain, BrainRequest, ModelInfo, Trust};
use crate::error::{ModelError, classify_message};

/// Настройки адаптера.
#[derive(Debug, Clone)]
pub struct CodexConfig {
    /// Программа `codex`.
    pub program: PathBuf,
    /// Модель `-m` (ПРЕДПОЛОЖЕНО).
    pub model: Option<String>,
    /// Рабочая папка процесса; по умолчанию временная, чтобы код хозяина не попал в контекст.
    pub cwd: PathBuf,
    /// Дополнительные аргументы перед промптом.
    pub extra_args: Vec<String>,
}

impl Default for CodexConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::from("codex"),
            model: None,
            cwd: std::env::temp_dir(),
            extra_args: Vec::new(),
        }
    }
}

/// Адаптер `codex exec --json`: один процесс на ход.
pub struct CodexCli {
    cfg: CodexConfig,
    child: Option<Child>,
    rx: Option<Receiver<BrainEvent>>,
}

impl CodexCli {
    /// Создаёт адаптер.
    #[must_use]
    pub fn new(cfg: CodexConfig) -> Self {
        Self {
            cfg,
            child: None,
            rx: None,
        }
    }

    /// argv без имени программы; промпт идёт через stdin (`-`), в списке процессов его нет.
    #[must_use]
    pub fn argv(&self) -> Vec<String> {
        let mut a: Vec<String> = [
            "exec",
            "--json",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--ephemeral",
        ]
        .map(String::from)
        .into();
        if let Some(m) = &self.cfg.model {
            a.push("-m".into());
            a.push(m.clone());
        }
        a.extend(self.cfg.extra_args.iter().cloned());
        a.push("-".into());
        a
    }

    fn stop(&mut self) {
        self.rx = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Пустая рабочая папка для codex внутри `base`: своя на процесс, без чужих файлов.
fn empty_cwd(base: &std::path::Path) -> std::io::Result<PathBuf> {
    let dir = base.join(format!("alfred-codex-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

impl Drop for CodexCli {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Brain for CodexCli {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        self.stop();
        // `--sandbox read-only` не мешает codex ЧИТАТЬ файлы, поэтому рабочая папка у него пустая
        // и своя: «текущая папка» не показывает ему ничего из файлов хозяина.
        let cwd = empty_cwd(&self.cfg.cwd).map_err(|source| ModelError::Spawn {
            program: "codex",
            source,
        })?;
        let mut cmd = Command::new(&self.cfg.program);
        cmd.args(self.argv())
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        alfred_env::scrub_alfred_secrets(&mut cmd);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|source| ModelError::Spawn {
            program: "codex",
            source,
        })?;
        alfred_claude::spawned(child.id());
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ModelError::Io(std::io::Error::other(
                "нет каналов процесса",
            )));
        };
        let prompt = format!("{}\n\n{}\n", req.system, req.opening());
        // Запись в отдельном потоке: полный канал не должен вешать ход.
        thread::Builder::new()
            .name("codex-stdin".into())
            .spawn(move || {
                let _ = stdin.write_all(prompt.as_bytes());
            })?;
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("codex-stdout".into())
            .spawn(move || {
                let mut done = false;
                let mut out = Vec::new();
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    out.clear();
                    decode_line(&line, &mut out);
                    for ev in out.drain(..) {
                        if matches!(ev, BrainEvent::Done(_)) {
                            if done {
                                continue;
                            }
                            done = true;
                        }
                        if tx.send(ev).is_err() {
                            return;
                        }
                    }
                }
                let _ = tx.send(BrainEvent::Closed);
            })?;
        self.child = Some(child);
        self.rx = Some(rx);
        Ok(())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        let rx = self.rx.as_ref()?;
        match rx.recv_timeout(timeout) {
            Ok(ev) => Some(ev),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                self.rx = None;
                None
            }
        }
    }

    fn interrupt(&mut self) {
        let running = self.rx.is_some();
        self.stop();
        // Процесс уже снят: конец хода известен сразу.
        if running {
            self.rx = Some(crate::stream::closed());
        }
    }

    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: format!(
                "codex-cli:{}",
                self.cfg.model.as_deref().unwrap_or("default")
            )
            .into(),
            trust: Trust::Subscription,
            ctx_tokens: 128_000,
        }
    }
}

/// Одна строка JSONL → события мозга. Неизвестные события и не-JSON игнорируются.
pub(crate) fn decode_line(line: &str, out: &mut Vec<BrainEvent>) {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return;
    };
    let text_of = |p: &str| v.pointer(p).and_then(Value::as_str);
    match text_of("/type").unwrap_or("") {
        "item.completed" if text_of("/item/type") == Some("agent_message") => {
            if let Some(t) = text_of("/item/text") {
                out.push(BrainEvent::Text(t.to_owned()));
            }
        }
        "turn.completed" => {
            let n = |k: &str| {
                v.pointer(&format!("/usage/{k}"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            };
            out.push(BrainEvent::Done(TurnStats {
                num_turns: 1,
                input_tokens: n("input_tokens"),
                output_tokens: n("output_tokens"),
                cache_read_tokens: n("cached_input_tokens"),
                ..TurnStats::default()
            }));
        }
        "turn.failed" | "error" => {
            let msg = text_of("/error/message")
                .or_else(|| text_of("/message"))
                .unwrap_or("");
            let kind: ErrorKind = classify_message(msg);
            out.push(BrainEvent::Done(TurnStats {
                is_error: true,
                error_kind: Some(kind),
                ..TurnStats::default()
            }));
        }
        _ => {}
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(body: &str, name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alfred-models-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("codex");
        let _ = std::fs::write(&p, format!("#!/bin/sh\n{body}\n"));
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
        p
    }

    fn run(body: &str, name: &str) -> Vec<BrainEvent> {
        let mut c = CodexCli::new(CodexConfig {
            program: script(body, name),
            ..CodexConfig::default()
        });
        // Свежезаписанный скрипт иногда даёт ETXTBSY при параллельных тестах: повторяем.
        let mut started = false;
        for _ in 0..10 {
            if c.start(&BrainRequest::new("sys", "user")).is_ok() {
                started = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(started);
        let mut v = Vec::new();
        while let Some(e) = c.next_event(Duration::from_secs(3)) {
            let end = matches!(e, BrainEvent::Closed);
            v.push(e);
            if end {
                break;
            }
        }
        v
    }

    #[test]
    fn argv_is_read_only_and_prompt_via_stdin() {
        let a = CodexCli::new(CodexConfig::default()).argv();
        let i = a
            .iter()
            .position(|x| x == "--sandbox")
            .unwrap_or(usize::MAX);
        assert_eq!(a.get(i + 1).map(String::as_str), Some("read-only"));
        assert!(a.contains(&"--json".into()) && a.contains(&"--ephemeral".into()));
        assert_eq!(a.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn fake_script_jsonl_gives_text_and_usage() {
        let body = r#"cat >/dev/null
echo '{"type":"thread.started","thread_id":"t"}'
echo '{"type":"turn.started"}'
echo '{"type":"item.started","item":{"id":"i0","type":"command_execution","command":"ls","status":"in_progress"}}'
echo '{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"open notepad"}}'
echo 'not json'
echo '{"type":"turn.completed","usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":7,"reasoning_output_tokens":0}}'"#;
        let ev = run(body, "ok");
        assert_eq!(ev[0], BrainEvent::Text("open notepad".into()));
        let BrainEvent::Done(s) = &ev[1] else {
            unreachable!("{ev:?}")
        };
        assert_eq!(
            (s.input_tokens, s.cache_read_tokens, s.output_tokens),
            (100, 40, 7)
        );
        assert_eq!(ev.last(), Some(&BrainEvent::Closed));
    }

    #[test]
    fn error_then_failed_gives_single_done_with_rate_limit() {
        let body = r#"cat >/dev/null
echo '{"type":"error","message":"You hit your usage limit"}'
echo '{"type":"turn.failed","error":{"message":"usage limit"}}'"#;
        let ev = run(body, "fail");
        let dones: Vec<_> = ev
            .iter()
            .filter(|e| matches!(e, BrainEvent::Done(_)))
            .collect();
        assert_eq!(dones.len(), 1);
        assert!(
            matches!(dones[0], BrainEvent::Done(s) if s.error_kind == Some(ErrorKind::RateLimited))
        );
    }

    #[test]
    fn missing_program_errors() {
        let mut c = CodexCli::new(CodexConfig {
            program: PathBuf::from("/nonexistent/codex"),
            ..CodexConfig::default()
        });
        assert!(matches!(
            c.start(&BrainRequest::new("s", "u")),
            Err(ModelError::Spawn { .. })
        ));
    }
}
