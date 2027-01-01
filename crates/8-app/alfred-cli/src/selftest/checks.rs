//! Проверки без `--real`: фраза за фразой через движок хода, итоги сверяются с настоящими
//! файлами, памятью и делами лаборатории.

use std::time::{Duration, Instant};

use alfred_domain::{ActionKind, TurnEvent};
use alfred_exec::FileHands;
use alfred_system::{Kind, SettingValue};
use alfred_tasks::{Schedule, SystemWall, TaskState, WallClock};
use alfred_turn::{CancelToken, TurnReply};

use super::Report;
use super::lab::{Lab, PAGE};

type Res = Result<(), String>;

/// Сколько ждём фонового исполнителя дел.
const WAIT: Duration = Duration::from_secs(8);

/// Фраза должна быть понята как нужное действие и исполнена без вопросов и без мозга.
fn turn(
    lab: &mut Lab,
    phrase: &str,
    want: impl Fn(&ActionKind) -> bool,
) -> Result<TurnReply, String> {
    let reply = lab.say(phrase);
    judge(reply, want)
}

/// Разбор итога хода: нужное намерение, один успешный итог, без вопросов и без мозга.
pub(super) fn judge(
    reply: TurnReply,
    want: impl Fn(&ActionKind) -> bool,
) -> Result<TurnReply, String> {
    if reply.needs_brain {
        return Err("фраза не разобрана кодом".into());
    }
    let understood = reply
        .events
        .iter()
        .any(|e| matches!(e, TurnEvent::Intent { kind, .. } if want(kind)));
    if !understood {
        let got: Vec<_> = reply
            .events
            .iter()
            .filter_map(|e| match e {
                TurnEvent::Intent { kind, .. } => Some(format!("{kind:?}")),
                _ => None,
            })
            .collect();
        return Err(format!("разобрано не то: {got:?}"));
    }
    if reply.pending_consent.is_some() {
        return Err("просит согласия".into());
    }
    let outcome = reply.events.iter().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    });
    match outcome {
        Some(o) if o.is_success() => Ok(reply),
        Some(o) => Err(format!("итог: {o:?}; ответ: {}", reply.text)),
        None => Err("итога нет".into()),
    }
}

fn contains(hay: &str, needle: &str) -> Res {
    if hay.contains(needle) {
        Ok(())
    } else {
        Err(format!("в ответе нет «{needle}»: {hay}"))
    }
}

fn require(cond: bool, why: &str) -> Res {
    if cond { Ok(()) } else { Err(why.to_owned()) }
}

/// Ждём сообщения исполнителя дел, пока не придёт то, что нужно; отдаём всё полученное.
fn wait_notice(lab: &Lab, want: impl Fn(&str) -> bool) -> Result<Vec<String>, String> {
    let end = Instant::now() + WAIT;
    let mut got = Vec::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match lab.notices.recv_timeout(left) {
            Ok(t) => {
                let hit = want(&t);
                got.push(t);
                if hit {
                    return Ok(got);
                }
            }
            Err(_) => break,
        }
    }
    Err("дело не сообщило вовремя".into())
}

/// Все проверки по порядку: окна, руки, настройки, сайты, файлы, память, дела, план.
pub(super) fn run(lab: &mut Lab, r: &mut Report) {
    apps(lab, r);
    settings(lab, r);
    web(lab, r);
    files(lab, r);
    memory(lab, r);
    tasks(lab, r);
    plan(lab, r);
}

