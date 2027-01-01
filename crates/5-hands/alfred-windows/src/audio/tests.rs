//! Проверки файла `audio.rs`.

use super::*;
use crate::resample::SampleFormat;
use std::sync::mpsc::sync_channel;

fn f32_stereo_48k(samples: usize, freq: f64) -> Vec<u8> {
    let mut b = Vec::new();
    for i in 0..samples {
        let v = (0.5 * (2.0 * std::f64::consts::PI * freq * i as f64 / 48_000.0).sin()) as f32;
        b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

#[test]
fn mic_emits_20ms_frames_and_counts_drops() {
    let fmt = DeviceFormat {
        sample: SampleFormat::F32,
        channels: 2,
        rate: 48_000,
    };
    let (tx, rx) = sync_channel(4);
    let drops = Arc::new(AtomicU64::new(0));
    let mut p = MicPipeline::new(fmt, tx, Arc::clone(&drops));
    // 13 пакетов по 10 мс = 130 мс → около 6 кадров, место на 4.
    for _ in 0..13 {
        assert!(p.push(&f32_stereo_48k(480, 440.0), 480, false));
    }
    let got: Vec<_> = rx.try_iter().collect();
    assert_eq!(got.len(), 4);
    assert!(got.iter().all(|f| f.len() == MIC_FRAME));
    assert!(drops.load(Ordering::Relaxed) >= 1);
    assert!(got[1].iter().any(|&s| s.abs() > 8000));
}

#[test]
fn mic_silent_packet_is_zeros_and_closed_rx_stops() {
    let fmt = DeviceFormat {
        sample: SampleFormat::I16,
        channels: 1,
        rate: 16_000,
    };
    let (tx, rx) = sync_channel(8);
    let mut p = MicPipeline::new(fmt, tx, Arc::default());
    assert!(p.push(&[], 640, true));
    let f = rx.try_recv().expect("кадр");
    assert!(f.iter().all(|&s| s == 0));
    drop(rx);
    assert!(!p.push(&[], 640, true));
}

#[test]
fn queue_handles_odd_bytes_and_cap() {
    let q = PlayQueue::new(16_000);
    let mut carry = None;
    q.push_bytes(&mut carry, &[1, 0, 2]);
    assert_eq!(carry, Some(2));
    q.push_bytes(&mut carry, &[0, 3, 0]);
    assert_eq!(carry, None);
    let mut v = Vec::new();
    q.pop_into(&mut v, 10);
    assert_eq!(v, vec![1, 2, 3]);
    // Потолок.
    let big = vec![0u8; (16_000 * MAX_QUEUE_SECS + 100) * 2];
    q.push_bytes(&mut carry, &big);
    v.clear();
    q.pop_into(&mut v, usize::MAX);
    assert_eq!(v.len(), 16_000 * MAX_QUEUE_SECS);
}

#[test]
fn feeder_upsamples_and_stop_clears() {
    let fmt = DeviceFormat {
        sample: SampleFormat::I16,
        channels: 2,
        rate: 48_000,
    };
    let q = Arc::new(PlayQueue::new(16_000));
    let mut f = RenderFeeder::new(fmt, 16_000, Arc::clone(&q));
    let mut carry = None;
    let pcm: Vec<u8> = (0..1600)
        .flat_map(|i| {
            let v = (10_000.0 * (f64::from(i) * 0.1).sin()) as i16;
            v.to_le_bytes()
        })
        .collect();
    q.push_bytes(&mut carry, &pcm);
    assert!(f.has_pending());
    let mut dst = vec![0u8; 480 * 4];
    assert_eq!(f.fill(&mut dst), 480);
    assert!(
        dst.as_chunks::<2>()
            .0
            .iter()
            .any(|&b| i16::from_le_bytes(b).abs() > 3000)
    );
    // Всего 100 мс = 4800 кадров (минус задержка фильтра).
    let mut total = 480;
    loop {
        let n = f.fill(&mut dst);
        total += n;
        if n < 480 {
            break;
        }
    }
    assert!((4700..=4900).contains(&total), "кадров {total}");
    assert!(!f.has_pending());
    q.push_bytes(&mut carry, &pcm);
    q.clear();
    assert!(q.take_flush());
    f.clear();
    assert!(!f.has_pending());
    assert_eq!(f.fill(&mut dst), 0);
}

#[test]
fn non_windows_is_unavailable() {
    #[cfg(not(windows))]
    {
        let (tx, _rx) = sync_channel(1);
        assert!(matches!(
            MicStream::start(tx, MicConfig::default()),
            Err(AudioError::Unavailable)
        ));
        assert!(matches!(
            PcmPlayer::open(PlayerConfig::default()),
            Err(AudioError::Unavailable)
        ));
    }
}

#[test]
fn player_is_sounding_until_the_device_has_played_it_out() {
    let q = PlayQueue::new(16_000);
    assert!(!q.is_sounding());
    q.push_bytes(&mut None, &[1, 0, 2, 0]);
    q.settle();
    assert!(q.is_sounding(), "очередь не пуста");
    q.pop_into(&mut Vec::new(), 10);
    assert!(q.is_sounding(), "звук ещё в буфере устройства");
    q.settle();
    assert!(!q.is_sounding());
    q.push_bytes(&mut None, &[1, 0]);
    q.clear();
    assert!(!q.is_sounding() && !q.is_lost());
}

/// Динамик пропал или замер посреди речи: она не звучит вечно и не считается сказанной.
#[test]
fn speech_cut_by_a_dead_speaker_is_lost() {
    let mut q = PlayQueue::new(16_000);
    q.push_bytes(&mut None, &[1, 0, 2, 0]);
    assert!(!q.is_lost(), "ещё звучит");
    q.discard();
    q.discard();
    assert!(q.is_absent() && q.is_lost() && !q.is_sounding());
    // Динамик вернулся: хвост пропавшей реплики не звучит, она так и не сказана.
    q.found();
    q.push_bytes(&mut None, &[9, 0]);
    assert!(q.is_empty() && q.is_lost());
    q.fresh();
    q.push_bytes(&mut None, &[1, 0, 2, 0]);
    q.pop_into(&mut Vec::new(), 1);
    assert!(!q.is_absent() && !q.is_lost());
    q.stall = std::time::Duration::ZERO;
    assert!(q.is_lost() && !q.is_sounding(), "устройство замерло");
    // Ожило после повтора: звучит только повтор, остаток старой речи выброшен.
    q.stall = super::STALL;
    q.fresh();
    q.push_bytes(&mut None, &[7, 0]);
    let mut out = Vec::new();
    q.pop_into(&mut out, 10);
    assert_eq!(out, [7]);
    assert!(q.take_flush());
}
