//! `alfred --learn-excel МИНУТ`: экзамен, учёба и снова экзамен в своём скрытом Excel. Делает
//! мозг по подписке, верный итог считает код. Книга опытов своя, память хозяина не трогается.

use std::process::ExitCode;

use crate::setup::out::print_line;

/// Зерна отложенных заданий: учёба их не видит.
#[cfg(all(windows, feature = "brain"))]
const HELD_OUT: [u64; 2] = [1_000_003, 1_000_033];
/// Виды заданий экзамена (по двадцать четыре задания на экзамен).
#[cfg(all(windows, feature = "brain"))]
const EXAM: [u64; 12] = [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
/// Больше обращений к мозгу за прогон не делаем.
#[cfg(all(windows, feature = "brain"))]
const ASKS: u32 = 110;
/// Дольше ответа мозга не ждём: у скрытого Excel свой срок.
#[cfg(all(windows, feature = "brain"))]
const ANSWER: std::time::Duration = std::time::Duration::from_secs(45);

/// Столько сорвавшихся запусков своего Excel не кончают прогон.
#[cfg(all(windows, feature = "brain"))]
const STUMBLES: u32 = 3;
/// Пауза после сбоя: прежний процесс ещё выходит.
#[cfg(all(windows, feature = "brain"))]
const AFTER_STUMBLE: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(all(windows, feature = "brain"))]
pub(crate) fn run(minutes: u64, keep: bool) -> ExitCode {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    // Только подписка: платный ключ и облака в учебный прогон не входят.
    crate::commands::draw::set_order(vec![crate::mind::config::Backend::Claude]);
    let until = Instant::now() + Duration::from_secs(minutes.saturating_mul(60));
    // Книга опытов всегда пустая и только в памяти: рост честный, память хозяина не тронута.
    let store = Arc::new(Mutex::new(crate::commands::excel_memory::Store::open(None)));
    let mut pupil = Pupil {
        store,
        until,
        asks: 0,
        stumbles: 0,
        excel: None,
        wrong_alone: 0,
        learning: false,
        proofs: Vec::new(),
        short: false,
    };
    let exam = |pupil: &mut Pupil, title: &str| -> Result<String, &'static str> {
        let (mut all, mut right, mut alone) = (0, 0, 0);
        let (started, asked) = (Instant::now(), pupil.asks);
        pupil.learning = false;
        for seed in HELD_OUT {
            for kind in EXAM {
                let Some(sat) = pupil.sit(kind, seed)? else {
                    break;
                };
                all += 1;
                right += u32::from(sat.wrong.is_none());
                alone += u32::from(sat.alone);
            }
        }
        pupil.short |= usize::try_from(all).unwrap_or(0) < HELD_OUT.len() * EXAM.len();
        let line = format!(
            "{title}: верно {right} из {all}, без мозга {alone}, {} с, мозг звали {} раз",
            started.elapsed().as_secs(),
            pupil.asks - asked
        );
        let _ = print_line(&line);
        Ok(line)
    };
    let mut lines = Vec::new();
    let done = exam(&mut pupil, "до учёбы").and_then(|before| {
        lines.push(before);
        // Учёба: каждый вид, пока приём не выйдет на двух разных таблицах или не кончатся силы.
        pupil.learning = true;
        for kind in EXAM {
            pupil.proofs.push(Vec::new());
            let mut proven = false;
            for seed in 1..=4 {
                let Some(sat) = pupil.sit(kind, seed)? else {
                    break;
                };
                if sat.mastered {
                    proven = true;
                    break;
                }
            }
            // Не доказанное на двух таблицах дальше учёбы не идёт.
            if !proven {
                pupil.proofs.pop();
            }
        }
        lines.push(exam(&mut pupil, "после учёбы")?);
        Ok(())
    });
    let done = done.and(pupil.leave());
    let _ = print_line("итог:");
    for line in &lines {
        let _ = print_line(line);
    }
    let _ = print_line(&format!(
        "неверных повторов без мозга: {}, всего обращений к мозгу: {}",
        pupil.wrong_alone, pupil.asks
    ));
    // В рабочую книгу только после целого прогона без единого неверного повтора.
    if keep {
        if done.is_ok() && lines.len() == 2 && !pupil.short && pupil.wrong_alone == 0 {
            let moved = crate::commands::excel_memory::adopt(&pupil.proofs);
            let _ = print_line(&format!("перенесено в рабочую память: {moved} видов"));
        } else {
            let _ = print_line("в рабочую память ничего не перенесено");
        }
    }
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            let _ = print_line(why);
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(windows, feature = "brain"))]
struct Pupil {
    store: std::sync::Arc<std::sync::Mutex<crate::commands::excel_memory::Store>>,
    until: std::time::Instant,
    asks: u32,
    /// Сколько раз сорвался сам Excel.
    stumbles: u32,
    /// Свой скрытый Excel, один на весь прогон: запуск и выход дольше самого дела.
    excel: Option<alfred_windows::OfficeLessons>,
    /// Неверные повторы без мозга: важнее скорости.
    wrong_alone: u32,
    /// Идёт учёба: только тогда книга меняется.
    learning: bool,
    /// Какой-то экзамен прошли не целиком: переносить нечего.
    short: bool,
    /// Удачные задания учёбы по видам: из них собирается рабочая книга.
    proofs: Vec<Vec<crate::commands::excel_memory::Proof>>,
}

