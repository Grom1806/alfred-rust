//! Файлы, о содержимом которых спросил хозяин или из которых просит сделать новое, до первого слова
//! мозга. Сам мозг тратит на это два-три лишних круга: «открой папку», «найди» и «прочитай».

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_domain::{CancelToken, PdfOp, Target};
use alfred_fuzzy::tidy;
use alfred_intent::{FileSaid, file_said, folders_said, sources};

use super::ScreenBuilt;
use super::page::{FrontPage, names_passwords};
use super::paper::{paper_block, paper_source, shown_whole};
use crate::{
    Clock, Executor, FileSeen, FolderNamed, ForeignText, HandsError, IntentLog, NO_SOURCE,
    PaperText, PdfDone, Seen,
};

/// Столько ждём файл. Не успели: первый экран уходит без него, и мозг найдёт и прочтёт сам.
const WAIT: Duration = Duration::from_millis(500);
/// Мозгу без подписки текст файла не показывают.
const UNSHOWN: &str = "файл, о котором спросил хозяин, прочитан, но этому мозгу его показать нельзя: \
скажи хозяину, что без подписки ответить о файле не можешь";

/// Какой просьбе принадлежит прочитанное.
#[derive(Debug, Default)]
pub(crate) struct ReadFor {
    /// Её слова, если хозяин тогда ещё не договорил.
    early: Option<Box<str>>,
    /// Среди прочитанного страница, на которую он смотрит.
    page: bool,
}

/// Ответ диска, который ещё в пути.
pub struct OnDisk<T>(Option<Receiver<Option<T>>>);

