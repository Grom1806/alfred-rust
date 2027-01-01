//! `--voice-speed`: тихая проба голоса на этом ПК. Какие голоса стоят в Windows и сколько ждать
//! первого звука от каждого сервиса. Ни звука, ни окон; ключи остаются в программе.

use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use alfred_voice::VoiceError;
use alfred_voice::stream::{Service, VoiceConfig, measure};
use alfred_windows::OsVoice;

use super::VoiceOpts;
use super::computer::{russian, say};
use super::tts::services;
use crate::bench::ui::percentile;
use crate::setup::out::print_line;

/// Короткий ответ, обычный и длинный.
const TEXTS: [&str; 3] = [
    "Открыл Блокнот, готово.",
    "Сейчас в Берлине восемь градусов, вечером будет дождь.",
    "Таблица готова: семь строк, внизу итог. Больше всего ушло на аренду, тысяча двести евро за месяц.",
];
const ROUNDS: usize = 5;
/// За сколько секунд до слов Альфред открывает связь: пока хозяин говорит и пока идёт долгое дело.
const AHEAD: [u64; 2] = [5, 11];

fn say_line(text: &str) {
    let _ = print_line(text);
}

/// Середина и самое долгое из времён.
fn spread(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let ms = |p| percentile(&times, p).as_millis();
    format!("середина {} мс, дольше всего {} мс", ms(50), ms(100))
}

pub(crate) fn run(opts: &VoiceOpts) -> ExitCode {
    of_windows();
    for voice in services(opts) {
        if let Err(e) = of_service(&voice) {
            say_line(&format!("  дальше не спрашиваю: {e}"));
        }
    }
    ExitCode::SUCCESS
}

fn of_windows() {
    say_line("Голоса Windows:");
    let all = match OsVoice::all() {
        Ok(all) => all,
        Err(e) => return say_line(&format!("  не открылись ({e})")),
    };
    for voice in &all {
        let kind = if voice.is_male() {
            "мужской"
        } else {
            "женский"
        };
        say_line(&format!("  {}, {}, {kind}", voice.name(), voice.language()));
    }
    let Ok(Some(voice)) = russian() else {
        return say_line("  русского нет");
    };
    say_line(&format!("Говорить будет {}", voice.name()));
    for text in TEXTS {
        let mut times = Vec::new();
        for _ in 0..ROUNDS {
            let asked = Instant::now();
            match say(&voice, text, 100) {
                Ok(_) => times.push(asked.elapsed()),
                Err(e) => return say_line(&format!("  промолчал ({e})")),
            }
        }
        say_line(&format!("  {}: {}", signs(text), spread(times)));
    }
}

fn signs(text: &str) -> String {
    format!("весь звук, {} знаков", text.chars().count())
}

/// Отказ сервиса кончает его пробу, а обрыв посреди пробы нет.
fn of_service(voice: &VoiceConfig) -> Result<(), VoiceError> {
    // Знаки ElevenLabs у хозяина считаные: ему хватит короткой фразы.
    let (name, texts) = match voice.service {
        Service::Fish => ("Fish Audio", &TEXTS[..]),
        Service::Eleven => ("ElevenLabs", &TEXTS[..1]),
    };
    say_line(&format!("{name}, {}", voice.model));
    let mut links = Vec::new();
    let mut firsts = vec![Vec::new(); texts.len()];
    let mut wholes = vec![Vec::new(); texts.len()];
    for _ in 0..ROUNDS {
        for (i, text) in texts.iter().enumerate() {
            match measure(voice.clone(), text, Duration::ZERO) {
                Ok(speed) => {
                    links.push(speed.connect);
                    firsts[i].push(speed.first);
                    wholes[i].push(speed.whole);
                }
                // Ни разу не ответивший дальше только тянул бы время.
                Err(e) if links.is_empty() || !matches!(e, VoiceError::Transport(_)) => {
                    return Err(e);
                }
                Err(e) => say_line(&format!("  {e}")),
            }
        }
    }
    say_line(&format!("  связь: {}", spread(links)));
    for ((text, first), whole) in texts.iter().zip(firsts).zip(wholes) {
        let done = first.len();
        say_line(&format!(
            "  первый звук, {} знаков: {}, вышло {done} из {ROUNDS}",
            text.chars().count(),
            spread(first)
        ));
        say_line(&format!("  {}: {}", signs(text), spread(whole)));
    }
    let early = AHEAD.map(|secs| {
        let voice = voice.clone();
        let ahead = Duration::from_secs(secs);
        (secs, thread::spawn(move || measure(voice, TEXTS[0], ahead)))
    });
    for (secs, asked) in early {
        let result = match asked.join() {
            Ok(Ok(speed)) => format!("первый звук через {} мс", speed.first.as_millis()),
            Ok(Err(e)) => e.to_string(),
            Err(_) => "проба сорвалась".to_owned(),
        };
        say_line(&format!("  связь открыта за {secs} с до слов: {result}"));
    }
    Ok(())
}
