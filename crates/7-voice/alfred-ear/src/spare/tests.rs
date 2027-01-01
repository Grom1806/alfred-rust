use super::*;
use std::path::Path;

/// Нет хоть одного файла: второго слуха нет, а сбой загрузки не ломает основной.
#[test]
fn missing_or_broken_files_leave_the_main_ear_alone() {
    let dir = std::env::temp_dir().join(format!("alf-spare-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(SpareFiles::in_dir(&dir), None);
    let (tx, rx) = channel();
    let files = SpareFiles {
        runtime: "onnxruntime.dll".into(),
        model: dir.clone(),
    };
    let mut ear = SpareEar::new(files, 1, move |r| tx.send(r.is_err()).unwrap());
    assert_eq!(ear.submit(&[0; 1600]).wait(Duration::from_secs(5)), None);
    assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
    let asked = Instant::now();
    assert_eq!(ear.submit(&[0; 1600]).wait(Duration::from_secs(5)), None);
    assert!(asked.elapsed() < Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(dir);
}

/// Память занята, только пока второе мнение нужно: понятые фразы модель не поднимают и не держат.
#[test]
fn the_model_is_up_only_while_it_is_needed() {
    let (asks, rx) = channel();
    let (log, seen) = channel();
    let ear = std::thread::spawn(move || {
        let load = || Ok(());
        let up = |r: Result<(), EarError>| log.send(r.is_ok()).unwrap();
        work(&rx, Duration::from_millis(300), load, &up, |(), _| {
            Some("да".into())
        });
    });
    let mut spare = SpareEar { asks };
    let patience = Duration::from_secs(5);
    let unwanted = spare.submit(&[0; 160]);
    assert!(seen.recv_timeout(Duration::from_millis(50)).is_err());
    // Первая непонятая фраза поднимает модель и не ждёт её.
    assert_eq!(unwanted.wait(patience), None);
    assert!(seen.recv_timeout(patience).unwrap());
    assert_eq!(
        spare.submit(&[0; 160]).wait(patience).as_deref(),
        Some("да")
    );
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(spare.submit(&[0; 160]).wait(patience), None);
    assert!(seen.recv_timeout(patience).unwrap());
    drop((spare, unwanted));
    ear.join().unwrap();
}

/// Настоящая модель на записях: `ALFRED_SPARE_DIR` папка второго слуха, `SPARE_LIST` файл со
/// строками «запись s16le 16 кГц, табуляция, ожидаемый текст».
#[test]
#[ignore = "нужны файлы модели"]
fn real_model_hears() {
    let var = |k: &str| std::env::var(k).unwrap();
    let files = SpareFiles::in_dir(Path::new(&var("ALFRED_SPARE_DIR"))).unwrap();
    let mut model = Model::load(&files, 4).unwrap();
    let (mut same, mut all, mut ms) = (0, 0, Vec::new());
    for line in std::fs::read_to_string(var("SPARE_LIST")).unwrap().lines() {
        let (file, want) = line.split_once('\t').unwrap();
        let pcm: Vec<i16> = std::fs::read(file)
            .unwrap()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let started = Instant::now();
        let got = model.text(&pcm).unwrap();
        ms.push(started.elapsed().as_millis());
        all += 1;
        same += usize::from(*got == *want);
        eprintln!("{file}\t{got}");
    }
    ms.sort_unstable();
    eprintln!(
        "совпало {same} из {all}, мс p50 {} p90 {}",
        ms[all / 2],
        ms[all * 9 / 10]
    );
    // Порог грубый: ловит неверные признаки, а не спор о запятых.
    assert!(same * 4 >= all * 3);
}
