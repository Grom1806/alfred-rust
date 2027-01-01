//! Что помнит копия: область листа, добавленное заданием и вид отмены.

use super::super::{Val, deck_undo};
use crate::ops::address;
use std::hash::Hash;
use std::path::PathBuf;

/// Прямоугольник листа: строка и столбец начала, высота и ширина.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::drive) struct Area {
    pub(in crate::drive) top: u32,
    pub(in crate::drive) left: u32,
    pub(in crate::drive) rows: u32,
    pub(in crate::drive) cols: u32,
}

impl Area {
    pub(in crate::drive) fn span(self) -> String {
        let first = address(self.left, self.top);
        if self.rows == 1 && self.cols == 1 {
            return first;
        }
        let last = address(self.left + self.cols - 1, self.top + self.rows - 1);
        format!("{first}:{last}")
    }

    /// Части `now` ниже и правее прежней области: то, что появилось после копии.
    pub(super) fn beyond(self, now: Self) -> impl Iterator<Item = Self> {
        let bottom = self.top + self.rows;
        let right = self.left + self.cols;
        let now_bottom = now.top + now.rows;
        let now_right = now.left + now.cols;
        let part = |top: u32, end: u32, left: u32, to: u32| {
            (end > top && to > left).then(|| Self {
                top,
                left,
                rows: end - top,
                cols: to - left,
            })
        };
        // Выше и ниже прежнего — на всю нынешнюю ширину, по бокам — на прежнюю высоту.
        let (mid_top, mid_end) = (self.top.max(now.top), bottom.min(now_bottom));
        [
            part(now.top, self.top.min(now_bottom), now.left, now_right),
            part(bottom.max(now.top), now_bottom, now.left, now_right),
            part(mid_top, mid_end, now.left, self.left.min(now_right)),
            part(mid_top, mid_end, right.max(now.left), now_right),
        ]
        .into_iter()
        .flatten()
    }
}

/// Что задание добавило на лист хозяина и чего копия ячеек не уберёт.
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)]
pub(in crate::drive) struct Added {
    /// Свои таблицы Excel по именам: таблицу хозяина не разбираем.
    pub(in crate::drive) lists: Vec<String>,
    /// Диаграммы по именам.
    pub(in crate::drive) charts: Vec<String>,
    /// Задание добавило правила цвета на лист, где не было ни одного.
    pub(in crate::drive) own_rules: bool,
    /// Диапазоны, где задание поставило проверку ввода.
    pub(in crate::drive) ruled: Vec<String>,
    /// Перестройки листа по порядку: возвращаются обратным ходом, иначе ссылки с других листов
    /// остались бы сдвинутыми.
    pub(in crate::drive) steps: Vec<Step>,
    /// Новое имя листа, если задание его переименовало.
    pub(in crate::drive) renamed: Option<String>,
    /// Копии листа: имя и метка ([`mark`]) сразу после создания.
    pub(in crate::drive) copies: Vec<(String, u64)>,
    /// Была ли сетка до задания, если оно её меняло.
    pub(in crate::drive) gridlines: Option<bool>,
    /// Просили одну страницу, а вписано только по ширине.
    pub(in crate::drive) width_only: bool,
    /// Настройки печати, какими были до задания.
    pub(in crate::drive) page: Vec<(&'static str, Kept)>,
    /// Задание поставило отбор строк.
    pub(in crate::drive) filtered: bool,
    /// Задание по просьбе сняло отбор хозяина: его условия вернуть нечем.
    pub(in crate::drive) unfiltered: bool,
    /// Имя нового листа было занято: он назван иначе.
    pub(in crate::drive) other_name: bool,
    /// Книга открыта только для чтения (файл занят другим или защищён).
    pub(in crate::drive) read_only: bool,
    /// Пустой лист хозяина доведён кодом: ширины возвращаются по всей занятой области.
    pub(in crate::drive) polished: bool,
    /// Отделка закрепила на нём шапку.
    pub(in crate::drive) frozen: bool,
}

/// Прежнее значение настройки печати.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::drive) enum Kept {
    Bool(bool),
    Int(i32),
    Num(f64),
    Str(String),
}

