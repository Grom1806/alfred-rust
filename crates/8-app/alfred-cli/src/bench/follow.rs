//! Просьбы вслух за поддельным столом: `alfred --follow ФАЙЛ`.
//!
//! Файл и стол те же, что у `--think`, но просьбу здесь говорят в живом темпе, и мозг может взяться за
//! её начало, не дожидаясь конца. Каждая звучит дважды: с делами по ходу речи и без них. Печатается,
//! что сделано и что из этого раньше конца фразы, когда началось первое дело, что Альфред сказал и
//! какие окна остались. Верно ли сделано, решает тот, кто читает.
//!
//! Мозги настоящие (без платного ключа), окна поддельные, звука нет. Рисовать, править документы Office
//! и читать что-то кроме простого текста здесь нечем: такая просьба в счёт не идёт.

use std::process::ExitCode;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop as _;
use alfred_domain::TurnEvent;
use alfred_ear::{Ear, EarError, FRAME, Recognizer};
use alfred_run::{AddressingConfig, AudioFrame, LoopEvent, VoiceLoop};
use alfred_turn::{FinalMode, MemoryIntentLog, TurnConfig};
use alfred_voice::{Tts, VoiceError};

use super::desk::{Desk, Scene, listed, read};
use crate::mind::brain::{build_with_teller, teller};
use crate::mind::config::Backend;
use crate::setup::out::print_line;

/// Длина кадра звука.
const STEP: Duration = Duration::from_millis(20);
const STEP_MS: usize = 20;
/// Слово звучит столько и ещё столько же на каждую его букву: около двух с половиной слов в секунду.
const WORD_MS: usize = 130;
const LETTER_MS: usize = 55;
/// Пауза на запятой и заминка на многоточии.
const COMMA_MS: usize = 250;
const FALTER_MS: usize = 450;
/// Живой слух отдаёт слово не сразу, как оно отзвучало.
const LAG_MS: usize = 160;
/// Звук он разбирает кусками по стольку кадров, и на каждый уходит столько времени.
const CHUNK: usize = 40;
const READS: Duration = Duration::from_millis(90);
/// Тишина до просьбы и после неё.
const BEFORE_MS: usize = 200;
const AFTER_MS: usize = 1500;
/// Громкость речи. К ней, как и к тишине, прибавлено, сколько слов уже расслышано.
const LOUD: usize = 6000;

/// Просьба, сказанная вслух.
struct Speech {
    /// Как её отдаёт живой слух: строчными и без знаков.
    words: Vec<String>,
    /// Громкость каждого кадра.
    levels: Vec<usize>,
    /// Кадр, на котором хозяин договорил.
    end: usize,
}

impl Speech {
    fn of(phrase: &str) -> Self {
        let mut words = Vec::new();
        let mut loud = vec![false; BEFORE_MS / STEP_MS];
        let mut end = loud.len();
        let mut heard = Vec::new();
        for said in phrase.split_whitespace() {
            let word = said.trim_matches(|c: char| !c.is_alphanumeric());
            if !word.is_empty() {
                let ms = WORD_MS + LETTER_MS * word.chars().count();
                end = loud.len() + ms / STEP_MS;
                // Между звуками живой речи бывает почти тихо, а ровный звук слух через четыре секунды
                // счёл бы шумом.
                loud.push(false);
                loud.resize(end, true);
                heard.push(end + LAG_MS / STEP_MS);
                words.push(word.to_lowercase());
            }
            let pause = match said.chars().last() {
                Some('…') => FALTER_MS,
                Some(',' | '.' | ':' | ';' | '—' | '–') => COMMA_MS,
                _ => 0,
            };
            loud.resize(loud.len() + pause / STEP_MS, false);
        }
        loud.resize(end + AFTER_MS / STEP_MS, false);
        let level = |(at, loud): (usize, bool)| {
            let known = heard.iter().filter(|from| **from <= at).count();
            known + if loud { LOUD } else { 0 }
        };
        Self {
            words,
            levels: loud.into_iter().enumerate().map(level).collect(),
            end,
        }
    }
}

/// Слух, которому каждый кадр своей громкостью говорит, сколько слов уже отзвучало. Отдаёт он их как
/// живой: кусками, а конец фразы дочитывает, когда велят.
struct Hears {
    words: Vec<String>,
    /// Сколько слов отзвучало до этой фразы; `None`: она ещё не началась.
    past: Option<usize>,
    known: usize,
    /// Кадров этой фразы получено.
    fed: usize,
    /// До какого слова он сейчас читает и когда кончит.
    reads: usize,
    ready: Instant,
    /// Велено дочитать фразу.
    stopped: bool,
    said: String,
}

impl Hears {
    fn of(words: Vec<String>) -> Self {
        Self {
            words,
            past: None,
            known: 0,
            fed: 0,
            reads: 0,
            ready: Instant::now(),
            stopped: false,
            said: String::new(),
        }
    }

