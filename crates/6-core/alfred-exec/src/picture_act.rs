//! Руки по снимку окна: `look image` снимает окно впереди для мозга, `click x y` нажимает в точке,
//! которую мозг назвал по этому снимку (тысячные доли окна), `click #N` то, что на нём подписано
//! номером (`numbered`).
//!
//! Какое окно и какую его часть можно показать, решает [`crate::screen::sight`]: та же дверь, что и
//! у слов экрана. Снимается только окно задачи, перед нажатием окно, вопрос программы и кадр
//! проверяются заново, а точка без снимка, снятого в этой просьбе, не нажимается вовсе. Порядок
//! прежний: элемент под точкой через UI Automation, затем настоящая мышь, и она последняя. Снимок
//! живёт только в памяти до конца просьбы, на диск не пишется.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use alfred_desktop::{Desktop, DesktopError, OWN_PRIVATE, UiElement, UiQuery, WindowFrame};
use alfred_domain::{ActionKind, ActionOutcome, ActionRequest, FailReason, Proof, WindowRef};

use crate::hands::{asks_in, cancelled_before, done, no_hands};
use crate::look_press::{LookPoint, press_at, same_picture, screen_point};
use crate::numbered::{self, Mark};
use crate::open_app::fail;
use crate::screen::sight::{Sight, Veil};
use crate::sight_press::{Found, mouse, on_sheet};
use crate::ui_ops::busy;
use crate::{CancelToken, Clock, Executor, IntentLog, ScreenBuilt, cursor, drag};

/// Снимок окна, который видел мозг, и когда он снят.
#[derive(Clone)]
pub struct Shot {
    /// Окно.
    pub window: WindowRef,
    /// Кадр: пиксели BGRX; мозгу его отдаёт тот, кто умеет кодировать картинку. У браузера это одна
    /// страница.
    pub frame: Arc<WindowFrame>,
    /// Что из окна разрешено показать.
    pub(crate) sight: Sight,
    /// Кадр с закрашенными кодами и паролями: мозг видит его, а не [`Self::frame`]. Живёт, пока
    /// картинка не собрана.
    pub(crate) view: Option<Arc<WindowFrame>>,
    /// Что подписано номерами; пусто, если снимок без номеров.
    pub(crate) marks: Arc<[Mark]>,
    /// Картинка для мозга: отдаётся один раз, потом её в памяти нет.
    pub(crate) picture: Picture,
    /// Картинка ушла мозгу. Точку по снимку, которого мозг не видел, назвать нельзя: `click`
    /// вслепую не нажимает.
    pub shown: bool,
    /// Когда снят (часы исполнителя): снимок старше [`SHOT_TTL`] не годится.
    pub at: std::time::Duration,
}

/// Картинка снимка. Пакуется она один раз: с номерами, когда они есть, а без них при самой отдаче.
#[derive(Debug, Clone)]
pub(crate) enum Picture {
    /// Ещё не собрана.
    Due,
    /// Готова, с номерами.
    Numbered(Arc<[u8]>),
    /// Мозг её уже забрал.
    Given,
}

/// Сколько снимок годится для `click`: круги идут подряд, а забытый снимок прошлого дела нет.
const SHOT_TTL: std::time::Duration = std::time::Duration::from_secs(45);

/// Сколько ждать, пока окно дорисует себя, и как часто смотреть.
const DRAWN_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);
const DRAWN_GAP: std::time::Duration = std::time::Duration::from_millis(150);
/// Столько ждём программу, которая занята и на вопросы не отвечает: она открывает диалог или
/// считает.
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Чем работают по снимку. Место в тысячных снимка: проценты листа у `drag X,Y > X,Y` другие.
const POINTS: &str = "\nснимок окна приложен. По нему работает мышь, место в тысячных снимка: \
`click <x> <y> <что там>`, `double`, `right`, `hover`, `drag <x> <y> > <x> <y> <что>`, \
`wheel <x> <y> down`\n";
/// Номера на снимке: программа о своих значках часто молчит, а слова мозга говорят, что там.
const NUMBERS: &str = "\nна снимке номера на жёлтых ярлыках: `click #N <что там>`, также `double`, \
`right`, `hover`; номера списка выше те же\n";
const MORE_NUMBERS: &str = "этих в списке нет (место в тысячных):\n";
/// То, у чего номера нет: лист, фигура на нём, край панели.
const BESIDE: &str = "где номера нет (холст, фигура, край), мышь по месту в тысячных снимка: \
`click <x> <y> <что там>`, `drag <x> <y> > <x> <y> <что>`, `wheel <x> <y> down`\n";

