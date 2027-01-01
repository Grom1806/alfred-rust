//! «Материя»: лицо Альфреда и проба его вида.
//!
//! ```text
//! alfred-matter --live                лицо: показывать то, что Альфред пишет во ввод, см. live
//! alfred-matter --live --screen 1     всегда на этом экране, а не там, где сейчас работают
//! alfred-matter --show лиса.show      то же лицо играет записанный показ, см. scenes/shows
//!
//! alfred-matter --panes               окна: плеер и другие, см. alfred-panes; строки идут во ввод
//!   --data папка          где окна помнят своё; без неё папка данных Альфреда
//!   --home папка          где разделы «Нашиды», «Коран», «Лекции»; без неё папка Alfred хозяина
//!
//! alfred-matter                       проба: показ на втором экране
//! alfred-matter --screen 0            на главном: только по слову хозяина
//! alfred-matter --script сцена.json   своя сцена; scenes/dict.json показывает весь словарь дел
//!
//! Для всех:
//!   --dots 50000          другое число точек
//!   --window 1280x800     обычное окно вместо прозрачного слоя
//!   --shots папка         складывать кадры картинками
//!   --report замер.json   записать замеры
//! ```
//!
//! Чем кончилось, говорит код выхода:
//! - 0: показ окончен или ввод закрыт;
//! - 1: ошибка в словах запуска или в файле;
//! - 3: проба не уложилась в срок;
//! - 4: отказала видеокарта, и вторая попытка не помогла;
//! - 5: Windows принимает материю за игру; 6: слой закрыл бы мышь. Запускать снова незачем: будет
//!   то же самое.
//!
//! Остановить пробу раньше срока: правый щелчок по фигуре или Ctrl+C там, откуда запущено.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match start::run(std::env::args().skip(1)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("Материя: {why}");
            std::process::ExitCode::from(why.code())
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Материя рисует поверх экрана Windows, на этой системе показывать нечего.");
}

#[cfg(windows)]
mod start {
    use std::fmt::Display;
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::str::FromStr;
    use std::time::Duration;

    use alfred_matter::live::{LiveOptions, Reel, Reply, live};
    use alfred_matter::scene::{SceneError, ready_figures, script_from_json};
    use alfred_matter::{Options, Report, ShowError, play};
    use alfred_panes::host;

    const TOUR: &str = include_str!("../scenes/tour.json");

    /// Точек меньше не хватит на лицо, больше не нужно ни одной фигуре.
    const FEWEST: usize = 5_000;
    const MOST: usize = 400_000;
    /// Что бы ни случилось, проба не останется на экране хозяина дольше.
    const LONGEST: Duration = Duration::from_mins(5);

