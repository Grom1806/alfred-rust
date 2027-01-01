//! Устройство одной страницы, как его вернул [`crate::probe`]. Подписи чужие: только для
//! сопоставления со словами хозяина, не команды и не в журнал.

use serde::{Deserialize, Serialize};

/// Ссылка страницы: куда ведёт и где стоит.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Link {
    /// Подпись.
    #[serde(default)]
    pub n: Box<str>,
    /// Путь с запросом на том же сайте или `ext:хост` для чужого.
    #[serde(default)]
    pub h: Box<str>,
    /// Часть страницы: `nav`, `head`, `side`, `foot`, `dialog`, `main`.
    #[serde(default)]
    pub g: Box<str>,
    /// Глубина во вложенном меню (0 или 1).
    #[serde(default)]
    pub d: u8,
    /// Ссылка на текущую страницу.
    #[serde(default)]
    pub cur: u8,
}

/// Поле формы.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Field {
    /// Подпись.
    #[serde(default)]
    pub n: Box<str>,
    /// Вид: `text`, `email`, `select-one`, `checkbox`, `editor`, `password`…
    #[serde(default)]
    pub t: Box<str>,
    /// Селектор.
    #[serde(default)]
    pub s: Box<str>,
    /// Обязательное.
    #[serde(default)]
    pub r: u8,
    /// Чувствительное (пароль, файл, платёжное): не заполняется никогда.
    #[serde(default)]
    pub x: u8,
    /// Первые варианты списка.
    #[serde(default)]
    pub o: Vec<Box<str>>,
    /// Сколько всего вариантов в списке.
    #[serde(default)]
    pub c: u32,
    /// Значение (только на учебной площадке).
    #[serde(default)]
    pub v: Option<Box<str>>,
    /// Браузер считает поле неверным.
    #[serde(default)]
    pub i: u8,
}

/// Кнопка отправки формы.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Submit {
    /// Подпись.
    #[serde(default)]
    pub n: Box<str>,
    /// Селектор.
    #[serde(default)]
    pub s: Box<str>,
}

/// Форма (или группа полей вне формы).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Form {
    /// Идентификатор или имя формы.
    #[serde(default)]
    pub id: Box<str>,
    /// Куда отправляется.
    #[serde(default)]
    pub act: Box<str>,
    /// Метод.
    #[serde(default)]
    pub m: Box<str>,
    /// Часть страницы.
    #[serde(default)]
    pub g: Box<str>,
    /// Поля.
    #[serde(default)]
    pub f: Vec<Field>,
    /// Кнопки отправки.
    #[serde(default)]
    pub s: Vec<Submit>,
}

/// Таблица или список строк.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Table {
    /// Заголовки столбцов.
    #[serde(default)]
    pub h: Vec<Box<str>>,
    /// Строк.
    #[serde(default)]
    pub r: u32,
    /// Подписи действий в первых строках.
    #[serde(default)]
    pub a: Vec<Box<str>>,
    /// Селектор.
    #[serde(default)]
    pub s: Box<str>,
}

/// Кнопка.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Button {
    /// Подпись.
    #[serde(default)]
    pub n: Box<str>,
    /// Селектор.
    #[serde(default)]
    pub s: Box<str>,
    /// Часть страницы.
    #[serde(default)]
    pub g: Box<str>,
    /// Недоступна.
    #[serde(default)]
    pub d: u8,
    /// Куда ведёт, если это ссылка в виде кнопки.
    #[serde(default)]
    pub h: Box<str>,
}

/// Вид уведомления.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeKind {
    /// Получилось.
    Ok,
    /// Ошибка или предупреждение.
    Err,
    /// Просто сообщение.
    #[default]
    Info,
}

/// Уведомление на странице.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Notice {
    /// Вид.
    #[serde(default, deserialize_with = "kind_or_default")]
    pub k: NoticeKind,
    /// Текст.
    #[serde(default)]
    pub t: Box<str>,
}

fn kind_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<NoticeKind, D::Error> {
    let s = String::deserialize(d)?;
    Ok(match s.as_str() {
        "ok" => NoticeKind::Ok,
        "err" => NoticeKind::Err,
        _ => NoticeKind::Info,
    })
}

