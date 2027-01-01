//! Потерянные шаги: что мозг велел, а Альфред не исполнил.
//!
//! Строка не разобралась, кнопки не нашлось, шагов вышло слишком много: мозг получает строку назад
//! с причиной и делает иначе. Если вместо этого он говорит «Готово» или берётся за другое, такое
//! дело не должно сойти за сделанное (23.12: «по центру» пропало, а хозяин услышал «сделал»).
//! Поэтому слова мозга ждут, пока дело не сверено с просьбой по картинке
//! ([`TurnEngine::final_check`]). Взгляд увидел просимое: пропажа была не нужна или её заменили.
//! Сверить нельзя, а после пропажи ничего не удалось: о ней говорится вслух.
//!
//! Итоговый взгляд ждут и слова о шагах, которых ещё никто не видел: он покажет и эти шаги, второй
//! снимок ради одних слов не нужен.

use std::borrow::Cow;
use std::fmt::Write as _;

use alfred_app_maps::may_name;
use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, NewFile, PdfOp, PlanKey, WebTabOp};
use alfred_exec::{Clock, IntentLog};
use alfred_fuzzy::same_word;
use alfred_intent::AppCatalog;
use alfred_plan::{app_for, is_command};

use super::Run;
use super::answer::asks;
use super::rounds::in_a_window;
use super::spoken::{admits, explains, misses, only_asks, only_ready, sentences};
use super::step::OPENING;
use super::verdict::UNVERIFIED;
use crate::{TurnEngine, reply};

/// Сколько раз мозг может переписать непонятные команды за одно дело.
const MAX_REWORDS: u8 = 3;
/// Сколько потерянных строк помнить и показывать взгляду.
const MAX_LOST: usize = 8;
/// Длина одной такой строки, знаков.
const LOST_CHARS: usize = 100;
/// С этого начинаются потерянные строки в тексте для итогового взгляда.
pub const LOST: &str = "Не исполнено:\n";
/// Строка с номером вместо имени взгляду ничего не говорит.
const SOME_STEP: &str = "один шаг";
/// Строки, которые только смотрят или подводят к делу: пропав, они сами ничего не отнимают. Память
/// тоже: «не помню» это уже ответ, а искать дальше мозг идёт в файлы. Пункт под обычным `type` чаще
/// слова мозга о сделанном, а не текст хозяина.
const MEANS: [&str; 8] = [
    "read", "look", "recall", "wait", "scroll", "expand", "collapse", UNTYPED,
];
/// Так разбор строк начинает пункт, который мозг написал под `type`, а напечатать его нельзя.
const UNTYPED: &str = "untyped";

/// Итог строки, которую не удалось разобрать.
const UNREAD: &str = "not executed: not a protocol line, write it again by the protocol";
/// `browse` без адреса: чаще всего мозгу нужен текст страницы, которая уже открыта (проба 25.12).
const NO_ADDRESS: &str = "not executed: `browse` needs an address or a known site; the text of the \
     page already open in front comes by `read`";
/// `write_file` без текста: «сохрани это в папку под именем …» (проба 25.12).
const NO_TEXT: &str = "not executed: no text after `|`; for the whole text open in front write \
     `| [open]`, else the text itself on the same line, `\\n` between its lines";
/// «Сохранить как» ни кнопкой, ни командой не нашлось: у того же дела есть своя строка (проба 25.12).
pub(super) const SAVE_AS: &str = "failed: there is no such control or command here; to save what is \
     open in front under a name, in one line: `write_file <name> > <folder> | [open]`; in a drawing \
     program: `key ctrl+s`";
/// После потерянного шага: сделанное уже сделано.
const ONLY_MISSING: &str = "steps marked done are done, do NOT write them again, \
     write only what is missing";
/// Итог строки, которая зовёт программу незнакомым именем. Настоящие имена стоят под шагами.
const NO_SUCH_APP: &str = "not executed: no program is found by this name; write the line again \
     with a name from the installed ones below; versions of one program: take the usual one (64-bit, \
     newest) yourself; different programs fit: ask the owner which; none: tell the owner it was \
     not found";
/// Итог клавиши, которой нет или которую не шлём никогда: у того же дела почти всегда есть кнопка.
const NO_SUCH_KEY: &str = "not executed: this key is unknown or never sent (closing, deleting for \
     good, Windows keys, Alt with a letter; saving and clipboard are `cmd`); press the button, \
     menu item or list on the screen that does the same, and only if the owner asked for that";
/// Итог щелчка правой кнопкой неизвестно где.
const NO_RIGHT_CLICK: &str = "not executed: a right click needs a name or a point: `right #12` or \
     `look image` and `right <x> <y> <what>`; the same is often in the menu or on the ribbon";
