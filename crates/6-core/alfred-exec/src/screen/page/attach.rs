//! «Приложи сочинение»: файл хозяина в форму на странице его браузера.
//!
//! Правила:
//! - какой файл, решает хозяин: он его назвал, или это последнее, что Альфред сам сделал по его
//!   просьбе. Это сверяет слой хода, здесь имя уже разрешено;
//! - нажимается только место для файла. Кнопку «Сдать» и «Отправить» нажимает хозяин;
//! - банк, пароли, переписка, частное окно и идущая проверка закрыты;
//! - «приложил» говорится, когда имя файла появилось на странице.

use std::time::Duration;

use alfred_desktop::{DIALOG, Desktop, OwnerHand, UiElement, UiHands, UiOp, UiQuery, UiRole};
use alfred_domain::{ActionOutcome, Guard, Proof, Reversibility, WindowRef, found_on_site};
use alfred_pocket::Site;

use super::address::{Address, message_field, password_field};
use super::form::{searches, writable};
use super::names_passwords;
use super::sign_in::{Blind, SignedIn, SiteFront};
use crate::aim::clicks;
use crate::services::{Detail, HandsError};
use crate::world::{done, failed, missing};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько ждём окно выбора файла после нажатия.
const OPENS: Duration = Duration::from_secs(6);
/// Столько ждём, пока окно закроется.
const CLOSES: Duration = Duration::from_secs(3);
/// Столько страница принимает файл: большие она сперва загружает.
const TAKES: Duration = Duration::from_secs(12);
const STEP: Duration = Duration::from_millis(250);
/// Кнопка страницы и пункт её меню («С этого устройства»).
const PRESSES: usize = 2;
/// Начала имени хватает: длинные имена страницы сокращают.
const KEY_CHARS: usize = 12;
/// Имя короче ищется целиком, с расширением.
const SHORT: usize = 4;

/// Поля и кнопки окна выбора файла: одни во всех версиях и языках Windows.
const FILE_NAME: &str = "1148";
const OK: &str = "1";
const CANCEL: &str = "2";

/// Что стоит у пустого поля файла: так его подписывает сам браузер.
const EMPTY: &[&str] = &[
    "no file",
    "файл не выбран",
    "keine datei",
    "keine ausgewählt",
];
/// Поле файла самой страницы.
const FIELD: &[&str] = &[
    "choose file",
    "browse",
    "выберите файл",
    "выбрать файл",
    "обзор",
    "datei auswählen",
    "dateien auswählen",
    "durchsuchen",
];
/// Кнопка, которая его открывает.
const ATTACH: &[&str] = &[
    "attach",
    "upload",
    "add file",
    "прикреп",
    "прилож",
    "добавить файл",
    "загрузить файл",
    "загрузить работу",
    "anhängen",
    "anhang",
    "hochladen",
    "datei hinzufügen",
];
/// Пункт меню: файл лежит на этом компьютере, а не в облаке.
const DEVICE: &[&str] = &["device", "computer", "устройств", "компьютер", "gerät"];

/// Страница назвала файл, но не взяла его.
const NOT_LIKED: &[&str] = &[
    "не поддерж",
    "слишком",
    "ошибк",
    "не удалось",
    "error",
    "fail",
    "too large",
    "not supported",
    "not allowed",
    "fehler",
    "zu groß",
    "nicht unterstützt",
];

const NO_PAGE: &str = "впереди нет страницы сайта, куда прикладывать";
const NO_PLACE: &str = "места для файла на странице не вижу";
const MANY_PLACES: &str = "мест для файла несколько, нужна подпись кнопки";
const NO_CHOOSER: &str = "окно выбора файла не открылось";
const NOT_TAKEN: &str = "окно выбора файла его не приняло";
const CLOSED: &str = "банк, пароли и переписка: туда файл прикладывает только хозяин";
const PRIVATE: &str = "это частное окно, файл туда прикладывает только хозяин";
const PLAIN: &str = "у страницы нет https: файл на ней виден посторонним";
const EXAM: &str = "идёт проверка, во время неё не помогаю";
const SECRET: &str = "судя по имени, там пароли, такой файл не прикладываю";
const SENDS: &str = "эта кнопка отправляет, её нажимает хозяин";
/// Второй раз приложилось бы то же самое.
const UNSEEN: &str = "файл выбрал, но на странице его не вижу: посмотрите сами";