    /// Взяться за следующий кусок; прошлый, если ещё читается, идёт раньше.
    fn read_on(&mut self) {
        self.reads = self.known;
        self.ready = self.ready.max(Instant::now()) + READS;
    }
}

impl Recognizer for Hears {
    fn accept(&mut self, pcm: &[i16]) -> Result<(), EarError> {
        for frame in pcm.chunks(FRAME) {
            let level = frame.last().map_or(0, |s| usize::from(s.unsigned_abs()));
            self.known = (level % LOUD).min(self.words.len());
            self.past.get_or_insert(self.known);
            self.fed += 1;
            if self.fed.is_multiple_of(CHUNK) {
                self.read_on();
            }
        }
        Ok(())
    }
    fn partial(&mut self) -> Option<&str> {
        if Instant::now() >= self.ready {
            let past = self.past.unwrap_or(self.reads);
            self.said = self.words[past..self.reads.max(past)].join(" ");
        }
        (!self.said.is_empty()).then_some(self.said.as_str())
    }
    fn finalize(&mut self) -> Result<Option<Box<str>>, EarError> {
        self.read_up();
        thread::sleep(self.ready.saturating_duration_since(Instant::now()));
        let said = self.partial().map(Into::into);
        self.reset();
        Ok(said)
    }
    fn reset(&mut self) {
        *self = Self::of(std::mem::take(&mut self.words));
    }
    fn read_up(&mut self) -> Option<bool> {
        if !self.stopped {
            self.stopped = true;
            self.read_on();
        }
        Some(Instant::now() >= self.ready)
    }
}

/// Голос, который только помнит, что сказал.
#[derive(Default)]
struct Mute(Vec<String>);

impl Tts for Mute {
    fn begin(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.0.push(text.trim().to_owned());
        Ok(())
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }
    fn stop(&mut self) {}
}

fn frame(level: usize) -> AudioFrame {
    let level = i16::try_from(level).unwrap_or(i16::MAX);
    let wave = |i| if i % 4 < 2 { level } else { -level };
    (0..FRAME).map(wave).collect()
}

