//! Библиотека ONNX Runtime с ПК хозяина: одна на процесс, общая для всех моделей слуха.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use ort::environment::Environment;
use ort::session::Session;

use crate::EarError;

/// Среда на весь процесс: вторая невозможна, первая загруженная библиотека служит всем.
static ENV: Mutex<Option<Environment>> = Mutex::new(None);

/// Загрузить библиотеку (`onnxruntime.dll`), если ещё не загружена. Телеметрия выключена.
///
/// Только абсолютный путь к существующему файлу: иначе DLL ищется по системным путям и её можно
/// подменить.
fn environment(library: &Path) -> Result<Environment, EarError> {
    const BROKEN: EarError = EarError::Backend("onnx: библиотека не загрузилась");
    if !library.is_absolute() || !library.is_file() {
        return Err(EarError::Backend(
            "onnx: нужен абсолютный путь к onnxruntime.dll",
        ));
    }
    let mut env = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(env) = env.as_ref() {
        return Ok(env.clone());
    }
    let made = ort::init_from(library)
        .map_err(|_| BROKEN)?
        .with_telemetry(false)
        .build()
        .map_err(|_| BROKEN)?;
    *env = Some(made.clone());
    Ok(made)
}

/// Открыть модель. Потоки не крутятся вхолостую: в покое модель не тратит процессор.
pub(crate) fn session(library: &Path, model: &Path, threads: usize) -> Result<Session, EarError> {
    const FAIL: EarError = EarError::Backend("onnx: модель не загрузилась");
    let env = environment(library)?;
    Session::builder(&env)
        .map_err(|_| FAIL)?
        .with_intra_threads(threads)
        .map_err(|_| FAIL)?
        .with_intra_op_spinning(false)
        .map_err(|_| FAIL)?
        .commit_from_file(model)
        .map_err(|_| FAIL)
}