/// Жёлтая заливка выделенных ячеек на снимке зелёная: мозг решал, что цвет не тот, и переделывал
/// готовое (проба 24.12).
const TINTED: &str =
    "выделенное на снимке подкрашено поверх своего цвета: о цвете суди, сняв выделение\n";
/// Окно, где закрашено то, чего мозг не получает и словами.
const COVERED_PLACE: &str = "серым закрашены код или пароль: их тебе не показывают\n";
/// Снимок одной страницы: мышью по месту на ней не работают.
const PAGE: &str = "\nснимок страницы приложен, без вкладок браузера. На нём номера на жёлтых ярлыках: \
`click #N <что там>`, или `press <имя>`; место без номера не нажимается, ниже страница после \
`scroll down`. Серым закрашены код или пароль: их тебе не показывают\n";

impl Shot {
    /// Ждёт ли картинка мозга.
    const fn is_due(&self) -> bool {
        !matches!(self.picture, Picture::Given)
    }

    /// Что из снятого видит мозг. `None`: закрашенного кадра нет, а без краски такое не отдают.
    fn seen(&self) -> Option<&WindowFrame> {
        match self.sight {
            Sight::Veiled(_) => self.view.as_deref(),
            Sight::Whole | Sight::Page(_) => Some(&self.frame),
        }
    }

