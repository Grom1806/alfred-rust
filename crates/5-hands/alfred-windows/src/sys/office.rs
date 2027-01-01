//! Позднее связывание с объектной моделью Office через `IDispatch`. Объекты живут только в
//! потоке, который их создал (STA); [`with_com`] держит инициализацию COM на время задания.

use std::mem::ManuallyDrop;

use ::windows::Win32::Foundation::{FALSE, HWND, LPARAM, TRUE};
use ::windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromProgID, COINIT_APARTMENTTHREADED, CoCreateInstance,
    CoInitializeEx, CoUninitialize, DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET,
    DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IDispatch, IPersistFile, SAFEARRAY,
    SAFEARRAYBOUND,
};
use ::windows::Win32::System::Ole::{
    DISPID_PROPERTYPUT, GetActiveObject, SafeArrayCreate, SafeArrayCreateVector, SafeArrayGetDim,
    SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayPutElement,
};
use ::windows::Win32::System::Variant::{
    VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_BOOL, VT_BSTR, VT_DISPATCH,
    VT_ERROR, VT_I2, VT_I4, VT_INT, VT_R4, VT_R8, VT_UNKNOWN, VT_VARIANT,
};
use ::windows::Win32::UI::Accessibility::AccessibleObjectFromWindow;
use ::windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, IsWindowVisible, OBJID_NATIVEOM,
};
use ::windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR};
use alfred_office::{Com, ComError, Hold, Patient, Val, verdict};

/// Английские имена и форматы независимо от языка системы.
const LCID_EN_US: u32 = 0x0409;
const PARAM_NOT_FOUND: i32 = 0x8002_0004_u32.cast_signed();

/// Настоящая объектная модель текущего потока.
pub(crate) struct OfficeCom;

/// Выполнить `job` с инициализированным COM. Все объекты `job` обязан отпустить до возврата.
pub(crate) fn with_com<R>(
    job: impl FnOnce(&Patient<OfficeCom>) -> Result<R, ComError>,
) -> Result<R, ComError> {
    // SAFETY: инициализация COM нового потока; парный CoUninitialize ниже только при успехе.
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if init.is_err() {
        return Err(failed("CoInitializeEx", init));
    }
    let done = job(&Patient::new(OfficeCom));
    // SAFETY: тот же поток; результат `job` не содержит COM-объектов.
    unsafe { CoUninitialize() };
    done
}

/// Зарегистрирован ли класс программы.
pub(crate) fn installed(prog_id: &str) -> bool {
    // Разбор реестра без инициализации COM.
    class(prog_id).is_ok()
}

fn failed(what: &str, code: HRESULT) -> ComError {
    verdict(what, 0, false, code.0.cast_unsigned(), None)
}

fn class(prog_id: &str) -> Result<GUID, ComError> {
    let wide = wide(prog_id);
    // SAFETY: строка нуль-терминирована и жива до конца вызова.
    unsafe { CLSIDFromProgID(PCWSTR(wide.as_ptr())) }.map_err(|_| ComError::NotInstalled)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn raw(vt: ::windows::Win32::System::Variant::VARENUM, value: VARIANT_0_0_0) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: value,
            }),
        },
    }
}

fn to_variant(value: &Val<IDispatch>) -> Result<VARIANT, ComError> {
    Ok(match value {
        Val::Empty => VARIANT::default(),
        Val::Missing => raw(
            VT_ERROR,
            VARIANT_0_0_0 {
                scode: PARAM_NOT_FOUND,
            },
        ),
        Val::Bool(b) => VARIANT::from(*b),
        Val::Int(i) => VARIANT::from(*i),
        Val::Num(n) => VARIANT::from(*n),
        Val::Str(s) => VARIANT::from(s.as_str()),
        Val::Obj(o) => VARIANT::from(o.clone()),
        Val::List(items) => array(items)?,
        Val::Grid(rows) => table(rows)?,
    })
}

/// `SAFEARRAY` из `VARIANT`; освобождается вместе с возвращённым `VARIANT`.
fn array(items: &[Val<IDispatch>]) -> Result<VARIANT, ComError> {
    let count = u32::try_from(items.len()).map_err(|_| ComError::Failed("массив".to_owned()))?;
    // SAFETY: одномерный массив VARIANT с нуля.
    let array = unsafe { SafeArrayCreateVector(VT_VARIANT, 0, count) };
    if array.is_null() {
        return Err(ComError::Failed("нет памяти под массив".to_owned()));
    }
    // Владелец массива с этого места: при ошибке Drop всё освободит.
    let owner = raw(VT_ARRAY | VT_VARIANT, VARIANT_0_0_0 { parray: array });
    for (i, item) in (0i32..).zip(items) {
        let element = to_variant(item)?;
        // SAFETY: индекс в пределах массива; элемент копируется, `element` живёт до конца вызова.
        unsafe { SafeArrayPutElement(array, &raw const i, (&raw const element).cast()) }
            .map_err(|e| failed("массив", e.code()))?;
    }
    Ok(owner)
}