impl Kept {
    pub(in crate::drive) fn read<O>(value: &Val<O>) -> Option<Self> {
        Some(match value {
            Val::Bool(v) => Self::Bool(*v),
            Val::Int(v) => Self::Int(*v),
            Val::Num(v) => Self::Num(*v),
            Val::Str(v) => Self::Str(v.clone()),
            _ => return None,
        })
    }

    pub(super) fn val<O>(&self) -> Val<O> {
        match self {
            Self::Bool(v) => Val::Bool(*v),
            Self::Int(v) => Val::Int(*v),
            Self::Num(v) => Val::Num(*v),
            Self::Str(v) => Val::Str(v.clone()),
        }
    }
}

/// Перестройка листа.
#[derive(Debug, Clone)]
pub(in crate::drive) enum Step {
    /// «Rows» или «Columns» и диапазон.
    Inserted(&'static str, String),
    Deleted(&'static str, String),
    /// Столбцы спрятаны или показаны; что было до этого.
    Hidden(String, bool),
    /// Столбец таблицы (строки `top..=bottom`) переставлен из `from` перед `to`.
    Moved {
        top: u32,
        bottom: u32,
        from: u32,
        to: u32,
    },
}

impl Added {
    pub(super) fn merge(&mut self, more: &Self) {
        self.lists.extend_from_slice(&more.lists);
        self.charts.extend_from_slice(&more.charts);
        self.steps.extend_from_slice(&more.steps);
        self.renamed = more.renamed.clone().or_else(|| self.renamed.take());
        self.filtered |= more.filtered;
        self.own_rules |= more.own_rules;
        self.ruled.extend_from_slice(&more.ruled);
        for (name, mark) in &more.copies {
            // Тот же лист дописан: метка у него новая.
            match self.copies.iter_mut().find(|(n, _)| n == name) {
                Some(known) => known.1 = *mark,
                None => self.copies.push((name.clone(), *mark)),
            }
        }
        self.gridlines = self.gridlines.or(more.gridlines);
        for (name, was) in &more.page {
            if !self.page.iter().any(|(n, _)| n == name) {
                self.page.push((name, was.clone()));
            }
        }
        self.unfiltered |= more.unfiltered;
        self.other_name |= more.other_name;
        self.width_only |= more.width_only;
        self.read_only |= more.read_only;
        self.polished |= more.polished;
        self.frozen |= more.frozen;
    }
}

impl Undo {
    /// Книга и нынешнее имя листа.
    pub(super) fn place(&self) -> Option<(&str, &str)> {
        match self {
            Self::Table { taken, added } => {
                let sheet = added.renamed.as_deref().unwrap_or(&taken.sheet);
                Some((&taken.book, sheet))
            }
            Self::NewBook { book, sheet, .. } => Some((book, sheet)),
            Self::Deck(_) => None,
        }
    }
}

/// Копия, снятая перед правками, ещё не подтверждённая итогом.
#[derive(Debug, Clone)]
pub(in crate::drive) struct Pending {
    pub(super) path: PathBuf,
    pub(super) book: String,
    pub(super) sheet: String,
    pub(super) before: Area,
    /// Форматы чисел до правок: копия в формате `OpenDocument` переписывает их по-своему.
    pub(super) formats: Vec<(Area, String)>,
}

#[derive(Debug, Clone)]
pub(super) struct Backup {
    pub(super) id: u64,
    pub(super) offered: bool,
    pub(super) undo: Undo,
    /// Отпечаток листа после работы.
    pub(super) after: u64,
}

#[derive(Debug, Clone)]
pub(super) enum Undo {
    /// Убрать свои слайды или свою новую презентацию.
    Deck(deck_undo::Built),
    /// Вернуть прежнюю таблицу из копии и убрать добавленное.
    Table { taken: Pending, added: Added },
    /// Убрать книгу, созданную этим же заданием.
    NewBook {
        book: String,
        sheet: String,
        sheets: f64,
    },
}
