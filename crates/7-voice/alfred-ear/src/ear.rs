//! Слух целиком: детектор конца фразы + распознаватель + стабилизатор.

use crate::turn_judge::{JUDGE_WINDOW, TurnJudge, TurnPolicy};
use crate::vad::{EndOfTurn, FRAME, FRAME_MS, VadConfig, VadEvent};
use crate::{Cleaner, EarError, EarEvent, Pending, Recognizer, SecondRecognizer, Stabilizer};

/// Сколько звука помнить до начала речи, отсчётов (500 мс): тихое начало
/// слова детектор замечает поздно, а теряться оно не должно.
pub const PREROLL: usize = 8000;

/// Самый длинный отрезок, который копится для второго распознавателя: 20 с. Длиннее — второго
/// мнения нет (оно нужно для команд, а не для диктовки).
const MAX_UTTERANCE: usize = 16_000 * 20;

/// Столько тишины внутри фразы, и распознаватель дочитывает её сразу: хозяин, похоже, договорил.
const READ_UP_MS: u32 = 200;
/// Длиннее фразу раньше конца не дочитывают: заговорит хозяин снова, её слушать с начала. Секунду речи
/// распознаватель разбирает за десятую долю.
const READ_UP_LONGEST: usize = 16_000 * 16;
/// Сколько раз за фразу: дальше это не паузы, а прерывистый шум.
const READ_UPS: u8 = 6;
/// Короче этого тихий звук в паузе не слово, а щелчок, мс.
const FAINT_MS: u32 = 40;

/// Потоковый слух. Транспорт звука не важен: вызывающий сам режет поток на срезы.
///
/// Слух не выключается, пока Альфред говорит (рычаг 7): [`EarEvent::SpeechStarted`]
/// приходит сразу, как только детектор услышал речь, даже во время нашего синтеза.
/// Это барж-ин: получив событие, вызывающий обязан сразу остановить синтез
/// (отменить `Speaker`) и запустить `CancelToken` хода. Вычитание эха своего голоса
/// делает слой захвата звука, не этот крейт.
pub struct Ear<R: Recognizer> {
    rec: R,
    vad: EndOfTurn,
    stab: Stabilizer,
    preroll: Vec<i16>,
    scratch: Vec<VadEvent>,
    /// Чистка звука для детектора речи (если включена). Распознаватель слышит звук как есть.
    cleaner: Option<Cleaner>,
    clean_buf: Vec<i16>,
    /// Дочитывание фразы в паузе.
    read: ReadUp,
    /// Второй распознаватель целых отрезков.
    second: Option<Box<dyn SecondRecognizer>>,
    /// Звук текущей фразы с её начала.
    utterance: Vec<i16>,
    /// Отрезок слишком длинный: второго мнения по этой фразе не будет.
    utterance_overflow: bool,
    pending: Option<Pending>,
    /// Копить звук фразы для банка голоса и отдавать его через [`Ear::take_audio`].
    capture: bool,
    /// Звук последней законченной фразы (отдаётся один раз).
    finished: Option<Vec<i16>>,
    /// Конец фразы по смыслу (выключен, пока не подключён).
    judge: Option<Judge>,
}

/// Хозяин замолчал посреди фразы или договорил: распознаватель кончает её, не дожидаясь конца.
#[derive(Debug, Default)]
struct ReadUp {
    /// `Some(false)`: дочитывает, `Some(true)`: дочитал. Нового звука он в это время не получает.
    done: Option<bool>,
    /// Пауза после прошлого кадра, как её видит детектор речи, мс.
    pause: u32,
    /// Сколько подряд не слышно совсем ничего, даже слов вполголоса, мс.
    hush: u32,
    /// Сколько подряд длится звук тише речи, но громче шума, мс.
    faint: u32,
    /// Сколько раз уже дочитывал эту фразу.
    times: u8,
    /// Сколько слов расслышал, прежде чем фразу начали слушать заново.
    known: usize,
}

/// Сколько мс в целых кадрах куска из `len` отсчётов.
fn millis(len: usize) -> u32 {
    u32::try_from(len / FRAME)
        .unwrap_or(u32::MAX)
        .saturating_mul(FRAME_MS)
}

/// Судья, его правила и хвост звука (≤ 8 с, копится только во время речи).
struct Judge {
    model: Box<dyn TurnJudge>,
    policy: TurnPolicy,
    tail: Vec<i16>,
    /// Эту паузу судью уже спрашивали.
    asked: bool,
    /// Судья сократил ожидание: при возобновлении речи вернуть обычное.
    cut: bool,
}

