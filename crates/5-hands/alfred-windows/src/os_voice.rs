//! Голоса, которые стоят в самой Windows: ни сети, ни ключа, ни своей модели. Синтезатор живёт одну
//! фразу, дальше память снова свободна.

use std::sync::mpsc::channel;
use std::time::Duration;

use windows::Media::SpeechSynthesis::{
    SpeechAppendedSilence, SpeechSynthesizer, VoiceGender, VoiceInformation,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::E_ABORT;
use windows::core::{HSTRING, Result};

use crate::AudioError;

/// Дольше этого фразу не ждём: застрявший синтезатор держал бы и все следующие.
const LIMIT: Duration = Duration::from_secs(5);

/// Голос Windows.
#[derive(Debug, Clone)]
pub struct OsVoice(VoiceInformation);

impl OsVoice {
    /// Все голоса, которые Windows даёт программам.
    pub fn all() -> std::result::Result<Vec<Self>, AudioError> {
        let list = || -> Result<Vec<Self>> {
            let all = SpeechSynthesizer::AllVoices()?;
            // По номерам, а не перебором: отказ Windows внутри перебора уронил бы программу.
            (0..all.Size()?).map(|i| all.GetAt(i).map(Self)).collect()
        };
        list().map_err(|e| failed("список голосов", &e))
    }

    /// Имя, например `Microsoft Pavel`.
    #[must_use]
    pub fn name(&self) -> String {
        self.0.DisplayName().unwrap_or_default().to_string_lossy()
    }

    /// Язык, например `ru-RU`.
    #[must_use]
    pub fn language(&self) -> String {
        self.0.Language().unwrap_or_default().to_string_lossy()
    }

    /// Мужской ли он.
    #[must_use]
    pub fn is_male(&self) -> bool {
        self.0.Gender().is_ok_and(|g| g == VoiceGender::Male)
    }

    /// Сказать фразу в память: файл WAV целиком. `pace`: скорость в процентах от обычной.
    pub fn say(&self, text: &str, pace: u8) -> std::result::Result<Vec<u8>, AudioError> {
        self.synthesize(text, pace)
            .map_err(|e| failed("голос Windows", &e))
    }

    fn synthesize(&self, text: &str, pace: u8) -> Result<Vec<u8>> {
        let synth = SpeechSynthesizer::new()?;
        synth.SetVoice(&self.0)?;
        let options = synth.Options()?;
        options.SetSpeakingRate(f64::from(pace) / 100.0)?;
        // Обычный хвост тишины у Windows длится 0,75 с: речь замирала бы после каждого куска.
        let _ = options.SetAppendedSilence(SpeechAppendedSilence::Min);
        let (tx, rx) = channel();
        let spoken = synth.SynthesizeTextToStreamAsync(&HSTRING::from(text))?;
        spoken.when(move |stream| {
            let _ = tx.send(stream);
        })?;
        let Ok(stream) = rx.recv_timeout(LIMIT) else {
            let _ = spoken.Cancel();
            return Err(E_ABORT.into());
        };
        let stream = stream?;
        let size = u32::try_from(stream.Size()?).map_err(|_| E_ABORT)?;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut wav = vec![0; size as usize];
        reader.ReadBytes(&mut wav)?;
        let _ = (reader.Close(), stream.Close(), synth.Close());
        Ok(wav)
    }
}

fn failed(stage: &'static str, e: &windows::core::Error) -> AudioError {
    AudioError::Os {
        stage,
        code: e.code().0.cast_unsigned(),
    }
}
