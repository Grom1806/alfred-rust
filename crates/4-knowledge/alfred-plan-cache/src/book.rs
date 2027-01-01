//! Книга навыков: учит, находит по фразе, считает удачи и сбои.

use std::path::Path;

use alfred_fuzzy::phonetic_key;

use crate::SkillError;
use crate::moment::momentary;
use crate::phrase::{fill, parametrize, template};
use crate::skill::{MAX_LINE_CHARS, MAX_LINES, PROOF, SEEN, Skill, takes_all};
use crate::store::{Stamp, Store};

mod doubt;

use doubt::Trial;

/// Сколько навыков держим; лишние вытесняются по давности и пользе.
pub const MAX_SKILLS: usize = 1000;

/// Найденный навык: строки уже с подставленными значениями.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Строки плана для `run_plan`.
    pub lines: Vec<String>,
    /// Шаблон фразы навыка (для сообщения хозяину).
    pub phrase: String,
    /// Проверка итога с подставленными значениями; есть только у выученного на заданиях.
    pub check: Option<String>,
    /// Выучен на заданиях, каждое на чистом листе.
    pub taught: bool,
    /// Запомнен по одному удачному разу и ещё ни разу не повторялся.
    pub fresh: bool,
    app: Box<str>,
    key: Box<str>,
}

impl Hit {
    /// Программа, в которой навык выучен.
    #[must_use]
    pub fn app(&self) -> &str {
        &self.app
    }
}

/// Что сделало обучение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Learned {
    /// Новый навык.
    New,
    /// Такой навык уже был; он остался.
    Seen,
    /// Фраза та же, план другой: навык заменён.
    Replaced,
}

/// Книга навыков. Без папки живёт в памяти (тесты, симуляция без папки данных).
#[derive(Debug)]
pub struct SkillBook {
    store: Option<Store>,
    /// Файл, каким его видела эта книга.
    seen: Stamp,
    skills: Vec<Skill>,
    /// Удачи с просьбами, способ которых хозяин поправил. Здесь его данные, поэтому только в памяти.
    trials: Vec<Trial>,
}

