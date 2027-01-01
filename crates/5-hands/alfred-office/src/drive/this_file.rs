//! «Открой закупку и поправь там число»: правка идёт в этот файл. Программа без него запустила бы
//! новую пустую книгу, а впереди могла бы стоять другая, и число легло бы не туда.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Res, Session};
use crate::com::Com;
use crate::ops::App;

/// Почему ничего не сделано: по этим словам причину узнаёт и хозяин.
pub const NOT_THAT_FILE: &str = "того файла среди открытых нет";

/// Файл, который открыло дело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThisFile {
    /// Имя без папки, вида и больших букв: расширение в имени документа программы то пишут, то нет.
    name: u64,
    /// Весь путь, если он известен: «смета» из другой папки зовётся так же, и пока новая грузится,
    /// впереди стоит она.
    path: Option<u64>,
}

impl ThisFile {
    /// Файл по имени или по всему пути.
    #[must_use]
    pub fn of(path: &str) -> Self {
        Self {
            name: Self::named(path),
            path: on_disk(path),
        }
    }

    fn named(path: &str) -> u64 {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).trim();
        key(name.rsplit_once('.').map_or(name, |(stem, _)| stem))
    }
}

fn key(text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    text.to_lowercase().hash(&mut hash);
    hash.finish()
}

/// Путь на диске одним числом. У файла из `OneDrive` программа называет адрес в сети, а у ещё не
/// сохранённого одно имя: сверять такое не с чем.
fn on_disk(path: &str) -> Option<u64> {
    let path = path.trim().replace('/', "\\");
    if !path.contains('\\') || path.contains(":\\\\") {
        return None;
    }
    // Один файл зовут по-разному: сетевой диск буквой и адресом, папку коротким именем или ссылкой.
    let real = std::fs::canonicalize(&path);
    let path = real.map_or(path, |real| real.to_string_lossy().into_owned());
    Some(match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => key(&format!(r"\\{share}")),
        None => key(path.strip_prefix(r"\\?\").unwrap_or(&path)),
    })
}

/// Тот ли это документ. Программа занята и пути не назвала: ещё неизвестно, значит не он.
pub(super) fn is_it<C: Com>(s: &Session<'_, C>, document: &C::Obj, file: ThisFile) -> bool {
    let named = |name: &str| ThisFile::named(name) == file.name;
    let there = |path| {
        s.text(document, "FullName")
            .is_ok_and(|full| on_disk(&full).is_none_or(|full| full == path))
    };
    s.text(document, "Name").is_ok_and(|name| named(&name)) && file.path.is_none_or(there)
}

/// Стоит ли файл впереди в программе `app`. Открыт, но заслонён другим документом: выводится вперёд.
pub fn shows<C: Com>(com: &C, app: App, file: ThisFile) -> bool {
    let s = Session { com };
    find(&s, app, file).unwrap_or(false)
}

fn find<C: Com>(s: &Session<'_, C>, app: App, file: ThisFile) -> Res<bool> {
    let (all, active) = app.documents();
    let application = s.com.attach(app.prog_id())?;
    let documents = s.obj(&application, all, &[])?;
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(&documents, "Count")? as i32;
    if count < 1 {
        return Ok(false);
    }
    if is_it(s, &s.obj(&application, active, &[])?, file) {
        return Ok(true);
    }
    for i in 1..=count.min(100) {
        let document = s.item(&application, all, i)?;
        if is_it(s, &document, file) {
            let window = if app == App::PowerPoint {
                s.item(&document, "Windows", 1)?
            } else {
                document
            };
            s.call(&window, "Activate", &[])?;
            return Ok(is_it(s, &s.obj(&application, active, &[])?, file));
        }
    }
    Ok(false)
}