/// Итог клавиш из списка, которых для одной строки слишком много.
const MANY_KEYS: &str = "not executed: one line sends at most 20 presses, e.g. `key down 3`";
/// Итог пункта под `type`, где список не начат.
const NOT_TYPED: &str = "not typed: items under `type` go into the text only when its line ends \
     with `:`; if the owner needs this one there, write `type \\n<item>`, else leave it out";
/// Итог строки с незнакомой программой после `@`.
const NO_SUCH_PLACE: &str = "not executed: the name after @ is not a program here; \
     if the window in front is that program, write the line without @, else write it with a name \
     from the installed ones below, of versions of one program the usual one (64-bit, newest); \
     different programs fit: ask the owner which; none: tell the owner it was not found";
/// Сколько знаков настоящих названий получает мозг после незнакомого имени.
const NAMES_ROOM: usize = 1500;
/// Команды, после которых стоит одно имя программы.
const NAMES_AN_APP: [&str; 5] = ["open", "close", "minimize", "maximize", "focus"];
/// Итог шага с номером, которого на экране нет.
const OLD_NUMBER: &str = "not executed: the step before it changed the window and its numbers; \
     write this step again by the names below, and after `key enter`, `key escape` or an opened \
     dialog name the button in words, not by its number";
/// Так код говорит о шаге, итог которого не прочитать: «Напечатал, проверить не могу.».
const UNCHECKED: &str = "проверить не могу";
/// Итог слов, которые мозг сказал раньше времени.
const UNSAID: &str =
    "not said to the owner: the task is not finished yet, say the result when it is";

/// Неисполненные строки одного дела.
#[derive(Debug, Default)]
pub(super) struct Debts {
    /// Те, которым замены ещё не видно.
    lines: Vec<Box<str>>,
    /// Что пропало в этом ответе: мозг о том ещё не знал, и соседняя строка пропавшую не заменяет.
    fresh: Vec<Box<str>>,
    /// Строки таких ответов: повторённые кругом позже, они тоже не замена.
    beside: Vec<Box<str>>,
    /// Удалось шагов за дело и сколько их было к последней пропаже.
    done: usize,
    done_then: usize,
    /// О пропаже мозг прочитал: она была до этого круга.
    known: bool,
    /// Строки, которые мозг уже просили переписать: вторая такая же значит, что он не поймёт.
    reworded: Vec<Box<str>>,
    /// Сколько раз его об этом просили.
    rewords: u8,
    /// Сколько шагов удалось к последнему устаревшему номеру.
    renumbered: Option<usize>,
    /// В просьбе одно дело: всё, что мозг прочитал и сказал, было о нём.
    one: bool,
}

/// Слова мозга в этом ответе.
#[derive(Debug, Default)]
pub(super) struct Held {
    /// Ещё не сказанное: ждёт взгляда на сделанное.
    waiting: String,
    /// Ждут только взгляда, а не пропавшего шага: дело пойдёт дальше, и они прозвучат.
    for_look: bool,
    /// Сказаны до ответа руки: прозвучат, только если на этом дело и кончится.
    blind: bool,
    /// Он сам сказал, что вышло не всё.
    admitted: bool,
    /// Сколько его фраз хозяин в этом ответе уже услышал.
    said: u32,
}

impl Held {
    pub(super) fn add(&mut self, text: &str) {
        if !self.waiting.is_empty() {
            self.waiting.push(' ');
        }
        self.waiting.push_str(text);
    }

