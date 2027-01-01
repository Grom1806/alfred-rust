//! Буквы. Их рисует сама Windows, один раз и точка в точку; дальше это просто картинка, а точки
//! материи берут из неё свои места и цвета.

use std::cell::OnceCell;

use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{BOOL, HSTRING, w};

use super::gpu::{Gpu, Picture};
use super::pen::{draw, mask_of, new_pen};
use super::rows::{lay_pairs, lay_rows};
use super::{Result, What};
use crate::cloud::Mask;
use crate::form::Rect;
use crate::live::Look;
use crate::scene::{Page, Tone, marked};

const PAD: f32 = 28.0;
const BUTTON: f32 = 44.0;

/// Нарисованный лист или надпись: картинка букв и кнопок без фона.
pub(crate) struct Letters {
    picture: Picture,
    /// Размер в единицах Windows; в точках экрана он всегда целый.
    size: [f32; 2],
    /// Кнопки слева направо, относительно листа.
    buttons: Vec<Rect>,
    /// Каких красок лист.
    pub(crate) tone: Tone,
    /// Насколько открыта первая кнопка красного окна, от 0 до 1.
    pub(crate) opened: f32,
}

impl Letters {
    /// Размер листа.
    pub(crate) fn size(&self) -> [f32; 2] {
        self.size
    }

    /// Какая кнопка под этой точкой листа.
    pub(crate) fn button_at(&self, [x, y]: [f32; 2]) -> Option<usize> {
        self.buttons
            .iter()
            .position(|b| (b.x..b.x + b.w).contains(&x) && (b.y..b.y + b.h).contains(&y))
    }

    pub(super) fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Две кнопки красного окна; у остальных листов нажимать нечего.
    pub(super) fn keys(&self) -> [[f32; 4]; 2] {
        let keys = self.buttons.iter().filter(|_| self.tone == Tone::Red);
        let mut keys = keys.map(|key| [key.x, key.y, key.w, key.h]);
        [(); 2].map(|()| keys.next().unwrap_or_default())
    }
}

/// На чём писать.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paper {
    /// Сколько точек экрана в единице Windows.
    pub(crate) scale: f32,
    /// Во сколько раз буквы крупнее обычных: на большом экране показ смотрят издалека.
    pub(crate) zoom: f32,
}

impl Paper {
    /// Размер рисунка `size` в точках экрана. Больше видеокарта не берёт: лишнее останется за краем,
    /// но показ продолжится.
    fn pixels(self, size: [f32; 2]) -> [u32; 2] {
        let most = D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION as f32;
        size.map(|side| (side * self.scale * self.zoom).ceil().clamp(1.0, most) as u32)
    }

    /// Он же в единицах Windows, но на целых точках экрана.
    fn units(self, size: [f32; 2]) -> [f32; 2] {
        self.pixels(size).map(|side| side as f32 / self.scale)
    }
}

/// Писарь: знает шрифты и раскладку листа.
pub(crate) struct Scribe {
    fonts: IDWriteFactory,
    family: HSTRING,
    /// Шрифт формул, как в учебнике.
    math: HSTRING,
    /// Перо Windows. Живёт, пока на экране что-то есть: заводить его на каждую подпись долго.
    pen: OnceCell<ID2D1DeviceContext>,
}

/// Каким почерком писать.
#[derive(Clone, Copy)]
pub(super) struct Style {
    pub(super) size: f32,
    pub(super) strong: bool,
    pub(super) face: Face,
    pub(super) ink: u32,
}

/// Начертание букв.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Face {
    /// Обычный текст.
    Text,
    /// Числа и названия функций в формуле.
    Math,
    /// Переменные в формуле.
    Slanted,
}

/// Разложенный текст.
pub(super) struct Words {
    layout: IDWriteTextLayout,
    pub(super) size: [f32; 2],
    ink: u32,
}

impl Words {
    /// Положить его левым верхним углом сюда.
    pub(super) fn at(self, at: [f32; 2]) -> Trace {
        let Self { layout, ink, .. } = self;
        Trace::Words { layout, at, ink }
    }
}

/// След пера на листе.
pub(super) enum Trace {
    Words {
        layout: IDWriteTextLayout,
        at: [f32; 2],
        ink: u32,
    },
    /// Кнопка, точка списка, черта.
    Block { place: Rect, round: f32, ink: u32 },
    /// Штрих знака корня.
    Stroke {
        ends: [[f32; 2]; 2],
        thick: f32,
        ink: u32,
    },
}

