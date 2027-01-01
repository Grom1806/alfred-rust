use serde::{Deserialize, Serialize};

use crate::{ActionId, ActionKind, ActionOutcome, PolicyDecision, TurnId};

/// Ступень лестницы способов (`docs/LADDER.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rung {
    /// Код без интерфейса программы.
    Code,
    /// Объекты программы.
    Objects,
    /// Выученное: фраза без мозга.
    Learned,
    /// Горячая клавиша или кнопка.
    Keys,
    /// Надпись на снимке окна.
    Screen,
    /// Мозг.
    Brain,
}

/// Стадия хода для отметки времени.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Stage {
    /// Фраза получена.
    Heard,
    /// Контекст экрана для мозга собран (время сборки с начала сборки).
    ScreenBuilt,
    /// Выученный навык найден (время поиска).
    SkillLookup,
    /// Фраза разобрана кодом.
    Parsed,
    /// Защита приняла решение.
    PolicyDecided,
    /// Исполнитель вызван.
    ActionStarted,
    /// Исполнитель вернул итог.
    ActionDone,
    /// Первый токен мозга.
    BrainFirstToken,
    /// Строка плана исполнена или разобрана.
    PlanLine,
    /// Начало первой речи.
    FirstSpeech,
    /// Дочитана последняя строка плана: `done` (дальше ждать мозг незачем).
    EndLine,
    /// Ход завершён.
    Finished,
}

/// Итог самопроверки шага.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckCode {
    /// Мозг посмотрел: всё на месте.
    Ok,
    /// Мозг предложил поправку.
    Fix,
    /// Шаги сделаны, а просьба выполнена не вся.
    Missing,
    /// Окно под запретом (банк, пароли, почта, переписка): не снималось.
    Private,
    /// Проверить нельзя (чёрный кадр, защищённый стол, мозг не ответил).
    Blind,
    /// Код сам нашёл всё, что мозг назвал доказательством.
    Proven,
    /// Названного доказательства код не нашёл.
    Unproven,
}

impl CheckCode {
    /// Сделанное проверено и сошлось: взглядом или самим кодом.
    #[must_use]
    pub const fn is_good(self) -> bool {
        matches!(self, Self::Ok | Self::Proven)
    }
}

/// Что сказал судья: просил ли о шаге сам хозяин, если мозг уже прочитал чужой текст.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeCode {
    /// Просил.
    Yes,
    /// Не просил.
    No,
    /// Не ответил (срок, сеть, процесс не поднялся): ничего не решено, спросят хозяина.
    Silent,
}

/// Почему фраза не разобрана. Только код: ни слов хозяина, ни ответов мозга.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotUnderstoodCause {
    /// Причина не названа (строки старого журнала).
    #[default]
    Unknown,
    /// Пустая фраза или одни знаки: шум слуха, мозг не звали.
    Empty,
    /// Правила кода не нашли команду в фразе: дальше мозг.
    Parser,
    /// Строка плана мозга не распознана.
    PlanLine,
    /// Номер на экране устарел.
    StaleScreen,
}

/// Почему мозг не ответил. Только код.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrainDownCode {
    /// Мозга нет в этой сборке или запуске.
    Absent,
    /// Ни один провайдер не запустился.
    Start,
    /// Ход мозга оборвался.
    Cut,
}

/// Кто закончил дело.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndedBy {
    /// Мозг: написал `done` или передал ответ рассказчику.
    Brain,
    /// Мозг замолчал, не написав `done`.
    Silence,
    /// Хозяин: «стоп» или сам взялся за окно.
    Owner,
    /// Дело ждёт ответа хозяина.
    Question,
    /// Взгляд на сделанное: просимого не видно.
    Check,
    /// Потолок шагов, кругов или времени.
    Limit,
    /// Правило кода.
    Rule,
}

