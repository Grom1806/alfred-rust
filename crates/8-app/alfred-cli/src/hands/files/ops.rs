//! Что умеют руки в файлах: поиск, открыть, перенести, разложить, рассказать о папке.

use std::cell::Cell;
use std::path::Path;

use alfred_domain::{EachRule, FolderAsk, PdfOp, Period};
use alfred_exec::{
    Before, CancelToken, EachDone, FileDone, FileFound, FileHands, FileSeen, FilesNear,
    FilesSorted, FolderNamed, FolderTold, ForeignText, HandsError, PdfDone, SortCount, UndoFn,
    Wrote,
};
use alfred_files::{
    Ambiguity, Clock, Done, FileQuery, Kind, KnownFolder, Scope, Shell, Sort, Undo,
};

use alfred_intent::{FileSaid, FolderSaid, Source};

use super::place::{SEEN, SEEN_ALL};
use super::words::{
    copy_name, during, is_here, map_err, plain, spoken_latest, spoken_names, with_kind,
};
use super::{ASK_WAIT, FRESH_NAMES, FsHands};

/// Диск ещё не досмотрен.
fn looking() -> FileFound {
    FileFound {
        indexing: true,
        ..FileFound::default()
    }
}

impl<S: Shell + Send + Sync + 'static> FileHands for FsHands<S> {
    fn find(&self, query: &str) -> Result<FileFound, HandsError> {
        if let Some(path) = self.placed(query) {
            return Ok(self.told_one(&path));
        }
        // «Найди в Полке самый большой файл»: названное место сужает поиск, а не пропадает молча.
        if !self.is_whole_name(query)
            && let Some((dir, rest)) = self.within_named(query)
            && let Some(here) = self.asked_in(dir, &rest)?
        {
            match self.find_waiting(&here) {
                // Названного там нет: «в Полке» могло быть частью имени.
                Some(found) if found.hits.is_empty() && !here.name.is_empty() => {}
                Some(found) => return Ok(self.told(&found.hits, found.hits.len())),
                None => return Ok(looking()),
            }
        }
        let Some(q) = self.asked(query, None)? else {
            return Ok(FileFound::default());
        };
        // Проверка своего же файла ждала обхода всего диска: 1,5 с после готового дела (проба 25.12).
        let found = if self.made_now(query) {
            Some(self.index.find(&q, Clock::system()))
        } else {
            self.find_waiting(&q)
        };
        let Some(found) = found else {
            return Ok(looking());
        };
        let mut told = FileFound {
            indexing: found.hits.is_empty() && !self.index.is_ready(),
            ..self.told(&found.hits, found.hits.len())
        };
        // Созданное только что каталог мог ещё не увидеть.
        if let Some((path, true)) = self.made(query)
            && found.hits.iter().all(|h| h.path != path)
        {
            let one = self.told_one(&path);
            told.indexing = false;
            told.total += one.total;
            told.names.splice(0..0, one.names);
            told.files.splice(0..0, one.files);
        }
        Ok(told)
    }

    fn several(&self, query: &str, folder: bool) -> FileFound {
        if let Some(all) = self.unnamed(query).filter(|_| !folder) {
            return self.told(&all.hits, all.hits.len());
        }
        let kind = folder.then_some(Kind::Folder);
        let asked = self.asked(query, kind).ok().flatten();
        let mut told = match asked.and_then(|q| self.find_waiting(&q)) {
            Some(found) => {
                let close = match found.ambiguity {
                    Ambiguity::Several(n) => n,
                    Ambiguity::Clear => 1,
                };
                let hits = &found.hits[..close.min(found.hits.len())];
                self.told(hits, close.min(found.hits.len()))
            }
            None => FileFound::default(),
        };
        self.add_own(&mut told, query);
        told
    }

    fn near(&self, query: &str, folder: bool) -> FilesNear {
        let kind = Some(if folder { Kind::Folder } else { Kind::Doc });
        // Имя без места и без слов «файл», «в загрузках»: искать надо по нему.
        let name = query.rsplit(['\\', '/']).next().unwrap_or(query);
        let asked = self.asked(name, folder.then_some(Kind::Folder)).ok();
        let words = |q: FileQuery| if q.name.is_empty() { q.said } else { q.name };
        let name = asked.flatten().map_or_else(|| name.to_owned(), words);
        // «Прочитай, что в папке Договоры»: мозг просил файл, а это папка. Что в ней лежит, он узнаёт
        // тем же ответом, а не ещё одним кругом.
        if !folder && let Some(dir) = self.dest(query, true).ok().filter(|dir| dir.is_dir()) {
            let ever = during(Period::Ever);
            let inside =
                alfred_files::fresh_files(&dir, false, ever, Clock::system(), ASK_WAIT, &|| false);
            let files = inside.map_or_else(|_| Vec::new(), |inside| inside.files);
            let files = files.iter().take(SEEN_ALL);
            return FilesNear {
                folder: Some(self.seen_now(&dir).place),
                files: files
                    .map(|f| self.seen(&f.path, f.at, Some(f.bytes)))
                    .collect(),
                ..FilesNear::default()
            };
        }
        let alike = self.index.near(&name, folder, SEEN);
        let hits = if alike.is_empty() {
            let fresh = FileQuery {
                kind,
                any_paper: !folder,
                sort: Sort::Newest,
                limit: SEEN,
                ..FileQuery::default()
            };
            self.find_waiting(&fresh)
                .map_or_else(Vec::new, |found| found.hits)
        } else {
            alike.clone()
        };
        FilesNear {
            alike: !alike.is_empty(),
            files: self.told(&hits, hits.len()).files,
            ..FilesNear::default()
        }
    }

    fn open(&self, query: &str, folder: bool) -> Result<FileDone, HandsError> {
        let path = if folder {
            // Открыть не ту папку безвредно: известная не переспрашивается.
            let known = self.known(query).filter(|_| self.made(query).is_none());
            known.unwrap_or_else(|| self.dest(query, false))?
        } else {
            self.source(query, false)?
        };
        let mut done = self.opened(self.ops.open(&path, self.reach(None, &path)?))?;
        done.inside = folder.then(|| self.lies_in(&path)).flatten();
        Ok(done)
    }

    fn program(&self, query: &str) -> Option<Box<str>> {
        let path = self.source(query, false).ok()?;
        let program = alfred_files::FileOps::<S>::is_program(&path);
        program.then(|| path.to_str().map(Into::into)).flatten()
    }

    fn launch(&self, path: &str) -> Result<FileDone, HandsError> {
        self.opened(self.ops.launch(std::path::Path::new(path)))
    }

    fn place(&self, query: &str) -> Result<Box<str>, HandsError> {
        let path = if query.is_empty() {
            self.last_made().ok_or(HandsError::NotFound)?
        } else {
            self.source(query, false)?
        };
        let path = self.ops.place(&path, self.reach(None, &path)?);
        let path = path.map_err(|e| map_err(&e))?;
        path.to_str().map(Into::into).ok_or(HandsError::NotFound)
    }

    fn copy(&self, query: &str, dest: &str) -> Result<FileDone, HandsError> {
        let src = self.source_to_change(query, false)?;
        // «Сделай копию и назови …»: справа новое имя, одно или после папки. Без папки копия ложится рядом.
        let (to, name) = match copy_name(&src, dest).filter(|_| self.dest(dest, true).is_err()) {
            Some(("", name)) => (src.parent().map(Path::to_path_buf), Some(name)),
            Some((folder, name)) => (Some(self.dest(folder, false)?), Some(name)),
            None => (Some(self.dest(dest, false)?), None),
        };
        let to = to.ok_or(HandsError::NotFound)?;
        let scope = self.reach(Some(&src), &to)?;
        let (done, links) = self
            .ops
            .copy_counted(&src, &to, name.as_deref(), scope)
            .map_err(|e| map_err(&e))?;
        let mut done = self.finish(&done);
        if links > 0 {
            done.name = format!("{}, но без ссылок внутри: {links}", done.name).into();
        }
        Ok(done)
    }

    fn move_to(&self, query: &str, dest: &str, exact: bool) -> Result<FileDone, HandsError> {
        let src = self.source_to_change(query, exact)?;
        self.put_in(dest, self.dest(dest, exact), |to| {
            let scope = self.reach(Some(&src), to)?;
            self.run(self.ops.move_to(&src, to, scope))
        })
    }

    fn rename(&self, query: &str, new_name: &str) -> Result<FileDone, HandsError> {
        let src = self.source_to_change(query, false)?;
        let new_name = new_name.trim();
        let new_name = with_kind(&src, new_name);
        self.run(self.ops.rename(&src, &new_name, Scope::InRoots))
    }

    fn delete(&self, query: &str, exact: bool) -> Result<FileDone, HandsError> {
        let src = self.source_to_change(query, exact)?;
        self.run(self.ops.delete(&src, Scope::InRoots))
    }

    fn restore(&self, query: &str) -> Result<FileDone, HandsError> {
        self.run(self.ops.restore_named(query, Scope::InRoots))
    }

    fn create_folder(&self, name: &str, parent: &str) -> Result<FileDone, HandsError> {
        let name = name.trim();
        self.within(name, parent, |dir, scope| {
            // Имени хозяин не дал: новую просят каждый раз ещё одну, как в Проводнике.
            if matches!(&*plain(name), "новая папка" | "new folder") {
                return self.ops.create_dir(dir, name, scope);
            }
            // «Театр» уже лежит: пустая «Театр (2)» рядом хозяину не нужна (25.12).
            let (path, new) = self.ops.subdir(dir, name, scope)?;
            let undo = if new {
                Undo::CreatedDir { path: path.clone() }
            } else {
                // Просили, чтобы папка была, и она есть: это и будет доказательством.
                self.put(&path);
                Undo::Nothing
            };
            Ok(Done { path, undo })
        })
    }

    fn sort(
        &self,
        folder: &str,
        kinds: &str,
        cancel: &CancelToken,
    ) -> Result<FilesSorted, HandsError> {
        let groups = alfred_files::groups(kinds).ok_or(HandsError::Failed(
            "умею только целыми видами: картинки, документы, таблицы, видео, аудио, архивы, программы",
        ))?;
        let dir = self.which_folder(folder.trim())?;
        let sorted = self
            .ops
            .sort_by_kind(&dir, &groups, Scope::InRoots, &|| cancel.is_cancelled())
            .map_err(|e| map_err(&e))?;
        let _ = self.index.rebuild();
        Ok(FilesSorted {
            folder: self.title(&dir),
            count: SortCount {
                moved: sorted.moved,
                folders: sorted.folders,
                skipped: sorted.skipped,
                stopped: sorted.stopped,
            },
            undo: self.back(sorted.undo),
        })
    }

    fn each(&self, rule: &EachRule, cancel: &CancelToken) -> Result<EachDone, HandsError> {
        self.each_job(rule, cancel)
    }

    fn is_in_front(&self, file: &str) -> bool {
        self.paper_in_front(file).is_some()
    }

    fn meant(&self, said: &FileSaid<'_>, from: &[Source<'_>]) -> Vec<FileSeen> {
        let papers = self.meant_papers(said, from);
        papers.iter().map(|path| self.seen_now(path)).collect()
    }

    fn named_folders(&self, said: &[FolderSaid<'_>]) -> Vec<FolderNamed> {
        self.folders_named(said)
    }

    fn each_missing(&self) -> Option<String> {
        self.each_check()
    }

    fn left_undone(&self) -> Option<(usize, UndoFn)> {
        self.each_left()
    }

    fn ask_folder(
        &self,
        folder: &str,
        ask: FolderAsk,
        cancel: &CancelToken,
    ) -> Result<FolderTold, HandsError> {
        let (folder, here) = (folder.trim(), is_here(folder.trim()));
        // Только чтение, и ответ называет папку: при одноимённых известная не переспрашивается.
        let mut dir = match (self.which_folder(folder), self.known(folder)) {
            (Err(HandsError::Ambiguous(_)), Some(known)) => known?,
            (found, _) => found?,
        };
        // Открытую хозяин видит сам, где бы она ни лежала; названную берём только из его папок.
        if !here {
            let mine = self.ops.dest_dir(&dir, Scope::InRoots);
            dir = match mine {
                Ok(mine) => mine,
                Err(_) if (self.open_folder)().as_ref() == Ok(&dir) => dir,
                Err(e) => return Err(map_err(&e)),
            };
        }
        let known = self.folders.iter().any(|(_, p)| *p == dir);
        let mut told = FolderTold::default();
        // Имя открытой папки мог дать не хозяин: вслух и в историю оно не идёт.
        if known || !here {
            told.folder = self.title(&dir);
        }
        match ask {
            FolderAsk::Size => {
                let size = alfred_files::folder_size(&dir, ASK_WAIT, &|| cancel.is_cancelled())
                    .map_err(|e| map_err(&e))?;
                told.files = size.files;
                told.bytes = size.bytes;
                told.partial = size.partial;
                told.cloud = size.cloud;
                told.stopped = size.stopped;
                if !size.largest.is_empty() {
                    told.names = spoken_names(&[size.largest]);
                    told.largest = size.largest_bytes;
                    let inner = size.inner.into_iter();
                    told.inner = inner.map(|(n, w)| (spoken_names(&[n]), w)).collect();
                }
            }
            FolderAsk::Fresh(period) => {
                let downloads = self.folder_path(KnownFolder::Downloads) == Some(dir.as_path());
                let fresh = alfred_files::fresh_files(
                    &dir,
                    downloads,
                    during(period),
                    Clock::system(),
                    ASK_WAIT,
                    &|| cancel.is_cancelled(),
                )
                .map_err(|e| map_err(&e))?;
                let mut names = fresh.names();
                told.files = names.len();
                told.partial = fresh.partial;
                told.stopped = fresh.stopped;
                let some = |names: &[String], most| {
                    let first = names.iter().take(most);
                    first.map(|n| ForeignText::new(n.as_str())).collect()
                };
                told.names = if period == Period::Ever {
                    // «Положи в папку по химии»: которая из них эта, видно по названиям папок.
                    let folders = fresh.folder_names();
                    told.folders = folders.len();
                    told.dirs = some(&folders, SEEN_ALL);
                    // Одни папки: тогда и хозяин слышит их имена, а не только число.
                    if names.is_empty() {
                        names = folders;
                    }
                    spoken_latest(&names)
                } else {
                    spoken_names(&names)
                };
                told.fresh = some(&names, FRESH_NAMES);
                // О том, что вообще лежит в папке, мозг судит по именам: ему видно больше.
                let most = if period == Period::Ever {
                    SEEN_ALL
                } else {
                    SEEN
                };
                let seen = fresh.files.iter().take(most);
                told.seen = seen
                    .map(|f| self.seen(&f.path, f.at, Some(f.bytes)))
                    .collect();
            }
        }
        Ok(told)
    }

    fn pdf(
        &self,
        op: &PdfOp,
        front: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<PdfDone, HandsError> {
        self.pdf_job(op, front, cancel)
    }

    fn append_text(
        &self,
        name: &str,
        text: &str,
        top: bool,
        shut: &dyn Fn(&str) -> Option<HandsError>,
    ) -> Result<FileDone, HandsError> {
        let (path, scope) = self.text_file(name.trim())?;
        let found = path.file_name().map(|n| n.to_string_lossy());
        if let Some(why) = shut(found.as_deref().unwrap_or_default()) {
            return Err(why);
        }
        let edit = |was: &[u8]| {
            if top {
                alfred_pdf::head(was, text)
            } else {
                Some((was.len(), alfred_pdf::tail(was, text)?))
            }
        };
        self.run(self.ops.add_text(&path, edit, scope))
    }

    fn write_text(
        &self,
        name: &str,
        folder: &str,
        text: &str,
        before: &Before<'_>,
    ) -> Result<(FileDone, Wrote), HandsError> {
        let how = Cell::new(Wrote::New);
        let ready = |wanted: &Path, scope| {
            let (wrote, done) = self.write_ready(wanted, text, before, scope)?;
            how.set(wrote);
            Ok(done)
        };
        // Место файла, который он читал, мозг повторять не обязан.
        if let Some(read) = self.read_place(name, folder) {
            let scope = self.reach(None, read.parent().ok_or(HandsError::NotFound)?)?;
            if let Some(done) = ready(&read, scope).map_err(|e| map_err(&e))? {
                return Ok((self.finish(&done), how.get()));
            }
        }
        let done = self.within(name, folder, |dir, scope| {
            let wanted = dir.join(&*alfred_files::text_name(name)?);
            if wanted.is_file()
                && let Some(done) = ready(&wanted, scope)?
            {
                return Ok(done);
            }
            let done = self.ops.write_text(dir, name.trim(), text, scope)?;
            self.wrote(wanted, &done);
            Ok(done)
        })?;
        Ok((done, how.get()))
    }

    fn nicknamed(&self, dest: &str) -> Option<&'static str> {
        super::create::nicknamed(dest)
    }

    fn new_request(&self) {
        self.forget_request();
    }
}
