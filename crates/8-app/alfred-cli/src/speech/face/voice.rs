//! Голос с лицом: слова видны, пока звучат, а без голоса их читают.

use std::sync::atomic::Ordering;
use std::time::Instant;

use alfred_voice::{SoundProbe, Tts, VoiceError};

use super::hidden::Sight;
use super::{Cue, Face, Part, Post, lock};

/// Синтезатор, чьи слова видны на листе, пока звучат.
pub(crate) struct FacedTts<T> {
    inner: T,
    face: Option<Face>,
    /// Голос в этом ходе не открылся: слова хозяин только читает, и лист между ними не чистится.
    mute: bool,
    /// Слова этого хода уже были на лице: второй раз не показываем.
    shown: bool,
    /// Идёт рассказ: его слова видны в живом показе.
    telling: bool,
    /// Номер последней фразы рассказа.
    told: u64,
    /// Знает ли лицо, что голоса нет.
    knows_mute: Option<bool>,
}

/// Отметка фразы рассказа. Голос назвал её миг или бросил отметку: лицо узнаёт и то и другое.
struct Mark {
    face: Face,
    id: u64,
    at: Option<Instant>,
}

impl Mark {
    fn sounds(mut self, at: Instant) {
        self.at = Some(at);
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        let (id, at) = (self.id, self.at);
        self.face.post(Post::Sounds { id, at });
    }
}

impl<T> FacedTts<T> {
    pub(crate) const fn new(inner: T, face: Option<Face>) -> Self {
        Self {
            inner,
            face,
            mute: false,
            shown: false,
            telling: false,
            told: 0,
            knows_mute: None,
        }
    }

    fn start(&self) {
        if !self.mute && !self.shown && !self.telling {
            self.cue(Cue::SayStart);
        }
    }

    /// Показать фразу рассказа; отметка скажет, когда та зазвучит.
    fn phrase(&mut self, text: &str) -> Option<Mark> {
        let face = self.face.clone()?;
        self.told += 1;
        let id = self.told;
        let text = text.into();
        face.post(Post::Told { id, text });
        Some(Mark { face, id, at: None })
    }

    /// Рисует ли он к рассказу картину. Просили не рисовать: слова идут обычным ответом.
    fn draws(&self) -> bool {
        let hides = |face: &Face| face.hidden.hides(Part::Pictures);
        !self.face.as_ref().is_some_and(hides)
    }

    fn words(&self, text: &str) {
        if !self.shown {
            self.cue(Cue::Say(text.into()));
        }
    }

    fn cue(&self, cue: Cue) {
        if let Some(f) = &self.face {
            f.cue(cue);
        }
    }
}

