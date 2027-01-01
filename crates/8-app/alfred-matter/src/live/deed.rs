//! Дела: чем показать то, что Альфред делает прямо сейчас.
//!
//! Мозга здесь нет: руки и так знают, что делают, и платить за рассказ о том же незачем. Сцены
//! написаны заранее тем же языком, каким мозг рисует объяснения, а имена, время и числа в них
//! настоящие, их присылает Альфред. Новая сцена это несколько строк в `deeds.txt`, код менять не
//! надо.

use std::sync::Arc;

use super::play::Cue;
use crate::script::cut;
use crate::shape::Relief;

/// Все сцены.
const SCENES: &str = include_str!("deeds.txt");

/// Длиннее имя под картинкой не прочесть, и нужнее в нём конец: там вид файла.
const NAME: usize = 34;
/// Длиннее крупная надпись в угол не войдёт.
const BIG: usize = 14;

/// Дело с настоящими именами.
#[derive(Clone, Debug, Default)]
pub(super) struct Work {
    /// Какое: имя сцены.
    pub(super) what: Box<str>,
    /// Имена по порядку: файл и папка, кнопка, запрос.
    pub(super) names: Vec<Box<str>>,
    /// Главное число: время, громкость, сколько нашлось.
    pub(super) big: Box<str>,
    /// Значок программы, о которой речь, если он нашёлся.
    pub(super) icon: Option<Arc<Relief>>,
    /// Сцена, которой дело продолжает стоящую картину; обычно сцена зовётся как само дело.
    pub(super) onward: Option<&'static str>,
    /// Первые имена таких же дел, которые в этой сцене уже были, см. [`Self::gathers`].
    pub(super) before: Vec<Box<str>>,
}

/// Одно ли это дело. Значок ничего не решает: он мог опоздать к первой просьбе и найтись ко второй.
impl PartialEq for Work {
    fn eq(&self, other: &Self) -> bool {
        self.what == other.what && self.names == other.names && self.big == other.big
    }
}

/// Часть сцены.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// Дело началось.
    Begins,
    /// То же дело ещё раз подряд: кнопка за кнопкой.
    Again,
    /// Вышло.
    Done,
    /// Не вышло.
    Fails,
}

impl Act {
    fn named(word: &str) -> Option<Self> {
        Some(match word {
            "again" => Self::Again,
            "done" => Self::Done,
            "fail" => Self::Fails,
            _ => return None,
        })
    }
}

impl Work {
    /// Строки этой части сцены. У частых дел сцен несколько, `turn` выбирает одну из них. `None`:
    /// такой сцены или такой части в ней нет. Неудача есть у каждой.
    pub(super) fn act(&self, act: Act, turn: usize) -> Option<Vec<Cue>> {
        let own: Vec<&str> = scenes(self.onward.unwrap_or(&self.what)).collect();
        let scene = own.get(turn.checked_rem(own.len())?)?;
        let (mut now, mut is_there) = (Act::Begins, act == Act::Begins);
        let icon = self.icon.clone().filter(|_| act == Act::Begins);
        let mut cues: Vec<Cue> = icon.into_iter().map(Cue::Hang).collect();
        // Неудача стоит последней и бывает редко: ради неё тень не убираем.
        let goes = scene.split("\nfail\n").next().unwrap_or_default();
        let goes = goes.lines().filter_map(|line| sent(self.wanted(line)?));
        let goes: Vec<&str> = goes.collect();
        for line in scene.lines().filter(is_said) {
            if let Some(next) = Act::named(line) {
                now = next;
                is_there |= now == act;
            } else if now == act
                && !line.starts_with("next ")
                && let Some(line) = self.wanted(line)
            {
                let shared = line.strip_prefix("with ").and_then(shared);
                let lines = shared.unwrap_or(line).lines().filter(is_said);
                for line in lines.filter_map(|line| self.fill(line)) {
                    let will_leave = act == Act::Begins
                        && placed(&line).is_some_and(|thing| goes.contains(&thing));
                    cues.push(Cue::Line(line.into()));
                    if will_leave {
                        cues.push(Cue::Line("roams".into()));
                    }
                }
            }
        }
        if !is_there && act == Act::Fails {
            // Своих слов о неудаче у сцены нет, а стоять, как будто всё вышло, она не должна.
            is_there = true;
            let line = format!("go {} 0 -10 0 0 0 16", self.first(scene)?);
            cues.push(Cue::Line(line.into()));
        }
        // Пустая фраза кончает последнюю вещь: без неё показ ждал бы продолжения.
        let (text, seconds) = (Box::default(), None);
        cues.push(Cue::Phrase { text, seconds });
        is_there.then_some(cues)
    }

