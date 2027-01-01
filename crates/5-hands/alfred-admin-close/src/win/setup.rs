//! Поставить и убрать. Делает только хозяин, двойным щелчком по .cmd, с одним окном Windows
//! «Разрешить?». Меняются ровно две вещи: папка в Program Files и задача планировщика.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::{EXE, TASK, client, sys};
use crate::protocol::{Answer, Ask};

/// Что сделать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deed {
    /// Поставить или обновить.
    Install,
    /// Убрать.
    Remove,
}

impl Deed {
    /// Ключ той же программы, запущенной уже с правами администратора.
    const fn key(self) -> &'static str {
        match self {
            Self::Install => "--install-as-admin",
            Self::Remove => "--remove-as-admin",
        }
    }
}

/// Коды второй половины.
const DONE: u32 = 0;
const FAILED: u32 = 1;
/// В окне «Разрешить?» ввели пароль другой учётной записи.
const OTHER_USER: u32 = 2;
/// Окно `CREATE_NO_WINDOW`.
const NO_WINDOW: u32 = 0x0800_0000;
/// Сколько раз по 200 мс пробовать файл, который ещё держит остановленный помощник.
const TRIES: u32 = 40;

/// Первая половина: спросить права и сказать хозяину, чем кончилось.
pub fn ask_owner(deed: Deed) {
    let code = std::env::current_exe().ok().and_then(|exe| {
        let sid = sys::my_sid()?;
        sys::run_as_admin(&exe, &format!("{} {sid}", deed.key()))
    });
    let (text, good) = match (deed, code) {
        (Deed::Install, Some(DONE)) => (
            "Готово. Теперь Альфред может закрывать окна программ, запущенных от администратора, \
             например диспетчер задач. Системные программы и защиту он не трогает.\n\nПередумаешь: \
             запусти «Больше не давать Альфреду закрывать окна администратора».",
            true,
        ),
        (Deed::Remove, Some(DONE)) => ("Готово. Помощника на компьютере больше нет.", true),
        (_, Some(OTHER_USER)) => (
            "Не поставил: в окне Windows подтвердила другая учётная запись. Помощник работает, \
             только если у твоей учётной записи есть права администратора.",
            false,
        ),
        (Deed::Install, None) => (
            "Windows не получила разрешения, поэтому ничего не изменилось.",
            false,
        ),
        (Deed::Remove, None) => (
            "Windows не получила разрешения, поэтому помощник остался.",
            false,
        ),
        (Deed::Install, Some(_)) => (
            "Не получилось, лишнего на компьютере не осталось. Попробуй ещё раз.",
            false,
        ),
        (Deed::Remove, Some(_)) => (
            "Убрал не всё. Перезагрузи компьютер и запусти этот файл ещё раз.",
            false,
        ),
    };
    sys::tell(text, good);
}

/// Вторая половина, уже с правами администратора. `owner`: SID того, кто щёлкнул. Возврат: код.
#[must_use]
pub fn as_admin(deed: Deed, owner: &str) -> u32 {
    if !sys::am_elevated() {
        return FAILED;
    }
    if sys::my_sid().as_deref() != Some(owner) {
        return OTHER_USER;
    }
    match deed {
        Deed::Install if install(owner).is_ok() => DONE,
        Deed::Install => {
            let _ = remove();
            FAILED
        }
        Deed::Remove if remove().is_ok() => DONE,
        Deed::Remove => FAILED,
    }
}

fn install(sid: &str) -> io::Result<()> {
    remove()?;
    let home = super::home().ok_or(io::ErrorKind::NotFound)?;
    // Именно `create_dir`: чужая папка под этим именем означала бы, что `remove` не убрал всё.
    fs::create_dir(&home)?;
    let exe = home.join(EXE);
    fs::copy(std::env::current_exe()?, &exe)?;
    let plan = home.join("task.xml");
    let xml: Vec<u8> = std::iter::once(0xFEFF)
        .chain(task(sid, &exe).encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(&plan, xml)?;
    let plan_path = plan.to_str().ok_or(io::ErrorKind::InvalidData)?;
    let made = schtasks(&["/create", "/tn", TASK, "/xml", plan_path, "/f"])
        && schtasks(&["/run", "/tn", TASK]);
    fs::remove_file(&plan)?;
    if made && answers() {
        Ok(())
    } else {
        Err(io::ErrorKind::Other.into())
    }
}

/// Отвечает ли поставленный помощник. Установщик не Альфред, поэтому верный ответ это отказ.
fn answers() -> bool {
    (0..TRIES).any(|_| {
        let told = client::ask(Ask::Close { hwnd: 5 });
        if told.is_none() {
            std::thread::sleep(Duration::from_millis(200));
        }
        told == Some(Answer::Denied)
    })
}

fn remove() -> io::Result<()> {
    // Задачи может и не быть: ответ важен только через файлы.
    schtasks(&["/end", "/tn", TASK]);
    let gone = !schtasks(&["/query", "/tn", TASK]) || schtasks(&["/delete", "/tn", TASK, "/f"]);
    let home = super::home().ok_or(io::ErrorKind::NotFound)?;
    let mut left = TRIES;
    loop {
        match fs::remove_dir_all(&home) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) if left == 0 => return Err(e),
            Err(_) => {
                left -= 1;
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    if gone {
        Ok(())
    } else {
        Err(io::ErrorKind::Other.into())
    }
}

fn schtasks(args: &[&str]) -> bool {
    let Some(system) = sys::system_dir() else {
        return false;
    };
    Command::new(system.join("schtasks.exe"))
        .args(args)
        .current_dir(system)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

/// Задача: при входе этого пользователя, его же правами администратора, в его сеансе.
fn task(sid: &str, exe: &Path) -> String {
    let exe = exe
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Альфред: закрыть окно программы, запущенной от администратора. Ничего другого не умеет.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Owner">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Owner">
    <Exec><Command>{exe}</Command><Arguments>--serve</Arguments></Exec>
  </Actions>
</Task>
"#
    )
}