impl<R: Recognizer + std::fmt::Debug> std::fmt::Debug for Ear<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ear")
            .field("rec", &self.rec)
            .field("vad", &self.vad)
            .field("cleaner", &self.cleaner.is_some())
            .field("second", &self.second.is_some())
            .finish_non_exhaustive()
    }
}

impl<R: Recognizer> Ear<R> {
    /// Слух с параметрами по умолчанию (конец фразы через 600 мс тишины).
    pub fn new(rec: R) -> Self {
        Self::with_config(rec, VadConfig::default())
    }

    /// Слух с заданным детектором.
    pub fn with_config(rec: R, cfg: VadConfig) -> Self {
        Self {
            rec,
            vad: EndOfTurn::with_config(cfg),
            stab: Stabilizer::new(),
            preroll: Vec::with_capacity(PREROLL + crate::FRAME),
            scratch: Vec::with_capacity(4),
            cleaner: None,
            clean_buf: Vec::new(),
            read: ReadUp::default(),
            second: None,
            utterance: Vec::new(),
            utterance_overflow: false,
            pending: None,
            capture: false,
            finished: None,
            judge: None,
        }
    }

    /// Включить чистку звука (убрать сдвиг нуля, подтянуть тихий голос, ограничить пики,
    /// приглушить шум). По чистому звуку детектор узнаёт речь, а распознавателям идёт звук как
    /// есть: чистка приглушает тихие слоги рядом с громкими, и далёкий голос теряет слова.
    #[must_use]
    pub fn with_cleaner(mut self, cleaner: Cleaner) -> Self {
        self.cleaner = Some(cleaner);
        self
    }

    /// Подключить второй распознаватель: после конца фразы ему уходит весь отрезок, ответ
    /// забирается через [`Ear::take_pending`]. Основной путь его не ждёт.
    #[must_use]
    pub fn with_second(mut self, second: Box<dyn SecondRecognizer>) -> Self {
        self.second = Some(second);
        self
    }

    /// Подключить судью конца фразы по смыслу (Smart Turn). Он только сокращает ожидание:
    /// сказал «закончено» — фраза кончается сразу; иначе действует обычная пауза.
    #[must_use]
    pub fn with_turn_judge(mut self, model: Box<dyn TurnJudge>, policy: TurnPolicy) -> Self {
        self.judge = Some(Judge {
            model,
            policy,
            tail: Vec::new(),
            asked: false,
            cut: false,
        });
        self
    }

    /// Включить копилку звука фраз для банка голоса. Это тот же звук, что слышит распознаватель,
    /// без чистки. Лишних выделений на кадр нет: буфер фразы растёт как и для второго слуха.
    #[must_use]
    pub fn with_audio_capture(mut self) -> Self {
        self.capture = true;
        self
    }

    /// Включить или выключить копилку на ходу.
    pub fn set_audio_capture(&mut self, on: bool) {
        self.capture = on;
        if !on {
            self.finished = None;
        }
    }

    /// Звук последней законченной фразы; отдаётся один раз. Пусто, если копилка выключена
    /// или фраза длиннее 20 с.
    pub fn take_audio(&mut self) -> Option<Vec<i16>> {
        self.finished.take()
    }

    /// Ответ второго распознавателя по последней законченной фразе (отдаётся один раз).
    pub fn take_pending(&mut self) -> Option<Pending> {
        self.pending.take()
    }

    /// Распознаватель (для проверок в тестах).
    pub fn recognizer(&self) -> &R {
        &self.rec
    }

    /// Сократить ожидание конца для текущей фразы (см. [`EndOfTurn::set_fast_end`]).
    pub fn set_fast_end(&mut self, ms: Option<u32>) {
        self.vad.set_fast_end(ms);
    }

    /// Сколько мс тишины ждали перед концом последней фразы.
    pub const fn last_end_ms(&self) -> u32 {
        self.vad.last_end_ms()
    }

    /// Пауза внутри незаконченной фразы, мс (см. [`EndOfTurn::pause_ms`]).
    pub fn pause_ms(&self) -> u32 {
        self.vad.pause_ms()
    }

    /// Дочитана ли фраза в этой паузе. `Some(true)`: частичный текст это уже все её слова.
    /// `Some(false)`: последние вот-вот придут. `None`: хозяин говорит, или раньше конца
    /// распознаватель не дочитывает.
    pub const fn caught_up(&self) -> Option<bool> {
        self.read.done
    }

    /// Идёт ли речь.
    pub fn is_speaking(&self) -> bool {
        self.vad.is_speaking()
    }

