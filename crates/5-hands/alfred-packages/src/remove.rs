//! Какую из установленных программ назвал хозяин и как её удалить.

use alfred_domain::{CancelToken, PackSource, Package};

use crate::PackError;
use crate::choose::{Choice, NAMES, fold, shown};
use crate::table::is_id;
use crate::winget::{Ended, NO_PACKAGE, run};

/// Название без версии, разрядности и всего, что в скобках: «7-Zip 24.08 (x64)» это «7-Zip».
fn base(name: &str) -> String {
    let name = name.split(" (").next().unwrap_or(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    let tail = |w: &&&str| {
        let low = w.to_lowercase();
        ["version", "версия", "x64", "x86", "-", "v"].contains(&&*low)
            || low
                .trim_start_matches('v')
                .starts_with(|c: char| c.is_ascii_digit())
                && low.contains('.')
    };
    let extra = words.iter().rev().take_while(tail).count();
    words[..(words.len() - extra).max(1)].join(" ")
}

/// Точное ли имя: целиком, без версии или без имени издателя впереди («Mozilla Firefox»).
fn exact(pack: &Package, asked: &str) -> bool {
    let name = pack.name.as_str();
    let base = base(name);
    let maker = pack.publisher.as_str().split_whitespace().next();
    let own = maker.and_then(|m| {
        let (first, rest) = base.split_once(' ')?;
        (fold(first) == fold(m)).then(|| fold(rest))
    });
    fold(name) == asked || fold(&base) == asked || own.is_some_and(|o| o == asked)
}

/// Найти названную среди установленных. Из нескольких похожих выбирает хозяин, а об одной спросит
/// сам вопрос: в нём полное название. Записи с тем же названием и издателем словами не различить,
/// берётся первая.
#[must_use]
pub fn pick(name: &str, installed: &[Package]) -> Choice {
    let asked = fold(name);
    if asked.is_empty() {
        return Choice::Nothing;
    }
    // Полное название с версией отличает «Python 3.12.1» от соседней «Python 3.13.0».
    let whole = |p: &&Package| fold(p.name.as_str()) == asked;
    let sure = |p: &&Package| exact(p, &asked);
    let words: Vec<String> = name.split_whitespace().map(fold).collect();
    let near = |p: &&Package| {
        let has: Vec<String> = p.name.as_str().split_whitespace().map(fold).collect();
        has.windows(words.len()).any(|w| w == words)
    };
    let list = |fits: &dyn Fn(&&Package) -> bool| -> Vec<&Package> {
        installed.iter().filter(|p| fits(p)).collect()
    };
    for found in [list(&whole), list(&sure)] {
        if let Some(choice) = choice(&found) {
            return choice;
        }
    }
    choice(&list(&near)).unwrap_or(Choice::Nothing)
}

fn choice(found: &[&Package]) -> Option<Choice> {
    let (first, rest) = found.split_first()?;
    let twin = |p: &&Package| p.name == first.name && p.publisher == first.publisher;
    Some(if rest.iter().all(twin) {
        Choice::One((*first).clone())
    } else {
        several(found)
    })
}

fn several(found: &[&Package]) -> Choice {
    let named = found.iter().take(NAMES).map(|p| {
        let by = p.publisher.as_str();
        if by.is_empty() {
            shown(p.name.as_str()).into()
        } else {
            format!("{}, издатель {}", shown(p.name.as_str()), shown(by)).into()
        }
    });
    Choice::Several(found.len(), named.collect())
}

/// Удалить ровно ту запись, о которой спросили, и дождаться конца. `--product-code` и семейство
/// пакета `winget` сверяет целиком, а при двух совпадениях не удаляет ничего.
///
/// # Errors
/// [`PackError`], если `winget` не запустился.
pub fn remove(id: &str, source: PackSource, stop: &CancelToken) -> Result<Ended, PackError> {
    let key = match source {
        PackSource::Listed if is_id(id, source) => "--product-code",
        PackSource::Packaged if is_id(id, source) => "--query",
        _ => return Ok(Ended::Failed("странная запись о программе")),
    };
    let code = run(&["uninstall", key, id], stop)?;
    Ok(code.map_or(Ended::Unknown, ended))
}

/// Код выхода словами (`returnCodes.md` проекта winget-cli).
const fn ended(code: i32) -> Ended {
    Ended::Failed(match code {
        // Записи нет: ушла сама или Windows её не отдаёт. Что из двух, скажет список.
        0 | NO_PACKAGE => return Ended::Removed,
        -1_978_335_210 => {
            "под этой записью стоит несколько версий, удалите её в Параметрах Windows"
        }
        -1_978_335_185 => "у неё нет своей программы удаления",
        -1_978_335_174 | -1_978_334_961 => "удаление запрещено правилами Windows",
        -1_978_334_975 | -1_978_334_973 | -1_978_334_959 => {
            "программа открыта, закройте её и повторите"
        }
        _ => "её программа удаления сообщила об ошибке или удаление отменили",
    })
}

#[cfg(test)]
mod tests {
    use alfred_domain::{PackSource, Package, Target};

    use super::pick;
    use crate::{Choice, is_id};

    #[test]
    fn only_the_exactly_named_program_is_offered_for_removal() {
        let pack = |name: &str, by: &str| Package {
            name: Target::new(name),
            id: Target::new(name),
            publisher: Target::new(by),
            source: PackSource::Listed,
        };
        let list = [
            pack("7-Zip 24.08 (x64)", "Igor Pavlov"),
            pack("Mozilla Firefox (x64 ru)", "Mozilla"),
            pack(
                "Microsoft Visual Studio Code (User)",
                "Microsoft Corporation",
            ),
            pack("Python 3.12.1 (64-bit)", "Python Software Foundation"),
            pack("Python 3.13.0 (64-bit)", "Python Software Foundation"),
            pack("Left 4 Dead 2", "Valve"),
            pack("Telegram Desktop", "Telegram FZ-LLC"),
            pack("Twin", "Acme"),
            pack("Twin", "Acme"),
        ];
        for (asked, one) in [
            ("7 zip", Some(0)),
            ("firefox", Some(1)),
            ("visual studio code", Some(2)),
            ("python 3.12.1 (64-bit)", Some(3)),
            ("left 4 dead 2", Some(5)),
            // Похожая одна: о ней и спросят. Одинаковые записи словами не различить.
            ("telegram", Some(6)),
            ("twin", Some(7)),
            // Похожих несколько: выбирает хозяин.
            ("python", None),
        ] {
            match (pick(asked, &list), one) {
                (Choice::One(p), Some(at)) => assert_eq!(p, list[at], "{asked}"),
                (Choice::Several(..), None) => {}
                (other, _) => unreachable!("{asked}: {other:?}"),
            }
        }
        assert_eq!(pick("zip", &list), Choice::Nothing);
        assert_eq!(pick(" ", &list), Choice::Nothing);
    }

    #[test]
    fn a_record_never_reads_as_a_switch() {
        let listed = |id| is_id(id, PackSource::Listed);
        assert!(listed("{6F320B93-EE3C-4826-85E0-ADF79F8D4C61}") && listed("Steam App 550"));
        assert!(!listed("--all") && !listed(""));
        let packed = |id| is_id(id, PackSource::Packaged);
        assert!(packed("SpotifyAB.SpotifyMusic_zpdnekdrzrea0"));
        assert!(!packed("--all_zpdnekdrzrea0") && !packed("Spotify"));
    }
}
