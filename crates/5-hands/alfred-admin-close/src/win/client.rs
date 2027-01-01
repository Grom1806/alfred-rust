//! Сторона Альфреда: попросить помощника, если он поставлен и это правда он.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use super::sys;
use crate::protocol::{self, Answer, Ask, MAX_LINE};

/// Дольше помощник не думает: пять секунд он смотрит на зависшее окно и пять останавливает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Столько ждём, пока он договорит с прошлой просьбой.
const BUSY: Duration = Duration::from_secs(2);
/// `ERROR_PIPE_BUSY`.
const PIPE_BUSY: i32 = 231;
/// `SECURITY_IDENTIFICATION`: ответившая программа узнает, кто пришёл, но от его имени не поработает.
const IDENTIFY: u32 = 0x0001_0000;

/// Поставлен ли помощник.
#[must_use]
pub fn installed() -> bool {
    super::home().is_some_and(|dir| dir.join(super::EXE).is_file())
}

/// Попросить и дождаться ответа. `None`: помощника нет, он не ответил или ответил не он.
///
/// Звать только по просьбе хозяина: источник помощник проверить не может.
#[must_use]
pub fn ask(ask: Ask) -> Option<Answer> {
    if !installed() {
        return None;
    }
    // Чтение канала не прервать: замолчавший помощник не должен держать ход Альфреда.
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("admin-close".to_owned())
        .spawn(move || tell.send(talk(ask)))
        .ok()?;
    told.recv_timeout(PATIENCE).ok()?
}

fn talk(ask: Ask) -> Option<Answer> {
    let mut pipe = open(&super::pipe_name()?)?;
    let real = super::home()?.join(super::EXE);
    let server = sys::server_exe(&pipe)?;
    if server.to_lowercase() != real.to_str()?.to_lowercase() {
        return None;
    }
    let mut lines = BufReader::new(pipe.try_clone().ok()?);
    let hello = line(&mut lines)?;
    let nonce = protocol::read_hello(&hello)?;
    pipe.write_all(protocol::request(nonce, ask).as_bytes())
        .ok()?;
    protocol::read_answer(&line(&mut lines)?, nonce)
}

fn open(name: &str) -> Option<File> {
    let until = Instant::now() + BUSY;
    loop {
        let opened = OpenOptions::new()
            .access_mode(sys::PIPE_RIGHTS)
            .security_qos_flags(IDENTIFY)
            .open(name);
        match opened {
            Ok(pipe) => return Some(pipe),
            Err(e) if e.raw_os_error() == Some(PIPE_BUSY) && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
}

fn line(from: &mut BufReader<File>) -> Option<String> {
    let mut text = String::new();
    from.take(MAX_LINE as u64).read_line(&mut text).ok()?;
    text.strip_suffix('\n').map(str::to_owned)
}
