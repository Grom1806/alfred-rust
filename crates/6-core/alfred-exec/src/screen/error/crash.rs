//! «Почему закрылась игра?»: последнее падение из журнала Windows словами кода. Мозгу ничего не
//! идёт: ни имя программы, ни код.

use std::fmt::Write as _;

use alfred_health::Crash;
use alfred_intent::AppCatalog;

use super::{ask, codes};
use crate::executor::Executor;
use crate::{Clock, IntentLog};
use alfred_desktop::Desktop;

const NO_LOG: &str = "Журнал Windows прочитать не вышло, причину сбоя сказать не могу.";
const NONE: &str = "Сбоев программ в журнале Windows за трое суток нет. Скорее всего, программа \
закрылась сама или её закрыли.";
/// Дольше этого падение уже не «только что», и о нём говорится прямо.
const FRESH: u64 = 60;
/// Других упавших программ в ответе: хозяин мог спрашивать не о последней.
const OTHERS: usize = 2;

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Почему упала программа. `None`: спросили о другом или журнала здесь нет.
    pub fn crash_told(&self, wish: &str, apps: &AppCatalog) -> Option<String> {
        let log = self.crashes.as_ref()?;
        // Дешёвая проверка первой: перебор программ нужен только вопросу о падении.
        ask::crashed(wish, true)?;
        let asked = apps.ids().find(|id| apps.names(id, wish));
        let words = ask::crashed(wish, asked.is_some())?;
        let Ok(all) = log.recent() else {
            return words.is_empty().then(|| NO_LOG.to_owned());
        };
        let name = |c: &Crash| {
            let id = apps.resolve(&c.program);
            let shown = id.and_then(|id| apps.display(&id).map(str::to_owned));
            shown.unwrap_or_else(|| stem(&c.program).to_owned())
        };
        if let Some(app) = asked {
            let its = |c: &&Crash| {
                apps.resolve(&c.program).as_ref() == Some(app)
                    || plain(stem(&c.program)) == plain(app.as_str())
            };
            let shown = apps.display(app).unwrap_or(app.as_str());
            let mine: Vec<&Crash> = all.iter().filter(its).collect();
            return Some(mine.first().map_or_else(
                || format!("{shown}: сбоев в журнале Windows за трое суток нет. Скорее всего, программа закрылась сама или её закрыли."),
                |c| told(c, shown, mine.len()),
            ));
        }
        if !words.is_empty() {
            // Незнакомое слово оказалось не программой: просьба идёт обычным путём.
            let its = |c: &&Crash| words.iter().any(|w| plain(&c.program).contains(&**w));
            let mine: Vec<&Crash> = all.iter().filter(its).collect();
            return mine.first().map(|c| told(c, &name(c), mine.len()));
        }
        let Some(last) = all.first() else {
            return Some(NONE.to_owned());
        };
        let same = |c: &Crash| c.program.eq_ignore_ascii_case(&last.program);
        let times = all.iter().filter(|c| same(c)).count();
        let mut text = told(last, &name(last), times);
        if last.minutes > FRESH {
            text.insert_str(0, "За последний час сбоев в журнале нет. ");
        }
        let mut others: Vec<String> = Vec::new();
        for c in all.iter().filter(|c| !same(c)) {
            let line = format!("{}, {}", name(c), ago(c.minutes));
            let known = others
                .iter()
                .any(|o| o.starts_with(&format!("{},", name(c))));
            if !known && others.len() < OTHERS {
                others.push(line);
            }
        }
        if !others.is_empty() {
            text.push_str(" До этого сбой был у других: ");
            text.push_str(&others.join("; "));
            text.push('.');
        }
        Some(text)
    }
}

fn told(c: &Crash, name: &str, times: usize) -> String {
    let when = ago(c.minutes);
    let known = c.code.and_then(codes::exception);
    let mut text = if let Some(m) = known {
        format!("{name}: сбой, {when}. {} {}", m.what, m.fix)
    } else if let Some(code) = c.code {
        format!(
            "{name}: сбой, код 0x{code:08X}, {when}. Точной причины журнал не называет. Запустите \
программу снова или обновите."
        )
    } else if c.module.is_empty() {
        format!(
            "{name}: программа перестала отвечать, и её закрыли, {when}. Если повторяется, \
обновите её."
        )
    } else {
        format!("{name}: сбой, {when}. Причины журнал не называет. Запустите программу снова.")
    };
    if video(&c.module) {
        text.push_str(" Сбой случился в видеодрайвере: начните с его обновления.");
    }
    if times > 1 {
        let _ = write!(text, " Сбоев у неё за трое суток: {times}.");
    }
    text
}

/// Библиотеки видеодрайверов NVIDIA, AMD и Intel.
fn video(module: &str) -> bool {
    let low = module.to_lowercase();
    [
        "nvwgf",
        "nvoglv",
        "nvd3d",
        "nvgpucomp",
        "atidx",
        "atiumd",
        "amdxx",
        "amdxc",
        "amdvlk",
        "igd",
        "igc",
    ]
    .iter()
    .any(|m| low.starts_with(m))
}

fn stem(program: &str) -> &str {
    program.rsplit_once('.').map_or(program, |(name, _)| name)
}

fn plain(name: &str) -> String {
    let low = name.to_lowercase();
    low.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn ago(minutes: u64) -> String {
    match minutes {
        0 => "только что".to_owned(),
        1..=59 => format!("{minutes} мин назад"),
        60..=1439 => format!("{} ч назад", minutes / 60),
        _ => format!("{} дн. назад", minutes / 1440),
    }
}
