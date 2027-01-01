//! Проверки файла `voice.rs`.

use super::*;

/// WAV в памяти: PCM 16 бит.
fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut b = b"RIFF".to_vec();
    b.extend((36 + u32::try_from(data.len()).unwrap()).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(channels.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((rate * u32::from(channels) * 2).to_le_bytes());
    b.extend((channels * 2).to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    b.extend(data);
    b
}

#[test]
fn stereo_48k_becomes_mono_16k_and_bad_files_are_refused() {
    // 30 мс стереопар: левый 1000, правый 3000 → моно 2000.
    let st: Vec<i16> = (0..1440).flat_map(|_| [1000, 3000]).collect();
    let out = decode_wav(&wav(48_000, 2, &st)).unwrap();
    assert_eq!(out.len(), 480);
    assert!(out.iter().all(|v| *v == 2000));
    assert!(decode_wav(b"not a wav").is_err());
    let mut eight = wav(16_000, 1, &[0; 4]);
    eight[34] = 8;
    assert!(decode_wav(&eight).is_err());
}

/// Целый путь на поддельных слухе, столе и речи: файл «открой блокнот» исполняется рано,
/// ответ второго такого же файла берётся из кэша звука.
#[test]
fn bench_runs_files_through_the_real_loop_and_the_second_reply_is_cached() {
    let dir = std::env::temp_dir().join(format!("alfred-bench-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut pcm = vec![0i16; 3200];
    for _ in 0..40 {
        pcm.extend((0..FRAME).map(|i| if i % 4 < 2 { 6000i16 } else { -6000 }));
    }
    std::fs::write(dir.join("открой блокнот.wav"), wav(16_000, 1, &pcm)).unwrap();
    // Два пробела: то же слово, другое имя файла.
    std::fs::write(dir.join("открой  блокнот.wav"), wav(16_000, 1, &pcm)).unwrap();
    let opts = Opts {
        dir: dir.clone(),
        gigastt: None,
        gigastt_models: None,
        use_brain: false,
        brain_order: String::new(),
    };
    let text = run_inner(&opts).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(text.contains("Итого по 2 файлам"), "{text}");
    assert!(text.contains("Исполнено до конца речи: 2 из 2"), "{text}");
    // Первый проход заполняет кэш («Открыл Блокнот.» один раз), остальные три берут из него.
    assert!(text.contains("попаданий 3, промахов 1"), "{text}");
}