/// Двумерный `SAFEARRAY` из `VARIANT` (строки, столбцы) для записи целого диапазона.
fn table(rows: &[Vec<Val<IDispatch>>]) -> Result<VARIANT, ComError> {
    let bad = || ComError::Failed("массив".to_owned());
    let count = |n: usize| u32::try_from(n).map_err(|_| bad());
    let width = rows.first().map_or(0, Vec::len);
    if rows.iter().any(|r| r.len() != width) {
        return Err(bad());
    }
    let bound = |n| SAFEARRAYBOUND {
        cElements: n,
        lLbound: 0,
    };
    let bounds = [bound(count(rows.len())?), bound(count(width)?)];
    // SAFETY: две границы, `bounds` жив до конца вызова.
    let array = unsafe { SafeArrayCreate(VT_VARIANT, 2, bounds.as_ptr()) };
    if array.is_null() {
        return Err(ComError::Failed("нет памяти под массив".to_owned()));
    }
    // Владелец массива с этого места: при ошибке Drop всё освободит.
    let owner = raw(VT_ARRAY | VT_VARIANT, VARIANT_0_0_0 { parray: array });
    for (r, row) in (0i32..).zip(rows) {
        for (c, item) in (0i32..).zip(row) {
            let element = to_variant(item)?;
            let at = [r, c];
            // SAFETY: оба индекса в пределах границ; элемент копируется.
            unsafe { SafeArrayPutElement(array, at.as_ptr(), (&raw const element).cast()) }
                .map_err(|e| failed("массив", e.code()))?;
        }
    }
    Ok(owner)
}

/// Значения диапазона из двумерного массива; другой вид массива — пусто.
///
/// # Safety
/// `array` — живой `SAFEARRAY` из `VARIANT`.
unsafe fn cells(array: *const SAFEARRAY) -> Val<IDispatch> {
    // SAFETY: массив жив по договору вызывающего.
    if array.is_null() || unsafe { SafeArrayGetDim(array) } != 2 {
        return Val::Empty;
    }
    // SAFETY: размерность проверена, номера измерений 1 и 2 существуют.
    let bounds = |d| unsafe {
        Some((
            SafeArrayGetLBound(array, d).ok()?,
            SafeArrayGetUBound(array, d).ok()?,
        ))
    };
    let (Some((top, bottom)), Some((left, right))) = (bounds(1), bounds(2)) else {
        return Val::Empty;
    };
    let mut rows = Vec::new();
    for r in top..=bottom {
        let mut row = Vec::new();
        for c in left..=right {
            let at = [r, c];
            let mut element = VARIANT::default();
            // SAFETY: индексы в границах массива; копия принадлежит `element` и освобождается им.
            let got = unsafe { SafeArrayGetElement(array, at.as_ptr(), (&raw mut element).cast()) };
            if got.is_err() {
                return Val::Empty;
            }
            row.push(from_variant(&element));
        }
        rows.push(row);
    }
    Val::Grid(rows)
}

fn from_variant(value: &VARIANT) -> Val<IDispatch> {
    // SAFETY: поле объединения читается только по своему `vt`.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        let data = &inner.Anonymous;
        match inner.vt {
            VT_BOOL => Val::Bool(data.boolVal.0 != 0),
            VT_I2 => Val::Int(i32::from(data.iVal)),
            VT_I4 | VT_INT => Val::Int(data.lVal),
            VT_R4 => Val::Num(f64::from(data.fltVal)),
            VT_R8 => Val::Num(data.dblVal),
            VT_BSTR => Val::Str(String::from_utf16_lossy(&data.bstrVal)),
            VT_DISPATCH => IDispatch::try_from(value).map_or(Val::Empty, Val::Obj),
            VT_UNKNOWN => IUnknown::try_from(value)
                .and_then(|u| u.cast::<IDispatch>())
                .map_or(Val::Empty, Val::Obj),
            vt if vt == VT_ARRAY | VT_VARIANT => cells(data.parray),
            _ => Val::Empty,
        }
    }
}