impl SkillBook {
    /// Книга только в памяти.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            store: None,
            seen: None,
            skills: Vec::new(),
            trials: Vec::new(),
        }
    }

    /// Открыть книгу в папке: прочитать записи, лишние отбросить.
    ///
    /// # Errors
    /// Ввод-вывод: папка не создалась или файл не прочитался.
    pub fn open(dir: &Path) -> Result<Self, SkillError> {
        let store = Store::in_dir(dir)?;
        let _lock = store.lock()?;
        let seen = store.stamp();
        let mut skills = store.load()?;
        let before = skills.len();
        dedupe(&mut skills);
        while skills.len() > MAX_SKILLS {
            evict_one(&mut skills);
        }
        let mut book = Self {
            store: Some(store),
            seen,
            skills,
            trials: Vec::new(),
        };
        if book.skills.len() != before {
            book.persist()?;
        }
        Ok(book)
    }

    /// Сколько навыков; снятые поправкой хозяина не в счёт.
    #[must_use]
    pub fn len(&self) -> usize {
        self.skills.iter().filter(|s| !s.doubted).count()
    }

    /// Пуста ли книга.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn persist(&mut self) -> Result<(), SkillError> {
        if let Some(s) = &self.store {
            s.rewrite(&self.skills)?;
            self.seen = s.stamp();
        }
        Ok(())
    }

    /// Взять записанное другой книгой той же папки: урок учит своей копией, пока Альфред держит
    /// свою. Не прочиталось: остаётся то, что в памяти.
    fn sync(&mut self) {
        if let Some(store) = &self.store
            && store.stamp() != self.seen
        {
            let _ = self.reload();
        }
    }

    /// Прочитать файл заново. Файла нет: остаётся то, что в памяти.
    fn reload(&mut self) -> Result<(), SkillError> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        // Отметка раньше чтения: запись, успевшая между ними, лишь перечитается.
        let now = store.stamp();
        if now.is_some() {
            self.skills = store.load()?;
            dedupe(&mut self.skills);
            self.seen = now;
        }
        Ok(())
    }

    /// Изменить книгу под замком папки. Файл перечитывается всегда: по отметке не видно двух записей
    /// в одно мгновение. Не прочитался: ничего не пишем, иначе стёрли бы чужое.
    fn change<T>(
        &mut self,
        change: impl FnOnce(&mut Self) -> Result<T, SkillError>,
    ) -> Result<T, SkillError> {
        let _lock = self.store.as_ref().map(Store::lock).transpose()?;
        self.reload()?;
        change(self)
    }

    /// Запомнить удачный план, итог которого кто-то видел. Строки `lines` — те, что исполнялись;
    /// значения из фразы (числа и слова в кавычках) становятся параметрами.
    ///
    /// # Errors
    /// [`SkillError::Unfit`] — план пуст, длинен, содержит `{`/`}`/перевод строки, не берёт из
    /// фразы какое-то значение (с другим он сделал бы то же самое) или держит выбор, верный только
    /// сейчас («последний лист»). Или просьбу поправлял хозяин, и одной удачи ей мало;
    /// ввод-вывод — книга не прочиталась или не записалась.
    pub fn learn(
        &mut self,
        phrase: &str,
        app: &str,
        lines: &[&str],
        now: u64,
    ) -> Result<Learned, SkillError> {
        self.learn_as(phrase, app, lines, false, false, now)
    }

    /// То же; `read`: значение, которое записал последний шаг, перечитано в программе. Этим
    /// доказывается новый способ просьбы, которую поправил хозяин.
    ///
    /// # Errors
    /// Те же, что у [`Self::learn`].
    pub fn learn_read(
        &mut self,
        phrase: &str,
        app: &str,
        lines: &[&str],
        read: bool,
        now: u64,
    ) -> Result<Learned, SkillError> {
        self.learn_as(phrase, app, lines, read, false, now)
    }

    /// То же для плана, который сам открывает свою программу `app`: он годится при любом окне
    /// впереди.
    ///
    /// # Errors
    /// Те же, что у [`Self::learn`].
    pub fn learn_anywhere(
        &mut self,
        phrase: &str,
        app: &str,
        lines: &[&str],
        read: bool,
        now: u64,
    ) -> Result<Learned, SkillError> {
        self.learn_as(phrase, app, lines, read, true, now)
    }

    fn learn_as(
        &mut self,
        phrase: &str,
        app: &str,
        lines: &[&str],
        read: bool,
        anywhere: bool,
        now: u64,
    ) -> Result<Learned, SkillError> {
        let t = template(phrase);
        let plan: Vec<String> = lines.iter().map(|l| slotted(l, &t.values)).collect();
        if !takes_all(&t.text, &plan) || momentary(&t.text, &plan, false) {
            return Err(SkillError::Unfit);
        }
        self.change(|book| {
            // Один удачный раз не заменяет способ, доказанный на разных данных.
            let proven = |s: &Skill| s.taught && *s.app == *app && joined(&s.key, &t.key);
            if book.skills.iter().any(proven) {
                return Ok(Learned::Seen);
            }
            let Some(i) = book.doubted(app, &t.key, anywhere) else {
                return book.put(phrase, app, lines, anywhere, now);
            };
            let fixes = book.skills[i].fixes;
            // «Значение вписано» не значит «хозяин этого хотел»: забракованное вернёт только он.
            let refused = book.skills[i].rejects(&plan);
            let trial = Trial {
                app: app.into(),
                key: t.key.as_str().into(),
                anywhere,
                read: read && !refused && plan.last().is_some_and(|l| l.contains('{')),
                plan,
                values: t.values,
                vouched: false,
            };
            if fixes > 1 || !book.tried_twice(trial) {
                return Err(SkillError::Unfit);
            }
            book.replace_doubted(i, phrase, app, lines, anywhere, now)
        })
    }

    /// Запомнить способ, который вышел на двух разных заданиях. `check` — что прочитать в конце.
    ///
    /// # Errors
    /// Те же, что у [`Self::learn`]; ещё [`SkillError::Unfit`], если ровно этот способ забраковал
    /// хозяин (задание слову хозяина не указ) или он держит выбор, верный только на учебном листе.
    pub fn teach(
        &mut self,
        phrase: &str,
        app: &str,
        lines: &[&str],
        check: Option<&str>,
        now: u64,
    ) -> Result<Learned, SkillError> {
        let t = template(phrase);
        let plan: Vec<String> = lines.iter().map(|l| slotted(l, &t.values)).collect();
        if check.is_some_and(unfit_line) || momentary(&t.text, &plan, true) {
            return Err(SkillError::Unfit);
        }
        self.change(|book| {
            let learned = if let Some(i) = book.doubted(app, &t.key, false) {
                if book.skills[i].rejects(&plan) {
                    return Err(SkillError::Unfit);
                }
                book.replace_doubted(i, phrase, app, lines, false, now)?
            } else {
                book.put(phrase, app, lines, false, now)?
            };
            let found = |s: &&mut Skill| *s.app == *app && *s.key == *t.key;
            if let Some(s) = book.skills.iter_mut().find(found) {
                s.taught = true;
                s.proof = PROOF;
                s.check = check.map(|c| slotted(c, &t.values).into());
            }
            book.persist()?;
            Ok(learned)
        })
    }

    /// Выученное на заданиях в программе `app`, по строке «просьба: способ», не больше `limit`
    /// строк: подсказка мозгу для похожего дела. Первыми те, у чьих просьб больше общих слов с
    /// `wish`, потом самые полезные.
    #[must_use]
    pub fn taught_for(&self, app: &str, wish: &str, limit: usize) -> Vec<String> {
        let wish = template(wish).key;
        let common = |s: &Skill| {
            let known = |w: &&str| *w != "#" && wish.split(' ').any(|n| n == *w);
            s.key.split(' ').filter(known).count()
        };
        let mut v: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|s| s.taught && *s.app == *app && s.health() > 0 && !self.refused(s, app))
            .collect();
        v.sort_by_cached_key(|s| std::cmp::Reverse((common(s), s.uses, s.used_at)));
        v.into_iter()
            .take(limit)
            .map(|s| format!("{}: {}", s.phrase, s.lines.join("; ")))
            .collect()
    }

    /// Способы, которыми уже получались похожие просьбы, по строке «просьба: способ», ближайшие
    /// первыми, не больше `limit` разных. Сама книга по ним ничего не исполняет: похожая просьба
    /// бывает другим делом, выбирает и подставляет своё мозг.
    #[must_use]
    pub fn alike(&self, wish: &str, app: &str, limit: usize) -> Vec<String> {
        let here: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|s| s.fits(app) && s.health() > 0 && !self.refused(s, app))
            .collect();
        let phrases: Vec<&str> = here.iter().map(|s| &*s.phrase).collect();
        let mut ways: Vec<&Skill> = Vec::with_capacity(limit);
        for i in crate::alike::nearest(&template(wish).text, &phrases) {
            if ways.len() == limit {
                break;
            }
            // Один и тот же способ под разными просьбами показывается один раз.
            if let Some(s) = here.get(i)
                && !ways.iter().any(|w| w.lines == s.lines)
            {
                ways.push(s);
            }
        }
        ways.into_iter()
            .map(|s| format!("{}: {}", s.phrase, s.lines.join("; ")))
            .collect()
    }

    /// Отверг ли хозяин этот способ, пусть и под другой просьбой: мозгу он больше не советуется.
    fn refused(&self, way: &Skill, app: &str) -> bool {
        let known = |s: &Skill| s.fits(app) && s.rejected.contains(&way.lines);
        self.skills.iter().any(known)
    }

    fn put(
        &mut self,
        phrase: &str,
        app: &str,
        lines: &[&str],
        anywhere: bool,
        now: u64,
    ) -> Result<Learned, SkillError> {
        let t = template(phrase);
        if t.key.is_empty()
            || lines.is_empty()
            || lines.len() > MAX_LINES
            || lines.iter().any(|l| unfit_line(l))
        {
            return Err(SkillError::Unfit);
        }
        let mut stored: Vec<Box<str>> = Vec::with_capacity(lines.len());
        for l in lines {
            stored.push(slotted(l, &t.values).into());
        }
        if let Some(i) = self
            .skills
            .iter()
            .position(|s| *s.app == *app && *s.key == *t.key)
        {
            let same = self.skills[i].lines == stored;
            let s = &mut self.skills[i];
            if same {
                s.uses = s.uses.saturating_add(1);
                s.used_at = now;
                s.anywhere |= anywhere;
                s.proof = s.proof.max(SEEN);
            } else {
                s.lines = stored;
                s.anywhere = anywhere;
                s.proof = SEEN;
                s.uses = 1;
                s.fails = 0;
                s.used_at = now;
                s.taught = false;
                s.check = None;
            }
            self.persist()?;
            return Ok(if same {
                Learned::Seen
            } else {
                Learned::Replaced
            });
        }
        let skill = Skill {
            key: t.key.into(),
            phrase: t.text.into(),
            app: app.into(),
            anywhere,
            lines: stored,
            uses: 1,
            fails: 0,
            learned_at: now,
            used_at: now,
            taught: false,
            proof: SEEN,
            check: None,
            doubted: false,
            fixes: 0,
            rejected: Vec::new(),
        };
        let evicted = self.skills.len() >= MAX_SKILLS;
        if evicted {
            evict_one(&mut self.skills);
        }
        self.skills.push(skill);
        if evicted {
            self.persist()?;
        } else if let Some(store) = &self.store
            && let Some(last) = self.skills.last()
        {
            store.append(last)?;
            self.seen = store.stamp();
        }
        Ok(Learned::New)
    }

    /// Найти навык для фразы в программе `app`. Кроме значений, фраза обязана совпасть вся:
    /// ослышки прощает сам ключ, а похожая фраза это другое дело («включи» и «выключи»).
    pub fn lookup(&mut self, phrase: &str, app: &str) -> Option<Hit> {
        let t = template(phrase);
        if t.key.is_empty() {
            return None;
        }
        self.sync();
        // Слитно или раздельно («что-нибудь») слышится по-разному.
        let same = |s: &&Skill| {
            s.fits(app) && s.health() > 0 && joined(&s.key, &t.key) && !names_another(s, &t.text)
        };
        // Выученное в самой этой программе ближе того, что годится везде.
        let s = self.skills.iter().filter(same).min_by_key(|s| s.anywhere)?;
        let lines = s
            .lines
            .iter()
            .map(|l| fill(l, &t.values))
            .collect::<Option<Vec<String>>>()?;
        let check = match &s.check {
            Some(c) => Some(fill(c, &t.values)?),
            None => None,
        };
        Some(Hit {
            lines,
            check,
            phrase: s.phrase.to_string(),
            taught: s.taught,
            fresh: !s.taught && s.uses <= 1,
            app: s.app.clone(),
            key: s.key.clone(),
        })
    }

    /// Навык удался: учесть и обновить время.
    ///
    /// # Errors
    /// Ввод-вывод: книга не прочиталась или не записалась.
    pub fn record_success(&mut self, hit: &Hit, now: u64) -> Result<(), SkillError> {
        self.change(|book| {
            if let Some(s) = book.find_mut(hit) {
                s.uses = s.uses.saturating_add(1);
                s.used_at = now;
            }
            book.persist()
        })
    }

    /// Навык подвёл: счёт сбоев растёт; если здоровье ушло в ноль, навык удаляется.
    /// Возвращает `true`, если удалён.
    ///
    /// # Errors
    /// Ввод-вывод: книга не прочиталась или не записалась.
    pub fn record_failure(&mut self, hit: &Hit) -> Result<bool, SkillError> {
        self.change(|book| {
            let mut removed = false;
            if let Some(i) = book.position(hit) {
                book.skills[i].fails = book.skills[i].fails.saturating_add(1);
                if book.skills[i].health() <= 0 {
                    book.skills.remove(i);
                    removed = true;
                }
            }
            book.persist()?;
            Ok(removed)
        })
    }

    /// Забыть навык, найденный ранее.
    ///
    /// # Errors
    /// Ввод-вывод: книга не прочиталась или не записалась.
    pub fn forget(&mut self, hit: &Hit) -> Result<bool, SkillError> {
        self.change(|book| {
            let Some(i) = book.position(hit) else {
                return Ok(false);
            };
            book.skills.remove(i);
            book.persist()?;
            Ok(true)
        })
    }

    /// Забыть навык по фразе и программе: ровно тот, что выучен для этой фразы.
    ///
    /// # Errors
    /// Ввод-вывод: книга не прочиталась или не записалась.
    pub fn forget_phrase(&mut self, phrase: &str, app: &str) -> Result<bool, SkillError> {
        let key = template(phrase).key;
        self.change(|book| {
            let same = |s: &Skill| *s.app == *app && *s.key == *key;
            let Some(i) = book.skills.iter().position(same) else {
                return Ok(false);
            };
            book.skills.remove(i);
            book.persist()?;
            Ok(true)
        })
    }

    /// Шаблоны фраз навыков программы `app`, самые полезные первыми, не больше `limit`.
    #[must_use]
    pub fn phrases_for(&self, app: &str, limit: usize) -> Vec<&str> {
        let mut v: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|s| *s.app == *app && s.health() > 0)
            .collect();
        v.sort_by_key(|s| std::cmp::Reverse((s.uses, s.used_at)));
        v.into_iter().take(limit).map(|s| &*s.phrase).collect()
    }

    /// Шаблоны фраз всех живых навыков (для словаря горячих слов слуха).
    pub fn all_phrases(&self) -> impl Iterator<Item = &str> {
        self.skills
            .iter()
            .filter(|s| s.health() > 0)
            .map(|s| &*s.phrase)
    }

    fn position(&self, hit: &Hit) -> Option<usize> {
        self.skills
            .iter()
            .position(|s| s.app == hit.app && s.key == hit.key)
    }

    fn find_mut(&mut self, hit: &Hit) -> Option<&mut Skill> {
        let i = self.position(hit)?;
        self.skills.get_mut(i)
    }
}

