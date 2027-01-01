//! Буквы. Шрифт едет вместе с программой: окно выглядит одинаково на любой Windows. Чего в нём нет
//! (арабские названия), дописывает сама система.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_CLUSTER_METRICS, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_HIT_TEST_METRICS, DWRITE_LINE_METRICS, DWRITE_LINE_SPACING_METHOD_UNIFORM,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory5, IDWriteFontCollection,
    IDWriteFontSetBuilder1, IDWriteTextLayout,
};
use windows::core::{HSTRING, Interface, w};

use super::{Result, What};
use crate::kit::{Letter, Letters, Side, Style};

const PLAIN: &[u8] = include_bytes!("../../assets/golos-400.ttf");
const STRONG: &[u8] = include_bytes!("../../assets/golos-500.ttf");
/// Столько разложенных надписей помнится; больше на экране не бывает.
const KEPT: usize = 600;

/// Писарь: шрифт и разложенные надписи.
pub(crate) struct Scribe {
    factory: IDWriteFactory5,
    family: HSTRING,
    fonts: Option<IDWriteFontCollection>,
    laid: HashMap<u64, Laid>,
}

/// Разложенная надпись.
struct Laid {
    text: Box<str>,
    layout: IDWriteTextLayout,
    size: [f32; 2],
    /// Место каждого знака: нужно только полю, в котором пишут.
    letters: OnceCell<Rc<[Letter]>>,
}

impl Scribe {
    /// Поднять шрифт. Не вышло: пишем системным, окно от этого не перестаёт работать.
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: запрошен интерфейс того же объекта.
        let factory: IDWriteFactory5 =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.what("буквы")?;
        let own = own_fonts(&factory).ok();
        Ok(Self {
            family: if own.is_some() {
                HSTRING::from("Golos Text")
            } else {
                HSTRING::from("Segoe UI Variable Text")
            },
            fonts: own,
            factory,
            laid: HashMap::new(),
        })
    }

    /// Разложить надпись или найти уже разложенную.
    pub(super) fn lay(
        &mut self,
        text: &str,
        style: &Style,
        wide: f32,
    ) -> Result<&IDWriteTextLayout> {
        self.entry(text, style, wide).map(|laid| &laid.layout)
    }

    fn entry(&mut self, text: &str, style: &Style, wide: f32) -> Result<&Laid> {
        let key = {
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            (style.size.to_bits(), style.strong, style.lines).hash(&mut hasher);
            (style.side, style.lead.to_bits(), wide.to_bits()).hash(&mut hasher);
            hasher.finish()
        };
        let known = self.laid.get(&key).is_some_and(|laid| *laid.text == *text);
        if !known {
            if self.laid.len() >= KEPT {
                self.laid.clear();
            }
            let made = self.make(text, style, wide)?;
            self.laid.insert(key, made);
        }
        self.laid.get(&key).what("буквы")
    }

    fn make(&self, text: &str, style: &Style, wide: f32) -> Result<Laid> {
        const TALL: f32 = 100_000.0;
        let weight = if style.strong {
            DWRITE_FONT_WEIGHT_MEDIUM
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let row = style.size * style.lead;
        let high = match style.lines {
            0 => TALL,
            lines => row * f32::from(lines) + 0.5,
        };
        let wide16: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: строки и описания живы до конца вызовов, все объекты созданы одной фабрикой.
        unsafe {
            let format = self
                .factory
                .CreateTextFormat(
                    &self.family,
                    self.fonts.as_ref(),
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    style.size,
                    w!("ru"),
                )
                .what("буквы")?;
            format
                .SetTextAlignment(match style.side {
                    Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Side::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                })
                .what("буквы")?;
            format
                .SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_UNIFORM,
                    row,
                    style.size * (style.lead / 2.0 + 0.35),
                )
                .what("буквы")?;
            if style.lines == 1 {
                format
                    .SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)
                    .what("буквы")?;
            }
            if style.lines > 0 {
                let sign = self.factory.CreateEllipsisTrimmingSign(&format).ok();
                let cut = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..DWRITE_TRIMMING::default()
                };
                format
                    .SetTrimming(&raw const cut, sign.as_ref())
                    .what("буквы")?;
            }
            let layout = self
                .factory
                .CreateTextLayout(&wide16, &format, wide.max(1.0), high)
                .what("буквы")?;
            let mut seen = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut seen).what("буквы")?;
            let rows = match style.lines {
                0 => seen.lineCount,
                most => seen.lineCount.min(u32::from(most)),
            };
            Ok(Laid {
                text: text.into(),
                layout,
                size: [
                    seen.widthIncludingTrailingWhitespace.ceil(),
                    rows as f32 * row,
                ],
                letters: OnceCell::new(),
            })
        }
    }
}

impl Letters for Scribe {
    fn measure(&mut self, text: &str, style: &Style, wide: f32) -> [f32; 2] {
        self.entry(text, style, wide)
            .map_or([0.0, style.size * style.lead], |laid| laid.size)
    }

    fn spell(&mut self, text: &str, style: &Style, wide: f32) -> Rc<[Letter]> {
        self.entry(text, style, wide).map_or_else(
            |_| Rc::default(),
            |laid| {
                let letters = laid.letters.get_or_init(|| {
                    let made = spelled(&laid.text, &laid.layout);
                    made.unwrap_or_default().into()
                });
                Rc::clone(letters)
            },
        )
    }

