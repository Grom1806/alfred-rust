//! Какое устройство вывода хозяин назвал: «наушники», «колонки».

use alfred_domain::SoundOut;

use crate::error::SystemError;

/// Вид устройства, как его называет сама Windows (`EndpointFormFactor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Speakers,
    Headphones,
    Other,
}

/// Включённое устройство вывода.
#[derive(Debug, Clone)]
pub(crate) struct OutputDevice {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) form: Form,
}

/// Гарнитуры по USB и Bluetooth часто называют себя колонками, поэтому решает и имя.
const ON_HEAD: &[&str] = &[
    "headphone",
    "headset",
    "earphone",
    "earbud",
    "buds",
    "airpods",
    "hands-free",
    "kopfhörer",
    "наушник",
    "гарнитур",
];

impl OutputDevice {
    fn is(&self, out: SoundOut) -> bool {
        let name = self.name.to_lowercase();
        let on_head = self.form == Form::Headphones || ON_HEAD.iter().any(|s| name.contains(s));
        match out {
            SoundOut::Headphones => on_head,
            SoundOut::Speakers => !on_head && self.form == Form::Speakers,
        }
    }
}

/// Единственное подходящее устройство. Подходит и нынешнее `now`: менять нечего. Несколько других:
/// наугад не переключаем, звук ушёл бы туда, где хозяин его не слышит.
pub(crate) fn pick(
    out: SoundOut,
    now: &str,
    devices: Vec<OutputDevice>,
) -> Result<String, SystemError> {
    let mut fit: Vec<_> = devices.into_iter().filter(|d| d.is(out)).collect();
    if fit.iter().any(|d| d.id == now) {
        return Ok(now.to_owned());
    }
    match (fit.pop(), fit.is_empty()) {
        (Some(one), true) => Ok(one.id),
        (Some(_), false) => Err(SystemError::Invalid("подходит несколько устройств")),
        (None, _) => Err(SystemError::Invalid("такого устройства сейчас нет")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headphones_are_told_from_speakers_and_nothing_is_guessed() {
        let dev = |id: &str, name: &str, form| OutputDevice {
            id: id.into(),
            name: name.into(),
            form,
        };
        let all = vec![
            dev("a", "Динамики (Realtek(R) Audio)", Form::Speakers),
            dev("b", "Динамики (USB Gaming Headset)", Form::Speakers),
            dev("c", "DELL (NVIDIA High Definition Audio)", Form::Other),
        ];
        let ask = |out, now, list: &[OutputDevice]| pick(out, now, list.to_vec()).ok();
        assert_eq!(ask(SoundOut::Headphones, "a", &all).as_deref(), Some("b"));
        assert_eq!(ask(SoundOut::Speakers, "b", &all).as_deref(), Some("a"));
        assert_eq!(ask(SoundOut::Headphones, "a", &all[..1]), None);
        let mut two = all;
        two.push(dev("d", "Наушники (Buds)", Form::Headphones));
        assert_eq!(ask(SoundOut::Headphones, "a", &two), None);
        assert_eq!(ask(SoundOut::Headphones, "d", &two).as_deref(), Some("d"));
    }
}
