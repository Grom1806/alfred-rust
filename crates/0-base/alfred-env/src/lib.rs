//! Чистка окружения дочерних процессов. Единственное место, где решается, какие переменные
//! окружения дочерний процесс (claude, codex, тренер, powershell, браузер, сервер распознавания)
//! не наследует.

use std::process::Command;

/// Ключи облачных сервисов: посторонним программам (браузер, тренер, powershell...) не нужны.
const API_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
];

/// Секретная переменная Альфреда: `ALFRED_*` с TOKEN/KEY/SECRET/PASSWORD в имени.
#[must_use]
pub fn is_alfred_secret(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    up.starts_with("ALFRED_")
        && ["TOKEN", "KEY", "SECRET", "PASSWORD"]
            .iter()
            .any(|w| up.contains(w))
}

/// Убирает секреты Альфреда (`ALFRED_TG_TOKEN` и подобные). Для процессов, которым ключи API
/// нужны самим (claude, codex).
pub fn scrub_alfred_secrets(cmd: &mut Command) {
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(is_alfred_secret) {
            cmd.env_remove(&k);
        }
    }
}

/// Убирает секреты Альфреда и ключи API облачных сервисов: для всего остального (браузер,
/// тренер, powershell, сервер распознавания, проводник).
pub fn scrub_all_secrets(cmd: &mut Command) {
    scrub_alfred_secrets(cmd);
    for k in API_KEYS {
        cmd.env_remove(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_detected() {
        assert!(is_alfred_secret("ALFRED_TG_TOKEN"));
        assert!(is_alfred_secret("alfred_api_key"));
        assert!(!is_alfred_secret("ALFRED_VOICE_TRAINER"));
        assert!(!is_alfred_secret("PATH"));
        assert!(!is_alfred_secret("OTHER_TOKEN"));
    }

    #[test]
    fn removed_vars_are_not_inherited() {
        let mut cmd = Command::new("x");
        cmd.env("ANTHROPIC_API_KEY", "k");
        scrub_all_secrets(&mut cmd);
        let v = cmd.get_envs().find(|(k, _)| *k == "ANTHROPIC_API_KEY");
        assert_eq!(v.map(|(_, v)| v), Some(None));
    }
}
