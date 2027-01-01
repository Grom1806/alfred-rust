//! Ответ мозга по кускам: каждая дописанная и проверенная операция отдаётся сразу, чтобы
//! документ строился на глазах. Незаконченная операция не выдаётся никогда.

use super::check::{check, keep_on_slide, one_op};
use super::{App, MAX_OPS, MAX_REPLY_BYTES, Op, OpsError, Spec, parse_reply};
use crate::layouts::{self, Theme};

/// Разбор одного ответа.
#[derive(Debug)]
pub struct Stream {
    app: App,
    text: String,
    /// Всё выданное: проверка каждой новой операции идёт вместе с предыдущими, как у целого.
    spec: Spec,
    failed: Option<OpsError>,
    /// Негодные операции: номер в ответе и причина. Мозг переспрашивают только о них.
    rejected: Vec<(usize, String)>,
    scan: Scan,
    /// Тема презентации по макетам: мозг пишет её раньше слайдов.
    theme: Theme,
    /// Тема задана прошлым ответом: этот исправляет его слайды.
    theme_kept: bool,
    /// Дописанных слайдов по макетам.
    slides: usize,
}

/// Что перечислено в ответе.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Items {
    /// Операции (`ops`).
    #[default]
    Ops,
    /// Слайды по макетам (`slides`).
    Slides,
}

/// Массив операций или слайдов: ещё не начат, идёт, дописан до скобки.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum List {
    #[default]
    Before,
    Inside,
    Done,
}

#[derive(Debug, Default)]
struct Scan {
    at: usize,
    depth: usize,
    /// Начало идущей строки.
    string: Option<usize>,
    escaped: bool,
    /// Последняя строка верхнего уровня и ключ, за значением которого стоим.
    last: (usize, usize),
    key: (usize, usize),
    /// Где стоим относительно массива.
    list: List,
    /// Что в массиве.
    items: Items,
    object: usize,
    /// Внешний объект закрыт: ответ дописан.
    closed: bool,
}

impl Stream {
    /// Новый ответ для программы `app`.
    #[must_use]
    pub fn new(app: App) -> Self {
        Self {
            app,
            text: String::new(),
            spec: Spec {
                name: String::new(),
                ops: Vec::new(),
            },
            failed: None,
            rejected: Vec::new(),
            scan: Scan::default(),
            theme: Theme::default(),
            theme_kept: false,
            slides: 0,
        }
    }

    /// Разбор ответа, который исправляет этот: слайды берут ту же тему, что бы мозг ни написал.
    #[must_use]
    pub fn for_fixes(&self) -> Self {
        Self {
            theme: self.theme,
            theme_kept: true,
            ..Self::new(self.app)
        }
    }

    /// Ответ перечисляет слайды по макетам: номера в [`Self::rejected`] это номера слайдов, а
    /// операции каждого кончаются [`Op::SlideDone`].
    #[must_use]
    pub fn by_slides(&self) -> bool {
        self.scan.items == Items::Slides
    }

    /// Ответ дописан, и в нём ни одной операции: мозгу нечего добавить.
    #[must_use]
    pub fn says_nothing(&self) -> bool {
        self.scan.closed
            && self.scan.list == List::Done
            && self.spec.ops.is_empty()
            && self.rejected.is_empty()
    }

    /// Операции, не прошедшие проверку: номер в массиве `ops` (или `slides`) с нуля и причина. Они не выданы.
    #[must_use]
    pub fn rejected(&self) -> &[(usize, String)] {
        &self.rejected
    }

    /// Добавить кусок ответа; вернуть годные операции, которые он дописал. Негодные копятся в
    /// [`Self::rejected`] и разбор не обрывают.
    ///
    /// # Errors
    /// [`OpsError`], когда нарушен предел всего задания; дальше разбор отвечает тем же.
    pub fn push(&mut self, chunk: &str) -> Result<Vec<Op>, OpsError> {
        if let Some(why) = &self.failed {
            return Err(why.clone());
        }
        let from = self.spec.ops.len();
        self.text.push_str(chunk);
        match self.read() {
            Ok(()) => Ok(self.spec.ops[from..].to_vec()),
            Err(why) => {
                self.failed = Some(why.clone());
                Err(why)
            }
        }
    }