    pub(super) fn take(&mut self) -> Option<String> {
        self.for_look = false;
        self.blind = false;
        (!self.waiting.is_empty()).then(|| std::mem::take(&mut self.waiting))
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub(super) const fn for_look(&self) -> bool {
        self.for_look
    }

    /// Что вышло не всё, хозяин от мозга уже слышит.
    pub(super) const fn admitted(&self) -> bool {
        self.admitted
    }

    /// Хозяин уже слышал от мозга что-то в этом ответе.
    pub(super) const fn spoke(&self) -> bool {
        self.said > 0
    }
}

fn verb(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or_default()
}

fn short(line: &str) -> String {
    line.trim().chars().take(LOST_CHARS).collect()
}

/// Место названо номером или точкой, или строка не уместилась: что это был за шаг, по ней не
/// видно ни взгляду, ни следующей строке.
fn unnamed(line: &str) -> bool {
    line.contains('#') || ["click", "overlong"].contains(&verb(line))
}

/// Команда строки. `each … | move …` это то же дело, что `move_file` с каждым файлом по одному.
fn deed(line: &str) -> &str {
    let word = verb(line);
    if !word.eq_ignore_ascii_case("each") {
        return word;
    }
    match line.rsplit('|').next().map(verb) {
        Some("move") => "move_file",
        Some("copy") => "copy_file",
        Some("rename") => "rename_file",
        Some("recycle") => "delete_file",
        _ => word,
    }
}

/// То же слово команды; «открой» и «перейди к» оба ставят вперёд программу.
fn same_verb(a: &str, b: &str) -> bool {
    let opens = |line: &str| OPENING.iter().any(|w| verb(line).eq_ignore_ascii_case(w));
    deed(a).eq_ignore_ascii_case(deed(b)) || opens(a) && opens(b)
}

/// Страницу звали по имени и не открыли. Нужен был только её текст, и прочитанная потом страница его
/// заменяет: `browse` без адреса, следом `read`. Свой файл страницу не заменяет.
fn wanted_a_page(had: &str) -> bool {
    verb(had).eq_ignore_ascii_case("browse")
}

/// Читает ли строка страницу, а не файл.
fn reads_a_page(line: &str) -> bool {
    ["browse", "read", "look"]
        .iter()
        .any(|w| verb(line).eq_ignore_ascii_case(w))
}

/// Что искала строка: имя файла или слова на странице.
fn sought(had: &str) -> Option<&str> {
    ["find_file ", "find_on_page "]
        .iter()
        .find_map(|verb| had.strip_prefix(verb))
}

/// Слова строки без знаков: «Ёлка, мел» это «елка» и «мел».
fn words(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|w| !w.is_empty());
    words.map(|w| w.to_lowercase().replace('ё', "е")).collect()
}

/// Правка текста не нашла своего куска, а следующая назвала его точнее и сделала то же: те же слова
/// ушли, те же пришли. «replace по средам Учим => по средам, учим», следом то же через новую строку
/// (25.12). Другая правка рядом пропавшую не заменяет.
fn mended(had: &str, kind: &ActionKind) -> bool {
    let ActionKind::EditText { edit } = kind else {
        return false;
    };
    let mut parts = had.splitn(2, char::is_whitespace);
    let replaces = parts
        .next()
        .is_some_and(|w| w.eq_ignore_ascii_case("replace"));
    // Конца длинной строки здесь уже нет: что она меняла, не узнать.
    let whole = had.chars().count() < LOST_CHARS;
    let Some((was, became)) = parts.next().and_then(|rest| rest.split_once("=>")) else {
        return false;
    };
    let was = was.trim();
    let (was_text, became_text) = (was.strip_prefix("line ").unwrap_or(was), became);
    let was = words(was_text);
    let (became, find, with) = (
        words(became_text),
        words(edit.find.as_str()),
        words(edit.with.as_str()),
    );
    let inside = |part: &[String], all: &[String]| part.iter().all(|w| all.contains(w));
    let gone = |from: &[String], to: &[String]| -> Vec<String> {
        from.iter().filter(|w| !to.contains(w)).cloned().collect()
    };
    let same = |a: &[String], b: &[String]| inside(a, b) && inside(b, a);
    let (out, new) = (gone(&was, &became), gone(&became, &was));
    // Все слова на месте: меняли знак, большую букву или порядок, и сверяется сама перемена.
    let alike = !(out.is_empty() && new.is_empty())
        || turned(was_text, became_text) == turned(edit.find.as_str(), edit.with.as_str());
    let one_place =
        !find.is_empty() && !was.is_empty() && (inside(&find, &was) || inside(&was, &find));
    replaces
        && whole
        && one_place
        && alike
        && same(&out, &gone(&find, &with))
        && same(&new, &gone(&with, &find))
}

/// Что в тексте стало другим: без общего начала и конца. Новая строка здесь это пробел.
fn turned(was: &str, became: &str) -> (String, String) {
    let plain = |text: &str| -> Vec<char> {
        let text = text.replace("\\n", " ");
        let words: Vec<&str> = text.split_whitespace().collect();
        words.join(" ").chars().collect()
    };
    let (was, became) = (plain(was), plain(became));
    let same = |(a, b): &(&char, &char)| a == b;
    let head = was.iter().zip(&became).take_while(same).count();
    let (was, became) = (&was[head..], &became[head..]);
    let tail = (was.iter().rev().zip(became.iter().rev()))
        .take_while(same)
        .count();
    let part = |text: &[char]| text[..text.len() - tail].iter().collect();
    (part(was), part(became))
}

