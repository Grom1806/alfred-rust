use std::collections::HashMap;
use std::sync::OnceLock;

use crate::PackError;
use crate::fold::fold;
use crate::load::pack;
use crate::model::{ArgKind, Pack};

/// Встроенные пакеты: порядок важен, `extends` ссылается только назад.
const BUILTIN: &[&str] = &[
    include_str!("../packs/generic.json"),
    include_str!("../packs/vscode.json"),
    include_str!("../packs/cursor.json"),
    include_str!("../packs/jetbrains.json"),
    include_str!("../packs/notepadpp.json"),
    include_str!("../packs/sublime.json"),
    include_str!("../packs/premiere.json"),
    include_str!("../packs/resolve.json"),
    include_str!("../packs/capcut.json"),
    include_str!("../packs/shotcut.json"),
    include_str!("../packs/kdenlive.json"),
    include_str!("../packs/word.json"),
    include_str!("../packs/excel.json"),
    include_str!("../packs/powerpoint.json"),
    include_str!("../packs/browser.json"),
    include_str!("../packs/firefox.json"),
];

/// Ключ пакета «любая программа»: общие команды для окон без своего пакета.
pub const GENERIC: &str = "generic";

/// Разобранная фраза хозяина.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseHit {
    /// Названная программа («в vs code …»); `None` — та, что впереди.
    pub app: Option<Box<str>>,
    /// `id` команды.
    pub command: Box<str>,
    /// Аргумент (номер строки).
    pub arg: Option<Box<str>>,
}

/// Все пакеты и индексы по ним.
#[derive(Debug, Clone)]
pub struct PackBook {
    packs: Vec<Pack>,
    aliases: HashMap<Box<str>, usize>,
    exes: HashMap<Box<str>, usize>,
    /// Фраза → (пакет, команда).
    phrases: HashMap<Box<str>, Vec<(usize, usize)>>,
}

/// Встроенные пакеты, собранные один раз.
#[must_use]
pub fn builtin() -> &'static PackBook {
    static BOOK: OnceLock<PackBook> = OnceLock::new();
    BOOK.get_or_init(PackBook::builtin_owned)
}

impl PackBook {
    /// Копия встроенных пакетов, которую можно дополнять ([`PackBook::overlay`]).
    #[must_use]
    pub fn builtin_owned() -> Self {
        let mut packs: Vec<Pack> = Vec::new();
        for json in BUILTIN {
            // Встроенные пакеты проверены тестами; битый пропускается, а не роняет процесс.
            if let Ok(p) = pack(json, &packs) {
                packs.push(p);
            }
        }
        Self::index(packs)
    }

    fn index(packs: Vec<Pack>) -> Self {
        let mut book = Self {
            packs,
            aliases: HashMap::new(),
            exes: HashMap::new(),
            phrases: HashMap::new(),
        };
        for (i, p) in book.packs.iter().enumerate() {
            for a in &p.aliases {
                book.aliases.entry(a.clone()).or_insert(i);
            }
            for e in &p.exes {
                book.exes.entry(e.clone()).or_insert(i);
            }
            for (j, c) in p.commands.iter().enumerate() {
                for ph in &c.phrases {
                    book.phrases.entry(ph.clone()).or_default().push((i, j));
                }
            }
        }
        book
    }

    /// Дополнить пакетами хозяина: та же программа получает или заменяет команды по `id`,
    /// новая программа добавляется.
    ///
    /// # Errors
    /// Пакет не принят; прежние пакеты остаются как были.
    pub fn overlay(&mut self, json: &str) -> Result<(), PackError> {
        let p = pack(json, &self.packs)?;
        let mut packs = std::mem::take(&mut self.packs);
        match packs.iter_mut().find(|x| x.app == p.app) {
            Some(slot) => *slot = p,
            None => packs.push(p),
        }
        *self = Self::index(packs);
        Ok(())
    }

    /// Все пакеты.
    #[must_use]
    pub fn packs(&self) -> &[Pack] {
        &self.packs
    }

    /// Пакет по ключу программы.
    #[must_use]
    pub fn by_app(&self, app: &str) -> Option<&Pack> {
        self.packs.iter().find(|p| &*p.app == app)
    }

    /// Пакет по слову хозяина («vs code», «премьере»).
    #[must_use]
    pub fn by_alias(&self, word: &str) -> Option<&Pack> {
        self.aliases
            .get(fold(word).as_str())
            .map(|&i| &self.packs[i])
    }