impl<T: Tts> Tts for FacedTts<T> {
    fn begin(&mut self) -> Result<(), VoiceError> {
        self.start();
        self.inner.begin()
    }
    fn begin_for(&mut self, first_chunk: &str) -> Result<(), VoiceError> {
        self.start();
        // Прошлый ответ сорвался посередине: и этот скорее прочтут, чем услышат.
        let broke = self.inner.failed();
        let begun = self.inner.begin_for(first_chunk);
        self.mute = begun.is_err();
        let mute = broke || self.mute;
        if self.knows_mute.replace(mute) != Some(mute) {
            self.cue(Cue::Mute(mute));
        }
        if !(self.shown || self.telling)
            && let Some(why) = self.inner.excuse()
        {
            self.words(&why);
            self.cue(Cue::NewLine);
        }
        if self.mute && self.telling {
            // Отметка брошена сразу: фразу прочтут.
            drop(self.phrase(first_chunk));
        } else if self.mute {
            self.words(first_chunk);
        }
        begun
    }
    fn prepare(&mut self) {
        self.telling = false;
        self.inner.prepare();
    }
    fn prepare_show(&mut self) {
        self.telling = self.draws();
        if self.telling {
            self.inner.prepare_show();
        } else {
            self.inner.prepare();
        }
    }
    fn set_stock(&mut self, text: Option<&str>) {
        // Пометки снимает начало нового хода.
        self.mute &= text.is_some();
        self.shown &= text.is_some();
        self.telling &= text.is_some();
        self.inner.set_stock(text);
    }
    fn set_shown(&mut self) {
        self.shown = true;
    }
    fn new_line(&mut self) {
        if !self.shown {
            self.cue(Cue::NewLine);
        }
        self.inner.new_line();
    }
    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        self.words(text);
        self.inner.speak_chunk(text)
    }
    fn tell(&mut self, text: &str) -> Result<(), VoiceError> {
        let mark = self.draws().then(|| self.phrase(text)).flatten();
        let Some(mark) = mark else {
            return self.speak_chunk(text);
        };
        self.inner
            .speak_timed(text, Box::new(move |at| mark.sounds(at)))
    }
    fn draw(&mut self, line: &str) {
        if let Some(f) = self.face.as_ref().filter(|_| self.draws()) {
            f.post(Post::Draw(line.into()));
        }
    }
    fn is_drawn(&self) -> bool {
        self.face
            .as_ref()
            .is_some_and(|f| f.seen.drawn.load(Ordering::Relaxed))
    }
    fn has_shown(&self) -> bool {
        let at = self.face.as_ref().and_then(|face| *lock(&face.seen.figure));
        at.is_some_and(|at| at.elapsed() < Sight::RECENT)
    }
    fn end(&mut self) -> Result<(), VoiceError> {
        self.inner.end()
    }
    fn stop(&mut self) {
        self.cue(Cue::Hush);
        self.inner.stop();
    }
    fn silencer(&self) -> Option<alfred_voice::Silencer> {
        self.inner.silencer()
    }
    fn sound_probe(&self) -> Option<SoundProbe> {
        self.inner.sound_probe()
    }
    fn failed(&self) -> bool {
        self.inner.failed()
    }
    fn first_audio_after(&self) -> Option<std::time::Duration> {
        self.inner.first_audio_after()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::mpsc::sync_channel;

    use super::super::{Hidden, Seen, hidden::Thing};
    use super::*;

    /// Голос, который называет миг фразы, как только её получил.
    struct Prompt(Instant);

    impl Tts for Prompt {
        fn begin(&mut self) -> Result<(), VoiceError> {
            Ok(())
        }
        fn speak_chunk(&mut self, _: &str) -> Result<(), VoiceError> {
            Ok(())
        }
        fn speak_timed(&mut self, _: &str, sounds: alfred_voice::Sounds) -> Result<(), VoiceError> {
            sounds(self.0);
            Ok(())
        }
        fn end(&mut self) -> Result<(), VoiceError> {
            Ok(())
        }
        fn stop(&mut self) {}
    }

    #[test]
    fn the_face_learns_when_a_told_phrase_sounds() {
        let (tx, rx) = sync_channel(8);
        let seen = Seen::default();
        let now = Instant::now();
        let hidden = Hidden::default();
        let face = Face::new(tx, seen, hidden.clone());
        let mut tts = FacedTts::new(Prompt(now), Some(face));
        tts.prepare_show();
        tts.begin_for("Вот лиса.").unwrap();
        tts.tell("Вот лиса.").unwrap();
        tts.draw("use fox");
        let posts: Vec<_> = rx.try_iter().collect();
        assert!(matches!(
            &posts[..],
            [
                Post::Cue(Cue::Mute(false)),
                Post::Told { id: 1, .. },
                Post::Sounds { id: 1, at: Some(at) },
                Post::Draw(_)
            ] if *at == now
        ));
        // Картин он просил не показывать: рассказ идёт обычными словами.
        hidden.hide(Thing::Part(Part::Pictures));
        tts.prepare_show();
        tts.tell("Вот волк.").unwrap();
        tts.draw("use wolf");
        let posts: Vec<_> = rx.try_iter().collect();
        assert!(matches!(&posts[..], [Post::Cue(Cue::Say(_))]));
    }
}
