//! Программы без ярлыка: инструменты самой Windows, те, что записаны в реестре как запускаемые
//! по имени (`App Paths`, как в окне «Выполнить»), и соседи программ из «Пуска» по папке: ярлык
//! бывает один на весь набор, а Calc, Draw и Math лежат рядом сами по себе.
//!
//! В папке Windows сотни служебных exe. Для человека сделана та программа, у которой есть своё
//! окно (графическая подсистема) и свой значок. Берутся только они. Не берутся программы, которые
//! просят права администратора, установщики и общие процессы: их запуск сам по себе что-то меняет
//! или ничего не показывает.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::names::is_noise;
use super::{AppEntry, Launch};

/// Заголовок программы (и оглавление её ресурсов) помещается сюда с запасом.
const HEAD_BYTES: usize = 4096;
/// Длиннее описание программы не бывает, больше описаний тоже.
const NOTE_BYTES: usize = 64 * 1024;
const NOTES: usize = 8;
/// Графическая подсистема в заголовке программы.
const GUI: u16 = 2;
/// Номера ресурсов: «группа значков» и описание программы для Windows.
const ICON_GROUP: u32 = 14;
const MANIFEST: u32 = 24;
/// Пометки в описании программы, по которым Windows повышает ей права.
const ELEVATED: [&[u8]; 3] = [b"requireAdministrator", b"highestAvailable", b"autoElevate"];
/// Части имени установщиков (они меняют систему уже запуском) и служебных помощников.
const INSTALLERS: [&str; 7] = [
    "setup", "instal", "updat", "remove", "unins", "crash", "helper",
];
/// В папке больше программ, чем бывает в одном наборе: это склад утилит, его не перебираем.
const MAX_NEIGHBOURS: usize = 64;

/// Графические части самой Windows: вход, выключение, сброс, ключи шифрования и лицензия. По просьбе
/// «открой» их не запускают, даже если имя названо точно. Сверяются целиком.
const SERVICE: [&str; 14] = [
    "changepk",
    "credwiz",
    "dpapimig",
    "lockapphost",
    "logonui",
    "mdsched",
    "rekeywiz",
    "rstrui",
    "slidetoshutdown",
    "slui",
    "systemreset",
    "userinit",
    "wininit",
    "winlogon",
];

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn offset(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32_at(b, at)?).ok()
}

/// Начало необязательного заголовка; `None`, если это не программа Windows.
fn optional_header(b: &[u8]) -> Option<usize> {
    let pe = offset(b, 0x3C)?;
    (b.get(pe..pe.checked_add(4)?)? == b"PE\0\0").then_some(pe + 24)
}

/// Программа с окнами, а не консольная.
fn has_windows(b: &[u8]) -> bool {
    optional_header(b).and_then(|h| u16_at(b, h + 68)) == Some(GUI)
}

/// Ресурсы программы: где в файле лежит их оглавление и какому адресу в памяти оно отвечает.
#[derive(Clone, Copy)]
struct Resources {
    at: usize,
    rva: usize,
}

fn resources(b: &[u8]) -> Option<Resources> {
    let head = optional_header(b)?;
    let dirs = head + if u16_at(b, head)? == 0x20B { 112 } else { 96 };
    let rva = offset(b, dirs + 16).filter(|rva| *rva != 0)?;
    let table = head + usize::from(u16_at(b, head - 4)?);
    (0..usize::from(u16_at(b, head - 18)?))
        .map(|i| table + i * 40)
        .find_map(|s| {
            let (start, size, raw) = (offset(b, s + 12)?, offset(b, s + 16)?, offset(b, s + 20)?);
            let skip = rva.checked_sub(start).filter(|d| *d < size)?;
            Some(Resources {
                at: raw.checked_add(skip)?,
                rva,
            })
        })
}

/// Строки оглавления `list`: номер (или место имени) и куда ведёт.
fn rows(list: &[u8]) -> impl Iterator<Item = (u32, usize)> {
    let count = [12, 14].map(|at| usize::from(u16_at(list, at).unwrap_or(0)));
    (0..count[0] + count[1]).map_while(|i| {
        let to = offset(list, 20 + i * 8)?;
        Some((u32_at(list, 16 + i * 8)?, to & 0x7FFF_FFFF))
    })
}

/// Кусок файла: до `len` байт с места `at`.
fn part(file: &mut (impl Read + Seek), at: usize, len: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at.try_into().ok()?)).ok()?;
    let mut out = Vec::new();
    let mut piece = file.by_ref().take(len.try_into().ok()?);
    piece.read_to_end(&mut out).ok()?;
    Some(out)
}

