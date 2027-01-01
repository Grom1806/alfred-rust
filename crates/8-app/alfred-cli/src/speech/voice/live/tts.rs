//! Речь голосового режима: голоса Fish Audio и `ElevenLabs`, за ними голос самой Windows; динамик
//! Windows, запасной текст.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use alfred_voice::stream::{AudioSink, LocalVoice, Secret, StreamTts, VoiceConfig};
use alfred_voice::{Manner, Sounds, Tts, VoiceError};
use alfred_windows::{AudioError, PcmPlayer, PlayerConfig, old_alfred_key};

use super::computer::Computer;
use super::{env_nonempty, fish};
use crate::speech::io::TextTts;
use crate::speech::old_alfred::{OldVoice, default_dir, old_voice};
use crate::speech::voice::VoiceOpts;

/// Приёмник звука поверх динамика Windows (слой выше крейта Windows).
pub(super) struct PlayerSink(PcmPlayer);

impl AudioSink for PlayerSink {
    fn play_pcm16(&mut self, samples: &[u8]) {
        self.0.play_pcm16(samples);
    }
    fn stop(&mut self) {
        self.0.stop();
    }
    fn is_playing(&self) -> Option<bool> {
        Some(self.0.is_playing())
    }
    fn is_absent(&self) -> bool {
        self.0.is_absent()
    }
    fn fresh(&mut self) {
        self.0.fresh();
    }
    fn is_lost(&self) -> bool {
        self.0.is_lost()
    }
}

/// Дольше этого фразу вне хода не ждём.
const LAST_PHRASE: Duration = Duration::from_secs(12);

/// Речь живым голосом, а пока говорить нечем, текстом: один тип для `VoiceLoop` без `Box<dyn>`.
pub(super) struct VoiceTts {
    /// Синтезатор; его нет, если не открылся динамик.
    live: Option<Box<StreamTts<PlayerSink>>>,
    text: TextTts,
    /// Голос `ElevenLabs`, найденный при запуске.
    eleven: Option<VoiceConfig>,
    /// Голос Windows; `None`: хозяин его выключил.
    computer: Option<Arc<Computer>>,
    /// Каким был выбор голоса Fish Audio, когда его читали.
    fish: Option<SystemTime>,
}

impl VoiceTts {
    /// Синтезатор, если ему есть чем говорить.
    fn live(&mut self) -> Option<&mut StreamTts<PlayerSink>> {
        self.live.as_deref_mut().filter(|t| t.has_voices())
    }

    /// Хозяин вставил ключ Fish Audio или сменил голос: он берётся без перезапуска.
    fn refresh(&mut self) {
        let chosen = fish::chosen_at();
        if chosen == self.fish {
            return;
        }
        self.fish = chosen;
        if let Some(live) = &mut self.live {
            live.set_voices(all_voices(self.eleven.as_ref()));
        }
    }

    /// Сказать одну фразу вне хода и дождаться её конца: дальше программа закроется.
    pub(super) fn say_and_wait(&mut self, text: &str) {
        self.refresh();
        if let Some(tts) = self.live() {
            let _ = say_whole(tts, text);
        }
    }
}

/// Сказать фразу до последнего звука. Ошибка, если она не прозвучала.
pub(super) fn say_whole(tts: &mut StreamTts<PlayerSink>, text: &str) -> Result<(), VoiceError> {
    tts.begin()?;
    tts.speak_chunk(text)?;
    tts.end()?;
    let sounding = tts.sound_probe();
    let until = Instant::now() + LAST_PHRASE;
    while sounding.as_ref().and_then(|p| p()) == Some(true) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    tts.take_error().map_or(Ok(()), Err)
}

impl Tts for VoiceTts {
    fn begin(&mut self) -> Result<(), VoiceError> {
        self.refresh();
        match self.live() {
            Some(t) => t.begin(),
            None => self.text.begin(),
        }
    }
    fn begin_for(&mut self, first_chunk: &str) -> Result<(), VoiceError> {
        self.refresh();
        match self.live() {
            Some(t) => t.begin_for(first_chunk),
            None => self.text.begin(),
        }
    }
    fn prepare(&mut self) {
        self.refresh();
        if let Some(t) = self.live() {
            t.prepare();
        }
    }
    fn prepare_show(&mut self) {
        self.refresh();
        if let Some(t) = self.live() {
            t.prepare_show();
        }
    }
    fn set_stock(&mut self, text: Option<&str>) {
        if let Some(t) = self.live() {
            t.set_stock(text);
        }
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        match self.live() {
            Some(t) => t.speak_chunk(text),
            None => self.text.speak_chunk(text),
        }
    }
    fn speak_timed(&mut self, text: &str, sounds: Sounds) -> Result<(), VoiceError> {
        match self.live() {
            Some(t) => t.speak_timed(text, sounds),
            None => self.text.speak_timed(text, sounds),
        }
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        match self.live() {
            Some(t) => t.end(),
            None => self.text.end(),
        }
    }
    fn stop(&mut self) {
        match self.live() {
            Some(t) => t.stop(),
            None => self.text.stop(),
        }
    }
    // Обе ручки берут один раз, при запуске: они годятся и для голоса, который появится потом.
    fn silencer(&self) -> Option<alfred_voice::Silencer> {
        self.live.as_ref()?.silencer()
    }
    fn sound_probe(&self) -> Option<alfred_voice::SoundProbe> {
        match &self.live {
            Some(t) => t.sound_probe(),
            None => self.text.sound_probe(),
        }
    }
    fn failed(&self) -> bool {
        let live = self.live.as_ref().filter(|t| t.has_voices());
        live.is_some_and(|t| t.failed())
    }
    fn excuse(&self) -> Option<String> {
        self.computer.as_ref()?.excuse()
    }
    fn first_audio_after(&self) -> Option<Duration> {
        self.live.as_ref()?.first_audio_after()
    }
}

