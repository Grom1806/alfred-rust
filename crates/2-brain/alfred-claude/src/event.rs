//! Компактные события мозга: всё, что нужно ходу, без лишнего из потока CLI.

/// Вид ошибки хода, выведенный из итоговой строки `result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Лимит запросов или подписки.
    RateLimited,
    /// Сервис перегружен.
    Overloaded,
    /// Не выполнен вход или ключ отклонён.
    Auth,
    /// Исчерпан предел ходов `--max-turns`.
    MaxTurns,
    /// Любая другая ошибка.
    Other,
}

/// Итог одного хода.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnStats {
    /// Длительность хода, мс.
    pub duration_ms: u64,
    /// Число внутренних ходов модели.
    pub num_turns: u64,
    /// Входные токены.
    pub input_tokens: u64,
    /// Выходные токены.
    pub output_tokens: u64,
    /// Токены, прочитанные из кэша промпта.
    pub cache_read_tokens: u64,
    /// Токены, записанные в кэш промпта (`cache_creation_input_tokens`).
    pub cache_creation_tokens: u64,
    /// Ход завершился ошибкой.
    pub is_error: bool,
    /// Вид ошибки, если она есть.
    pub error_kind: Option<ErrorKind>,
}

/// Событие мозга.
#[derive(Debug, Clone, PartialEq)]
pub enum BrainEvent {
    /// Процесс готов: пришло `system/init`.
    Ready {
        /// Идентификатор сессии (нужен для `--resume`).
        session_id: String,
        /// Фактическая модель.
        model: String,
        /// Версия CLI; у старых пусто.
        version: String,
    },
    /// Модель начала отвечать (только с `include_partial`).
    Started {
        /// Модель, которая отвечает на самом деле.
        model: String,
        /// Сколько токенов в разговоре вместе с этой репликой.
        context_tokens: u64,
        /// Из них прочитано из кэша промпта.
        cache_read_tokens: u64,
        /// Из них записано в кэш промпта.
        cache_creation_tokens: u64,
    },
    /// Связь оборвалась, и CLI просит этот ответ заново.
    Retry,
    /// Повторный ответ пошёл иначе: отданное из прежнего, вместе с недописанной строкой, не в счёт,
    /// дальше идёт новый с первого слова.
    Anew,
    /// Частичный кусок текста (только с `include_partial`).
    TextDelta(String),
    /// Законченный текстовый блок ответа.
    Text(String),
    /// Модель вызывает инструмент.
    ToolUse {
        /// Идентификатор вызова.
        id: String,
        /// Имя инструмента.
        name: String,
        /// Аргументы как есть.
        input: serde_json::Value,
    },
    /// Ход закончен.
    Done(TurnStats),
    /// Строка потока не разобралась (расширение: поток не рвём).
    Malformed {
        /// Номер строки вывода.
        line_no: u64,
    },
    /// Вывод процесса закрыт: процесс завершился (расширение).
    Closed,
}