impl Trace {
    pub(super) fn moved(mut self, [right, down]: [f32; 2]) -> Self {
        let shift = |at: &mut [f32; 2]| *at = [at[0] + right, at[1] + down];
        match &mut self {
            Self::Words { at, .. } => shift(at),
            Self::Block { place, .. } => {
                place.x += right;
                place.y += down;
            }
            Self::Stroke { ends, .. } => ends.iter_mut().for_each(shift),
        }
        self
    }
}

pub(super) const DEEP: u32 = 0x0010_312A;
const SOFT: u32 = 0x0035_564D;
const PALE: u32 = 0x00DB_EBE3;
const LIGHT: u32 = 0x00F3_FAF6;
/// На красном.
const WHITE: u32 = 0x00FF_FFFF;
const ROSE: u32 = 0x00FF_EAE2;
const WINE: u32 = 0x0078_1B07;

/// Под красной строкой всегда одно и то же: чем её отменить.
const STOP: &str = "Скажите «стоп», чтобы отменить";

/// Краски одного листа: заголовок, текст, кнопки с буквами на них.
struct Inks {
    title: Style,
    text: Style,
    first: (u32, u32),
    rest: (u32, u32),
}

impl Inks {
    fn of(tone: Tone) -> Self {
        let paint = |title: (f32, u32), text: (f32, u32), first, rest| Self {
            title: Style::text(title.0, true, title.1),
            text: Style::text(text.0, false, text.1),
            first,
            rest,
        };
        match tone {
            Tone::Paper => paint((21.0, DEEP), (15.0, SOFT), (DEEP, LIGHT), (PALE, DEEP)),
            Tone::Spoken => paint((19.0, DEEP), (19.0, DEEP), (DEEP, LIGHT), (PALE, DEEP)),
            // Заметнее та кнопка, которая ничего не меняет.
            Tone::Red => paint((24.0, WHITE), (16.0, ROSE), (WINE, WHITE), (WHITE, WINE)),
        }
    }
}

/// Шаг строк в долях размера букв и где на нём лежит строка.
const STEP: f32 = 1.42;
const SITS: f32 = 0.77;

impl Style {
    pub(super) fn text(size: f32, strong: bool, ink: u32) -> Self {
        Self {
            size,
            strong,
            face: Face::Text,
            ink,
        }
    }

    /// Насколько линия, на которой лежат буквы, ниже верха первой строки.
    pub(super) fn base(self) -> f32 {
        self.size * STEP * SITS
    }
}

impl Look {
    /// Почерк и поля надписи: слева и справа, сверху, снизу.
    fn style(self) -> (Style, [f32; 3]) {
        match self {
            Self::Label => (Style::text(15.0, true, DEEP), [11.0, 3.0, 4.0]),
            Self::Mark => (Style::text(14.0, true, DEEP), [7.0, 1.0, 2.0]),
            Self::Title => (Style::text(17.0, true, DEEP), [15.0, 5.0, 7.0]),
            Self::Speech => (Style::text(18.0, false, LIGHT), [20.0, 9.0, 10.0]),
            Self::Alarm => (Style::text(22.0, true, WHITE), [28.0, 15.0, 29.0]),
            Self::Spark => (Style::text(1.0, false, WHITE), [0.0, 0.0, 0.0]),
            // Букв у точки нет, картинка пустая.
            Self::Bead | Self::Rim => (Style::text(1.0, false, LIGHT), [0.0; 3]),
        }
    }
}