/// Папка старого Альфреда: флаг, иначе умолчание из `USERPROFILE`, если такая папка есть.
fn old_dir(opts: &VoiceOpts) -> Option<PathBuf> {
    opts.old_alfred
        .clone()
        .or_else(|| default_dir(std::env::var_os("USERPROFILE")).filter(|d| d.is_dir()))
}

/// Голос: флаг, затем переменная, затем настройки старого Альфреда. Печатает только источник.
fn resolve_voice(opts: &VoiceOpts, old: Option<&Path>) -> Option<String> {
    if let Some(v) = opts
        .voice_id
        .clone()
        .or_else(|| env_nonempty("ALFRED_ELEVEN_VOICE"))
    {
        return Some(v);
    }
    match old.map_or(OldVoice::Missing, old_voice) {
        OldVoice::Found(v) => {
            eprintln!("голос ElevenLabs: из настроек старого Альфреда");
            Some(v)
        }
        OldVoice::Empty => {
            eprintln!("голос ElevenLabs в настройках старого Альфреда пуст");
            None
        }
        OldVoice::Missing => {
            eprintln!(
                "нет голоса ElevenLabs (--voice-id, ALFRED_ELEVEN_VOICE или настройки старого Альфреда)"
            );
            None
        }
    }
}

/// Ключ: переменная окружения, затем хранилище старого Альфреда. Значение не печатается.
fn resolve_key() -> Option<Secret> {
    if let Some(k) = env_nonempty("ALFRED_ELEVEN_KEY") {
        eprintln!("ключ ElevenLabs: из переменной ALFRED_ELEVEN_KEY");
        return Some(Secret::new(&k));
    }
    match old_alfred_key("elevenlabs") {
        Ok(Some(k)) => {
            eprintln!("ключ ElevenLabs: из старого Альфреда");
            Some(Secret::new(k.expose()))
        }
        Ok(None) => {
            eprintln!("ключа ElevenLabs нет (ALFRED_ELEVEN_KEY или старый Альфред)");
            None
        }
        Err(e) => {
            eprintln!("хранилище старого Альфреда не прочиталось ({e})");
            None
        }
    }
}

/// Голос `ElevenLabs`, если у хозяина есть его ключ и имя.
fn eleven(opts: &VoiceOpts) -> Option<VoiceConfig> {
    let voice = resolve_voice(opts, old_dir(opts).as_deref())?;
    Some(VoiceConfig::eleven(&voice, resolve_key()?))
}

/// Все сервисы голоса, какие есть у хозяина.
pub(super) fn services(opts: &VoiceOpts) -> Vec<VoiceConfig> {
    all_voices(eleven(opts).as_ref())
}

/// Голоса по старшинству: бесплатный Fish Audio, за ним `ElevenLabs`.
fn all_voices(eleven: Option<&VoiceConfig>) -> Vec<VoiceConfig> {
    let voices: Vec<_> = fish::voice().into_iter().chain(eleven.cloned()).collect();
    if voices.is_empty() {
        eprintln!("ни одного сервиса голоса нет");
    }
    voices
}

/// Динамик, в который говорит любой голос.
pub(super) fn open_player() -> Result<PlayerSink, AudioError> {
    PcmPlayer::open(PlayerConfig {
        // Оба сервиса шлют PCM 16 кГц.
        src_rate: 16_000,
        // Не «связь»: иначе Windows приглушала бы видео и игры на время каждой фразы.
        communications: false,
    })
    .map(PlayerSink)
}

/// Синтезатор: все голоса, для которых есть ключ; нет ни одного или не открылся динамик, речь
/// идёт текстом. Ключ нигде не печатается, показывается лишь его источник.
pub(super) fn make_tts(opts: &VoiceOpts, manner: Manner) -> VoiceTts {
    let eleven = eleven(opts);
    let chosen = fish::chosen_at();
    // Кэш звука стандартных ответов: `%LOCALAPPDATA%\alfred\voice-cache`, `ALFRED_VOICE_CACHE=0`
    // выключает. Лишних платных запросов он не делает: копирует то, что и так говорится.
    let cache = crate::setup::data::process_data_dir()
        .and_then(|d| alfred_voice::PhraseCache::from_env(d.join("voice-cache")));
    // Говорит последним. `ALFRED_LOCAL_VOICE=0` выключает: тогда речь идёт текстом.
    let is_on = env_nonempty("ALFRED_LOCAL_VOICE").is_none_or(|v| v != "0");
    let computer = is_on.then(Arc::<Computer>::default);
    let live = match open_player() {
        Ok(player) => {
            let voices = all_voices(eleven.as_ref());
            let spare = computer.clone().map(|c| c as Arc<dyn LocalVoice>);
            let tts = StreamTts::new(voices, manner, player);
            Some(tts.with_cache(cache).with_local(spare))
        }
        Err(e) => {
            eprintln!("динамик не открылся ({e}): речь будет текстом");
            None
        }
    };
    VoiceTts {
        live: live.map(Box::new),
        text: TextTts,
        eleven,
        computer,
        fish: chosen,
    }
}
