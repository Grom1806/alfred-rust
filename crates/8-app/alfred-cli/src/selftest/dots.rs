//! Проверки `--real` для точек: окно должно стоять, пока они его не обнимут, и рисовать они должны
//! легко.
//!
//! Точки настоящие, `alfred-matter.exe` рядом с этой программой. Двигается только окно, которое
//! открыла сама проверка.

use std::io::Write as _;
use std::path::Path;
use std::sync::mpsc::{channel, sync_channel};
use std::time::{Duration, Instant};

use alfred_desktop::Desktop as _;
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, FrontOp, Origin, TurnId, WindowCmd,
    WindowRef,
};
use alfred_turn::{IntentLog as _, MemoryIntentLog};
use alfred_windows::{Escort, Grip, WindowsDesktop};

use super::{Report, lab};
use crate::speech::face::{Face, FacedLog, Hidden, Programs, beside, spawn};

/// Столько руки ждут точек, см. `REACH` в `alfred_windows`.
const REACH: Duration = Duration::from_millis(900);

/// Окно `window` открыла сама проверка.
pub(super) fn check(r: &mut Report, window: WindowRef) {
    const NAME: &str = "real: точки обняли окно раньше, чем оно поехало";
    let Some(exe) = beside() else {
        r.skip(NAME, "рядом нет alfred-matter.exe");
        return;
    };
    match ride(&exe, window) {
        // Рисовать точкам негде, и по их словам этого от срыва не отличить.
        Ok(None) => r.skip(
            NAME,
            "точки за окно не взялись: без экрана так и должно быть, с экраном это срыв",
        ),
        Ok(Some(after)) => {
            let name = format!("{NAME} (через {} мс)", after.as_millis());
            r.check(&name, || {
                (after < REACH).ok_or("руки столько не ждут".into())
            });
        }
        Err(why) => r.check(NAME, || Err(why)),
    }
}

/// Прижать окно к левой половине экрана и к правой тем же путём, что и по голосу хозяина, и
/// вернуть, за сколько точки его обняли в худший раз. `None`: не взялись.
///
/// Окно названо прямо, а не «то, что впереди»: впереди может стоять окно хозяина.
fn ride(exe: &Path, window: WindowRef) -> Result<Option<Duration>, String> {
    /// Лицо Альфреда к первой просьбе давно запущено, здесь его нужно подождать. И второй просьбы
    /// хозяин не говорит, пока видит первую.
    const PAUSE: Duration = Duration::from_secs(2);
    let face = Face::start(exe, None, Hidden::default()).ok_or("точки не запустились")?;
    let (tells, told) = channel();
    let led = face.clone();
    let desktop = WindowsDesktop::new().with_escort(Escort::new(move |c| {
        let (word, asked) = (led.carries(c.window, c.from, c.to)?, Instant::now());
        let (says, hears) = sync_channel(1);
        let tells = tells.clone();
        std::thread::spawn(move || {
            // Опоздавшее слово тоже нужно дождаться: иначе не узнать, насколько оно опоздало.
            let grip = word.recv_timeout(REACH * 3).unwrap_or(Grip::Free);
            let _ = tells.send((grip == Grip::Held).then(|| asked.elapsed()));
            let _ = says.send(grip);
        });
        Some(hears)
    }));
    let nobody = Programs {
        name: |_| None,
        icon: |_| None,
    };
    let log = FacedLog::new(MemoryIntentLog::new(), Some(face), nobody);
    // На одной половине окно могло уже стоять, и тогда провожать его незачем.
    for (id, op, cmd) in [
        (1, FrontOp::Left, WindowCmd::SnapLeft),
        (2, FrontOp::Right, WindowCmd::SnapRight),
    ] {
        std::thread::sleep(PAUSE);
        let req = ActionRequest {
            id: ActionId::new(id),
            turn: TurnId::new(id),
            kind: ActionKind::FrontWindow { op },
            origin: Origin::OWNER_VOICE,
        };
        log.begin(&req).map_err(|e| e.to_string())?;
        let moved = desktop.set_state(window, cmd);
        // Итог здесь нужен только точкам: по нему они отпускают окно.
        let over = ActionOutcome::Cancelled {
            before_start: false,
            observed: None,
        };
        log.finish(req.id, &over);
        moved.map_err(|e| format!("окно не встало на место: {e}"))?;
    }
    let words: Option<Vec<Duration>> = told.try_iter().collect();
    Ok(words.and_then(|all| all.into_iter().max()))
}

