//! Новый документ из страниц других: склейка и отбор.
//!
//! Страницы переезжают в новый файл вместе с тем, на что ссылаются, и больше ни с чем: выкинутая
//! страница не остаётся внутри невидимой.

use std::collections::BTreeSet;

use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, SaveOptions, dictionary};

use crate::{MAX_PAGES, MAX_STREAM, PageSpec, PdfError, photo};

/// Свойства страницы, которые бывают записаны выше неё.
const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
/// Так глубоко вложенных страниц не бывает.
const MAX_LEVELS: usize = 64;

/// Открыть документ на чтение.
pub(crate) fn open(bytes: &[u8]) -> Result<Document, PdfError> {
    // Перед заголовком бывает мусор: читалки его терпят до первого килобайта.
    let head = &bytes[..bytes.len().min(1024)];
    let start = head.windows(5).position(|w| w == b"%PDF-");
    let bytes = &bytes[start.ok_or(PdfError::Unknown)?..];
    let options = LoadOptions::with_max_decompressed_size(MAX_STREAM);
    match Document::load_mem_with_options(bytes, options) {
        Ok(doc) if doc.is_encrypted() => Err(PdfError::Locked),
        Ok(mut doc) => {
            // Ссылка в никуда после смены номеров указала бы на чужой объект. А в файле, который
            // пришлось чинить, она значит, что его часть пропала: страницы вышли бы пустыми.
            if sever(&mut doc) && doc.xref_recovery.is_some() {
                return Err(PdfError::Broken);
            }
            Ok(doc)
        }
        Err(lopdf::Error::InvalidPassword | lopdf::Error::Decryption(_)) => Err(PdfError::Locked),
        Err(_) => Err(PdfError::Broken),
    }
}

/// Стоит ли в словаре такое имя.
pub(crate) fn says(d: &Dictionary, key: &[u8], name: &[u8]) -> bool {
    d.get(key)
        .and_then(Object::as_name)
        .is_ok_and(|n| n == name)
}

/// Свойство страницы, своё или записанное выше.
pub(crate) fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut node = doc.get_dictionary(page).ok()?;
    for _ in 0..MAX_LEVELS {
        if let Ok(value) = node.get_deref(key, doc)
            && !value.is_null()
        {
            return Some(value.clone());
        }
        let up = node.get(b"Parent").and_then(Object::as_reference).ok()?;
        node = doc.get_dictionary(up).ok()?;
    }
    None
}

/// Ссылки на то, чего в документе нет, становятся пустыми. `true`: такие были.
fn sever(doc: &mut Document) -> bool {
    fn walk(object: &mut Object, there: &BTreeSet<ObjectId>) -> bool {
        let each = |all: &mut dyn Iterator<Item = &mut Object>| {
            all.fold(false, |lost, o| walk(o, there) | lost)
        };
        match object {
            Object::Reference(id) if !there.contains(id) => {
                *object = Object::Null;
                true
            }
            Object::Array(list) => each(&mut list.iter_mut()),
            Object::Dictionary(d) => each(&mut d.iter_mut().map(|(_, o)| o)),
            Object::Stream(s) => each(&mut s.dict.iter_mut().map(|(_, o)| o)),
            _ => false,
        }
    }
    let there = doc.objects.keys().copied().collect();
    let all = doc.objects.values_mut();
    all.fold(false, |lost, o| walk(o, &there) | lost)
}

/// Новый документ, который собирается.
struct Book {
    doc: Document,
    root: ObjectId,
    kids: Vec<Object>,
    layers: Vec<Object>,
    hidden: Vec<Object>,
}

impl Book {
    fn new() -> Self {
        let mut doc = Document::with_version("1.7");
        let root = doc.new_object_id();
        Self {
            doc,
            root,
            kids: Vec::new(),
            layers: Vec::new(),
            hidden: Vec::new(),
        }
    }

    fn room(&self, more: usize) -> Result<(), PdfError> {
        if self.kids.len() + more > MAX_PAGES {
            return Err(PdfError::TooBig);
        }
        Ok(())
    }

