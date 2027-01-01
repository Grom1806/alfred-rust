//! Документ Office: архив, внутри которого части в XML.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use encoding_rs::UTF_8;
use zip::ZipArchive;

use crate::{MAX_CHARS, MAX_PART, MAX_PARTS, Paper, PaperError, Unit, sheet, xml};

type Zip<'a> = ZipArchive<Cursor<&'a [u8]>>;

/// Части книги после распаковки не больше этого: разбирает их чужая библиотека, а сжать можно и
/// сотню гигабайт нулей.
const MAX_BOOK: u64 = 256 * 1024 * 1024;

/// Одна часть текстом. `None`: такой нет.
fn part(zip: &mut Zip<'_>, name: &str) -> Result<Option<String>, PaperError> {
    let Ok(file) = zip.by_name(name) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(MAX_PART + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PaperError::Broken)?;
    if bytes.len() as u64 > MAX_PART {
        return Err(PaperError::TooBig);
    }
    Ok(Some(UTF_8.decode(&bytes).0.into_owned()))
}

/// Место части, названной из `from`: «slides/slide1.xml» рядом с «ppt/presentation.xml».
fn place(from: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_owned();
    }
    let mut path: Vec<&str> = from.split('/').collect();
    path.pop();
    for step in target.split('/') {
        match step {
            ".." => drop(path.pop()),
            "." => {}
            step => path.push(step),
        }
    }
    path.join("/")
}

/// Где лежат связи части: у «ppt/presentation.xml» это «ppt/_rels/presentation.xml.rels».
fn links_of(name: &str) -> String {
    let (folder, own) = name.rsplit_once('/').map_or(("", name), |(f, n)| (f, n));
    let slash = if folder.is_empty() { "" } else { "/" };
    format!("{folder}{slash}_rels/{own}.rels")
}

/// Не раздуется ли книга при чтении: части распаковываются вхолостую, но до предела.
fn fits(zip: &mut Zip<'_>) -> Result<(), PaperError> {
    let mut left = MAX_BOOK;
    for at in 0..zip.len() {
        let file = zip.by_index(at).map_err(|_| PaperError::Broken)?;
        let took = std::io::copy(&mut file.take(left + 1), &mut std::io::sink());
        let took = took.map_err(|_| PaperError::Broken)?;
        left = left.checked_sub(took).ok_or(PaperError::TooBig)?;
    }
    Ok(())
}

pub(crate) fn read(bytes: &[u8]) -> Result<Paper, PaperError> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| PaperError::Broken)?;
    let ods = "application/vnd.oasis.opendocument.spreadsheet";
    if part(&mut zip, "mimetype")?.is_some_and(|m| m.starts_with(ods)) {
        fits(&mut zip)?;
        return sheet::read(bytes);
    }
    let Some(top) = part(&mut zip, "_rels/.rels")? else {
        return Err(PaperError::Unknown);
    };
    let main = xml::links(&top)
        .into_iter()
        .find(|l| l.kind == "officeDocument")
        .map(|l| place("", &l.target))
        .ok_or(PaperError::Unknown)?;
    // Книга в двоичном виде: XML в ней нет совсем.
    let binary = std::path::Path::new(&main)
        .extension()
        .is_some_and(|e| e == "bin");
    let body = if binary {
        String::new()
    } else {
        part(&mut zip, &main)?.ok_or(PaperError::Broken)?
    };
    match xml::root(&body).as_deref() {
        Some("document") => Ok(Paper::whole(xml::text(&body)?)),
        Some("presentation") => slides(&mut zip, &main, &body),
        Some("workbook") => {
            fits(&mut zip)?;
            sheet::read(bytes)
        }
        None if binary => {
            fits(&mut zip)?;
            sheet::read(bytes)
        }
        _ => Err(PaperError::Unknown),
    }
}

/// Слайды в том порядке, в каком их показывают, а не в каком они лежат в архиве.
fn slides(zip: &mut Zip<'_>, main: &str, body: &str) -> Result<Paper, PaperError> {
    let links = part(zip, &links_of(main))?.unwrap_or_default();
    let places: HashMap<String, String> = xml::links(&links)
        .into_iter()
        .map(|l| (l.id, place(main, &l.target)))
        .collect();
    let mut paper = Paper {
        unit: Unit::Slide,
        ..Paper::default()
    };
    let mut left = MAX_CHARS;
    for id in xml::values(body, "sldId", "r:id") {
        // Один огромный слайд можно назвать тысячу раз: лишнего не держим.
        if paper.parts.len() == MAX_PARTS || left == 0 {
            paper.cut = true;
            break;
        }
        let slide = places.get(&id).ok_or(PaperError::Broken)?;
        let slide = part(zip, slide)?.ok_or(PaperError::Broken)?;
        let text = xml::text(&slide)?;
        left = left.saturating_sub(text.chars().count());
        paper.parts.push(text);
    }
    Ok(paper)
}