    /// Что назвала сцена к началу следующего такого же дела `next`. Четыре напоминания подряд это
    /// одна картинка, и на ней все четыре дня; но час у них над картиной один, и с другим часом
    /// список начинается заново.
    pub(super) fn gathers(&self, next: &Self) -> Vec<Box<str>> {
        if self.big != next.big {
            return Vec::new();
        }
        self.before
            .iter()
            .chain(self.names.first())
            .cloned()
            .collect()
    }

    /// Имя вещи, с которой сцена начинается: она на картинке главная.
    fn first<'a>(&self, scene: &'a str) -> Option<&'a str> {
        let mut lines = scene.lines().filter_map(|line| self.wanted(line));
        lines.find_map(placed)
    }

    /// Какая вещь прошлого дела остаётся и какой сценой это дело с ней продолжится. `None`: такой
    /// вещи на картине нет, и начинать надо с чистого места.
    pub(super) fn follows(
        &self,
        stands: impl Fn(&str) -> bool,
    ) -> Option<(&'static str, &'static str)> {
        let lines = scenes(&self.what).flat_map(str::lines);
        let mut next = lines.filter_map(|line| line.strip_prefix("next ")?.split_once(' '));
        next.find(|(thing, _)| stands(thing))
    }

    /// Строка без условий перед ней. `None`: условия не выполнены.
    fn wanted<'a>(&self, mut line: &'a str) -> Option<&'a str> {
        while let Some((mark @ ("?" | "!"), rest)) = line.split_at_checked(1) {
            let (name, then) = rest.split_once(' ')?;
            line = (self.hole(name).is_some() == (mark == "?")).then_some(then)?;
        }
        Some(line)
    }

    /// Поставить в строку настоящие имена. `None`: для неё не хватает имени.
    fn fill(&self, line: &str) -> Option<String> {
        let line = self.wanted(line)?;
        let mut full = String::with_capacity(line.len() + NAME);
        let mut rest = line;
        while let Some((before, hole)) = rest.split_once('{') {
            let (hole, after) = hole.split_once('}')?;
            full.push_str(before);
            full.push_str(&self.hole(hole)?);
            rest = after;
        }
        full.push_str(rest);
        Some(full)
    }

    fn hole(&self, hole: &str) -> Option<Box<str>> {
        let name = |number: &str| {
            let at = number.parse::<usize>().ok()?.checked_sub(1)?;
            self.names.get(at).filter(|name| !name.is_empty())
        };
        match hole {
            "big" => Some(cut(&self.big, BIG)).filter(|big| !big.is_empty()),
            "icon" => self.icon.as_ref().map(|_| "icon".into()),
            "all" => {
                let names = self.before.iter().chain(self.names.first());
                let names: Vec<&str> = names.map(|name| &**name).collect();
                Some(short(&joined(&names))).filter(|all| !all.is_empty())
            }
            "hour" => self.hands().map(|[hour, _]| hour.to_string().into()),
            "minute" => self.hands().map(|[_, minute]| minute.to_string().into()),
            _ => match hole.strip_prefix("thing") {
                Some(number) => name(number).map(|name| thing(name).into()),
                None => name(hole).map(|name| short(name)),
            },
        }
    }

    /// На сколько градусов повернуть стрелки часов, чтобы они показали время из главного числа.
    fn hands(&self) -> Option<[i32; 2]> {
        /// Так стрелки стоят у самой вещи: два часа ровно.
        const STANDS: i32 = 60;
        let (hour, minute) = self.big.split_once(':')?;
        let (hour, minute) = (hour.parse::<i32>().ok()?, minute.parse::<i32>().ok()?);
        ((0..24).contains(&hour) && (0..60).contains(&minute))
            .then(|| [STANDS - hour % 12 * 30 - minute / 2, -minute * 6])
    }
}

/// Сцены с этим именем: одно и то же дело не всегда выглядит одинаково.
fn scenes(name: &str) -> impl Iterator<Item = &'static str> {
    let all = SCENES.split("\nscene ").skip(1);
    all.filter_map(move |scene| {
        let (own, lines) = scene.split_once('\n')?;
        (own == name).then_some(lines)
    })
}

/// Имя вещи, которую ставит эта строка.
pub(super) fn placed(line: &str) -> Option<&str> {
    let thing = line.strip_prefix("use ");
    let own = thing.or_else(|| line.strip_prefix("part "))?;
    let named = own.split_once(" as ").map_or(own, |(_, name)| name);
    named.split(' ').next()
}