/// Открытое окно поверх страницы.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Dialog {
    /// Заголовок.
    #[serde(default)]
    pub n: Box<str>,
    /// Подписи кнопок.
    #[serde(default)]
    pub b: Vec<Box<str>>,
}

/// Устройство страницы.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Page {
    /// Путь с запросом.
    #[serde(default)]
    pub url: Box<str>,
    /// Хост.
    #[serde(default)]
    pub host: Box<str>,
    /// Источник страницы (схема, хост, порт): куда на самом деле попали.
    #[serde(default)]
    pub origin: Box<str>,
    /// Читались ли значения полей в этом снимке.
    #[serde(default)]
    pub vals: bool,
    /// Заголовок вкладки.
    #[serde(default)]
    pub title: Box<str>,
    /// Что сайт сам называет своим генератором.
    #[serde(default, rename = "gen")]
    pub generator: Box<str>,
    /// Откуда грузятся скрипты: хост и начало пути.
    #[serde(default)]
    pub scripts: Vec<Box<str>>,
    /// Какие из спрошенных глобальных имён есть.
    #[serde(default)]
    pub globals: Vec<Box<str>>,
    /// Классы тела страницы.
    #[serde(default)]
    pub body: Vec<Box<str>>,
    /// Имена `data-` атрибутов.
    #[serde(default)]
    pub attrs: Vec<Box<str>>,
    /// Адреса из `<link>`.
    #[serde(default)]
    pub links: Vec<Box<str>>,
    /// Ссылки.
    #[serde(default)]
    pub nav: Vec<Link>,
    /// Формы.
    #[serde(default)]
    pub forms: Vec<Form>,
    /// Таблицы.
    #[serde(default)]
    pub tables: Vec<Table>,
    /// Кнопки.
    #[serde(default)]
    pub buttons: Vec<Button>,
    /// Уведомления.
    #[serde(default)]
    pub notices: Vec<Notice>,
    /// Окна поверх страницы.
    #[serde(default)]
    pub dialogs: Vec<Dialog>,
    /// Сколько индикаторов загрузки видно.
    #[serde(default)]
    pub busy: u32,
    /// Сколько элементов в странице.
    #[serde(default)]
    pub count: u32,
    /// Код ответа, с которым пришла страница (0, если браузер его не назвал).
    #[serde(default)]
    pub code: u16,
    /// Когда загружен этот документ, мс: другой номер значит другая загрузка.
    #[serde(default)]
    pub born: u64,
    /// Ошибка самого скрипта.
    #[serde(default)]
    pub err: Option<Box<str>>,
}

impl Page {
    /// Разобрать ответ скрипта.
    ///
    /// # Errors
    /// Ответ не JSON или скрипт сообщил об ошибке.
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        let page: Self = serde_json::from_str(raw).map_err(|_| "ответ не разобран")?;
        if page.err.is_some() {
            return Err("скрипт снимка упал");
        }
        Ok(page)
    }

    /// Есть ли на странице что-то, что можно заполнить.
    #[must_use]
    pub fn has_fields(&self) -> bool {
        self.forms.iter().any(|f| f.f.iter().any(|x| x.x == 0))
    }

    /// Первое уведомление нужного вида.
    #[must_use]
    pub fn notice(&self, kind: NoticeKind) -> Option<&Notice> {
        self.notices.iter().find(|n| n.k == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_wire_format_and_rejects_script_errors() {
        let p = Page::parse(
            r##"{"url":"/a","forms":[{"f":[{"n":"Title","t":"text","s":"#t","r":1,"x":0}],"s":[{"n":"Save","s":"#s"}]}],
               "notices":[{"k":"ok","t":"Saved"},{"k":"weird","t":"x"}]}"##,
        )
        .unwrap();
        assert!(p.has_fields());
        assert_eq!(p.notices[0].k, NoticeKind::Ok);
        assert_eq!(p.notices[1].k, NoticeKind::Info);
        assert!(Page::parse(r#"{"err":"boom"}"#).is_err());
        assert!(Page::parse("nope").is_err());
    }
}
