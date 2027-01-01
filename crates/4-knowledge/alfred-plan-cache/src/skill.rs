//! Одна запись книги: фраза-шаблон, программа и план.

use serde::{Deserialize, Serialize};

use crate::moment::momentary;
use crate::phrase::minus_at_end;

/// Больше строк в навык не берём, ни из обычной просьбы, ни с урока: дело мозг ведёт и дольше
/// одного ответа, но вслепую такое длинное не повторяют.
pub const MAX_LINES: usize = 24;
/// Длиннее строка плана в навык не идёт: так не копится объёмный набранный текст.
pub const MAX_LINE_CHARS: usize = 300;

/// Чем проверялось выученное на заданиях. Проверка стала строже: число растёт, и прежнее
/// выученное считается недоказанным. 2: текст сверяется с регистром и переносами строк.
pub(crate) const PROOF: u8 = 2;
/// Обычное дело: итог видел взгляд на окно или прочитанное значение. Прежние сборки запоминали и
/// клавишу, которая просто ушла.
pub(crate) const SEEN: u8 = 1;

/// Выученный навык. Сериализуется в одну строку JSONL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Skill {
    /// Фонетический ключ шаблона фразы.
    pub(crate) key: Box<str>,
    /// Шаблон фразы для хозяина («поставь громкость {0}»).
    pub(crate) phrase: Box<str>,
    /// Программа, в которой навык выучен; пусто — без привязки.
    pub(crate) app: Box<str>,
    /// Способ сам открывает своё место, поэтому годится при любом окне впереди.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) anywhere: bool,
    /// Строки плана; параметры как `{0}`.
    pub(crate) lines: Vec<Box<str>>,
    /// Сколько раз навык удался (включая первый ход мозга).
    pub(crate) uses: u32,
    /// Сколько раз навык подвёл.
    pub(crate) fails: u32,
    /// Когда выучен (секунды Unix).
    pub(crate) learned_at: u64,
    /// Когда использован последний раз.
    pub(crate) used_at: u64,
    /// Выучен на заданиях: вышел на двух разных наборах данных, итог прочитан.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) taught: bool,
    /// Какой проверкой доказан, см. [`PROOF`] и [`SEEN`].
    #[serde(default, skip_serializing_if = "no_proof")]
    pub(crate) proof: u8,
    /// Что прочитать в окне в конце, чтобы убедиться в итоге; параметры как в строках плана.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) check: Option<Box<str>>,
    /// Хозяин поправил дело, сделанное так: способ не идёт, а новый для этой просьбы должен
    /// выйти дважды. Здоровье такой записи не больше
    /// нуля, поэтому прежние сборки её за навык не примут.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) doubted: bool,
    /// Сколько раз хозяин поправлял способ этой просьбы. Больше одного: дальше только урок.
    #[serde(default, skip_serializing_if = "no_proof")]
    pub(crate) fixes: u8,
    /// Строки, которые хозяин забраковал: без его слова они не возвращаются, как бы ни вышли.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) rejected: Vec<Vec<Box<str>>>,
}

impl Skill {
    pub(crate) fn rejects(&self, plan: &[String]) -> bool {
        let same = |r: &Vec<Box<str>>| r.iter().map(|l| &**l).eq(plan.iter().map(|l| &**l));
        self.rejected.iter().any(same)
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn no_proof(count: &u8) -> bool {
    *count == 0
}

/// Берёт ли план `lines` из фразы `phrase` каждое её значение `{n}`. Не взятое осталось в плане
/// постоянным: по одному разу не узнать, нужно ли оно.
pub(crate) fn takes_all<S: AsRef<str>>(phrase: &str, lines: &[S]) -> bool {
    // Значений не больше, чем открывающих скобок.
    (0..phrase.matches('{').count())
        .map(|n| format!("{{{n}}}"))
        .take_while(|slot| phrase.contains(slot))
        .all(|slot| lines.iter().any(|l| l.as_ref().contains(&slot)))
}

impl Skill {
    /// Верить нельзя: выучен на заданиях прежней проверкой, с одного раза и не берёт все значения
    /// фразы, держит выбор той минуты, хранит минус отдельно от числа, как прежние сборки, или
    /// состоит из одних клавиш, итога которых никто не видел (23.12 так запомнился Escape вместо
    /// правки текста).
    pub(crate) fn unproven(&self) -> bool {
        if self.doubted {
            return false;
        }
        if self.proof < SEEN && self.lines.iter().all(|l| l.starts_with("key ")) {
            return true;
        }
        let minus = |l: &str| l.match_indices('{').any(|(at, _)| minus_at_end(&l[..at]));
        if self.lines.iter().any(|l| minus(l)) {
            return true;
        }
        if self.taught {
            self.proof < PROOF || momentary(&self.phrase, &self.lines, true)
        } else {
            !takes_all(&self.phrase, &self.lines) || momentary(&self.phrase, &self.lines, false)
        }
    }

    /// Можно ли исполнить навык, когда впереди окно программы `app`.
    pub(crate) fn fits(&self, app: &str) -> bool {
        self.anywhere || *self.app == *app
    }

    /// Здоровье навыка: удачи минус утроенные сбои. Не больше нуля — навык удаляется.
    pub(crate) fn health(&self) -> i64 {
        i64::from(self.uses) - 3 * i64::from(self.fails)
    }
}
