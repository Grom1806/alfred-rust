//! Открытый в окне текст через `TextPattern`: выделенный кусок, а без него весь документ.
//!
//! Только чтение: буфер обмена не трогается, окно не меняется. Поля паролей не читаются.
//! Личные окна отсеивает вызывающий: сюда приходят только по прямой просьбе хозяина.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use ::windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetUBound};
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationScrollItemPattern, IUIAutomationTextPattern,
    IUIAutomationTextRange, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Character, TreeScope_Subtree, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_IsTextPatternAvailablePropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_ScrollItemPatternId, UIA_TextPatternId,
};
use ::windows::core::BSTR;
use alfred_desktop::{OpenText, UiElement};

use super::{OwnedArray, Uia, UiaFail, element::runtime_id, fail, to_hwnd};

/// Образец текста элемента. `None`: его нет, это поле пароля или не удалось это проверить.
pub(super) fn pattern(el: &IUIAutomationElement) -> Option<IUIAutomationTextPattern> {
    // SAFETY: `el` — живой элемент; свойства только читаются.
    unsafe {
        if el
            .CurrentIsPassword()
            .map_or(true, ::windows::core::BOOL::as_bool)
        {
            return None;
        }
        el.GetCurrentPatternAs(UIA_TextPatternId).ok()
    }
}

/// Текст диапазона, не больше `max` знаков (один лишний говорит, что взято не всё).
fn read(range: &IUIAutomationTextRange, max: usize) -> String {
    let ask = i32::try_from(max.saturating_add(1)).unwrap_or(i32::MAX);
    // SAFETY: `range` жив на время вызова; строка переходит нам.
    unsafe { range.GetText(ask) }.map_or_else(|_| String::new(), |b| String::from_utf16_lossy(&b))
}

fn made(text: &str, selected: bool, max: usize) -> Option<OpenText> {
    let text = text.trim();
    (!text.is_empty()).then(|| OpenText {
        text: text.chars().take(max).collect::<String>().into(),
        selected,
        cut: text.chars().count() > max,
    })
}

fn selection(p: &IUIAutomationTextPattern, max: usize) -> Option<OpenText> {
    // SAFETY: образец жив; массив диапазонов и диапазоны принадлежат этой функции.
    let all = unsafe { p.GetSelection() }.ok()?;
    let mut text = String::new();
    // SAFETY: `all` — живой массив.
    for i in 0..unsafe { all.Length() }.unwrap_or(0) {
        // SAFETY: `i < Length()`.
        if let Ok(range) = unsafe { all.GetElement(i) } {
            text.push_str(&read(&range, max));
        }
        if text.chars().count() > max {
            break;
        }
    }
    made(&text, true, max)
}

/// Что выделил на странице сам Альфред («найди слово …»): её документ и слова.
static OURS: Mutex<Option<(Box<[i32]>, OpenText)>> = Mutex::new(None);

/// Выделенное хозяином в документе `page`. Слово, которое показал там Альфред, не в счёт: вопрос о
/// странице увидел бы его одно вместо неё.
fn chosen(p: &IUIAutomationTextPattern, page: &UiElement, max: usize) -> Option<OpenText> {
    let found = selection(p, max)?;
    let ours = OURS.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |(id, words): &(Box<[i32]>, OpenText)| *id == page.runtime_id && *words == found;
    (!ours.as_ref().is_some_and(same)).then_some(found)
}

/// Весь документ с начала. Не поместился: часть с начала и часть с того места, что на экране, между
/// ними строка «…». Страницу браузера (`max` много больше) читают только с начала.
fn document(p: &IUIAutomationTextPattern, max: usize) -> Option<OpenText> {
    const LONG: usize = 20_000;
    // SAFETY: образец жив; диапазон принадлежит этой функции.
    let range = unsafe { p.DocumentRange() }.ok()?;
    let whole = made(&read(&range, max), false, max)?;
    if !whole.cut || max > LONG {
        return Some(whole);
    }
    let begin = max / 3;
    let here = shown(p, &range, max, max - begin);
    Some(here.map_or_else(
        || whole.clone(),
        |here| {
            let start: String = whole.text.chars().take(begin).collect();
            OpenText {
                text: format!("{start}\n…\n{here}").into(),
                selected: false,
                cut: true,
            }
        },
    ))
}

