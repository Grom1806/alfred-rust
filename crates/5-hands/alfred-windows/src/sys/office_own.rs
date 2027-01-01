//! Свой скрытый Excel, Word или `PowerPoint` для проверки (`alfred --office-check`): новый процесс, без окон,
//! макросов и ссылок; открытая у хозяина программа не используется и не трогается. Силой гасится
//! только свой.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, channel};
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, TRUE, WAIT_OBJECT_0};
use ::windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};
use ::windows::core::BOOL;
use alfred_office::bench::{Outcome, Own, Suite};
use alfred_office::{App, Com, Val};

/// Общий срок прогона: после него новое не начинается, программа закрывается как обычно. У Word
/// в нём и длинные документы.
fn limit(suite: &Suite) -> Duration {
    Duration::from_secs(match suite.app() {
        // Трудное задание: три ответа мозга подряд.
        App::Excel if suite.long() => 300,
        App::Word | App::PowerPoint => 180,
        App::Excel => 60,
    })
}
/// Не вернул управление и через столько после срока: завис.
const HANG: Duration = Duration::from_secs(15);

fn running(kind: App) -> Vec<u32> {
    let exe = match kind {
        App::Word => "winword.exe",
        App::PowerPoint => "powerpnt.exe",
        App::Excel => "excel.exe",
    };
    super::process::pids_of(&[exe.to_owned()], None)
}