/// События хода. По ним журнал читается от фразы до ответа.
///
/// Тексты хозяина и чужое содержимое сюда не попадают: только виды, номера и итоги.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum TurnEvent {
    /// Ход начат.
    Started {
        /// Номер хода.
        turn: TurnId,
        /// Длина фразы в символах (сама фраза в журнал не идёт).
        chars: usize,
    },
    /// Фраза понята как действие.
    Intent {
        /// Номер действия.
        action: ActionId,
        /// Что хотим сделать.
        kind: ActionKind,
        /// Есть ли продолжение после первого действия («и потом …»).
        has_tail: bool,
    },
    /// Фраза не разобрана кодом: дальше мозг.
    NotUnderstood {
        /// Причина (в строках старого журнала её нет: `unknown`).
        #[serde(default)]
        cause: NotUnderstoodCause,
        /// Слово команды из потерянной строки мозга: без него по журналу не видно, чего ему не
        /// хватает. Имён, текста хозяина и слов с экрана здесь нет.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        word: Option<Box<str>>,
    },
    /// Ход мозга дочитан: сколько до первого слова и до конца плана (мс от начала хода).
    BrainDone {
        /// Номер хода.
        turn: TurnId,
        /// До первого токена, если отметка была.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_ms: Option<u32>,
        /// До строки `done` или конца хода, если отметка была.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_ms: Option<u32>,
        /// Закончился ли он штатно.
        finished: bool,
    },
    /// Обращение к мозгу: круг дела. Стоит перед событиями своего круга: их отметки отсчитаны от
    /// `at_ms`. Модель и числа, ни слова из просьбы или ответа.
    Round {
        /// Который по счёту в этом деле, с единицы.
        n: u8,
        /// Когда ушла просьба, мс от начала дела.
        at_ms: u32,
        /// До первого слова ответа.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_ms: Option<u32>,
        /// Сколько за круг ждали мозг; остальное это руки и снимки.
        wait_ms: u32,
        /// Весь круг.
        #[serde(rename = "round_ms")]
        ms: u32,
        /// Токенов в разговоре (0: мозг не сказал).
        context: u32,
        /// Из них прочитано из кэша: это в двадцать раз дешевле новых.
        #[serde(default)]
        cached: u32,
        /// Из них записано в кэш: это дороже обычных новых.
        #[serde(default)]
        stored: u32,
        /// Знаков в полученном ответе. Счёт выданных токенов приходит после `done`, его не ждут.
        #[serde(default)]
        letters: u32,
        /// Кто отвечал.
        model: Box<str>,
    },
    /// Мозг недоступен.
    BrainDown {
        /// Код причины.
        reason: BrainDownCode,
    },
    /// Самопроверка шага по снимку окна: только код итога, ни снимка, ни слов мозга.
    Checked {
        /// Номер проверенного действия.
        action: ActionId,
        /// Чем кончилась проверка.
        code: CheckCode,
    },
    /// Решение защиты.
    Policy {
        /// Номер действия.
        action: ActionId,
        /// Решение.
        decision: PolicyDecision,
    },
    /// Ответ судьи о деле, на которое мозг мог подговорить прочитанный текст.
    Judged {
        /// Дело словами кода («change the sound volume»): ни просьбы, ни прочитанного здесь нет.
        deed: Box<str>,
        /// Ответ.
        said: JudgeCode,
        /// Сколько его ждали, мс.
        #[serde(rename = "ms_spent")]
        ms: u32,
    },
    /// Действие взято из раннего старта, повторного вызова нет.
    EarlyReused {
        /// Номер раннего действия.
        action: ActionId,
    },
    /// Итог действия.
    Outcome {
        /// Номер действия.
        action: ActionId,
        /// Итог.
        outcome: ActionOutcome,
    },
    /// Отметка времени: сколько микросекунд прошло от начала хода (по часам движка).
    Mark {
        /// Номер хода.
        turn: TurnId,
        /// Стадия.
        stage: Stage,
        /// Микросекунды от начала хода.
        at_us: u64,
    },
    /// Токены хода мозга (только числа). Ходы кода без мозга их не пишут: это 0 токенов.
    Tokens {
        /// Номер хода.
        turn: TurnId,
        /// Входные токены.
        input: u32,
        /// Выходные токены.
        output: u32,
        /// Прочитано из кэша промпта.
        cache_read: u32,
        /// Записано в кэш промпта.
        cache_write: u32,
        /// Сколько внутренних ходов модели сделал вызов.
        brain_calls: u8,
        /// Мозг запускался заранее и результат выброшен: токены потрачены зря.
        speculative: bool,
    },
    /// Сколько заняло дело на своей ступени: ни фразы, ни имён.
    Rung {
        /// Ступень.
        rung: Rung,
        /// Миллисекунды исполнения.
        #[serde(rename = "ms_spent")]
        ms: u32,
        /// Вышло или нет.
        ok: bool,
    },
    /// Дело кончилось: кто его закончил. Без этого по журналу не видно, почему оно оборвалось.
    Ended {
        /// Кто.
        by: EndedBy,
        /// Место в коде, где дело остановили: «step.rs:417».
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rule: Option<Box<str>>,
    },
    /// Ход завершён.
    Finished {
        /// Номер хода.
        turn: TurnId,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_does_not_grow_event() {
        // Размер задаёт Outcome (с полем `proof` в доказательстве было 56, стало 64);
        // Mark в 24 байта его не растит.
        assert!(size_of::<TurnEvent>() <= 64, "{}", size_of::<TurnEvent>());
        assert_eq!(size_of::<Stage>(), 1);
    }

    #[test]
    fn tokens_serializes_numbers_only() {
        let e = TurnEvent::Tokens {
            turn: TurnId::new(2),
            input: 10,
            output: 20,
            cache_read: 300,
            cache_write: 5,
            brain_calls: 2,
            speculative: true,
        };
        let j = serde_json::to_string(&e).unwrap_or_default();
        assert_eq!(
            j,
            r#"{"event":"tokens","turn":2,"input":10,"output":20,"cache_read":300,"cache_write":5,"brain_calls":2,"speculative":true}"#
        );
    }

    #[test]
    fn mark_serializes_compactly() {
        let e = TurnEvent::Mark {
            turn: TurnId::new(1),
            stage: Stage::ActionDone,
            at_us: 7,
        };
        let j = serde_json::to_string(&e).unwrap_or_default();
        assert_eq!(
            j,
            r#"{"event":"mark","turn":1,"stage":"action_done","at_us":7}"#
        );
    }
}