/// Текст с первой видимой строки, не больше `max` знаков. `None`: она и так в первых `read_already`
/// знаках или программа её не называет.
fn shown(
    p: &IUIAutomationTextPattern,
    document: &IUIAutomationTextRange,
    read_already: usize,
    max: usize,
) -> Option<String> {
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    // SAFETY: все диапазоны живы и принадлежат этой функции, документ они не меняют.
    let (before, from_here) = unsafe {
        let first = p.GetVisibleRanges().ok()?.GetElement(0).ok()?;
        let before = document.Clone().ok()?;
        before.MoveEndpointByRange(end, &first, start).ok()?;
        first.MoveEndpointByRange(end, document, end).ok()?;
        (before, first)
    };
    if read(&before, read_already).chars().count() <= read_already {
        return None;
    }
    let text = made(&read(&from_here, max), false, max)?;
    Some(text.text.into())
}

/// Выделить в документе первое место со словами `words`, которое удалось показать, и пролистать к
/// нему. `false`: таких слов в нём нет или их не видно (свёрнутый раздел, подпись для чтения вслух).
pub(super) fn show(document: &IUIAutomationElement, words: &str) -> Result<bool, UiaFail> {
    /// Столько мест пробуем: первые бывают в свёрнутом меню.
    const PLACES: usize = 6;
    /// Просят показать слово или два, а не страницу.
    const WORDS: usize = 1000;
    let p = pattern(document).ok_or(UiaFail::Unsupported)?;
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    // SAFETY: образец жив; диапазоны принадлежат этой функции, текста они не меняют.
    unsafe {
        let rest = p.DocumentRange().map_err(|e| fail(&e))?;
        for _ in 0..PLACES {
            let Some(hit) = place(&rest, words)? else {
                return Ok(false);
            };
            if put_in_view(&hit)? {
                // Слова берутся у самой находки: выделение программа покажет чуть позже.
                let shown = made(&read(&hit, WORDS), true, WORDS);
                let mut ours = OURS.lock().unwrap_or_else(PoisonError::into_inner);
                *ours = runtime_id(document).zip(shown);
                return Ok(true);
            }
            rest.MoveEndpointByRange(start, &hit, end)
                .map_err(|e| fail(&e))?;
        }
    }
    Ok(false)
}

/// Первое место с этими словами в куске текста, ровно на них. `None`: их там нет.
///
/// Chrome прибавляет к началу найденного переводы строк между абзацами, которых в самом тексте нет:
/// после трёх абзацев вместо «корень 10» он отдаёт «ень 10» (24.12, Chrome 158). Поэтому находка
/// проверяется поиском в ней самой, а сдвинутая ищется заново в коротком куске, который со слов и
/// начинается: там прибавлять нечего.
fn place(
    text: &IUIAutomationTextRange,
    words: &str,
) -> Result<Option<IUIAutomationTextRange>, UiaFail> {
    /// Хватает двух; иначе браузер найдёт слова своей строкой поиска.
    const TRIES: usize = 4;
    let asked = BSTR::from(words);
    let mut near = text.clone();
    for _ in 0..TRIES {
        let Some(hit) = first_in(&near, &asked)? else {
            return Ok(None);
        };
        if let Some(exact) = first_in(&hit, &asked)? {
            return Ok(Some(exact));
        }
        let (chars, breaks) =
            from_words(&up_to(&near, &hit)?, words).ok_or(UiaFail::Unsupported)?;
        let short = last_chars(&hit, chars)?;
        // Перевод строки бывает и настоящим знаком: тогда слова начались чуть раньше.
        near = match first_in(&short, &asked)? {
            Some(_) => short,
            None => last_chars(&hit, chars + breaks)?,
        };
    }
    Err(UiaFail::Unsupported)
}

/// Текст от начала `from` до конца `to`.
fn up_to(from: &IUIAutomationTextRange, to: &IUIAutomationTextRange) -> Result<String, UiaFail> {
    let end = TextPatternRangeEndpoint_End;
    // SAFETY: диапазоны живы, копия принадлежит этой функции, строка переходит нам.
    let text = unsafe {
        let all = from.Clone().map_err(|e| fail(&e))?;
        all.MoveEndpointByRange(end, to, end)
            .map_err(|e| fail(&e))?;
        all.GetText(-1).map_err(|e| fail(&e))?
    };
    Ok(String::from_utf16_lossy(&text))
}

/// Кусок, который кончается там же, где `range`, и начинается за `chars` знаков до этого.
fn last_chars(
    range: &IUIAutomationTextRange,
    chars: usize,
) -> Result<IUIAutomationTextRange, UiaFail> {
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    let back = i32::try_from(chars).map_err(|_| UiaFail::Unsupported)?;
    // SAFETY: диапазон жив, копия принадлежит этой функции, текста она не меняет.
    unsafe {
        let last = range.Clone().map_err(|e| fail(&e))?;
        last.MoveEndpointByRange(start, range, end)
            .map_err(|e| fail(&e))?;
        last.MoveEndpointByUnit(start, TextUnit_Character, -back)
            .map_err(|e| fail(&e))?;
        Ok(last)
    }
}

