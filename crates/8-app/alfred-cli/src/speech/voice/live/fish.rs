//! Голос Fish Audio: ключ хозяина, выбранный голос и команда `--voice-key`, которой он их даёт.
//!
//! Ключ хозяин вставляет сам. Он проверяется живой фразой, лежит в Диспетчере учётных данных
//! Windows этого ПК и уходит только в Fish Audio; на экран, в файлы и в журнал не попадает.

use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use alfred_voice::stream::{Secret, StreamTts, VoiceConfig};
use alfred_voice::{Manner, VoiceError};

use super::env_nonempty;
use super::tts::{open_player, say_whole};
use crate::setup::out::print_line;

/// Имя записи в Диспетчере учётных данных.
const KEY: &str = "fish-audio";
/// Файл с выбранным голосом; пустой значит обычный голос сервиса. Он пишется после ключа: по его
/// перемене работающий Альфред берёт ключ заново.
const VOICE_FILE: &str = "fish-voice.txt";
/// Столько раз подряд можно ошибиться ключом или ссылкой.
const TRIES: usize = 5;

fn voice_file() -> Option<PathBuf> {
    Some(crate::setup::data::process_data_dir()?.join(VOICE_FILE))
}

/// Когда хозяин в последний раз менял ключ или голос.
pub(super) fn chosen_at() -> Option<SystemTime> {
    std::fs::metadata(voice_file()?).ok()?.modified().ok()
}

/// Ключ: переменная окружения, затем хранилище. Печатается только источник.
fn key() -> Option<Secret> {
    if let Some(k) = env_nonempty("ALFRED_FISH_KEY") {
        eprintln!("ключ Fish Audio: из переменной ALFRED_FISH_KEY");
        return Some(Secret::new(k.trim()));
    }
    match alfred_windows::own_key(KEY) {
        Ok(Some(k)) => {
            eprintln!("ключ Fish Audio: есть");
            Some(Secret::new(k.expose()))
        }
        Ok(None) => {
            eprintln!("ключа Fish Audio нет (дать его: alfred --voice-key)");
            None
        }
        Err(e) => {
            eprintln!("ключ Fish Audio не прочитался ({e})");
            None
        }
    }
}

/// Голос Fish Audio, если хозяин дал ключ.
pub(super) fn voice() -> Option<VoiceConfig> {
    let key = key()?;
    let kept = || std::fs::read_to_string(voice_file()?).ok();
    let named = env_nonempty("ALFRED_FISH_VOICE").or_else(kept);
    let voice = named.as_deref().and_then(voice_id).unwrap_or_default();
    Some(VoiceConfig::fish(voice, key))
}

/// Идентификатор голоса: из ссылки `https://fish.audio/m/…` или сам по себе.
fn voice_id(text: &str) -> Option<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 32 && w.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Похоже ли вставленное на ключ: одно слово из обычных знаков.
fn looks_like_key(text: &str) -> bool {
    (16..=512).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic())
}

/// Сказать фразу этим ключом и голосом, без запасных.
fn try_voice(key: &Secret, voice: &str, text: &str) -> Result<(), String> {
    let player = open_player().map_err(|e| format!("Динамик не открылся: {e}."))?;
    let mut tts = StreamTts::new(
        vec![VoiceConfig::fish(voice, key.clone())],
        Manner::default(),
        player,
    );
    say_whole(&mut tts, text).map_err(|e| why(&e).to_owned())
}

/// Почему голос молчит, словами для хозяина.
const fn why(e: &VoiceError) -> &'static str {
    match e {
        VoiceError::Status(401 | 403) => {
            "Fish Audio не узнал этот ключ. Скопируй его на сайте ещё раз, целиком."
        }
        VoiceError::Status(402) => {
            "Fish Audio просит оплату даже за бесплатный голос (ответ 402). Деньги не клади, напиши мне."
        }
        VoiceError::Status(400 | 404 | 422) => "Такого голоса у Fish Audio нет.",
        VoiceError::Status(429) => {
            "Fish Audio просит подождать минуту: было слишком много запросов."
        }
        VoiceError::Transport(_) => "Нет связи с Fish Audio. Проверь интернет.",
        VoiceError::Status(_) | VoiceError::Rejected(_) => {
            "Fish Audio не стал говорить. Попробуй ещё раз, а не выйдет, напиши мне."
        }
    }
}

