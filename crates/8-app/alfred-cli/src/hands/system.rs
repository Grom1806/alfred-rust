//! Руки в систему: настоящие (Windows) или подделка, которая ничего не делает с компьютером.

use alfred_domain::SystemOp;
use alfred_exec::{HandsError, SystemHands};

/// Настоящая система. Вне Windows просьба честно отвечает «служба недоступна».
pub(crate) struct ShellSystem;

impl SystemHands for ShellSystem {
    fn run(&self, op: SystemOp) -> Result<(), HandsError> {
        if let SystemOp::Autostart(on) = op {
            let data = crate::setup::data::process_data_dir().ok_or(HandsError::Unavailable)?;
            return crate::app::autostart::set(&data, on).map_err(|e| {
                eprintln!("автозапуск: {}", e.text());
                HandsError::Failed("автозапуск не изменился")
            });
        }
        #[cfg(windows)]
        {
            if alfred_windows::run_system_op(op) {
                Ok(())
            } else {
                Err(HandsError::Failed("система не приняла просьбу"))
            }
        }
        #[cfg(not(windows))]
        {
            let _ = op;
            Err(HandsError::Unavailable)
        }
    }

    fn call_off(&self) -> bool {
        #[cfg(windows)]
        {
            alfred_windows::call_off_power()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    fn facts(&self) -> Option<String> {
        #[cfg(windows)]
        {
            alfred_windows::machine_line()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn load(&self) -> Option<alfred_domain::LoadReport> {
        #[cfg(windows)]
        {
            alfred_windows::load_line()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}