/// Есть ли у процесса хоть одно видимое окно: у каждой книги и документа оно своё.
fn on_screen(pid: u32) -> bool {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` указывает на пару (номер, найдено), живущую во всё время перечисления.
        unsafe {
            let found = &mut *(found.0 as *mut (u32, bool));
            let mut owner = 0;
            GetWindowThreadProcessId(window, Some(&raw mut owner));
            found.1 |= owner == found.0 && IsWindowVisible(window).as_bool();
        }
        TRUE
    }
    let mut found = (pid, false);
    let at = std::ptr::from_mut(&mut found) as isize;
    // SAFETY: колбэк ждёт именно эту пару; она жива до конца вызова.
    let seen = unsafe { EnumWindows(Some(look), LPARAM(at)) };
    // Не смогли посмотреть — считаем, что окно есть.
    seen.is_err() || found.1
}

/// Дескриптор своего процесса. Пока он открыт, номер не достанется другому: гасится ровно тот,
/// кого мы запустили.
struct Child(HANDLE, u32);

impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: дескриптор от `OpenProcess`, закрывается один раз.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Child {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: права только ждать и завершить; дескриптор сразу в RAII.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) }
            .ok()
            .map(|handle| Self(handle, pid))
    }

    fn gone(&self, ms: u32) -> bool {
        // SAFETY: дескриптор жив, пока жив `self`.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }

    /// Завершить, только если на экране у него ничего нет: там могла бы быть книга хозяина.
    fn kill(&self) -> bool {
        if on_screen(self.1) {
            return false;
        }
        // SAFETY: у дескриптора есть право завершить.
        unsafe { TerminateProcess(self.0, 1) }.is_ok()
    }
}

/// Прогнать записи; строки отчёта уходят в `say` по мере готовности.
pub(crate) fn run(suite: &Suite, say: &mut dyn FnMut(&str)) -> Result<(), &'static str> {
    if !running(suite.app()).is_empty() {
        return Err("программа уже открыта: ничего не делал");
    }
    let mut late = None;
    let done = super::office::with_com(|com| {
        let mut all = |own: &Own<'_, _>, _: &dyn Fn(Duration)| {
            for i in 0..suite.len() {
                if own.expired() {
                    late = Some(suite.len() - i);
                    break;
                }
                if let Some(outcome) = suite.check(own, i) {
                    say(&outcome.line());
                }
                if !own.alone() {
                    break;
                }
            }
        };
        Ok(session(com, suite.app(), limit(suite), &mut all))
    })
    .unwrap_or((Err("нет связи с программами"), None));
    if let Some(left) = late {
        say(&format!("срок вышел: не запускались {left} записей"));
    }
    finish(done, say)
}

/// Чем кончился сеанс своей программы: итог и что ещё сказать хозяину.
type Ended = (Result<(), &'static str>, Option<&'static str>);

fn finish((done, note): Ended, say: &mut dyn FnMut(&str)) -> Result<(), &'static str> {
    if let Some(note) = note {
        say(note);
    }
    done
}

/// Задание и куда вернуть его итог.
pub(crate) type Asked = (Suite, SyncSender<Outcome>);

/// Одна своя программа на много заданий: запуск и выход дольше самого дела. Кончается, когда
/// отправитель закрыт или программа перестала быть только нашей; тогда задание остаётся без ответа.
pub(crate) fn serve(kind: App, asked: &Receiver<Asked>) -> Ended {
    if !running(kind).is_empty() {
        return (Err("программа уже открыта: ничего не делал"), None);
    }
    super::office::with_com(|com| {
        let mut work = |own: &Own<'_, _>, renew: &dyn Fn(Duration)| {
            while let Ok((suite, reply)) = asked.recv() {
                renew(limit(&suite));
                let outcome = suite.check(own, 0);
                if !own.alone() {
                    break;
                }
                if let Some(outcome) = outcome {
                    let _ = reply.send(outcome);
                }
            }
        };
        Ok(session(com, kind, HANG, &mut work))
    })
    .unwrap_or((Err("нет связи с программами"), None))
}

/// Сколько ждать, пока только что запущенный `PowerPoint` станет распознаваем.
const SETTLE: Duration = Duration::from_secs(10);

/// Процесс только что запущенной программы. Ошибка — он не один или не наш: его не трогают.
fn own_pid<C: Com>(com: &C, kind: App, app: &C::Obj) -> Result<u32, &'static str> {
    if kind == App::PowerPoint {
        // Скрытый, он отвечает не сразу: спрашиваем, пока не станет ясно.
        let until = Instant::now() + SETTLE;
        loop {
            let seen = powerpoint_pid(com, app);
            if seen.is_ok() || Instant::now() >= until {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let [pid] = running(kind)[..] else {
        return Err("процесс не один");
    };
    if kind == App::Word {
        // Окна без документа у Word нет. Запущенного хозяином выдаёт сама программа.
        let owners = com.call(app, "UserControl", &[]);
        return matches!(owners, Ok(Val::Bool(false)))
            .then_some(pid)
            .ok_or("программа в руках хозяина");
    }
    match com.call(app, "Hwnd", &[]) {
        Ok(Val::Int(window)) if window_owner(window) == pid => Ok(pid),
        _ => Err("окно не от нового процесса"),
    }
}

/// `PowerPoint` один на всех: «запуск» мог вернуть только что открытый хозяином. Свой — новый
/// процесс, один, без презентаций и без окон на экране. Номера окна у скрытого может не быть
/// совсем, поэтому отказ даёт только окно другого процесса.
fn powerpoint_pid<C: Com>(com: &C, app: &C::Obj) -> Result<u32, &'static str> {
    let [pid] = running(App::PowerPoint)[..] else {
        return Err("процесс PowerPoint не один или ещё не виден");
    };
    let decks = match com.call(app, "Presentations", &[]) {
        Ok(Val::Obj(all)) => com.call(&all, "Count", &[]),
        _ => return Err("список презентаций не прочитан"),
    };
    if !matches!(decks, Ok(Val::Int(0))) {
        return Err("в PowerPoint уже есть презентация");
    }
    if on_screen(pid) {
        return Err("у PowerPoint есть окно на экране");
    }
    match com.call(app, "Hwnd", &[]) {
        Ok(Val::Int(window)) if ![0, pid].contains(&window_owner(window)) => {
            Err("окно PowerPoint принадлежит другому процессу")
        }
        _ => Ok(pid),
    }
}

/// Номер процесса окна; неверное окно даёт ноль.
fn window_owner(window: i32) -> u32 {
    let mut owner = 0;
    let hwnd = HWND(window as isize as *mut core::ffi::c_void);
    // SAFETY: только чтение номера процесса окна.
    let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut owner)) };
    owner
}

/// Настройки тихой работы своей программы; сохраняемых настроек хозяина среди них нет.
fn quiet<C: Com>(kind: App) -> Vec<(&'static str, Val<C::Obj>)> {
    // msoAutomationSecurityForceDisable = 3, wdAlertsNone = 0. Сохраняемых
    // настроек хозяина здесь нет.
    match kind {
        App::Word => vec![
            ("Visible", Val::Bool(false)),
            ("DisplayAlerts", Val::Int(0)),
            ("AutomationSecurity", Val::Int(3)),
        ],
        // Прятать `PowerPoint` нельзя: он и так невидим. ppAlertsNone = 1.
        App::PowerPoint => vec![
            ("DisplayAlerts", Val::Int(1)),
            ("AutomationSecurity", Val::Int(3)),
        ],
        App::Excel => vec![
            ("Visible", Val::Bool(false)),
            ("DisplayAlerts", Val::Bool(false)),
            ("EnableEvents", Val::Bool(false)),
            ("AutomationSecurity", Val::Int(3)),
        ],
    }
}

/// Показать программу хозяину: в ней появилось чужое.
fn give_back<C: Com>(com: &C, kind: App, app: &C::Obj) {
    if kind == App::PowerPoint {
        // msoTrue = -1, ppAlertsAll = 2.
        let _ = com.put(app, "Visible", &[], Val::Int(-1));
        let _ = com.put(app, "DisplayAlerts", &[], Val::Int(2));
    } else {
        for name in ["Visible", "DisplayAlerts", "EnableEvents", "UserControl"] {
            let _ = com.put(app, name, &[], Val::Bool(true));
        }
    }
}

/// Закрыть свою программу. Вопрос о сохранении возвращается, только когда файлов в ней нет: его
/// задаст лишь чужой, появившийся в этот самый миг.
/// `false` — не закрывал: программа отдана хозяину, и гасить её нельзя.
fn quit<C: Com>(com: &C, kind: App, app: &C::Obj) -> bool {
    let files = match kind {
        App::Word => "Documents",
        App::PowerPoint => "Presentations",
        App::Excel => "Workbooks",
    };
    let count = match com.call(app, files, &[]) {
        Ok(Val::Obj(files)) => com.call(&files, "Count", &[]).ok(),
        _ => None,
    };
    let empty = matches!(count, Some(Val::Int(0)));
    // `PowerPoint` один на всех: с чужой презентацией его не закрывают.
    if kind == App::PowerPoint && !empty {
        give_back(com, kind, app);
        return false;
    }
    if empty {
        // wdAlertsAll = -1, ppAlertsAll = 2.
        let on = match kind {
            App::Word => Val::Int(-1),
            App::PowerPoint => Val::Int(2),
            App::Excel => Val::Bool(true),
        };
        let _ = com.put(app, "DisplayAlerts", &[], on);
    }
    let _ = com.call(app, "Quit", &[]);
    true
}

/// Дело в своей программе и способ начать её срок заново, уже для следующего задания.
type Work<'w, C> = dyn FnMut(&Own<'_, C>, &dyn Fn(Duration)) + 'w;

/// Запустить свою программу, дать `work` поработать и закрыть её. Второй аргумент `work` начинает
/// срок заново: его зовут перед каждым заданием долгого сеанса.
fn session<C: Com>(com: &C, kind: App, term: Duration, work: &mut Work<'_, C>) -> Ended {
    let mut note = None;
    (held(com, kind, term, work, &mut note), note)
}

fn held<C: Com>(
    com: &C,
    kind: App,
    term: Duration,
    work: &mut Work<'_, C>,
    note: &mut Option<&'static str>,
) -> Result<(), &'static str> {
    let app = com
        .create(kind.prog_id())
        .map_err(|_| "программа не запустилась")?;
    let pid = own_pid(com, kind, &app).map_err(|why| {
        *note = Some(why);
        "запустилась не отдельная программа: ничего не делал и не закрывал, скрытый процесс мог \
         остаться"
    })?;
    let child = Child::open(pid).ok_or(
        "не получил доступ к своей программе: ничего не делал, скрытый процесс мог остаться",
    )?;
    for (name, value) in quiet::<C>(kind) {
        if com.put(&app, name, &[], value).is_err() {
            let _ = child.kill();
            return Err("не смог запустить программу тихо");
        }
    }
    let started = Instant::now();
    let excel_open = || !running(App::Excel).is_empty();
    let mut own = Own::new(com, kind, app.clone(), started + term);
    own.watch_excel(&excel_open);
    // Копии построенных таблиц (данные выдуманные) для просмотра глазами: папка названа зовущим.
    if let Some(folder) = std::env::var_os("ALFRED_CHECK_COPIES") {
        own.keep_copies(folder.into());
    }
    let clean = own.clean_flag();
    let (done, watch) = channel::<Duration>();
    let killed = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (watched, killed) = (Watched(&child), &killed);
        // Зависшая программа не вернёт управление: тогда гасится свой процесс, и только пока он
        // только наш и без окон.
        scope.spawn(move || {
            // Обёртка целиком: сама ссылка на дескриптор между потоками не ходит.
            let child = watched;
            let mut term = term;
            loop {
                match watch.recv_timeout(term + HANG) {
                    Ok(next) => term = next,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        if clean.load(Ordering::SeqCst) {
                            killed.store(child.0.kill(), Ordering::SeqCst);
                        }
                        break;
                    }
                }
            }
        });
        work(&own, &|term| {
            own.renew(Instant::now() + term);
            let _ = done.send(term);
        });
        // Закрытый канал отпускает сторожа.
        drop(done);
    });
    let ended = if killed.load(Ordering::SeqCst) {
        Some(
            "программа зависла: погасил свой скрытый процесс, при следующем запуске она может \
             спросить о восстановлении",
        )
    } else if child.gone(0) {
        Some("программа закрылась сама посреди проверки: прогон не закончен")
    } else {
        None
    };
    if let Some(why) = ended {
        alfred_office::forget();
        return Err(why);
    }
    // Последняя сверка прямо перед закрытием: хозяин мог открыть файл только что.
    if !own.alone() {
        give_back(com, kind, &app);
        *note = Some(own.why());
        return Err("скрытую программу не закрывал: оставил её хозяину");
    }
    if kind == App::Word
        && let Ok(Val::Obj(template)) = com.call(&app, "NormalTemplate", &[])
    {
        // Общий шаблон хозяина на выходе не переписывать и о нём не спрашивать.
        let _ = com.put(&template, "Saved", &[], Val::Bool(true));
    }
    if !quit(com, kind, &app) {
        alfred_office::forget();
        return Err("в программе оказалась чужая презентация: не закрывал, оставил её хозяину");
    }
    // Копия выдуманной книги для «верни» не остаётся.
    alfred_office::forget();
    drop(own);
    drop(app);
    if child.gone(10_000) {
        Ok(())
    } else if child.kill() && child.gone(10_000) {
        // Записи уже сверены: зависший выход не отменяет прогон.
        *note = Some(
            "предупреждение: программа не закрылась сама за 10 с, погасил свой скрытый процесс",
        );
        Ok(())
    } else {
        Err("программа не закрылась и показывает окно: не гасил")
    }
}

/// Дескриптор для потока сторожа.
struct Watched<'a>(&'a Child);

// SAFETY: дескриптор процесса — число ядра, завершать по нему можно из любого потока.
unsafe impl Send for Watched<'_> {}
