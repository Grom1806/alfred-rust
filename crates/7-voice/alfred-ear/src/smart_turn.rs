//! Судья конца фразы на модели Smart Turn v3.2 (pipecat-ai, BSD-2, ≈8 МБ, ONNX, ЦП).
//!
//! Вход модели: `input_features` формы `[1, 80, 800]` (лог-мел последних 8 с, см. [`crate::mel`]),
//! выход: одно число, вероятность «фраза закончена». Файл модели и библиотеку ONNX Runtime
//! (`onnxruntime.dll`, путь в `ORT_DYLIB_PATH`) даёт владелец: этот крейт ничего не качает.
//!
//! Официальный файл модели лежит и в пакете `pipecat-ai` на `PyPI` (BSD-2, 8,7 МБ). Проверено с
//! ним в Linux: ответ расходится с эталоном pipecat меньше чем на 0,01. Под Windows не проверено.
//! По замеру 22.12 судья слишком часто закрывает незаконченные русские фразы: держать выключенным.

use std::path::Path;

use ort::session::Session;
use ort::value::Tensor;

use crate::mel::{FRAMES, LogMel, MELS};
use crate::runtime::session;
use crate::{EarError, TurnJudge};

/// Судья на ONNX Runtime.
pub struct SmartTurn {
    session: Session,
    mel: LogMel,
}

impl std::fmt::Debug for SmartTurn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmartTurn").finish_non_exhaustive()
    }
}

impl SmartTurn {
    /// Загрузить библиотеку ONNX Runtime (`runtime`: путь к `onnxruntime.dll`) и модель `.onnx`.
    /// Один поток: судья не должен мешать распознаванию; телеметрия ONNX Runtime выключена.
    /// `runtime` должен быть абсолютным путём к существующему файлу.
    pub fn load(runtime: &Path, model: &Path) -> Result<Self, EarError> {
        Ok(Self {
            session: session(runtime, model, 1)?,
            mel: LogMel::new(),
        })
    }
}

impl TurnJudge for SmartTurn {
    fn complete(&mut self, tail: &[i16]) -> Option<f32> {
        let feats = self.mel.compute(tail).to_vec();
        let input = Tensor::from_array(([1usize, MELS, FRAMES], feats)).ok()?;
        let outputs = self
            .session
            .run(ort::inputs!["input_features" => input])
            .ok()?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().ok()?;
        data.first().copied().filter(|p| p.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Настоящая модель против эталона pipecat. Нужны `ALFRED_ORT_DLL`, `ALFRED_SMART_TURN` и
    /// `SMART_TURN_PCM` (s16le, 16 кГц) с `SMART_TURN_WANT` (ответ эталона на тот же звук).
    #[test]
    #[ignore = "нужны файл модели и ONNX Runtime"]
    fn real_model_agrees_with_the_reference() {
        let var = |k: &str| std::env::var(k).unwrap();
        let mut judge = SmartTurn::load(
            Path::new(&var("ALFRED_ORT_DLL")),
            Path::new(&var("ALFRED_SMART_TURN")),
        )
        .unwrap();
        let pcm: Vec<i16> = std::fs::read(var("SMART_TURN_PCM"))
            .unwrap()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let want: f32 = var("SMART_TURN_WANT").parse().unwrap();
        let start = std::time::Instant::now();
        let got = judge.complete(&pcm).unwrap();
        eprintln!("ответ {got}, эталон {want}, {:?}", start.elapsed());
        assert!((got - want).abs() < 0.01, "{got} {want}");
    }

    #[test]
    fn relative_or_missing_runtime_is_refused() {
        assert!(SmartTurn::load(Path::new("onnxruntime.dll"), Path::new("m.onnx")).is_err());
        assert!(
            SmartTurn::load(
                Path::new("/нет/такого/onnxruntime.dll"),
                Path::new("m.onnx")
            )
            .is_err()
        );
    }
}
