//! `alfred --maps`: какие программы Альфред уже выучил. Только цифры и имена программ; названия
//! пунктов интерфейса (содержимое окон хозяина) не печатаются.

// Вне Windows карт нет; ядро собирается для тестов.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use alfred_app_maps::AppMap;

/// Возраст словами: секунды, минуты, часы, сутки.
fn age(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} с"),
        60..=3599 => format!("{} мин", secs / 60),
        3600..=86_399 => format!("{} ч", secs / 3600),
        _ => format!("{} сут", secs / 86_400),
    }
}

/// Строка таблицы: программа, узлов, версия, изучена ли раскрытием меню, возраст.
pub(crate) fn row(m: &AppMap, now: u64) -> String {
    format!(
        "{:<20} {:>6} {:<24} {:<4} {}",
        m.app,
        m.nodes.len(),
        if m.version_hint.is_empty() {
            "-"
        } else {
            &m.version_hint
        },
        if m.is_explored() { "да" } else { "нет" },
        age(now.saturating_sub(m.built_at)),
    )
}

/// Вся таблица; для пустой папки — одна строка.
pub(crate) fn render(maps: &[AppMap], now: u64) -> String {
    if maps.is_empty() {
        return "maps: ни одной программы ещё не выучено".to_owned();
    }
    let mut out = format!(
        "{:<20} {:>6} {:<24} {:<4} возраст\n",
        "программа", "узлов", "версия", "изуч."
    );
    for m in maps {
        out.push_str(&row(m, now));
        out.push('\n');
    }
    out.pop();
    out
}

/// Напечатать выученные программы (Windows).
#[cfg(windows)]
pub(crate) fn run_windows() -> std::process::ExitCode {
    let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) else {
        let _ = crate::setup::out::print_line("maps: нет LOCALAPPDATA, карт нет");
        return std::process::ExitCode::from(2);
    };
    let store = alfred_app_maps::MapStore::new(dir);
    let maps: Vec<AppMap> = store
        .apps()
        .iter()
        .filter_map(|a| store.load(a).ok().flatten())
        .collect();
    crate::setup::out::print_line(&render(&maps, crate::lessons::learn::unix_now()))
}

/// Не Windows: карт нет.
#[cfg(not(windows))]
pub(crate) fn run_other() -> std::process::ExitCode {
    let _ = crate::setup::out::print_line("maps: только Windows");
    std::process::ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use alfred_domain::AppId;

    use super::*;

    #[test]
    fn row_has_counts_version_explored_flag_and_age_but_no_labels() {
        let m = AppMap {
            app: AppId::new("notepad").unwrap(),
            version_hint: "1.2".into(),
            nodes: Vec::new(),
            built_at: 1000,
            sections: vec![(1, 2)],
        };
        let r = row(&m, 1000 + 7200);
        for want in ["notepad", "1.2", "да", "2 ч"] {
            assert!(r.contains(want), "{r}");
        }
        assert!(render(&[], 0).starts_with("maps:"));
    }
}
