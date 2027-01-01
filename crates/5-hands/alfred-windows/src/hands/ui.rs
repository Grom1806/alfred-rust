//! [`UiHands`] поверх UI Automation: поиск, нажатия, чтение окна, клавиши.

use std::time::Duration;

use alfred_desktop::{
    DesktopError, ElementState, InvokeOutcome, UiActed, UiElement, UiHands, UiOp, UiQuery,
};
use alfred_domain::WindowRef;

use super::{
    CONTENT_POOL, FIND_MARGIN, POOL, action_result, pool_error, reading, reading_focus, uia_error,
};
use crate::desktop::WindowsDesktop;
use crate::pool::{Pending, PoolFail};
use crate::sys::{FIND_BUDGET, Uia, set_turn_events};

/// Живую программу о её вопросе спрашиваем до этого срока: таблица в правке ячейки отвечает
/// дольше обычного, а «не прочитали» запирает ввод так же, как настоящий вопрос.
const ASK_PATIENT: Duration = Duration::from_millis(1500);

/// Ещё не вернувшиеся нажатия: окно, элемент и действие (`None`: обычное нажатие).
static PRESSED: Pending<(u64, Box<[i32]>, Option<UiOp>)> = Pending::new();

/// Кто рассказал об окне: см. [`crate::window_sources`].
pub(crate) fn window_sources(window: WindowRef) -> Result<String, DesktopError> {
    reading(window.handle, FIND_BUDGET * 3, move |uia| {
        Ok(uia.sources(window.handle))
    })
}

/// Сходятся ли разные чтения одного окна: см. [`crate::window_reads`].
pub(crate) fn window_reads(window: WindowRef) -> Result<String, DesktopError> {
    /// Десятки чтений подряд, и только в замере.
    const LONG: Duration = Duration::from_secs(30);
    let line = POOL.run(LONG, move |uia| uia.compared(window.handle));
    line.map_err(pool_error)
}

/// Почему мышь остановилась, словами. `begun`: программа уже получила нажатие или поворот колеса.
const fn mouse_stopped((why, begun): (alfred_draw::Stop, bool)) -> DesktopError {
    use alfred_draw::Stop;
    let why = match why {
        Stop::Owner => alfred_desktop::MOUSE_TAKEN,
        Stop::Focus => "окно закрыто другим или не впереди",
        Stop::Cancelled => "остановлено",
        Stop::Hung => "программа не отвечает, остановился",
        Stop::Io | Stop::Tool => "мышь не послушалась",
    };
    if begun {
        DesktopError::Broken(why)
    } else {
        DesktopError::Refused(why)
    }
}

impl UiHands for WindowsDesktop {
    fn partial(&self, window: WindowRef) -> bool {
        crate::sys::truncated(window.handle)
    }

    fn tap(&self, window: WindowRef, point: (i32, i32)) -> Result<(), DesktopError> {
        crate::sys::pointer::tap(window.handle, point)
            .map_err(|_| DesktopError::Refused("окно не взяло нажатие"))
    }

    fn drag(
        &self,
        window: WindowRef,
        path: &[(i32, i32)],
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        crate::sys::draw_io::drag(window, path, stop).map_err(mouse_stopped)
    }

    fn mouse(
        &self,
        window: WindowRef,
        job: &alfred_desktop::MouseJob<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        crate::sys::draw_io::work(window, job, stop).map_err(mouse_stopped)
    }

    fn find(&self, window: WindowRef, query: &UiQuery) -> Result<Vec<UiElement>, DesktopError> {
        let query = query.clone();
        // В обрезанном дереве после снимка идёт ещё прицельный поиск: ждём и его.
        reading(window.handle, FIND_BUDGET * 3, move |uia| {
            uia.find(window.handle, &query)
        })
    }