/// Один вызов по имени. `args` — в обычном порядке; для записи свойства значение последним.
fn invoke(
    obj: &IDispatch,
    name: &str,
    flags: DISPATCH_FLAGS,
    args: Vec<VARIANT>,
) -> Result<VARIANT, ComError> {
    let wide = wide(name);
    let names = [PCWSTR(wide.as_ptr())];
    let mut id = 0;
    let mut reversed: Vec<VARIANT> = args.into_iter().rev().collect();
    let mut put_id = DISPID_PROPERTYPUT;
    let putting = flags == DISPATCH_PROPERTYPUT;
    let params = DISPPARAMS {
        rgvarg: reversed.as_mut_ptr(),
        rgdispidNamedArgs: if putting {
            &raw mut put_id
        } else {
            std::ptr::null_mut()
        },
        cArgs: u32::try_from(reversed.len()).map_err(|_| ComError::Failed(name.to_owned()))?,
        cNamedArgs: u32::from(putting),
    };
    // SAFETY: имя и выходное число живут до конца вызова, имён ровно одно.
    let found =
        unsafe { obj.GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, LCID_EN_US, &raw mut id) };
    // Имя только ищется: до самого вызова дело не дошло.
    found.map_err(|e| failed(name, e.code()))?;
    let mut result = VARIANT::default();
    let mut exception = EXCEPINFO::default();
    // SAFETY: `params` указывает на живые `reversed` и `put_id`; выходные структуры наши.
    let done = unsafe {
        obj.Invoke(
            id,
            &GUID::zeroed(),
            LCID_EN_US,
            flags,
            &raw const params,
            Some(&raw mut result),
            Some(&raw mut exception),
            None,
        )
    };
    let scode = exception.scode;
    // SAFETY: строки исключения принадлежат вызывающему и освобождаются один раз.
    unsafe {
        ManuallyDrop::drop(&mut exception.bstrSource);
        ManuallyDrop::drop(&mut exception.bstrDescription);
        ManuallyDrop::drop(&mut exception.bstrHelpFile);
    }
    done.map(|()| result).map_err(|e| {
        let inside = (scode != 0).then(|| scode.cast_unsigned());
        verdict(
            name,
            reversed.len(),
            putting,
            e.code().0.cast_unsigned(),
            inside,
        )
    })
}

/// Чем занят Excel, видно по окнам: вопрос выключает окно книги, а при вводе в ячейку в нём
/// показано поле ввода.
fn excel_hold() -> Hold {
    unsafe extern "system" fn field(window: HWND, found: LPARAM) -> BOOL {
        let seen = super::windows::window_class(super::windows::hwnd_to_u64(window));
        // SAFETY: `found` указывает на `bool`, живущий во всё время перечисления.
        unsafe {
            if seen.as_deref() == Some("EXCEL6") && IsWindowVisible(window).as_bool() {
                *(found.0 as *mut bool) = true;
                return FALSE;
            }
        }
        TRUE
    }
    let mut windows = Vec::new();
    super::windows::top_level_windows(&mut windows);
    let books: Vec<HWND> = windows
        .iter()
        .filter(|w| super::windows::window_class(w.handle).as_deref() == Some("XLMAIN"))
        .map(|w| super::windows::u64_to_hwnd(w.handle))
        .collect();
    // SAFETY: только чтение состояния окна; для мёртвого вернётся «выключено».
    if books
        .iter()
        .any(|b| unsafe { !IsWindowEnabled(*b).as_bool() })
    {
        return Hold::Dialog;
    }
    let mut typing = false;
    for book in books {
        let at = std::ptr::from_mut(&mut typing) as isize;
        // SAFETY: колбэк ждёт именно этот `bool`; он жив до конца вызова.
        let _ = unsafe { EnumChildWindows(Some(book), Some(field), LPARAM(at)) };
    }
    if typing { Hold::Cell } else { Hold::Other }
}

/// Заголовок окна документа: «имя» или «имя - программа», «имя.pptx - программа».
fn titled(title: &str, name: &str) -> bool {
    name.is_empty()
        || title
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '.']))
}

/// Программа, чьё окно с документом выше других. Запущенных Excel бывает несколько, один из них и
/// невидимый, а `GetActiveObject` отдаёт любой: правка легла бы в книгу, которой хозяин не видит.
fn in_front(prog_id: &str) -> Result<Option<IDispatch>, ComError> {
    let (frame, sheet) = match prog_id {
        "Excel.Application" => ("XLMAIN", "EXCEL7"),
        "Word.Application" => ("OpusApp", "_WwG"),
        _ => return Ok(None),
    };
    let mut windows = Vec::new();
    super::windows::top_level_windows(&mut windows);
    let frames = windows
        .iter()
        .filter(|w| super::windows::window_class(w.handle).as_deref() == Some(frame));
    for window in frames {
        let Some(sheet) = inside(super::windows::u64_to_hwnd(window.handle), sheet) else {
            continue;
        };
        let mut model = std::ptr::null_mut();
        // SAFETY: окно может уже закрыться, тогда вернётся ошибка; выходной указатель наш.
        let found = unsafe {
            AccessibleObjectFromWindow(
                sheet,
                OBJID_NATIVEOM.0.cast_unsigned(),
                &IDispatch::IID,
                &raw mut model,
            )
        };
        if found.is_err() || model.is_null() {
            continue;
        }
        // SAFETY: при успехе это `IDispatch` с уже добавленной ссылкой, владельцем становимся мы.
        let model = unsafe { IDispatch::from_raw(model) };
        // Занята: другую вместо неё не берём.
        let program = invoke(&model, "Application", DISPATCH_PROPERTYGET, Vec::new())?;
        if let Val::Obj(program) = from_variant(&program) {
            return Ok(Some(program));
        }
    }
    Ok(None)
}

