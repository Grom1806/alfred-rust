//! Как мозг понимает просьбу, без единого окна: `alfred --think ФАЙЛ`.
//!
//! Настоящие мозги по обычному порядку (без платного ключа), стол и руки поддельные: на экране
//! ничего не открывается и не меняется. По каждой просьбе печатаются строки плана, ответ хозяину
//! и, если дело ушло в Office, операции мозга макета и сколько из них негодных. Документы только
//! выдуманные, из файла.
//!
//! Как написан файл просьб, сказано в `desk/scene.rs`, сам стол в [`super::desk`].

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use alfred_domain::{AppId, Channel, Origin};
use alfred_exec::{DraftOf, DrawHands, Drew, FileDone, ForeignText, HandsError, SavedAs};
use alfred_files::KnownFolder;
use alfred_office::{Added, App, Begun, SaveAs, SaveRequest};
use alfred_turn::{CancelToken, SkillRun, TurnInput};

use super::desk::{Desk, Document, Sheet, Stage, UNKNOWN, read};
use crate::commands::ahead::suits;
use crate::commands::draw::ask_brain_stream;
use crate::commands::{office_save, office_seen};
use crate::mind::brain::{Asked, Brain};
use crate::mind::config::Backend;
use crate::setup::out::print_line;

/// Число на поддельных часах (`desk/deeds.rs`): его же видит первый мозг.
const TODAY: &str = "23.12.2026";

/// Макет по словам хозяина не годится: мозг макета решил, что они не о документе.
const OTHER: &str = "мозг макета не взялся";
/// Или первый мозг назвал то, чего в этом макете нет.
const ELSEWHERE: &str = "первый мозг назвал другое место";

/// Руки рисования: мозг макета пишет операции, а исполнять их негде.
struct Paper {
    /// Окна, где видно нарисованное.
    stage: Stage,
    /// Известные папки стола: туда ложится сохранённое.
    folders: Vec<(KnownFolder, PathBuf)>,
    /// Карта документа впереди; после `draw` в ней и новое.
    map: Mutex<String>,
    /// Над чем мозг макета взялся бы думать наперёд, как в живом ходе, и когда.
    ahead: Mutex<Option<(Begun, Instant)>>,
    /// Сколько ждали мозг макета, хотя в живом ходе он успел бы это обдумать рядом с первым.
    early: Mutex<Option<Duration>>,
    /// Следующий `draw` меняет документ впереди.
    about_open: AtomicBool,
    /// Задание следующего `draw` это слова хозяина; `true`: по ним нужен новый документ.
    his: Mutex<Option<bool>>,
    /// Прочитанное этой просьбой, как его получает мозг макета.
    source: Mutex<String>,
    /// Ответ, пришедший вместе с правками.
    reread: Mutex<Option<alfred_exec::Reread>>,
    /// Что вышло: печатается после хода.
    log: Mutex<Vec<String>>,
}

impl Paper {
    /// Чистый лист этого стола; `map`: карта документа впереди.
    fn new(desk: &Desk, map: String) -> Self {
        Self {
            stage: desk.stage.clone(),
            folders: KnownFolder::ALL
                .into_iter()
                .filter_map(|place| Some((place, desk.known(place)?)))
                .collect(),
            map: Mutex::new(map),
            ahead: Mutex::default(),
            early: Mutex::default(),
            about_open: AtomicBool::new(false),
            his: Mutex::default(),
            source: Mutex::default(),
            reread: Mutex::default(),
            log: Mutex::default(),
        }
    }

    fn say(&self, line: String) {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(line);
    }

    fn map(&self) -> String {
        let map = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        map.clone()
    }

