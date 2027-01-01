//! Что на экране и о чём просят: разбор файла `--think`.
//!
//! `@ программа | файл.exe | заголовок окна` начинает новый экран, `+ подпись`: кнопка на нём,
//! `| строка`: текст открытого документа или листа Блокнота, `? просьба`: что сказал хозяин. Для
//! браузера `= адрес`: что стоит в его строке, `> строка`: текст открытой страницы (без `>` страница
//! своего текста не отдаёт), `~ заголовок | адрес | текст`: ещё одна вкладка рядом. `* имя | текст`:
//! файл и что в нём написано; `* Загрузки\имя | текст` кладёт его в другую папку. `& имя | [части]`:
//! своё окно Альфреда, уже открытое, части как в строке `window`; хозяин сейчас в последнем из них.
//! `! xlsx`: для файлов этого вида в Windows не назначена программа, вместо них встаёт её вопрос.

/// Экран перед хозяином.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::bench) struct Scene {
    pub(in crate::bench) app: String,
    pub(super) exe: String,
    pub(super) title: String,
    pub(super) buttons: Vec<String>,
    /// Текст документа впереди.
    pub(in crate::bench) map: String,
    pub(super) address: String,
    pub(super) page: String,
    /// Соседние вкладки: заголовок, адрес, текст.
    pub(super) tabs: Vec<[String; 3]>,
    pub(super) files: Vec<(String, String)>,
    /// Свои окна Альфреда: имя и части.
    pub(super) panes: Vec<[String; 2]>,
    /// Виды файлов, которые Windows не знает чем открыть.
    pub(super) unopened: Vec<String>,
}

/// До `N` кусков между чертами, недостающие пустые.
fn cut<const N: usize>(rest: &str) -> [String; N] {
    let mut parts = rest.splitn(N, '|');
    std::array::from_fn(|_| parts.next().unwrap_or_default().trim().to_owned())
}

/// Просьбы файла, каждая со своим экраном.
pub(in crate::bench) fn read(text: &str) -> Vec<(Scene, String)> {
    let mut scene = Scene::default();
    let mut asked = Vec::new();
    for line in text.lines() {
        let Some((mark, rest)) = line.split_at_checked(1) else {
            continue;
        };
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        match mark {
            "@" => {
                let [app, exe, title] = cut(rest);
                scene = Scene {
                    app,
                    exe,
                    title,
                    ..Scene::default()
                };
            }
            "+" => scene.buttons.push(rest.to_owned()),
            "|" => {
                scene.map.push_str(rest);
                scene.map.push('\n');
            }
            "=" => rest.trim().clone_into(&mut scene.address),
            "~" => scene.tabs.push(cut(rest)),
            "&" => scene.panes.push(cut(rest)),
            "!" => scene.unopened.push(rest.trim().to_lowercase()),
            "*" => {
                let [name, text] = cut(rest);
                scene.files.push((name, text));
            }
            ">" => {
                scene.page.push_str(rest);
                scene.page.push('\n');
            }
            "?" => asked.push((scene.clone(), rest.to_owned())),
            _ => {}
        }
    }
    asked
}