/// Чем кончилось задание.
#[cfg(all(windows, feature = "brain"))]
struct Sat {
    /// Что не так; `None` — верно.
    wrong: Option<String>,
    /// Сделано по приёму, без мозга.
    alone: bool,
    mastered: bool,
}

#[cfg(all(windows, feature = "brain"))]
impl Pupil {
    /// Одно задание. Excel сорвался до решения (не запустился, прежний ещё выходит): то же задание
    /// заново, а выученное в этом прогоне не пропадает.
    fn sit(&mut self, kind: u64, seed: u64) -> Result<Option<Sat>, &'static str> {
        loop {
            match self.once(kind, seed) {
                Err(why) if self.stumbles < STUMBLES && std::time::Instant::now() < self.until => {
                    self.stumbles += 1;
                    let _ = print_line(&format!("{why}; пробую задание заново"));
                    std::thread::sleep(AFTER_STUMBLE);
                }
                done => return done,
            }
        }
    }

    /// Закрыть учебный Excel. Закрытый не сам это предупреждение, а не сбой.
    fn leave(&mut self) -> Result<(), &'static str> {
        let Some(excel) = self.excel.take() else {
            return Ok(());
        };
        let (done, note) = excel.close();
        if let Some(note) = note {
            let _ = print_line(note);
        }
        done
    }

    /// Одно исполнение: сперва приём, без него мозг. Верное дело мозга учит, неверный приём
    /// забывается. `None` — время или обращения вышли.
    // Одно задание от запуска до строки отчёта: части читаются только вместе.
    #[allow(clippy::too_many_lines)]
    fn once(&mut self, kind: u64, seed: u64) -> Result<Option<Sat>, &'static str> {
        use std::sync::atomic::Ordering;
        use std::sync::{Arc, Mutex, PoisonError};
        use std::time::{Duration, Instant};

        use crate::commands::excel_memory::{After, table, teach};

        use alfred_office::App;
        use alfred_office::bench::lessons::{Lesson, task};

        let until = self.until;
        if Instant::now() >= until || self.asks >= ASKS {
            return Ok(None);
        }
        let task = task(kind, seed);
        let name = task.name().to_owned();
        let request = task.request.clone();
        let system = alfred_plan::office_system(App::Excel.title());
        // Что увидел и ответил решающий: карта, ответ, был ли это приём.
        let answer = Arc::new(Mutex::new(None::<(String, String, After)>));
        let (store, kept, words) = (
            Arc::clone(&self.store),
            Arc::clone(&answer),
            request.clone(),
        );
        let times = Arc::new(Mutex::new(None));
        let clock = Arc::clone(&times);
        let solve = Arc::new(move |map: &str| {
            let called = Instant::now();
            let known = table(map).and_then(|table| {
                let store = store.lock().unwrap_or_else(PoisonError::into_inner);
                store.book.recall(&words, &table)
            });
            let after = if known.is_some() {
                After::Replayed
            } else {
                After::Fresh
            };
            let reply = known.or_else(|| {
                let mut user = alfred_plan::office_user(&words, None);
                user.push('\n');
                user.push_str(map);
                let asked = Instant::now();
                let cancel = move || Instant::now() >= until || asked.elapsed() >= ANSWER;
                crate::commands::draw::ask_brain_stream(&system, &user, &cancel, &mut |_| {})
            })?;
            *kept.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((map.to_owned(), reply.clone(), after));
            *clock.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((called, called.elapsed()));
            Some(reply)
        });
        let started = Instant::now();
        let lesson = Lesson::new(task, solve);
        let spent = lesson.spent();
        let excel = match self.excel.take() {
            Some(excel) => excel,
            None => alfred_windows::OfficeLessons::open()?,
        };
        let sat = excel.sit(lesson);
        self.excel = Some(excel);
        let ready = started.elapsed().as_secs_f32();
        // Ответа нет: этот Excel кончился, следующему заданию нужен новый.
        let ran = match &sat {
            Some(_) => Ok(()),
            None => self.leave().and(Err("учебный Excel не ответил")),
        };
        let right = sat.as_ref().is_some_and(|o| o.wrong.is_empty());
        let wrong = sat.filter(|_| !right).map_or(String::new(), |o| o.line());
        let (mut alone, mut mastered, mut how) = (false, false, "мозг");
        let answer = answer.lock().unwrap_or_else(PoisonError::into_inner).take();
        // Excel сорвался уже на решении: заново нельзя, иначе неверный повтор спрятался бы.
        if ran.is_err() && answer.is_some() {
            self.stumbles = STUMBLES;
        }
        ran?;
        if let Some((map, reply, after)) = answer {
            alone = matches!(after, After::Replayed);
            how = match after {
                After::Replayed => "приём",
                After::Fresh => "мозг",
            };
            self.asks += u32::from(!alone);
            if let Some(table) = table(&map).filter(|_| self.learning) {
                let mut store = self.store.lock().unwrap_or_else(PoisonError::into_inner);
                if right {
                    teach(&mut store.book, &request, &table, &reply, &after);
                } else if alone {
                    store.book.failed(&request, &table);
                }
                mastered = store.book.mastered(&request, &table);
                if right && let Some(proofs) = self.proofs.last_mut() {
                    proofs.push((request.clone(), table, reply, after));
                }
            }
        }
        // Раздельно: запуск своего Excel (только в первый раз) и таблица, ответ мозга и само дело.
        let (launch, brain) = times.lock().unwrap_or_else(PoisonError::into_inner).map_or(
            (0.0, 0.0),
            |(asked, brain): (Instant, Duration)| {
                (
                    asked.saturating_duration_since(started).as_secs_f32(),
                    brain.as_secs_f32(),
                )
            },
        );
        let ops = spent.load(Ordering::Relaxed);
        let detail = format!(
            "{how} | дело {ops} мс, мозг {brain:.1} с, подготовка {launch:.1} с, до готового дела {ready:.1} с"
        );
        let _ = print_line(&if right {
            format!("верно   | {name} | {detail}")
        } else {
            format!("НЕВЕРНО | {name} | {detail} | {wrong}")
        });
        self.wrong_alone += u32::from(alone && !right);
        Ok(Some(Sat {
            wrong: (!right).then_some(wrong),
            alone,
            mastered,
        }))
    }
}

#[cfg(not(all(windows, feature = "brain")))]
pub(crate) fn run(_minutes: u64, _keep: bool) -> ExitCode {
    let _ = print_line("только в Windows и с мозгом");
    ExitCode::FAILURE
}
