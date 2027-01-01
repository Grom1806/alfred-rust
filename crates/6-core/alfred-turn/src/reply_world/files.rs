//! Ответы о файлах и папках.

use super::{absent, common, file_name, period, plural, several};
use alfred_domain::{ActionOutcome, FailReason, FolderAsk, PdfOp, Period};
use alfred_exec::{Detail, FolderTold, STALE, Wrote, weight};

pub(super) fn find(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "нашлось ли") {
        return t;
    }
    match (outcome, detail) {
        (ActionOutcome::Done { .. }, Some(Detail::Found(found))) if found.indexing => {
            "Секунду, ещё собираю список файлов.".to_owned()
        }
        (ActionOutcome::Done { .. }, Some(Detail::Found(found))) => {
            let first = found.names.first().map_or("", AsRef::as_ref);
            if found.total == 1 {
                format!("Нашёл: {first}.")
            } else {
                let word = plural(found.total, "файл", "файла", "файлов");
                format!("Нашёл {} {word}. Лучший: {first}.", found.total)
            }
        }
        (ActionOutcome::Failed(FailReason::NotFound), _) => {
            absent("Не нашёл такого файла.", detail)
        }
        _ => "Не удалось искать файлы.".to_owned(),
    }
}

pub(super) fn open_file(outcome: &ActionOutcome, folder: bool, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "открылось ли") {
        return t;
    }
    match outcome {
        // Система приняла просьбу, само окно никто не видел: «открыл» было бы догадкой.
        ActionOutcome::Done { .. } => format!("Открываю {}.", file_name(detail)),
        ActionOutcome::Ambiguous { candidates } => several(*candidates, detail),
        ActionOutcome::Failed(FailReason::NotFound) if folder => {
            absent("Не нашёл такой папки.", detail)
        }
        ActionOutcome::Failed(FailReason::NotFound) => absent("Не нашёл такого файла.", detail),
        o => why(o).map_or_else(
            || "Не удалось открыть.".to_owned(),
            |w| format!("Не удалось открыть: {w}."),
        ),
    }
}

/// Файл приложен к форме сайта. Отправляет её хозяин, и об этом сказано.
pub(super) fn attached(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    match (outcome, detail) {
        (ActionOutcome::Done { .. }, Some(Detail::Attached(name))) => {
            format!("Приложил {name}. Проверьте и отправьте сами.")
        }
        (ActionOutcome::Ambiguous { candidates }, _) => several(*candidates, detail),
        (ActionOutcome::Failed(FailReason::NotFound), _) => {
            absent("Не нашёл такого файла.", detail)
        }
        (o, _) => common(o, "приложился ли файл").unwrap_or_else(|| {
            why(o).map_or_else(
                || "Не получилось приложить файл.".to_owned(),
                |w| format!("Не приложил: {w}."),
            )
        }),
    }
}

/// Имя файла из полного пути, как его видит хозяин.
pub(crate) fn file_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub(super) fn run_file(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    match outcome {
        ActionOutcome::Done { .. } => format!(
            "Запускаю {}. Если Windows спросит разрешение, ответьте сами.",
            file_name(detail)
        ),
        o => open_file(o, false, detail),
    }
}

pub(super) fn file_op(
    outcome: &ActionOutcome,
    done: &str,
    infinitive: &str,
    detail: Option<&Detail>,
) -> String {
    if let Some(t) = common(outcome, "получилось ли") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("{done} {}.", file_name(detail)),
        ActionOutcome::Ambiguous { candidates } => several(*candidates, detail),
        ActionOutcome::Failed(FailReason::NotFound) => {
            absent("Не нашёл такого файла или папки.", detail)
        }
        o => why(o).map_or_else(
            || format!("Не удалось {infinitive}."),
            |w| format!("Не удалось {infinitive}: {w}."),
        ),
    }
}

