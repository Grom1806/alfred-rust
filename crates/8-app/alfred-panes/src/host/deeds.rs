//! Дела словами: найти окно, сделать в нём и с ним самим то, о чём просят, и ответить, что вышло.

use super::room::{Room, Shown, key_of, tell};
use crate::deed::{Deed, Deeds, Did, Size};
use crate::line::{Kind, Say};

impl Room {
    /// Сделать это в окне с этим именем.
    pub(super) fn deeds(&mut self, kind: Kind, name: &str, deeds: Deeds) {
        let now = self.now();
        // Имя бывает только у своего окна, плеер один.
        let name = if kind == Kind::Own { name } else { "" };
        let Some(shown) = self.find(&key_of(kind, name)) else {
            tell(&Say::Closed(kind.named(name)));
            return;
        };
        // Что накопилось раньше, к этой просьбе не относится.
        shown.speak();
        let was_front = shown.pane.window.is_front();
        // Прокрутку и само окно просят, чтобы увидеть. Остальное делается и в свёрнутом.
        if deeds.all.iter().any(is_to_see) {
            shown.pane.window.lift();
        }
        let mut outcome = shown.body.does(&deeds, now);
        outcome.missed.extend(deeds.bad);
        shown.freshen();
        for deed in deeds.all.iter().filter(|deed| deed.is_outer()) {
            let did = shown.does(deed, was_front);
            outcome.add(deed, did);
        }
        let mut asks = Vec::new();
        for say in shown.body.says() {
            match say {
                Say::Ask(phrase) => asks.push(phrase),
                say => shown.pass(&say),
            }
        }
        tell(&Say::Did {
            window: shown.which(),
            changed: outcome.changed,
            missed: outcome.missed,
            asks,
        });
    }
}

/// Просят ли это, чтобы посмотреть на окно.
fn is_to_see(deed: &Deed) -> bool {
    matches!(
        deed,
        Deed::Front | Deed::Size(_) | Deed::Move(_) | Deed::Scroll(_)
    )
}

impl Shown {
    /// Дело с самим окном.
    fn does(&mut self, deed: &Deed, was_front: bool) -> Did {
        let pane = &mut self.pane;
        let is_place = matches!(deed, Deed::Size(_) | Deed::Move(_) | Deed::Low);
        // Развёрнутое и свёрнутое Windows покажет сама, даже если в окне ещё ничего не нарисовано.
        let is_whole = matches!(deed, Deed::Size(Size::Full) | Deed::Low);
        if is_whole || is_place && pane.is_flying() {
            pane.land();
        }
        let did = match deed {
            Deed::Front if was_front => Did::Same,
            // Вперёд окно вышло раньше остальных дел.
            Deed::Front => Did::Done,
            Deed::Size(size) => pane.window.resize(*size, &self.body.manner()),
            Deed::Move(to) => pane.window.shift(*to),
            Deed::Pin(on) => pane.window.pin(*on),
            Deed::Low if pane.window.is_low() => Did::Same,
            Deed::Low => {
                pane.window.minimize();
                Did::Done
            }
            _ => Did::No,
        };
        pane.stale();
        did
    }
}