    fn grains(&mut self, text: &str, style: &Style, step: f32) -> Vec<[f32; 2]> {
        let letters = self.spell(text, style, f32::MAX);
        let made = self
            .fonts
            .as_ref()
            .map(|fonts| super::grains::grains(fonts, &self.family, text, &letters, style, step));
        // Не вышло раскрошить: слово просто исчезнет.
        made.and_then(Result::ok).unwrap_or_default()
    }
}

/// Место каждого знака по порядку текста.
fn spelled(text: &str, layout: &IDWriteTextLayout) -> Result<Vec<Letter>> {
    // SAFETY: разложенная надпись жива, места дано столько, сколько она просила.
    let signs: Vec<DWRITE_CLUSTER_METRICS> =
        all(|room, count| unsafe { layout.GetClusterMetrics(room, count) })?;
    // SAFETY: то же самое.
    let lines: Vec<DWRITE_LINE_METRICS> =
        all(|room, count| unsafe { layout.GetLineMetrics(room, count) })?;
    let mut signs = signs.into_iter();
    let mut made = Vec::with_capacity(signs.len());
    // Windows считает половинами знаков, а курсор ходит по байтам.
    let (mut from, mut unit) = (0, 0_u32);
    for (row, line) in lines.iter().enumerate() {
        let (first, start) = (made.len(), unit);
        let mut x = 0.0;
        while unit < start + line.length {
            let Some(sign) = signs.next() else { break };
            made.push(Letter {
                from,
                x,
                wide: sign.width,
                row,
                back: sign._bitfield & 0x10 != 0,
            });
            x += sign.width;
            unit += u32::from(sign.length);
            from += bytes_of(text.get(from..).unwrap_or_default(), sign.length);
        }
        let line = made.get_mut(first..).unwrap_or_default();
        if line.iter().any(|letter| letter.back) && !ask_places(text, start, layout, line) {
            turn_runs(line);
        }
    }
    Ok(made)
}

/// Спросить, сколько их всего, и забрать все.
fn all<T: Clone + Default>(
    ask: impl Fn(Option<&mut [T]>, *mut u32) -> windows::core::Result<()>,
) -> Result<Vec<T>> {
    let mut count = 0;
    // На первый вопрос Windows отвечает «мало места», но число уже назвала.
    let _ = ask(None, &raw mut count);
    let mut made = vec![T::default(); count as usize];
    if count > 0 {
        ask(Some(&mut made), &raw mut count).what("буквы")?;
    }
    Ok(made)
}

/// Сколько байт занимают первые `units` половин знаков.
fn bytes_of(text: &str, units: u16) -> usize {
    let mut left = usize::from(units);
    let taken = text.chars().take_while(|letter| {
        let takes = left > 0;
        left = left.saturating_sub(letter.len_utf16());
        takes
    });
    taken.map(char::len_utf8).sum()
}

/// В строке, где есть письмо справа налево, места знаков знает только сама Windows: спросить про
/// каждый. `false`: она не ответила.
fn ask_places(text: &str, start: u32, layout: &IDWriteTextLayout, line: &mut [Letter]) -> bool {
    let Some(first) = line.first().map(|letter| letter.from) else {
        return true;
    };
    for letter in line {
        let before = text.get(first..letter.from).unwrap_or_default();
        let unit = start + before.encode_utf16().count() as u32;
        let (mut x, mut y) = (0.0, 0.0);
        let mut seen = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: надпись жива, все ответы живут до конца вызова.
        let asked = unsafe {
            layout.HitTestTextPosition(unit, false, &raw mut x, &raw mut y, &raw mut seen)
        };
        if asked.is_err() {
            return false;
        }
        letter.x = seen.left;
        letter.wide = seen.width;
        letter.back = seen.bidiLevel % 2 == 1;
    }
    true
}

/// То же своим счётом: каждый кусок справа налево переворачивается на своём месте.
fn turn_runs(line: &mut [Letter]) {
    for run in line.chunk_by_mut(|a, b| a.back == b.back) {
        let edges = run.first().zip(run.last());
        let Some((left, right)) = edges.map(|(a, b)| (a.x, b.x + b.wide)) else {
            continue;
        };
        for letter in run.iter_mut().filter(|letter| letter.back) {
            letter.x = left + right - letter.x - letter.wide;
        }
    }
}

/// Шрифт из самой программы.
fn own_fonts(factory: &IDWriteFactory5) -> Result<IDWriteFontCollection> {
    // SAFETY: байты шрифта статические; без владельца загрузчик делает себе копию.
    unsafe {
        let loader = factory.CreateInMemoryFontFileLoader().what("шрифт")?;
        factory.RegisterFontFileLoader(&loader).what("шрифт")?;
        let builder: IDWriteFontSetBuilder1 = factory
            .CreateFontSetBuilder()
            .and_then(|builder| builder.cast())
            .what("шрифт")?;
        for bytes in [PLAIN, STRONG] {
            let file = loader
                .CreateInMemoryFontFileReference(
                    factory,
                    bytes.as_ptr().cast(),
                    bytes.len() as u32,
                    None,
                )
                .what("шрифт")?;
            builder.AddFontFile(&file).what("шрифт")?;
        }
        let set = builder.CreateFontSet().what("шрифт")?;
        factory
            .CreateFontCollectionFromFontSet(&set)
            .and_then(|made| made.cast())
            .what("шрифт")
    }
}