    /// Документ готов: он открыт, впереди, и его видно. Возвращает, сколько правок не легло.
    fn put(&self, office: App, (topic, new): (&str, bool), reply: &str) -> usize {
        let was = self.map();
        let is_new = new || was.is_empty() || alfred_office::wants_new(topic);
        let mut failed = Vec::new();
        let text = if office == App::Word {
            let mut document = Document::read(if is_new { "" } else { &was });
            failed = document.apply(reply, alfred_office::wants_delete(topic));
            document.map()
        } else if office == App::Excel {
            let mut sheet = Sheet::read(if is_new { "" } else { &was });
            failed = sheet.apply(reply);
            if failed.iter().any(|why| why.ends_with(UNKNOWN)) {
                self.stage.cannot("исполнить такую правку таблицы");
            }
            let map = sheet.map();
            self.say(format!("  таблица после правки:\n{}", map.trim_end()));
            map
        } else if is_new {
            super::desk::words(reply)
        } else {
            let news = super::desk::words(reply);
            format!("{}\nпосле правки:\n{news}", was.trim_end())
        };
        for why in &failed {
            self.say(format!("  правка не легла: {why}"));
        }
        let id = match office {
            App::PowerPoint => "powerpoint",
            App::Word => "word",
            App::Excel => "excel",
        };
        if let Some(title) = self.stage.drawn(id, is_new, &text) {
            self.say(format!("  работа легла в окно: {title}"));
        }
        *self.map.lock().unwrap_or_else(PoisonError::into_inner) = text;
        failed.len()
    }

