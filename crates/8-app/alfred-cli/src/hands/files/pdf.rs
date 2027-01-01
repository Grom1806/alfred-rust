//! Документы: какой файл прочитать, а для PDF ещё что из них собрать и куда положить новый.
//!
//! Исходные только читаются. Новый файл ложится рядом с первым из них под свободным именем,
//! «верни как было» убирает его в Корзину.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use alfred_domain::{PdfOp, Target};
use alfred_exec::{CancelToken, ForeignText, HandsError, PaperText, PaperUnit, PdfDone, PdfMade};
use alfred_files::{Kind, Scope, Shell, TEXT_EXTS, natural};
use alfred_pdf::{Answer, Job, Paper, PdfError, Unit};

use super::FsHands;
use super::origin::Origin;
use super::words::{full_path, map_err, plain};

/// Больше файлов за раз не собирается: столько и выделяют, и смотрят.
const MAX_FILES: usize = 300;
/// Столько букв исходного имени остаётся в новом.
const STEM_CHARS: usize = 80;

const NOT_OPEN: HandsError =
    HandsError::Failed("не вижу открытого или выделенного PDF, назовите файл");
const NO_PAPER: HandsError =
    HandsError::Failed("не вижу открытого PDF или выделенного файла, назовите его");
const NOTHING: HandsError = HandsError::Failed("там нет ни PDF, ни фото JPG или PNG");
const ONE: HandsError = HandsError::Failed("файл всего один, соединять не с чем");
const MANY: HandsError =
    HandsError::Failed("файлов слишком много, больше трёхсот за раз не собираю");
const SCAN: HandsError =
    HandsError::Failed("в нём нет текста: это картинки или скан, а их я в PDF ещё не читаю");
const EMPTY: HandsError = HandsError::Failed("в нём нет текста");
const NOT_PAPER: HandsError = HandsError::Failed(
    "такие файлы читать не умею: читаю PDF, Word, Excel, PowerPoint и обычный текст",
);
/// Виды файлов, среди которых ищется документ.
const PAPERS: [Kind; 5] = [Kind::Pdf, Kind::Doc, Kind::Sheet, Kind::Slides, Kind::Code];

/// Файл и то, вправе ли мы его трогать: показанный хозяином бывает и вне его папок.
type Source = (PathBuf, Scope);

const fn why(e: &PdfError) -> HandsError {
    HandsError::Failed(match e {
        PdfError::Unknown => "умею только PDF, JPG и PNG, а среди файлов есть другой",
        PdfError::Old => "это старый формат Word или PowerPoint, сохраните файл как docx или pptx",
        PdfError::Broken => "файл повреждён",
        PdfError::Locked => "файл под паролем",
        PdfError::Guarded => "автор запретил менять этот файл",
        PdfError::TooBig => "файлы слишком большие",
        PdfError::NoSuchPages(_) => "таких страниц в файле нет",
        PdfError::Unreadable => "файл не открылся, возможно, он занят",
        PdfError::Failed => "не смог его разобрать, возможно, он повреждён",
    })
}

fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    match ext.as_str() {
        "pdf" => Some(Kind::Pdf),
        "jpg" | "jpeg" | "png" => Some(Kind::Image),
        _ => None,
    }
}

fn ext_of(path: &Path) -> &str {
    path.extension().and_then(|e| e.to_str()).unwrap_or("")
}

/// Документ, текст которого мы читаем.
pub(super) fn is_paper(path: &Path) -> bool {
    alfred_pdf::readable(ext_of(path))
}

/// Документы, лежащие прямо в папке `dir`.
pub(super) fn papers(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    // Вид записи Windows отдаёт вместе с именем, а за сведениями о каждом файле пришлось бы ходить.
    let files = files.filter(|f| f.file_type().is_ok_and(|kind| kind.is_file()));
    files.map(|f| f.path()).filter(|p| is_paper(p)).collect()
}

