//! Который здесь час.

use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// Насколько здешнее время впереди Гринвича, в секундах, с учётом летнего.
pub(crate) fn offset() -> f64 {
    const DAYLIGHT: u32 = 2;
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: Windows заполняет структуру, которая живёт весь вызов.
    let now = unsafe { GetTimeZoneInformation(&raw mut zone) };
    let more = if now == DAYLIGHT {
        zone.DaylightBias
    } else {
        zone.StandardBias
    };
    -f64::from(zone.Bias + more) * 60.0
}