    /// Ответ кончился: проверить его целиком и отдать то, что ещё не выдано.
    ///
    /// # Errors
    /// [`OpsError`], в том числе для оборванного ответа.
    pub fn finish(mut self) -> Result<Vec<Op>, OpsError> {
        if let Some(why) = self.failed {
            return Err(why);
        }
        // Перечислено всё, оборвалась только последняя скобка.
        if self.scan.list == List::Done && self.scan.depth == 1 && self.scan.string.is_none() {
            self.text.push('}');
            self.read()?;
        }
        // Слайды по макетам уже выданы все: целиком перечитывать незачем.
        if self.scan.items == Items::Slides && self.slides > 0 {
            return if self.scan.closed {
                Ok(Vec::new())
            } else {
                Err(OpsError::Job("reply is cut off"))
            };
        }
        // С негодными операциями целое задание не пройдёт, а годные уже выданы.
        if !self.rejected.is_empty() {
            return if self.scan.closed {
                Ok(Vec::new())
            } else {
                Err(OpsError::Job("reply is cut off"))
            };
        }
        let mut spec = parse_reply(self.app, &self.text)?;
        Ok(spec.ops.split_off(self.spec.ops.len().min(spec.ops.len())))
    }

    fn read(&mut self) -> Result<(), OpsError> {
        if self.text.len() > MAX_REPLY_BYTES {
            return Err(OpsError::Job("reply too large"));
        }
        while let Some(&byte) = self.text.as_bytes().get(self.scan.at) {
            let at = self.scan.at;
            self.scan.at += 1;
            let scan = &mut self.scan;
            if let Some(start) = scan.string {
                if scan.escaped {
                    scan.escaped = false;
                } else if byte == b'\\' {
                    scan.escaped = true;
                } else if byte == b'"' {
                    scan.string = None;
                    if scan.depth == 1 {
                        scan.last = (start, at + 1);
                        if self.text.get(scan.key.0..scan.key.1) == Some("\"name\"") {
                            self.spec.name =
                                serde_json::from_str(&self.text[start..=at]).unwrap_or_default();
                        } else if self.text.get(scan.key.0..scan.key.1) == Some("\"theme\"")
                            && !self.theme_kept
                        {
                            self.theme =
                                serde_json::from_str(&self.text[start..=at]).unwrap_or_default();
                        }
                    }
                }
                continue;
            }
            match byte {
                // Всё до первой скобки — пояснения мозга, их кавычки не в счёт.
                b'"' if scan.depth > 0 => scan.string = Some(at),
                b':' if scan.depth == 1 => scan.key = scan.last,
                b',' if scan.depth == 1 => scan.key = (0, 0),
                b'{' | b'[' => {
                    let key = self.text.get(scan.key.0..scan.key.1);
                    let slides = self.app == App::PowerPoint && key == Some("\"slides\"");
                    if byte == b'[' && scan.depth == 1 && (key == Some("\"ops\"") || slides) {
                        scan.list = List::Inside;
                        scan.items = if slides { Items::Slides } else { Items::Ops };
                    } else if byte == b'{' && scan.list == List::Inside && scan.depth == 2 {
                        scan.object = at;
                    }
                    scan.depth += 1;
                }
                b'}' | b']' => {
                    scan.depth = scan.depth.saturating_sub(1);
                    if byte == b'}' && scan.list == List::Inside && scan.depth == 2 {
                        let object = scan.object;
                        if scan.items == Items::Slides {
                            self.accept_slide(object, at)?;
                        } else {
                            self.accept(object, at)?;
                        }
                    } else if byte == b']' && scan.depth == 1 && scan.list == List::Inside {
                        scan.list = List::Done;
                    }
                    self.scan.closed |= self.scan.depth == 0;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn accept(&mut self, from: usize, to: usize) -> Result<(), OpsError> {
        let index = self.spec.ops.len() + self.rejected.len();
        if index >= MAX_OPS {
            return Err(OpsError::Job("need 1 to 1500 ops"));
        }
        match one_op(&self.text[from..=to]) {
            Ok(mut op) => {
                if self.app == App::PowerPoint {
                    keep_on_slide(&mut op);
                }
                self.spec.ops.push(op);
                if let Err(why) = check(self.app, &self.spec) {
                    self.spec.ops.pop();
                    self.rejected.push((index, why.to_string()));
                }
            }
            Err(why) => self.rejected.push((index, why.to_string())),
        }
        Ok(())
    }

    /// Дописанный слайд по макету: разворачивается и проверяется целиком, в отказ идёт номер
    /// слайда.
    fn accept_slide(&mut self, from: usize, to: usize) -> Result<(), OpsError> {
        let index = self.slides;
        self.slides += 1;
        match layouts::one(self.theme, &self.text[from..=to]) {
            Ok(ops) => {
                let before = self.spec.ops.len();
                if before + ops.len() > MAX_OPS {
                    return Err(OpsError::Job("need 1 to 1500 ops"));
                }
                self.spec.ops.extend(ops);
                self.spec.ops[before..].iter_mut().for_each(keep_on_slide);
                if let Err(why) = check(self.app, &self.spec) {
                    self.spec.ops.truncate(before);
                    self.rejected.push((index, why.to_string()));
                }
            }
            Err(why) => self.rejected.push((index, why)),
        }
        Ok(())
    }
}