    /// Названное на снимке: под номером `n` или в месте `at`, в тысячных снимка.
    pub(crate) fn named(
        &self,
        n: Option<u16>,
        at: Option<(u16, u16)>,
    ) -> Option<(Box<str>, Box<[i32]>)> {
        let at = at.and_then(|(x, y)| screen_point(self.frame.rect, LookPoint { x, y }));
        numbered::named_at(&self.marks, n, at)
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Снимок, снятый строкой `look image` и ещё не забранный: его относят мозгу.
    pub fn take_shot(&self) -> Option<Shot> {
        self.shot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Картинка последнего `look image` этой просьбы для мозга; забирается один раз.
    ///
    /// Перепроверка перед отдачей: окно всё ещё можно снимать и всё ещё впереди; иначе картинка
    /// пропадает, мозг получает только текст.
    pub fn take_shot_jpeg(&self) -> Option<Arc<[u8]>> {
        let mut shot = self
            .shot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let s = shot.as_mut().filter(|s| s.is_due())?;
        let ok = self.still_sight(s.window, &s.sight);
        let jpeg = match std::mem::replace(&mut s.picture, Picture::Given) {
            _ if !ok => None,
            Picture::Numbered(jpeg) => Some(jpeg),
            Picture::Due | Picture::Given => {
                let eyes = self.eyes.as_ref();
                let plain = eyes
                    .zip(s.seen())
                    .and_then(|(eyes, seen)| eyes.picture(seen));
                plain.map(Arc::from)
            }
        };
        s.view = None;
        // Мозг видел картинку только если она ушла: иначе нажимать по ней нечем.
        s.shown = jpeg.is_some();
        jpeg
    }

    /// Снять окно дела для мозга без его просьбы: шаг сорвался или кнопок не видно. Снимок, о
    /// котором мозг уже попросил, остаётся. `open`: мозг в этом деле сам просил экран, иначе
    /// документ хозяина снимается только по просьбе о нём.
    pub fn look_unasked(&self, wish: &str, open: bool) {
        let asked = self.take_shot().is_some_and(|s| s.is_due());
        let closed = !open && self.document_closed(wish);
        if !asked && !closed && self.settle().is_some() {
            let _ = snap(self);
        }
    }

    /// Снять окно дела, когда оно замрёт. Дело идёт по картинке, а программа дорисовывает панели уже
    /// после того, как показалась, и набранное с нарисованным появляются не сразу: снимок без них
    /// мозг принял бы за неудачу и сделал бы всё второй раз. Ждём недолго; `fresh`, программу только
    /// что открыли: пока в окне пусто, дольше. Снимок, о котором мозг уже попросил, остаётся.
    pub fn look_drawn(&self, fresh: bool) {
        if self.take_shot().is_some_and(|s| s.is_due()) {
            return;
        }
        // Замерла ли страница, по окну браузера не смотрим: в нём и чужие вкладки.
        if self.settle().is_some_and(|w| self.browser_in(w)) {
            let _ = snap(self);
            return;
        }
        let began = self.clock.now();
        let mut last = self.glance();
        loop {
            self.clock.sleep(DRAWN_GAP);
            let seen = self.glance();
            let still = matches!((&last, &seen), (Some((a, before)), Some((b, after)))
                if a == b && after.is_still(before));
            // Кадра нет вовсе: программа занята тем, что ей велели, или ещё ничего не нарисовала.
            let working = || self.settle().is_some_and(|w| busy(&self.desktop, w));
            let stuck = seen.is_none() && (fresh || working());
            let most = if stuck { BUSY_WAIT } else { DRAWN_WAIT };
            if still || self.clock.now().saturating_sub(began) >= most {
                break;
            }
            last = seen;
        }
        if self.settle().is_some() {
            let _ = snap(self);
        }
    }

    /// Умеет ли мозг смотреть на окно картинкой.
    pub fn can_look(&self) -> bool {
        self.pictures && self.eyes.is_some()
    }

    /// Приложить снимок к экрану для мозга, если он снят и его ещё можно показать. С номерами мозг
    /// получает и список: у показанных в тексте элементов номера те же.
    pub fn show_shot(&self, built: &mut ScreenBuilt) {
        let list = self.numbers.then(|| self.number_shot()).flatten();
        let sight = self.take_shot().map(|s| s.sight);
        built.image = self.take_shot_jpeg();
        if built.image.is_none() {
            return;
        }
        let veil = sight.as_ref().and_then(Sight::veil);
        // Письма на снимке это письма: после них кнопка ждёт слова хозяина, как после их текста.
        if veil == Some(Veil::Letters) {
            self.lettered.store(true, Ordering::Relaxed);
        }
        let list = list.map(|list| self.veiled_text(list, veil));
        if matches!(sight, Some(Sight::Page(_))) {
            built.full.push_str(PAGE);
            if let Some(list) = list.filter(|list| !list.is_empty()) {
                built.full.push_str(MORE_NUMBERS);
                built.full.push_str(&list);
            }
            return;
        }
        if let Some(list) = list {
            built.full.push_str(NUMBERS);
            if !list.is_empty() {
                built.full.push_str(MORE_NUMBERS);
                built.full.push_str(&list);
            }
            built.full.push_str(BESIDE);
        } else {
            built.full.push_str(POINTS);
        }
        built.full.push_str(match veil {
            None => TINTED,
            Some(_) => COVERED_PLACE,
        });
    }

    /// Подписать снятый кадр номерами. `None`: снимок остаётся без них.
    fn number_shot(&self) -> Option<String> {
        let (eyes, hands) = (self.eyes.as_ref()?, self.hands.as_ref()?);
        let held = || {
            self.shot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let mut shot = held().take()?;
        let seen = shot.seen().filter(|_| shot.is_due());
        let numbered = seen.map(|view| {
            let listed = self.screen_ids(shot.window);
            if let Sight::Page(page) = &shot.sight {
                let named = page.inside.iter().filter(|e| !e.name.trim().is_empty());
                let named: Vec<UiElement> = named.cloned().collect();
                return numbered::number(eyes.as_ref(), view, &named, &listed, false);
            }
            // Программа без дерева элементов отвечает ошибкой: номера получат места, найденные по
            // картинке.
            let elements = hands
                .find(shot.window, &UiQuery::new("", None))
                .unwrap_or_default();
            numbered::number(eyes.as_ref(), view, &elements, &listed, true)
        });
        let list = numbered.flatten().map(|(marks, picture)| {
            shot.marks = marks.into();
            shot.picture = Picture::Numbered(picture.jpeg.into());
            picture.list
        });
        *held() = Some(shot);
        list
    }

    /// Снимок, который мозг видел и который не стар: ни вслепую, ни по забытому снимку прошлого
    /// дела не нажимаем. Между кругами одного дела снимок живёт.
    pub(crate) fn seen_shot(&self) -> Option<Shot> {
        self.take_shot()
            .filter(|s| s.shown && self.clock.now().saturating_sub(s.at) <= SHOT_TTL)
    }

    /// Снимок, по которому хозяину задан вопрос о точке: «да» приходит уже после конца дела.
    pub fn keep_shot(&self) -> Option<Shot> {
        self.seen_shot()
    }

    /// Хозяин ответил «да»: точка снова считается по тому снимку, о котором его спросили. То же ли
    /// там место, руки сверят перед самым нажатием.
    pub fn bring_shot(&self, shot: Shot) {
        let at = self.clock.now();
        *self
            .shot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Shot { at, ..shot });
    }

    /// Конец дела: снимок забыт, сессия картинки закрыта. Между кругами одного дела снимок живёт
    /// (`end_looks` его не трогает), иначе точка следующего круга не из чего считалась бы.
    pub fn end_task(&self) {
        self.end_looks();
        self.drop_shot();
    }

    /// Снимок забыт.
    pub(crate) fn drop_shot(&self) {
        *self
            .shot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

fn not_seen() -> ActionOutcome {
    ActionOutcome::Failed(FailReason::NotFound)
}

/// Действия по снимку.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    match &req.kind {
        ActionKind::ClickPoint { x, y } => click(ex, req, (*x, *y), cancel),
        ActionKind::ClickNumber { n } => click_number(ex, req, *n, cancel),
        _ => look(ex, cancel),
    }
}

/// `look image`: снять окно впереди и запомнить кадр для `click`.
fn look<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if ex.eyes.is_none() {
        return no_hands();
    }
    match snap(ex) {
        Ok(window) => done(&ex.desktop, window, Proof::Observed),
        Err(why) => why,
    }
}

/// Снять окно дела и запомнить кадр. Мозгу он уходит вместе с экраном следующего круга.
fn snap<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
) -> Result<WindowRef, ActionOutcome> {
    let Some(eyes) = ex.eyes.as_ref().filter(|_| ex.pictures) else {
        return Err(not_seen());
    };
    let until = ex.clock.now().saturating_add(BUSY_WAIT);
    let mut waited = true;
    let (window, sight, frame) = loop {
        // Только окно дела: в чужое, куда ушёл хозяин, не смотрим. Пока ждали, программа могла
        // открыть своё новое.
        let window = ex.aimed()?;
        ex.let_show(&CancelToken::new());
        let Some(sight) = ex.sight_of(window) else {
            // Личное окно самого Альфреда говорит об этом прямо: искать в нём кнопку незачем.
            return Err(match ex.desktop.window_title(window) {
                Err(why @ DesktopError::Refused(OWN_PRIVATE)) => fail(&why),
                _ => not_seen(),
            });
        };
        if let Some(frame) = eyes.frame(window) {
            break (window, sight, frame);
        }
        // Занятую программу ждём, а после неё смотрим ещё раз; свободное окно снять нельзя.
        let busy = busy(&ex.desktop, window);
        if !(busy || waited) || ex.clock.now() >= until {
            return Err(not_seen());
        }
        waited = busy;
        ex.clock.sleep(DRAWN_GAP);
    };
    let (frame, view) = match sight {
        Sight::Whole => (frame, None),
        Sight::Page(_) | Sight::Veiled(_) => {
            let view = ex.veiled(eyes.as_ref(), window, &frame, &sight);
            let view = view.ok_or_else(not_seen)?;
            if matches!(sight, Sight::Page(_)) {
                (view, None)
            } else {
                (frame, Some(view))
            }
        }
    };
    *ex.shot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Shot {
        window,
        frame: Arc::new(frame),
        sight,
        view: view.map(Arc::new),
        marks: Arc::default(),
        picture: Picture::Due,
        shown: false,
        at: ex.clock.now(),
    });
    Ok(window)
}

