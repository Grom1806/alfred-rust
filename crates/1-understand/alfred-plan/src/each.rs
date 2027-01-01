//! `each [<папка>] | [<какие>] | move|copy|rename <образец>`, `… | recycle` и `… | table <имя> | <столбец> = <подпись>`.

use alfred_domain::{ActionKind, EachRule, EachWork, Target};

use crate::PlanLine;

/// Больше столбцов в одну таблицу не просят.
const MAX_COLUMNS: usize = 20;

/// Без дела или без образца строка не понята: угадывать, что сделать с сотней файлов, нельзя.
pub(crate) fn line(rest: &str) -> PlanLine {
    rule(rest).map_or(PlanLine::Unknown, |rule| {
        PlanLine::Act(ActionKind::EachFile {
            rule: Box::new(rule),
        })
    })
}

/// Слово дела в начале куска и то, что за ним.
fn verb(part: &str) -> Option<(String, &str)> {
    let (word, rest) = part.split_once(char::is_whitespace)?;
    let word = word.to_ascii_lowercase();
    let rest = rest.trim();
    let known = ["move", "copy", "rename", "table"].contains(&word.as_str());
    (known && !rest.is_empty()).then_some((word, rest))
}

fn recycles(part: &str) -> bool {
    part.eq_ignore_ascii_case("recycle")
}

fn rule(rest: &str) -> Option<EachRule> {
    let parts: Vec<&str> = rest.split('|').map(str::trim).collect();
    // Впереди бывает одна папка или ещё и отбор.
    let work_at = |i: &usize| verb(parts[*i]).is_some() || recycles(parts[*i]);
    let at = (1..parts.len().min(3)).find(work_at)?;
    let which = Target::new(if at == 2 { parts[1] } else { "" });
    if recycles(parts[at]) {
        // «Да» хозяина строка мозга не заменит: здесь всегда только счёт.
        return (parts.len() == at + 1).then(|| EachRule {
            folder: Target::new(parts[0]),
            which,
            work: EachWork::Recycle(None),
        });
    }
    let (verb, what) = verb(parts[at])?;
    let left = &parts[at + 1..];
    let target = Target::new(what);
    let work = match verb.as_str() {
        "table" => {
            let column = |part: &&str| {
                let (name, label) = part.split_once('=').unwrap_or((part, part));
                let (name, label) = (name.trim(), label.trim());
                (!name.is_empty() && !label.is_empty())
                    .then(|| (Target::new(name), Target::new(label)))
            };
            let columns: Option<Box<[_]>> = left.iter().map(column).collect();
            EachWork::Table {
                name: target,
                columns: columns.filter(|c| (1..=MAX_COLUMNS).contains(&c.len()))?,
            }
        }
        _ if !left.is_empty() => return None,
        "move" => EachWork::Move(target),
        "copy" => EachWork::Copy(target),
        _ => EachWork::Rename(target),
    };
    Some(EachRule {
        folder: Target::new(parts[0]),
        which,
        work,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_the_folder_the_choice_and_the_work() {
        let t = Target::new;
        let photos = rule("downloads | pictures | move {taken:YYYY-MM}").unwrap();
        assert_eq!(photos.which, t("pictures"));
        assert_eq!(photos.work, EachWork::Move(t("{taken:YYYY-MM}")));
        let names = rule("here | Rename Отпуск {n:3}").unwrap();
        assert_eq!((names.folder, names.which), (t("here"), t("")));
        assert_eq!(names.work, EachWork::Rename(t("Отпуск {n:3}")));
        let bills = rule("счета | *.pdf | table Счета | Сумма = Итого | Срок").unwrap();
        let columns = [(t("Сумма"), t("Итого")), (t("Срок"), t("Срок"))];
        assert_eq!(
            bills.work,
            EachWork::Table {
                name: t("Счета"),
                columns: columns.into()
            }
        );
        let old = rule("downloads | installers, older 30d | recycle").unwrap();
        assert_eq!(old.work, EachWork::Recycle(None));
        assert_eq!(old.which, t("installers, older 30d"));
        for bad in [
            "downloads | pictures",
            "downloads | rename",
            "rename {n}",
            "a | delete x",
            "a | recycle x",
            "a | *.exe | recycle | *.msi",
            "a | table Счета",
            "a | move x | y",
        ] {
            assert_eq!(line(bad), PlanLine::Unknown, "{bad}");
        }
    }
}