    /// Подать звук (PCM 16 бит, моно, 16 кГц, любая длина). События дописываются в `out`.
    ///
    /// При ошибке распознавателя слух сбрасывается: следующая фраза начнётся с чистого листа.
    pub fn push(&mut self, pcm: &[i16], out: &mut Vec<EarEvent>) -> Result<(), EarError> {
        let r = if let Some(cleaner) = self.cleaner.as_mut() {
            // Звук правится в своей копии: чужой кадр не трогаем, память переиспользуется.
            let mut buf = std::mem::take(&mut self.clean_buf);
            buf.clear();
            buf.extend_from_slice(pcm);
            cleaner.process(&mut buf);
            let sounded = cleaner.sounded();
            let r = self.push_inner(pcm, &buf, sounded, out);
            self.clean_buf = buf;
            r
        } else {
            self.push_inner(pcm, pcm, false, out)
        };
        if r.is_err() {
            self.reset();
        }
        r
    }

    /// Бросить текущую фразу без событий (например, по «стоп» или смене устройства).
    pub fn reset(&mut self) {
        self.rec.reset();
        self.vad.reset();
        self.stab.reset();
        self.read = ReadUp::default();
        self.preroll.clear();
        self.scratch.clear();
        self.utterance.clear();
        self.utterance_overflow = false;
        self.pending = None;
        self.finished = None;
        if let Some(c) = self.cleaner.as_mut() {
            c.reset();
        }
        if let Some(j) = self.judge.as_mut() {
            j.tail.clear();
            j.asked = false;
        }
    }

    /// `pcm` слышат распознаватели, `clean` (тот же отрезок после чистки) детектор речи, `sounded`:
    /// в нём было что-то громче шума.
    fn push_inner(
        &mut self,
        pcm: &[i16],
        clean: &[i16],
        sounded: bool,
        out: &mut Vec<EarEvent>,
    ) -> Result<(), EarError> {
        if pcm.is_empty() {
            return Ok(());
        }
        let was_speaking = self.vad.is_speaking();
        if was_speaking {
            if self.read.done.is_none() {
                self.rec.accept(pcm)?;
            }
            self.keep_utterance(pcm);
        } else {
            self.keep_preroll(pcm);
        }
        if was_speaking {
            self.keep_tail(pcm);
        }
        self.scratch.clear();
        let scratch = &mut self.scratch;
        self.vad.push(clean, |e| scratch.push(e));

        let mut fed = was_speaking;
        for i in 0..self.scratch.len() {
            match self.scratch[i] {
                VadEvent::SpeechStarted => {
                    self.start_tail();
                    self.stab.speech_started(out);
                    self.read = ReadUp::default();
                    self.utterance.clear();
                    self.utterance_overflow = false;
                    if !self.preroll.is_empty() {
                        self.rec.accept(&self.preroll)?;
                        self.utterance.append(&mut self.preroll);
                    }
                    fed = true;
                }
                VadEvent::SpeechEnded => {
                    self.end_tail();
                    // Кусок длиннее самой тишины мог начаться с новых слов.
                    if self.read.done.is_some() && millis(pcm.len()) > self.vad.last_end_ms() {
                        self.hear_again()?;
                    }
                    if fed {
                        self.poll_partial(out);
                    }
                    self.stab.speech_ended(out);
                    // Второй распознаватель стартует до финала основного: работают параллельно.
                    self.submit_second();
                    let fin = self.rec.finalize()?;
                    self.stab.finish(fin.as_deref(), out);
                    self.read = ReadUp::default();
                    fed = false;
                }
            }
        }
        if fed {
            self.read_up(millis(pcm.len()), sounded)?;
            self.poll_partial(out);
        }
        self.ask_judge();
        Ok(())
    }

    /// Новая фраза: хвост судьи начинается с предзаписи (она уже в `preroll`).
    fn start_tail(&mut self) {
        let pre = &self.preroll;
        if let Some(j) = self.judge.as_mut() {
            j.tail.clear();
            j.tail.extend_from_slice(pre);
            j.asked = false;
        }
    }

    fn end_tail(&mut self) {
        if let Some(j) = self.judge.as_mut() {
            j.tail.clear();
            j.asked = false;
        }
    }

    /// Хвост судьи: последние 8 с; память не растёт.
    fn keep_tail(&mut self, pcm: &[i16]) {
        if let Some(j) = self.judge.as_mut() {
            j.tail.extend_from_slice(pcm);
            if j.tail.len() > JUDGE_WINDOW {
                let drop = j.tail.len() - JUDGE_WINDOW;
                j.tail.drain(..drop);
            }
        }
    }