pub(super) fn delete(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "удалился ли файл") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => {
            format!("Удалил {} в Корзину.", file_name(detail))
        }
        ActionOutcome::Ambiguous { candidates } => several(*candidates, detail),
        ActionOutcome::Failed(FailReason::NotFound) => absent("Не нашёл такого файла.", detail),
        // Причина своя, без имён и путей: не помещается в Корзину, системный путь.
        _ => why(outcome).map_or_else(
            || "Не удалось удалить.".to_owned(),
            |why| format!("С удалением не вышло: {why}."),
        ),
    }
}

/// Причина отказа службы, если она есть и безопасна для речи (без имён и путей).
pub(super) fn why(outcome: &ActionOutcome) -> Option<&str> {
    match outcome {
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => Some(detail),
        _ => None,
    }
}

pub(super) fn restore(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "вернулся ли файл") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Вернул {} из Корзины.", file_name(detail)),
        ActionOutcome::Ambiguous { candidates } => several(*candidates, detail),
        ActionOutcome::Failed(FailReason::NotFound) => "В Корзине такого файла нет.".to_owned(),
        o => why(o).map_or_else(
            || "Не удалось вернуть из Корзины.".to_owned(),
            |w| format!("Не удалось вернуть: {w}."),
        ),
    }
}

pub(super) fn append_file(outcome: &ActionOutcome, detail: Option<&Detail>, top: bool) -> String {
    if let Some(t) = common(outcome, "дописался ли файл") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } if top => {
            format!("Вписал первой строкой в {}.", file_name(detail))
        }
        ActionOutcome::Done { .. } => format!("Дописал в {}.", file_name(detail)),
        ActionOutcome::Ambiguous { candidates } => several(*candidates, detail),
        ActionOutcome::Failed(FailReason::NotFound) => {
            absent("Не нашёл текстового файла с таким именем.", detail)
        }
        o => why(o).map_or_else(
            || "Не удалось дописать в файл.".to_owned(),
            |w| format!("Не удалось дописать в файл: {w}."),
        ),
    }
}

pub(super) fn write_file(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "записался ли файл") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => match detail {
            Some(Detail::Wrote {
                name,
                how: Wrote::Fixed { .. },
                open,
            }) => {
                let name = name.rsplit_once('.').map_or(&**name, |(stem, _)| stem);
                format!("Исправил {name}{}.", if *open { STALE } else { "" })
            }
            _ => format!("Сохранил {}.", file_name(detail)),
        },
        ActionOutcome::Failed(FailReason::NotFound) => "Не нашёл такой папки для этого.".to_owned(),
        o => why(o).map_or_else(
            || "Не удалось записать файл.".to_owned(),
            |w| format!("Не удалось записать файл: {w}."),
        ),
    }
}

/// Прочитанный документ ничего не говорит сам: отвечает мозг.
pub(super) fn pdf(outcome: &ActionOutcome, op: &PdfOp, detail: Option<&Detail>) -> String {
    let reading = matches!(op, PdfOp::Read { .. });
    let about = if reading {
        "прочитался ли файл"
    } else {
        "собрался ли PDF"
    };
    if let Some(t) = common(outcome, about) {
        return t;
    }
    match (outcome, detail) {
        (ActionOutcome::Done { .. }, Some(Detail::PdfMade(made))) => {
            let pages = plural(made.pages, "страница", "страницы", "страниц");
            let what = if let PdfOp::Pages { pages, drop, .. } = op {
                spoken_pages(pages.as_str(), *drop)
            } else {
                let files = plural(made.files, "файла", "файлов", "файлов");
                format!("Собрал один PDF из {} {files}", made.files)
            };
            format!(
                "{what}: {}, {} {pages}. Исходное не менял.",
                made.name, made.pages
            )
        }
        (ActionOutcome::Done { .. }, _) => String::new(),
        (ActionOutcome::Ambiguous { candidates }, _) => several(*candidates, detail),
        (ActionOutcome::Failed(FailReason::NotFound), _) if reading => {
            absent("Не нашёл такого файла.", detail)
        }
        (ActionOutcome::Failed(FailReason::NotFound), _) => "Не нашёл такого PDF.".to_owned(),
        (o, _) if reading => why(o).map_or_else(
            || "Файл прочитать не вышло.".to_owned(),
            |w| format!("Файл не прочитал: {w}."),
        ),
        (o, _) => why(o).map_or_else(
            || "С PDF не вышло.".to_owned(),
            |w| format!("С PDF не вышло: {w}."),
        ),
    }
}

