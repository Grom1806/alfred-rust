//! Проверка «богатого» SVG от мозга перед рендером и вставкой в чужую программу.
//!
//! Вход чужой, поэтому список разрешённого: градиенты, `defs`, `use`, `clipPath`, текст и фигуры.
//! Скриптов, обработчиков событий, стилевых листов, картинок, фильтров и любых внешних ссылок
//! нет. Отдельно ограничены вещи, которые дают взрыв времени или памяти при рендере (вложенные
//! `use`, много `clip-path`, глубина). Разбор тем же `roxmltree`, что и у рендерера, так что
//! проверяется ровно то, что будет нарисовано. DTD и сущности запрещены.

use std::collections::HashMap;

use crate::svg::SvgError;

/// Предел размера богатого SVG в байтах.
pub const MAX_RICH_BYTES: usize = 120 * 1024;
/// Предел числа элементов (после разворачивания `use` — в 4 раза больше).
const MAX_ELEMENTS: usize = 5000;
/// Предел вложенности.
const MAX_DEPTH: usize = 32;
/// Предел числа `use`.
const MAX_USES: usize = 300;
/// Предел числа ссылок `clip-path`: каждая стоит маски размером с холст.
const MAX_CLIPS: usize = 100;
/// Крайнее соотношение сторон холста.
const MAX_ASPECT: f32 = 10.0;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

const ELEMENTS: [&str; 19] = [
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "use",
];

/// Значение атрибута не должно ничего загружать и исполнять.
fn safe_value(value: &str) -> bool {
    let low = value.to_ascii_lowercase();
    // Обратная косая черта прячет слова в CSS (`u\72l(`).
    if ["://", "data:", "javascript:", "@import", "\\", "/*"]
        .iter()
        .any(|bad| low.contains(bad))
    {
        return false;
    }
    low.match_indices("url(").all(|(at, _)| {
        low[at + 4..]
            .trim_start_matches([' ', '"', '\''])
            .starts_with('#')
    })
}

/// Проверить SVG. Возвращает ширину и высоту холста.
///
/// # Errors
/// [`SvgError`]: слишком большой, сломанный, с запрещённым содержимым или пустой.
pub fn check_svg(src: &str) -> Result<(f32, f32), SvgError> {
    if src.len() > MAX_RICH_BYTES {
        return Err(SvgError::TooBig(MAX_RICH_BYTES));
    }
    let doc = roxmltree::Document::parse(src).map_err(|_| SvgError::Syntax("not valid XML"))?;
    if doc.descendants().any(|n| n.is_pi()) {
        return Err(SvgError::Unsupported("processing instructions"));
    }
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(SvgError::Syntax("no svg root"));
    }
    let size = canvas_size(root)?;

    let mut ids = HashMap::new();
    let mut uses = Vec::new();
    let (mut elements, mut clips, mut visible) = (0usize, 0usize, false);
    for node in doc.descendants().filter(roxmltree::Node::is_element) {
        elements += 1;
        if elements > MAX_ELEMENTS {
            return Err(SvgError::TooManyShapes);
        }
        if node.ancestors().count() > MAX_DEPTH {
            return Err(SvgError::Unsupported("nesting too deep"));
        }
        let tag = node.tag_name();
        let name = tag.name();
        if !matches!(tag.namespace(), None | Some(SVG_NS)) || !ELEMENTS.contains(&name) {
            return Err(SvgError::Unsupported(
                "element: no script, style, image, filter, mask, pattern, foreignObject or animation",
            ));
        }
        visible |= matches!(
            name,
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text"
        );
        for a in node.attributes() {
            if !matches!(a.namespace(), None | Some(XLINK_NS | XML_NS)) {
                return Err(SvgError::Unsupported("foreign attribute namespace"));
            }
            let key = a.name().to_ascii_lowercase();
            if key.starts_with("on") {
                return Err(SvgError::Unsupported("event handler attribute"));
            }
            if key == "href" && !a.value().trim_start().starts_with('#') {
                return Err(SvgError::Unsupported("external reference"));
            }
            if key == "base" || !safe_value(a.value()) {
                return Err(SvgError::Unsupported("external reference"));
            }
            if key == "clip-path" || (key == "style" && a.value().contains("clip-path")) {
                clips += 1;
            }
        }
        if let Some(id) = node.attribute("id") {
            ids.insert(id, node);
        }
        if name == "use" {
            uses.push(node);
        }
    }
    if clips > MAX_CLIPS || uses.len() > MAX_USES {
        return Err(SvgError::Unsupported("too many clip-path or use"));
    }
    // `use` не должен вести к поддереву с другим `use`: иначе объём растёт по степени.
    let mut expanded = 0usize;
    for node in uses {
        let target = node
            .attributes()
            .find(|a| a.name() == "href")
            .and_then(|a| ids.get(a.value().trim().trim_start_matches('#')));
        let Some(target) = target else { continue };
        for inner in target.descendants().filter(roxmltree::Node::is_element) {
            if inner.tag_name().name() == "use" {
                return Err(SvgError::Unsupported("use inside a used element"));
            }
            expanded += 1;
        }
        if expanded > 4 * MAX_ELEMENTS {
            return Err(SvgError::TooManyShapes);
        }
    }
    if !visible {
        return Err(SvgError::Empty);
    }
    Ok(size)
}