    /// Сохранить, как в живом деле: файл появляется в папке стола, настоящего документа в нём нет.
    fn save(&self, office: App, ask: &SaveRequest) -> Result<(String, String), &'static str> {
        let known = |place| {
            let own = self.folders.iter().find(|(own, _)| *own == place)?;
            Some(own.1.clone())
        };
        let (dir, said) = office_save::folder(ask.folder.as_deref(), &known)?;
        let extension = match (ask.kind, office) {
            (SaveAs::Pdf, _) => "pdf",
            (SaveAs::Copy, App::Excel) => "xlsx",
            (SaveAs::Copy, App::PowerPoint) => "pptx",
            (SaveAs::Copy, App::Word) => "docx",
        };
        let name = ask
            .file
            .as_deref()
            .or(ask.title.as_deref())
            .unwrap_or("Документ");
        let (file, numbered) = super::desk::store(&dir, name, extension, &self.map())?;
        self.say(format!("  файл {extension} {said}"));
        if let Some(seen) = &mut *self.reread.lock().unwrap_or_else(PoisonError::into_inner) {
            let line = format!("\nфайл «{file}» сохранён {said}");
            seen.text = alfred_exec::ForeignText::new(format!("{}{line}", seen.text.expose()));
        }
        Ok((file, office_save::placed(&said, numbered)))
    }

    /// Что вышло у мозга макета.
    fn show(&self) {
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        for line in &*log {
            let _ = print_line(line);
        }
    }

    fn design(
        &self,
        office: App,
        (topic, his): (&str, Option<bool>),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Drew, HandsError> {
        let mut user = alfred_plan::office_user(topic, None);
        if his.is_some() {
            user.push_str(&alfred_plan::office_his_words(TODAY));
        }
        let (task, usual) = ((topic, his == Some(true)), (user, Added::default()));
        if let Some((begun, since, added)) = self.take_ahead(office, (topic, his)) {
            let (words, title) = (&*begun.phrase, office.title());
            let user = if begun.new {
                alfred_plan::office_fresh_user(words, title, TODAY)
            } else {
                alfred_plan::office_early_user(words, title, TODAY, None)
            };
            let (started, beside) = (Instant::now(), since.elapsed());
            let made = self.ask(office, (words, begun.new), (user, added), cancel);
            let took = started.elapsed();
            return match made {
                Err(HandsError::Refused(why @ (OTHER | ELSEWHERE))) => {
                    self.say(format!("  макет наперёд не годен: {why}"));
                    self.ask(office, task, usual, cancel)
                }
                made => {
                    *self.early.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(took.min(beside));
                    made
                }
            };
        }
        self.ask(office, task, usual, cancel)
    }

    /// Начатое наперёд, если первый мозг понял просьбу так же, и что он назвал сверх неё.
    fn take_ahead(
        &self,
        office: App,
        task: (&str, Option<bool>),
    ) -> Option<(Begun, Instant, Added)> {
        let (begun, since) = self
            .ahead
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        let source = self.source.lock().unwrap_or_else(PoisonError::into_inner);
        match suits(&begun, office, task, (&source, TODAY)) {
            Ok(added) => Some((begun, since, added)),
            Err(why) => {
                self.say(format!("  макет наперёд не годен: {why}"));
                None
            }
        }
    }

    /// Спросить мозг макета. Всё из `added` обязано быть в его ответе, см. [`fits`].
    fn ask(
        &self,
        office: App,
        (topic, new): (&str, bool),
        (mut user, added): (String, Added),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Drew, HandsError> {
        let map = if new { String::new() } else { self.map() };
        if office != App::Excel && !map.is_empty() {
            user.push_str(&alfred_plan::open_context(office.title(), &map));
        } else if !map.is_empty() {
            user.push('\n');
            user.push_str(&map);
        }
        user.push_str(&self.source.lock().unwrap_or_else(PoisonError::into_inner));
        let started = Instant::now();
        let system = alfred_plan::office_system(office.title());
        let ask = |user: &str| ask_brain_stream(&system, user, cancel, &mut |_| {});
        let has_ops = |reply: &str| {
            let mut stream = alfred_office::Stream::new(office);
            stream.push(reply).is_ok_and(|ops| !ops.is_empty()) || !stream.rejected().is_empty()
        };
        let mut reply = ask(&user);
        // Как в живом деле: на просьбу из нескольких частей одного ответа мало.
        if let Some(first) = &reply
            && alfred_office::answer_text(first).is_some()
            && !has_ops(first)
            && alfred_intent::parts(topic) > 1
        {
            self.say("  пришёл один ответ, спрашиваю о правке ещё раз".to_owned());
            let why = Some(alfred_plan::OFFICE_ANSWER_ALONE);
            user.push('\n');
            user.push_str(&alfred_plan::office_user(topic, why));
            reply = ask(&user);
        }
        let Some(reply) = reply else {
            self.say("  макет: мозг не ответил".to_owned());
            return Err(HandsError::Failed("мозг не дал макет"));
        };
        fits(&reply, &added, &map)?;
        let answer = alfred_office::answer_text(&reply);
        let save = alfred_office::save_request(&reply);
        if let Some(ask) = save.as_ref().filter(|_| !has_ops(&reply)) {
            let (_, said) = self.save(office, ask).map_err(HandsError::Failed)?;
            if let Some(pdf) = office_save::pdf_beside(ask, topic) {
                self.save(office, &pdf).map_err(HandsError::Failed)?;
            }
            return Ok(Drew::Told {
                text: alfred_exec::ForeignText::new(format!("Сохранил {said}")),
                own: true,
            });
        }
        if let Some(answer) = answer.clone().filter(|_| !has_ops(&reply)) {
            self.say(format!(
                "  ответ о документе за {} мс: {answer}",
                started.elapsed().as_millis()
            ));
            return Ok(Drew::Told {
                text: alfred_exec::ForeignText::new(answer),
                own: office == alfred_office::App::Excel,
            });
        }
        let mut stream = alfred_office::Stream::new(office);
        let pushed = stream.push(&reply);
        let nothing = pushed.as_ref().is_ok_and(Vec::is_empty) && !stream.says_nothing();
        self.say(format!(
            "  макет за {} мс, новый документ: {}, негодных: {:?}{}\n  {}",
            started.elapsed().as_millis(),
            new || alfred_office::wants_new(topic),
            stream.rejected(),
            pushed.err().map_or_default(|e| format!(", ошибка: {e}")),
            reply.replace('\n', " ")
        ));
        if reply.contains("\"cannot\"") && reply.contains("\"source\"") {
            return Err(HandsError::Failed(alfred_exec::NO_SOURCE));
        }
        if reply.contains("\"cannot\"") {
            // Картинок в документах стола не бывает.
            let why = if office == App::Word && reply.contains("picture") {
                "картинок и фотографий в этом документе нет"
            } else {
                "такого я пока не умею"
            };
            return Err(HandsError::Refused(why));
        }
        // Ни одной годной правки: в живом деле это тоже «не вышло», а не «сделал, но».
        if nothing {
            return Err(HandsError::Failed("макет не прошёл проверку"));
        }
        let failed = stream.rejected().len() + self.put(office, (topic, new), &reply);
        let answer = answer.filter(|_| failed == 0);
        if let Some(answer) = &answer {
            self.say(format!("  и ответ: {answer}"));
        }
        self.read_again(office, &map, failed, answer);
        let done = Drew::Made {
            place: office.title().into(),
            failed,
        };
        Ok(self.saved(office, topic, done, save))
    }

    /// Что стало в документе, узнаёт и мозг, как после живого дела ([`office_seen`]): без этого он
    /// три круга перечитывал таблицу (большие дела 25.12).
    fn read_again(&self, office: App, before: &str, failed: usize, answer: Option<String>) {
        // Слайды и живое дело не перечитывает.
        if office == App::PowerPoint && answer.is_none() {
            return;
        }
        let before = Some(before).filter(|map| !map.is_empty());
        let mut text = alfred_office::changed(office, before, &self.map(), office_seen::ROOM);
        if failed > 0 {
            text.insert_str(0, "сделано не всё\n");
        }
        *self.reread.lock().unwrap_or_else(PoisonError::into_inner) = Some(alfred_exec::Reread {
            text: alfred_exec::ForeignText::new(text),
            own: office == App::Excel,
            answer: answer.map(alfred_exec::ForeignText::new),
        });
    }

    /// Правка вместе с файлом, если его просили.
    fn saved(
        &self,
        office: App,
        topic: &str,
        done: Drew,
        save: Option<alfred_office::SaveRequest>,
    ) -> Drew {
        if save.is_none() && alfred_office::wants_save(topic) {
            return Drew::Saved {
                rest: Box::new(done),
                what: SavedAs::Itself,
                file: Ok("".into()),
            };
        }
        let asks_pdf = alfred_office::wants_pdf(topic);
        if save.is_none() && !(asks_pdf || alfred_office::wants_copy(topic)) {
            return done;
        }
        let whole = done.whole();
        let beside = (save.as_ref()).and_then(|ask| office_save::pdf_beside(ask, topic));
        let put = |ask: Option<SaveRequest>, done: Drew| {
            let pdf = ask.as_ref().map_or(asks_pdf, |ask| ask.kind == SaveAs::Pdf);
            let file = match ask {
                None => Err(office_save::FORGOTTEN),
                Some(_) if !whole => Err(office_save::NOT_WHOLE),
                Some(ask) => self.save(office, &ask),
            };
            Drew::Saved {
                rest: Box::new(done),
                what: if pdf { SavedAs::Pdf } else { SavedAs::Copy },
                file: file.map(|(_, said)| said.into()).map_err(Into::into),
            }
        };
        let done = put(save, done);
        match beside {
            Some(pdf) => put(Some(pdf), done),
            None => done,
        }
    }
}

/// Взялся ли мозг макета и есть ли в его ответе всё, что первый мозг назвал сверх слов хозяина.
fn fits(reply: &str, added: &Added, map: &str) -> Result<(), HandsError> {
    if reply.replace(' ', "").contains("\"name\":\"other\"") {
        return Err(HandsError::Refused(OTHER));
    }
    if !added.is_empty() && !added.is_in(reply, map) {
        return Err(HandsError::Refused(ELSEWHERE));
    }
    Ok(())
}

/// Прочитанное этой просьбой, как его получает мозг макета.
fn for_design(text: &ForeignText) -> String {
    if text.is_empty() {
        String::new()
    } else {
        alfred_plan::office_source(text.expose())
    }
}

impl DrawHands for Paper {
    fn take_reread(&self) -> Option<alfred_exec::Reread> {
        let reread = self.reread.lock();
        reread.unwrap_or_else(PoisonError::into_inner).take()
    }

    fn save_open(&self, app: &AppId, name: &str, folder: &str) -> Result<FileDone, HandsError> {
        let office = App::from_id(app.as_str()).ok_or(HandsError::Unavailable)?;
        let ask = office_save::asked(name, folder);
        let (file, said) = self.save(office, &ask).map_err(HandsError::Failed)?;
        Ok(FileDone {
            name: format!("{file} {said}").into(),
            undo: None,
            inside: None,
        })
    }

    fn edits(&self, app: &AppId) -> bool {
        App::from_id(app.as_str()).is_some()
    }

    fn think_ahead(&self, app: &AppId, phrase: &str, of: DraftOf, source: &ForeignText) {
        let Some(office) = App::from_id(app.as_str()) else {
            return;
        };
        let (new, sure) = (of == DraftOf::New, of != DraftOf::Perhaps);
        let about = if office == App::Excel {
            sure || crate::commands::named::names_part(phrase, &self.map())
        } else {
            // Прошлого дела у стола нет.
            sure && !alfred_exec::edits_unnamed(phrase)
        };
        if about && (new || !alfred_office::wants_new(phrase)) {
            let begun = Begun {
                app: office,
                phrase: phrase.to_owned(),
                new,
                source: for_design(source),
            };
            *self.ahead.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((begun, Instant::now()));
        }
    }

    fn as_said(&self, new: bool) {
        *self.his.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
    }

    fn about_open(&self) {
        self.about_open.store(true, Ordering::Release);
    }

    fn source(&self, text: ForeignText) {
        *self.source.lock().unwrap_or_else(PoisonError::into_inner) = for_design(&text);
    }

    fn draw(
        &self,
        app: Option<&AppId>,
        by_hand: bool,
        topic: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Drew, HandsError> {
        let his = (self.his.lock().unwrap_or_else(PoisonError::into_inner)).take();
        let whose = if his.is_some() {
            " его словами"
        } else {
            ""
        };
        self.say(format!("  draw{whose}: {topic}"));
        let office = app.and_then(|a| App::from_id(a.as_str()));
        let paper = self.about_open.swap(false, Ordering::AcqRel) || his.is_some();
        if let Some(office) = office.filter(|o| !by_hand && (paper || o.suits(topic))) {
            return self.design(office, (topic, his), cancel);
        }
        self.say("  уйдёт в рисование картинки".to_owned());
        let _ = self.stage.drawn("paint", true, "");
        Ok(Drew::Opened)
    }
}

/// Просьбу, в которой есть такая строка, в счёт не берут: сорвал её стол.
fn say_lacks(lacks: &[String]) {
    if !lacks.is_empty() {
        let _ = print_line(&format!("  стол этого не умеет: {}", lacks.join("; ")));
    }
}

/// Что осталось в списке дел: день и час судят по нему, а не по словам ответа.
fn say_deeds(desk: &Desk) {
    for deed in desk.deeds() {
        let _ = print_line(&format!("  в списке дел: {deed}"));
    }
}

/// Что стало с файлами: сохранённое, созданное и переложенное судят по имени и папке.
fn say_files(desk: &Desk) {
    for change in desk.changes() {
        let _ = print_line(&format!("  {change}"));
    }
}

/// Прочитанное для хозяина. В самом ответе его нет: там одно «Посмотрел», и ответ на вопрос по
/// таблице или «Сохранил в папку» без этой строки выглядел бы молчанием.
fn say_aloud(aloud: Option<String>) {
    if let Some(aloud) = aloud {
        let _ = print_line(&format!("  вслух дальше: {}", aloud.replace('\n', " ")));
    }
}

/// Точка входа `--think`.
pub(crate) fn run(file: &str, mut order: Vec<Backend>) -> ExitCode {
    // Платный ключ в замер не входит: каждая просьба стоила бы денег.
    order.retain(|b| *b != Backend::Anthropic);
    let Ok(text) = std::fs::read_to_string(file) else {
        return print_line("think: файл просьб не прочитан");
    };
    crate::commands::draw::set_order(order.clone());
    crate::mind::programs::remember(&super::desk::listed());
    let cancel = CancelToken::new();
    for (scene, phrase) in read(text.trim_start_matches('\u{feff}')) {
        let desk = Desk::lay(&scene);
        // Текст Блокнота это не документ Office: мозгу макета он не достаётся.
        let office = AppId::new(&scene.app).and_then(|a| App::from_id(a.as_str()));
        let map = match office {
            // Настоящая карта всегда с номерами, без них мозгу нечем назвать абзац.
            Some(App::Word) => Document::read(&scene.map).map(),
            Some(_) => scene.map,
            None => String::new(),
        };
        let paper = Arc::new(Paper::new(&desk, map));
        let mut engine = desk
            .engine()
            .with_draw(Arc::clone(&paper) as Arc<dyn DrawHands>)
            .with_judge(Box::new(crate::mind::asked::LiveJudge::default()));
        let started = Instant::now();
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        let input = TurnInput {
            text: &phrase,
            origin,
        };
        let reply = engine.handle(input, &cancel);
        let _ = print_line(&format!("? [{}] {phrase}", scene.app));
        let Some(rest) = reply.for_brain(&phrase) else {
            let _ = print_line(&format!("  кодом: {}", reply.text));
            say_aloud(reply.aloud());
            paper.show();
            say_files(&desk);
            say_deeds(&desk);
            say_lacks(&desk.lacks(&[]));
            continue;
        };
        if rest != phrase {
            let _ = print_line(&format!("  начало кодом: {}", reply.text));
        }
        // Как в живом деле: отсюда мозг узнаёт, что начало просьбы уже сделано и что ответили руки.
        let run = engine.run_skill_rest((&phrase, rest), &reply, origin, &cancel);
        if let SkillRun::Done(plan) = &run {
            // Выученного у стола нет. Появится, так мозг не станет делать сделанное второй раз.
            let _ = print_line(&format!("  выученным: {}", plan.text));
            say_files(&desk);
            say_deeds(&desk);
            say_lacks(&desk.lacks(&plan.lines));
            continue;
        }
        // Новый мозг на каждую просьбу: прошлая не подсказывает следующей.
        let mut brain = Brain::at_the_desk(&order);
        brain.heard = Some(String::new());
        engine.think_ahead(&phrase);
        let mut lines = Vec::new();
        match brain.ask_rest(&mut engine, &phrase, rest, &cancel) {
            Asked::Plan(plan, failure) => {
                let all = started.elapsed().as_millis();
                let _ = print_line(&format!(
                    "  план за {} мс: {}\n  ответ: {}{}",
                    all,
                    plan.lines.join(" / "),
                    plan.text,
                    failure.map_or_default(|f| format!(" [{f}]"))
                ));
                say_aloud(plan.aloud());
                while let Some(phrase) = brain.take_own() {
                    let _ = print_line(&format!("  умение: {phrase}"));
                }
                if let Some(about) = brain.take_show() {
                    let _ = print_line(&format!("  рассказчику: {about}"));
                }
                if let Some(timing) = crate::setup::timing::format_timing(&plan.events) {
                    let _ = print_line(&format!("  {timing}"));
                }
                // Здесь мозги думают по очереди, а в живом ходе вместе.
                let early = *paper.early.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(beside) = early {
                    let live = all.saturating_sub(beside.as_millis());
                    let _ = print_line(&format!("  вживую около {live} мс: макет наперёд годен"));
                }
                // Дословно: видны и строки, которые код не понял или отклонил.
                let heard = brain.heard.take().unwrap_or_default();
                let raw: Vec<&str> = heard.lines().map(str::trim).collect();
                let _ = print_line(&format!("  мозг: {}", raw.join(" ⏎ ")));
                lines = plan.lines;
            }
            Asked::Unavailable(_) => {
                let _ = print_line("  мозг недоступен");
            }
        }
        paper.show();
        for window in desk.windows() {
            let _ = print_line(&format!("  окно {window}"));
        }
        say_files(&desk);
        say_deeds(&desk);
        say_lacks(&desk.lacks(&lines));
    }
    crate::commands::draw::drop_spare();
    ExitCode::SUCCESS
}