/// `--voice-key`: принять ключ, проверить его вслух и сохранить; `off` забывает ключ.
pub(crate) fn run(word: &str) -> ExitCode {
    let done = match word {
        "" => ask(),
        "off" => forget(),
        _ => return ExitCode::from(2),
    };
    match done {
        Ok(text) => print_line(&text),
        Err(text) => {
            eprintln!("{text}");
            ExitCode::FAILURE
        }
    }
}

fn forget() -> Result<String, String> {
    alfred_windows::forget_key(KEY).map_err(|e| format!("Ключ не удалился: {e}."))?;
    choose("")?;
    Ok("Ключ Fish Audio удалён с этого ПК.".to_owned())
}

/// Записать выбранный голос. Время файла меняется и тогда, когда голос прежний.
fn choose(voice: &str) -> Result<(), String> {
    let file = voice_file().ok_or("Нет папки данных Альфреда.")?;
    let kept = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    kept.and_then(|()| std::fs::write(&file, voice))
        .map_err(|e| format!("Голос не сохранился: {}.", e.kind()))
}

fn prompt(text: &str) {
    let mut out = io::stdout();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

fn ask() -> Result<String, String> {
    let _ = print_line(
        "Голос Fish Audio для Альфреда\n\n\
         1. На сайте https://fish.audio/app/api-keys/ войди и создай ключ. Деньги на счёт не клади.\n\
         2. Скопируй ключ: сайт показывает его один раз.\n\
         3. Вставь его сюда правой кнопкой мыши и нажми Enter. Ключ на экране не появится, так и надо.\n",
    );
    let key = ask_key()?;
    // Без этого файла Альфред не узнал бы о новом ключе, пока его не перезапустят.
    choose("")?;
    let _ = print_line(
        "\nСлышно? Ключ работает и сохранён только на этом ПК.\n\n\
         Другой голос: выбери его на https://fish.audio/ и вставь сюда ссылку на него.\n\
         Нравится этот: просто нажми Enter.",
    );
    ask_voice(&key)?;
    Ok("Готово. Альфред уже говорит этим голосом. Если он ещё не запущен, запусти его.".to_owned())
}

/// Ключ, которым голос заговорил; он уже сохранён.
fn ask_key() -> Result<Secret, String> {
    for _ in 0..TRIES {
        prompt("Ключ: ");
        let line = alfred_windows::hidden_line()
            .map_err(|_| "Открой это двойным щелчком: ключ вставляют в окно.".to_owned())?;
        let _ = print_line("");
        let key = line.trim();
        if !looks_like_key(key) {
            eprintln!("Это не похоже на ключ. Скопируй его целиком, без пробелов.");
            continue;
        }
        let secret = Secret::new(key);
        let _ = print_line("Проверяю, сейчас скажу фразу…");
        match try_voice(
            &secret,
            "",
            "Привет! Я Альфред. Теперь я говорю этим голосом.",
        ) {
            Ok(()) => {
                alfred_windows::keep_key(KEY, key)
                    .map_err(|e| format!("Ключ не сохранился: {e}."))?;
                return Ok(secret);
            }
            Err(text) => eprintln!("{text}"),
        }
    }
    Err("Ключ не подошёл. Попробуй позже или напиши мне.".to_owned())
}

fn ask_voice(key: &Secret) -> Result<(), String> {
    for _ in 0..TRIES {
        prompt("Ссылка на голос или Enter: ");
        let mut line = String::new();
        let read = io::stdin().read_line(&mut line).unwrap_or(0);
        if read == 0 || line.trim().is_empty() {
            return Ok(());
        }
        let Some(voice) = voice_id(&line) else {
            eprintln!("Это не ссылка на голос. Она выглядит так: https://fish.audio/m/…");
            continue;
        };
        match try_voice(key, voice, "Привет! Это другой голос. Нравится?")
        {
            Ok(()) => choose(voice)?,
            Err(text) => eprintln!("{text}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_is_taken_from_a_link_and_a_key_is_one_word() {
        let id = "9a9cf47702da476aa4629e2506d4a857";
        for text in [id, &format!("https://fish.audio/m/{id}/?x=1\r\n")] {
            assert_eq!(voice_id(text), Some(id));
        }
        assert_eq!(voice_id("https://fish.audio/app/api-keys/"), None);
        assert!(looks_like_key(id));
        assert!(!looks_like_key("два слова, а не ключ") && !looks_like_key("a b c d e f g h i j"));
    }
}
