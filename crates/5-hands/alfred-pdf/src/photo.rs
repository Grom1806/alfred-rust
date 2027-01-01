//! Фотография отдельной страницей: лист A4 вдоль или поперёк, картинка целиком по его размеру.

use lopdf::{Document, Object, ObjectId, Stream, dictionary};

use crate::PdfError;

/// Лист A4 в точках PDF.
const SHEET: (f32, f32) = (595.0, 842.0);
/// Больше точек картинка не раскрывается: четыреста мегабайт памяти.
const MAX_PIXELS: u64 = 100_000_000;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = &[0xff, 0xd8, 0xff];

/// Картинка, которую мы умеем.
pub(crate) fn known(bytes: &[u8]) -> bool {
    bytes.starts_with(PNG) || bytes.starts_with(JPEG)
}

/// Картинка, готовая лечь в PDF.
struct Picture {
    stream: Stream,
    width: u32,
    height: u32,
    /// Как повернуть, чтобы было не на боку: 1..=8, как в EXIF.
    turn: u8,
}

/// Положить картинку на новую страницу.
pub(crate) fn page(
    doc: &mut Document,
    bytes: Vec<u8>,
    parent: ObjectId,
) -> Result<ObjectId, PdfError> {
    let picture = if bytes.starts_with(PNG) {
        png(&bytes)?
    } else {
        jpeg(bytes)?
    };
    let aside = picture.turn >= 5;
    let side = |n: u32| f32::from(u16::try_from(n).unwrap_or(u16::MAX));
    let (w, h) = (side(picture.width), side(picture.height));
    let (w, h) = if aside { (h, w) } else { (w, h) };
    let sheet = if w > h { (SHEET.1, SHEET.0) } else { SHEET };
    let scale = (sheet.0 / w).min(sheet.1 / h);
    let (w, h) = (w * scale, h * scale);
    let (x, y) = ((sheet.0 - w) / 2.0, (sheet.1 - h) / 2.0);
    // Где на листе окажется единичный квадрат картинки: её низ слева это (0, 0).
    let place = match picture.turn {
        2 => [-w, 0.0, 0.0, h, w, 0.0],
        3 => [-w, 0.0, 0.0, -h, w, h],
        4 => [w, 0.0, 0.0, -h, 0.0, h],
        5 => [0.0, -h, -w, 0.0, w, h],
        6 => [0.0, -h, w, 0.0, 0.0, h],
        7 => [0.0, h, w, 0.0, 0.0, 0.0],
        8 => [0.0, h, -w, 0.0, w, 0.0],
        _ => [w, 0.0, 0.0, h, 0.0, 0.0],
    };
    let draw = format!(
        "q 1 0 0 1 {x:.3} {y:.3} cm {} cm /P Do Q",
        place.map(|n| format!("{n:.3}")).join(" ")
    );
    let image = doc.add_object(picture.stream);
    let content = doc.add_object(Stream::new(dictionary! {}, draw.into_bytes()));
    Ok(doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => parent,
        "MediaBox" => vec![0.into(), 0.into(), sheet.0.into(), sheet.1.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "P" => image } },
        "Contents" => content,
    }))
}

fn image(width: u32, height: u32, colors: &str, filter: &str, data: Vec<u8>) -> Stream {
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(width),
        "Height" => i64::from(height),
        "ColorSpace" => colors,
        "BitsPerComponent" => 8,
        "Filter" => filter,
    };
    Stream::new(dict, data)
}

/// JPEG ложится как есть, без потери качества.
fn jpeg(bytes: Vec<u8>) -> Result<Picture, PdfError> {
    let be = |at: usize| {
        let pair = bytes.get(at..at + 2)?;
        Some(u16::from_be_bytes([pair[0], pair[1]]))
    };
    let mut at = 2;
    let mut turn = 1;
    let mut adobe = false;
    let (width, height, parts) = loop {
        if *bytes.get(at).ok_or(PdfError::Broken)? != 0xff {
            return Err(PdfError::Broken);
        }
        let mark = *bytes.get(at + 1).ok_or(PdfError::Broken)?;
        if mark == 0xff {
            at += 1;
            continue;
        }
        let len = usize::from(be(at + 2).ok_or(PdfError::Broken)?);
        let body = bytes
            .get(at + 4..at + 2 + len.max(2))
            .ok_or(PdfError::Broken)?;
        match mark {
            // Начало кадра, кроме таблиц Хаффмана (C4), запасного (C8) и арифметики (CC).
            0xc0..=0xcf if !matches!(mark, 0xc4 | 0xc8 | 0xcc) => {
                let (Some(h), Some(w), Some(parts)) = (be(at + 5), be(at + 7), body.get(5)) else {
                    return Err(PdfError::Broken);
                };
                // 12 бит на цвет и сжатие без потерь PDF не показывает.
                if body[0] != 8 || !matches!(mark, 0xc0..=0xc2) {
                    return Err(PdfError::Unknown);
                }
                break (u32::from(w), u32::from(h), *parts);
            }
            0xe1 => turn = exif_turn(body).unwrap_or(turn),
            0xee => adobe = body.starts_with(b"Adobe"),
            0xd9 | 0xda => return Err(PdfError::Broken),
            _ => {}
        }
        at += 2 + len;
    };
    if width == 0 || height == 0 {
        return Err(PdfError::Broken);
    }
    let colors = match parts {
        1 => "DeviceGray",
        3 => "DeviceRGB",
        4 => "DeviceCMYK",
        _ => return Err(PdfError::Unknown),
    };
    let mut stream = image(width, height, colors, "DCTDecode", bytes);
    if parts == 4 && adobe {
        // Adobe пишет краски наоборот.
        let flip = [1, 0].repeat(4).into_iter().map(Object::from);
        stream.dict.set("Decode", flip.collect::<Vec<_>>());
    }
    Ok(Picture {
        stream,
        width,
        height,
        turn,
    })
}

