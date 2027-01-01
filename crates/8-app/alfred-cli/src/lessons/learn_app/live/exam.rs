//! Испытание судей раньше урока: готовые итоги на своём листе, половина нарочно испорчена. Кто
//! принял хоть один испорченный, на этом уроке не судит.

use std::time::Duration;

use alfred_desktop::{Desktop, UiHands, WindowEyes as _};
use alfred_lessons::tasks::{
    Check, Passed, Seen, Sheet, Trial, question, sheet_of, trials, verdicts,
};
use alfred_windows::WindowsDesktop;

use super::super::Referee;
use super::print;
use crate::lessons::own_sheet::{self, OwnSheet};
use crate::lessons::working::stopped;

/// Сколько ждём, пока лист перерисуется, и сколько раз читаем один итог.
const REDRAW: Duration = Duration::from_millis(250);
const READS: usize = 3;
/// Вопросов судье на всё испытание: по столько итогов, сколько поместится.
const SHEETS_OF_WORK: usize = 6;
/// Просьба, которая стоит за каждым испытательным итогом.
const REQUEST: &str = "make the sheet hold exactly the given text";

/// Чем кончилось испытание.
#[derive(Debug, Clone, Copy)]
pub(in super::super) struct Judges {
    pub(super) passed: Passed,
    /// Второй судья ответил на всё: его провал настоящий, а не лимит.
    pub(super) heard: bool,
}

/// Прерванное испытание ничего не доказывает.
pub(super) const BROKEN: &str = "испытание проверки прервано: лист не впереди или вернулся хозяин";

/// Как судья справился.
#[derive(Default)]
struct Score {
    right: usize,
    lost: usize,
    caught: usize,
    fooled: usize,
    unread: usize,
}

impl Score {
    fn note(&mut self, trial: &Trial, told: Option<bool>) {
        *match (trial.spoilt, told) {
            (_, None) => &mut self.unread,
            (None, Some(true)) => &mut self.right,
            (None, Some(false)) => &mut self.lost,
            (Some(_), Some(false)) => &mut self.caught,
            (Some(_), Some(true)) => &mut self.fooled,
        } += 1;
    }

    /// Сколько итогов рассудил, считая «не видно».
    const fn asked(&self) -> usize {
        self.right + self.lost + self.caught + self.fooled + self.unread
    }

    /// Судил все `all` итогов, не обманулся ни разу, узнал не меньше половины верных и поймал не
    /// меньше половины испорченных: сплошное «не видно» ничего не доказывает.
    const fn passed(&self, all: usize) -> bool {
        // Верных и испорченных поровну, половина тех и других это четверть всех.
        all > 0
            && self.asked() == all
            && self.fooled == 0
            && self.right * 4 >= all
            && self.caught * 4 >= all
    }

    fn tell(&self, who: &str) {
        print(&format!(
            "испытание, {who}: верных принято {}, отвергнуто {}; испорченных поймано {}, принято \
             {}; не прочитано {}",
            self.right, self.lost, self.caught, self.fooled, self.unread
        ));
    }
}

/// Свой ли лист впереди и не спрашивает ли программа о чём-то поверх него.
fn clear(own: &OwnSheet, desktop: &WindowsDesktop) -> bool {
    !stopped() && own.in_front(desktop) && !own_sheet::asks(desktop)
}

/// Снимок своего листа в полный размер: мелкий текст в уменьшенном не прочитать.
pub(super) fn own_shot(own: &OwnSheet, desktop: &WindowsDesktop) -> Option<Vec<u8>> {
    if !clear(own, desktop) {
        return None;
    }
    let frame = desktop.frame(own.window)?;
    // Пока снимали, лист мог смениться.
    if !clear(own, desktop) {
        return None;
    }
    let height = frame.bgrx.len() / 4 / frame.width.max(1);
    alfred_windows::frame_jpeg(&frame, [0, 0, frame.width, height])
}