    fn inside(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        let el = el.clone();
        let r = POOL.run(deadline, move |uia| {
            uia.inside(window.handle, &el).map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    fn outside_documents(&self, window: WindowRef) -> Result<Vec<UiElement>, DesktopError> {
        reading(window.handle, FIND_BUDGET * 3, move |uia| {
            uia.outside_documents(window.handle)
        })
    }

    fn in_view(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        let el = el.clone();
        let r = POOL.run(deadline, move |uia| {
            uia.in_view(window.handle, &el).map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    fn invoke(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        let Some(mark) = PRESSED.begin(&(window.handle, el.runtime_id.clone(), None)) else {
            return Ok(InvokeOutcome::TimedOut);
        };
        let el = el.clone();
        action_result(POOL.run(deadline, move |uia| {
            let _mark = mark;
            uia.invoke(window.handle, &el).map_err(uia_error)
        }))
    }

    fn set_text(
        &self,
        window: WindowRef,
        el: &UiElement,
        text: &str,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        let el = el.clone();
        let text: Box<str> = text.into();
        action_result(POOL.run(deadline, move |uia| {
            uia.set_text(window.handle, &el, &text).map_err(uia_error)
        }))
    }

    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError> {
        reading_focus(Uia::focused_value)
    }

    fn focused_is_password(&self) -> Result<bool, DesktopError> {
        reading_focus(Uia::focused_is_password)
    }

    fn click_field(
        &self,
        window: WindowRef,
        el: &UiElement,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        let want = el.clone();
        if !reading_focus(move |uia| uia.field_at_middle(&want))? {
            return Err(DesktopError::Refused("под курсором уже не это поле"));
        }
        let r = el.rect.ok_or(DesktopError::UiUnsupported)?;
        let middle = (
            i32::midpoint(r.left, r.right),
            i32::midpoint(r.top, r.bottom),
        );
        self.drag(window, &[middle], stop)
    }

    fn input_at(&self) -> Result<alfred_desktop::InputAt, DesktopError> {
        reading_focus(Uia::input_at)
    }

    fn input_back(&self, window: WindowRef) -> Result<bool, DesktopError> {
        reading_focus(move |uia| uia.input_back(window.handle))
    }

    fn input_focused_within(&self, area: alfred_desktop::UiRect) -> bool {
        reading_focus(move |uia| uia.input_focused_within(area)).unwrap_or(false)
    }

    fn dialog_in_focus(&self) -> Result<Option<Vec<alfred_desktop::Focused>>, DesktopError> {
        let front = alfred_desktop::Desktop::foreground(self).ok().flatten();
        let alive = || front.is_none_or(|w| !crate::sys::responsive::hung(w.handle));
        POOL.run_while(FIND_BUDGET + FIND_MARGIN, ASK_PATIENT, alive, |uia| {
            uia.dialog_in_focus().map_err(uia_error)
        })
        .map_err(pool_error)?
    }

    fn focused_element(&self) -> Result<Option<alfred_desktop::Focused>, DesktopError> {
        reading_focus(Uia::focused_element)
    }

    fn focused_is_cell(&self) -> Result<bool, DesktopError> {
        reading_focus(Uia::focused_is_cell)
    }

    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError> {
        reading_focus(Uia::focused_runtime_id)
    }

    fn act(
        &self,
        window: WindowRef,
        el: &UiElement,
        op: &UiOp,
        deadline: Duration,
    ) -> Result<UiActed, DesktopError> {
        // Срок вышел: вызов идёт в фоне (скорее всего, его держит диалог), состояния нет.
        let late = || UiActed {
            outcome: InvokeOutcome::TimedOut,
            state: ElementState::default(),
        };
        let key = (window.handle, el.runtime_id.clone(), Some(op.clone()));
        let Some(mark) = PRESSED.begin(&key) else {
            return Ok(late());
        };
        let (el, op) = (el.clone(), op.clone());
        match POOL.run(deadline, move |uia| {
            let _mark = mark;
            uia.act(window.handle, &el, &op).map_err(uia_error)
        }) {
            Ok(r) => r,
            Err(PoolFail::Timeout) => Ok(late()),
            Err(other) => Err(pool_error(other)),
        }
    }

    fn read(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<ElementState, DesktopError> {
        let el = el.clone();
        let r = POOL.run(deadline, move |uia| {
            uia.read(window.handle, &el).map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    fn states(
        &self,
        window: WindowRef,
        all: &[UiElement],
        budget: Duration,
    ) -> Vec<Option<ElementState>> {
        let all = all.to_vec();
        POOL.run(budget + FIND_MARGIN, move |uia| {
            uia.states(window.handle, &all, budget)
        })
        .unwrap_or_default()
    }

    fn find_by_id(
        &self,
        window: WindowRef,
        automation_id: &str,
    ) -> Result<Option<UiElement>, DesktopError> {
        let id: Box<str> = automation_id.into();
        reading(window.handle, FIND_BUDGET, move |uia| {
            uia.find_by_id(window.handle, &id)
        })
    }

    /// Содержимое окна читается отдельным потоком (занят — сразу `UiBusy`). Окна самого Альфреда и
    /// окна с повышенными правами не читаются никогда.
    fn content(
        &self,
        window: WindowRef,
        limits: alfred_desktop::ContentLimits,
        deadline: Duration,
    ) -> Result<alfred_desktop::Content, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.content(window.handle, limits, deadline)
                .map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    /// Свойства читаются тем же одиночным потоком, что и содержимое, с теми же отказами.
    /// Открытый текст читается тем же одиночным потоком и с теми же отказами.
    fn open_text(
        &self,
        window: WindowRef,
        document: Option<&UiElement>,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<alfred_desktop::OpenText>, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let document = document.cloned();
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.open_text(window.handle, window.pid, document.as_ref(), max_chars)
                .map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    fn field_text(
        &self,
        window: WindowRef,
        deadline: Duration,
    ) -> Result<alfred_desktop::FieldText, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.field_text(window.handle, window.pid)
        });
        r.map_err(pool_error)?
    }

    fn select_piece(
        &self,
        window: WindowRef,
        field: &alfred_desktop::FieldText,
        cut: std::ops::Range<usize>,
        deadline: Duration,
    ) -> Result<(), DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let field = field.clone();
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.select_piece(window.handle, window.pid, &field, cut)
        });
        r.map_err(pool_error)?
    }

    fn selected_text(
        &self,
        window: WindowRef,
        document: &UiElement,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<alfred_desktop::OpenText>, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let document = document.clone();
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.selected_text(window.handle, &document, max_chars)
                .map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    fn properties(
        &self,
        window: WindowRef,
        limits: alfred_desktop::PropertyLimits,
        deadline: Duration,
    ) -> Result<alfred_desktop::Properties, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.properties(window.handle, limits, deadline)
                .map_err(uia_error)
        });
        r.map_err(pool_error)?
    }

    /// Ход начался или кончился: включить или выключить слушание событий окон. Подписки
    /// заказывает и снимает отдельный поток событий; здесь никто никого не ждёт.
    fn turn_events(&self, on: bool) {
        set_turn_events(on);
        // Живые зеркала лежат в потоке чтения содержимого: конец хода их забывает, не дожидаясь.
        if !on && crate::sys::live_enabled() {
            std::thread::spawn(|| {
                let _ = CONTENT_POOL.run(Duration::from_millis(300), Uia::clear_live);
            });
        }
    }

    fn can_send_keys(&self, chord: &str) -> bool {
        crate::chord::parse_any(chord).is_some()
    }

    /// Клавиши идут в окно впереди, поэтому чужому окну их не шлём: фокус не меняем никогда
    /// (его меняет только явное «переключись на …»). `SendInput` быстрый и без ожидания,
    /// поэтому рабочий поток рук не нужен.
    fn send_keys(&self, window: WindowRef, chord: &str) -> Result<(), DesktopError> {
        let chord = crate::chord::parse_any(chord).ok_or(DesktopError::UiUnsupported)?;
        // Одно и то же сочетание подряд (например, «отменить») не чаще 5 раз в секунду. Окно
        // сверяется после паузы: за это время хозяин мог переключиться.
        crate::responsive::pace_repeat(&chord);
        if crate::sys::foreground_root() != Some(window) {
            return Err(DesktopError::Refused("окно не впереди"));
        }
        crate::sys::send_chord(&chord).map_err(DesktopError::Refused)
    }

    fn can_send_sequence(&self, sequence: &str) -> bool {
        crate::chord::parse_sequence(sequence).is_some()
    }

    /// Цепочка пакета программы: разбирается целиком до первой клавиши, иначе «ничего не нажато».
    fn send_sequence(&self, window: WindowRef, sequence: &str) -> Result<(), DesktopError> {
        let chords = crate::chord::parse_sequence(sequence).ok_or(DesktopError::UiUnsupported)?;
        // Ввод в такое окно Windows глотает молча, и «нажал» было бы неправдой.
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        // Само окно впереди, а не его владелец: у вопроса той же программы владелец тот же.
        let front = crate::sys::front_window();
        if crate::sys::foreground_root() != Some(window) {
            return Err(DesktopError::Refused("окно не впереди"));
        }
        // Окно впереди не должно захлёбываться: после каждого сочетания смотрим, отвечает ли оно.
        let mut pacer = crate::responsive::Pacer::new();
        for (i, c) in chords.iter().enumerate() {
            crate::responsive::pace_repeat(c);
            // Первое сочетание могло открыть диалог той же программы: дальше клавиши его. Самому
            // первому за время паузы мог подвернуться другой документ хозяина: оно только своему.
            if crate::sys::foreground_root()
                .is_none_or(|w| w.pid != window.pid || i == 0 && w != window)
                || i == 0 && crate::sys::front_window() != front
            {
                return Err(DesktopError::Refused("окно сменилось, дальше не нажимаю"));
            }
            crate::sys::send_chord(c).map_err(DesktopError::Refused)?;
            let kept_up = crate::responsive::pace(&mut pacer, window.handle);
            // Последнее уже ушло: медленный ответ окна не делает его ненажатым.
            if i + 1 < chords.len() {
                kept_up.map_err(DesktopError::Refused)?;
            }
        }
        Ok(())
    }
}
