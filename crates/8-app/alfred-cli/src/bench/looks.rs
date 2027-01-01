//! Какая модель лучше сверяет сделанное с просьбой: `alfred --looks ФАЙЛ`.
//!
//! Готовые снимки окон с известной правдой показываются проверяющему, как в конце дела. Ничего на
//! экране не открывается. Модель задаёт `ALFRED_CHECK_MODEL`.
//!
//! Строки файла: `= картинка.jpg | ok или no | просьба` начинает случай, `- шаг` дописывает
//! исполненный шаг, прочие строки пропускаются. Картинки лежат рядом с файлом.

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use alfred_turn::{Looked, StepCheck as _};

use crate::mind::self_check::LiveCheck;
use crate::setup::out::print_line;

/// В живом деле процесс проверяющего поднят заранее: на его запуск даётся время.
const RAISE: Duration = Duration::from_millis(1500);

struct Case {
    picture: String,
    good: bool,
    task: String,
    steps: String,
}

fn read(text: &str) -> Vec<Case> {
    let mut cases: Vec<Case> = Vec::new();
    for line in text.lines() {
        if let Some(head) = line.strip_prefix("= ") {
            let mut parts = head.splitn(3, '|').map(str::trim);
            cases.push(Case {
                picture: parts.next().unwrap_or_default().to_owned(),
                good: parts.next() == Some("ok"),
                task: parts.next().unwrap_or_default().to_owned(),
                steps: String::new(),
            });
        } else if let Some(step) = line.strip_prefix("- ")
            && let Some(case) = cases.last_mut()
        {
            case.steps.push_str(step);
            case.steps.push('\n');
        }
    }
    cases
}

pub(crate) fn run(file: &str) -> ExitCode {
    let Ok(text) = std::fs::read_to_string(file) else {
        return print_line("looks: файл не прочитан");
    };
    let dir = Path::new(file).parent().unwrap_or(Path::new("."));
    let (mut right, mut all) = (0, 0);
    for case in read(text.trim_start_matches('\u{feff}')) {
        let Ok(jpeg) = std::fs::read(dir.join(&case.picture)) else {
            let _ = print_line(&format!("{}: картинки нет", case.picture));
            continue;
        };
        let mut check = LiveCheck::default();
        check.begin(&case.task);
        std::thread::sleep(RAISE);
        let looked = check.judge_picture(&jpeg, &case.task, &case.steps);
        check.end();
        let said = match &looked {
            Looked::Ok => "ok".to_owned(),
            Looked::Missing(lacks) => format!("missing: {lacks}"),
            Looked::Fix(fix) => format!("поправка: {fix}"),
            Looked::Blind => "не понял".to_owned(),
        };
        // «Не понял» в деле ничего не доказывает и не опровергает: ни там, ни тут не ответ.
        let hit = match looked {
            Looked::Ok => case.good,
            Looked::Missing(_) | Looked::Fix(_) => !case.good,
            Looked::Blind => false,
        };
        all += 1;
        right += usize::from(hit);
        let _ = print_line(&format!(
            "{} {}: {said}",
            if hit {
                "верно  "
            } else {
                "НЕВЕРНО"
            },
            case.picture
        ));
    }
    print_line(&format!("взгляды: верно {right} из {all}"))
}