/// Искали и не нашли, а потом сделали шаг с тем же самым: `find_on_page автобус 32` и `tab switch Автобус
/// 32, расписание`. Новый файл или набранный текст с этим словом находкой не считается.
fn reached(had: &str, kind: &ActionKind, line: &str) -> bool {
    let Some(sought) = sought(had) else {
        return false;
    };
    let takes = match kind {
        ActionKind::OpenFile { .. }
        | ActionKind::MoveFile { .. }
        | ActionKind::CopyFile { .. }
        | ActionKind::RenameFile { .. }
        | ActionKind::DeleteFile { .. }
        | ActionKind::Press { .. }
        | ActionKind::ClickText { .. } => true,
        ActionKind::Pdf { op } => matches!(**op, PdfOp::Read { .. }),
        ActionKind::WebTab { op } => matches!(op, WebTabOp::Switch(_)),
        _ => false,
    };
    let (sought, found) = (words(sought), words(line));
    // «Афиша танцев» нашлась папкой «Танцы» с файлом «афиша.txt».
    let met = |w: &String| found.iter().any(|f| same_word(w, f));
    takes && !sought.is_empty() && sought.iter().all(met)
}

/// Сохранить не вышло командой, меню, клавишей или рисованием, а открытый текст записан в файл другой
/// рукой: дело то же. «draw сохрани этот документ … @ notepad», следом `write_file … | [open]` (25.12).
fn saved(had: &str, kind: &ActionKind) -> bool {
    let whole =
        matches!(kind, ActionKind::WriteFile { file } if file.text.as_str() == NewFile::OPEN);
    let had = had.to_lowercase();
    let saves = match verb(&had) {
        "key" => had.ends_with("ctrl+s") || had.ends_with("ctrl+shift+s"),
        "cmd" | "menu" | "press" | "draw" => {
            had.contains("save") || had.contains("сохран") || saves_as(&had)
        }
        _ => false,
    };
    whole && saves
}

/// Говорит ли строка или имя кнопки о «Сохранить как», где бы его ни искали.
pub(super) fn saves_as(line: &str) -> bool {
    const NAMES: [&str; 4] = ["сохранить как", "save as", "save_as", "speichern unter"];
    let low = line.to_lowercase();
    NAMES.iter().any(|name| low.contains(name))
}

impl Debts {
    fn owe(&mut self, line: &str) {
        let line = short(line);
        if !is_command(&line) || MEANS.iter().any(|w| verb(&line).eq_ignore_ascii_case(w)) {
            return;
        }
        self.done_then = self.done;
        if self.lines.len() < MAX_LOST && !self.lines.iter().any(|had| **had == *line) {
            self.lines.push(line.clone().into());
        }
        self.fresh.push(line.into());
    }

    /// Шаг удался. Пропажу он гасит, если это та же строка, а вне окна и другая с тем же словом:
    /// программу открыли её настоящим именем. Замену в окне видно только на снимке. Строка из одного
    /// ответа с пропавшей её не заменяет: `tab new` гасил `tab close`, стоявший рядом. Чтения это не
    /// касается: о файлах, которые не дались, говорит сам код ([`Run::tell_unread`]).
    fn pay(&mut self, kind: &ActionKind, line: &str) {
        self.done += 1;
        if !self.fresh.is_empty() {
            self.done_then = self.done;
        }
        let line = short(line);
        let outside = !in_a_window(kind);
        let among = |lines: &[Box<str>], line: &str| lines.iter().any(|l| **l == *line);
        let (reads, beside) = (asks(kind, None), among(&self.beside, &line));
        let replaced = |had: &str| {
            let was_known = !among(&self.fresh, had);
            // Узнал, что по имени не нашлось, и прочитал другое: «домофон» лежал в файле «коды» (25.12).
            // «Найди файл гарантия и прочитай расписание»: расписание её не заменяет.
            let looked_on = self.one && reads && was_known && sought(had).is_some();
            looked_on
                || (reads || !beside && was_known)
                    && (unnamed(had)
                        || outside && same_verb(had, &line)
                        || wanted_a_page(had) && reads_a_page(&line)
                        || reached(had, kind, &line)
                        || saved(had, kind))
        };
        // Одна правка заменяет одну пропавшую: «5 => 6» у яблок не сделала того же у груш.
        let mended = |had: &str| !beside && !among(&self.fresh, had) && mended(had, kind);
        let mut lines = std::mem::take(&mut self.lines);
        let before = lines.len();
        lines.retain(|had| **had != *line && !replaced(had));
        if lines.len() == before
            && let Some(at) = lines.iter().position(|had| mended(had))
        {
            lines.remove(at);
        }
        self.lines = lines;
    }

    /// Мозг получает текст страницы, которая впереди.
    pub(super) fn reads_front(&mut self) {
        self.lines.retain(|had| !wanted_a_page(had));
    }