/// Описание программы для Windows: в нём сказано, нужны ли ей права администратора. Описаний
/// бывает несколько (номера и языки), собираются все.
fn manifest(file: &mut (impl Read + Seek), res: Resources, first: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let Some((_, ids)) = rows(first).find(|(kind, _)| *kind == MANIFEST) else {
        return Some(out);
    };
    for (_, langs) in rows(&part(file, res.at.checked_add(ids)?, HEAD_BYTES)?).take(NOTES) {
        for (_, note) in rows(&part(file, res.at.checked_add(langs)?, HEAD_BYTES)?).take(NOTES) {
            let place = part(file, res.at.checked_add(note)?, 8)?;
            let at = offset(&place, 0)?.checked_sub(res.rva)?;
            let len = offset(&place, 4)?.min(NOTE_BYTES);
            out.extend(part(file, res.at.checked_add(at)?, len)?);
        }
    }
    Some(out)
}

/// Программа сделана для человека и запускается без прав администратора. `icon_beside`: значок
/// лежит в отдельном файле ресурсов Windows. Файл целиком не читается: программы бывают по сотне
/// мегабайт, а нужны заголовок, оглавление ресурсов и описание.
pub(super) fn for_people(file: &mut (impl Read + Seek), icon_beside: bool) -> Option<bool> {
    let head = part(file, 0, HEAD_BYTES)?;
    if !has_windows(&head) {
        return Some(false);
    }
    let res = resources(&head)?;
    let first = part(file, res.at, HEAD_BYTES)?;
    if !icon_beside && !rows(&first).any(|(kind, _)| kind == ICON_GROUP) {
        return Some(false);
    }
    let note = manifest(file, res, &first)?;
    Some(
        !ELEVATED
            .iter()
            .any(|mark| note.windows(mark.len()).any(|w| w == *mark)),
    )
}

/// Программы `files`, сделанные для человека. `about` даёт имена, которыми программа называет
/// себя сама; `skip` отбрасывает exe, которые известны и так.
pub(super) fn collect(
    files: Vec<PathBuf>,
    icons: Option<&Path>,
    skip: impl Fn(&str) -> bool,
    about: impl Fn(&Path) -> Vec<Box<str>>,
) -> Vec<AppEntry> {
    let mut out: Vec<AppEntry> = Vec::new();
    for path in files {
        let Some(exe) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let exe = exe.to_lowercase();
        let Some(stem) = exe.strip_suffix(".exe") else {
            continue;
        };
        if is_noise(stem)
            || SERVICE.contains(&stem)
            || INSTALLERS.iter().any(|w| stem.contains(w))
            || skip(&exe)
            || out.iter().any(|e| *e.name == *stem)
        {
            continue;
        }
        let beside = icons.is_some_and(|dir| dir.join(format!("{exe}.mun")).is_file());
        let ours = File::open(&path).is_ok_and(|mut f| for_people(&mut f, beside) == Some(true));
        if !ours {
            continue;
        }
        out.push(AppEntry {
            name: stem.into(),
            exe_hint: Some(exe.as_str().into()),
            also: about(&path),
            launch: Launch::Program(path),
            side: false,
        });
    }
    out
}

/// Все exe прямо в папке `dir`.
pub(super) fn programs_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(items) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = items
        .flatten()
        .map(|i| i.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .collect();
    out.sort();
    out
}

/// Программы из папок, куда ведут ярлыки (`targets`, полные пути их целей). Общие папки
/// (Windows, рабочий стол, загрузки) наборами не считаются.
#[cfg(any(windows, test))]
pub(super) fn neighbours(targets: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    targets
        .into_iter()
        .filter(|t| t.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .filter(|t| {
            t.to_str()
                .is_some_and(|t| !crate::background::shared_folder(t))
        })
        .filter_map(|t| t.parent().map(Path::to_path_buf))
        .filter(|dir| seen.insert(dir.to_string_lossy().to_lowercase()))
        .map(|dir| programs_in(&dir))
        .filter(|files| files.len() <= MAX_NEIGHBOURS)
        .flatten()
        .collect()
}

/// Инструменты Windows, программы из `App Paths` и соседи тех, на кого ведут ярлыки `links`.
#[cfg(windows)]
pub(super) fn list_tools(links: &[&Path]) -> Vec<AppEntry> {
    let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut files = programs_in(&root.join("System32"));
    files.extend(programs_in(&root));
    // Сетевую папку ждать нельзя: она может быть недоступна.
    files.extend(
        crate::sys::program_facts::app_paths()
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && !crate::sys::drive::on_network(p)),
    );
    let reader = super::shell_link::LinkReader::new();
    let target = |link: &&Path| reader.as_ref()?.target_path(link.to_str()?);
    let targets = links.iter().filter_map(target).map(PathBuf::from);
    files.extend(neighbours(
        targets.filter(|p| !crate::sys::drive::on_network(p)),
    ));
    collect(
        files,
        Some(&root.join("SystemResources")),
        |exe| crate::apps::is_shared_host(exe) || crate::catalog::app_for_exe(exe).is_some(),
        |path| {
            path.to_str()
                .and_then(crate::sys::file_description)
                .unwrap_or_default()
                .into_iter()
                .map(String::into_boxed_str)
                .collect()
        },
    )
}