/// `click x y`: нажать в точке снимка.
fn click<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    at: (u16, u16),
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let Some(eyes) = ex.eyes.as_ref() else {
        return no_hands();
    };
    let Some(shot) = ex.seen_shot() else {
        return not_seen();
    };
    let window = shot.window;
    if !ours(ex, window) || asks_in(&ex.desktop, hands, window) {
        return not_seen();
    }
    let Some(now) = eyes.frame(window) else {
        return not_seen();
    };
    if !same_picture(&shot.frame, &now) {
        return ActionOutcome::Unknown;
    }
    let Some(point) = screen_point(now.rect, LookPoint { x: at.0, y: at.1 }) else {
        return not_seen();
    };
    let Ok(elements) = hands.find(window, &UiQuery::new("", None)) else {
        return not_seen();
    };
    // Текст: щелчок сдвинул бы курсор или снял выделение. Поле берёт фокус, кнопка поверх него
    // нажимается сама. По листу рисунка, где текста с курсором нет, иначе как щелчком не
    // поработать: туда ставят рамку для текста и заливку.
    if on_sheet(point, &now, &elements) {
        if cursor::on_button(&elements, point) {
            return press_at(ex, req, hands, window, point, &elements).unwrap_or_else(not_seen);
        }
        return cursor::at_point(ex, req, hands, window, (point, &elements), cancel)
            .or_else(|| drag::tap(ex, req, window, point, cancel))
            .unwrap_or_else(not_seen);
    }
    let found = Found::at(now, point, elements);
    let named = match found.read(ex, req, hands, window) {
        Ok(named) => named,
        Err(refusal) => return refusal,
    };
    // Без имени под точкой опасное не отличить от безобидного: не нажимаем ни кнопкой, ни мышью.
    if !named && !named_under(&found.elements, point) {
        return not_seen();
    }
    if let Some(done) = press_at(ex, req, hands, window, point, &found.elements) {
        return done;
    }
    // Под точкой нет ничего нажимаемого, а имя панели вокруг о самом месте ничего не говорит.
    if !named {
        return not_seen();
    }
    mouse(ex, req, hands, window, &found, cancel).unwrap_or_else(not_seen)
}

