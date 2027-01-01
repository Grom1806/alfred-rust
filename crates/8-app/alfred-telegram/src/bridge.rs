//! Цикл моста: принять сообщение хозяина, отправить ответ. Ход Альфреда подключает вызывающий:
//! он берёт тексты из [`Bridge::recv`] и отдаёт ответы в [`Bridge::send`].

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::api::Api;
use crate::error::TgError;
use crate::http::Transport;
use crate::pairing::{Pairing, Verdict};
use crate::redact::{redact, reply_safe};
use crate::split::{CHUNK, chunks};
use crate::store::ChatStore;

/// Сколько секунд сервер держит запрос, пока нет новостей.
const POLL_S: u32 = 30;
/// Предел паузы после сбоев связи.
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// Самая долгая пауза перед повтором ответа, который не ушёл.
const MAX_RESEND: Duration = Duration::from_secs(8);
/// Просьбы, пришедшие, пока Альфред был выключен.
const MISSED: &str =
    "Пока меня не было, вы писали. Старые просьбы сам не выполняю: повторите, что ещё нужно.";
/// Просьба старше этого уже не новая: пока она шла или ждала, всё могло измениться.
const STALE_S: i64 = 15 * 60;
/// Больше сообщений за один ответ Телеграм не отдаёт.
const FULL_BATCH: usize = 100;
/// Просьбы, пролежавшие, пока ПК спал, не было сети или Альфред был долго занят.
const LATE: &str = "Часть ваших просьб дошла до меня слишком поздно: не было связи или я был \
                    занят. Старые просьбы сам не выполняю: повторите, что ещё нужно.";
/// Голосовое, фото или файл.
const TEXT_ONLY: &str = "Здесь я понимаю только текст. Напишите словами.";
/// Сообщения длиннее этого хозяин не пишет голосом и клавиатурой; такое пропускаем.
const MAX_IN: usize = 4096;

/// Мост к одному боту и одному чату.
pub struct Bridge<T: Transport> {
    api: Api<T>,
    pairing: Pairing,
    store: ChatStore,
    stop: Arc<AtomicBool>,
    log: Box<dyn Fn(&str)>,
    pause: fn(Duration, &AtomicBool),
    offset: i64,
    started: bool,
    /// Когда Телеграм ответил в последний раз, секунды Unix.
    heard: i64,
    /// Просьбы и с какого мгновения каждая ждёт.
    queue: VecDeque<(String, i64)>,
}

impl<T: Transport> Bridge<T> {
    /// Мост. `log` получает только очищенные строки без текстов сообщений.
    pub fn new(
        api: Api<T>,
        pairing: Pairing,
        store: ChatStore,
        stop: Arc<AtomicBool>,
        log: Box<dyn Fn(&str)>,
    ) -> Self {
        Self {
            api,
            pairing,
            store,
            stop,
            log,
            pause: sleep_unless_stopped,
            offset: 0,
            started: false,
            heard: 0,
            queue: VecDeque::new(),
        }
    }

    /// Подменить паузу (проверки идут без ожидания).
    #[must_use]
    pub const fn with_pause(mut self, pause: fn(Duration, &AtomicBool)) -> Self {
        self.pause = pause;
        self
    }

    /// Код сопряжения, если чат ещё не привязан.
    #[must_use]
    pub fn pending_code(&self) -> Option<&str> {
        self.pairing.pending_code()
    }

    fn note(&self, line: &str) {
        (self.log)(&redact(line));
    }

    /// Старые сообщения, пришедшие, пока Альфред был выключен, не исполняются: пропускаем хвост.
    /// Пока это не вышло (ПК включился раньше сети), слушать нельзя: хвост пришёл бы как новое.
    fn skip_backlog(&mut self) -> Result<(), TgError> {
        let ups = self.api.get_updates(-1, 0)?;
        self.started = true;
        self.heard = unix_now();
        if let Some(last) = ups.last() {
            self.offset = last.id + 1;
            if self.pairing.chat() == Some(last.chat) {
                self.send(MISSED);
            }
        }
        Ok(())
    }