    /// Пакет по имени исполняемого файла окна (`code.exe`, регистр не важен).
    #[must_use]
    pub fn by_exe(&self, exe: &str) -> Option<&Pack> {
        let low = exe.to_lowercase();
        self.exes.get(low.as_str()).map(|&i| &self.packs[i])
    }

    /// Общий пакет для окон без своего.
    #[must_use]
    pub fn generic(&self) -> Option<&Pack> {
        self.by_app(GENERIC)
    }

    /// Найти команду во фразе хозяина: «в vs code открой терминал», «сохрани»,
    /// «перейди на строку 120». Только полное совпадение фразы (с числом на конце у команд
    /// с числом); текстовый аргумент берётся только когда программа названа. `None` — не про пакеты.
    #[must_use]
    pub fn resolve_phrase(&self, text: &str) -> Option<PhraseHit> {
        let folded = fold(text);
        let mut words: Vec<&str> = folded.split(' ').filter(|w| !w.is_empty()).collect();
        while words
            .first()
            .is_some_and(|w| matches!(*w, "альфред" | "пожалуйста"))
        {
            words.remove(0);
        }
        while words.last().is_some_and(|w| *w == "пожалуйста") {
            words.pop();
        }
        let (app_idx, words) = self.split_app(&words);
        let rest = words.join(" ");
        if let Some(hits) = self.phrases.get(rest.as_str())
            && let Some(id) = self.agree(hits, app_idx, |a| a == ArgKind::None)
        {
            return Some(self.hit(app_idx, id, None));
        }
        // Число на конце: «перейди на строку 120».
        if let Some((last, head)) = words.split_last()
            && last.bytes().all(|b| b.is_ascii_digit())
            && let Some(hits) = self.phrases.get(head.join(" ").as_str())
            && let Some(id) = self.agree(hits, app_idx, |a| a == ArgKind::Number)
        {
            return Some(self.hit(app_idx, id, Some(last)));
        }
        // Текст на конце только при названной программе: «в экселе перейди к ячейке b7».
        if app_idx.is_some() {
            for cut in (1..words.len()).rev() {
                if let Some(hits) = self.phrases.get(words[..cut].join(" ").as_str())
                    && let Some(id) = self.agree(hits, app_idx, |a| a == ArgKind::Text)
                {
                    return Some(self.hit(app_idx, id, Some(&words[cut..].join(" "))));
                }
            }
        }
        None
    }

    /// Общий `id` у всех подходящих попаданий; расхождение — `None` (решает мозг).
    fn agree(
        &self,
        hits: &[(usize, usize)],
        app: Option<usize>,
        arg_ok: impl Fn(ArgKind) -> bool,
    ) -> Option<&str> {
        let mut id: Option<&str> = None;
        for &(p, c) in hits {
            if app.is_some_and(|a| a != p) {
                continue;
            }
            let cmd = &self.packs[p].commands[c];
            if !arg_ok(cmd.arg) {
                continue;
            }
            match id {
                Some(prev) if prev != &*cmd.id => return None,
                _ => id = Some(&cmd.id),
            }
        }
        id
    }

    /// Отделить «в <программе>» в начале или конце фразы.
    fn split_app<'a, 'b>(&self, words: &'b [&'a str]) -> (Option<usize>, &'b [&'a str]) {
        let is_in = |w: &str| matches!(w, "в" | "во" | "in" | "on");
        if words.first().is_some_and(|w| is_in(w)) {
            for n in (1..=3).rev() {
                if let Some(a) = words.get(1..=n)
                    && let Some(&i) = self.aliases.get(a.join(" ").as_str())
                {
                    return (Some(i), &words[n + 1..]);
                }
            }
        }
        for n in (1..=3).rev() {
            if words.len() > n + 1
                && is_in(words[words.len() - n - 1])
                && let Some(&i) = self
                    .aliases
                    .get(words[words.len() - n..].join(" ").as_str())
            {
                return (Some(i), &words[..words.len() - n - 1]);
            }
        }
        (None, words)
    }

    fn hit(&self, app: Option<usize>, id: &str, arg: Option<&str>) -> PhraseHit {
        PhraseHit {
            app: app.map(|i| self.packs[i].app.clone()),
            command: id.into(),
            arg: arg.map(Into::into),
        }
    }
}
