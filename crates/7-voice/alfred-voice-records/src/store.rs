//! Хранилище на диске: `labeled/` и `unlabeled/` (WAV по одному на фразу) и два файла подписей.
//!
//! Подпись пишется после звука и с `fsync`: подпись без звука невозможна, а звук без подписи
//! при открытии удаляется. Предел размера — по очереди «старое первым»: сначала уходит
//! неразмеченное, потом размеченное. Вытеснение идёт с запасом (до 90 % предела), чтобы не
//! переписывать файл подписей после каждой фразы.

use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

use crate::error::BankError;
use crate::label::{Label, Source};
use crate::wav;

const LABELED_DIR: &str = "labeled";
const UNLABELED_DIR: &str = "unlabeled";
const LABELS_FILE: &str = "labels.jsonl";
const UNLABELED_FILE: &str = "unlabeled.jsonl";

/// Пределы размера в байтах.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// Весь банк.
    pub total: u64,
    /// Отдельно неразмеченное: оно только сырьё, поэтому меньше.
    pub unlabeled: u64,
}

impl Caps {
    /// Умолчание: 4 ГБ.
    pub const DEFAULT_TOTAL: u64 = 4 << 30;

    /// Предел банка; на неразмеченное уходит четверть.
    #[must_use]
    pub const fn new(total: u64) -> Self {
        Self {
            total,
            unlabeled: total / 4,
        }
    }
}

impl Default for Caps {
    fn default() -> Self {
        Self::new(Self::DEFAULT_TOTAL)
    }
}

/// Сводка по банку.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Размеченных записей.
    pub labeled: usize,
    /// Неразмеченных записей.
    pub unlabeled: usize,
    /// Длительность размеченной речи, мс.
    pub labeled_ms: u64,
    /// Занято на диске, байт.
    pub bytes: u64,
}

impl Stats {
    /// Минут размеченной речи.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn labeled_minutes(&self) -> f64 {
        self.labeled_ms as f64 / 60_000.0
    }

    /// Всего записей.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.labeled + self.unlabeled
    }
}

#[derive(Debug)]
struct Entry {
    id: Box<str>,
    ms: u32,
    bytes: u64,
}

/// Банк на диске. Не потокобезопасен сам по себе: им владеет один фоновый поток ([`crate::Bank`]).
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    labeled: VecDeque<Entry>,
    unlabeled: VecDeque<Entry>,
    lab_bytes: u64,
    unl_bytes: u64,
    labels: File,
    unl: File,
    caps: Caps,
    seq: u32,
}

fn append(path: &Path) -> Result<File, BankError> {
    let torn = fs::read(path).is_ok_and(|b| b.last().is_some_and(|c| *c != b'\n'));
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    // Оборванная строка склеилась бы со следующей подписью, и та пропала бы тоже.
    if torn {
        f.write_all(b"\n")?;
    }
    Ok(f)
}

