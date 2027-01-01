//! Разметка документа Word, которую отдаёт сама программа: один вызов вместо сотен вопросов о
//! виде. Из неё выброшено то, что Word меняет сам, поэтому равны ровно те документы, которые
//! равны для хозяина.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

/// Свои пометки программы: номера абзацев, правок, частей файла и объектов.
const SERVICE: [&str; 15] = [
    "w14:paraId",
    "w14:textId",
    "wp14:anchorId",
    "wp14:editId",
    "xml:space",
    "w:author",
    "w:date",
    "w:initials",
    "r:id",
    "r:embed",
    "r:link",
    "r:pict",
    "o:spid",
    "ShapeID",
    "ObjectID",
];

/// Абзац разметки: вид вместе с текстом и сам текст.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) look: String,
    pub(crate) text: String,
}

/// Тег без того, что программа меняет сама и чего хозяин не видит: номера правок и абзацев. Кто
/// и когда правил, не идёт никуда: там имя хозяина.
fn tidy(tag: &str) -> String {
    let mut out = String::new();
    let mut rest = tag;
    while let Some((head, tail)) = rest.split_once("=\"") {
        let Some((value, after)) = tail.split_once('"') else {
            break;
        };
        let (before, name) = head.rsplit_once(char::is_whitespace).unwrap_or((head, ""));
        out.push_str(before.trim_end());
        let service = name.starts_with("w:rsid")
            || SERVICE.contains(&name)
            || (name == "id" && value.starts_with("_x0000_"));
        if !service {
            let _ = write!(out, " {name}=\"{value}\"");
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Разметка тела документа по абзацам. Соседние куски с одинаковым видом сливаются: программа
/// режет их по своим причинам (проверка правописания, номера правок).
pub(crate) fn pieces(xml: &str) -> Vec<Piece> {
    let from = xml.find("<w:body>").map_or(0, |at| at + "<w:body>".len());
    let to = xml.rfind("</w:body>").unwrap_or(xml.len());
    let mut found = Vec::new();
    let mut now = Piece::default();
    // Вид текущего куска; `None` — мы не внутри куска.
    let mut run: Option<String> = None;
    let mut dressing = false;
    // Вид прошлого куска, если после него ничего не было.
    let mut last: Option<String> = None;
    for part in xml.get(from..to).unwrap_or_default().split('<').skip(1) {
        let (tag, text) = part.split_once('>').unwrap_or((part, ""));
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|n| !n.is_empty())
            .unwrap_or_default();
        let (closes, empty) = (tag.starts_with('/'), tag.ends_with('/'));
        let mut inside = String::new();
        match (name, &mut run) {
            // Меняются сами: орфография, разбивка страниц, язык, место прошлой правки.
            (
                "w:proofErr"
                | "w:lastRenderedPageBreak"
                | "w:lang"
                | "w:bookmarkStart"
                | "w:bookmarkEnd"
                | "w:noProof",
                _,
            ) => {}
            ("w:r", _) if !empty => {
                if closes {
                    last = run.take();
                } else {
                    run = Some(String::new());
                }
            }
            ("w:rPr", Some(_)) => dressing = !closes && !empty,
            (_, Some(look)) if dressing => {
                let _ = write!(look, "<{}>", tidy(tag));
            }
            ("w:t", Some(_)) => {}
            (_, Some(_)) => {
                let _ = write!(inside, "<{}>", tidy(tag));
            }
            (_, None) => {
                last = None;
                let _ = write!(now.look, "<{}>", tidy(tag));
            }
        }
        if !dressing {
            inside.push_str(text);
            if let (Some(look), false) = (&run, inside.is_empty()) {
                if last.as_ref() != Some(look) {
                    let _ = write!(now.look, "[{look}]");
                }
                last = Some(look.clone());
                now.look.push_str(&inside);
                // Код поля хозяин в тексте не видит.
                if name != "w:instrText" {
                    now.text.push_str(text);
                }
            }
        }
        if name == "w:p" && (closes || empty) {
            // Пустое описание вида значит то же, что его отсутствие.
            now.look = now.look.replace("<w:rPr></w:rPr>", "");
            now.look = now.look.replace("<w:pPr></w:pPr>", "");
            found.push(std::mem::take(&mut now));
        }
    }
    found.push(now);
    found
}

/// Содержимое частей с таким началом имени: `/word/header`.
fn parts<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    xml.split("<pkg:part ")
        .skip(1)
        .filter(|part| {
            part.split_once("pkg:name=\"")
                .is_some_and(|(before, at)| !before.contains('>') && at.starts_with(name))
        })
        .filter_map(|part| {
            let part = part.split_once("<pkg:xmlData>")?.1;
            Some(part.split_once("</pkg:xmlData>")?.0)
        })
        .collect()
}

/// Описания стилей, которыми написан текст. Остальные не важны: программа заводит их сама и
/// после отмены не убирает.
fn styles(xml: &str, body: &[Piece]) -> Vec<String> {
    const USED: &str = "<w:pStyle w:val=\"";
    let used: BTreeSet<&str> = body
        .iter()
        .flat_map(|p| p.look.split(USED).skip(1))
        .filter_map(|rest| rest.split('"').next())
        .collect();
    let mut found = Vec::new();
    for style in parts(xml, "/word/styles.xml")
        .into_iter()
        .flat_map(|part| part.split("<w:style ").skip(1))
    {
        let Some((style, _)) = style.split_once("</w:style>") else {
            continue;
        };
        let (head, _) = style.split_once('>').unwrap_or_default();
        let id = head.split_once("w:styleId=\"").map_or("", |(_, id)| id);
        let id = id.split('"').next().unwrap_or_default();
        if head.contains("w:default=\"1\"") || used.contains(id) {
            found.push(
                style
                    .split('<')
                    .filter(|tag| !tag.starts_with("w:rsid") && !tag.starts_with("w:lang"))
                    .collect(),
            );
        }
    }
    found
}

/// Отпечаток всего, что видит хозяин: текст, вид, поля страницы, стили и непустые колонтитулы.
/// Пустой колонтитул от его отсутствия не отличается.
pub(crate) fn markup_print(xml: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    let body = pieces(xml);
    styles(xml, &body).hash(&mut hash);
    for piece in &body {
        for (i, tag) in piece.look.split('<').enumerate() {
            let service = ["w:headerReference", "w:footerReference"];
            if !service.iter().any(|name| tag.starts_with(name)) {
                (i == 0, tag).hash(&mut hash);
            }
        }
    }
    let mut edges = Vec::new();
    for part in ["/word/header", "/word/footer"] {
        for text in parts(xml, part) {
            let holds = [
                "<w:t>",
                "<w:t ",
                "<w:fld",
                "<w:drawing",
                "<w:pict",
                "<w:object",
            ];
            if holds.iter().any(|tag| text.contains(tag)) {
                let looks: Vec<String> = pieces(text).into_iter().map(|p| p.look).collect();
                edges.push((part, looks));
            }
        }
    }
    edges.sort();
    edges.hash(&mut hash);
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::{markup_print, pieces};

    /// Программа сама режет куски и ставит номера правок: это не изменение. Жирное слово,
    /// отступ и картинка — изменение.
    #[test]
    fn only_what_the_owner_sees_makes_a_difference() {
        let body = |inside: &str| pieces(&format!("<x><w:body>{inside}<w:sectPr/></w:body></x>"));
        let plain =
            body("<w:p w:rsidR=\"01\" w14:paraId=\"5A\"><w:r><w:t>Дайте отпуск</w:t></w:r></w:p>");
        assert_eq!(plain[0].text, "Дайте отпуск");
        let cut = body(
            "<w:p w:rsidR=\"02\"><w:pPr><w:rPr><w:lang w:val=\"ru-RU\"/></w:rPr></w:pPr>\
             <w:r w:rsidRPr=\"03\"><w:t xml:space=\"preserve\">Дайте </w:t></w:r>\
             <w:proofErr w:type=\"spellStart\"/><w:r><w:rPr><w:lang w:val=\"en-US\"/></w:rPr>\
             <w:t>отпуск</w:t></w:r><w:proofErr w:type=\"spellEnd\"/></w:p>",
        );
        assert_eq!(cut, plain);
        let tracked = body(
            "<w:p><w:ins w:id=\"1\" w:author=\"Имя\" w:date=\"2026\"><w:r><w:t>а</w:t></w:r></w:ins></w:p>",
        );
        assert_eq!(tracked[0].look, "<w:p><w:ins w:id=\"1\">[]а</w:ins></w:p>");
        for other in [
            "<w:p><w:r><w:t>Дайте </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>отпуск</w:t></w:r></w:p>",
            "<w:p><w:pPr><w:ind w:firstLine=\"709\"/></w:pPr><w:r><w:t>Дайте отпуск</w:t></w:r></w:p>",
            "<w:p><w:r><w:t>Дайте отпуск</w:t></w:r><w:r><w:br/></w:r></w:p>",
        ] {
            assert_ne!(body(other), plain, "{other}");
        }
    }

    /// Чтение создаёт пустые колонтитулы и сдвигает номера частей: документ для хозяина тот же.
    /// Номер страницы, поля и кегль стиля — уже другой.
    #[test]
    fn empty_headers_are_no_change_but_page_numbers_are() {
        let whole = |refs: &str, footer: &str, size: u32| {
            markup_print(&format!(
                "<pkg:part pkg:name=\"/word/document.xml\"><pkg:xmlData><w:body><w:p><w:r>\
                 <w:t>а</w:t></w:r></w:p><w:sectPr>{refs}<w:pgSz w:w=\"1\"/></w:sectPr></w:body>\
                 </pkg:xmlData></pkg:part><pkg:part pkg:name=\"/word/footer1.xml\"><pkg:xmlData>\
                 <w:ftr><w:p>{footer}</w:p></w:ftr></pkg:xmlData></pkg:part>\
                 <pkg:part pkg:name=\"/word/styles.xml\"><pkg:xmlData>\
                 <w:style w:default=\"1\" w:styleId=\"a\"><w:sz w:val=\"{size}\"/></w:style>\
                 <w:style w:styleId=\"b{size}\"></w:style></pkg:xmlData></pkg:part>"
            ))
        };
        let plain = whole("", "", 22);
        let refs = "<w:footerReference w:type=\"default\" r:id=\"rId6\"/>";
        assert_eq!(whole(refs, "", 22), plain);
        assert_ne!(whole(refs, "<w:r><w:t>1</w:t></w:r>", 22), plain);
        assert_ne!(whole("<w:titlePg/>", "", 22), plain);
        assert_ne!(whole("", "", 24), plain);
    }
}
