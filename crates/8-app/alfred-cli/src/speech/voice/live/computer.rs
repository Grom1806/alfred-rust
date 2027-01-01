//! Голос самой Windows: говорит последним, когда сервисы молчат или ключей нет.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use alfred_voice::stream::LocalVoice;
use alfred_voice::{Tongue, tongue};
use alfred_windows::OsVoice;

use crate::speech::wav::decode_wav;

/// Где Windows ставит русский голос.
const WHERE: &str =
    "Параметры, «Время и язык», «Язык и регион», русский, «Преобразование текста в речь»";

/// Русский голос Windows. Ищут его один раз, когда он впервые понадобился: пока сервисы отвечают,
/// речь Windows в память не загружается.
#[derive(Debug, Default)]
pub(crate) struct Computer {
    voice: OnceLock<Option<OsVoice>>,
    /// Немецкий, если он в Windows есть: русский читает немецкие слова по русским правилам.
    german: OnceLock<Option<OsVoice>>,
    is_told: AtomicBool,
}

impl Computer {
    fn voice(&self) -> Option<&OsVoice> {
        let find = || match russian() {
            Ok(Some(voice)) => {
                eprintln!(
                    "сервисы голоса молчат: говорит голос Windows ({})",
                    voice.name()
                );
                Some(voice)
            }
            Ok(None) => {
                eprintln!(
                    "сервисы голоса молчат, а русского голоса в Windows нет: речь будет текстом ({WHERE})"
                );
                None
            }
            Err(e) => {
                eprintln!(
                    "сервисы голоса молчат, а голоса Windows не открылись ({e}): речь будет текстом"
                );
                None
            }
        };
        self.voice.get_or_init(find).as_ref()
    }

    /// Голос искали и не нашли: слова об этом для хозяина. Второй раз ответа нет.
    pub(super) fn excuse(&self) -> Option<String> {
        let is_missed = matches!(self.voice.get(), Some(None));
        (is_missed && !self.is_told.swap(true, Ordering::Relaxed)).then(|| {
            format!(
                "Голоса сейчас нет, поэтому пишу. Русский голос ставится в самой Windows: {WHERE}."
            )
        })
    }
}

impl LocalVoice for Computer {
    fn exists(&self) -> bool {
        self.voice().is_some()
    }

    fn pcm(&self, text: &str, pace: u8) -> Option<Vec<u8>> {
        let german = || self.german.get_or_init(|| speaks("de").ok().flatten());
        let voice = match tongue(text, Tongue::Russian) {
            Tongue::German => german().as_ref(),
            _ => None,
        };
        match say(voice.or_else(|| self.voice())?, text, pace) {
            Ok(pcm) => Some(pcm),
            Err(e) => {
                eprintln!("голос Windows промолчал ({e})");
                None
            }
        }
    }
}

/// Русский голос, который стоит в Windows.
pub(crate) fn russian() -> Result<Option<OsVoice>, String> {
    speaks("ru")
}

/// Голос Windows на этом языке. Альфред он: мужской первый.
fn speaks(language: &str) -> Result<Option<OsVoice>, String> {
    let all = OsVoice::all().map_err(|e| e.to_string())?;
    let is_it = |v: &OsVoice| v.language().to_ascii_lowercase().starts_with(language);
    Ok(all.into_iter().filter(is_it).max_by_key(OsVoice::is_male))
}

/// Звук фразы: PCM 16 бит, моно, 16 кГц.
pub(crate) fn say(voice: &OsVoice, text: &str, pace: u8) -> Result<Vec<u8>, String> {
    let wav = voice.say(text, pace).map_err(|e| e.to_string())?;
    let pcm = decode_wav(&wav)?;
    if pcm.is_empty() {
        return Err("звук пуст".to_owned());
    }
    Ok(pcm.iter().flat_map(|s| s.to_le_bytes()).collect())
}
