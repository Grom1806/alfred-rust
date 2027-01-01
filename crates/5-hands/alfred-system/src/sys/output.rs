//! Устройство вывода звука: список, нынешнее и смена.
//!
//! Способа сменить его Microsoft не описывает. `IPolicyConfig` это то, чем пользуется сама панель
//! «Звук» и почти все переключатели; поэтому итогу не верим, а читаем его описанным способом.

use std::ffi::c_void;

use ::windows::Win32::Foundation::{HMODULE, PROPERTYKEY};
use ::windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, EndpointFormFactor, Headphones, Headset, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, Speakers, eCommunications, eConsole, eMultimedia,
    eRender,
};
use ::windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use ::windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleHandleExW,
};
use ::windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR};

use super::{Com, Res, hr, wide};
use crate::error::SystemError;
use crate::sound::{Form, OutputDevice};

/// `PKEY_Device_FriendlyName`: имя, как в списке устройств Windows.
const NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c_254e_df1c_4efd_8020_67d1_46a8_50e0),
    pid: 14,
};
/// `PKEY_AudioEndpoint_FormFactor`.
const FORM: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5_d803_d492_4edd_8c23_e0c0_ffee_7f0e),
    pid: 0,
};
const POLICY_CONFIG: GUID = GUID::from_u128(0x870a_f99c_171d_4f9e_af0d_e63d_f40c_2bc9);

const I_POLICY_CONFIG: GUID = GUID::from_u128(0xf867_9f50_850a_41cf_9c72_430f_2902_90c8);
/// Место `SetDefaultEndpoint` в таблице методов: три от `IUnknown` и десять своих перед ним.
const SET_DEFAULT_ENDPOINT: usize = 13;
type SetDefaultEndpoint = unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;

fn enumerator() -> Res<IMMDeviceEnumerator> {
    // SAFETY: COM поднят вызывающим в этом потоке; класс и контекст допустимы.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(hr("CoCreateInstance"))
}

fn id_of(dev: &IMMDevice) -> Res<String> {
    // SAFETY: устройство живо; строку выделяет система, освобождаем её здесь же один раз.
    unsafe {
        let raw = dev.GetId().map_err(hr("IMMDevice::GetId"))?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.as_ptr().cast::<c_void>().cast_const()));
        Ok(id)
    }
}

/// Устройство, на которое программы выводят звук сейчас.
pub(super) fn current() -> Res<String> {
    let _com = Com::init();
    // SAFETY: перечислитель жив; роль и поток это допустимые значения.
    let dev = unsafe { enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(hr("GetDefaultAudioEndpoint"))?;
    id_of(&dev)
}

fn describe(dev: &IMMDevice) -> Res<OutputDevice> {
    // SAFETY: устройство живо; хранилище только читается, значения освобождает обёртка.
    let (name, form) = unsafe {
        let store = dev
            .OpenPropertyStore(STGM_READ)
            .map_err(hr("OpenPropertyStore"))?;
        let name = store
            .GetValue(&NAME)
            .map_err(hr("IPropertyStore::GetValue"))?;
        let form = store
            .GetValue(&FORM)
            .map_err(hr("IPropertyStore::GetValue"))?;
        (name.to_string(), u32::try_from(&form).unwrap_or(u32::MAX))
    };
    let form = EndpointFormFactor(i32::try_from(form).unwrap_or(-1));
    Ok(OutputDevice {
        id: id_of(dev)?,
        name,
        form: if form == Headphones || form == Headset {
            Form::Headphones
        } else if form == Speakers {
            Form::Speakers
        } else {
            Form::Other
        },
    })
}

/// Включённые устройства вывода.
pub(super) fn all() -> Res<Vec<OutputDevice>> {
    let _com = Com::init();
    // SAFETY: перечислитель и список живы; номера меньше длины списка.
    unsafe {
        let list = enumerator()?
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(hr("EnumAudioEndpoints"))?;
        let count = list.GetCount().map_err(hr("GetCount"))?;
        // Устройство, пропавшее посреди чтения, не мешает остальным.
        Ok((0..count)
            .filter_map(|i| list.Item(i).ok())
            .filter_map(|d| describe(&d).ok())
            .collect())
    }
}

/// Библиотека, в которой лежит функция.
fn library(function: *const c_void) -> Option<HMODULE> {
    let mut found = HMODULE::default();
    // SAFETY: с этими признаками адрес только ищется среди загруженных библиотек, по нему ничего не
    // читается; `found` это место для ответа.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(function.cast()),
            &raw mut found,
        )
    }
    .ok()?;
    Some(found)
}

/// Сделать устройство основным для звука, проигрывателей и разговоров.
pub(super) fn set(id: &str) -> Res<()> {
    let _com = Com::init();
    let id = wide(id);
    // SAFETY: COM поднят в этом потоке; класс и контекст допустимы.
    let class: IUnknown = unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }
        .map_err(hr("CoCreateInstance"))?;
    let mut raw = std::ptr::null_mut();
    // SAFETY: `raw` это место для результата. Нет такого интерфейса: система ответит ошибкой.
    unsafe { class.query(&I_POLICY_CONFIG, &raw mut raw) }
        .ok()
        .map_err(hr("IPolicyConfig"))?;
    // SAFETY: ссылку на интерфейс только что выдали нам; обёртка вернёт её один раз.
    let policy = unsafe { IUnknown::from_raw(raw) };
    // SAFETY: у живого COM-объекта первым полем лежит таблица методов, у `IPolicyConfig` в ней
    // больше четырнадцати строк.
    let (first, method) = unsafe {
        let table = *policy.as_raw().cast::<*const *const c_void>();
        (*table, *table.add(SET_DEFAULT_ENDPOINT))
    };
    // Чужой адрес уронил бы Альфреда: в другой Windows таблица может оказаться не той.
    if library(first).is_none() || library(first) != library(method) {
        return Err(SystemError::Unavailable);
    }
    // SAFETY: адрес лежит в библиотеке самого объекта, и на этом месте метод с такой подписью.
    let set_default: SetDefaultEndpoint = unsafe { std::mem::transmute(method) };
    for role in [eConsole, eMultimedia, eCommunications] {
        // SAFETY: объект жив, строка с нулём живёт до конца вызова, роль допустима.
        unsafe { set_default(policy.as_raw(), PCWSTR(id.as_ptr()), role) }
            .ok()
            .map_err(hr("SetDefaultEndpoint"))?;
    }
    Ok(())
}