/// Файлы папки, из которых собирается PDF, по порядку имён: фотографии, а если их нет, то PDF.
pub(super) fn inside(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = files.map(|f| f.path()).filter(|p| p.is_file()).collect();
    let photos = files.iter().any(|p| kind_of(p) == Some(Kind::Image));
    let kind = if photos { Kind::Image } else { Kind::Pdf };
    files.retain(|p| kind_of(p) == Some(kind));
    files.sort_by_cached_key(|p| natural(p));
    files
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.chars().take(STEM_CHARS).collect()
}

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// Файл по имени; из нескольких похожих тот, что назван целиком.
    fn named_file(&self, query: &str, kind: Kind) -> Result<PathBuf, HandsError> {
        self.resolve(query, Some(kind)).or_else(|e| match e {
            HandsError::Ambiguous(_) => self.resolve_exact(query, Some(kind)).map_err(|_| e),
            // Только что собранного поиск мог ещё не увидеть.
            HandsError::NotFound => {
                let made = self.made(query).map(|(path, _)| path);
                made.filter(|p| Kind::from_ext(ext_of(p)) == kind).ok_or(e)
            }
            e => Err(e),
        })
    }

    /// Документ по имени. Рядом с ним часто лежит картинка или архив с таким же: берётся тот,
    /// который мы читаем, а если таких несколько, решает тот, кто просил.
    fn named_paper(&self, query: &str) -> Result<PathBuf, HandsError> {
        let why = match self.resolve(query, None) {
            Ok(path) if is_paper(&path) => return Ok(path),
            // Документа с таким именем нет, а что лежит в папке, скажет [`FileHands::near`].
            Ok(path) if path.is_dir() => HandsError::NotFound,
            Ok(_) => NOT_PAPER,
            Err(e @ (HandsError::Ambiguous(_) | HandsError::NotFound)) => e,
            Err(e) => return Err(e),
        };
        let mut found = None;
        for kind in PAPERS {
            match self.named_file(query, kind) {
                Ok(path) if !is_paper(&path) => {}
                Ok(_) if found.is_some() => return Err(why),
                Ok(path) => found = Some(path),
                Err(HandsError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        found.ok_or(why)
    }

    /// Готовый простой текст по имени целиком: перед хозяином, а нет, так один такой в его папках.
    /// Картинка или документ Word с тем же именем рядом не мешают.
    pub(super) fn text_file(&self, query: &str) -> Result<(PathBuf, Scope), HandsError> {
        let text = |p: &Path| TEXT_EXTS.iter().any(|t| ext_of(p).eq_ignore_ascii_case(t));
        if let Some(path) = self.paper_in_front(query).filter(|p| text(p)) {
            return Ok((path, Scope::Explicit));
        }
        let path = match self.source(query, true) {
            Ok(path) if text(&path) => path,
            Ok(_) | Err(HandsError::Ambiguous(_)) if !text(Path::new(query)) => {
                let with = |ext| self.source(&format!("{query}.{ext}"), true);
                let mut found = None;
                for ext in TEXT_EXTS {
                    match with(ext) {
                        Err(HandsError::NotFound) => {}
                        Ok(_) if found.is_some() => return Err(HandsError::Ambiguous(2)),
                        path => found = Some(path?),
                    }
                }
                found.ok_or(HandsError::NotFound)?
            }
            other => other?,
        };
        let scope = self.reach(None, &path)?;
        Ok((path, scope))
    }

    /// Документ с таким именем в папке, которая открыта перед хозяином: он ближе всех одноимённых.
    pub(super) fn paper_in_front(&self, query: &str) -> Option<PathBuf> {
        let quotes = |c| matches!(c, '"' | '«' | '»' | '\'');
        let wanted = plain(query.trim().trim_matches(quotes));
        let is = |n: Option<&OsStr>| n.is_some_and(|n| plain(&n.to_string_lossy()) == wanted);
        let dir = (self.front_folder)().filter(|_| !wanted.is_empty())?;
        let files = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
        let mut same: Vec<PathBuf> = files
            .filter(|p| (is(p.file_name()) || is(p.file_stem())) && p.is_file() && is_paper(p))
            .collect();
        same.pop().filter(|_| same.is_empty())
    }

    /// Один файл: названный, открытый впереди или выделенный. `any`: любой документ, который мы
    /// читаем, а без него только PDF.
    fn one_file(
        &self,
        file: &Target,
        any: bool,
        front: Option<&str>,
    ) -> Result<Source, HandsError> {
        let near = (any && !PdfOp::here(file))
            .then(|| self.paper_in_front(file.as_str()))
            .flatten();
        let (path, scope) = if let Some(path) = near {
            // Папка перед хозяином бывает и вне известных: системные защита не пустит.
            (path, Scope::Explicit)
        } else if !PdfOp::here(file) {
            let query = file.as_str();
            let path = if any {
                self.named_paper(query)?
            } else {
                self.named_file(query, Kind::Pdf)?
            };
            let path = self.only(query, path)?;
            let scope = self.reach(None, &path)?;
            (path, scope)
        } else if let Some(front) = front {
            let path = match full_path(front) {
                Some(path) => path,
                None => self.resolve_exact(front, Some(Kind::Pdf))?,
            };
            (path, Scope::Explicit)
        } else {
            let mut picked = (self.selected)();
            picked.retain(|p| kind_of(p) == Some(Kind::Pdf) || any && is_paper(p));
            match picked.len() {
                0 if any => return Err(NO_PAPER),
                0 => return Err(NOT_OPEN),
                1 => (picked.remove(0), Scope::Explicit),
                n => return Err(HandsError::Ambiguous(n)),
            }
        };
        let path = self.ops.readable(&path, scope).map_err(|e| map_err(&e))?;
        Ok((path, scope))
    }

    /// Что собрать вместе из одного названного: файл, фотографии папки или всё выделенное.
    /// `alone`: больше ничего не названо.
    fn parts(
        &self,
        file: &Target,
        alone: bool,
        front: Option<&str>,
    ) -> Result<Vec<Source>, HandsError> {
        let shown = |files: Vec<PathBuf>| -> Vec<Source> {
            files.into_iter().map(|p| (p, Scope::Explicit)).collect()
        };
        if PdfOp::here(file) {
            if front.is_some() {
                return Ok(vec![self.one_file(file, false, front)?]);
            }
            let mut picked = (self.selected)();
            picked.sort_by_cached_key(|p| natural(p));
            if let [dir] = picked.as_slice()
                && dir.is_dir()
            {
                return Ok(shown(inside(dir)));
            }
            // Среди выделенного чужой файл: собрать без него молча нельзя.
            if picked.iter().any(|p| kind_of(p).is_none()) {
                return Err(why(&PdfError::Unknown));
            }
            if picked.is_empty() {
                let dir = (self.front_folder)().ok_or(NOT_OPEN)?;
                picked = inside(&dir);
            }
            return Ok(shown(picked));
        }
        let query = file.as_str();
        let photo = kind_of(Path::new(query)) == Some(Kind::Image);
        let first = if photo { Kind::Image } else { Kind::Pdf };
        let exact = |kind| self.resolve_exact(query, Some(kind));
        // Папка, названная точно, важнее файла с похожим именем, а названная одна и с таким же:
        // из одного файла собирать нечего.
        let folder = exact(Kind::Folder).ok();
        let folder = folder.filter(|_| alone || exact(first).is_err());
        let found = match &folder {
            Some(folder) => Ok(folder.clone()),
            None => self.named_file(query, first),
        };
        let mut path = match found {
            Err(HandsError::NotFound) if !photo => match self.named_file(query, Kind::Image) {
                Err(HandsError::NotFound) => self.dest(query, false)?,
                found => found?,
            },
            found => found?,
        };
        if folder.is_none() {
            path = self.only(query, path)?;
        }
        let scope = self.reach(None, &path)?;
        let path = self.ops.readable(&path, scope).map_err(|e| map_err(&e))?;
        if path.is_dir() {
            let photos = inside(&path);
            return Ok(photos.into_iter().map(|p| (p, scope)).collect());
        }
        Ok(vec![(path, scope)])
    }

    pub(super) fn pdf_job(
        &self,
        op: &PdfOp,
        front: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<PdfDone, HandsError> {
        let ((first, scope), files, job, name) = match op {
            PdfOp::Read { file } => {
                let source = self.one_file(file, true, front)?;
                let job = Job::Read(source.0.clone());
                (source, 1, job, String::new())
            }
            PdfOp::Join { files, name } => {
                let mut all = Vec::new();
                for file in files {
                    all.extend(self.parts(file, files.len() == 1, front)?);
                }
                let first = all.first().cloned().ok_or(NOTHING)?;
                match all.len() {
                    1 if kind_of(&first.0) == Some(Kind::Pdf) => return Err(ONE),
                    n if n > MAX_FILES => return Err(MANY),
                    _ => {}
                }
                let more = match all.len() {
                    1 => String::new(),
                    n => format!(" и ещё {}", n - 1),
                };
                let own = format!("{}{more}", stem(&first.0));
                let files = all.len();
                let job = Job::Join(all.into_iter().map(|(p, _)| p).collect());
                (first, files, job, named(name, own))
            }
            PdfOp::Pages {
                file,
                pages,
                drop,
                name,
            } => {
                let source = self.one_file(file, false, front)?;
                let own = format!("{} ({})", stem(&source.0), said(pages.as_str(), *drop));
                let job = Job::Pick {
                    file: source.0.clone(),
                    pages: pages.as_str().to_owned(),
                    drop: *drop,
                };
                (source, 1, job, named(name, own))
            }
        };
        let origin = match &job {
            Job::Read(file) | Job::Pick { file, .. } => Origin::of([file.as_path()]),
            Job::Join(files) | Job::Taken(files) => Origin::of(files.iter().map(PathBuf::as_path)),
        };
        let answer = (self.pdf_work)(&job, &|| cancel.is_cancelled());
        match answer {
            None => Ok(PdfDone::Stopped),
            Some(Answer::Text(text)) => {
                if text.parts.iter().all(String::is_empty) {
                    return Err(if text.unit == Unit::Page { SCAN } else { EMPTY });
                }
                self.was_read(&first);
                Ok(PdfDone::Text(shown(&first, text, origin)))
            }
            // Дат съёмки здесь никто не просил.
            Some(Answer::Taken(_)) => Err(why(&PdfError::Failed)),
            Some(Answer::Made { bytes, count, .. }) => {
                if cancel.is_cancelled() {
                    return Ok(PdfDone::Stopped);
                }
                let dir = first.parent().ok_or(HandsError::NotFound)?;
                let done = self
                    .ops
                    .write_pdf(dir, &name, &bytes, origin.mark().as_deref(), scope)
                    .map_err(|e| map_err(&e))?;
                self.remember(&name, &done.path);
                let done = self.finish(&done);
                let made = PdfMade {
                    name: done.name,
                    pages: count,
                    files,
                };
                Ok(PdfDone::Made(made, done.undo))
            }
            Some(Answer::Failed {
                why: PdfError::Unknown,
                ..
            }) if matches!(op, PdfOp::Read { .. }) => Err(NOT_PAPER),
            Some(Answer::Failed { why: reason, .. }) => Err(why(&reason)),
        }
    }
}

/// Прочитанное вместе с именем файла и с тем, откуда он взялся.
fn shown(path: &Path, text: Paper, origin: Origin) -> PaperText {
    let foreign = |texts: Vec<String>| texts.into_iter().map(ForeignText::new).collect();
    PaperText {
        name: ForeignText::new(path.file_name().unwrap_or_default().to_string_lossy()),
        unit: match text.unit {
            Unit::Whole => PaperUnit::Whole,
            Unit::Page => PaperUnit::Page,
            Unit::Sheet => PaperUnit::Sheet,
            Unit::Slide => PaperUnit::Slide,
        },
        parts: foreign(text.parts),
        names: foreign(text.names),
        cut: text.cut,
        from: origin.sites,
        chat: origin.chat,
    }
}

/// Страницы для имени файла.
fn said(pages: &str, drop: bool) -> String {
    let one = !pages.contains(['-', ',']);
    let word = match (pages, drop, one) {
        ("last", false, _) => return "последняя страница".to_owned(),
        ("last", true, _) => return "без последней страницы".to_owned(),
        (_, false, true) => "страница",
        (_, false, false) => "страницы",
        (_, true, true) => "без страницы",
        (_, true, false) => "без страниц",
    };
    format!("{word} {}", pages.replace("last", "конец"))
}

/// Имя от хозяина, а без него своё.
fn named(name: &Target, own: String) -> String {
    // Точку в конце имени Windows не хранит.
    match name.as_str().trim_end_matches(['.', ' ']).trim() {
        "" => own,
        given => given.to_owned(),
    }
}