/// Окно выбора файла, которое открыла страница.
struct Chooser {
    window: WindowRef,
    name: UiElement,
}

/// Приложить файл `query` к странице впереди; пусто: последнее, что Альфред сделал сам. `place`: подпись
/// кнопки, если мест несколько.
pub(crate) fn attach<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    query: &str,
    place: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    let (Some(files), Some(hands)) = (ex.files.as_deref(), ex.hands.as_deref()) else {
        return missing("файлы");
    };
    let hand = ex.desktop.owner_hand();
    let front = match open_page(ex) {
        Ok(front) => front,
        Err(why) => return refused(why),
    };
    let path = match files.place(query) {
        Ok(path) => path,
        Err(e) => {
            ex.name_several(files, query, false, Some(&e));
            return failed(e);
        }
    };
    let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
    if names_passwords(name) {
        return refused(SECRET);
    }
    let work = Work {
        ex,
        hands,
        hand,
        cancel,
    };
    let key = key(name);
    let shown = work.shown(&front, &key);
    let chosen = work
        .open(&front, place)
        .and_then(|chooser| work.choose(&chooser, &path));
    match chosen {
        Err(_) if cancel.is_cancelled() => ActionOutcome::Cancelled {
            before_start: false,
            observed: None,
        },
        Err(why) => refused(why),
        Ok(()) if work.appears(&front, &key, shown) => {
            ex.put_detail(Detail::Attached(name.into()));
            done("web", Proof::StateRead)
        }
        Ok(()) => refused(UNSEEN),
    }
}

fn refused(why: &'static str) -> ActionOutcome {
    failed(HandsError::Refused(why))
}

/// Начало имени файла без расширения, как его ищем на странице.
fn key(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    // «1.pdf» и «cv.pdf»: одна цифра или две буквы найдутся на любой странице.
    if stem.chars().count() < SHORT {
        return name.to_lowercase();
    }
    let start: String = stem.chars().take(KEY_CHARS).collect();
    start.trim().to_lowercase()
}

/// Страница впереди, если прикладывать к ней можно.
fn open_page<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
) -> Result<SiteFront, &'static str> {
    let front = ex.site_front().map_err(|why| match why {
        Blind::Later => NO_PAGE,
        Blind::Stop(SignedIn::Bank) => CLOSED,
        Blind::Stop(_) => PRIVATE,
    })?;
    if Site::of_page(&front.url).is_none() {
        return Err(PLAIN);
    }
    let at = Address::Site(front.url.clone());
    if at.exam() {
        return Err(EXAM);
    }
    // Задание в учебном кабинете личным не считается: о нём просит сам хозяин.
    let personal = at.guards(&front.title, true).is_none_or(|guards| {
        let shut = [Guard::Bank, Guard::Secrets, Guard::Chats];
        guards.iter().any(|g| shut.contains(g))
    });
    // Поле «Сообщение» бывает и в форме обратной связи, но там оно не одно.
    let fields = || front.fields.iter().filter(|e| writable(e, front.page));
    let chat =
        fields().any(message_field) && fields().all(|e| message_field(e) || searches(&e.name));
    if personal || at.social() || chat || fields().any(password_field) {
        return Err(CLOSED);
    }
    Ok(front)
}

/// Подпись начинается с такого слова или содержит его.
fn says(name: &str, words: &[&str]) -> bool {
    let low = name.to_lowercase();
    words.iter().any(|w| low.contains(w))
}

struct Work<'a, D, C: Clock, L: IntentLog> {
    ex: &'a Executor<D, C, L>,
    hands: &'a dyn UiHands,
    hand: Option<OwnerHand>,
    cancel: &'a CancelToken,
}

