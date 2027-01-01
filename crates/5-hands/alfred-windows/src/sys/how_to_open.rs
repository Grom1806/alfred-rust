//! Каким путём Windows откроет файл и не спросит ли она об этом хозяина: см. [`crate::how_to_open`].

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::ERROR_SUCCESS;
use ::windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use ::windows::core::{HSTRING, w};
use alfred_domain::WindowRef;

use super::coming::handler;
use super::{exe_file, foreground_root};
use crate::how_to_open::{ASKS, Way, way};

/// Вопрос Windows встаёт вперёд раньше любой программы; дольше ждать нечего.
const LONGEST: Duration = Duration::from_millis(900);
const STEP: Duration = Duration::from_millis(25);

/// Путь для этого файла.
pub(crate) fn way_for(path: &Path) -> Way {
    let Some(kind) = path.extension().and_then(|e| e.to_str()) else {
        return Way::MayAsk;
    };
    let kind = format!(".{}", kind.to_lowercase());
    way(chosen(&kind), handler(&kind, false))
}

/// Выбирал ли хозяин программу для этого вида файлов сам.
fn chosen(kind: &str) -> bool {
    const KINDS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts";
    ["UserChoice", "UserChoiceLatest\\ProgId"].iter().any(|at| {
        let key = HSTRING::from(format!("{KINDS}\\{kind}\\{at}"));
        // SAFETY: строки живут до конца вызова, буфер не просим: нужен только ответ, есть ли запись.
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                w!("ProgId"),
                RRF_RT_REG_SZ,
                None,
                None,
                None,
            )
        };
        found == ERROR_SUCCESS
    })
}

/// Запустить `program` с этим файлом. `false`: не запустилась.
pub(crate) fn start_with(program: &str, path: &Path) -> bool {
    // Работающая программа забирает файл себе, а запущенный для этого процесс сразу кончается.
    let mut cmd = Command::new(program);
    // Ключи Альфреда чужой программе не достаются.
    alfred_env::scrub_all_secrets(&mut cmd);
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// Что стояло впереди до открытия.
#[derive(Debug)]
pub(crate) struct Question(Option<WindowRef>);

impl Question {
    pub(crate) fn before() -> Self {
        Self(foreground_root())
    }

    /// Встал ли вместо файла вопрос «чем открыть». Заголовка у этого окна нет, узнаётся по программе.
    pub(crate) fn came(&self) -> bool {
        let began = Instant::now();
        while began.elapsed() < LONGEST {
            let front = foreground_root().filter(|w| Some(*w) != self.0);
            if let Some(front) = front {
                return exe_file(front.pid).as_deref() == Some(ASKS);
            }
            std::thread::sleep(STEP);
        }
        false
    }
}