/// Что сделано со страницами «2-5,last», словами.
fn spoken_pages(pages: &str, drop: bool) -> String {
    let one = !pages.contains(['-', ',']);
    let done = match (pages, drop, one) {
        ("last", false, _) => return "Сохранил отдельно последнюю страницу".to_owned(),
        ("last", true, _) => return "Сохранил всё, кроме последней страницы".to_owned(),
        (_, false, true) => "Сохранил отдельно страницу",
        (_, false, false) => "Сохранил отдельно страницы",
        (_, true, true) => "Сохранил всё, кроме страницы",
        (_, true, false) => "Сохранил всё, кроме страниц",
    };
    let pages = pages.replace(',', ", ").replace("last", "последняя");
    format!("{done} {pages}")
}

/// «По трём папкам».
fn by_folders(n: usize) -> String {
    const COUNT: [&str; 6] = ["одной", "двум", "трём", "четырём", "пяти", "шести"];
    let count = n.checked_sub(1).and_then(|i| COUNT.get(i));
    let folders = if n == 1 { "папке" } else { "папкам" };
    count.map_or_else(|| format!("{n} {folders}"), |c| format!("{c} {folders}"))
}

pub(super) fn sorted(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let (ActionOutcome::Cancelled { .. }, Some(Detail::Sorted(folder, n))) = (outcome, detail)
        && n.moved > 0
    {
        let files = plural(n.moved, "файл", "файла", "файлов");
        return format!(
            "Остановил. В папке «{folder}» успел разложить {} {files}.",
            n.moved
        );
    }
    if let Some(t) = common(outcome, "разложились ли файлы") {
        return t;
    }
    match (outcome, detail) {
        (
            ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. },
            Some(Detail::Sorted(folder, n)),
        ) => {
            let skipped = match n.skipped {
                0 => String::new(),
                s => format!(", {s} пропустил"),
            };
            if n.moved == 0 {
                return format!("В папке «{folder}» таких файлов нет{skipped}.");
            }
            let files = plural(n.moved, "файл", "файла", "файлов");
            let folders = by_folders(n.folders);
            format!(
                "В папке «{folder}» разложил {} {files} по {folders}{skipped}.",
                n.moved
            )
        }
        (ActionOutcome::Ambiguous { .. }, _) => {
            "Таких папок несколько. Скажите, какую разложить.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::NotFound), _) => absent("Не нашёл такой папки.", detail),
        (o, _) => why(o).map_or_else(
            || "Не удалось разложить файлы.".to_owned(),
            |w| format!("Не разложил: {w}."),
        ),
    }
}

/// Число веса в названных единицах с одной десятой: на картине все числа в одной мере.
pub(crate) fn weight_in(bytes: u64, unit: u64) -> String {
    let tenths = u128::from(bytes) * 10 / u128::from(unit.max(1));
    let name = if unit >= 1 << 30 { "ГБ" } else { "МБ" };
    format!("{},{} {name}", tenths / 10, tenths % 10)
}

/// Самый большой файл папки и самая большая папка в ней: «Самый большой файл в папке «Загрузки»: кино.mkv, 3,0 ГБ.» Имя дал
/// не хозяин, поэтому вся фраза чужой текст.
pub(crate) fn largest(told: &FolderTold) -> String {
    let place = match &*told.folder {
        "" => "открытой папке".to_owned(),
        name => format!("папке «{name}»"),
    };
    let counted = if told.partial || told.cloud > 0 {
        " из посчитанных"
    } else {
        ""
    };
    let name = told.names.expose();
    let name = name.strip_suffix('.').unwrap_or(name);
    let weight = weight(told.largest);
    let folder = told.inner.first().map_or_default(|(name, bytes)| {
        let name = name.expose();
        let name = name.strip_suffix('.').unwrap_or(name);
        format!(
            " Самая большая папка внутри: «{name}», {}.",
            self::weight(*bytes)
        )
    });
    format!("Самый большой файл{counted} в {place}: {name}, {weight}.{folder}")
}