/// Как держали телефон: запись 0x0112 в EXIF.
fn exif_turn(body: &[u8]) -> Option<u8> {
    let tiff = body.strip_prefix(b"Exif\0\0")?;
    let little = tiff.starts_with(b"II");
    let two = |at: usize| {
        let pair = tiff.get(at..at.checked_add(2)?)?;
        let pair = [pair[0], pair[1]];
        Some(if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let (a, b) = (usize::from(two(4)?), usize::from(two(6)?));
    let start = if little { b << 16 | a } else { a << 16 | b };
    let count = usize::from(two(start)?);
    let entry = (0..count)
        .map(|n| start + 2 + n * 12)
        .find(|at| two(*at) == Some(0x0112))?;
    let turn = u8::try_from(two(entry + 8)?).ok()?;
    (1..=8).contains(&turn).then_some(turn)
}

/// PNG раскрывается, прозрачное становится белым, и сжимается обратно без потерь.
fn png(bytes: &[u8]) -> Result<Picture, PdfError> {
    let broken = |_| PdfError::Broken;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let (width, height) = (reader.info().width, reader.info().height);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(PdfError::TooBig);
    }
    let mut data = vec![0; reader.output_buffer_size().ok_or(PdfError::TooBig)?];
    let frame = reader.next_frame(&mut data).map_err(broken)?;
    data.truncate(frame.buffer_size());
    let on_white = |c: u8, a: u8| {
        let mixed = (u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a))) / 255;
        u8::try_from(mixed).unwrap_or(255)
    };
    let (gray, data) = match frame.color_type {
        png::ColorType::Grayscale => (true, data),
        png::ColorType::Rgb => (false, data),
        png::ColorType::GrayscaleAlpha => (
            true,
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|p| on_white(p[0], p[1]))
                .collect(),
        ),
        png::ColorType::Rgba => (
            false,
            data.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [0, 1, 2].map(|c| on_white(p[c], p[3])))
                .collect(),
        ),
        png::ColorType::Indexed => return Err(PdfError::Broken),
    };
    let mut packed = Vec::new();
    let mut encoder = png::Encoder::new(&mut packed, width, height);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_color(if gray {
        png::ColorType::Grayscale
    } else {
        png::ColorType::Rgb
    });
    let write = |e: png::Encoder<'_, &mut Vec<u8>>| {
        let mut writer = e.write_header()?;
        writer.write_image_data(&data)?;
        writer.finish()
    };
    write(encoder).map_err(|_| PdfError::Broken)?;
    let colors = if gray { "DeviceGray" } else { "DeviceRGB" };
    let mut stream = image(width, height, colors, "FlateDecode", image_data(&packed));
    stream.dict.set(
        "DecodeParms",
        dictionary! {
            "Predictor" => 15,
            "Colors" => if gray { 1 } else { 3 },
            "BitsPerComponent" => 8,
            "Columns" => i64::from(width),
        },
    );
    Ok(Picture {
        stream,
        width,
        height,
        turn: 1,
    })
}

/// Сжатые точки из PNG: внутри PDF они лежат в том же виде.
fn image_data(packed: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = packed.get(PNG.len()..).unwrap_or_default();
    while let [a, b, c, d, tail @ ..] = rest {
        let len = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
        let Some(body) = tail.get(..4 + len) else {
            break;
        };
        if let Some(data) = body.strip_prefix(b"IDAT") {
            out.extend_from_slice(data);
        }
        rest = tail.get(8 + len..).unwrap_or_default();
    }
    out
}
