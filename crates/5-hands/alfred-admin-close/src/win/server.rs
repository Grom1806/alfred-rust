//! Помощник за работой: один клиент, одна просьба, один ответ.

use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::sys::{self, Pipe};
use crate::judge::Judge;
use crate::policy::{file_name, is_alfred};
use crate::protocol::{self, Answer, Ask, MAX_LINE};

/// Столько ждём строку клиента и место для ответа.
const TALK_MS: u32 = 3000;
/// Имя канала держит другая программа: столько раз и так часто пробуем снова.
const TRIES: u32 = 30;
const AGAIN: Duration = Duration::from_secs(10);
/// Журнал длиннее этого начинается заново.
const LOG_MAX: u64 = 256 * 1024;
const LOG: &str = "журнал.txt";

/// Работать, пока не кончится сеанс Windows. Возврат: канал не создался.
pub fn serve() {
    let (Some(name), Some(sid), Some(app)) = (super::pipe_name(), sys::my_sid(), app()) else {
        return;
    };
    let Some(pipe) = (0..TRIES).find_map(|n| {
        if n > 0 {
            std::thread::sleep(AGAIN);
        }
        Pipe::new(&name, &sid)
    }) else {
        return;
    };
    let mut judge = Judge::default();
    loop {
        if pipe.accept() {
            talk(&pipe, &app, &mut judge);
        } else {
            std::thread::sleep(Duration::from_millis(200));
        }
        pipe.hang_up();
    }
}

/// Папка, куда `alfred.exe --install` ставит Альфреда.
fn app() -> Option<String> {
    let dir = sys::local_data()?.join("alfred").join("app");
    Some(dir.to_str()?.to_owned())
}

fn talk(pipe: &Pipe, app: &str, judge: &mut Judge) -> Option<()> {
    let client = pipe.client().and_then(sys::exe_of).unwrap_or_default();
    let nonce = sys::nonce()?;
    if !pipe.write(protocol::hello(&nonce).as_bytes(), TALK_MS) {
        return None;
    }
    let ask = read_line(pipe).and_then(|line| protocol::read_request(&line, &nonce));
    let (told, program) = match ask {
        Some(ask) if is_alfred(&client, app) => judge.answer(&sys::Windows, ask),
        _ => (Answer::Denied, String::new()),
    };
    note(ask, &program, &client, told);
    pipe.write(protocol::answer(&nonce, told).as_bytes(), TALK_MS);
    // Трубку первым кладёт клиент: иначе ответ пропал бы непрочитанным.
    pipe.read(&mut [0; 1], TALK_MS);
    Some(())
}

/// Строка клиента без конца строки. `None`: молчит, слишком длинная или не текст.
fn read_line(pipe: &Pipe) -> Option<String> {
    let mut line = Vec::new();
    let mut buf = [0_u8; MAX_LINE];
    while line.len() < MAX_LINE {
        let got = pipe.read(&mut buf, TALK_MS).filter(|n| *n > 0)?;
        line.extend_from_slice(buf.get(..got)?);
        if line.last() == Some(&b'\n') {
            line.pop();
            return String::from_utf8(line).ok();
        }
    }
    None
}

/// Строка журнала рядом с помощником: когда, что, с какой программой, кто просил, чем кончилось.
/// Заголовков окон в нём нет.
fn note(ask: Option<Ask>, program: &str, client: &str, told: Answer) {
    let Some(file) = super::home().map(|dir| dir.join(LOG)) else {
        return;
    };
    let long = std::fs::metadata(&file).is_ok_and(|m| m.len() > LOG_MAX);
    let deed = match ask {
        Some(Ask::Close { .. }) => "close",
        Some(Ask::Stop { .. }) => "stop",
        None => "?",
    };
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs());
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!long)
        .truncate(long)
        .open(file);
    if let Ok(mut log) = opened {
        let _ = writeln!(
            log,
            "{at} {deed} {program} <- {}: {}",
            file_name(client),
            told.word()
        );
    }
}