    /// Одна порция новостей: сообщения хозяина встают в очередь.
    fn poll(&mut self) -> Result<(), TgError> {
        if !self.started {
            return self.skip_backlog();
        }
        let ups = self.api.get_updates(self.offset, POLL_S)?;
        let now = Instant::now();
        let wall = unix_now();
        // Дате сообщения верим, только когда связи и правда не было: часы ПК могут врать.
        let was_away = wall - self.heard > STALE_S;
        // Полная порция: дальше лежит ещё, и она такая же старая.
        if ups.len() < FULL_BATCH {
            self.heard = wall;
        }
        for up in ups {
            self.offset = self.offset.max(up.id + 1);
            match self.pairing.admit(&up, now) {
                Verdict::Accept(text) if text.chars().count() <= MAX_IN => {
                    self.note(&format!(
                        "сообщение хозяина, {} симв.",
                        text.chars().count()
                    ));
                    let since = if was_away { up.date } else { wall };
                    self.queue.push_back((text, since));
                }
                Verdict::Accept(_) | Verdict::Ignore => {}
                Verdict::NotText => self.send(TEXT_ONLY),
                Verdict::Paired(chat) => {
                    match self.store.save(chat) {
                        Ok(()) => self.note("чат хозяина привязан"),
                        Err(e) => {
                            self.note(&format!("привязка не сохранена: {:?}", e.kind()));
                        }
                    }
                    self.send("Привязано. Я слушаю только этот чат.");
                }
            }
        }
        Ok(())
    }

    /// Ждёт следующее сообщение хозяина. `None`, когда мост остановлен.
    pub fn recv(&mut self) -> Option<String> {
        let mut backoff = Duration::from_secs(1);
        loop {
            let waiting = self.queue.len();
            let now = unix_now();
            self.queue.retain(|(_, since)| now - since <= STALE_S);
            if self.queue.len() < waiting {
                self.note("старые просьбы не выполнены");
                self.send(LATE);
            }
            if let Some((t, _)) = self.queue.pop_front() {
                return Some(t);
            }
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            match self.poll() {
                Ok(()) => backoff = Duration::from_secs(1),
                Err(e) => {
                    self.note(&format!(
                        "связь с Телеграмом: {e}; повтор через {} с",
                        backoff.as_secs()
                    ));
                    (self.pause)(backoff, &self.stop);
                    backoff = (backoff * 2).min(MAX_BACKOFF);
                }
            }
        }
    }