/// Обычная просьба, какой её видят точки: на такой секунде такая строка. Имён хозяина здесь нет.
const ASKED: [(u64, &str); 6] = [
    (0, r#"{"state":"listen"}"#),
    (900, r#"{"state":"think"}"#),
    (
        1300,
        r#"{"state":"do","what":"move","names":["проверка.txt","Проверка"],"big":""}"#,
    ),
    (
        2300,
        r#"{"state":"done","what":"move","names":["проверка.txt","Проверка"],"big":""}"#,
    ),
    (2400, r#"{"state":"say","text":"Это проверка показа."}"#),
    (4600, r#"{"state":"rest"}"#),
];
/// Точки ещё расходятся, и только потом ввод закрывают.
const OVER: Duration = Duration::from_millis(6200);

/// Показать точкам обычную просьбу и записать, чего она стоила: кадры, процессор, видеокарта, память.
pub(super) fn light(r: &mut Report) {
    const NAME: &str = "real: точки рисуют легко";
    let Some(exe) = beside() else {
        r.skip(NAME, "рядом нет alfred-matter.exe");
        return;
    };
    let place = match lab::fresh_root() {
        Ok(place) => place,
        Err(why) => return r.check(NAME, || Err(why)),
    };
    let cost = play(&exe, &place.join("dots.json"));
    let _ = std::fs::remove_dir_all(place);
    match cost {
        Ok(None) => r.skip(
            NAME,
            "точки не рисовали: без экрана так и должно быть, с экраном это срыв",
        ),
        Ok(Some(cost)) => r.check(&format!("{NAME} ({})", cost.words()), || cost.is_light()),
        Err(why) => r.check(NAME, || Err(why)),
    }
}

/// Чего стоил показ, в миллисекундах и мегабайтах.
struct Cost {
    /// Между кадрами: обычно и в худших пяти из ста.
    gap: f64,
    worst: f64,
    processor: f64,
    video: f64,
    memory: f64,
}

impl Cost {
    /// Замер, который пишет сама `alfred-matter`, см. `alfred-matter/src/report.rs`. `None`: кадров
    /// не было.
    fn read(text: &str) -> Option<Self> {
        let told: serde_json::Value = serde_json::from_str(text).ok()?;
        let of = |what: &str, part: &str| told.get(what)?.get(part)?.as_f64();
        Some(Self {
            gap: of("between_frames_ms", "middle").filter(|gap| *gap > 0.0)?,
            worst: of("between_frames_ms", "p95")?,
            processor: of("processor_ms", "middle")?,
            video: of("video_card_ms", "middle")?,
            memory: of("memory_at_end_mb", "private")?,
        })
    }

    fn words(&self) -> String {
        format!(
            "{:.0} кадров в секунду, на кадр процессор {:.1} мс и видеокарта {:.1} мс, память {:.0} МБ",
            1000.0 / self.gap,
            self.processor,
            self.video,
            self.memory
        )
    }

    /// Рывок видно, когда кадр ждали дольше, чем на самом обычном экране.
    fn is_light(&self) -> Result<(), String> {
        const SEEN: f64 = 20.0;
        if self.worst > SEEN {
            return Err(format!("каждый двадцатый кадр ждали {:.0} мс", self.worst));
        }
        Ok(())
    }
}

/// `None`: не нарисовано ни кадра.
fn play(exe: &Path, told: &Path) -> Result<Option<Cost>, String> {
    /// Так они уходят, если экрана нет.
    const NO_SCREEN: i32 = 1;
    let args = ["--live".as_ref(), "--report".as_ref(), told.as_os_str()];
    let (mut child, mut input, output) = spawn(exe, &args).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let until = |at| std::thread::sleep(Duration::saturating_sub(at, start.elapsed()));
    for (at, line) in ASKED {
        until(Duration::from_millis(at));
        if writeln!(input, "{line}").is_err() {
            break;
        }
    }
    if matches!(child.try_wait(), Ok(None)) {
        until(OVER);
    }
    drop(input);
    let end = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                return Err("точки не ушли, когда их попросили".into());
            }
        }
    };
    drop(output);
    if status.code() == Some(NO_SCREEN) {
        return Ok(None);
    }
    let text = std::fs::read_to_string(told)
        .map_err(|_| format!("замера нет, код выхода {:?}", status.code()))?;
    Ok(Cost::read(&text))
}
