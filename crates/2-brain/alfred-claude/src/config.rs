//! Настройки запуска CLI и сборка argv. Оболочка не используется.

use std::path::PathBuf;

/// Настройки процесса `claude`.
#[derive(Debug, Clone)]
pub struct CliConfig {
    /// Программа (по умолчанию `claude` из PATH).
    pub program: PathBuf,
    /// Модель `--model`.
    pub model: Option<String>,
    /// Системный промпт `--system-prompt`.
    pub system_prompt: Option<String>,
    /// Дополнительные аргументы как отдельные элементы argv.
    pub extra_args: Vec<String>,
    /// Частичные куски текста `--include-partial-messages`.
    pub include_partial: bool,
    /// Переменные окружения процесса сверх унаследованных (например `MAX_THINKING_TOKENS=0`).
    pub env: Vec<(String, String)>,
}

impl Default for CliConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::from("claude"),
            model: None,
            system_prompt: None,
            extra_args: Vec::new(),
            include_partial: false,
            env: Vec::new(),
        }
    }
}

impl CliConfig {
    /// Собирает argv (без имени программы). Каждый аргумент отдельным элементом.
    #[must_use]
    pub fn argv(&self) -> Vec<String> {
        let mut a: Vec<String> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ]
        .map(String::from)
        .into();
        if self.include_partial {
            a.push("--include-partial-messages".into());
        }
        if let Some(m) = &self.model {
            a.push("--model".into());
            a.push(m.clone());
        }
        if let Some(s) = &self.system_prompt {
            a.push("--system-prompt".into());
            a.push(s.clone());
        }
        a.extend(self.extra_args.iter().cloned());
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_has_stream_flags_and_options() {
        let c = CliConfig {
            model: Some("sonnet".into()),
            system_prompt: Some("a b; rm -rf".into()),
            extra_args: vec!["--max-turns".into(), "3".into()],
            include_partial: true,
            ..CliConfig::default()
        };
        let a = c.argv();
        assert_eq!(&a[..3], ["-p", "--input-format", "stream-json"]);
        assert!(a.contains(&"--include-partial-messages".to_string()));
        let i = a.iter().position(|x| x == "--system-prompt").unwrap_or(0);
        assert_eq!(a[i + 1], "a b; rm -rf");
        assert_eq!(&a[a.len() - 2..], ["--max-turns", "3"]);
    }

    #[test]
    fn default_is_minimal() {
        assert_eq!(CliConfig::default().argv().len(), 6);
    }
}
