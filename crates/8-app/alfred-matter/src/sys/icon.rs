//! Значок программы, каким его рисует Windows: по ярлыку, по самой программе или по её имени в
//! списке программ.
//!
//! Чужой компьютер отсюда не трогают никогда: одно обращение к нему выдаёт ему пароль хозяина.
//! Поэтому сперва читается только сам ярлык, и если хоть что-то в нём ведёт в сеть, значка нет.

use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, SIZE};
use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, WIN32_FIND_DATAW};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
    SLGP_RAWPATH, ShellLink,
};
use windows::core::{HSTRING, Interface};

/// Такой значок просят у Windows: крупнее в углу экрана его всё равно не разглядеть.
const SIDE: i32 = 128;
/// Путей длиннее в ярлыках не бывает.
const LONGEST: usize = 1024;
/// Отсюда Windows берёт программы из Магазина.
const STORE: &str = r"shell:AppsFolder\";

/// Размер картинки и её точки сверху вниз, красный первым.
type Picture = ([usize; 2], Vec<[u8; 4]>);

/// Значок по адресу. `None`: его нет, он в сети или Windows не смогла.
pub(crate) fn icon(from: &str) -> Option<Picture> {
    let _com = Com::start();
    if !is_near(from) {
        return None;
    }
    // SAFETY: строка живёт до конца вызова, COM в этом потоке поднят выше.
    let maker: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(from), None) }.ok()?;
    let size = SIZE { cx: SIDE, cy: SIDE };
    // SAFETY: `maker` жив; картинку, которую он отдаёт, закрывает `Bitmap`.
    let bitmap = Bitmap(unsafe { maker.GetImage(size, SIIGBF_ICONONLY) }.ok()?);
    bitmap.read()
}

/// COM на время одного значка.
struct Com(bool);

impl Com {
    fn start() -> Self {
        // SAFETY: обычное начало работы с COM в своём потоке, парный вызов в `Drop`.
        let told = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(told.is_ok() && told != RPC_E_CHANGED_MODE)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: парный к удавшемуся `CoInitializeEx` в этом же потоке.
            unsafe { CoUninitialize() };
        }
    }
}

/// Лежит ли всё, что понадобится для значка, на этом компьютере.
fn is_near(from: &str) -> bool {
    if let Some(name) = from.strip_prefix(STORE) {
        // Без «!» это не программа из Магазина, а ярлык, который может вести куда угодно.
        return name.contains('!') && !name.contains(['\\', '/']);
    }
    let is_link = from.to_lowercase().ends_with(".lnk");
    is_local(from) && (!is_link || leads_near(from).unwrap_or(false))
}

/// Ведёт ли ярлык на этот же компьютер. `None`: он не читается.
fn leads_near(link: &str) -> Option<bool> {
    // SAFETY: COM в потоке поднят; CLSID это константа оболочки, тип результата тот, что просят.
    let read: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = read.cast().ok()?;
    // SAFETY: строка живёт до конца вызова. Читается только файл ярлыка, цель при этом не ищут.
    unsafe { file.Load(&HSTRING::from(link), STGM_READ) }.ok()?;
    // У ярлыка две записи о цели, и оболочка может пойти по любой.
    let mut leads = Vec::new();
    for flags in [0, SLGP_RAWPATH.0 as u32] {
        let (mut path, mut about) = ([0_u16; LONGEST], WIN32_FIND_DATAW::default());
        // SAFETY: буфер и `about` живы до конца вызова, длину буфера передаёт сама обёртка.
        if unsafe { read.GetPath(&mut path, &raw mut about, flags) }.is_ok() {
            leads.push(path);
        }
    }
    let (mut path, mut number) = ([0_u16; LONGEST], 0);
    // SAFETY: то же, что и выше.
    if unsafe { read.GetIconLocation(&mut path, &raw mut number) }.is_ok() {
        leads.push(path);
    }
    let mut leads = leads
        .iter()
        .map(expanded)
        .filter(|path| !path.is_empty())
        .peekable();
    // Ярлык без единого пути ведёт неизвестно куда.
    Some(leads.peek().is_some() && leads.all(|path| is_local(&path)))
}

/// Путь с настоящими папками вместо `%SystemRoot%`.
fn expanded(path: &[u16; LONGEST]) -> String {
    let text = |path: &[u16]| {
        let end = path.iter().position(|unit| *unit == 0);
        String::from_utf16_lossy(&path[..end.unwrap_or(path.len())])
    };
    let raw = text(path);
    if !raw.contains('%') {
        return raw;
    }
    let mut full = [0_u16; LONGEST];
    // SAFETY: строка живёт до конца вызова, длину буфера передаёт сама обёртка.
    let long = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(raw), Some(&mut full)) };
    // Не уместилось: такой путь ни на что не похож и дальше не пройдёт.
    let fits = (1..=LONGEST).contains(&(long as usize));
    if fits { text(&full) } else { "%".into() }
}

/// Полный путь на диске этого компьютера, а не на сетевом.
fn is_local(path: &str) -> bool {
    /// `DRIVE_REMOVABLE`, `DRIVE_FIXED`, `DRIVE_CDROM` и `DRIVE_RAMDISK`.
    const OWN: [u32; 4] = [2, 3, 5, 6];
    let [drive, b':', b'\\' | b'/', ..] = path.as_bytes() else {
        return false;
    };
    if !drive.is_ascii_alphabetic() {
        return false;
    }
    let root = HSTRING::from(format!("{}:\\", char::from(*drive)));
    // SAFETY: строка живёт до конца вызова; Windows отвечает по своей таблице дисков, в сеть не идёт.
    OWN.contains(&unsafe { GetDriveTypeW(&root) })
}

