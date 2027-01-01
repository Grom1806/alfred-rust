//! Звонок будильника и таймера на динамике Windows.

use alfred_run::{Around, Horn, Ring, RingNews};
use alfred_voice::stream::AudioSink as _;
use alfred_voice::{Manner, SoundProbe};

use super::tts::{PlayerSink, open_player};

/// Столько без мыши и клавиатуры, и хозяин, видимо, спит: фильм на весь экран остался с вечера, а
/// разбудить надо, секунд.
const ASLEEP: u64 = 2 * 3600;

/// Свой динамик: голос и звонок обрывают каждый себя.
struct Bell(PlayerSink);

impl Horn for Bell {
    fn play(&mut self, pcm: &[i16]) {
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        // Динамик мог пропасть на прошлом ударе; к этому он, может быть, уже нашёлся.
        self.0.fresh();
        self.0.play_pcm16(&bytes);
    }

    fn stop(&mut self) {
        self.0.stop();
    }
}

/// За компьютером никого: утром звонок нужен как раз тогда, и ничему он не мешает.
fn is_alone() -> bool {
    let idle = alfred_windows::machine_state().idle_secs;
    idle.is_some_and(|secs| secs >= ASLEEP)
}

/// Перед хозяином игра, фильм или показ на весь экран: окно звонка появится после них.
pub(super) fn is_full() -> bool {
    alfred_windows::machine_state().fullscreen && !is_alone()
}

/// Игра, фильм, показ или звонок: звонок остаётся не громче реплики. Запертый экран сюда не входит.
fn in_the_way() -> bool {
    is_full() || (alfred_windows::display_required() && !is_alone())
}

/// Звонок с громкостью голоса; удары ждут, пока голос звучит.
pub(super) fn make(manner: &Manner, voice: Option<SoundProbe>) -> Ring {
    let around = Around {
        manner: manner.clone(),
        voice,
        busy: Box::new(in_the_way),
    };
    let ring = Ring::new(around, || {
        let player = open_player()
            .inspect_err(|e| eprintln!("звонок: динамик не открылся ({e})"))
            .ok()?;
        Some(Box::new(Bell(player)) as Box<dyn Horn>)
    });
    ring.said(|news| match news {
        RingNews::Started { .. } => eprintln!("звонок: звенит"),
        RingNews::Hushed => eprintln!("звонок: погашен"),
        RingNews::Missed => eprintln!("звонок: не услышали"),
    });
    ring
}