/// Звучит одинаково, а названо другое: «выбери том» и «выбери дом». Слово способа, которого нет в
/// новой фразе, стоит в его же строках: он сделал бы дело с прежним.
fn names_another(s: &Skill, text: &str) -> bool {
    // «Ещё» и «еще», «автосумма» и «авто сумма» это одно слово, «word» и «ворд» тоже.
    let plain = |t: &str| t.to_lowercase().replace('ё', "е");
    let whole: String = plain(text).split_whitespace().collect();
    let sound = |w: &str| {
        let mut key = String::new();
        phonetic_key(w, &mut key);
        key
    };
    let spelt = |w: &str| {
        text.split(' ')
            .any(|n| n.is_ascii() != w.is_ascii() && sound(n) == sound(w))
    };
    s.phrase
        .split(' ')
        .filter(|w| w.chars().count() > 2 && !w.starts_with('{'))
        .filter(|w| !whole.contains(&plain(w)))
        .filter(|w| !spelt(w))
        .any(|w| s.lines.iter().any(|l| l.to_lowercase().contains(w)))
}

/// Один ли это ключ, если не смотреть на пробелы.
fn joined(a: &str, b: &str) -> bool {
    a.chars()
        .filter(|c| *c != ' ')
        .eq(b.chars().filter(|c| *c != ' '))
}

