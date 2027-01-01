//! Освоение сайта целиком: обход (чтение) → на своей учебной площадке тренировка форм → книга.
//! Один вход для любой платформы: ничего не знает о том, что за сайт.

use alfred_lessons::practice::{Budget as Trials, Learned, practice};
use alfred_lessons::{Book, Key, Level};
use alfred_web::Browser;

use crate::drill::{FormDrill, teachable};
use crate::explore::{Budget, Refusal, Watch, explore_with};
use crate::guard::{Guard, Reach};
use crate::platform::Platforms;
use crate::recipe::Way;
use crate::site::{Note, Site, SiteBook};

/// Умение «заполнить и сохранить форму».
pub const FORM_SKILL: &str = "form.create";
/// Имя умения для страницы: одно умение на каждую форму сайта, чтобы граница одной не стирала
/// освоенное на другой.
#[must_use]
pub fn skill_for(note: &Note) -> String {
    format!("{FORM_SKILL}:{}", note.key)
}

/// Сколько форм учим за один заход.
const MAX_FORMS: usize = 3;
/// Оценка, с которой умение считается освоенным.
const GOAL: f32 = 95.0;

/// Итог по одной странице.
#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    /// Путь страницы.
    pub href: Box<str>,
    /// Чему научились.
    pub learned: Learned,
}

/// Итог захода на сайт.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Карта сайта.
    pub site: Site,
    /// Уроки (пусто, если сайт только читали).
    pub lessons: Vec<Lesson>,
}

/// Имя «программы» для книги мастерства: платформа, а для незнакомой сайт.
#[must_use]
pub fn app_name(site: &Site) -> String {
    format!("web:{}", site.platform.as_deref().unwrap_or(&site.host))
}

/// Обойти сайт, запомнить карту и (на своей площадке) потренировать формы.
///
/// # Errors
/// Охрана не пустила, браузер не открыл страницу или это вход в учётную запись.
pub fn learn_site<B: Browser + ?Sized>(
    b: &mut B,
    start: &str,
    guard: &Guard,
    plats: &Platforms,
    sites: &mut SiteBook,
    book: &mut Book,
    watch: &Watch<'_>,
) -> Result<Report, Refusal> {
    let site = explore_with(b, start, guard, plats, Budget::default(), watch)?;
    // «Стоп»: неполную карту прежней полной не подменяем.
    if (watch.stop)() {
        return Err(Refusal::Stopped);
    }
    let _ = sites.put(site.clone());
    let mut lessons = Vec::new();
    if guard.reach(start) == Reach::Practice {
        let origin = origin_of(start);
        let ways = ordered_ways(book, &app_name(&site));
        let strings: Vec<String> = ways.iter().map(ToString::to_string).collect();
        for note in site.pages.iter().filter(|n| teachable(n)).take(MAX_FORMS) {
            let key = Key {
                app: app_name(&site),
                skill: skill_for(note),
            };
            if !book.open_question(&key, &site.version) {
                continue;
            }
            let mut drill = FormDrill::new(b, plats, &site, note, origin, watch.stop);
            let learned = practice(&mut drill, &ways, GOAL, Trials::default());
            let _ = book.learn(key, &site.version, &strings, learned);
            if let Learned::Best { way, trial } = learned {
                // Лучший способ сайта виден и другим сайтам: с него они начнут свои пробы.
                let general = Key {
                    app: app_name(&site),
                    skill: FORM_SKILL.into(),
                };
                let _ = book.learn(
                    general,
                    &site.version,
                    &strings,
                    Learned::Best { way, trial },
                );
            }
            lessons.push(Lesson {
                href: note.href.clone(),
                learned,
            });
            if matches!(learned, Learned::Stopped) {
                break;
            }
        }
    }
    Ok(Report { site, lessons })
}

/// Сколько форм сайта освоено по книге, вместе с выученными в прошлые заходы.
#[must_use]
pub fn mastered(book: &Book, site: &Site) -> usize {
    let known = |note: &Note| {
        let key = Key {
            app: app_name(site),
            skill: skill_for(note),
        };
        book.get(&key, &site.version)
            .is_some_and(|r| r.level == Level::Mastered)
    };
    site.pages
        .iter()
        .filter(|n| teachable(n) && known(n))
        .count()
}

/// Лучший известный способ для страницы: выученный на этом сайте, затем на других сайтах,
/// иначе первый из общих. Ничего не пробует, только читает книгу.
#[must_use]
pub fn best_way(book: &Book, site: &Site, note: &Note) -> Way {
    let own = Key {
        app: app_name(site),
        skill: skill_for(note),
    };
    book.get(&own, &site.version)
        .and_then(|r| Way::parse(&r.way))
        .or_else(|| ordered_ways(book, &app_name(site)).into_iter().next())
        .unwrap_or_else(|| Way::all().remove(0))
}

/// Способы в порядке проб: сперва те, что хорошо шли на других сайтах (по книге), затем остальные.
fn ordered_ways(book: &Book, app: &str) -> Vec<Way> {
    let mut ways: Vec<Way> = book
        .elsewhere(FORM_SKILL, app)
        .into_iter()
        .filter_map(Way::parse)
        .collect();
    ways.dedup();
    for w in Way::all() {
        if !ways.contains(&w) {
            ways.push(w);
        }
    }
    ways
}

fn origin_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    &url[..url.len() - rest.len() + end]
}
