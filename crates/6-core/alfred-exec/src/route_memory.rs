//! Память о путях: каким путём в программе шаг получался лучше, кнопкой (UI Automation) или
//! без кнопок (горячая клавиша). Хранятся только счётчики по программе и виду шага: ни подписей
//! кнопок, ни текста документов. Файл `routes.txt` рядом с картами: строка `программа шаг ui_ok
//! ui_fail keys_ok keys_fail`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// Счётчики одной пары «программа, шаг»: `[ui_ok, ui_fail, keys_ok, keys_fail]`.
type Counts = [u32; 4];

#[derive(Debug, Default)]
struct Inner {
    path: Option<PathBuf>,
    counts: HashMap<String, Counts>,
    /// Записей с последнего сохранения на диск.
    unsaved: u32,
}

/// Сохранять на диск раз в столько записей (и при выходе): не на каждый шаг.
const SAVE_EVERY: u32 = 8;

impl Inner {
    /// Записать файл целиком, во временный и с переименованием: обрыв не оставит половину.
    fn flush(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let mut rows: Vec<String> = self
            .counts
            .iter()
            .map(|(k, c)| format!("{k} {} {} {} {}", c[0], c[1], c[2], c[3]))
            .collect();
        rows.sort();
        if alfred_app_commands::write_atomic(&path, (rows.join("\n") + "\n").as_bytes()).is_ok() {
            self.unsaved = 0;
        }
    }
}

/// Память о путях; без файла живёт только в процессе.
#[derive(Debug, Default)]
pub(crate) struct RouteMemory(Mutex<Inner>);

/// Пробелы внутри имени заменяются: строка файла делится по пробелам.
fn key(app: &str, verb: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_whitespace() { '_' } else { c })
            .collect()
    };
    format!("{} {}", clean(app), clean(verb))
}

impl Drop for RouteMemory {
    fn drop(&mut self) {
        let g = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        if g.unsaved > 0 {
            g.flush();
        }
    }
}

impl RouteMemory {
    /// Читать и писать файл `path`; битые строки пропускаются.
    pub(crate) fn attach(&self, path: PathBuf) {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.lines() {
                let f: Vec<&str> = line.split(' ').collect();
                if let [app, verb, a, b, c, d] = f.as_slice()
                    && let (Ok(a), Ok(b), Ok(c), Ok(d)) =
                        (a.parse(), b.parse(), c.parse(), d.parse())
                {
                    g.counts.insert(key(app, verb), [a, b, c, d]);
                }
            }
        }
        g.path = Some(path);
    }

    /// Записать исход шага: `keys` — путь без кнопок, `ok` — шаг получился.
    pub(crate) fn note(&self, app: &str, verb: &str, keys: bool, ok: bool) {
        let mut g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let c = g.counts.entry(key(app, verb)).or_default();
        let at = usize::from(keys) * 2 + usize::from(!ok);
        c[at] = c[at].saturating_add(1);
        g.unsaved += 1;
        if g.unsaved >= SAVE_EVERY {
            g.flush();
        }
    }

    /// Без кнопок в этой программе этот шаг получался не раз, а кнопкой подводил: начинать с клавиш.
    pub(crate) fn prefers_keys(&self, app: &str, verb: &str) -> bool {
        let g = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        g.counts
            .get(&key(app, verb))
            .is_some_and(|c| c[2] >= 2 && c[2] > c[0] && c[1] >= 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_win_only_after_buttons_failed_twice() {
        let m = RouteMemory::default();
        m.note("app", "press", false, false);
        m.note("app", "press", true, true);
        m.note("app", "press", true, true);
        assert!(!m.prefers_keys("app", "press"));
        m.note("app", "press", false, false);
        assert!(m.prefers_keys("app", "press"));
        assert!(!m.prefers_keys("other", "press"));
    }

    #[test]
    fn survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("alfred-routes-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("routes.txt");
        let m = RouteMemory::default();
        m.attach(file.clone());
        for _ in 0..2 {
            m.note("app", "set", false, false);
            m.note("app", "set", true, true);
        }
        // Записей меньше предела: на диск они попадают при выходе.
        drop(m);
        let again = RouteMemory::default();
        again.attach(file);
        assert!(again.prefers_keys("app", "set"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_with_spaces_do_not_break_the_file() {
        let dir = std::env::temp_dir().join(format!("alfred-routes-sp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("routes.txt");
        let m = RouteMemory::default();
        m.attach(file.clone());
        for _ in 0..2 {
            m.note("my app", "set value", false, false);
            m.note("my app", "set value", true, true);
        }
        drop(m);
        let again = RouteMemory::default();
        again.attach(file);
        assert!(again.prefers_keys("my app", "set value"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
