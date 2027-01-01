//! Что имел в виду хозяин по программе впереди: объекты, документ, выученные команды.

use super::TurnEngine;
use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, AppId, TabPlace, TurnEvent, WebTabOp};
use alfred_exec::{Clock, IntentLog};

/// Клавиша «играть» в описаниях программ: есть только у тех, где видео своё.
const PLAY_PAUSE: &str = "play_pause";

/// Что уже открыла эта фраза: от этого зависит, о чём её продолжение.
#[derive(Debug, Default)]
pub(crate) enum Opened {
    #[default]
    Nothing,
    App(AppId),
    Folder,
    /// Сайт, файл или страница: что там за поля, код не знает.
    Page,
}

impl Opened {
    pub(crate) fn note(&mut self, kind: &ActionKind) {
        *self = match kind {
            ActionKind::OpenApp { app } | ActionKind::FocusApp { app } => Self::App(app.clone()),
            ActionKind::OpenFile { folder: true, .. } => Self::Folder,
            ActionKind::OpenFile { .. }
            | ActionKind::OpenSite { .. }
            | ActionKind::OpenResult { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::WebTab {
                op: WebTabOp::New | WebTabOp::OpenIn { .. },
            } => Self::Page,
            _ => return,
        };
    }

    /// Продолжение, которое поймёт только тот, кто видит открытое. «Напиши Ивану привет» в
    /// переписке это чат и поле, а не набор букв, «последний файл» после папки лежит в ней, а в
    /// «напиши привет, сохрани» просьб две.
    fn needs_eyes(&self, kind: &ActionKind, said: &str) -> bool {
        use alfred_domain::SettingCmd::{TextScale, TextStep};
        match kind {
            ActionKind::TypeText { text } => {
                let ours = match self {
                    Self::Nothing => true,
                    Self::App(app) => !alfred_app_maps::enter_sends(app.as_str()),
                    Self::Folder | Self::Page => false,
                };
                !ours || alfred_intent::holds_request(text.as_str())
            }
            ActionKind::OpenFile { folder: false, .. }
            | ActionKind::FindFile { .. }
            | ActionKind::CopyFile { .. }
            | ActionKind::MoveFile { .. }
            | ActionKind::RenameFile { .. }
            | ActionKind::DeleteFile { .. } => matches!(self, Self::Folder),
            // «Открой блокнот, сделай шрифт побольше»: его шрифт, а не всей Windows.
            ActionKind::SetSetting(TextScale(_) | TextStep(_)) => {
                !matches!(self, Self::Nothing) && !alfred_intent::about_whole_screen(said)
            }
            _ => false,
        }
    }
}

/// Что делала прошлая часть фразы: `last` это её события.
fn done_by(last: &[TurnEvent]) -> Option<&ActionKind> {
    last.iter().find_map(|e| match e {
        TurnEvent::Intent { kind, .. } => Some(kind),
        _ => None,
    })
}

/// «Открой телеграм на втором экране»: место окна, которое открыла прошлая часть фразы (`last`, её
/// события). Открытое ещё по ходу речи хозяин мог уже сменить на другое: тогда годится только то,
/// что известно впереди, иначе двигалось бы чужое окно.
/// Или «… на пять минут» после «выключи звук».
pub(super) fn place_of_opened<'a>(
    last: &[TurnEvent],
    front_known: bool,
    rest: &'a str,
) -> Option<alfred_intent::Parsed<'a>> {
    let opened = done_by(last)?;
    let done = last.iter().all(|e| match e {
        TurnEvent::Outcome { outcome, .. } => outcome.is_success(),
        _ => true,
    });
    if !done {
        return None;
    }
    let early = last
        .iter()
        .any(|e| matches!(e, TurnEvent::EarlyReused { .. }));
    (front_known || !early)
        .then(|| alfred_intent::window_place(opened, rest))
        .flatten()
        // Срок выключенного от окна впереди не зависит.
        .or_else(|| alfred_intent::back_after(opened, rest))
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// «… дискорд и хром» после «открой телеграм»: названия без глагола, он у них тот же.
    pub(super) fn same_deed<'a>(
        &mut self,
        last: &[TurnEvent],
        rest: &'a str,
    ) -> Option<alfred_intent::Parsed<'a>> {
        self.parser.same_for(done_by(last)?, rest)
    }

    /// Продолжение фразы после её части с номером `index - 1`; первая часть ни от чего не зависит.
    pub(crate) fn clause_after<'a>(
        &mut self,
        opened: &Opened,
        index: usize,
        rest: &'a str,
        front_known: bool,
    ) -> Option<alfred_intent::Parsed<'a>> {
        self.next_clause(rest, front_known).filter(|p| {
            index == 0 || !(opened.needs_eyes(&p.kind, rest) || self.swaps(opened, &p.kind, rest))
        })
    }

    /// «Открой Impress и сделай презентацию»: программу хозяин уже назвал, а слово «презентация»
    /// назвало вещь, и код молча делал её в `PowerPoint`.
    fn swaps(&self, opened: &Opened, kind: &ActionKind, said: &str) -> bool {
        matches!((opened, kind), (Opened::App(app), ActionKind::Draw { app: Some(other), .. })
            if app != other
                && !alfred_domain::is_browser(app.as_str())
                && !alfred_intent::names_app_itself(said, other, self.parser.catalog()))
    }

    /// Очередная часть фразы. `front_known`: известно ли, что сейчас впереди.
    fn next_clause<'a>(
        &mut self,
        rest: &'a str,
        front_known: bool,
    ) -> Option<alfred_intent::Parsed<'a>> {
        if let Some(diary) = self.diary_window(rest) {
            return Some(diary);
        }
        let own = self.own_window_named(rest);
        if let Some((own, true)) = own {
            return Some(own);
        }
        front_known
            .then(|| self.office_command(rest))
            .flatten()
            .or_else(|| self.parser.parse(rest))
            .map(|p| self.own_or_front(p, rest))
            .filter(|p| !self.closes_another_player(&p.kind))
            .map(|p| self.player_or_editor(p, rest))
            .map(|p| self.page_or_windows(p, rest))
            .map(|p| self.same_dial(p, rest))
            .filter(|p| !self.about_document_text(&p.kind, rest))
            .filter(|p| !self.seeks_in_editor(&p.kind))
            .filter(|p| !self.by_guess(p))
            .filter(|p| !self.draws_here(&p.kind))
            .or_else(|| self.goes_on(rest))
            .or_else(|| self.by_windows(rest))
            .or_else(|| self.word_on_page(rest))
            .or_else(|| self.learned_command(rest))
            .or_else(|| own.map(|(own, _)| own))
    }

    /// «Найди слово вокзал» перед страницей: показать его умеет она сама. Нет его там: решает мозг.
    fn word_on_page(&mut self, text: &str) -> Option<alfred_intent::Parsed<'static>> {
        let word = self.parser.word_sought(text)?;
        self.exec.page_in_front().then(|| alfred_intent::Parsed {
            kind: ActionKind::FindOnPage {
                text: alfred_domain::Target::new(word),
            },
            tail: None,
            confidence: 1.0,
        })
    }

    /// «Пауза» в монтажной программе это её клавиша, а с любым другим окном впереди речь о том, что
    /// играет у хозяина.
    fn player_or_editor<'a>(
        &self,
        mut parsed: alfred_intent::Parsed<'a>,
        phrase: &str,
    ) -> alfred_intent::Parsed<'a> {
        let ActionKind::AppCommand { cmd } = &parsed.kind else {
            return parsed;
        };
        if cmd.app.is_none() && &*cmd.command == PLAY_PAUSE && !self.editor_in_front() {
            let low = phrase.to_lowercase();
            let stop = ["пауз", "останов", "pause"].iter().any(|w| low.contains(w));
            parsed.kind = ActionKind::SetSetting(alfred_domain::SettingCmd::Playing(!stop));
        }
        parsed
    }

    /// Впереди программа, у которой видео своё: монтажная.
    fn editor_in_front(&self) -> bool {
        self.exec
            .foreground_app()
            .and_then(|front| {
                alfred_app_commands::builtin()
                    .by_app(front.as_str())?
                    .command(PLAY_PAUSE)
            })
            .is_some()
    }

    /// «Нарисуй синий прямоугольник» перед программой, в которой рисуют: речь о её листе, и делает
    /// это мозг её инструментами. Кодом вышла бы готовая картинка в просмотрщике, а лист остался
    /// бы пустым (24.12, `LibreOffice` Draw).
    fn draws_here(&self, kind: &ActionKind) -> bool {
        matches!(
            kind,
            ActionKind::Draw {
                app: None,
                by_hand: false,
                ..
            }
        ) && self
            .exec
            .foreground_app()
            .is_some_and(|front| alfred_domain::is_easel(front.as_str()))
    }

    /// «Перемотай в начало» в монтажной программе решает мозг: там это её шкала времени.
    fn seeks_in_editor(&self, kind: &ActionKind) -> bool {
        matches!(
            kind,
            ActionKind::SetSetting(alfred_domain::SettingCmd::Seek(_))
        ) && self.editor_in_front()
    }

    /// «Сделай шрифт побольше» перед страницей в браузере: крупнее станет она, а не буквы всей
    /// Windows.
    fn page_or_windows<'a>(
        &self,
        mut parsed: alfred_intent::Parsed<'a>,
        phrase: &str,
    ) -> alfred_intent::Parsed<'a> {
        let ActionKind::SetSetting(alfred_domain::SettingCmd::TextStep(by)) = &parsed.kind else {
            return parsed;
        };
        if alfred_intent::about_whole_screen(phrase) || self.exec.front_browser().is_none() {
            return parsed;
        }
        let command = if *by > 0 { "zoom_in" } else { "zoom_out" };
        parsed.kind = ActionKind::AppCommand {
            cmd: Box::new(alfred_domain::AppCmd {
                app: None,
                command: command.into(),
                arg: None,
                risk: alfred_domain::Reversibility::default(),
            }),
        };
        parsed
    }

    /// «Прибавь» сразу после яркости это ещё яркость, а в остальное время громкость.
    fn same_dial<'a>(
        &self,
        mut parsed: alfred_intent::Parsed<'a>,
        phrase: &str,
    ) -> alfred_intent::Parsed<'a> {
        use alfred_domain::SettingCmd::{Brightness, BrightnessStep, Volume, VolumeStep};
        if let ActionKind::SetSetting(cmd) = &mut parsed.kind
            && let Some(dial) = match cmd {
                VolumeStep(by) => Some(BrightnessStep(*by)),
                Volume(level) => Some(Brightness(*level)),
                _ => None,
            }
            && self.exec.dimmed_last()
            && alfred_intent::turns_unnamed(phrase)
        {
            *cmd = dial;
        }
        parsed
    }

    /// Голое «дальше» сразу после «паузы» это про видео, а в остальное время про дело мозга.
    fn goes_on(&self, text: &str) -> Option<alfred_intent::Parsed<'static>> {
        (alfred_intent::says_go_on(text) && self.exec.player_waits()).then_some(
            alfred_intent::Parsed {
                kind: ActionKind::SetSetting(alfred_domain::SettingCmd::Playing(true)),
                tail: None,
                confidence: 1.0,
            },
        )
    }

    /// «Переключись на предыдущее окно», «сверни игру»: о каком окне речь, видно только на экране.
    fn by_windows(&self, text: &str) -> Option<alfred_intent::Parsed<'static>> {
        let desktop = self.exec.desktop();
        let kind = if alfred_intent::asks_previous_window(text) {
            let front = self.exec.foreground_app();
            let app = desktop
                .open_apps()
                .ok()?
                .into_iter()
                .find(|a| Some(a) != front.as_ref())?;
            ActionKind::FocusApp { app }
        } else if alfred_intent::hides_game(text) {
            let front = desktop.foreground().ok()??;
            desktop.fills_screen(front).ok().filter(|full| *full)?;
            ActionKind::FrontWindow {
                op: alfred_domain::FrontOp::Minimize,
            }
        } else {
            return None;
        };
        Some(alfred_intent::Parsed {
            kind,
            tail: None,
            confidence: 1.0,
        })
    }

    /// Обычная просьба, которую программа впереди построит своими объектами («вставь таблицу
    /// 3 на 4»): ступень кода, раньше кнопок и модели.
    pub(super) fn office_command(&self, text: &str) -> Option<alfred_intent::Parsed<'static>> {
        // «Доделай» после таблицы с пропусками: сначала своё недоделанное, потом обычный путь.
        let front = if crate::checkpoint::is_finish_phrase(text) && self.exec.has_left() {
            alfred_domain::AppId::new("excel")?
        } else {
            let front = self.exec.foreground_app()?;
            if !self.exec.can_build(&front, text) {
                return None;
            }
            front
        };
        Some(alfred_intent::Parsed {
            kind: ActionKind::Draw {
                app: Some(front),
                by_hand: false,
                topic: alfred_domain::Target::new(text),
            },
            tail: None,
            confidence: 1.0,
        })
    }

    /// «Сделай шрифт побольше», а впереди документ, или «убавь яркость», а впереди фотография:
    /// речь о них, не о настройке Windows.
    pub(crate) fn about_document_text(&self, kind: &ActionKind, phrase: &str) -> bool {
        use alfred_domain::SettingCmd::{Brightness, BrightnessStep, TextScale, TextStep};
        // «Найди на странице …» перед открытой у хозяина страницей: о ней, а не о вкладке Альфреда.
        if matches!(kind, ActionKind::FindOnPage { .. } | ActionKind::ReadPage) {
            return self.exec.asks_front_page(phrase);
        }
        // «Следующая вкладка» в редакторе это его вкладка. Закрыть просят ту, что видно.
        if let ActionKind::WebTab { op } = kind {
            let shown = match op {
                WebTabOp::Close => true,
                WebTabOp::Switch(tab) | WebTabOp::CloseSite(tab) => {
                    TabPlace::of(tab.as_str()).is_some()
                }
                _ => false,
            };
            return shown && !self.exec.on_site() && self.exec.front_browser().is_none();
        }
        // «Запиши купить хлеб» перед пустым Блокнотом: на лист, а не в память.
        if matches!(kind, ActionKind::Remember { .. }) {
            return alfred_intent::says_write_down(phrase)
                && (self.front_is(&["notepad", "word"]) || self.exec.document_in_front());
        }
        let ActionKind::SetSetting(cmd) = kind else {
            return false;
        };
        if alfred_intent::about_whole_screen(phrase) {
            return false;
        }
        match cmd {
            TextScale(_) | TextStep(_) => {
                self.front_is(&["excel", "word", "powerpoint"]) || self.exec.document_in_front()
            }
            // Открыта фотография: яркость, скорее всего, её.
            Brightness(_) | BrightnessStep(_) => self.picture_in_front(),
            _ => false,
        }
    }

    /// Просьбу код узнал лишь по созвучию: «найди в смете» слышалось ему как «в сети», «гугл,
    /// перемешай» как поиск в Гугле. 25.12 таких на 1651 просьбу нашлось шесть, верная из них одна.
    /// Решает мозг: он видит экран и помнит разговор.
    pub(crate) fn by_guess(&self, parsed: &alfred_intent::Parsed<'_>) -> bool {
        parsed.confidence < 1.0 || self.launches_by_guess(&parsed.kind)
    }

    /// Имя программы лишь похоже на сказанное («курс» и Cursor), и окна у неё нет: запускать по
    /// догадке нельзя, решает мозг. Уже открытую показать можно.
    fn launches_by_guess(&self, kind: &ActionKind) -> bool {
        self.parser.guessed(kind)
            && kind.app().is_some_and(|app| {
                !self
                    .exec
                    .desktop()
                    .find_app(app)
                    .is_ok_and(|w| !w.is_empty())
            })
    }

    fn front_is(&self, apps: &[&str]) -> bool {
        self.exec
            .foreground_app()
            .is_some_and(|a| apps.contains(&a.as_str()))
    }

    /// Имя файла картинки в заголовке окна впереди.
    fn picture_in_front(&self) -> bool {
        const PICTURES: [&str; 8] = [
            ".png", ".jpg", ".jpeg", ".webp", ".heic", ".tif", ".bmp", ".psd",
        ];
        let desktop = self.exec.desktop();
        let title = match desktop.foreground() {
            Ok(Some(front)) => desktop.window_title(front).ok().flatten(),
            _ => None,
        };
        title.is_some_and(|t| {
            let t = t.to_lowercase();
            PICTURES.iter().any(|end| t.contains(end))
        })
    }

    /// Фраза целиком из выученного пакета программы впереди («Школа программ»): без модели.
    pub(crate) fn learned_command(&self, text: &str) -> Option<alfred_intent::Parsed<'static>> {
        let front = self.exec.foreground_app()?;
        let book = alfred_app_commands::learned();
        let hit = book.resolve(text, front.as_str())?;
        let risk = book.risk(Some(front.as_str()), &hit.command);
        Some(alfred_intent::Parsed {
            kind: ActionKind::AppCommand {
                cmd: Box::new(alfred_domain::AppCmd {
                    app: hit.app,
                    command: hit.command,
                    arg: None,
                    risk,
                }),
            },
            tail: None,
            confidence: 1.0,
        })
    }
}