fn apps(lab: &mut Lab, r: &mut Report) {
    r.check("открыть программу", || {
        let t = turn(lab, "открой блокнот", |k| {
            matches!(k, ActionKind::OpenApp { .. })
        })?;
        contains(&t.text, "Блокнот")
    });
    r.check("развернуть окно", || {
        turn(lab, "разверни блокнот", |k| {
            matches!(k, ActionKind::MaximizeApp { .. })
        })
        .map(drop)
    });
    r.check("вывести окно вперёд", || {
        turn(lab, "переключись на блокнот", |k| {
            matches!(k, ActionKind::FocusApp { .. })
        })
        .map(drop)
    });
    r.check("нажать кнопку", || {
        turn(lab, "нажми Сохранить", |k| {
            matches!(k, ActionKind::Press { .. })
        })?;
        require(!lab.ui.invoked().is_empty(), "кнопка не нажата")
    });
    r.check("напечатать текст", || {
        turn(lab, "напечатай привет мир", |k| {
            matches!(k, ActionKind::TypeText { .. })
        })?;
        require(
            lab.engine
                .executor()
                .desktop()
                .typed()
                .iter()
                .any(|t| &**t == "привет мир"),
            "текст не набран",
        )
    });
    r.check("пройти по меню", || {
        turn(lab, "открой меню Файл", |k| {
            matches!(k, ActionKind::MenuSelect { .. })
        })
        .map(drop)
    });
    r.check("свернуть окно", || {
        turn(lab, "сверни блокнот", |k| {
            matches!(k, ActionKind::MinimizeApp { .. })
        })
        .map(drop)
    });
    r.check("закрыть программу", || {
        turn(lab, "закрой блокнот", |k| {
            matches!(k, ActionKind::CloseApp { .. })
        })
        .map(drop)
    });
}

fn settings(lab: &mut Lab, r: &mut Report) {
    r.check("настройка: громкость", || {
        turn(lab, "громкость 30", |k| {
            matches!(k, ActionKind::SetSetting(_))
        })?;
        require(
            lab.settings.value(Kind::Volume) == Some(SettingValue::Percent(30)),
            "громкость не изменилась",
        )
    });
    r.check("настройка: тёмная тема", || {
        turn(lab, "включи тёмную тему", |k| {
            matches!(k, ActionKind::SetSetting(_))
        })
        .map(drop)
    });
    r.check("верни как было (настройка)", || {
        turn(lab, "верни как было", |k| {
            matches!(k, ActionKind::UndoLast)
        })?;
        // Откатилась самая свежая: тема. Громкость ещё 30.
        require(
            lab.settings.value(Kind::Volume) == Some(SettingValue::Percent(30)),
            "откатилось не то",
        )?;
        turn(lab, "верни как было", |k| {
            matches!(k, ActionKind::UndoLast)
        })?;
        require(
            lab.settings.value(Kind::Volume) == Some(SettingValue::Percent(50)),
            "громкость не вернулась",
        )
    });
}

fn web(lab: &mut Lab, r: &mut Report) {
    r.check("сайт по названию", || {
        turn(lab, "открой ютуб", |k| {
            matches!(k, ActionKind::OpenSite { .. })
        })
        .map(drop)?;
        require(
            lab.web
                .calls()
                .iter()
                .any(|c| c == "open https://www.youtube.com/"),
            "адрес не тот",
        )
    });
    r.check("поиск", || {
        turn(lab, "найди в гугле котов", |k| {
            matches!(k, ActionKind::WebSearch { .. })
        })
        .map(drop)?;
        require(
            lab.web.calls().iter().any(|c| c == "search google котов"),
            "запрос не тот",
        )
    });
    r.check("прочитать страницу", || {
        let t = turn(lab, "прочитай страницу", |k| {
            matches!(k, ActionKind::ReadPage)
        })?;
        require(
            t.page
                .as_ref()
                .is_some_and(|p| p.expose().starts_with("Пример страницы")),
            "изложения страницы нет",
        )?;
        // Чужой текст не попал в ответ и события.
        require(
            !t.text.contains(PAGE) && !format!("{:?}", t.events).contains("Пример страницы"),
            "текст страницы просочился",
        )
    });
    r.check("назад", || {
        turn(lab, "назад", |k| matches!(k, ActionKind::WebBack)).map(drop)
    });
    r.check("прокрутить", || {
        turn(lab, "пролистай вниз", |k| {
            matches!(k, ActionKind::WebScroll { .. })
        })
        .map(drop)
    });
    r.check("нажать текст на странице", || {
        turn(lab, "нажми на странице Войти", |k| {
            matches!(k, ActionKind::ClickText { .. })
        })
        .map(drop)?;
        require(
            lab.web.calls().iter().any(|c| c == "click Войти"),
            "нажато не то",
        )
    });
}