#[cfg(not(windows))]
pub(super) fn list_tools(_links: &[&Path]) -> Vec<AppEntry> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Наименьшая программа: заголовок и раздел ресурсов, где есть вид `resource` и описание
    /// (вид, номер, язык, сам текст), как их кладёт сборщик.
    fn program(subsystem: u16, resource: u32, note: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        let mut put = |at: usize, data: &[u8]| b[at..at + data.len()].copy_from_slice(data);
        put(0x3C, &0x80u32.to_le_bytes());
        put(0x80, b"PE\0\0");
        put(0x86, &1u16.to_le_bytes());
        put(0x94, &240u16.to_le_bytes());
        let head = 0x98;
        put(head, &0x20Bu16.to_le_bytes());
        put(head + 68, &subsystem.to_le_bytes());
        put(head + 128, &0x1000u32.to_le_bytes());
        let section = head + 240;
        put(section + 12, &0x1000u32.to_le_bytes());
        put(section + 16, &0x200u32.to_le_bytes());
        put(section + 20, &0x200u32.to_le_bytes());
        // Оглавления: виды, у описания номер, у номера язык; последним место и длина текста.
        let mut list = |at: usize, rows: &[(u32, u32)]| {
            let count = u16::try_from(rows.len()).unwrap_or_default();
            put(0x20E + at, &count.to_le_bytes());
            for (i, (id, to)) in rows.iter().enumerate() {
                put(0x210 + at + i * 8, &id.to_le_bytes());
                put(0x214 + at + i * 8, &to.to_le_bytes());
            }
        };
        list(0, &[(resource, 0x8000_0100), (MANIFEST, 0x8000_0020)]);
        list(0x20, &[(1, 0x8000_0040)]);
        list(0x40, &[(1033, 0x60)]);
        put(0x260, &0x1080u32.to_le_bytes());
        let len = u32::try_from(note.len()).unwrap_or_default();
        put(0x264, &len.to_le_bytes());
        put(0x280, note);
        b
    }

    fn offered(file: &[u8], icon_beside: bool) -> bool {
        for_people(&mut std::io::Cursor::new(file), icon_beside) == Some(true)
    }

    #[test]
    fn only_programs_made_for_people_are_offered() {
        assert!(offered(&program(GUI, ICON_GROUP, b"asInvoker"), false));
        // Значок в отдельном файле ресурсов Windows.
        assert!(offered(&program(GUI, 3, b"asInvoker"), true));
        // Служебная без значка, консольная, с правами администратора, не программа.
        assert!(!offered(&program(GUI, 3, b"asInvoker"), false));
        assert!(!offered(&program(3, ICON_GROUP, b"asInvoker"), false));
        for mark in ELEVATED {
            assert!(!offered(&program(GUI, ICON_GROUP, mark), false));
        }
        assert!(!offered(b"MZ", true));
    }

    #[test]
    fn installers_known_programs_and_repeats_are_skipped() {
        let dir = std::env::temp_dir().join(format!("alfred-tools-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        for name in [
            "lens",
            "cloudsetup",
            "calc",
            "userinit",
            "unins000",
            "crashpad",
        ] {
            let _ = fs::write(
                dir.join(format!("{name}.exe")),
                program(GUI, ICON_GROUP, b""),
            );
        }
        // Два ярлыка в одну папку: она просматривается один раз.
        let mut files = neighbours([
            dir.join("main.exe"),
            dir.join("other.exe"),
            dir.join("a.txt"),
        ]);
        assert_eq!(files.len(), 6);
        files.push(dir.join("LENS.EXE"));
        let got = collect(files, None, |e| e == "calc.exe", |_| vec!["Лупа".into()]);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(got.len(), 1);
        assert_eq!(&*got[0].name, "lens");
        assert_eq!(got[0].exe_hint.as_deref(), Some("lens.exe"));
    }
}