/// Что программа нашла по этим словам в куске текста, без учёта больших и малых букв.
fn first_in(
    text: &IUIAutomationTextRange,
    words: &BSTR,
) -> Result<Option<IUIAutomationTextRange>, UiaFail> {
    // SAFETY: диапазон жив, строка наша; найденное переходит нам.
    match unsafe { text.FindText(words, false, true) } {
        Ok(hit) => Ok(Some(hit)),
        // Не нашлось: пустой ответ без ошибки, и обёртка отдаёт его ошибкой с кодом «всё хорошо».
        Err(e) if e.code().is_ok() => Ok(None),
        Err(e) => Err(fail(&e)),
    }
}

/// Сколько знаков от первого места с этими словами до конца текста и сколько там переводов строк:
/// в знаки они не входят.
fn from_words(text: &str, words: &str) -> Option<(usize, usize)> {
    let plain = |s: &str| s.to_lowercase().replace('ё', "е");
    let text = plain(text);
    let rest = &text[text.find(&plain(words))?..];
    let breaks = rest.matches('\n').count();
    Some((rest.chars().count() - breaks, breaks))
}

/// Выделить место и показать его. Чего не видно, встаёт посередине окна, а не у самого края, где его
/// закрывает шапка сайта.
///
/// `ScrollIntoView` самого куска текста здесь не годится: Chrome считает сдвиг по общему предку его
/// концов, а у слова в таблице это вся страница. Она уезжала на три экрана мимо (24.12, Chrome 158).
fn put_in_view(hit: &IUIAutomationTextRange) -> Result<bool, UiaFail> {
    if matches!(sight(hit), Sight::Away) {
        to_middle(hit);
    }
    // SAFETY: диапазон жив, текста он не меняет.
    unsafe { hit.Select() }.map_err(|e| fail(&e))?;
    Ok(comes_into_view(hit))
}

/// Подвинуть место к середине окна. Программа этого не умеет: к краю его подвинет само выделение.
fn to_middle(hit: &IUIAutomationTextRange) {
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    // SAFETY: диапазон жив, копия принадлежит этой функции, текста она не меняет.
    let _ = unsafe {
        hit.Clone().and_then(|at| {
            at.MoveEndpointByRange(end, hit, start)?;
            at.GetEnclosingElement()?
                .GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)?
                .ScrollIntoView()
        })
    };
}

/// Видно ли место на экране.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Видно.
    Here,
    /// Оно за краем.
    Away,
    /// От него оставили точку: так прячут подпись, которую сайт пишет только для чтения вслух.
    Hidden,
}

fn sight(range: &IUIAutomationTextRange) -> Sight {
    /// Меньше этого слово не прочесть.
    const DOT: f64 = 3.0;
    let frames = frames(range);
    if frames
        .iter()
        .any(|(wide, high)| *wide >= DOT && *high >= DOT)
    {
        Sight::Here
    } else if !frames.is_empty() && frames.iter().all(|(wide, high)| *wide < DOT && *high < DOT) {
        Sight::Hidden
    } else {
        Sight::Away
    }
}

/// Ширина и высота рамок, в которых это место видно. За краем экрана рамок нет.
fn frames(range: &IUIAutomationTextRange) -> Vec<(f64, f64)> {
    // SAFETY: `range` жив; массив переходит нам, хранитель его уничтожит. Размерность и размер
    // элемента проверены до чтения, граница взята у самого массива.
    unsafe {
        let Some(array) = range.GetBoundingRectangles().ok().filter(|a| !a.is_null()) else {
            return Vec::new();
        };
        let owned = OwnedArray(array);
        let array = owned.0;
        if (*array).cDims != 1 || usize::try_from((*array).cbElements) != Ok(size_of::<f64>()) {
            return Vec::new();
        }
        let number = |at: i32| {
            let mut value = 0.0_f64;
            SafeArrayGetElement(array, &raw const at, (&raw mut value).cast()).ok()?;
            Some(value)
        };
        // На рамку четыре числа: слева, сверху, ширина, высота.
        (0..=SafeArrayGetUBound(array, 1).unwrap_or(-1))
            .step_by(4)
            .filter_map(|at| Some((number(at + 2)?, number(at + 3)?)))
            .collect()
    }
}