/// Картинка Windows, которую нужно вернуть.
struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: картинку отдали нам, и больше её никто не держит.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

impl Bitmap {
    fn read(&self) -> Option<Picture> {
        let mut about = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        // SAFETY: `about` живёт до конца вызова, и его настоящий размер передан.
        let told = unsafe { GetObjectW(self.0.into(), size, Some((&raw mut about).cast())) };
        let sides = [about.bmWidth, about.bmHeight].map(|side| usize::try_from(side).unwrap_or(0));
        let fits = sides.iter().all(|side| (1..=SIDE as usize).contains(side));
        // Без четвёртого байта у картинки нет прозрачности, и значок стоял бы в чёрном квадрате.
        if told != size || about.bmBitsPixel != 32 || !fits {
            return None;
        }
        let mut head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: about.bmWidth,
                // Отрицательная высота: строки нужны сверху вниз.
                biHeight: -about.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![[0_u8; 4]; sides[0] * sides[1]];
        // SAFETY: в `pixels` ровно столько места, сколько просит `head`: четыре байта на точку.
        // Экран взят и отдан здесь же.
        let rows = unsafe {
            let screen = GetDC(None);
            let into = Some(pixels.as_mut_ptr().cast());
            let rows = GetDIBits(
                screen,
                self.0,
                0,
                about.bmHeight as u32,
                into,
                &raw mut head,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            rows
        };
        (rows == about.bmHeight).then(|| (sides, plain(pixels)))
    }
}

/// Windows пишет синий первым и цвет, уже умноженный на непрозрачность.
fn plain(mut pixels: Vec<[u8; 4]>) -> Vec<[u8; 4]> {
    // Бывает и не умноженный: тогда где-нибудь цвет ярче своей непрозрачности.
    let is_mixed = pixels
        .iter()
        .all(|[b, g, r, solid]| b.max(g).max(r) <= solid);
    for pixel in &mut pixels {
        let [blue, green, red, solid] = *pixel;
        let ink = |ink: u8| match solid {
            1.. if is_mixed => (u16::from(ink) * 255 / u16::from(solid)) as u8,
            _ => ink,
        };
        *pixel = [ink(red), ink(green), ink(blue), solid];
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::CreateDIBSection;

    /// Ярлык, каким его сделала бы любая программа.
    fn link(name: &str, target: &str, icon: &str) -> String {
        let path = std::env::temp_dir().join(name);
        let path = path.to_str().unwrap().to_owned();
        // SAFETY: COM поднят в тесте, строки живут до конца вызовов.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target)).unwrap();
            if !icon.is_empty() {
                link.SetIconLocation(&HSTRING::from(icon), 0).unwrap();
            }
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(&*path), true).unwrap();
        }
        path
    }

    /// Обращение к чужому серверу выдало бы ему пароль хозяина, поэтому в сеть не ведёт ничто: ни
    /// сам адрес, ни цель ярлыка, ни место его значка.
    #[test]
    fn nothing_leads_to_another_computer() {
        let _com = Com::start();
        let own = r"C:\windows\system32\notepad.exe";
        let far = r"\\server\share\app.exe";
        assert!(is_near(own) && is_near(r"shell:AppsFolder\Some.App_abc!App"));
        for address in [
            far,
            "//server/share/app.lnk",
            r"\\?\UNC\server\share\app.exe",
            r"\\?\C:\app.exe",
            "app.exe",
            "",
            r"shell:AppsFolder\Chrome",
            r"shell:AppsFolder\..\\server\share!App",
            r"C:\нет такого.lnk",
        ] {
            assert!(!is_near(address), "{address}");
        }
        assert!(is_near(&link("alfred-own.lnk", own, "")));
        assert!(is_near(&link(
            "alfred-var.lnk",
            own,
            r"%SystemRoot%\system32\shell32.dll"
        )));
        assert!(!is_near(&link("alfred-far.lnk", far, "")));
        assert!(!is_near(&link(
            "alfred-icon.lnk",
            own,
            r"\\server\share\app.ico"
        )));
    }

    /// Картинка Windows лежит снизу вверх, синим вперёд и уже умножена на непрозрачность.
    #[test]
    fn a_bitmap_is_read_from_the_top_with_its_own_colours() {
        let head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 2,
                biHeight: 2,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: в картинке ровно четыре точки, и записаны они до того, как её прочли.
        let bitmap = unsafe {
            let made = CreateDIBSection(
                None,
                &raw const head,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            );
            bits.cast::<[[u8; 4]; 4]>().write([
                [0, 0, 200, 255],
                [0; 4],
                [100, 0, 0, 128],
                [0, 255, 0, 255],
            ]);
            Bitmap(made.unwrap())
        };
        let (size, pixels) = bitmap.read().unwrap();
        assert_eq!(size, [2, 2]);
        assert_eq!(
            pixels,
            [[0, 0, 199, 128], [0, 255, 0, 255], [200, 0, 0, 255], [0; 4]]
        );
    }
}