/// `click #N`: нажать подписанное номером на снимке.
fn click_number<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    n: u16,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let Some(shot) = ex.seen_shot() else {
        return not_seen();
    };
    if !ours(ex, shot.window) {
        return not_seen();
    }
    // У поля ярлыка на снимке нет, есть номер в списке экрана.
    if !numbered::has(&shot.marks, n) {
        return cursor::at_number(ex, req, hands, shot.window, n, cancel).unwrap_or_else(not_seen);
    }
    // В открытом диалоге нажимаются только его кнопки; что они значат, решает `question::vet`.
    if asks_in(&ex.desktop, hands, shot.window) && !numbered::is_over(&shot.marks, n) {
        return not_seen();
    }
    let seen = (&*shot.frame, &*shot.marks);
    numbered::press(ex, req, hands, shot.window, seen, n, true, cancel).unwrap_or_else(not_seen)
}

/// Есть ли под точкой хоть один элемент с именем: по имени опасное и узнаётся.
fn named_under(elements: &[alfred_desktop::UiElement], point: (i32, i32)) -> bool {
    elements.iter().any(|e| {
        !e.name.trim().is_empty()
            && e.rect.is_some_and(|r| {
                point.0 >= r.left && point.0 < r.right && point.1 >= r.top && point.1 < r.bottom
            })
    })
}