/// Строка с номерами параметров вместо значений.
fn slotted(line: &str, values: &[String]) -> String {
    let mut line = line.trim().to_owned();
    // Одинаковые значения получают номер первого: подстановка однозначна.
    for (n, v) in values.iter().enumerate() {
        let first = values.iter().position(|x| x == v).unwrap_or(n);
        line = parametrize(&line, v, first);
    }
    line
}

/// Строка плана не годится в навык.
fn unfit_line(line: &str) -> bool {
    let l = line.trim();
    l.is_empty()
        || l.chars().count() > MAX_LINE_CHARS
        || l.chars().any(|c| c.is_control() || c == '{' || c == '}')
}

/// Убрать записи с повторным (программа, ключ): остаётся последняя.
fn dedupe(skills: &mut Vec<Skill>) {
    let mut seen = std::collections::HashSet::new();
    let mut keep = Vec::with_capacity(skills.len());
    for s in skills.drain(..).rev() {
        if seen.insert((s.app.clone(), s.key.clone())) && (s.doubted || s.health() > 0) {
            keep.push(s);
        }
    }
    keep.reverse();
    *skills = keep;
}

/// Вытеснить наименее полезный навык: меньше удач, затем старее.
fn evict_one(skills: &mut Vec<Skill>) {
    if let Some(i) = skills
        .iter()
        .enumerate()
        .min_by_key(|(_, s)| (s.uses, s.used_at))
        .map(|(i, _)| i)
    {
        skills.remove(i);
    }
}

#[cfg(test)]
mod tests;
