//! Имена методов и констант из библиотеки типов программы (Office и другие COM-серверы): словарь
//! для работы с её объектами. Библиотека читается как данные (`REGKIND_NONE`): ничего не
//! регистрируется и не запускается.

use std::collections::BTreeSet;
use std::path::Path;

use ::windows::Win32::System::Com::{
    FUNCFLAG_FHIDDEN, FUNCFLAG_FRESTRICTED, INVOKE_FUNC, ITypeInfo, ITypeLib, TKIND_COCLASS,
    TKIND_DISPATCH, TKIND_ENUM, TKIND_INTERFACE, VARFLAG_FHIDDEN, VARFLAG_FRESTRICTED,
};
use ::windows::Win32::System::Ole::{LoadTypeLibEx, REGKIND_NONE};
use ::windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use ::windows::core::{BSTR, GUID, HSTRING};

use super::uia::ComGuard;

/// Имён, не больше.
const MAX_NAMES: usize = 12_000;
/// Соседних библиотек проверяем не больше.
const MAX_SIBLINGS: usize = 24;
/// Методы `IUnknown` и `IDispatch`: служебные у любого объекта.
const SERVICE: [&str; 7] = [
    "QueryInterface",
    "AddRef",
    "Release",
    "GetTypeInfoCount",
    "GetTypeInfo",
    "GetIDsOfNames",
    "Invoke",
];

/// `Тип.Метод` и имена констант. Пусто: библиотеки типов у программы нет.
pub(crate) fn object_names(exe: &Path) -> Vec<String> {
    let _com = ComGuard::init();
    // Только локальный файл: путь в сеть ждал бы долго и читал бы чужое.
    if super::drive::on_network(exe) {
        return Vec::new();
    }
    load(exe)
        .or_else(|| sibling(exe))
        .map_or_default(|lib| names(&lib))
}

fn load(path: &Path) -> Option<ITypeLib> {
    // SAFETY: строка пути живёт на время вызова; `REGKIND_NONE` ничего не записывает в реестр.
    unsafe { LoadTypeLibEx(&HSTRING::from(path.to_str()?), REGKIND_NONE) }.ok()
}

/// Word и `PowerPoint` держат типы в соседнем `.olb`. Своя та библиотека, чей класс `Application`
/// зарегистрирован за этим самым файлом программы.
fn sibling(exe: &Path) -> Option<ITypeLib> {
    let own = exe.file_name()?.to_string_lossy().to_lowercase();
    std::fs::read_dir(exe.parent()?)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("olb") || x.eq_ignore_ascii_case("tlb"))
        })
        .take(MAX_SIBLINGS)
        .filter_map(|p| load(&p))
        .find(|lib| application(lib).is_some_and(|id| served_by(&id, &own)))
}

/// Номер класса `Application` из библиотеки.
fn application(lib: &ITypeLib) -> Option<GUID> {
    // SAFETY: номера в пределах числа типов; описание типа освобождается тем же объектом.
    unsafe {
        (0..lib.GetTypeInfoCount()).find_map(|i| {
            if lib.GetTypeInfoType(i).ok()? != TKIND_COCLASS || lib_name(lib, i)? != "Application" {
                return None;
            }
            let info = lib.GetTypeInfo(i).ok()?;
            let attr = info.GetTypeAttr().ok()?;
            let id = (*attr).guid;
            info.ReleaseTypeAttr(attr);
            Some(id)
        })
    }
}

fn served_by(class: &GUID, exe_name: &str) -> bool {
    let tail = format!("{:016X}", u64::from_be_bytes(class.data4));
    let (clock, node) = tail.split_at(4);
    let key = HSTRING::from(format!(
        "CLSID\\{{{:08X}-{:04X}-{:04X}-{clock}-{node}}}\\LocalServer32",
        class.data1, class.data2, class.data3
    ));
    let mut text = [0u16; 1024];
    let mut bytes = u32::try_from(size_of_val(&text)).unwrap_or(0);
    // SAFETY: буфер и его размер в байтах согласованы; читается только значение по умолчанию.
    let got = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            &key,
            None,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    got.is_ok()
        && String::from_utf16_lossy(&text)
            .to_lowercase()
            .contains(exe_name)
}