/// Файл подписей целиком; нет файла — пусто. Сбой питания обрывает последнюю строку где угодно,
/// в том числе посреди русской буквы: такая строка портит только себя, а не весь файл.
fn read_labels(path: &Path) -> std::io::Result<String> {
    match fs::read(path) {
        Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// Прочитать подписи одного вида: только те, у которых есть звук; чужие WAV удаляются.
/// Подписи не прочитались — ошибка: иначе без подписи оказались бы (и удалились) все записи.
fn load(dir: &Path, sub: &str, file: &str) -> std::io::Result<(VecDeque<Entry>, u64)> {
    let mut found: Vec<Entry> = Vec::new();
    let mut seen: HashSet<Box<str>> = HashSet::new();
    for line in read_labels(&dir.join(file))?.lines() {
        let Some(l) = Label::parse(line) else {
            continue;
        };
        let wav = dir.join(sub).join(format!("{}.wav", l.id));
        let Ok(meta) = fs::metadata(&wav) else {
            continue;
        };
        if seen.insert(l.id.as_str().into()) {
            found.push(Entry {
                id: l.id.into(),
                ms: l.ms,
                bytes: meta.len(),
            });
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    if let Ok(rd) = fs::read_dir(dir.join(sub)) {
        for e in rd.flatten() {
            let name = e.file_name();
            let keep = name
                .to_str()
                .and_then(|n| n.strip_suffix(".wav"))
                .is_some_and(|id| seen.contains(id));
            if !keep {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    let bytes = found.iter().map(|e| e.bytes).sum();
    Ok((found.into(), bytes))
}

/// Сколько в банке `dir` записей, подпись которых выбрал `of`. Только чтение: банком может владеть
/// другой процесс.
pub fn count_records(dir: &Path, of: &dyn Fn(&str) -> bool) -> Result<usize, BankError> {
    let mut count = 0;
    for file in [LABELS_FILE, UNLABELED_FILE] {
        let text = read_labels(&dir.join(file))?;
        let labels = text.lines().filter_map(Label::parse);
        count += labels.filter(|l| of(&l.text)).count();
    }
    Ok(count)
}

impl Store {
    /// Открыть (и создать) банк в `dir`.
    pub fn open(dir: &Path, caps: Caps) -> Result<Self, BankError> {
        fs::create_dir_all(dir.join(LABELED_DIR))?;
        fs::create_dir_all(dir.join(UNLABELED_DIR))?;
        let (labeled, lab_bytes) = load(dir, LABELED_DIR, LABELS_FILE)?;
        let (unlabeled, unl_bytes) = load(dir, UNLABELED_DIR, UNLABELED_FILE)?;
        Ok(Self {
            dir: dir.to_owned(),
            labeled,
            unlabeled,
            lab_bytes,
            unl_bytes,
            labels: append(&dir.join(LABELS_FILE))?,
            unl: append(&dir.join(UNLABELED_FILE))?,
            caps,
            seq: 0,
        })
    }

    /// Сводка.
    #[must_use]
    pub fn stats(&self) -> Stats {
        Stats {
            labeled: self.labeled.len(),
            unlabeled: self.unlabeled.len(),
            labeled_ms: self.labeled.iter().map(|e| u64::from(e.ms)).sum(),
            bytes: self.lab_bytes + self.unl_bytes,
        }
    }

    /// Папка банка.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Сохранить фразу. `now_ms` — время Unix в миллисекундах.
    pub fn add(
        &mut self,
        pcm: &[i16],
        text: &str,
        source: Source,
        now_ms: i64,
    ) -> Result<Label, BankError> {
        let labeled = source != Source::Unlabeled;
        self.seq = (self.seq + 1) % 10_000;
        let id = format!("{:013}-{:04}", now_ms.max(0), self.seq);
        let sub = if labeled { LABELED_DIR } else { UNLABELED_DIR };
        let path = self.dir.join(sub).join(format!("{id}.wav"));
        let file = File::create(&path)?;
        let mut w = BufWriter::with_capacity(64 * 1024, file);
        let written = wav::write_to(&mut w, pcm).and_then(|()| w.flush());
        let file = w.into_inner().map_err(std::io::IntoInnerError::into_error);
        if let Err(e) = written.map_err(BankError::from).and_then(|()| {
            file.map_err(BankError::from)
                .and_then(|f| f.sync_all().map_err(BankError::from))
        }) {
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        let label = Label {
            id,
            ms: wav::duration_ms(pcm.len()),
            ts: now_ms.div_euclid(1000),
            text: text.to_owned(),
            source,
        };
        let line = label.to_line().ok_or(BankError::Encode)?;
        let handle = if labeled {
            &mut self.labels
        } else {
            &mut self.unl
        };
        if let Err(e) = handle
            .write_all(line.as_bytes())
            .and_then(|()| handle.sync_data())
        {
            let _ = fs::remove_file(&path);
            return Err(e.into());
        }
        let bytes = u64::try_from(wav::HEADER_LEN + pcm.len() * 2).unwrap_or(u64::MAX);
        let entry = Entry {
            id: label.id.as_str().into(),
            ms: label.ms,
            bytes,
        };
        if labeled {
            self.lab_bytes += bytes;
            self.labeled.push_back(entry);
        } else {
            self.unl_bytes += bytes;
            self.unlabeled.push_back(entry);
        }
        self.enforce()?;
        Ok(label)
    }

    fn remove_wav(&self, sub: &str, e: &Entry) {
        let _ = fs::remove_file(self.dir.join(sub).join(format!("{}.wav", e.id)));
    }

    /// Вытеснить старое, если пределы превышены.
    fn enforce(&mut self) -> Result<(), BankError> {
        let (mut cut_lab, mut cut_unl) = (false, false);
        if self.unl_bytes > self.caps.unlabeled {
            let target = self.caps.unlabeled / 10 * 9;
            while self.unl_bytes > target && self.pop_unlabeled() {
                cut_unl = true;
            }
        }
        if self.lab_bytes + self.unl_bytes > self.caps.total {
            let target = self.caps.total / 10 * 9;
            while self.lab_bytes + self.unl_bytes > target {
                if self.pop_unlabeled() {
                    cut_unl = true;
                } else if self.pop_labeled() {
                    cut_lab = true;
                } else {
                    break;
                }
            }
        }
        if cut_lab {
            self.labels = self.rewrite(LABELS_FILE, true)?;
        }
        if cut_unl {
            self.unl = self.rewrite(UNLABELED_FILE, false)?;
        }
        Ok(())
    }

    fn pop_unlabeled(&mut self) -> bool {
        let Some(e) = self.unlabeled.pop_front() else {
            return false;
        };
        self.unl_bytes = self.unl_bytes.saturating_sub(e.bytes);
        self.remove_wav(UNLABELED_DIR, &e);
        true
    }

    fn pop_labeled(&mut self) -> bool {
        let Some(e) = self.labeled.pop_front() else {
            return false;
        };
        self.lab_bytes = self.lab_bytes.saturating_sub(e.bytes);
        self.remove_wav(LABELED_DIR, &e);
        true
    }

    /// Переписать файл подписей без вытесненных (временный файл, `fsync`, переименование).
    fn rewrite(&self, file: &str, labeled: bool) -> Result<File, BankError> {
        let alive: HashSet<&str> = if labeled {
            &self.labeled
        } else {
            &self.unlabeled
        }
        .iter()
        .map(|e| &*e.id)
        .collect();
        let path = self.dir.join(file);
        let old = read_labels(&path)?;
        let tmp = self.dir.join(format!("{file}.tmp"));
        let mut out = File::create(&tmp)?;
        for line in old.lines() {
            if Label::parse(line).is_some_and(|l| alive.contains(l.id.as_str())) {
                out.write_all(line.as_bytes())?;
                out.write_all(b"\n")?;
            }
        }
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, &path)?;
        append(&path)
    }

    /// Удалить записи, подпись которых выбрал `gone`: звук и слова. Возвращает, сколько их было.
    /// Что не удалилось, остаётся на счету и даёт ошибку: «забыл» говорить нельзя.
    pub fn forget(&mut self, gone: &dyn Fn(&str) -> bool) -> Result<usize, BankError> {
        let (mut removed, mut failed) = (0, None);
        for labeled in [true, false] {
            let (sub, file) = if labeled {
                (LABELED_DIR, LABELS_FILE)
            } else {
                (UNLABELED_DIR, UNLABELED_FILE)
            };
            let text = read_labels(&self.dir.join(file))?;
            let picked = text.lines().filter_map(Label::parse);
            let mut ids: HashSet<String> = picked.filter(|l| gone(&l.text)).map(|l| l.id).collect();
            if ids.is_empty() {
                continue;
            }
            ids.retain(
                |id| match fs::remove_file(self.dir.join(sub).join(format!("{id}.wav"))) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        failed = Some(e);
                        false
                    }
                    _ => true,
                },
            );
            let (list, bytes) = if labeled {
                (&mut self.labeled, &mut self.lab_bytes)
            } else {
                (&mut self.unlabeled, &mut self.unl_bytes)
            };
            let before = list.len();
            list.retain(|e| !ids.contains(&*e.id));
            removed += before - list.len();
            *bytes = list.iter().map(|e| e.bytes).sum();
            let handle = self.rewrite(file, labeled)?;
            if labeled {
                self.labels = handle;
            } else {
                self.unl = handle;
            }
        }
        failed.map_or(Ok(removed), |e| Err(e.into()))
    }

    /// Удалить всё: звук и подписи. Возвращает, сколько записей было.
    pub fn clear(&mut self) -> Result<usize, BankError> {
        let n = self.labeled.len() + self.unlabeled.len();
        let mut failed = None;
        for sub in [LABELED_DIR, UNLABELED_DIR] {
            if let Ok(rd) = fs::read_dir(self.dir.join(sub)) {
                for e in rd.flatten() {
                    if let Err(err) = fs::remove_file(e.path())
                        && err.kind() != std::io::ErrorKind::NotFound
                    {
                        failed = Some(err);
                    }
                }
            }
        }
        if let Some(err) = failed {
            // Что не удалилось, остаётся на счету: «удалено» говорить нельзя.
            let dir = &self.dir;
            let left = |sub: &str, e: &Entry| dir.join(sub).join(format!("{}.wav", e.id)).exists();
            self.labeled.retain(|e| left(LABELED_DIR, e));
            self.unlabeled.retain(|e| left(UNLABELED_DIR, e));
            self.lab_bytes = self.labeled.iter().map(|e| e.bytes).sum();
            self.unl_bytes = self.unlabeled.iter().map(|e| e.bytes).sum();
            self.labels = self.rewrite(LABELS_FILE, true)?;
            self.unl = self.rewrite(UNLABELED_FILE, false)?;
            return Err(err.into());
        }
        self.labeled.clear();
        self.unlabeled.clear();
        self.lab_bytes = 0;
        self.unl_bytes = 0;
        for f in [LABELS_FILE, UNLABELED_FILE] {
            File::create(self.dir.join(f))?.sync_all()?;
        }
        self.labels = append(&self.dir.join(LABELS_FILE))?;
        self.unl = append(&self.dir.join(UNLABELED_FILE))?;
        Ok(n)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Свежая временная папка для проверки.
    pub(crate) fn tmp(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!(
            "alfred-voicebank-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn pcm(n: usize) -> Vec<i16> {
        vec![100; n]
    }

    #[test]
    fn labeled_and_unlabeled_land_in_their_own_places_and_survive_reopen() {
        let d = tmp("reopen");
        let mut s = Store::open(&d, Caps::default()).unwrap();
        let a = s
            .add(&pcm(16_000), "открой блокнот", Source::Code, 1_000_000)
            .unwrap();
        s.add(&pcm(8_000), "что-то", Source::Unlabeled, 1_000_100)
            .unwrap();
        assert!(d.join("labeled").join(format!("{}.wav", a.id)).is_file());
        assert_eq!(a.ms, 1000);
        let st = s.stats();
        assert_eq!((st.labeled, st.unlabeled, st.labeled_ms), (1, 1, 1000));
        assert!(
            fs::read_to_string(d.join("labels.jsonl"))
                .unwrap()
                .contains("открой блокнот")
        );
        drop(s);
        let s = Store::open(&d, Caps::default()).unwrap();
        assert_eq!(s.stats().total(), 2);
        assert!((s.stats().labeled_minutes() - 1.0 / 60.0).abs() < 1e-9);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn orphan_audio_without_label_is_removed_on_open() {
        let d = tmp("orphan");
        drop(Store::open(&d, Caps::default()).unwrap());
        fs::write(d.join("labeled").join("0000000000001-0001.wav"), b"x").unwrap();
        let s = Store::open(&d, Caps::default()).unwrap();
        assert_eq!(s.stats().total(), 0);
        assert!(!d.join("labeled").join("0000000000001-0001.wav").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn line_torn_inside_a_letter_does_not_erase_the_bank() {
        let d = tmp("torn");
        let mut s = Store::open(&d, Caps::default()).unwrap();
        s.add(&pcm(1600), "открой", Source::Code, 1000).unwrap();
        drop(s);
        // Обрыв питания: половина буквы «о» и нет перевода строки.
        let mut f = append(&d.join(LABELS_FILE)).unwrap();
        f.write_all(b"{\"id\":\"x\",\"text\":\"\xd0").unwrap();
        drop(f);
        let mut s = Store::open(&d, Caps::default()).unwrap();
        assert_eq!(s.stats().labeled, 1);
        s.add(&pcm(1600), "закрой", Source::Code, 2000).unwrap();
        drop(s);
        let s = Store::open(&d, Caps::default()).unwrap();
        assert_eq!(s.stats().labeled, 2, "следующая подпись не склеилась");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unlabeled_cap_evicts_oldest_unlabeled_only() {
        let d = tmp("unl-cap");
        let caps = Caps {
            total: 1_000_000,
            unlabeled: 4000,
        };
        let mut s = Store::open(&d, caps).unwrap();
        s.add(&pcm(1600), "метка", Source::Code, 1000).unwrap();
        let mut ids = Vec::new();
        for i in 0..4 {
            ids.push(
                s.add(&pcm(1600), "?", Source::Unlabeled, 2000 + i)
                    .unwrap()
                    .id,
            );
        }
        let st = s.stats();
        assert_eq!(st.labeled, 1, "размеченное не трогаем");
        assert!(st.unlabeled <= 1, "осталось {}", st.unlabeled);
        assert!(!d.join("unlabeled").join(format!("{}.wav", ids[0])).exists());
        let kept = fs::read_to_string(d.join("unlabeled.jsonl")).unwrap();
        assert_eq!(kept.lines().count(), st.unlabeled, "файл подписей усечён");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn total_cap_is_fifo_and_drops_unlabeled_before_labeled() {
        let d = tmp("total-cap");
        let caps = Caps {
            total: 10_000,
            unlabeled: 10_000,
        };
        let mut s = Store::open(&d, caps).unwrap();
        let first = s.add(&pcm(1600), "один", Source::Code, 1000).unwrap().id;
        s.add(&pcm(1600), "?", Source::Unlabeled, 1001).unwrap();
        for i in 0..3 {
            s.add(&pcm(1600), "ещё", Source::Skill, 2000 + i).unwrap();
        }
        let st = s.stats();
        assert!(st.bytes <= 10_000);
        assert_eq!(st.unlabeled, 0, "неразмеченное ушло первым");
        // Следующая запись выбивает самое старое размеченное.
        s.add(&pcm(1600), "ещё", Source::Skill, 3000).unwrap();
        assert!(!d.join("labeled").join(format!("{first}.wav")).exists());
        let lines = fs::read_to_string(d.join("labels.jsonl")).unwrap();
        assert!(!lines.contains(&first));
        assert_eq!(lines.lines().count(), s.stats().labeled);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn forgotten_words_leave_neither_sound_nor_text() {
        let d = tmp("forget");
        let mut s = Store::open(&d, Caps::default()).unwrap();
        let said = "запомни код домофона 12";
        let a = s.add(&pcm(1600), said, Source::Code, 1).unwrap();
        s.add(&pcm(1600), said, Source::Unlabeled, 2).unwrap();
        s.add(&pcm(1600), "открой блокнот", Source::Code, 3)
            .unwrap();
        assert_eq!(s.forget(&|t| t.contains("домофон")).unwrap(), 2);
        assert!(!d.join("labeled").join(format!("{}.wav", a.id)).exists());
        assert_eq!(count_records(&d, &|t| t.contains("домофон")).unwrap(), 0);
        // Остальное цело, и банк пишет дальше.
        s.add(&pcm(1600), "закрой блокнот", Source::Code, 4)
            .unwrap();
        drop(s);
        let s = Store::open(&d, Caps::default()).unwrap();
        assert_eq!((s.stats().labeled, s.stats().unlabeled), (2, 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn clear_removes_everything_and_reports_count() {
        let d = tmp("clear");
        let mut s = Store::open(&d, Caps::default()).unwrap();
        s.add(&pcm(1600), "а", Source::Code, 1).unwrap();
        s.add(&pcm(1600), "б", Source::Unlabeled, 2).unwrap();
        assert_eq!(s.clear().unwrap(), 2);
        assert_eq!(s.stats(), Stats::default());
        assert_eq!(fs::read_dir(d.join("labeled")).unwrap().count(), 0);
        assert_eq!(fs::read_to_string(d.join("labels.jsonl")).unwrap(), "");
        // После очистки банк снова принимает записи.
        s.add(&pcm(1600), "в", Source::Code, 3).unwrap();
        assert_eq!(s.stats().labeled, 1);
        fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(all(test, windows))]
#[test]
fn audit_locked_voice_file_is_not_confirmed_deleted() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = tests::tmp("audit-lock");
    let mut store = Store::open(&d, Caps::default()).unwrap();
    let a = store
        .add(&vec![100; 16000], "test phrase", Source::Code, 1_000_000)
        .unwrap();
    let wav = d.join("labeled").join(format!("{}.wav", a.id));
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&wav)
        .unwrap();
    let r = store.clear();
    let remains = wav.exists();
    eprintln!(
        "audit clear: result={r:?} stats={} file_present={remains}",
        store.stats().total()
    );
    drop(held);
    drop(store);
    assert!(r.is_err() || !remains);
}
