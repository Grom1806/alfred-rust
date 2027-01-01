//! Способ сделать дело на сайте: как дойти, как заполнить, как отправить. Способ записывается
//! одной строкой и хранится в общей книге мастерства рядом со способами для программ.

use std::fmt;

/// Как дойти до страницы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Открыть адрес страницы сразу: самое быстрое.
    Direct,
    /// Пройти по меню от входа, как человек: медленнее, но не зависит от прямых адресов.
    Menu,
}

/// Чем заполнять поля.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// По подписи поля.
    Label,
    /// По устойчивому селектору, найденному при обходе.
    Selector,
}

/// Чем отправлять.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    /// Нажать кнопку сохранения.
    Button,
    /// Отправить форму из поля, как по Enter.
    Enter,
}

/// Способ целиком.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    /// Как дойти.
    pub reach: Route,
    /// Чем заполнять.
    pub fill: Fill,
    /// Чем отправлять.
    pub send: Dispatch,
}

impl Way {
    /// Все способы, от самых быстрых к медленным: дешёвый выигрывает среди равных.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let mut v = Vec::with_capacity(8);
        for reach in [Route::Direct, Route::Menu] {
            for fill in [Fill::Label, Fill::Selector] {
                for send in [Dispatch::Button, Dispatch::Enter] {
                    v.push(Self { reach, fill, send });
                }
            }
        }
        v
    }

    /// Прочитать из строки книги.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let mut reach = None;
        let (mut fill, mut send) = (None, None);
        for part in s.split(';') {
            match part.trim() {
                "reach=direct" => reach = Some(Route::Direct),
                "reach=menu" => reach = Some(Route::Menu),
                "fill=label" => fill = Some(Fill::Label),
                "fill=selector" => fill = Some(Fill::Selector),
                "send=button" => send = Some(Dispatch::Button),
                "send=enter" => send = Some(Dispatch::Enter),
                _ => return None,
            }
        }
        Some(Self {
            reach: reach?,
            fill: fill?,
            send: send?,
        })
    }
}

impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = if self.reach == Route::Direct {
            "direct"
        } else {
            "menu"
        };
        let l = if self.fill == Fill::Label {
            "label"
        } else {
            "selector"
        };
        let s = if self.send == Dispatch::Button {
            "button"
        } else {
            "enter"
        };
        write!(f, "reach={r};fill={l};send={s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn way_roundtrips_and_rejects_garbage() {
        for w in Way::all() {
            assert_eq!(Way::parse(&w.to_string()), Some(w));
        }
        assert_eq!(Way::all().len(), 8);
        assert_eq!(Way::parse("reach=direct;fill=label"), None);
        assert_eq!(Way::parse("reach=direct;fill=label;send=button;x=1"), None);
        assert_eq!(Way::parse("rm -rf"), None);
    }
}