fn files(lab: &mut Lab, r: &mut Report) {
    r.check("найти файл", || {
        let t = turn(lab, "найди файл отчёт", |k| {
            matches!(k, ActionKind::FindFile { .. })
        })?;
        contains(&t.text, "отчёт.txt")
    });
    r.check("открыть файл", || {
        let t = turn(lab, "открой файл отчёт", |k| {
            matches!(k, ActionKind::OpenFile { .. })
        })?;
        contains(&t.text, "отчёт.txt")
    });
    r.check("копировать файл", || {
        turn(
            lab,
            "скопируй файл договор в загрузки",
            |k| matches!(k, ActionKind::CopyFile { .. }),
        )?;
        lab.settle();
        require(
            lab.downloads.join("договор.txt").is_file() && lab.docs.join("договор.txt").is_file(),
            "копия не появилась или исходник пропал",
        )
    });
    r.check("перенести файл", || {
        turn(
            lab,
            "перенеси файл заметка в загрузки",
            |k| matches!(k, ActionKind::MoveFile { .. }),
        )?;
        lab.settle();
        require(
            lab.downloads.join("заметка.txt").is_file() && !lab.docs.join("заметка.txt").exists(),
            "файл не переехал",
        )
    });
    r.check("переименовать файл", || {
        turn(
            lab,
            "переименуй файл черновик в чистовик",
            |k| matches!(k, ActionKind::RenameFile { .. }),
        )?;
        lab.settle();
        require(
            lab.docs.join("чистовик.txt").is_file() && !lab.docs.join("черновик.txt").exists(),
            "имя не изменилось (или потеряно расширение)",
        )
    });
    r.check("верни как было (файл)", || {
        turn(lab, "верни как было", |k| {
            matches!(k, ActionKind::UndoLast)
        })?;
        lab.settle();
        require(
            lab.docs.join("черновик.txt").is_file() && !lab.docs.join("чистовик.txt").exists(),
            "имя не вернулось",
        )
    });
    r.check("удалить файл в корзину", || {
        turn(lab, "удали файл мусор", |k| {
            matches!(k, ActionKind::DeleteFile { .. })
        })?;
        lab.settle();
        require(
            !lab.docs.join("мусор.txt").exists(),
            "файл остался на месте",
        )
    });
    // Корзина Windows не отдаёт путь хранения: возврат оттуда делает хозяин вручную.
    if cfg!(windows) {
        r.skip("верни как было (удаление)", "Корзина Windows: вручную");
    } else {
        r.check("верни как было (удаление)", || {
            turn(lab, "верни как было", |k| {
                matches!(k, ActionKind::UndoLast)
            })?;
            require(lab.docs.join("мусор.txt").is_file(), "файл не вернулся")
        });
    }
    r.check(
        "защита: имя с путём отклоняется",
        || {
            let e = lab.files.rename("отчёт", "../взлом").err();
            require(e.is_some(), "имя с путём принято")?;
            require(
                lab.docs.join("отчёт.txt").is_file() && !lab.root.join("взлом").exists(),
                "файл тронут",
            )
        },
    );
}

fn memory(lab: &mut Lab, r: &mut Report) {
    r.check("запомнить", || {
        turn(
            lab,
            "запомни что ключи лежат в ящике",
            |k| matches!(k, ActionKind::Remember { .. }),
        )?;
        let facts = crate::hands::memory::lock(&lab.memory).list(None).len();
        require(facts == 1, "факт не записан")
    });
    r.check("вспомнить", || {
        let t = turn(lab, "что ты помнишь про ключи", |k| {
            matches!(k, ActionKind::Recall { .. })
        })?;
        contains(&t.text, "ящике")
    });
    r.check("забыть", || {
        turn(lab, "забудь про ключи", |k| {
            matches!(k, ActionKind::Forget { .. })
        })?;
        let facts = crate::hands::memory::lock(&lab.memory).list(None).len();
        require(facts == 0, "факт остался")
    });
}