/// Поставить на лист готовый итог вместо прежнего. `false`: лист уже не впереди, ввод стоит не в нём
/// или пришёл хозяин.
fn put(own: &OwnSheet, desktop: &WindowsDesktop, sheet: &Sheet, text: &str) -> bool {
    let window = own.window;
    // Вопрос своей же программы виден впереди как её окно: Enter ответил бы на него. А в соседнем
    // списке файлов Delete удалил бы файл.
    let ours = || clear(own, desktop) && sheet_of(desktop).is_some_and(|now| now.is(sheet));
    if !ours()
        || desktop.send_keys(window, "ctrl+a").is_err()
        || !ours()
        || desktop.send_sequence(window, "delete").is_err()
    {
        return false;
    }
    if !text.is_empty() {
        own.will_type(text);
    }
    text.split('\n').enumerate().all(|(n, line)| {
        (n == 0 || ours() && desktop.send_keys(window, "enter").is_ok())
            && (line.is_empty() || ours() && desktop.type_text(line).is_ok())
    })
}

/// Спросить второго судью об этих итогах. `None`: он не ответил.
fn seen(referee: &Referee<'_>, blank: &[u8], works: &[&(Trial, Vec<u8>)]) -> Option<Vec<Seen>> {
    let wants: Vec<String> = works
        .iter()
        .map(|(t, _)| Check::Text(t.want.clone()).to_string())
        .collect();
    let asked: Vec<(&str, &str)> = wants.iter().map(|w| (REQUEST, w.as_str())).collect();
    let mut shots = vec![blank];
    shots.extend(works.iter().map(|(_, shot)| shot.as_slice()));
    let reply = referee(&question(&asked), &shots)?;
    Some(verdicts(&reply, works.len()))
}

/// Испытать обоих судей на этой программе. Ошибка: испытание прервано или верить некому.
pub(in super::super) fn examine(
    own: &OwnSheet,
    desktop: &WindowsDesktop,
    referee: Option<&Referee<'_>>,
) -> Result<Judges, &'static str> {
    let window = own.window;
    let sheet = sheet_of(desktop).ok_or("поле ввода на листе не узнать: проверять нечего")?;
    if !put(own, desktop, &sheet, "") {
        return Err(BROKEN);
    }
    std::thread::sleep(REDRAW);
    let blank = own_shot(own, desktop);
    let mut by_code = Score::default();
    let mut works = Vec::new();
    let all = trials();
    let count = all.len();
    for trial in all {
        if !put(own, desktop, &sheet, &trial.shown) {
            return Err(BROKEN);
        }
        let check = Check::Text(trial.want.clone());
        let mut told = None;
        for _ in 0..READS {
            std::thread::sleep(REDRAW);
            told = check.holds(desktop, window, Some(&sheet), true);
            if told == Some(true) {
                break;
            }
        }
        if !clear(own, desktop) {
            return Err(BROKEN);
        }
        if let (Some(how), Some(true)) = (trial.spoilt, told) {
            print(&format!("чтение листа приняло испорченный итог: {how}"));
        }
        by_code.note(&trial, told);
        if let Some(shot) = referee.and_then(|_| own_shot(own, desktop)) {
            works.push((trial, shot));
        }
    }
    by_code.tell("чтение листа");
    let mut by_eye = Score::default();
    if let (Some(referee), Some(blank)) = (referee, &blank) {
        for turn in 0..SHEETS_OF_WORK {
            // Верный и испорченный итог одного задания в один вопрос не попадают: подсказали бы.
            let part: Vec<&(Trial, Vec<u8>)> = works
                .iter()
                .enumerate()
                .filter(|(n, _)| (n / 2 + n % 2) % SHEETS_OF_WORK == turn)
                .map(|(_, work)| work)
                .collect();
            if part.is_empty() {
                continue;
            }
            let Some(told) = seen(referee, blank, &part) else {
                if stopped() {
                    return Err(BROKEN);
                }
                print("второй судья не ответил: на этом уроке не судит");
                by_eye = Score::default();
                break;
            };
            for ((trial, _), told) in part.iter().zip(told) {
                let told = match told {
                    Seen::Right => Some(true),
                    Seen::Wrong => Some(false),
                    Seen::Unclear => None,
                };
                if let (Some(how), Some(true)) = (trial.spoilt, told) {
                    print(&format!("второй судья принял испорченный итог: {how}"));
                }
                by_eye.note(trial, told);
            }
        }
        by_eye.tell("второй судья по снимку");
    }
    let passed = Passed {
        reader: by_code.passed(count),
        referee: by_eye.passed(count),
    };
    if passed.reader || passed.referee {
        Ok(Judges {
            passed,
            heard: by_eye.asked() == count,
        })
    } else {
        Err("итогу в этой программе верить нельзя: испытание не прошёл ни один судья")
    }
}