    /// Взять из документа страницы `keep` (номера с единицы) в этом порядке.
    fn take(&mut self, mut from: Document, keep: &[usize]) -> Result<(), PdfError> {
        self.room(keep.len())?;
        if from.was_encrypted() {
            return Err(PdfError::Guarded);
        }
        from.renumber_objects_with(self.doc.max_id + 1);
        let all: Vec<ObjectId> = from.page_iter().collect();
        let mut ready = Vec::new();
        for n in keep {
            let id = n.checked_sub(1).and_then(|n| all.get(n));
            let id = *id.ok_or(PdfError::NoSuchPages(all.len()))?;
            let page = from.get_dictionary(id).map_err(|_| PdfError::Broken)?;
            let mut page = page.clone();
            for key in INHERITED {
                if let Some(value) = inherited(&from, id, key) {
                    page.set(key, value);
                }
            }
            // Разметка и нити чтения описаны в старом документе целиком, сюда они не едут.
            for key in [b"StructParents".as_slice(), b"B", b"Tabs", b"Parent"] {
                page.remove(key);
            }
            ready.push((id, page));
        }
        self.layers_of(&from);
        // Ссылка на выкинутую страницу ведёт в никуда, а не тащит её за собой.
        for id in &all {
            from.objects.remove(id);
        }
        self.kids
            .extend(ready.iter().map(|(id, _)| Object::from(*id)));
        let pages = ready.into_iter().map(|(id, page)| (id, page.into()));
        from.objects.extend(pages);
        for object in from.objects.values_mut() {
            if let Object::Dictionary(d) = object
                && says(d, b"Subtype", b"Widget")
            {
                // Поле анкеты знает о своих соседях на других страницах.
                d.remove(b"Parent");
            }
        }
        sever(&mut from);
        for id in all {
            if let Ok(page) = from.get_dictionary_mut(id) {
                page.set("Parent", self.root);
            }
        }
        self.doc.max_id = from.max_id.max(self.doc.max_id);
        self.doc.objects.append(&mut from.objects);
        Ok(())
    }

    /// Скрытые слои остаются скрытыми.
    fn layers_of(&mut self, from: &Document) {
        let list = |d: &Dictionary, key: &[u8]| {
            let found = d.get_deref(key, from).and_then(Object::as_array);
            found.cloned().unwrap_or_default()
        };
        let Some(all) = from
            .catalog()
            .and_then(|c| c.get_deref(b"OCProperties", from))
            .and_then(Object::as_dict)
            .ok()
        else {
            return;
        };
        let layers = list(all, b"OCGs");
        if let Ok(usual) = all.get_deref(b"D", from).and_then(Object::as_dict) {
            if says(usual, b"BaseState", b"OFF") {
                let on = list(usual, b"ON");
                self.hidden
                    .extend(layers.iter().filter(|l| !on.contains(l)).cloned());
            }
            self.hidden.extend(list(usual, b"OFF"));
        }
        self.layers.extend(layers);
    }

    /// Готовый файл.
    fn finish(mut self) -> Result<Vec<u8>, PdfError> {
        let count = i64::try_from(self.kids.len()).map_err(|_| PdfError::TooBig)?;
        if count == 0 {
            return Err(PdfError::Broken);
        }
        self.doc.set_object(
            self.root,
            dictionary! { "Type" => "Pages", "Kids" => self.kids, "Count" => count },
        );
        let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => self.root };
        if !self.layers.is_empty() {
            let usual = dictionary! { "OFF" => self.hidden };
            catalog.set(
                "OCProperties",
                dictionary! { "OCGs" => self.layers, "D" => usual },
            );
        }
        let catalog = self.doc.add_object(catalog);
        self.doc.trailer.set("Root", catalog);
        self.doc.prune_objects();
        self.doc.renumber_objects();
        let mut out = Vec::new();
        let options = SaveOptions::builder()
            .use_object_streams(true)
            .use_xref_streams(true)
            .build();
        self.doc
            .save_with_options(&mut out, options)
            .map_err(|_| PdfError::Broken)?;
        Ok(out)
    }
}

/// Собрать файлы в один по порядку: PDF целиком, фотография отдельной страницей. Второе число -
/// сколько страниц вышло.
pub fn join<'a>(
    parts: impl IntoIterator<Item = Result<Vec<u8>, PdfError>> + 'a,
) -> Result<(Vec<u8>, usize), (usize, PdfError)> {
    let mut book = Book::new();
    for (n, part) in parts.into_iter().enumerate() {
        let add = |book: &mut Book| {
            let bytes = part?;
            if photo::known(&bytes) {
                book.room(1)?;
                let page = photo::page(&mut book.doc, bytes, book.root)?;
                book.kids.push(page.into());
                return Ok(());
            }
            let doc = open(&bytes)?;
            let all: Vec<usize> = (1..=doc.page_iter().count()).collect();
            if all.is_empty() {
                return Err(PdfError::Broken);
            }
            book.take(doc, &all)
        };
        add(&mut book).map_err(|why| (n, why))?;
    }
    let count = book.kids.len();
    Ok((book.finish().map_err(|why| (0, why))?, count))
}

/// Новый документ из страниц `spec`, а с `drop` из всех, кроме них. Вторым идут номера страниц,
/// которые в него вошли.
pub fn pick(bytes: &[u8], spec: &PageSpec, drop: bool) -> Result<(Vec<u8>, Vec<usize>), PdfError> {
    let doc = open(bytes)?;
    let count = doc.page_iter().count();
    if count == 0 {
        return Err(PdfError::Broken);
    }
    let named = spec.numbers(count).ok_or(PdfError::NoSuchPages(count))?;
    let keep: Vec<usize> = if drop {
        (1..=count).filter(|n| !named.contains(n)).collect()
    } else {
        named
    };
    if keep.is_empty() {
        return Err(PdfError::NoSuchPages(count));
    }
    let mut book = Book::new();
    book.take(doc, &keep)?;
    Ok((book.finish()?, keep))
}
