//! Проверки файла `hands.rs`.

use super::*;
use alfred_desktop::InvokeOutcome;

#[test]
fn timeout_is_a_normal_outcome_busy_is_an_error() {
    assert_eq!(
        action_result(Err(PoolFail::Timeout)),
        Ok(InvokeOutcome::TimedOut)
    );
    assert_eq!(
        action_result(Err(PoolFail::Busy)),
        Err(DesktopError::UiBusy)
    );
    assert_eq!(
        action_result(Err(PoolFail::Dead)),
        Err(DesktopError::Unavailable)
    );
}