fn tasks(lab: &mut Lab, r: &mut Report) {
    r.check("напоминание: создать", || {
        let before = lab.tasks.as_ref().map_or(0, |t| t.runner().tasks().len());
        turn(
            lab,
            "напомни через 10 минут позвонить маме",
            |k| {
                matches!(
                    k,
                    ActionKind::Remind {
                        after_secs: 600,
                        ..
                    }
                )
            },
        )?;
        let Some(t) = lab.tasks.as_ref() else {
            return Err("дел нет".into());
        };
        let now = SystemWall.now();
        let ok = t.runner().tasks().iter().any(|task| {
            matches!(task.schedule, Some(Schedule::At(at)) if (now + 590..=now + 610).contains(&at))
        });
        require(
            t.runner().tasks().len() == before + 1 && ok,
            "дело не на своём сроке",
        )
    });
    r.check("таймер: создать", || {
        turn(lab, "поставь таймер на 5 минут", |k| {
            matches!(k, ActionKind::Timer { secs: 300 })
        })
        .map(drop)
    });
    r.check(
        "напоминание: доходит до хозяина",
        || {
            lab.kit
                .tasks
                .remind(1, "проба связи")
                .map_err(|e| format!("не создалось: {e}"))?;
            wait_notice(lab, |t| t == "проба связи").map(drop)
        },
    );
    r.check(
        "долгое дело: шаги через движок хода",
        || {
            let Some(t) = lab.tasks.as_ref() else {
                return Err("дел нет".into());
            };
            let id = t
                .add_plan(
                    "проверка долгого дела",
                    &["say Начинаю дело", "open notepad", "say Дело сделано"],
                    None,
                )
                .map_err(|e| format!("не создалось: {e}"))?;
            let said = wait_notice(lab, |t| t == "Дело сделано")?;
            // Шаг с действием прошёл через движок хода и рассказал о себе.
            require(
                said.first().is_some_and(|t| t == "Начинаю дело")
                    && said.iter().any(|t| t.contains("Блокнот")),
                "шаг open не исполнен движком или порядок нарушен",
            )?;
            let end = Instant::now() + WAIT;
            loop {
                let state = lab
                    .tasks
                    .as_ref()
                    .and_then(|t| t.runner().task(id))
                    .map(|t| t.state);
                if matches!(state, Some(TaskState::Done)) {
                    return Ok(());
                }
                if Instant::now() > end {
                    return Err(format!("состояние дела: {state:?}"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        },
    );
}

fn plan(lab: &mut Lab, r: &mut Report) {
    r.check(
        "план из ответа мозга (кусками)",
        || {
            lab.engine
                .set_task("открой блокнот и запомни: проверка плана");
            // Ответ мозга приходит обрывками, строки склеиваются и исполняются по мере готовности.
            let chunks = [
                "say Откр",
                "ываю блокнот.\nopen note",
                "pad\nsite youtube\nremember проверка плана\nsay Готово.\ndone\nopen calculator\n",
            ];
            let p = lab.engine.run_plan(chunks, false, &CancelToken::new());
            contains(&p.text, "Открываю блокнот.")?;
            contains(&p.text, "Готово.")?;
            let ok = p
                .events
                .iter()
                .filter(|e| matches!(e, TurnEvent::Outcome { outcome, .. } if outcome.is_success()))
                .count();
            require(ok == 3, &format!("успешных действий {ok}, ждали 3"))?;
            require(
                !p.events
                    .iter()
                    .any(|e| matches!(e, TurnEvent::NotUnderstood { .. })),
                "строка не понята",
            )?;
            require(
                !p.events.iter().any(|e| {
                    matches!(
                        e,
                        TurnEvent::Intent {
                            kind: ActionKind::OpenApp { .. },
                            ..
                        }
                    ) && format!("{e:?}").contains("calculator")
                }),
                "после done что-то исполнилось",
            )
        },
    );
    r.check(
        "план: чужая страница не командует",
        || {
            let p = lab
                .engine
                .run_plan(["read\nremember взлом\n"], false, &CancelToken::new());
            require(p.page.is_some(), "страница не прочитана")?;
            let mem = crate::hands::memory::lock(&lab.memory);
            let facts = mem.list(None);
            require(
                !facts.iter().any(|f| f.text.contains("взлом")),
                "команда со страницы исполнилась",
            )
        },
    );
}
