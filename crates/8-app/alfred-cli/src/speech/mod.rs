//! Голос в сборе: микрофон, речь, задержки, запись фраз для дообучения.

#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod face;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod first;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod hearing;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod io;
#[cfg(feature = "voice")]
pub(crate) mod latency;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod old_alfred;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod panes;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod quiet;
#[cfg(all(feature = "voice", any(windows, test)))]
pub(crate) mod train;
pub(crate) mod voice;
#[cfg(feature = "voice")]
pub(crate) mod wav;
