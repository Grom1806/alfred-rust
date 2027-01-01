//! Беседа на слух: фраза без имени это реплика собеседнику, и ход с руками её не видит. Сама
//! беседа, её паузы и конец считаются в [`crate::talk::Talk`], здесь только что в неё попадает.

use alfred_ear::{EarEvent, Recognizer};
use alfred_voice::Tts;

use super::{Front, Phase};
use crate::LoopEvent;
use crate::addressing::{Listen, listen_command, mentions_name};
use crate::listen::{OwnVoice, lock};
use crate::talk::{TalkHeard, farewell};

impl<R: Recognizer, T: Tts> Front<R, T> {
    /// Начать или кончить беседу. Недосказанное собеседнику уходит вместе с ней.
    pub(crate) fn talk(&mut self, on: bool) {
        let was = self.gate.talking();
        self.gate.talk(on);
        if self.gate.talking() == was {
            return;
        }
        self.talk_heard.clear();
        self.talk_draft = Box::default();
        if on {
            // Без правила «кому сказано» за нашим голосом до сих пор никто не следил.
            let mut ears = lock(&self.ears);
            if ears.probe.is_none() {
                ears.probe = self.speaker.tts().sound_probe();
            }
            let speaks = ears.ear.is_speaking();
            drop(ears);
            self.reclaim();
            if speaks {
                self.note_talk(TalkHeard::Started);
            }
        }
        self.emit(LoopEvent::Talking { on });
    }

    /// Идёт ли беседа. «Стоп» и «не слушай» кончают её сами, пока цикл занят ответом.
    pub(crate) const fn is_talking(&self) -> bool {
        self.gate.talking()
    }

    /// Собеседник думает над ответом (зовётся после [`Front::begin_turn`]): `on`, если начало речи
    /// хозяина его отменяет. Первое же слово вслух, как и конец хода, это снимает.
    pub(crate) fn yields(&self, on: bool) {
        lock(&self.ears).yields = on.then(|| self.cancel.clone());
    }

    /// Прозвучало ли в этом ходе хоть слово. Отменённый до первого слова ответ хозяин не слышал.
    #[cfg(any(feature = "brain", test))]
    pub(crate) const fn has_spoken(&self) -> bool {
        self.first_reported
    }

    pub(super) fn note_talk(&mut self, heard: TalkHeard) {
        if self.gate.talking() {
            self.talk_heard.push_back(heard);
        }
    }

    /// Фраза ушла обычным путём, руками. На вопрос ответит она же, поэтому следующее «да» без имени
    /// снова только реплика.
    pub(super) fn leaves_talk(&mut self, pos: u64) {
        if self.gate.talking() {
            self.gate.expect_answer(false);
            self.talk_heard.push_back(TalkHeard::Called { at: pos });
        }
    }

    /// Фраза беседы без имени, часть или итог.
    pub(super) fn reply(&mut self, event: &EarEvent, pos: u64, voice: OwnVoice) {
        // Зазвучал наш голос: в микрофоне может быть он сам, и слышно только сказанное до него.
        let clean = match voice {
            OwnVoice::Sounding => false,
            OwnVoice::Quiet { ended } => !self.gate.spoken_over(Some(ended)),
            OwnVoice::Unknown => !self.gate.spoken_over(None),
        };
        let said = match event {
            EarEvent::Partial {
                text,
                stable: false,
            } if clean => {
                self.talk_draft.clone_from(text);
                return;
            }
            EarEvent::Final { text } => {
                let draft = std::mem::take(&mut self.talk_draft);
                if clean { text.clone() } else { draft }
            }
            _ => return,
        };
        if said.is_empty() {
            self.emit(LoopEvent::Ignored);
        } else if listen_command(&said) == Some(Listen::Sleep) {
            if self.phase != Phase::Idle {
                self.barge_in();
            }
            self.fall_asleep();
        } else if let Some(bye) = farewell(&said) {
            self.note_talk(TalkHeard::Bye(bye));
        } else {
            self.note_talk(TalkHeard::Said {
                text: said,
                at: pos,
            });
        }
    }

    /// Фразы без имени, которые окно разговора успело принять до беседы, а ход не успел взять:
    /// руками их исполнять уже нельзя.
    fn reclaim(&mut self) {
        let at = self.samples();
        let mut alts = std::mem::take(&mut self.alts);
        let mut audios = std::mem::take(&mut self.audios);
        for event in std::mem::take(&mut self.pending) {
            match event {
                EarEvent::Partial { .. } => {}
                EarEvent::SpeechStarted | EarEvent::SpeechEnded => self.pending.push_back(event),
                EarEvent::Final { text } => {
                    let (alt, audio) = (alts.pop_front(), audios.pop_front());
                    if mentions_name(&text) {
                        self.pending.push_back(EarEvent::Final { text });
                        self.alts.extend(alt);
                        self.audios.extend(audio);
                    } else {
                        self.talk_heard.push_back(TalkHeard::Said { text, at });
                    }
                }
            }
        }
    }
}