/// Имя вещи, которую эта строка сдвинет или уберёт. Чуть качнуть её это не сдвинуть.
fn sent(line: &str) -> Option<&str> {
    let mut words = line.split(' ');
    let kind = words.next()?;
    let thing = words.next()?;
    let is_far =
        |word: &str| word.starts_with('x') || word.parse().is_ok_and(|v: f32| v.abs() > 8.0);
    (kind == "drop" || kind == "go" && words.any(is_far)).then_some(thing)
}

/// Строка сцены, а не пояснение к ней.
fn is_said(line: &&str) -> bool {
    !line.is_empty() && !line.starts_with('#')
}

/// Строки сцены, из которой берут другие.
fn shared(name: &str) -> Option<&'static str> {
    scenes(name).next()
}

/// Имена одной строкой, как их говорят: «28 декабря, 4 и 11 января». Одинаковое звучит один раз.
fn joined(names: &[&str]) -> String {
    let mut once: Vec<&str> = Vec::with_capacity(names.len());
    for name in names {
        if !name.is_empty() && !once.contains(name) {
            once.push(name);
        }
    }
    let mut text = String::new();
    for (i, name) in once.iter().enumerate() {
        let next = once.get(i + 1).and_then(|next| next.rsplit_once(' '));
        let own = name.rsplit_once(' ').zip(next);
        let own = own.filter(|((_, month), (_, next))| month == next);
        text.push_str(match i {
            0 => "",
            _ if i + 1 == once.len() => " и ",
            _ => ", ",
        });
        text.push_str(own.map_or(name, |((day, _), _)| day));
    }
    text
}

/// Имя, которое помещается под картинкой. Из длинного выпадает середина.
fn short(name: &str) -> Box<str> {
    const TAIL: usize = 10;
    let long = name.chars().count();
    if long <= NAME {
        return cut(name, NAME);
    }
    let head: String = name.chars().take(NAME - TAIL - 1).collect();
    let tail: String = name.chars().skip(long - TAIL).collect();
    cut(&format!("{}…{}", head.trim_end(), tail.trim_start()), NAME)
}