impl<T> OnDisk<T> {
    /// Дождаться, но не дольше обычного срока с начала `started`.
    #[must_use]
    pub fn since(self, started: Instant) -> Option<T> {
        in_time(&self.0?, started)
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Папки, которые хозяин назвал в просьбе `wish`, и что в них. Диск спрашивается рядом с другими
    /// делами: за ответом приходят потом.
    pub fn named_folders(&self, wish: &str) -> OnDisk<Vec<FolderNamed>> {
        let files = self
            .files
            .as_ref()
            .filter(|_| !folders_said(wish).is_empty());
        OnDisk(files.and_then(|files| {
            let (files, wish) = (Arc::clone(files), wish.to_owned());
            beside(move || Some(files.named_folders(&folders_said(&wish))))
        }))
    }

    /// Единственный файл, подошедший словам хозяина `query`. Ничего не открывает и не говорит. `None`:
    /// таких нет, их несколько или не успели с начала `started`.
    pub fn only_file(&self, query: &str, started: Instant) -> Option<FileSeen> {
        let (files, query) = (Arc::clone(self.files.as_ref()?), query.to_owned());
        let mut found = soon(started, move || files.find(&query).ok())?;
        (found.total == 1).then(|| found.files.pop()).flatten()
    }

    /// Файлы, без текста которых просьбу `wish` не сделать, а назвал их сам хозяин: «глянь в файле
    /// консультации», «сравни сметы», «собери из записок в папке поездка». Ничего не открывает и не
    /// говорит. Открытого впереди и названного паролями здесь нет; пусто и когда не успели с начала
    /// `started`.
    pub fn meant_files(&self, wish: &str, started: Instant) -> Vec<FileSeen> {
        self.files_of(wish, true, started)
    }

    /// То же, а без `all` только названные после слова «файл».
    fn files_of(&self, wish: &str, all: bool, started: Instant) -> Vec<FileSeen> {
        let Some(files) = &self.files else {
            return Vec::new();
        };
        let sourced = all && !sources(wish).is_empty();
        if !sourced && file_said(wish) == FileSaid::default() {
            return Vec::new();
        }
        let (files, wish) = (Arc::clone(files), wish.to_owned());
        let found = soon(started, move || {
            let from = if all { sources(&wish) } else { Vec::new() };
            Some(files.meant(&file_said(&wish), &from))
        });
        let window = self.desktop.foreground().ok().flatten();
        let title = window.and_then(|w| self.desktop.window_title(w).ok().flatten());
        let title = title.unwrap_or_default().to_lowercase();
        let open = |file: &FileSeen| {
            let name = file.place.rsplit('\\').next().unwrap_or(&file.place);
            let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            title.contains(&name.to_lowercase())
        };
        let mut found = found.unwrap_or_default();
        found.retain(|file| !open(file) && !names_passwords(&file.place));
        found
    }

    /// Прочитанное этой просьбой помнится до следующей: из него делает документ мозг макета.
    pub(crate) fn keep_paper(&self, text: &PaperText) {
        let mut papers = self.papers.lock().unwrap_or_else(PoisonError::into_inner);
        papers.retain(|kept| (&kept.name, &kept.from) != (&text.name, &text.from));
        papers.push(text.clone());
    }

    /// То же о странице, на которую смотрит хозяин.
    pub(crate) fn keep_page(&self, text: &PaperText) {
        self.keep_paper(text);
        self.read_for().page = true;
    }

    /// Есть ли среди прочитанного страница, о которой просьба.
    #[must_use]
    pub fn keeps_page(&self) -> bool {
        self.read_for().page
    }

    /// Собирается первый экран просьбы `wish`. По голосу он собирается в паузе, пока хозяин ещё
    /// договаривает: прочитанное прошлой просьбой больше не нужно, а с этой минуты читают для новой.
    pub(crate) fn read_begins(&self, wish: &str) {
        let told = self.told.as_ref();
        if !told.is_some_and(|(told, _)| part_of(told, wish)) {
            self.forget_read();
            self.read_for().early = Some(wish.into());
        }
    }

    /// Просьба сказана до конца. Прочитанное в паузе остаётся у неё: второго экрана мозгу не покажут.
    pub(crate) fn keep_read_for(&self, request: Option<&str>) {
        let early = self.read_for().early.take();
        let same = request.zip(early);
        if !same.is_some_and(|(request, wish)| part_of(request, &wish)) {
            self.forget_read();
        }
    }

    fn forget_read(&self) {
        let (seen, papers) = (self.seen.lock(), self.papers.lock());
        seen.unwrap_or_else(PoisonError::into_inner).clear();
        papers.unwrap_or_else(PoisonError::into_inner).clear();
        *self.read_for() = ReadFor::default();
    }

    fn read_for(&self) -> MutexGuard<'_, ReadFor> {
        self.read_for.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Прочитанные документы в виде, который сейчас уйдёт мозгу. Показанный целиком мозг может потом
    /// исправить, а прочитанный в этом же ответе он ещё не видел.
    pub fn show_papers(&self, docs: &[PaperText], wish: &str, look: bool) -> String {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        for doc in docs {
            let name = doc.name.expose();
            seen.retain(|(kept, _)| **kept != *name);
            let text = if shown_whole(doc, docs.len()) {
                Seen::Whole(doc.parts.iter().map(ForeignText::expose).collect())
            } else {
                Seen::Part
            };
            seen.push((name.into(), text));
        }
        paper_block(docs, wish, look)
    }

    /// Видел ли мозг за эту просьбу весь файл `name` (без вида это `.txt`): запись под этим именем меняет
    /// его текст, а не создаёт новый. Место перед именем не в счёт.
    pub fn saw_file(&self, name: &str) -> bool {
        let name = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
        [name, &format!("{name}.txt")]
            .iter()
            .any(|name| matches!(self.seen_text(name), Seen::Whole(_)))
    }

    /// Что из файла `name` мозг видел за эту просьбу.
    pub(crate) fn seen_text(&self, name: &str) -> Seen {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let file = seen
            .iter()
            .find(|(kept, _)| kept.to_lowercase() == name.to_lowercase());
        file.map_or(Seen::No, |(_, text)| text.clone())
    }

    /// Текст файлов, из которых просят сделать `topic`, для мозга макета: сам он их не видит. `his`: это
    /// слова хозяина, и прочитано должно быть всё, что он назвал.
    ///
    /// # Errors
    /// В теме назван файл, которого никто не читал: мозг макета сочинил бы, что в нём.
    pub(crate) fn paper_for_draw(&self, topic: &str, his: bool) -> Result<String, HandsError> {
        let unread = |files: Vec<FileSeen>| {
            let papers = self.papers.lock().unwrap_or_else(PoisonError::into_inner);
            let has = |file: &FileSeen| {
                let name = file.place.rsplit('\\').next();
                papers.iter().any(|kept| Some(kept.name.expose()) == name)
            };
            let left = files.into_iter().filter(|file| !has(file));
            left.collect::<Vec<_>>()
        };
        // Названные самим хозяином прочитаны ещё для первого экрана, но могли не успеть. Мозг их не видит,
        // и править по ним нельзя.
        if let Some((told, _)) = self.told.as_ref() {
            let left = unread(self.meant_files(told, Instant::now()));
            let left: Vec<&str> = left.iter().map(|file| &*file.place).collect();
            self.file_texts(&left, Instant::now());
        }
        // Из темы, которую написал мозг, берётся только то, что он прямо назвал файлом.
        if !unread(self.files_of(topic, his, Instant::now())).is_empty() {
            return Err(HandsError::Failed(NO_SOURCE));
        }
        let papers = self.papers.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(paper_source(&papers, topic))
    }

    /// Файл `name`, который код уже нашёл или открыл, как весь экран для мозга. `None`: прочитать его
    /// нельзя или не успели с начала поиска `started`.
    pub fn file_page(&self, name: &str, wish: &str, started: Instant) -> Option<FrontPage> {
        self.file_pages(&[name], wish, started).0
    }

    /// То же о нескольких файлах. Второе: какие из `names` прочитаны.
    pub fn file_pages(
        &self,
        names: &[&str],
        wish: &str,
        started: Instant,
    ) -> (Option<FrontPage>, Vec<bool>) {
        let texts = self.file_texts(names, started);
        let done = texts.iter().map(Option::is_some).collect();
        let texts: Vec<PaperText> = texts.into_iter().flatten().collect();
        let page = (!texts.is_empty()).then(|| FrontPage::Read {
            screen: ScreenBuilt {
                full: self.show_papers(&texts, wish, false),
                redacted: UNSHOWN.to_owned(),
                app: self.foreground_app(),
                elements: 0,
                took: started.elapsed(),
                image: None,
            },
            note: None,
            long: None,
        });
        (page, done)
    }

    /// Тексты файлов `names`, которые можно показать мозгу. Читаются они одновременно.
    fn file_texts(&self, names: &[&str], started: Instant) -> Vec<Option<PaperText>> {
        let stop = CancelToken::new();
        let read = |name: &&str| {
            let files = Arc::clone(self.files.as_ref()?);
            let (file, halt) = (Target::new(name), stop.clone());
            beside(move || files.pdf(&PdfOp::Read { file }, None, &halt).ok())
        };
        let read: Vec<_> = names.iter().map(read).collect();
        let text = |done: Option<Receiver<Option<PdfDone>>>| {
            let PdfDone::Text(text) = in_time(&done?, started)? else {
                return None;
            };
            let text = self.paper_for_brain(text).ok()?;
            text.parts.iter().any(|p| !p.is_empty()).then_some(text)
        };
        let texts = read.into_iter().map(text).collect();
        // Не успели: читать дальше незачем.
        stop.cancel();
        texts
    }
}

/// Та же ли просьба `request`, для которой читали по словам `wish`: начало мог забрать код, а точку слух
/// ставит в конце.
fn part_of(request: &str, wish: &str) -> bool {
    tidy(request).contains(&*tidy(wish))
}

/// Сделать рядом: диск, который задумался, не держит просьбу дольше [`WAIT`].
fn soon<T: Send + 'static>(
    started: Instant,
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    in_time(&beside(work)?, started)
}

fn beside<T: Send + 'static>(
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<Receiver<Option<T>>> {
    let (tx, done) = channel();
    let name = "alfred-asked-file".to_owned();
    let run = move || {
        let _ = tx.send(work());
    };
    std::thread::Builder::new().name(name).spawn(run).ok()?;
    Some(done)
}

fn in_time<T>(done: &Receiver<Option<T>>, started: Instant) -> Option<T> {
    let left = WAIT.saturating_sub(started.elapsed());
    done.recv_timeout(left).ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_disk_does_not_hold_the_request() {
        let started = Instant::now();
        let slow = soon(started, || {
            std::thread::sleep(4 * WAIT);
            Some(())
        });
        assert!(slow.is_none() && started.elapsed() < 2 * WAIT);
        assert_eq!(soon(Instant::now(), || Some(7)), Some(7));
    }
}
