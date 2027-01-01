//! Снимок с номерами для замера `tools/eye-bench/numbers.py`: мест от программы нет, все найдены по
//! картинке. `marks вход.ppm выход.ppm` пишет картинку и печатает номер и место построчно.

use std::error::Error;

use alfred_desktop::{UiRect, WindowFrame};

#[allow(clippy::print_stdout)] // Инструмент замера: печатать это его дело.
fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        return Err("marks вход.ppm выход.ppm".into());
    };
    let frame = read(&std::fs::read(input)?).ok_or("не PPM P6 на 255 цветов")?;
    let tags: Vec<(u16, UiRect)> = (1..)
        .zip(alfred_sight::spots(&frame, &[], usize::MAX))
        .collect();
    for (n, p) in &tags {
        println!("{n} {} {} {} {}", p.left, p.top, p.right, p.bottom);
    }
    let (mut picture, width, height) = alfred_sight::numbered(&frame, &tags);
    for p in picture.as_chunks_mut::<3>().0 {
        p.swap(0, 2);
    }
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    out.append(&mut picture);
    std::fs::write(output, out)?;
    Ok(())
}

fn read(data: &[u8]) -> Option<WindowFrame> {
    let mut at = 0;
    let mut word = || {
        let from = at + data[at..].iter().position(|b| !b.is_ascii_whitespace())?;
        let to = from + data[from..].iter().position(u8::is_ascii_whitespace)?;
        at = to;
        std::str::from_utf8(&data[from..to]).ok()
    };
    let (kind, width, height, top) = (word()?, word()?, word()?, word()?);
    if (kind, top) != ("P6", "255") {
        return None;
    }
    let (right, bottom) = (width.parse().ok()?, height.parse().ok()?);
    let width = usize::try_from(right).ok()?;
    let rgb = data
        .get(at + 1..)?
        .get(..width * usize::try_from(bottom).ok()? * 3)?;
    Some(WindowFrame {
        rect: UiRect {
            left: 0,
            top: 0,
            right,
            bottom,
        },
        width,
        bgrx: rgb
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], 0])
            .collect(),
    })
}