impl<D: Desktop, C: Clock, L: IntentLog> Work<'_, D, C, L> {
    fn value(&self, window: WindowRef, el: &UiElement) -> String {
        let limit = self.ex.cfg.press_deadline;
        let state = self.hands.read(window, el, limit).ok();
        state
            .and_then(|s| s.value)
            .map_or_else(String::new, |v| v.to_lowercase())
    }

    /// Хозяин щёлкнул сам или сказал «стоп».
    fn go_on(&self) -> Result<(), &'static str> {
        let same = clicks(self.ex.desktop.owner_hand()) == clicks(self.hand);
        if same && !self.cancel.is_cancelled() {
            Ok(())
        } else {
            Err(alfred_desktop::MOUSE_TAKEN)
        }
    }

    /// Места для файла: с подписью `place`, иначе поля файла, а нет их, кнопки «Прикрепить».
    fn places<'e>(&self, front: &'e SiteFront, place: &str) -> Vec<&'e UiElement> {
        let pressed = |e: &&UiElement| {
            e.enabled
                && matches!(
                    e.role,
                    UiRole::Button | UiRole::MenuItem | UiRole::Hyperlink
                )
        };
        let all: Vec<&UiElement> = front.inside.iter().filter(pressed).collect();
        let of = |fits: &dyn Fn(&UiElement) -> bool| -> Vec<&'e UiElement> {
            all.iter().copied().filter(|e| fits(e)).collect()
        };
        if !place.is_empty() {
            let query = UiQuery::new(place, None);
            return of(&|e| query.matches(&e.name, e.role, &mut String::new()));
        }
        let button = |e: &UiElement| e.role == UiRole::Button;
        let fields = of(&|e| {
            button(e) && (says(&e.name, FIELD) || says(&self.value(front.window, e), EMPTY))
        });
        if fields.is_empty() {
            of(&|e| says(&e.name, ATTACH))
        } else {
            fields
        }
    }

    /// Нажать место для файла и дождаться окна выбора. Меню страницы («С этого устройства»)
    /// проходим по дороге.
    fn open(&self, front: &SiteFront, place: &str) -> Result<Chooser, &'static str> {
        let before = self.dialogs();
        let found = self.places(front, place);
        let mut press = match found[..] {
            [] => return Err(NO_PLACE),
            [one] => one.clone(),
            _ => return Err(MANY_PLACES),
        };
        for left in (0..PRESSES).rev() {
            if found_on_site(&press.name, press.role == UiRole::Hyperlink)
                != Reversibility::Reversible
            {
                return Err(SENDS);
            }
            self.go_on()?;
            let limit = self.ex.cfg.press_deadline;
            // Окно выбора держит нажатие до своего закрытия: срок здесь ещё не отказ.
            let pressed = self.hands.invoke(front.window, &press, limit);
            if matches!(pressed, Err(alfred_desktop::DesktopError::Refused(_))) {
                return Err(NO_CHOOSER);
            }
            let until = self.ex.clock.now().saturating_add(OPENS);
            let menu = loop {
                if let Some(chooser) = self.chooser(front.window, &before) {
                    return Ok(chooser);
                }
                if left > 0
                    && let Some(item) = self.in_menu(front)
                {
                    break item;
                }
                if self.ex.clock.now() >= until {
                    return Err(NO_CHOOSER);
                }
                self.go_on()?;
                self.ex.clock.sleep(STEP);
            };
            press = menu;
        }
        Err(NO_CHOOSER)
    }

    /// Появившийся после нажатия пункт «с этого компьютера».
    fn in_menu(&self, before: &SiteFront) -> Option<UiElement> {
        let now = self.ex.site_front().ok()?;
        let mut new = now.inside.into_iter().filter(|e| {
            e.enabled
                && matches!(e.role, UiRole::Button | UiRole::MenuItem | UiRole::ListItem)
                && says(&e.name, DEVICE)
                && before.inside.iter().all(|b| b.runtime_id != e.runtime_id)
        });
        new.next().filter(|_| new.next().is_none())
    }

    fn dialogs(&self) -> Vec<WindowRef> {
        self.ex.desktop.system_dialogs().unwrap_or_default()
    }

    /// Новое окно выбора файла той же программы, что и страница. Процесс у него бывает свой.
    fn chooser(&self, browser: WindowRef, before: &[WindowRef]) -> Option<Chooser> {
        let exe = |w| self.ex.desktop.window_exe(w).ok().flatten();
        let ours = exe(browser)?;
        self.dialogs().into_iter().find_map(|window| {
            let new = !before.contains(&window)
                && exe(window).is_some_and(|e| e.eq_ignore_ascii_case(&ours))
                && self.ex.desktop.window_class(window) == Ok(Some(DIALOG.into()));
            let name = new.then(|| self.part(window, UiRole::Edit, FILE_NAME))??;
            Some(Chooser { window, name })
        })
    }

    fn part(&self, window: WindowRef, role: UiRole, id: &str) -> Option<UiElement> {
        // Такие же номера бывают у файлов в списке этого окна, поэтому вместе с видом.
        let all = self
            .hands
            .find(window, &UiQuery::new("", Some(role)))
            .ok()?;
        all.into_iter().find(|e| *e.automation_id == *id)
    }

    /// Вписать полный путь и нажать «Открыть». Не вышло: окно закрываем за собой.
    fn choose(&self, chooser: &Chooser, path: &str) -> Result<(), &'static str> {
        let put = self.put(chooser, path);
        if put.is_err() && self.dialogs().contains(&chooser.window) {
            self.press(chooser, CANCEL);
        }
        put
    }

    fn put(&self, chooser: &Chooser, path: &str) -> Result<(), &'static str> {
        let (window, field) = (chooser.window, &chooser.name);
        self.go_on()?;
        let limit = self.ex.cfg.press_deadline;
        let written = self
            .hands
            .act(window, field, &UiOp::SetValue(path.into()), limit);
        if written.is_err() || self.value(window, field) != path.to_lowercase() {
            return Err(NOT_TAKEN);
        }
        self.go_on()?;
        self.press(chooser, OK);
        let until = self.ex.clock.now().saturating_add(CLOSES);
        while self.dialogs().contains(&window) {
            if self.ex.clock.now() >= until {
                return Err(NOT_TAKEN);
            }
            self.ex.clock.sleep(STEP);
        }
        Ok(())
    }

    /// Чем кончилось нажатие, видно по самому окну: оно закрывается.
    fn press(&self, chooser: &Chooser, id: &str) {
        if let Some(button) = self.part(chooser.window, UiRole::Button, id) {
            let limit = self.ex.cfg.press_deadline;
            let _ = self.hands.invoke(chooser.window, &button, limit);
        }
    }

    /// Сколько раз имя файла стоит на странице: подписью или в самом поле файла.
    fn shown(&self, front: &SiteFront, key: &str) -> usize {
        let has = |e: &&UiElement| {
            let name = e.name.to_lowercase();
            // «Ошибки.docx»: само имя файла отказом не считается.
            name.contains(key) && !says(&name.replace(key, ""), NOT_LIKED)
                || e.role == UiRole::Button && self.value(front.window, e).contains(key)
        };
        front.inside.iter().filter(has).count()
    }

    /// Появилось ли имя файла на той же странице.
    fn appears(&self, before: &SiteFront, key: &str, shown: usize) -> bool {
        let until = self.ex.clock.now().saturating_add(TAKES);
        loop {
            let now = self.ex.site_front().ok();
            let now = now.filter(|now| now.window == before.window);
            if now.is_some_and(|now| self.shown(&now, key) > shown) {
                return true;
            }
            if self.cancel.is_cancelled() || self.ex.clock.now() >= until {
                return false;
            }
            self.ex.clock.sleep(STEP);
        }
    }
}