/// Дождаться, что место на экране.
fn comes_into_view(range: &IUIAutomationTextRange) -> bool {
    const WAIT: Duration = Duration::from_millis(400);
    const STEP: Duration = Duration::from_millis(5);
    let began = Instant::now();
    loop {
        match sight(range) {
            Sight::Here => return true,
            Sight::Away if began.elapsed() < WAIT => std::thread::sleep(STEP),
            _ => return false,
        }
    }
}

impl Uia {
    /// Выделенное в элементе с фокусом или в документе окна; без выделения — сам документ. Назван
    /// `only`: выделенное и текст берутся лишь у него.
    pub(crate) fn open_text(
        &self,
        hwnd: u64,
        pid: u32,
        only: Option<&UiElement>,
        max: usize,
    ) -> Result<Option<OpenText>, UiaFail> {
        if let Some(only) = only {
            let page = self.pattern_in(hwnd, only)?;
            return Ok(page.and_then(|p| chosen(&p, only, max).or_else(|| document(&p, max))));
        }
        // Процесс у личного окна Альфреда тот же, что у плеера: одного номера мало, окно впереди
        // сверяет `focused`.
        let focused = self
            .focused(None)
            .ok()
            // SAFETY: только чтение свойства живого элемента.
            .filter(|el| unsafe { el.CurrentProcessId() }.is_ok_and(|p| p.cast_unsigned() == pid))
            .and_then(|el| pattern(&el));
        if let Some(found) = focused.as_ref().and_then(|p| selection(p, max)) {
            return Ok(Some(found));
        }
        let has_text = VARIANT::from(true);
        let page = self.first_document(hwnd, UIA_IsTextPatternAvailablePropertyId, &has_text)?;
        let page = page.as_ref().and_then(pattern);
        Ok(page
            .as_ref()
            .and_then(|p| selection(p, max))
            .or_else(|| page.as_ref().and_then(|p| document(p, max)))
            // Окно без документа (простой редактор): текст поля с фокусом.
            .or_else(|| focused.as_ref().and_then(|p| document(p, max))))
    }

    /// Только выделенное в документе `only`; без выделения сам документ не читается.
    pub(crate) fn selected_text(
        &self,
        hwnd: u64,
        only: &UiElement,
        max: usize,
    ) -> Result<Option<OpenText>, UiaFail> {
        let page = self.pattern_in(hwnd, only)?;
        Ok(page.and_then(|p| chosen(&p, only, max)))
    }

    /// Образец текста уже найденного документа.
    fn pattern_in(
        &self,
        hwnd: u64,
        only: &UiElement,
    ) -> Result<Option<IUIAutomationTextPattern>, UiaFail> {
        let page = match self.named_document(hwnd, only) {
            Some(el) => el,
            None => self.locate_known(hwnd, only)?,
        };
        Ok(pattern(&page))
    }

    /// Уже найденный документ без нового чтения всего окна: его ищет сама программа по имени, а тот
    /// ли он, решает номер. `None`: первым под этим именем стоит другой, искать как обычно.
    fn named_document(&self, hwnd: u64, want: &UiElement) -> Option<IUIAutomationElement> {
        let named = VARIANT::from(&*want.name);
        let found = self.first_document(hwnd, UIA_NamePropertyId, &named).ok()?;
        found.filter(|el| runtime_id(el).as_deref() == Some(&*want.runtime_id))
    }

    /// Первый документ окна, у которого свойство `id` равно `value`.
    pub(super) fn first_document(
        &self,
        hwnd: u64,
        id: UIA_PROPERTY_ID,
        value: &VARIANT,
    ) -> Result<Option<IUIAutomationElement>, UiaFail> {
        // SAFETY: условия и элементы — объекты этого вызова; мёртвое окно даёт ошибку.
        self.guarded(hwnd, || unsafe {
            let has = |id, value: &VARIANT| {
                self.automation
                    .CreatePropertyCondition(id, value)
                    .map_err(|_| UiaFail::Unavailable)
            };
            let document = VARIANT::from(UIA_DocumentControlTypeId.0);
            let both = self
                .automation
                .CreateAndCondition(
                    &has(UIA_ControlTypePropertyId, &document)?,
                    &has(id, value)?,
                )
                .map_err(|_| UiaFail::Unavailable)?;
            let root = self
                .automation
                .ElementFromHandle(to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            // «Не нашлось» приходит ошибкой: это не отказ окна.
            Ok(root.FindFirst(TreeScope_Subtree, &both).ok())
        })
    }
}