/// Окно дела впереди, и его разрешено снимать. Окно браузера сюда не входит: на странице нажимают по
/// имени.
pub(crate) fn ours<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> bool {
    ex.picture_allowed(window) && ex.aimed().is_ok_and(|w| w == window)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use alfred_desktop::{
        FakeDesktop, FakeUiHands, LaunchScript, Patterns, UiElement, UiHands, UiRect, UiRole,
        UiScript, WindowEyes,
    };
    use alfred_domain::{ActionId, AppId, Origin, TurnId};

    use super::*;
    use crate::{ExecConfig, ManualClock, MemoryIntentLog};

    struct Frame;
    impl WindowEyes for Frame {
        fn picture(&self, _: &WindowFrame) -> Option<Vec<u8>> {
            Some(vec![1, 2, 3])
        }

        fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
            Some(WindowFrame {
                rect: UiRect {
                    left: 0,
                    top: 0,
                    right: 640,
                    bottom: 480,
                },
                width: 640,
                bgrx: vec![255; 640 * 480 * 4],
            })
        }
    }

    fn req(turn: u64, kind: ActionKind) -> ActionRequest {
        ActionRequest {
            id: ActionId::new(turn),
            turn: TurnId::new(turn),
            kind,
            origin: Origin::Model {
                foreign_seen: false,
            },
        }
    }

    fn setup(
        name: &str,
    ) -> (
        Executor<FakeDesktop, ManualClock, MemoryIntentLog>,
        Arc<FakeUiHands>,
    ) {
        let desk = FakeDesktop::new();
        let id = AppId::new("notepad").unwrap_or_else(|| unreachable!());
        desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
        let win = desk.add_window(id);
        desk.set_foreground(win);
        desk.set_title(win, "Лист");
        let hands = Arc::new(FakeUiHands::new());
        let mut b = UiElement::new(vec![1, 1].into(), name, UiRole::Button, true);
        b.rect = Some(UiRect {
            left: 180,
            top: 80,
            right: 220,
            bottom: 120,
        });
        b.patterns = Patterns::INVOKE;
        hands.add(b, UiScript::Done);
        let ex = Executor::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            ExecConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_eyes(Arc::new(Frame));
        (ex, hands)
    }

    /// Конец круга: план кончился, и экран следующего круга забрал картинку для мозга.
    fn next_round(ex: &Executor<FakeDesktop, ManualClock, MemoryIntentLog>) {
        ex.end_looks();
        assert!(ex.take_shot_jpeg().is_some());
    }

    /// Весь путь: снимок в одном круге, нажатие в следующем, под защитой.
    #[test]
    fn look_in_one_round_click_in_the_next() {
        let click = ActionKind::ClickPoint { x: 300, y: 200 };
        let cancel = CancelToken::new();
        let (ex, hands) = setup("значок");
        assert!(
            ex.execute(&req(1, ActionKind::LookImage), &cancel)
                .is_success()
        );
        next_round(&ex);
        // Следующий круг, другой номер хода: нажат «значок» (300,200 из 1000 это 192,96).
        let out = ex.execute(&req(2, click), &cancel);
        assert!(out.is_success(), "{out:?}");
        assert_eq!(hands.invoked().len(), 1);
        // Мозг узнаёт, что стояло под точкой: 24.12 он промахнулся по списку цветов и не заметил.
        assert_eq!(ex.pressed_name().as_deref(), Some("значок"));
        assert_eq!(ex.pressed_name(), None);
        // Конец дела забывает снимок.
        ex.end_task();
        assert!(ex.take_shot().is_none());
    }

    /// Хозяин посреди дела ушёл в другое окно: его не снимаем и по старому снимку не жмём.
    #[test]
    fn only_the_window_of_the_deed_is_seen() {
        let cancel = CancelToken::new();
        for step in [
            ActionKind::LookImage,
            ActionKind::ClickPoint { x: 300, y: 200 },
        ] {
            let (ex, hands) = setup("значок");
            ex.begin_round(true);
            let look = ex.execute(&req(1, ActionKind::LookImage), &cancel);
            assert!(look.is_success(), "{look:?}");
            next_round(&ex);
            let other = ex
                .desktop
                .add_window(AppId::new("word").unwrap_or_else(|| unreachable!()));
            ex.desktop.set_title(other, "Другое");
            ex.desktop.set_foreground(other);
            assert!(!ex.execute(&req(2, step), &cancel).is_success());
            assert!(ex.take_shot().is_none_or(|s| s.window != other));
            assert_eq!(hands.invoked().len(), 0);
            assert!(ex.owner_took_over());
        }
    }

    /// Программа ещё открывается, впереди другое окно: снимок без просьбы мозга ждёт, а дело не
    /// обрывается.
    #[test]
    fn a_slow_start_is_not_the_owner_leaving() {
        let (ex, _) = setup("значок");
        ex.begin_round(true);
        let word = AppId::new("word").unwrap_or_else(|| unreachable!());
        let open = ActionKind::OpenApp { app: word };
        let _ = ex.execute(&req(1, open), &CancelToken::new());
        let other = AppId::new("explorer").unwrap_or_else(|| unreachable!());
        let other = ex.desktop.add_window(other);
        ex.desktop.set_title(other, "Другое");
        ex.desktop.set_foreground(other);
        ex.look_unasked("", false);
        assert!(ex.take_shot().is_none() && !ex.owner_took_over());
    }

    /// Выключатель запрещает и снимок по просьбе мозга.
    #[test]
    fn the_switch_stops_the_look() {
        let (ex, _) = setup("значок");
        let ex = ex.with_pictures(false);
        let out = ex.execute(&req(1, ActionKind::LookImage), &CancelToken::new());
        assert!(!out.is_success() && ex.take_shot().is_none());
    }

    /// Вслепую, по забытому снимку, без имени и по опасному имени не нажимается.
    #[test]
    fn click_refuses_blind_stale_unnamed_and_dangerous() {
        let click = ActionKind::ClickPoint { x: 300, y: 200 };
        let cancel = CancelToken::new();
        let refused = |ex: &Executor<_, _, _>, hands: &FakeUiHands| {
            let out = ex.execute(&req(2, click.clone()), &cancel);
            assert!(!out.is_success() && hands.invoked().is_empty(), "{out:?}");
        };
        // Снимка не было.
        let (ex, hands) = setup("значок");
        refused(&ex, &hands);
        // Снимок снят, но мозг картинку не получил (окно сменилось, экран без картинки).
        let (ex, hands) = setup("значок");
        ex.execute(&req(1, ActionKind::LookImage), &cancel);
        ex.end_looks();
        refused(&ex, &hands);
        // Снимок старый.
        let (ex, hands) = setup("значок");
        ex.execute(&req(1, ActionKind::LookImage), &cancel);
        next_round(&ex);
        ex.clock.advance(std::time::Duration::from_secs(60));
        refused(&ex, &hands);
        // У элемента под точкой нет имени.
        let (ex, hands) = setup("");
        ex.execute(&req(1, ActionKind::LookImage), &cancel);
        next_round(&ex);
        refused(&ex, &hands);
        // Опасное имя.
        let (ex, hands) = setup("Удалить всё");
        ex.execute(&req(1, ActionKind::LookImage), &cancel);
        next_round(&ex);
        refused(&ex, &hands);
    }

    /// Таблица символов вся сделана окном вида «диалог»: в ней щёлкают. В вопросе программы нет.
    #[test]
    fn a_program_drawn_as_a_dialog_is_clicked_and_its_question_is_not() {
        let cancel = CancelToken::new();
        for (alone, pressed) in [(true, 1), (false, 0)] {
            let (ex, hands) = setup("значок");
            let win = ex.desktop.foreground().ok().flatten();
            let win = win.unwrap_or_else(|| unreachable!());
            ex.desktop.set_class(win, "#32770");
            if alone {
                ex.desktop.stand_alone(win);
            }
            ex.execute(&req(1, ActionKind::LookImage), &cancel);
            ex.end_looks();
            ex.take_shot_jpeg();
            let out = ex.execute(&req(2, ActionKind::ClickPoint { x: 300, y: 200 }), &cancel);
            assert_eq!(hands.invoked().len(), pressed, "{alone}: {out:?}");
        }
    }

    /// Щелчок в поле ставит туда курсор. Кнопка поверх поля остаётся кнопкой, а в лист мышь не
    /// щёлкает: она увела бы курсор документа.
    #[test]
    fn a_click_on_a_field_puts_the_cursor_there() {
        let cancel = CancelToken::new();
        for (role, bottom, x, focused, pressed) in [
            (UiRole::Edit, 120, 600, true, 0),
            (UiRole::Edit, 120, 300, false, 1),
            (UiRole::Document, 470, 600, false, 0),
        ] {
            let (ex, hands) = setup("значок");
            let mut field = UiElement::new(vec![1, 7].into(), "Поиск", role, true);
            field.rect = Some(UiRect {
                left: 100,
                top: 80,
                right: 500,
                bottom,
            });
            hands.add(field, UiScript::Done).allow_drag().click_only();
            ex.execute(&req(1, ActionKind::LookImage), &cancel);
            next_round(&ex);
            let out = ex.execute(&req(2, ActionKind::ClickPoint { x, y: 200 }), &cancel);
            let there = matches!(&out, ActionOutcome::Done { evidence }
                if evidence.proof == Proof::Focused);
            assert_eq!(
                (there, hands.invoked().len()),
                (focused, pressed),
                "{out:?}"
            );
            assert_eq!(hands.dragged().is_empty(), !focused, "{role:?} {x}");
        }
    }

    /// Кнопка открытого диалога нажимается по номеру, хотя под ним лист; опасное согласие и кнопка
    /// самого окна нет.
    #[test]
    fn a_number_works_inside_an_open_dialog() {
        for (name, asked, over, pressed) in [
            ("Дополнительно", "Проверка подписи", true, 1),
            ("Да", "Удалить файл безвозвратно?", true, 0),
            ("Дополнительно", "Проверка подписи", false, 0),
        ] {
            let (ex, hands) = setup("под диалогом");
            let win = ex
                .desktop
                .foreground()
                .ok()
                .flatten()
                .unwrap_or_else(|| unreachable!());
            let rect = |left, top, right, bottom| {
                Some(UiRect {
                    left,
                    top,
                    right,
                    bottom,
                })
            };
            let mut sheet = UiElement::new(vec![1, 2].into(), "Лист", UiRole::Document, false);
            sheet.rect = rect(0, 60, 640, 480);
            let mut text = UiElement::new(vec![1, 3].into(), asked, UiRole::Text, true);
            text.rect = rect(300, 200, 500, 220);
            let mut button = UiElement::new(vec![1, 4].into(), name, UiRole::Button, true);
            button.rect = rect(300, 300, 380, 330);
            button.patterns = Patterns::INVOKE;
            (text.over, button.over) = (over, over);
            if !over {
                sheet.rect = None;
            }
            for e in [sheet, text, button.clone()] {
                hands.add(e, UiScript::Done);
            }
            ex.desktop.set_class(win, "#32770");
            let frame = Frame.frame(win).unwrap_or_else(|| unreachable!());
            let all = hands.find(win, &UiQuery::new("", None)).unwrap_or_default();
            let marks = numbered::marks(&frame, &all, &[], true);
            let n = numbered::number_of(&marks, &button.runtime_id);
            *ex.shot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Shot {
                window: win,
                frame: Arc::new(frame),
                sight: Sight::Whole,
                view: None,
                marks: marks.into(),
                picture: Picture::Given,
                shown: true,
                at: ex.clock.now(),
            });
            let n = n.unwrap_or_else(|| unreachable!("{name}: без номера"));
            let _ = ex.execute(&req(2, ActionKind::ClickNumber { n }), &CancelToken::new());
            assert_eq!(hands.invoked().len(), pressed, "{name} {over}");
        }
    }

    /// Под диалогом главное окно выключено: это не провал шага, а повод посмотреть на диалог.
    #[test]
    fn a_button_shut_by_a_dialog_is_told_as_one() {
        for (class, covered) in [("#32770", true), ("Notepad", false)] {
            let (ex, hands) = setup("значок");
            let win = ex
                .desktop
                .foreground()
                .ok()
                .flatten()
                .unwrap_or_else(|| unreachable!());
            ex.desktop.set_class(win, class);
            let off = UiElement::new(vec![1, 5].into(), "Готово", UiRole::Button, false);
            hands.add(off, UiScript::Done);
            let press = ActionKind::Press {
                app: None,
                target: alfred_domain::Target::new("Готово"),
            };
            let out = ex.execute(&req(1, press), &CancelToken::new());
            let told = matches!(&out, ActionOutcome::Failed(FailReason::LaunchFailed { detail })
                if detail == crate::COVERED);
            assert_eq!(told, covered, "{out:?}");
        }
    }
}