    /// Отправляет ответ хозяину (длинный делится). Пустой текст не отправляется.
    pub fn send(&self, text: &str) {
        let Some(chat) = self.pairing.chat() else {
            return;
        };
        // Ответ уходит на серверы Телеграма: токены, почта и номера закрыты, пути - до имён файлов.
        let text = reply_safe(text);
        for part in chunks(&text, CHUNK) {
            let mut wait = Duration::from_secs(1);
            while let Err(e) = self.api.send_message(chat, part) {
                // Моргнула связь: без повтора хозяин решил бы, что дело не сделано.
                if !e.may_pass() || wait > MAX_RESEND || self.stop.load(Ordering::Relaxed) {
                    self.note(&format!("ответ не ушёл: {e}"));
                    return;
                }
                (self.pause)(wait, &self.stop);
                wait *= 2;
            }
        }
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Пауза короткими шагами: остановка замечается быстро.
fn sleep_unless_stopped(total: Duration, stop: &AtomicBool) {
    let tick = Duration::from_millis(100);
    let mut left = total;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        let d = tick.min(left);
        std::thread::sleep(d);
        left -= d;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// Сеть по сценарию: на каждый `getUpdates` свой ответ, отправки запоминаются.
    struct Script {
        polls: RefCell<VecDeque<Result<String, TgError>>>,
        sent: Rc<RefCell<Vec<String>>>,
    }

    impl Transport for Script {
        fn call(&self, method: &str, body: &str, _: Duration) -> Result<Vec<u8>, TgError> {
            if method == "sendMessage" {
                self.sent.borrow_mut().push(body.to_owned());
                return Ok(br#"{"ok":true}"#.to_vec());
            }
            self.polls
                .borrow_mut()
                .pop_front()
                .unwrap_or(Err(TgError::Status(500)))
                .map(String::into_bytes)
        }
    }

    fn upd(id: i64, chat: i64, text: &str) -> String {
        format!(
            r#"{{"update_id":{id},"message":{{"chat":{{"id":{chat},"type":"private"}},"text":"{text}"}}}}"#
        )
    }

    fn bridge(
        polls: Vec<Result<String, TgError>>,
        pairing: Pairing,
    ) -> (Bridge<Script>, Rc<RefCell<Vec<String>>>, Arc<AtomicBool>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let t = Script {
            polls: RefCell::new(polls.into()),
            sent: Rc::clone(&sent),
        };
        let dir = std::env::temp_dir().join(format!("alfred-tg-bridge-{}", std::process::id()));
        let b = Bridge::new(
            Api::new(t),
            pairing,
            ChatStore::in_dir(&dir),
            Arc::clone(&stop),
            Box::new(|_| {}),
        )
        .with_pause(|_, _| {});
        (b, sent, stop)
    }

    fn ok(items: &[String]) -> Result<String, TgError> {
        Ok(format!(r#"{{"ok":true,"result":[{}]}}"#, items.join(",")))
    }

    #[test]
    fn owner_message_comes_through_strangers_and_old_backlog_do_not() {
        let polls = vec![
            // ПК включился раньше сети: хвост всё равно пропускается, а не исполняется.
            Err(TgError::Io("нет сети".into())),
            ok(&[upd(5, 42, "старая команда")]),
            ok(&[
                upd(6, 99, "чужой"),
                r#"{"update_id":7,"message":{"chat":{"id":42,"type":"private"},"voice":{}}}"#
                    .to_owned(),
                upd(8, 42, "открой блокнот"),
            ]),
        ];
        let (mut b, sent, _) = bridge(polls, Pairing::bound(42));
        assert_eq!(b.recv().as_deref(), Some("открой блокнот"));
        assert!(sent.borrow()[0].contains("Пока меня не было"));
        assert!(sent.borrow()[1].contains("только текст"));
        b.send("Открыл Блокнот.");
        assert_eq!(sent.borrow().len(), 3);
        assert!(sent.borrow()[2].contains("42"));
    }

    /// Альфред работал, а ПК спал: накопленное не исполняется, свежее исполняется.
    #[test]
    fn requests_older_than_the_gap_are_named_not_done() {
        let fresh = upd(3, 42, "открой блокнот")
            .replace("\"chat\"", &format!("\"date\":{},\"chat\"", unix_now()));
        let old = upd(2, 42, "закрой всё").replace("\"chat\"", "\"date\":1000,\"chat\"");
        // Накопилось больше одной порции: вторая такая же старая.
        let first = vec![old.clone(); FULL_BATCH];
        let polls = vec![ok(&[]), ok(&first), ok(&[old, fresh])];
        let (mut b, sent, _) = bridge(polls, Pairing::bound(42));
        b.poll().unwrap();
        b.heard -= 3 * 3600;
        assert_eq!(b.recv().as_deref(), Some("открой блокнот"));
        assert_eq!(sent.borrow().len(), 2);
        assert!(sent.borrow()[0].contains("слишком поздно"));
    }

    #[test]
    fn network_failure_retries_and_stop_ends_loop() {
        let polls = vec![
            ok(&[]),
            Err(TgError::Status(502)),
            ok(&[upd(1, 42, "привет")]),
        ];
        let (mut b, _, stop) = bridge(polls, Pairing::bound(42));
        assert_eq!(b.recv().as_deref(), Some("привет"));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(b.recv(), None);
    }

    #[test]
    fn pairing_by_code_binds_chat_and_confirms() {
        let polls = vec![
            ok(&[]),
            ok(&[upd(1, 9, "11112222")]),
            ok(&[upd(2, 9, "дальше")]),
        ];
        let (mut b, sent, _) = bridge(polls, Pairing::waiting("11112222"));
        assert_eq!(b.recv().as_deref(), Some("дальше"));
        assert!(sent.borrow()[0].contains("Привязано"));
    }
}