/// Просьба прозвучала один раз: что вышло.
fn say(scene: &Scene, phrase: &str, order: &[Backend], follows: bool) {
    let desk = Desk::lay(scene);
    let deeds = MemoryIntentLog::new();
    let cfg = TurnConfig {
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    let engine = desk
        .engine_as(cfg, deeds.clone())
        .with_judge(Box::new(crate::mind::asked::LiveJudge::default()));
    let speech = Speech::of(phrase);
    let ear = Ear::new(Hears::of(speech.words));
    let (happens, events) = channel();
    let tells = order.to_vec();
    let mut alfred = VoiceLoop::new(ear, engine, Mute::default(), Some(happens))
        .with_addressing(AddressingConfig::default())
        .with_brain(build_with_teller(order, &cfg, None, false))
        .with_teller(move || teller(&tells, &cfg, None))
        .with_follow(follows);
    alfred.warm_brain();

    let (sound, heard) = channel();
    let alfred = alfred.spawn(heard);
    let from = Instant::now();
    let mut line: Vec<(Duration, LoopEvent)> = Vec::new();
    let mut early = 0;
    for (n, level) in (0_u32..).zip(speech.levels) {
        thread::sleep((STEP * n).saturating_sub(from.elapsed()));
        if usize::try_from(n) == Ok(speech.end) {
            early = deeds.all().len();
        }
        let _ = sound.send(frame(level));
        line.extend(events.try_iter().map(|e| (from.elapsed(), e)));
    }
    // Звук кончился, а начатое Альфред доделает.
    drop(sound);
    while !alfred.is_finished() {
        match events.recv_timeout(STEP) {
            Ok(event) => line.push((from.elapsed(), event)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    line.extend(events.try_iter().map(|e| (from.elapsed(), e)));
    let Ok(alfred) = alfred.join() else {
        let _ = print_line("  Альфред упал");
        return;
    };

    let end = STEP * u32::try_from(speech.end).unwrap_or(u32::MAX);
    let times = Times::of(&line, end);
    let way = if follows {
        "по ходу"
    } else {
        "разом"
    };
    let _ = print_line(&format!("  {way}: {}", times.told()));
    let _ = print_line(&format!("    слышал: {}", heard_by(&line, end)));
    for (n, (deed, outcome)) in deeds.all().iter().enumerate() {
        let when = if n < early {
            "до конца"
        } else {
            "после"
        };
        let outcome = outcome.as_ref().map_or_else(|| "брошено".to_owned(), brief);
        let _ = print_line(&format!("    {when}: {} = {outcome}", brief(&deed.kind)));
    }
    let said = alfred.speaker().tts().0.join(" | ");
    let _ = print_line(&format!("    сказал: {said}"));
    let screen = desk.stage.desk();
    let titles = screen.stacked().unwrap_or_default().into_iter();
    let titles = titles.filter_map(|w| screen.window_title(w).ok().flatten());
    let titles = titles.collect::<Vec<_>>().join(" | ");
    let _ = print_line(&format!("    окна: {titles}"));
    let lacks = desk.lacks(&[]);
    if !lacks.is_empty() {
        let _ = print_line(&format!("    стол этого не умеет: {}", lacks.join("; ")));
    }
}

/// Как Альфред поделил звук на фразы и что решил о каждой; мс от последнего слова хозяина.
fn heard_by(line: &[(Duration, LoopEvent)], end: Duration) -> String {
    let told = line.iter().filter_map(|(at, event)| {
        let what = match event {
            LoopEvent::SpeechStarted => "начало",
            LoopEvent::SpeechEnded => "конец",
            LoopEvent::Ignored => "не нам",
            LoopEvent::NotUnderstood => "не понял",
            LoopEvent::BargeIn => "перебил",
            LoopEvent::Stopped => "стоп",
            LoopEvent::Speculating => "мозг начал",
            LoopEvent::BrainSent { reused: true } => "взял начатое",
            LoopEvent::BrainSent { .. } => "мозг спрошен",
            _ => return None,
        };
        let ms = i64::try_from(at.as_millis()).ok()? - i64::try_from(end.as_millis()).ok()?;
        Some(format!("{what} {ms}"))
    });
    told.collect::<Vec<_>>().join(", ")
}

/// Одной строкой и не длиннее, чем читают.
fn brief(thing: &impl std::fmt::Debug) -> String {
    let all = format!("{thing:?}");
    let mut cut: String = all.chars().take(220).collect();
    if cut.len() < all.len() {
        cut.push('…');
    }
    cut
}

/// Когда что было, мс от последнего слова хозяина; раньше него с минусом.
#[derive(Default)]
struct Times {
    deed: Option<i64>,
    word: Option<i64>,
    over: i64,
    /// Сколько раз мозг начинал думать, вместе с догадками, которые не пригодились.
    asked: usize,
}

impl Times {
    fn of(line: &[(Duration, LoopEvent)], end: Duration) -> Self {
        let ms = |d: Duration| i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
        let mut times = Self::default();
        let mut silence = 0;
        for (at, event) in line {
            let at = ms(*at) - ms(end);
            match event {
                LoopEvent::EndSilence { ms } => silence = i64::from(*ms),
                LoopEvent::FirstDeed { early, ms } => {
                    let ms = i64::from(*ms);
                    times.deed = Some(silence + if *early { -ms } else { ms });
                }
                LoopEvent::FirstAudioChunk { .. } => {
                    times.word.get_or_insert(at);
                }
                LoopEvent::Speculating
                | LoopEvent::BrainSent { reused: false }
                | LoopEvent::Telling { reused: false }
                | LoopEvent::Turn(TurnEvent::Round { n: 2.., .. }) => times.asked += 1,
                _ => {}
            }
            times.over = at;
        }
        times
    }

    fn told(&self) -> String {
        let at = |ms: Option<i64>| match ms {
            None => "нет".to_owned(),
            Some(ms) if ms < 0 => format!("за {} мс до конца фразы", -ms),
            Some(ms) => format!("через {ms} мс"),
        };
        format!(
            "первое дело {}, слово {}, всё {}, мозг начинал {}",
            at(self.deed),
            at(self.word),
            at(Some(self.over)),
            self.asked
        )
    }
}

/// Точка входа `--follow`.
pub(crate) fn run(file: &str, mut order: Vec<Backend>) -> ExitCode {
    // Платный ключ в замер не входит: каждая просьба стоила бы денег.
    order.retain(|b| *b != Backend::Anthropic);
    let Ok(text) = std::fs::read_to_string(file) else {
        return print_line("follow: файл просьб не прочитан");
    };
    crate::mind::programs::remember(&listed());
    for (scene, phrase) in read(text.trim_start_matches('\u{feff}')) {
        let _ = print_line(&format!("? [{}] {phrase}", scene.app));
        // Без имени Альфред чужих слов не слушает.
        let named = phrase.to_lowercase().contains("альфред");
        let said = if named {
            phrase
        } else {
            format!("Альфред, {phrase}")
        };
        for follows in [true, false] {
            say(&scene, &said, &order, follows);
        }
    }
    ExitCode::SUCCESS
}

/// Тот же прогон не на Windows: просьбы из файла `ALFRED_FOLLOW_FILE`, мозг из `PATH`.
#[cfg(test)]
#[test]
#[ignore = "стенд: нужен файл просьб и мозг"]
fn the_requests_of_a_file_are_said_aloud() {
    if let Ok(file) = std::env::var("ALFRED_FOLLOW_FILE") {
        assert_eq!(run(&file, vec![Backend::Claude]), ExitCode::SUCCESS);
    }
}
