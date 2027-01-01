//! Сверка с `_whisper_features.py` из pipecat 1.19.0 (числа сняты с него; дополнение в начале).

use super::*;

/// Тот же сигнал, что в эталоне: 1,5 с, две частоты, медленная огибающая.
fn reference_signal() -> Vec<i16> {
    (0..24_000)
        .map(|i| {
            let t = f64::from(i) / 16_000.0;
            let env = 0.5 + 0.5 * (std::f64::consts::TAU * 3.0 * t).sin();
            let v = 6000.0 * (std::f64::consts::TAU * 440.0 * t).sin() * env
                + 2500.0 * (std::f64::consts::TAU * 1700.0 * t).sin();
            v.round() as i16
        })
        .collect()
}

#[test]
fn matches_the_whisper_feature_extractor() {
    let mut m = LogMel::new();
    let f = m.compute(&reference_signal());
    assert_eq!(f.len(), MELS * FRAMES);
    let at = |c: usize, t: usize| f[c * FRAMES + t];
    for (mel, frame, want) in [
        (10, 750, 1.664_821_4),
        (30, 799, 0.421_085_63),
        (0, 700, -0.096_258_95),
        (0, 10, -0.096_258_95),
    ] {
        assert!(
            (at(mel, frame) - want).abs() < 1e-3,
            "{mel} {frame}: {}",
            at(mel, frame)
        );
    }
    let sum: f32 = f.iter().sum();
    assert!((sum - (-3_111.09)).abs() < 3.0, "{sum}");
}

#[test]
fn silence_and_empty_input_do_not_panic() {
    let mut m = LogMel::new();
    assert_eq!(m.compute(&[]).len(), MELS * FRAMES);
    assert!(m.compute(&[0; 3000]).iter().all(|v| v.is_finite()));
}

#[test]
fn only_the_last_eight_seconds_count() {
    let mut m = LogMel::new();
    let mut long = vec![9000i16; SAMPLES];
    long.extend(reference_signal());
    let a = m.compute(&long).to_vec();
    let b = m.compute(&long[long.len() - SAMPLES..]).to_vec();
    assert_eq!(a, b);
}