    /// Раз за паузу спросить судью; «закончено» — сократить ожидание до ближайшего кадра.
    fn ask_judge(&mut self) {
        let pause = self.vad.pause_ms();
        let Some(j) = self.judge.as_mut() else {
            return;
        };
        if pause == 0 {
            j.asked = false; // речь пошла дальше: следующая пауза спросится заново
            if std::mem::take(&mut j.cut) {
                self.vad.set_fast_end(None);
            }
            return;
        }
        if j.asked || pause < j.policy.probe_ms || !self.vad.is_speaking() {
            return;
        }
        j.asked = true;
        if j.model
            .complete(&j.tail)
            .is_some_and(|p| p >= j.policy.accept)
        {
            j.cut = true;
            self.vad.set_fast_end(Some(pause));
        }
    }

    fn poll_partial(&mut self, out: &mut Vec<EarEvent>) {
        // Фраза, начатая заново, ещё не дочитана до прежнего места: её начало уже отдано.
        let known = match self.read.done {
            Some(true) => 0,
            _ => self.read.known,
        };
        if let Some(p) = (self.rec.partial()).filter(|p| p.split_whitespace().count() >= known) {
            self.stab.update(p, out);
            if self.read.done == Some(true) {
                // Дочитанный текст уже не изменится: второй такой же гипотезы не ждём.
                self.stab.update(p, out);
            }
        }
    }

    /// Дочитать фразу, когда хозяин замолчал. Заговорил снова, хоть и вполголоса: распознаватель
    /// слушает её с начала. `ms`: сколько звука только что подано, `sounded`: был ли он громче шума.
    fn read_up(&mut self, ms: u32, sounded: bool) -> Result<(), EarError> {
        let pause = self.vad.pause_ms();
        self.read.faint = if sounded { self.read.faint + ms } else { 0 };
        // Тихо весь кусок: пауза выросла не меньше, чем на него.
        let quiet = pause >= self.read.pause.saturating_add(ms) && self.read.faint < FAINT_MS;
        self.read.pause = pause;
        self.read.hush = if quiet { self.read.hush + ms } else { 0 };
        if self.read.done.is_some() && !quiet {
            return self.hear_again();
        }
        let first = self.read.done.is_none();
        if first
            && (self.read.hush < READ_UP_MS
                || self.read.times >= READ_UPS
                || self.utterance_overflow
                || self.utterance.len() > READ_UP_LONGEST)
        {
            return Ok(());
        }
        self.read.done = self.rec.read_up();
        self.read.times += u8::from(first);
        if self.read.done.is_none() {
            // Не вышло: эта фраза дослушивается как обычно.
            self.read.times = READ_UPS;
            if !first {
                return self.hear_again();
            }
        }
        Ok(())
    }

    /// Фразу распознаватель уже закончил, а она идёт дальше: начать её заново целиком.
    fn hear_again(&mut self) -> Result<(), EarError> {
        let words = self
            .rec
            .partial()
            .map_or(0, |p| p.split_whitespace().count());
        self.read.known = self.read.known.max(words);
        self.read.done = None;
        self.rec.reset();
        self.rec.accept(&self.utterance)
    }

    /// Копить звук фразы (в пределах `MAX_UTTERANCE`).
    fn keep_utterance(&mut self, pcm: &[i16]) {
        if self.utterance_overflow {
            return;
        }
        if self.utterance.len() + pcm.len() > MAX_UTTERANCE {
            self.utterance_overflow = true;
            self.utterance.clear();
            return;
        }
        self.utterance.extend_from_slice(pcm);
    }

    fn submit_second(&mut self) {
        if self.utterance_overflow || self.utterance.is_empty() {
            return;
        }
        if let Some(second) = self.second.as_mut() {
            self.pending = Some(second.submit(&self.utterance));
        }
        if self.capture {
            // Буфер уходит банку целиком, без копии; следующая фраза начнёт новый.
            self.finished = Some(std::mem::take(&mut self.utterance));
        } else {
            self.utterance.clear();
        }
    }

    /// Хвост тишины до начала речи: запас не больше `PREROLL`, память не растёт.
    fn keep_preroll(&mut self, pcm: &[i16]) {
        self.preroll.extend_from_slice(pcm);
        if self.preroll.len() > PREROLL {
            let drop = self.preroll.len() - PREROLL;
            self.preroll.drain(..drop);
        }
    }
}

#[cfg(test)]
mod second_tests;
#[cfg(test)]
mod tests;