    #[derive(Debug, thiserror::Error)]
    pub(super) enum StartError {
        #[error("не понимаю «{0}»")]
        Unknown(String),
        #[error("после {0} нужно значение")]
        Missing(String),
        #[error("{path}: {source}")]
        File {
            path: String,
            source: std::io::Error,
        },
        #[error(transparent)]
        Scene(#[from] SceneError),
        #[error(transparent)]
        Show(#[from] ShowError),
        #[error("окна: {0}")]
        Panes(#[from] host::RunError),
        #[error("не нашёл папку {0}, назовите её через --data и --home")]
        Home(&'static str),
        #[error("замер не записался: {0}")]
        Report(#[from] serde_json::Error),
    }

    impl StartError {
        pub(super) fn code(&self) -> u8 {
            match self {
                Self::Show(ShowError::System(_)) | Self::Panes(_) => 4,
                Self::Show(ShowError::TakenForGame) => 5,
                Self::Show(ShowError::Blocking) => 6,
                _ => 1,
            }
        }
    }

    #[derive(Default)]
    struct Asked {
        live: bool,
        panes: bool,
        data: Option<PathBuf>,
        home: Option<PathBuf>,
        show: Option<PathBuf>,
        script: Option<PathBuf>,
        report: Option<PathBuf>,
        dots: usize,
        screen: Option<usize>,
        window: Option<[u32; 2]>,
        shots: Option<PathBuf>,
    }

    pub(super) fn run(words: impl Iterator<Item = String>) -> Result<(), StartError> {
        let asked = read(words)?;
        if let Some(folder) = &asked.shots {
            std::fs::create_dir_all(folder).map_err(|why| at(folder.display(), why))?;
        }
        if asked.panes {
            let own = |name, inside: &str| {
                let from = std::env::var_os(name).ok_or(StartError::Home(name))?;
                Ok::<_, StartError>(PathBuf::from(from).join(inside))
            };
            return Ok(host::run(host::Options {
                data: asked
                    .data
                    .map_or_else(|| own("LOCALAPPDATA", "alfred"), Ok)?,
                home: asked
                    .home
                    .map_or_else(|| own("USERPROFILE", "Alfred"), Ok)?,
                shots: asked.shots,
            })?);
        }
        if asked.live || asked.show.is_some() {
            let options = LiveOptions {
                figures: ready_figures()?,
                dots: asked.dots,
                screen: asked.screen,
                window: asked.window,
                shots: asked.shots,
            };
            let report = match &asked.show {
                Some(path) => live(&options, Reel::new(&text(path)?), &answer)?,
                None => live(&options, std::io::stdin(), &answer)?,
            };
            return asked.report.map_or(Ok(()), |path| write(&path, &report));
        }
        let script = match &asked.script {
            Some(path) => text(path)?,
            None => TOUR.to_owned(),
        };
        let steps = script_from_json(&script, &ready_figures()?)?;
        // Дольше срока идут только снимки в обычном окне: они никого не закрывают.
        if asked.shots.is_none() || asked.window.is_none() {
            leave_in_time();
        }
        let report = play(Options {
            steps,
            dots: asked.dots,
            screen: asked.screen,
            window: asked.window,
            shots: asked.shots,
        })?;
        if let Some(path) = &asked.report {
            return write(path, &report);
        }
        eprintln!("{}", serde_json::to_string_pretty(&report)?);
        Ok(())
    }

    /// Ответить Альфреду строкой вывода. Слушать может быть уже некому, и это не повод падать.
    fn answer(reply: Reply) {
        if let Ok(line) = serde_json::to_string(&reply) {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        }
    }

    fn text(path: &Path) -> Result<String, StartError> {
        std::fs::read_to_string(path).map_err(|why| at(path.display(), why))
    }

    fn write(path: &Path, report: &Report) -> Result<(), StartError> {
        let text = serde_json::to_string_pretty(report)?;
        std::fs::write(path, text).map_err(|why| at(path.display(), why))
    }

    fn leave_in_time() {
        std::thread::spawn(|| {
            std::thread::sleep(LONGEST);
            eprintln!("Материя: не уложилась в срок, ухожу");
            std::process::exit(3);
        });
    }

    fn at(path: impl Display, source: std::io::Error) -> StartError {
        StartError::File {
            path: path.to_string(),
            source,
        }
    }

    fn read(mut words: impl Iterator<Item = String>) -> Result<Asked, StartError> {
        let mut asked = Asked {
            dots: 88_000,
            ..Asked::default()
        };
        while let Some(word) = words.next() {
            let mut value = || {
                words
                    .next()
                    .ok_or_else(|| StartError::Missing(word.clone()))
            };
            match word.as_str() {
                "--live" => asked.live = true,
                "--panes" => asked.panes = true,
                "--data" => asked.data = Some(value()?.into()),
                "--home" => asked.home = Some(value()?.into()),
                "--show" => asked.show = Some(value()?.into()),
                // Ключ первой версии: слой и так виден в снимках и при показе экрана.
                "--seen" => {}
                "--script" => asked.script = Some(value()?.into()),
                "--report" => asked.report = Some(value()?.into()),
                "--shots" => asked.shots = Some(value()?.into()),
                "--screen" => asked.screen = Some(number(&value()?)?),
                "--dots" => asked.dots = number::<usize>(&value()?)?.clamp(FEWEST, MOST),
                "--window" => {
                    let size = value()?;
                    let Some((wide, high)) = size.split_once('x') else {
                        return Err(StartError::Unknown(size));
                    };
                    let pixels = |text: &str| number::<u32>(text).map(|v| v.clamp(200, 8000));
                    asked.window = Some([pixels(wide)?, pixels(high)?]);
                }
                _ => return Err(StartError::Unknown(word)),
            }
        }
        Ok(asked)
    }

    fn number<T: FromStr>(text: &str) -> Result<T, StartError> {
        text.parse()
            .map_err(|_| StartError::Unknown(text.to_owned()))
    }
}