impl Scribe {
    /// Взять системный шрифт: в новой Windows он точнее держит мелкий текст.
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: общая фабрика Windows, условий нет.
        let fonts: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.what("шрифты")?;
        let first = |names: &[&str]| {
            let mut names = names.iter().map(|name| HSTRING::from(*name));
            names.find(|name| has_font(&fonts, name))
        };
        let family = first(&["Segoe UI Variable Text"]).unwrap_or_else(|| "Segoe UI".into());
        Ok(Self {
            math: first(&["Cambria"]).unwrap_or_else(|| family.clone()),
            family,
            fonts,
            pen: OnceCell::new(),
        })
    }

    /// Экран опустел: перо и его память пока не нужны.
    pub(crate) fn relax(&mut self) {
        self.pen.take();
    }

    /// Разложить и нарисовать лист не больше `most`. Если строкам на нём тесно, старые уходят.
    /// Вместе с картинкой отдаёт места букв.
    pub(crate) fn page(
        &self,
        gpu: &Gpu,
        page: &Page,
        most: [f32; 2],
        paper: Paper,
    ) -> Result<(Letters, Mask)> {
        let [width, highest] = most.map(|side| side / paper.zoom);
        let (traces, buttons, height) = self.lay_out(page, width, highest)?;
        let mut letters = self.paint(gpu, &traces, buttons, [width, height], paper)?;
        letters.tone = page.tone;
        let mask = mask_of(gpu, &letters.picture.texture, paper.scale)?;
        Ok((letters, mask))
    }

    /// Размер надписи вместе с полями.
    pub(crate) fn note_size(&self, text: &str, look: Look, paper: Paper) -> Result<[f32; 2]> {
        Ok(paper.units(self.lay_note(text, look)?.1))
    }

    /// Нарисовать надпись.
    pub(crate) fn note(&self, gpu: &Gpu, text: &str, look: Look, paper: Paper) -> Result<Letters> {
        let (traces, size) = self.lay_note(text, look)?;
        self.paint(gpu, &traces, Vec::new(), size, paper)
    }

    fn lay_note(&self, text: &str, look: Look) -> Result<(Vec<Trace>, [f32; 2])> {
        const ONE_LINE: f32 = 4000.0;
        /// Строка красной тревоги длиннее не бывает, дальше слова идут на следующую.
        const ALARM: f32 = 720.0;
        let (style, [edge, over, under]) = look.style();
        let is_alarm = look == Look::Alarm;
        let words = self.words(text, style, if is_alarm { ALARM } else { ONE_LINE })?;
        let [mut wide, mut high] = words.size;
        let mut traces = vec![words.at([edge, over])];
        if is_alarm {
            let stop = self.words(STOP, Style::text(15.0, false, ROSE), ALARM)?;
            wide = wide.max(stop.size[0]);
            high += stop.size[1];
            let below = over + high - stop.size[1] + 2.0;
            traces.push(stop.at([edge, below]));
        }
        let size = [wide.ceil() + 2.0 * edge, high.ceil() + over + under];
        Ok((traces, size))
    }

    /// Места букв крупной надписи не больше `most`: саму картинку заменят точки.
    pub(crate) fn big(&self, gpu: &Gpu, text: &str, most: [f32; 2], scale: f32) -> Result<Mask> {
        /// Высота надписи и место линии строки в долях размера букв: без пустоты сверху и снизу.
        const HIGH: f32 = 1.18;
        const LINE: f32 = 0.92;
        let style = |size: f32| Style::text(size, true, LIGHT);
        let mut words = self.words(text, style(most[1] / HIGH), f32::INFINITY)?;
        let mut size = most[1] / HIGH;
        if words.size[0] > most[0] {
            size *= most[0] / words.size[0];
            words = self.words(text, style(size), f32::INFINITY)?;
        }
        let up = size * LINE - style(size).base();
        let room = [words.size[0].ceil() + 2.0, size * HIGH];
        let paper = Paper { scale, zoom: 1.0 };
        let made = self.paint(gpu, &[words.at([1.0, up])], Vec::new(), room, paper)?;
        mask_of(gpu, &made.picture.texture, scale)
    }

    fn lay_out(
        &self,
        page: &Page,
        width: f32,
        highest: f32,
    ) -> Result<(Vec<Trace>, Vec<Rect>, f32)> {
        let room = width - 2.0 * PAD;
        let mut traces = Vec::new();
        let mut y = PAD - 4.0;
        let inks = Inks::of(page.tone);
        let body = [
            (&page.title, inks.title, 10.0),
            (&page.text, inks.text, 24.0),
        ];
        for (text, style, gap) in body {
            if text.is_empty() {
                continue;
            }
            // В заголовке одна строка, рядам там взяться неоткуда.
            let (laid, high) = if page.grows {
                lay_pairs(self, text, style, room)?
            } else {
                let words = self.words(text, style, room)?;
                let high = words.size[1];
                (vec![words.at([0.0, 0.0])], high)
            };
            traces.extend(laid.into_iter().map(|trace| trace.moved([PAD, y])));
            y += high + gap;
        }
        if !page.rows.is_empty() {
            let left = highest - y - PAD;
            let is_first = traces.is_empty();
            let (rows, high) = lay_rows(self, &page.rows, room, left, is_first, page.grows)?;
            traces.extend(rows.into_iter().map(|trace| trace.moved([PAD, y])));
            y += high + PAD - 4.0;
        }
        let mut buttons: Vec<Rect> = Vec::new();
        let mut x = PAD;
        for (i, name) in page.buttons.iter().enumerate() {
            let (fill, ink) = if i == 0 { inks.first } else { inks.rest };
            let words = self.words(name, Style::text(15.0, true, ink), room - 40.0)?;
            let [wide, high] = words.size;
            let wide = wide.ceil() + 40.0;
            // Не поместилась в ряд: переходит на следующий.
            if x > PAD && x + wide > width - PAD {
                x = PAD;
                y += BUTTON + 10.0;
            }
            let place = Rect {
                x,
                y,
                w: wide,
                h: BUTTON,
            };
            buttons.push(place);
            traces.push(Trace::Block {
                place,
                round: 14.0,
                ink: fill,
            });
            traces.push(words.at([x + 20.0, y + (BUTTON - high) / 2.0 - 0.5]));
            x += wide + 10.0;
        }
        let end = if buttons.is_empty() {
            y
        } else {
            y + BUTTON + PAD
        };
        Ok((traces, buttons, end))
    }

    /// Разложить текст в колонку шириной `room`. Слова между двойными звёздочками жирные.
    pub(super) fn words(&self, text: &str, style: Style, room: f32) -> Result<Words> {
        const WIDEST: f32 = 16_000.0;
        let (text, strong) = marked(text);
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut seen = DWRITE_TEXT_METRICS::default();
        let family = match style.face {
            Face::Text => &self.family,
            Face::Math | Face::Slanted => &self.math,
        };
        // SAFETY: строки и размеры живы до конца вызовов, `seen` нужного размера; место жирных
        // слов вне текста Windows обрезает сама.
        let layout = unsafe {
            let format = self
                .fonts
                .CreateTextFormat(
                    family,
                    None,
                    if style.strong {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    if style.face == Face::Slanted {
                        DWRITE_FONT_STYLE_ITALIC
                    } else {
                        DWRITE_FONT_STYLE_NORMAL
                    },
                    DWRITE_FONT_STRETCH_NORMAL,
                    style.size,
                    w!("ru-ru"),
                )
                .what("шрифт")?;
            // Одинаковый шаг строк, даже если в строке оказался знак из другого шрифта.
            let step = style.size * STEP;
            format
                .SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, step, style.base())
                .what("шрифт")?;
            let layout = self
                .fonts
                .CreateTextLayout(&text, &format, room.clamp(1.0, WIDEST), WIDEST)
                .what("текст листа")?;
            for (from, long) in strong {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: from,
                    length: long,
                };
                layout
                    .SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)
                    .what("текст листа")?;
            }
            layout.GetMetrics(&raw mut seen).what("текст листа")?;
            layout
        };
        Ok(Words {
            layout,
            size: [seen.width, seen.height],
            ink: style.ink,
        })
    }

    /// Нарисовать всё разом на прозрачной картинке размером `size`.
    fn paint(
        &self,
        gpu: &Gpu,
        traces: &[Trace],
        buttons: Vec<Rect>,
        size: [f32; 2],
        paper: Paper,
    ) -> Result<Letters> {
        let pixels = paper.pixels(size);
        let picture = gpu.picture(pixels, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
        let pen = if let Some(pen) = self.pen.get() {
            pen
        } else {
            let pen = new_pen(gpu)?;
            self.pen.get_or_init(|| pen)
        };
        draw(pen, &picture.texture, paper.scale * paper.zoom, traces)?;
        let bigger = |place: Rect| Rect {
            x: place.x * paper.zoom,
            y: place.y * paper.zoom,
            w: place.w * paper.zoom,
            h: place.h * paper.zoom,
        };
        Ok(Letters {
            picture,
            size: paper.units(size),
            buttons: buttons.into_iter().map(bigger).collect(),
            tone: Tone::Paper,
            opened: 0.0,
        })
    }
}

fn has_font(fonts: &IDWriteFactory, name: &HSTRING) -> bool {
    let (mut all, mut index, mut found) = (None, 0, BOOL::default());
    // SAFETY: переменные живы до конца вызовов.
    unsafe {
        fonts.GetSystemFontCollection(&raw mut all, false).is_ok()
            && all.is_some_and(|all: IDWriteFontCollection| {
                all.FindFamilyName(name, &raw mut index, &raw mut found)
                    .is_ok()
            })
            && found.as_bool()
    }
}
