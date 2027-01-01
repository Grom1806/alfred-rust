//! Запуск `powershell.exe` без окна, без профиля и без ввода. Скрипт идёт как `-EncodedCommand`,
//! поэтому кавычки и длина строки не могут исказить его. Никакого текста хозяина в скрипт не попадает.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::error::RunError;

/// Потолок вывода пробы: больше не читаем, память не растёт.
const MAX_OUTPUT: u64 = 8 * 1024 * 1024;

/// Полный путь к PowerShell: из PATH его не берём, чтобы подложенный файл не запустился.
fn exe() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    let mut p = PathBuf::from(root);
    p.push("System32");
    p.push("WindowsPowerShell");
    p.push("v1.0");
    p.push("powershell.exe");
    Some(p)
}

/// Скрипт в UTF-16LE и base64: так его ждёт `-EncodedCommand`.
pub(crate) fn encode(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Готовая команда: вывод в канал, ввода и ошибок нет, окна нет.
fn command(script: &str) -> Result<Command, RunError> {
    let exe = exe().ok_or(RunError::Unavailable)?;
    let mut cmd = Command::new(exe);
    cmd.args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(encode(script))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    alfred_env::scrub_all_secrets(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: никаких мигающих консолей.
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd)
}

/// Запускает долгоживущий скрипт; вывод читает вызывающий построчно.
pub(crate) fn spawn_stream(script: &str) -> Result<Child, RunError> {
    command(script)?.spawn().map_err(RunError::Spawn)
}

/// Запускает скрипт, ждёт не дольше `timeout`, возвращает вывод как текст.
pub(crate) fn run(script: &str, timeout: Duration) -> Result<String, RunError> {
    let mut child = spawn_stream(script)?;
    let Some(out) = child.stdout.take() else {
        let _ = child.kill();
        return Err(RunError::Unavailable);
    };
    let (tx, rx) = mpsc::channel();
    // Читаем в отдельном потоке, чтобы срок можно было выдержать, не опрашивая процесс.
    thread::spawn(move || {
        let mut buf = Vec::new();
        let res = out.take(MAX_OUTPUT).read_to_end(&mut buf).map(|_| buf);
        let _ = tx.send(res);
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(buf)) => {
            let status = child.wait().map_err(RunError::Read)?;
            if !status.success() {
                return Err(RunError::Failed(status.code().unwrap_or(-1)));
            }
            let text = String::from_utf8_lossy(&buf);
            Ok(text.trim_start_matches('\u{feff}').to_owned())
        }
        Ok(Err(e)) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(RunError::Read(e))
        }
        Err(_) => {
            // Срок вышел: убиваем, чтобы PowerShell не висел в фоне.
            let _ = child.kill();
            let _ = child.wait();
            Err(RunError::Timeout)
        }
    }
}