fn lib_name(lib: &ITypeLib, index: u32) -> Option<String> {
    let mut name = BSTR::new();
    let mut context = 0;
    // SAFETY: выходные переменные живут на время вызова.
    unsafe {
        lib.GetDocumentation(
            i32::try_from(index).ok()?,
            Some(&raw mut name),
            None,
            &raw mut context,
            None,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&name))
}

fn member_name(info: &ITypeInfo, member: i32) -> Option<String> {
    let mut name = BSTR::new();
    let mut context = 0;
    // SAFETY: выходные переменные живут на время вызова.
    unsafe { info.GetDocumentation(member, Some(&raw mut name), None, &raw mut context, None) }
        .ok()?;
    Some(String::from_utf16_lossy(&name))
}

fn names(lib: &ITypeLib) -> Vec<String> {
    let mut out = BTreeSet::new();
    // SAFETY: номер в пределах числа типов.
    let count = unsafe { lib.GetTypeInfoCount() };
    for i in 0..count {
        if out.len() >= MAX_NAMES {
            break;
        }
        // SAFETY: как выше.
        let (Ok(kind), Ok(info)) = (unsafe { lib.GetTypeInfoType(i) }, unsafe {
            lib.GetTypeInfo(i)
        }) else {
            continue;
        };
        // SAFETY: описание освобождается тем же объектом до конца шага.
        let Ok(attr) = (unsafe { info.GetTypeAttr() }) else {
            continue;
        };
        // SAFETY: `attr` жив до `ReleaseTypeAttr`.
        let (funcs, vars) = unsafe { ((*attr).cFuncs, (*attr).cVars) };
        // SAFETY: тот же указатель, один раз.
        unsafe { info.ReleaseTypeAttr(attr) };
        if kind == TKIND_ENUM {
            constants(&info, vars, &mut out);
        } else if (kind == TKIND_DISPATCH || kind == TKIND_INTERFACE)
            && let Some(owner) = lib_name(lib, i)
        {
            methods(&info, owner.trim_start_matches('_'), funcs, &mut out);
        }
    }
    out.into_iter().take(MAX_NAMES).collect()
}

fn methods(info: &ITypeInfo, owner: &str, count: u16, out: &mut BTreeSet<String>) {
    for i in 0..u32::from(count) {
        // SAFETY: номер в пределах; описание освобождается здесь же, после чтения полей.
        let Ok(desc) = (unsafe { info.GetFuncDesc(i) }) else {
            continue;
        };
        // SAFETY: `desc` жив до `ReleaseFuncDesc`.
        let (member, invoke, flags) =
            unsafe { ((*desc).memid, (*desc).invkind, (*desc).wFuncFlags) };
        // SAFETY: тот же указатель, один раз.
        unsafe { info.ReleaseFuncDesc(desc) };
        if invoke != INVOKE_FUNC || flags.0 & (FUNCFLAG_FHIDDEN.0 | FUNCFLAG_FRESTRICTED.0) != 0 {
            continue;
        }
        if let Some(name) = member_name(info, member)
            && !name.starts_with('_')
            && !SERVICE.contains(&name.as_str())
        {
            out.insert(format!("{owner}.{name}"));
        }
    }
}

fn constants(info: &ITypeInfo, count: u16, out: &mut BTreeSet<String>) {
    for i in 0..u32::from(count) {
        // SAFETY: номер в пределах; описание освобождается здесь же.
        let Ok(desc) = (unsafe { info.GetVarDesc(i) }) else {
            continue;
        };
        // SAFETY: `desc` жив до `ReleaseVarDesc`.
        let (member, flags) = unsafe { ((*desc).memid, (*desc).wVarFlags) };
        // SAFETY: тот же указатель, один раз.
        unsafe { info.ReleaseVarDesc(desc) };
        if flags.0 & (VARFLAG_FHIDDEN.0 | VARFLAG_FRESTRICTED.0) != 0 {
            continue;
        }
        if let Some(name) = member_name(info, member)
            && !name.starts_with('_')
        {
            out.insert(name);
        }
    }
}