/// Дочернее окно класса `class`.
fn inside(window: HWND, class: &'static str) -> Option<HWND> {
    unsafe extern "system" fn next(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` указывает на пару, живущую во всё время перечисления.
        let found = unsafe { &mut *(found.0 as *mut (&'static str, Option<HWND>)) };
        let class = super::windows::window_class(super::windows::hwnd_to_u64(window));
        if class.as_deref() == Some(found.0) {
            found.1 = Some(window);
            return FALSE;
        }
        TRUE
    }
    let mut found: (&'static str, Option<HWND>) = (class, None);
    let at = std::ptr::from_mut(&mut found) as isize;
    // SAFETY: колбэк ждёт именно эту пару; она жива до конца вызова.
    let _ = unsafe { EnumChildWindows(Some(window), Some(next), LPARAM(at)) };
    found.1
}

impl Com for OfficeCom {
    type Obj = IDispatch;

    fn hold(&self) -> Hold {
        excel_hold()
    }

    fn aside(&self, window: i32) {
        // Дескрипторы окон 32-битные и при расширении сохраняют знак.
        let _ = super::aside(i64::from(window).cast_unsigned());
    }

    fn aside_titled(&self, class: &str, name: &str) {
        let mut windows = Vec::new();
        super::windows::top_level_windows(&mut windows);
        let mut found = windows.iter().filter(|w| {
            super::windows::window_class(w.handle).as_deref() == Some(class)
                && titled(&super::windows::window_title(w.handle), name)
        });
        // Два подходящих окна: которое наше, не известно.
        if let (Some(window), None) = (found.next(), found.next()) {
            let _ = super::aside(window.handle);
        }
    }

    fn attach(&self, prog_id: &str) -> Result<IDispatch, ComError> {
        if let Some(front) = in_front(prog_id)? {
            return Ok(front);
        }
        let class = class(prog_id)?;
        let mut running: Option<IUnknown> = None;
        // SAFETY: `class` жив, выходной указатель наш.
        unsafe { GetActiveObject(&raw const class, None, &raw mut running) }
            .map_err(|e| failed("GetActiveObject", e.code()))?;
        running
            .ok_or_else(|| ComError::Failed("программа не запущена".to_owned()))?
            .cast::<IDispatch>()
            .map_err(|e| failed("IDispatch", e.code()))
    }

    fn create(&self, prog_id: &str) -> Result<IDispatch, ComError> {
        let class = class(prog_id)?;
        // SAFETY: COM инициализирован в этом потоке, `class` жив.
        unsafe { CoCreateInstance(&raw const class, None, CLSCTX_LOCAL_SERVER) }
            .map_err(|e| failed("CoCreateInstance", e.code()))
    }

    fn call(
        &self,
        obj: &IDispatch,
        name: &str,
        args: &[Val<IDispatch>],
    ) -> Result<Val<IDispatch>, ComError> {
        let args = args.iter().map(to_variant).collect::<Result<_, _>>()?;
        // Как в VBA: имя может оказаться и методом, и свойством.
        let flags = DISPATCH_METHOD | DISPATCH_PROPERTYGET;
        invoke(obj, name, flags, args).map(|v| from_variant(&v))
    }

    fn save_file_copy(&self, document: &IDispatch, path: &str) -> Result<(), ComError> {
        let file: IPersistFile = document
            .cast()
            .map_err(|e| failed("IPersistFile", e.code()))?;
        let path = wide(path);
        // `false`: открытым остаётся прежний файл, как у `SaveCopyAs` в Excel.
        // SAFETY: путь нуль-терминирован и живёт до конца вызова, `file` жив.
        unsafe { file.Save(PCWSTR(path.as_ptr()), false) }
            .map_err(|e| failed("IPersistFile::Save", e.code()))
    }

    fn put(
        &self,
        obj: &IDispatch,
        name: &str,
        args: &[Val<IDispatch>],
        value: Val<IDispatch>,
    ) -> Result<(), ComError> {
        let args = args
            .iter()
            .chain([&value])
            .map(to_variant)
            .collect::<Result<_, _>>()?;
        invoke(obj, name, DISPATCH_PROPERTYPUT, args).map(|_| ())
    }
}