/// Чем показать файл с таким именем.
fn thing(name: &str) -> &'static str {
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    match &*end.to_lowercase() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "bmp" | "svg" | "psd" | "raw" => "photo",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" => "clip",
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "opus" => "headphones",
        "xls" | "xlsx" | "csv" | "ods" => "grid",
        "ppt" | "pptx" | "odp" | "key" => "board",
        "epub" | "fb2" | "djvu" | "mobi" => "book",
        "zip" | "rar" | "7z" | "tar" | "gz" | "iso" => "box",
        "exe" | "msi" | "apk" | "appx" | "msix" => "gift",
        _ => "sheet",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{Script, Step};
    use crate::sketch::Things;

    fn work(what: &str, names: &[&str], big: &str) -> Work {
        Work {
            what: what.into(),
            names: names.iter().map(|name| (*name).into()).collect(),
            big: big.into(),
            ..Work::default()
        }
    }

    fn icon() -> Option<Arc<Relief>> {
        Relief::new([8, 8], &[[200, 40, 30, 255]; 64]).map(Arc::new)
    }

    fn text(deed: &Work, act: Act) -> Vec<Box<str>> {
        let line = |cue| match cue {
            Cue::Line(line) => Some(line),
            _ => None,
        };
        let cues = deed.act(act, 0).unwrap_or_default();
        cues.into_iter().filter_map(line).collect()
    }

    /// Вещь прошлого дела, с которой начинается сцена-продолжение.
    fn left_for(name: &str) -> Option<Cue> {
        let mut next = SCENES
            .lines()
            .filter_map(|line| line.strip_prefix("next ")?.split_once(' '));
        let (thing, _) = next.find(|(_, scene)| *scene == name)?;
        Some(Cue::Line(format!("use pane as {thing} 0 0 0 290 0").into()))
    }

    /// Напоминания подряд стоят на одной картинке, и листок называет все их дни.
    #[test]
    fn names_of_deeds_in_a_row_stand_together() {
        let days = [
            (vec!["завтра"], "завтра"),
            (vec!["7 января", "7 января"], "7 января"),
            (vec!["7 января", "10 января"], "7 и 10 января"),
            (
                vec!["28 декабря", "4 января", "11 января"],
                "28 декабря, 4 и 11 января",
            ),
        ];
        for (names, all) in days {
            assert_eq!(joined(&names), all);
        }
        let mut last = work("remind", &["10 января"], "18:00");
        last.before = vec!["7 января".into()];
        let label: Box<str> = "label page 7 и 10 января".into();
        assert!(text(&last, Act::Again).contains(&label));
    }

    /// Каждая строка каждой сцены что-то показывает, а не пропускается как непонятая.
    #[test]
    fn every_line_of_every_scene_is_understood() {
        let names = SCENES.split("\nscene ").skip(1);
        let names: Vec<&str> = names.filter_map(|scene| scene.lines().next()).collect();
        assert!(names.len() > 20);
        let mut things = Things::default();
        for (i, name) in names.iter().enumerate() {
            let turn = names[..i].iter().filter(|other| *other == name).count();
            let names = ["отчёт.docx", "Документы", "море.jpg", "4"];
            let all = [Act::Begins, Act::Again, Act::Done, Act::Fails];
            let known = [(1, None), (2, icon()), (names.len(), None)];
            for (act, (known, icon)) in all
                .into_iter()
                .flat_map(|act| known.clone().map(|known| (act, known)))
            {
                let mut deed = work(name, &names[..known], "15:30");
                deed.icon = icon;
                let mut script = Script::new("");
                let lines = |act| deed.act(act, turn).unwrap_or_default();
                // Итог говорит о вещах, которые поставило начало, а продолжение о той, что осталась.
                let mut before: Vec<Cue> = left_for(name).into_iter().collect();
                if act != Act::Begins {
                    before.extend(lines(Act::Begins));
                }
                let own = lines(act);
                let is_go = |cue: &Cue| matches!(cue, Cue::Line(line) if line.starts_with("go "));
                let is_seen = act != Act::Fails || own.iter().any(is_go);
                assert!(is_seen, "{name}: неудачи не видно");
                for (cue, is_own) in [(before, false), (own, true)]
                    .into_iter()
                    .flat_map(|(cues, is_own)| cues.into_iter().map(move |cue| (cue, is_own)))
                {
                    let line = match cue {
                        Cue::Line(line) => line,
                        Cue::Hang(icon) => {
                            things.hang(icon);
                            continue;
                        }
                        _ => continue,
                    };
                    let mut steps = script.line(&line, &mut things);
                    let word = line.split(' ').next().unwrap_or_default();
                    let is_step = !matches!(word, "move" | "from" | "then" | "more" | "roams");
                    if is_own && is_step {
                        steps.extend(script.end(&mut things));
                        assert!(!steps.is_empty(), "{name}: {line}");
                    }
                    assert!(!steps.iter().any(|step| matches!(step, Step::Say(_))));
                }
            }
        }
    }

    #[test]
    fn a_scene_shows_the_real_names_and_skips_what_is_missing() {
        let move_it = work("move", &["отчёт за декабрь.docx", "Документы"], "");
        let lines = text(&move_it, Act::Begins);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("отчёт за декабрь.docx"))
        );
        assert!(lines.iter().any(|line| line.contains("use sheet")));
        // Имён меньше, чем мест: лишних вещей и подписей нет, скобок на экране тоже.
        let found = text(&work("look", &["море.jpg"], ""), Act::Done);
        assert!(found.iter().any(|line| line.contains("use photo")));
        assert!(found.iter().all(|line| !line.contains(['{', '?'])));
        // Ничего не нашлось: то, чем искали, остаётся, и на экране не пусто.
        let nothing = text(&work("look", &[], "0"), Act::Done);
        assert!(!nothing.is_empty() && !nothing.iter().any(|line| line.starts_with("drop")));
        assert_eq!(work("танец", &[], "").act(Act::Begins, 0), None);
        assert_eq!(
            &*short("Очень длинное название отчёта за прошлый год.docx"),
            "Очень длинное название…й год.docx"
        );
        // Половина четвёртого: часовая между тремя и четырьмя, минутная внизу.
        assert_eq!(work("", &[], "15:30").hands(), Some([-45, -180]));
        assert_eq!(work("", &[], "25:00").hands(), None);
    }

    /// Значка нет: сцена та же, что была до него. Есть: он стоит вместо нарисованного окошка.
    #[test]
    fn a_program_without_an_icon_keeps_its_old_scene() {
        let mut open = work("app", &["Блокнот"], "");
        let old = [
            "draw открыть программу",
            "use pane 0 14 0 320 0",
            "from 0 -50 -150 -70 0 0",
            "then 0.9 0 0 0",
            "label pane Блокнот",
        ];
        let without = text(&open, Act::Begins);
        assert!(without.iter().map(|line| &**line).eq(old), "{without:?}");
        open.icon = icon();
        let own = text(&open, Act::Begins);
        assert!(own.iter().any(|line| line.starts_with("use icon as pane ")));
        assert!(!own.iter().any(|line| line.starts_with("use pane ")));
    }
}
