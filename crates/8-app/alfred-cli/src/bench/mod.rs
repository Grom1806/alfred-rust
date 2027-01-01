//! Замеры: скорость рук, мозга, голоса и ввода. Хозяину в работе не нужны.

#[cfg(feature = "brain")]
pub(crate) mod brain;
#[cfg(all(any(windows, test), feature = "brain"))]
mod desk;
#[cfg(all(test, feature = "brain"))]
mod first;
#[cfg(all(any(windows, test), feature = "brain", feature = "voice"))]
pub(crate) mod follow;
#[cfg(windows)]
pub(crate) mod live;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod looks;
pub(crate) mod mouse_probe;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod think;
#[cfg(windows)]
pub(crate) mod timed;
pub(crate) mod ui;
#[cfg(feature = "voice")]
pub(crate) mod voice;