fn canvas_size(root: roxmltree::Node<'_, '_>) -> Result<(f32, f32), SvgError> {
    let num = |v: &str| v.trim().trim_end_matches("px").parse::<f32>().ok();
    let from_box = root.attribute("viewBox").and_then(|v| {
        let mut it = v
            .split([' ', ','])
            .filter(|s| !s.is_empty())
            .map(num)
            .skip(2);
        Some((it.next()??, it.next()??))
    });
    let (w, h) = from_box
        .or_else(|| {
            Some((
                num(root.attribute("width")?)?,
                num(root.attribute("height")?)?,
            ))
        })
        .ok_or(SvgError::Syntax("svg needs a viewBox"))?;
    let ok = |v: f32| v.is_finite() && (1.0..=20_000.0).contains(&v);
    if !ok(w) || !ok(h) || w / h > MAX_ASPECT || h / w > MAX_ASPECT {
        return Err(SvgError::Syntax("canvas size"));
    }
    Ok((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(body: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 100">{body}</svg>"#
        )
    }

    #[test]
    fn accepts_rich_svg_and_rejects_anything_that_loads_or_runs() {
        let good = doc(
            r##"<defs><linearGradient id="g"><stop offset="0" stop-color="#fff"/></linearGradient>
            <circle id="c" r="3"/></defs><rect width="9" height="9" fill="url(#g)"/>
            <use xlink:href="#c"/><text x="1" y="9" style="font-size:4px">Сон www</text>"##,
        );
        assert_eq!(check_svg(&good), Ok((100.0, 100.0)));
        for bad in [
            "<script>alert(1)</script><rect width='1' height='1'/>",
            "<foreignObject/><rect width='1' height='1'/>",
            "<image href='file:///c:/secret.png'/>",
            "<style>@import url(x)</style><rect width='1' height='1'/>",
            "<rect width='1' height='1' onload='x()'/>",
            "<rect width='1' height='1' fill='url(http://e.example/a)'/>",
            "<rect width='1' height='1' style='fill:u\\72l(x)'/>",
            "<use href='other.svg#a'/><rect width='1' height='1'/>",
            "<g id='a'><use href='#b'/></g><g id='b'><rect width='1' height='1'/></g><use href='#a'/>",
        ] {
            assert!(check_svg(&doc(bad)).is_err(), "{bad}");
        }
        let entity = r#"<!DOCTYPE svg [<!ENTITY a "x">]><svg viewBox="0 0 9 9"><rect/></svg>"#;
        assert!(check_svg(entity).is_err());
        let big = doc(&" ".repeat(MAX_RICH_BYTES));
        assert_eq!(check_svg(&big), Err(SvgError::TooBig(MAX_RICH_BYTES)));
    }
}