    /// Ответ оборван на пропаже: `lines` мозг писал вместе с ней, ещё не зная о ней.
    pub(super) fn stood_beside<'l>(&mut self, lines: impl Iterator<Item = &'l Box<str>>) {
        if !self.fresh.is_empty() {
            self.beside.extend(lines.map(|line| short(line).into()));
        }
    }

    /// Одно ли дело в просьбе хозяина.
    pub(super) const fn for_one(&mut self, one: bool) {
        self.one = one;
    }

    /// Начался новый круг: итоги прошлого у мозга перед глазами.
    pub(super) fn new_round(&mut self) {
        self.known = !self.lines.is_empty();
        self.fresh.clear();
    }

    /// После последней пропажи не удалось ничего: заменить её было нечем.
    fn untouched(&self) -> bool {
        !self.lines.is_empty() && self.done == self.done_then
    }

    /// Просить ли переписать: слова вместо плана один раз, а команды до [`MAX_REWORDS`] раз,
    /// пока среди них есть хоть одна новая.
    fn may_reword(&self, lines: &[Box<str>]) -> bool {
        if !lines.first().is_some_and(|l| is_command(l)) {
            return self.rewords == 0;
        }
        let had = |line: &str| self.reworded.iter().any(|r| r.eq_ignore_ascii_case(line));
        self.rewords < MAX_REWORDS && lines.iter().any(|line| !had(line))
    }

    /// Мозг просят переписать эти строки.
    fn reword(&mut self, lines: impl IntoIterator<Item = Box<str>>) {
        self.reworded.extend(lines);
        self.rewords += 1;
    }
}