/// «В папке «Загрузки» 214 файлов и 12 папок.» Имена звучат следом.
fn lies_there(told: &FolderTold, place: &str) -> String {
    let place = place.replacen('в', "В", 1);
    let (n, dirs) = (told.files, told.folders);
    let files = format!("{n} {}", plural(n, "файл", "файла", "файлов"));
    let folders = format!("{dirs} {}", plural(dirs, "папка", "папки", "папок"));
    match (n, dirs) {
        _ if told.partial => format!("{place} не меньше {files}, дальше не досмотрел."),
        (0, 0) => format!("{place} пусто."),
        (0, _) => format!("{place} {folders}, файлов нет."),
        (_, 0) => format!("{place} {files}."),
        _ => format!("{place} {files} и {folders}."),
    }
}

pub(super) fn folder_told(
    outcome: &ActionOutcome,
    ask: FolderAsk,
    detail: Option<&Detail>,
) -> String {
    if let Some(t) = common(outcome, "верно ли посмотрел") {
        return t;
    }
    let (ActionOutcome::Done { .. }, Some(Detail::Folder(told))) = (outcome, detail) else {
        return match outcome {
            ActionOutcome::Ambiguous { .. } => {
                "Таких папок несколько. Скажите, какую посмотреть.".to_owned()
            }
            ActionOutcome::Failed(FailReason::NotFound) => absent("Не нашёл такой папки.", detail),
            o => why(o).map_or_else(
                || "Не удалось посмотреть папку.".to_owned(),
                |w| format!("Не посмотрел: {w}."),
            ),
        };
    };
    let n = told.files;
    if let FolderAsk::Fresh(p) = ask {
        let place = match &*told.folder {
            "" => "в открытой папке".to_owned(),
            name => format!("в папке «{name}»"),
        };
        if p == Period::Ever {
            return lies_there(told, &place);
        }
        let when = period(p);
        if told.partial {
            let files = plural(n, "новый файл", "новых файла", "новых файлов");
            return format!("{when} {place} не меньше {n} {files}, дальше не досмотрел.");
        }
        return if n == 0 {
            format!("{when} {place} новых файлов нет.")
        } else {
            let files = plural(n, "новый файл", "новых файла", "новых файлов");
            format!("{when} {place} {n} {files}.")
        };
    }
    let folder = match &*told.folder {
        "" => "Открытая папка".to_owned(),
        name => format!("Папка «{name}»"),
    };
    let cloud = match told.cloud {
        0 => "",
        _ => " Лежащее только в облаке не считал.",
    };
    let weight = weight(told.bytes);
    if told.partial {
        format!("{folder} весит не меньше {weight}, дальше не досчитал.{cloud}")
    } else if n == 0 && told.cloud == 0 {
        format!("{folder} пустая.")
    } else {
        let files = plural(n, "файл", "файла", "файлов");
        format!("{folder} весит {weight}, в ней {n} {files}.{cloud}")
    }
}

pub(super) fn create_folder(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "создалась ли папка") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Создал папку {}.", file_name(detail)),
        ActionOutcome::AlreadyDone { .. } => {
            format!("Папка {} уже есть.", file_name(detail))
        }
        ActionOutcome::Failed(FailReason::NotFound) => "Не нашёл такой папки для этого.".to_owned(),
        o => why(o).map_or_else(
            || "Не удалось создать папку.".to_owned(),
            |w| format!("Не удалось создать папку: {w}."),
        ),
    }
}
