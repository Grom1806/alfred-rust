//! Какой файл или папка названы: по индексу, по точному имени или по известной папке.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use alfred_exec::HandsError;
use alfred_files::{Ambiguity, Clock, FileQuery, Kind, KnownFolder, Shell, Sort, TimeFilter};

use super::FsHands;
use super::words::{is_here, plain, same_place};

/// Диск ещё не досмотрен: это не «нет файла» и не сбой.
pub(super) const STILL_LOOKING: HandsError = HandsError::Failed(alfred_exec::STILL_LOOKING);

/// Больше найденных по недавнему снимку на месте ли они, не сверяется.
const LOOKED_AT: usize = 200;

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// О какой папке речь: названной или открытой. Похожее имя не подходит. Открытая с названным
    /// именем впереди всех: её хозяин видит перед собой («Документы» в «Загрузках» это не его
    /// «Документы»).
    pub(super) fn which_folder(&self, folder: &str) -> Result<PathBuf, HandsError> {
        if is_here(folder) {
            return (self.open_folder)();
        }
        let named = |p: &PathBuf| {
            p.file_name()
                .is_some_and(|n| plain(&n.to_string_lossy()) == plain(folder))
        };
        match (self.open_folder)().ok().filter(named) {
            Some(open) => Ok(open),
            None => self.dest(folder, true),
        }
    }

    /// Известная папка, если ею названа вся фраза: «документы», «downloads».
    pub(super) fn known(&self, text: &str) -> Option<Result<PathBuf, HandsError>> {
        let folder = KnownFolder::from_whole_name(text)?;
        let path = self.folder_path(folder).map(Path::to_path_buf);
        Some(path.ok_or(HandsError::NotFound))
    }

    /// «Ремонт в папке проба»: что искать и имя папки, если такая есть. Известную («в папке
    /// загрузки») разбирает словарь фраз.
    fn inside(&self, query: &str) -> (String, Option<Box<str>>) {
        let quotes = ['"', '«', '»', '\'', ',', '.'];
        let words: Vec<&str> = query.split_whitespace().collect();
        let whole = (query.to_owned(), None);
        let Some(at) = (1..words.len()).find(|&i| {
            alfred_files::is_folder_word(&plain(words[i]))
                && ["в", "из"].contains(&plain(words[i - 1]).as_str())
        }) else {
            return whole;
        };
        let after: Vec<&str> = words[at + 1..]
            .iter()
            .map(|w| w.trim_matches(quotes))
            .collect();
        let known = |n: usize| {
            let first = after.get(..n).map(|w| w.join(" "));
            first.is_some_and(|name| KnownFolder::from_whole_name(&name).is_some())
        };
        let used = if known(1) || known(2) {
            0
        } else {
            self.index.folder_words(&after)
        };
        if used == 0 {
            return whole;
        }
        let rest = [&words[..at - 1], &words[at + 1 + used..]].concat();
        (rest.join(" "), Some(after[..used].join(" ").into()))
    }

    /// Что искать по этим словам. `Ok(None)`: искать нечего, пустой запрос это не «любой файл».
    pub(super) fn asked(
        &self,
        query: &str,
        kind: Option<Kind>,
    ) -> Result<Option<FileQuery>, HandsError> {
        let q = self.understood(query, kind)?;
        let nothing = q.name.is_empty() && q.kind.is_none() && q.time == TimeFilter::Any;
        Ok((!nothing).then_some(q))
    }

    /// То же внутри папки `dir`: в ней и «самый большой файл» уже кое-что значит.
    pub(super) fn asked_in(
        &self,
        dir: PathBuf,
        query: &str,
    ) -> Result<Option<FileQuery>, HandsError> {
        let q = self.understood(query, None)?;
        let nothing = q.name.is_empty()
            && q.kind.is_none()
            && q.time == TimeFilter::Any
            && q.sort == Sort::Relevance;
        Ok((!nothing).then_some(FileQuery {
            folder: Some(dir),
            ..q
        }))
    }

    fn understood(&self, query: &str, kind: Option<Kind>) -> Result<FileQuery, HandsError> {
        let (query, within) = self.inside(query);
        let parsed = self
            .parser
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .parse(&query);
        let mut q = parsed.query;
        q.any_paper &= kind.is_none();
        q.kind = kind.or(q.kind);
        q.only_kind = kind.is_some();
        q.within = within;
        if let Some(f) = parsed.folder {
            // Названная папка, которой на этом компьютере нет: искать «везде» было бы неверно.
            q.folder = Some(
                self.folder_path(f)
                    .ok_or(HandsError::NotFound)?
                    .to_path_buf(),
            );
        }
        Ok(q)
    }

    /// Один подходящий файл или папка. Названный целиком берётся как есть: разрешён ли он, решает
    /// защита самой операции.
    pub(super) fn resolve(&self, query: &str, kind: Option<Kind>) -> Result<PathBuf, HandsError> {
        // «Документ.pdf» это имя файла, а не «какой-нибудь документ»: слова в нём ничего не значат.
        let known = Path::new(query.trim()).extension().and_then(|e| e.to_str());
        if known.is_some_and(|ext| Kind::from_ext(&ext.to_lowercase()) != Kind::Other) {
            match self.resolve_exact(query, kind) {
                Err(HandsError::NotFound) => {}
                found => return found,
            }
        }
        if let Some(path) = self.exact_path(query) {
            return Ok(path);
        }
        match self.in_folder(query, kind) {
            Err(HandsError::NotFound) => self.by_words(query, kind),
            found => found,
        }
    }

    /// `Проба\\отчёт.txt`, когда где лежит сама «Проба», не сказано: файл прямо в папке с таким именем.
    fn in_folder(&self, query: &str, kind: Option<Kind>) -> Result<PathBuf, HandsError> {
        let query = query.trim().trim_matches(['"', '«', '»', '\'']);
        let mut parts: Vec<String> = query.split(['\\', '/']).map(plain).collect();
        let (Some(name), Some(folder)) = (parts.pop(), parts.last()) else {
            return Err(HandsError::NotFound);
        };
        if name.is_empty() || folder.is_empty() {
            return Err(HandsError::NotFound);
        }
        let q = FileQuery {
            kind,
            within: Some(folder.as_str().into()),
            limit: usize::MAX,
            ..FileQuery::named(&name)
        };
        let lies = |path: &PathBuf| {
            let dirs: Vec<String> = path
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .map(|c| plain(&c.as_os_str().to_string_lossy()))
                .collect();
            is_called(path, &name) && dirs.ends_with(&parts)
        };
        let found = self.find_waiting(&q).ok_or(STILL_LOOKING)?;
        let same = found.hits.into_iter().map(|h| h.path).filter(lies);
        self.in_front(same.collect())
    }

    /// Поиск по словам просьбы.
    fn by_words(&self, query: &str, kind: Option<Kind>) -> Result<PathBuf, HandsError> {
        let q = self.asked(query, kind)?.ok_or(HandsError::NotFound)?;
        // «Фото на документы» он мог скачать только что, а смысл этих слов нашёл бы чужую картинку.
        if !q.whole.is_empty() {
            match self.on_top(&[FileQuery::named(&q.whole)], kind) {
                Err(HandsError::NotFound) => {}
                found => return found,
            }
        }
        self.pick(&q)
    }

    /// Файл или папка ровно с таким именем; регистр, «ё» и расширение не важны.
    pub(super) fn resolve_exact(
        &self,
        query: &str,
        kind: Option<Kind>,
    ) -> Result<PathBuf, HandsError> {
        // Путь и место и так называют один файл.
        if let Some(path) = self.exact_path(query) {
            return Ok(path);
        }
        match self.in_folder(query, kind) {
            Err(HandsError::NotFound) => {}
            found => return found,
        }
        let quotes = |c| matches!(c, '"' | '«' | '»' | '\'');
        let words: Vec<&str> = query
            .trim()
            .trim_matches(quotes)
            .split_whitespace()
            .collect();
        let first = words.first().map_or_else(String::new, |w| plain(w));
        let marked = alfred_files::is_file_word(&first) || alfred_files::is_folder_word(&first);
        let skip = usize::from(words.len() > 1 && marked);
        let words = &words[skip..];
        // Имя целиком, а если названа и папка («… в загрузках», «… в папке проба»), то и без неё.
        let whole = words.join(" ");
        let mut names = vec![FileQuery::named(&whole)];
        if let (name, Some(within)) = self.inside(&whole) {
            names.push(FileQuery {
                within: Some(within),
                ..FileQuery::named(&name)
            });
        }
        names.extend(self.in_known(words)?);
        for today in [false, true] {
            for asked in &names {
                let wanted = plain(&asked.name);
                if wanted.is_empty() {
                    continue;
                }
                let q = FileQuery {
                    kind,
                    limit: usize::MAX,
                    ..asked.clone()
                };
                let found = if today {
                    self.find_today(&q).ok_or(STILL_LOOKING)?
                } else if let Some(found) = self.find_lately(&q) {
                    found
                } else {
                    continue;
                };
                let same = found.hits.into_iter().map(|h| h.path);
                match self.in_front(same.filter(|path| is_called(path, &wanted)).collect()) {
                    Err(HandsError::NotFound) => {}
                    found => return found,
                }
            }
        }
        // Снимок диска мог не успеть за хозяином: папку он сделал только что.
        match self.on_top(&names, kind) {
            Err(HandsError::NotFound) if !self.index.is_ready() => Err(STILL_LOOKING),
            found => found,
        }
    }

    /// Имя без места, если назван и он: «отчёт в документах», «проба на рабочем столе», «отчёт в
    /// документах с таблицей». Место это предлог, за которым сразу стоит известная папка.
    fn in_known(&self, words: &[&str]) -> Result<Option<FileQuery>, HandsError> {
        let leads = |word: &str| ["в", "из", "на", "с"].contains(&word);
        for at in (1..words.len()).rev().filter(|&i| leads(words[i])) {
            for end in [at + 3, at + 2] {
                let Some(place) = words.get(at..end).filter(|p| !leads(p[p.len() - 1])) else {
                    continue;
                };
                let place = self
                    .parser
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .parse(&place.join(" "));
                if let (Some(f), true) = (place.folder, place.query.said.is_empty()) {
                    let dir = self.folder_path(f).ok_or(HandsError::NotFound)?;
                    let name = [&words[..at], &words[end..]].concat().join(" ");
                    return Ok(Some(FileQuery {
                        folder: Some(dir.to_path_buf()),
                        ..FileQuery::named(&name)
                    }));
                }
            }
        }
        Ok(None)
    }

    /// То же имя прямо в известных папках, как они лежат на диске сейчас.
    fn on_top(&self, names: &[FileQuery], kind: Option<Kind>) -> Result<PathBuf, HandsError> {
        for asked in names.iter().filter(|q| q.within.is_none()) {
            let wanted = plain(&asked.name);
            if wanted.is_empty() {
                continue;
            }
            let known = self.folders.iter().map(|(_, dir)| dir);
            let dirs: Vec<&PathBuf> = match &asked.folder {
                Some(dir) => vec![dir],
                None => known.collect(),
            };
            let mut same: Vec<PathBuf> = Vec::new();
            for entry in dirs.into_iter().filter_map(|d| std::fs::read_dir(d).ok()) {
                same.extend(entry.flatten().map(|e| e.path()).filter(|path| {
                    let fits = |kind: Kind| match kind {
                        Kind::Folder => path.is_dir(),
                        kind => {
                            let ext = path.extension().and_then(|e| e.to_str());
                            path.is_file()
                                && ext.is_some_and(|e| Kind::from_ext(&e.to_lowercase()) == kind)
                        }
                    };
                    is_called(path, &wanted) && kind.is_none_or(fits)
                }));
            }
            same.sort();
            same.dedup();
            match self.in_front(same) {
                Err(HandsError::NotFound) => {}
                found => return found,
            }
        }
        Err(HandsError::NotFound)
    }

    /// Один из тёзок. Хозяин говорит о том, что видит: лежащий в папке, которая сейчас впереди,
    /// важнее таких же в других местах.
    pub(super) fn in_front(&self, mut same: Vec<PathBuf>) -> Result<PathBuf, HandsError> {
        let many = same.len();
        if many > 1
            && let Some(open) = (self.front_folder)()
        {
            same.retain(|path| path.parent().is_some_and(|dir| same_place(dir, &open)));
        }
        match (many, same.len()) {
            (0, _) => Err(HandsError::NotFound),
            (_, 1) => Ok(same.remove(0)),
            _ => Err(HandsError::Ambiguous(many)),
        }
    }

    pub(super) fn source(&self, query: &str, exact: bool) -> Result<PathBuf, HandsError> {
        let found = if exact {
            self.resolve_exact(query, None)
        } else {
            self.resolve(query, None)
        };
        self.only(query, found?)
    }

    /// То же для файла, который изменится или исчезнет. «Удали фото» имени не называет, а картинок
    /// много: первую попавшуюся не берём, пусть скажут которую.
    pub(super) fn source_to_change(&self, query: &str, exact: bool) -> Result<PathBuf, HandsError> {
        let first = query
            .split_whitespace()
            .next()
            .map_or_else(String::new, plain);
        let folder_said = alfred_files::is_folder_word(&first);
        if folder_said {
            // «Удали папку проект»: рядом лежит «проект.docx», и в Корзину ушёл бы он.
            let folder = Some(Kind::Folder);
            let found = if exact {
                self.resolve_exact(query, folder)
            } else {
                self.resolve(query, folder)
            };
            match found {
                Err(HandsError::NotFound) => {}
                found => return self.only(query, found?),
            }
        }
        let found = self.source(query, exact)?;
        if folder_said && !found.is_dir() && !is_called(&found, &plain(query)) {
            return Err(HandsError::NotFound);
        }
        if exact || self.exact_path(query).is_some() || is_called(&found, &plain(query)) {
            return Ok(found);
        }
        match self.unnamed(query).map_or(0, |all| all.hits.len()) {
            0 | 1 => Ok(found),
            many => Err(HandsError::Ambiguous(many)),
        }
    }

    /// Все подходящие, когда сказан только вид или папка. `None`: названо имя, срок или размер.
    pub(super) fn unnamed(&self, query: &str) -> Option<alfred_files::Found> {
        let q = self.asked(query, None).ok().flatten()?;
        let by_kind = q.name.is_empty() && q.time == TimeFilter::Any && q.sort == Sort::Relevance;
        let all = FileQuery {
            limit: usize::MAX,
            ..q
        };
        by_kind.then(|| self.index.find(&all, Clock::system()))
    }

    fn pick(&self, q: &FileQuery) -> Result<PathBuf, HandsError> {
        // Похожему имени недавнего снимка мало: только что сделанный «отчёт 2025» в нём ещё не виден, и
        // вместо него в Корзину ушёл бы «отчёт 2024».
        let whole = |found: &alfred_files::Found| {
            let first = found.hits.first();
            first.is_some_and(|h| is_called(&h.path, &plain(&q.said)))
        };
        let found = self.find_lately(q).filter(whole);
        let found = found.or_else(|| self.find_today(q)).ok_or(STILL_LOOKING)?;
        // Снимок мог отстать: «афиша танцев.txt», которой в нём ещё нет, важнее «Танцы\афиша.txt».
        let by_name = q.time == TimeFilter::Any && q.sort == Sort::Relevance;
        let said = plain(&q.said);
        let exact = found.hits.iter().any(|h| is_called(&h.path, &said));
        if by_name && !found.hits.is_empty() && !exact {
            match self.on_top(std::slice::from_ref(q), q.kind) {
                Err(HandsError::NotFound) => {}
                newer => return newer,
            }
        }
        match (found.hits.first(), found.ambiguity) {
            (Some(_), Ambiguity::Several(n)) => Err(HandsError::Ambiguous(n)),
            (Some(hit), Ambiguity::Clear) => Ok(hit.path.clone()),
            // Только что сделанный или скачанный файл снимок диска мог ещё не увидеть.
            (None, _) => {
                // Слово о виде и сроке бывает частью имени: «фото.txt», «план на неделю».
                let whole = FileQuery {
                    folder: q.folder.clone(),
                    within: q.within.clone(),
                    ..FileQuery::named(&q.said)
                };
                let only = q.kind.filter(|_| q.only_kind);
                let by_sense = match self.on_top(std::slice::from_ref(q), q.kind) {
                    Ok(_) if q.time != TimeFilter::Any => Err(HandsError::NotFound),
                    found => found,
                };
                let found = match by_sense {
                    Err(HandsError::NotFound) => self.on_top(&[whole], only),
                    found => found,
                };
                match found {
                    Err(HandsError::NotFound) if !self.index.is_ready() => Err(STILL_LOOKING),
                    found => found,
                }
            }
        }
    }

    /// Поиск по имени: если названное есть в снимке, которому несколько секунд, ждать обхода всех
    /// папок незачем.
    pub(super) fn find_waiting(&self, q: &FileQuery) -> Option<alfred_files::Found> {
        self.find_lately(q).or_else(|| self.find_today(q))
    }

    /// `None`: снимок старый, названного в нём нет или найденное уже исчезло.
    fn find_lately(&self, q: &FileQuery) -> Option<alfred_files::Found> {
        if !self.index.current(q) && !self.index.recent(q) {
            return None;
        }
        let found = self.index.find(q, Clock::system());
        let few = (1..=LOOKED_AT).contains(&found.hits.len());
        (few && found.hits.iter().all(|h| h.path.exists())).then_some(found)
    }

    /// Поиск по сегодняшнему диску: сначала снимок догоняет то, что хозяин скачал и правил сам.
    /// Не успел: имя ищем и по старому снимку, а «последний» и «самый большой» по нему были бы
    /// догадкой, тогда `None`.
    fn find_today(&self, q: &FileQuery) -> Option<alfred_files::Found> {
        let by_name = q.time == TimeFilter::Any && q.sort == Sort::Relevance;
        let limit = self.index_wait * if by_name { 1 } else { 4 };
        let fresh = self.index.current(q) || self.index.catch_up(q, limit);
        (fresh || by_name).then(|| self.index.find(q, Clock::system()))
    }

    /// Папка назначения: только что созданная, известная («в загрузки») или найденная по имени.
    pub(super) fn dest(&self, text: &str, exact: bool) -> Result<PathBuf, HandsError> {
        let made = self.made(text).filter(|(path, _)| path.is_dir());
        if let Some((path, true)) = made {
            return Ok(path);
        }
        match (made, self.dest_found(text, exact)) {
            (Some((path, _)), Err(HandsError::NotFound)) => Ok(path),
            (Some((path, _)), Ok(found)) if !same_place(&path, &found) => {
                Err(HandsError::Ambiguous(2))
            }
            (_, found) => found,
        }
    }

    fn dest_found(&self, text: &str, exact: bool) -> Result<PathBuf, HandsError> {
        // Без предлога разбор фразы принял бы «документы» за вид или имя файла. У хозяина может быть
        // и своя папка с таким именем: переносить по догадке нельзя.
        if let Some(known) = self.known(text) {
            let known = known?;
            return match self.resolve_exact(text, Some(Kind::Folder)) {
                Ok(own) if own != known => Err(HandsError::Ambiguous(2)),
                Err(HandsError::Ambiguous(n)) => Err(HandsError::Ambiguous(n + 1)),
                _ => Ok(known),
            };
        }
        let parsed = self
            .parser
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .parse(text);
        if parsed.query.said.is_empty()
            && let Some(f) = parsed.folder
        {
            return self
                .folder_path(f)
                .map(Path::to_path_buf)
                .ok_or(HandsError::NotFound);
        }
        if exact {
            return self.resolve_exact(text, Some(Kind::Folder));
        }
        self.resolve(text, Some(Kind::Folder))
    }
}

/// Зовут ли файл ровно так, с расширением или без. `name` уже свёрнуто ([`plain`]).
fn is_called(path: &Path, name: &str) -> bool {
    let names = [path.file_name(), path.file_stem()];
    names
        .into_iter()
        .flatten()
        .any(|n| plain(&n.to_string_lossy()) == name)
}