impl Run<'_> {
    /// Строка не исполнена, и мозг об этом узнаёт. На сайте он только читает: там пропажу видно
    /// по ответу.
    pub(super) fn owe(&mut self, line: &str) {
        let on_site = self.on_site();
        if let Some(r) = self.rounds.as_mut().filter(|_| !on_site) {
            r.debts.owe(line);
        }
    }

    /// Шаг удался.
    pub(super) fn pay(&mut self, kind: &ActionKind, line: &str) {
        if let Some(r) = self.rounds.as_mut() {
            r.debts.pay(kind, line);
        }
    }

    /// Об этой строке хозяин уже слышит отказ: второй раз про неё не говорится.
    pub(super) fn heard_refusal(&mut self, line: &str) {
        let line = short(line);
        if let Some(r) = self.rounds.as_mut() {
            r.debts.lines.retain(|had| **had != *line);
        }
    }

    /// Есть ли шаги, замены которым не видно.
    pub(super) fn in_debt(&self) -> bool {
        self.rounds
            .as_ref()
            .is_some_and(|r| !r.debts.lines.is_empty())
    }

    /// Шаг пропал, и после него не удалось ничего.
    pub(super) fn gave_up(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.debts.untouched())
    }

    /// Взгляд увидел всё, о чём просили: пропавшее было не нужно или его заменили.
    pub(super) fn forgive(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            r.debts.lines.clear();
        }
    }

    /// Команда этого ответа не разобралась.
    pub(super) fn lost_command(&self) -> bool {
        self.unread.first().is_some_and(|l| is_command(l))
    }

    /// Пропавшие строки для итогового взгляда, с новой строки; пусто, если их нет.
    pub(super) fn lost_lines(&self) -> String {
        let mut text = String::new();
        for line in self.rounds.iter().flat_map(|r| &r.debts.lines) {
            let line = if unnamed(line) { SOME_STEP } else { line };
            let head = if text.is_empty() { LOST } else { "" };
            let _ = write!(text, "\n{head}{line}");
        }
        text
    }

    /// Пропавшие строки для мозга, как он их написал; пусто, если их нет.
    pub(super) fn lost_names(&self) -> String {
        let lines = self.rounds.iter().flat_map(|r| &r.debts.lines);
        let names: Vec<String> = lines.map(|line| format!("`{line}`")).collect();
        names.join(", ")
    }

    /// Сказал ли мозг сам, что вышло не всё, или спросил хозяина. О пропаже он уже прочитал, и в словах
    /// есть вопрос: «Калькулятор открыл. Про вход ничего нет, посмотреть в разделе?» Что делать дальше,
    /// решает хозяин (проба 25.12).
    fn owns_up(&self, text: &str) -> bool {
        let debts = self.rounds.as_ref().map(|r| &r.debts);
        let known = debts.is_some_and(|d| d.known);
        let asks = || sentences(text).any(|s| s.ends_with('?'));
        // В просьбе одно дело, оно пропало, больше не удалось ничего, и мозг говорит, чего нет: это о нём
        // («Фотографий в документе нет, скворечники там только в тексте»). На «точно ли это всё» настоящий
        // Claude отвечал голым `done` шесть раз из шести (25.12). Дел в просьбе два, и о втором он мог забыть.
        let of_it = || debts.is_some_and(|d| d.one && d.untouched()) && misses(text);
        admits(text) || only_asks(text) || known && (explains(text) || asks() || of_it())
    }

    /// Слова мозга. Пока за ним пропавший шаг, «Готово» ждёт конца дела; о том, что не вышло, он
    /// говорит сразу.
    pub(super) fn tell(&mut self, text: &str) {
        self.drop_words();
        let doubtful = !self.on_site() && (self.lost_command() || self.in_debt());
        let admitted = self.owns_up(text);
        self.held.admitted |= admitted;
        if doubtful && !admitted {
            self.held.add(text);
        } else {
            self.held.said += 1;
            self.say(text);
        }
    }

    /// Слова ждут взгляда на всё дело: последние шаги увидит он. `blind`: они ждут и ответа руки,
    /// которого мозг ещё не читал.
    pub(super) fn tell_later(&mut self, text: &str, blind: bool) {
        self.drop_words();
        self.held.add(text);
        self.held.for_look = true;
        self.held.blind |= blind;
    }

    /// На сделанное уже посмотрели, а дело идёт дальше: слова звучат до следующего шага.
    pub(super) fn tell_seen(&mut self) {
        if self.held.for_look
            && !self.held.blind
            && let Some(words) = self.held.take()
        {
            self.tell(&words);
        }
    }

    /// Ждавшие слова не прозвучат: план оборван вопросом или отказом, а если дело вернулось мозгу,
    /// итог он скажет заново.
    pub(super) fn unsay(&mut self) {
        if self.held.take().is_some()
            && self.more
            && let Some(r) = self.rounds.as_mut()
        {
            r.note("say", UNSAID);
        }
    }

    /// Конец дела: слова, которые его ждали.
    pub(super) fn tell_held(&mut self) {
        if let Some(held) = self.held.take() {
            self.say(&held);
        }
    }

    /// Честная приписка к словам мозга, после них; сказал то же сам, второй раз это не звучит.
    /// Голое «Готово» рядом с ней только сбивает.
    pub(super) fn own_up(&mut self, phrase: &str) {
        if let Some(held) = self.held.take().filter(|h| !only_ready(h)) {
            self.held.admitted |= self.owns_up(&held);
            self.say(&held);
        }
        // То же самое код уже сказал, но не о пропавшем шаге.
        let known = phrase == UNVERIFIED && self.text.contains(UNCHECKED);
        if !(known || self.held.admitted) {
            self.say(phrase);
        }
    }

    /// Проверяющий рассуждал вместо ответа, а спросить мозг уже нельзя: итога никто не видел.
    pub(super) fn unseen(&mut self) {
        if self.in_debt() {
            self.not_whole(UNVERIFIED);
        } else {
            self.told();
            self.own_up(UNVERIFIED);
        }
    }

    /// Пропавшее так и осталось пропавшим: сверить было некому или по снимку не понять. О строке
    /// этого ответа мозг ещё не знает, значит, и заменить её не мог.
    pub(super) fn own_lost(&mut self) {
        let lost = self.lost_command() || self.gave_up();
        if (lost || self.in_debt()) && !self.is_told() {
            self.not_whole(if lost { reply::STEP_LOST } else { UNVERIFIED });
        }
    }

    /// То же перед вопросом хозяину. Промах поиска не потерянный шаг: вопрос и есть путь дальше, а
    /// «Один шаг не сделал. Прочитать файл «расписание»?» только пугает.
    pub(super) fn own_lost_before_asking(&mut self) {
        let lines = self.rounds.iter().flat_map(|r| &r.debts.lines);
        if self.lost_command() || lines.clone().any(|had| sought(had).is_none()) {
            self.own_lost();
        }
    }

    /// Дело сделано не целиком: хозяин об этом слышит, а способом оно не запоминается.
    pub(super) fn not_whole(&mut self, phrase: &str) {
        self.ignored += 1;
        self.told();
        self.own_up(phrase);
    }
}

/// Одно имя программы на всю строку: `open`, `focus` и соседи.
fn names_an_app(word: &str) -> bool {
    NAMES_AN_APP.iter().any(|w| word.eq_ignore_ascii_case(w))
}

/// Имя программы, которого нет в каталоге: из-за него и пропала строка плана.
fn strange_app<'a>(line: &'a str, catalog: &AppCatalog) -> Option<&'a str> {
    let (word, rest) = line.trim().split_once(char::is_whitespace)?;
    let (word, name) = if names_an_app(word) {
        (word, rest.trim())
    } else {
        let (_, app) = rest
            .rsplit_once(" @ ")
            .filter(|_| is_command(line) && word != UNTYPED)?;
        ("", app.trim())
    };
    (!name.is_empty() && app_for(word, name, catalog).is_none()).then_some(name)
}

