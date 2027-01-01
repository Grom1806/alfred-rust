//! Где лежит слух: программа `gigastt` и папка моделей `GigaAM`. Чистая логика, любая ОС.

use std::path::{Path, PathBuf};
use std::{fs, io};

use alfred_ear::SpareFiles;

/// Папка слуха внутри папки данных: положенное сюда находится без флагов и переменных.
pub(crate) const HOME: &str = "hearing";
/// Папка второго слуха внутри папки слуха: файлы лежат там, значит он включён.
pub(crate) const SECOND: &str = "second";
const EXE: &str = if cfg!(windows) {
    "gigastt.exe"
} else {
    "gigastt"
};

/// Найти программу слуха и её модели. Названное хозяином сильнее папки по умолчанию.
/// Ошибка: одна строка, чего нет и куда это положить.
pub(crate) fn find(
    exe: Option<PathBuf>,
    models: Option<PathBuf>,
    data: Option<&Path>,
) -> Result<(PathBuf, PathBuf), String> {
    let home = data.map(|d| d.join(HOME));
    let place = |named: Option<PathBuf>, name: &str| {
        named
            .or_else(|| home.as_ref().map(|h| h.join(name)))
            .unwrap_or_else(|| name.into())
    };
    let (exe, models) = (place(exe, EXE), place(models, "models"));
    if !exe.is_file() {
        return Err(format!(
            "Не слышу: нет программы слуха. Положите gigastt сюда: {}",
            exe.display()
        ));
    }
    if !has_model(&models) {
        return Err(format!(
            "Не слышу: нет модели слуха. Положите файлы GigaAM (.onnx и словарь) сюда: {}",
            models.display()
        ));
    }
    Ok((exe, models))
}

/// Положить второй слух, приехавший со сборкой в папке `from`, в папку данных. `false`: со сборкой
/// его нет (или не весь) либо место уже занято. На место папка встаёт одним переименованием, и
/// оборванная установка половины не оставит: следующая начнёт заново.
pub(crate) fn bring_second(from: &Path, data: &Path) -> io::Result<bool> {
    let from = from.join(HOME).join(SECOND);
    let home = data.join(HOME);
    let to = home.join(SECOND);
    if SpareFiles::in_dir(&from).is_none() || to.try_exists()? {
        return Ok(false);
    }
    let part = home.join("second.part");
    if part.try_exists()? {
        fs::remove_dir_all(&part)?;
    }
    fs::create_dir_all(&part)?;
    for file in fs::read_dir(&from)? {
        let file = file?;
        if file.file_type()?.is_file() {
            fs::copy(file.path(), part.join(file.file_name()))?;
        }
    }
    fs::rename(&part, &to)?;
    Ok(true)
}

/// Без файлов модели сервер молча вышел бы: он запущен с запретом скачивать.
fn has_model(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|files| {
        files
            .flatten()
            .any(|f| f.path().extension().is_some_and(|e| e == "onnx"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hearing_is_found_in_its_folder_and_a_missing_part_is_named() {
        let data = std::env::temp_dir().join(format!("alf-hearing-{}", std::process::id()));
        let home = data.join(HOME);
        std::fs::create_dir_all(home.join("models")).unwrap();
        let why = || find(None, None, Some(&data)).unwrap_err();
        assert!(why().contains("нет программы слуха") && why().contains(EXE));
        std::fs::write(home.join(EXE), "").unwrap();
        assert!(why().contains("нет модели слуха"));
        std::fs::write(home.join("models/v3_rnnt_encoder_int8.onnx"), "").unwrap();
        let (exe, models) = find(None, None, Some(&data)).unwrap();
        assert_eq!((exe, models), (home.join(EXE), home.join("models")));
        // Названный, но неверный путь не подменяется молча.
        assert!(find(Some("/нет/gigastt".into()), None, Some(&data)).is_err());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_second_ear_is_put_in_place_once_and_whole() {
        let root = std::env::temp_dir().join(format!("alf-second-{}", std::process::id()));
        let (from, data) = (root.join("build"), root.join("data"));
        let (src, home) = (from.join(HOME).join(SECOND), data.join(HOME));
        assert!(!bring_second(&from, &data).unwrap());
        fs::create_dir_all(&src).unwrap();
        let runtime = if cfg!(windows) {
            "onnxruntime.dll"
        } else {
            "libonnxruntime.so"
        };
        for f in ["encoder.int8.onnx", "decoder.onnx", "joiner.onnx", runtime] {
            fs::write(src.join(f), f).unwrap();
        }
        // Приехало не всё: места не занимает.
        assert!(!bring_second(&from, &data).unwrap() && !home.exists());
        fs::write(src.join("tokens.txt"), "новое").unwrap();
        // Прошлая установка оборвалась посередине.
        fs::create_dir_all(home.join("second.part")).unwrap();
        fs::write(home.join("second.part/обрывок"), "").unwrap();
        assert!(bring_second(&from, &data).unwrap());
        let to = home.join(SECOND);
        assert!(SpareFiles::in_dir(&to).is_some() && !to.join("обрывок").exists());
        assert!(!home.join("second.part").exists());
        // Место занято: лежащее там не меняется.
        fs::write(to.join("tokens.txt"), "своё").unwrap();
        assert!(!bring_second(&from, &data).unwrap());
        assert_eq!(fs::read_to_string(to.join("tokens.txt")).unwrap(), "своё");
        let _ = fs::remove_dir_all(root);
    }
}
