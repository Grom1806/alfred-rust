//! Ответы о программах: из каталога и установленных.

use alfred_domain::{ActionOutcome, FailReason};
use alfred_exec::{Detail, PackageFound};

use super::common;

/// Что нашлось. Одна найденная это уже вопрос: так говорит план мозга, а фразу хозяина движок
/// спрашивает сам.
pub(super) fn find_package(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(said) = common(outcome, "есть ли такая программа") {
        return said;
    }
    match detail {
        Some(Detail::Package(PackageFound::One(pack))) => super::ask::about(pack),
        Some(Detail::Package(PackageFound::Already(name))) => format!("{name} уже стоит."),
        Some(Detail::Package(PackageFound::Nameless(name))) => format!(
            "Нашёл в Магазине Microsoft «{name}», но издателя узнать не смог, поэтому не ставлю: подделку было бы не отличить."
        ),
        Some(Detail::Package(PackageFound::Kept(name, why))) => {
            format!("{name} удалять не стану: {why}.")
        }
        Some(Detail::Package(PackageFound::Later(name))) => {
            format!("Про {name} спрошу, когда ответите о первой программе.")
        }
        Some(Detail::Package(PackageFound::Several(count, names))) => {
            let more = if *count > names.len() {
                " и другие"
            } else {
                ""
            };
            format!(
                "Нашёл несколько: {}{more}. Скажите, какую поставить.",
                names.join("; ")
            )
        }
        _ => match outcome {
            ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => {
                format!("Не смог поискать программу: {detail}.")
            }
            _ => "Такой программы в каталоге нет.".to_owned(),
        },
    }
}

/// Что нашлось среди установленных.
pub(super) fn find_installed(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    match detail {
        Some(Detail::Package(PackageFound::Several(count, names))) => {
            let more = if *count > names.len() {
                " и другие"
            } else {
                ""
            };
            format!(
                "Установлено похожее: {}{more}. Скажите полное название, какую удалить.",
                names.join("; ")
            )
        }
        None if matches!(outcome, ActionOutcome::Failed(FailReason::NotFound)) => {
            "Среди установленных такой программы не нашёл.".to_owned()
        }
        _ => find_package(outcome, detail),
    }
}

/// Началось ли удаление.
pub(super) fn removing(outcome: &ActionOutcome, name: &str) -> String {
    match common(outcome, "началось ли удаление") {
        Some(said) => said,
        None if outcome.is_success() => format!(
            "Удаляю {name}. Если откроется окно удаления или Windows спросит разрешение, ответьте сами. Скажу, когда закончу."
        ),
        None => match outcome {
            ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => {
                format!("{name} не удаляю: {detail}.")
            }
            _ => format!("Удаление {name} не началось."),
        },
    }
}