/// Почему строка не исполнена и что написать вместо неё.
fn why_unread(line: &str, catalog: &AppCatalog) -> &'static str {
    let (word, rest) = line
        .trim()
        .split_once(char::is_whitespace)
        .unwrap_or((line, ""));
    let listed = |k: &str| PlanKey::new(k).is_some();
    let count = |k: &str| k.trim_matches('x').parse::<u32>().is_ok();
    let mut keys = rest.split([' ', ',']).filter(|k| !k.is_empty());
    match strange_app(line, catalog) {
        Some(_) if names_an_app(word) => NO_SUCH_APP,
        Some(_) => NO_SUCH_PLACE,
        None if word == "right_click" => NO_RIGHT_CLICK,
        None if word == UNTYPED => NOT_TYPED,
        None if word.eq_ignore_ascii_case("browse") => NO_ADDRESS,
        None if word.eq_ignore_ascii_case("write_file") => NO_TEXT,
        None if word.eq_ignore_ascii_case("cmd") && saves_as(rest) => SAVE_AS,
        None if !word.eq_ignore_ascii_case("key") => UNREAD,
        None if keys.clone().any(listed) && keys.all(|k| listed(k) || count(k)) => MANY_KEYS,
        None => NO_SUCH_KEY,
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Конец ответа мозга: непонятые строки возвращаются ему с причиной. Дело и так идёт дальше
    /// (`look`, не нашлась кнопка): без этого он счёл бы их сделанными. План из одних непонятных
    /// слов или с потерянной командой он пишет заново; не помогло или экран показать нельзя:
    /// хозяин слышит, что дальше не понято.
    pub(super) fn give_back(&self, run: &mut Run<'_>, ended: bool) {
        if run.more {
            if run.lost_command() {
                let lines = std::mem::take(&mut run.unread);
                self.note_lost(&lines, run);
            }
            return;
        }
        let bare = run.actions == 0 && run.text.is_empty() && run.held.is_empty();
        if ended && (bare || run.lost_command()) {
            self.reword(run);
        }
    }

    /// Записать мозгу, почему строки не исполнены.
    fn note_lost(&self, lines: &[Box<str>], run: &mut Run<'_>) {
        let started = run.total() > 0;
        let catalog = self.parser.catalog();
        if let Some(name) = lines.iter().find_map(|l| strange_app(l, catalog))
            && let Some(r) = run.rounds.as_mut()
        {
            r.names = catalog.names_like(name, NAMES_ROOM, may_name).into();
        }
        for (n, line) in lines.iter().enumerate() {
            let why = why_unread(line, catalog);
            // Иначе мозг пишет весь план заново, и сделанное нажимается второй раз.
            let why = if started && n + 1 == lines.len() {
                Cow::Owned(format!("{why}; {ONLY_MISSING}"))
            } else {
                Cow::Borrowed(why)
            };
            if let Some(r) = run.rounds.as_mut() {
                r.note(line, &why);
            }
            run.owe(line);
        }
    }

    /// Отдать мозгу непонятные строки, чтобы он написал их заново.
    pub(super) fn reword(&self, run: &mut Run<'_>) {
        let lines = std::mem::take(&mut run.unread);
        let Some(command) = lines.first().map(|l| is_command(l)) else {
            return;
        };
        let started = run.total() > 0;
        let Some(r) = run.rounds.as_ref() else {
            // Кругов нет: переписать некому, но пропавший шаг за сделанное не выдаём.
            if command {
                run.not_whole(reply::STEP_LOST);
            }
            return;
        };
        let fresh = r.debts.may_reword(&lines) && !r.is_last();
        let again = fresh && self.may_return(run);
        self.note_lost(&lines, run);
        if again {
            if let Some(r) = run.rounds.as_mut() {
                r.debts.reword(lines);
            }
            run.more = true;
        } else if !started || !command {
            run.not_whole(if started {
                reply::STEP_LOST
            } else {
                reply::NO_PLAN
            });
        }
    }

    /// Номера с прошлого снимка уже нет: мозг смотрит на свежий экран. Ещё раз, только если после
    /// прошлого такого случая дело продвинулось: 24.12 рисунок дома оборвался на втором.
    pub(super) fn renumber(&self, line: &str, run: &mut Run<'_>) -> bool {
        let allowed = self.may_go_on();
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        let moved = r.debts.renumbered.is_none_or(|then| r.debts.done > then);
        let again = allowed && moved && !r.is_last();
        if again {
            r.note(line, OLD_NUMBER);
            r.debts.renumbered = Some(r.debts.done);
            run.owe(line);
            run.more = true;
        }
        again
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_plan::{PlanLine, parse_line};

    /// 25.12, проба на ПК: на странице «автобус 32» не нашёлся, вкладка «Автобус 32, расписание» открылась,
    /// а мозг спросили ещё раз, не забыл ли он поиск. Новый файл с тем же именем не находка, а вторая
    /// просьба остаётся пропавшей.
    #[test]
    fn a_search_ends_when_a_later_step_takes_the_same_thing() {
        for (lost, later, over) in [
            (
                "find_on_page автобус 32",
                "tab switch Автобус 32, расписание",
                true,
            ),
            ("find_file фото", "open_file фото.txt", true),
            ("find_file отчёт", "read_file отчет за март.docx", true),
            ("find_file афиша театра", "read_file Танцы/афиша.txt", false),
            (
                "find_file отчёт за май",
                "open_file отчёт за март.docx",
                false,
            ),
            (
                "find_file афиша танцев",
                "open_file Загрузки\\Танцы\\афиша.txt",
                true,
            ),
            ("find_file фото", "write_file фото | Мост", false),
            (
                "cmd notepad save_as",
                "write_file дневник > загрузки | [open]",
                true,
            ),
            (
                "menu Файл > Сохранить как @ notepad",
                "write_file дневник > загрузки | [open]",
                true,
            ),
            ("press Сохранить как", "write_file дневник | Мост", false),
            ("cmd save", "write_file дневник | Мост", false),
            (
                "draw сохрани этот документ в папку «Настолки» @ notepad",
                "write_file замок > Настолки | [open]",
                true,
            ),
            (
                "draw выдели заголовок жирным @ word",
                "write_file замок > Настолки | [open]",
                false,
            ),
            (
                "menu Файл > Сохранить как",
                "write_file замок > Настолки | [open]",
                true,
            ),
            ("key ctrl+shift+s", "write_file замок | [open]", true),
            ("key ctrl+end", "write_file замок | [open]", false),
            ("browse кафе Ромашка", "read_file записка.txt", false),
            ("browse кафе Ромашка", "browse romashka.example.org", true),
            ("browse кафе Ромашка", "timer 5m", false),
            (
                "each here | суп | move Рецепты",
                "move_file суп.txt > Рецепты",
                true,
            ),
            ("move_file суп > Рецепты", "each | суп | move Рецепты", true),
            (
                "each here | суп | move Рецепты",
                "copy_file суп.txt > Рецепты",
                false,
            ),
            ("find_file фото", "type фото", false),
            ("delete_file фото", "open_file фото.txt", false),
        ] {
            assert_eq!(paid(lost, later), over, "{lost}: {later}");
        }
    }

    /// Закрыла ли удавшаяся строка `later` пропавшую `lost`.
    fn paid(lost: &str, later: &str) -> bool {
        let mut debts = Debts::default();
        debts.owe(lost);
        assert_eq!(debts.lines.len(), 1, "{lost}");
        debts.new_round();
        let PlanLine::Act(kind) = parse_line(later, &AppCatalog::builtin()) else {
            panic!("{later}: не команда");
        };
        debts.pay(&kind, later);
        debts.lines.is_empty()
    }

    /// Правка со второго раза: место названо точнее, перемена та же.
    #[test]
    fn a_second_try_ends_the_lost_edit() {
        for (lost, later, over) in [
            (
                r"replace по средам Учим трюк => по средам, учим трюк",
                r"replace по средам\nУчим => по средам, учим",
                true,
            ),
            ("replace яблоки 5 => яблоки 6", "replace 5 => 6", true),
            ("replace line яблоки 5 => яблоки 6", "replace 5 => 6", true),
            (
                "replace яблоки 5 => яблоки 6",
                "replace груши 5 => груши 6",
                false,
            ),
            (
                "replace хлеб чёрный => хлеб белый",
                "replace чёрный =>",
                false,
            ),
            ("replace хлеб чёрный => хлеб", "replace чёрный =>", true),
            ("replace яблоки 5 => яблоки 6", "type >> яблоки 6", false),
            // Слова те же, а меняли разное: запятую, большую букву, порядок.
            (
                "replace мел, доска => мел доска",
                "replace доска => Доска",
                false,
            ),
            (
                "replace мел доска => доска мел",
                "replace мел => Мел",
                false,
            ),
            (
                "replace мел доска => мел, доска",
                r"replace мел\nдоска => мел, доска",
                true,
            ),
        ] {
            assert_eq!(paid(lost, later), over, "{lost}: {later}");
        }
    }

    /// Пропали две одинаковые перемены, а удалась одна: вторая ещё не сделана.
    #[test]
    fn one_edit_mends_one_lost_edit() {
        let names = AppCatalog::builtin();
        let mut debts = Debts::default();
        debts.owe("replace яблоки 5 => яблоки 6");
        debts.owe("replace груши 5 => груши 6");
        debts.new_round();
        for left in [1, 0] {
            let line = "replace 5 => 6";
            let PlanLine::Act(kind) = parse_line(line, &names) else {
                panic!("{line}: не команда");
            };
            debts.pay(&kind, line);
            assert_eq!(debts.lines.len(), left);
        }
    }
}
