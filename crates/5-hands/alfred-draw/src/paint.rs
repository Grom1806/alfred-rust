//! Рисование слоями в программе с холстом (пробная площадка Windows 11 Paint): найти холст по
//! пикселям, выбрать карандаш, измерить кисти, выбрать толщину и точный цвет через интерфейс
//! программы (UI Automation) и провести мазки. На холст мы только рисуем; всё остальное нажимается
//! элементами интерфейса, найденными по подписям и видам, без имён программ.

use std::time::Duration;

use alfred_desktop::{
    AfterStep, Desktop, Patterns, ToggleState, UiElement, UiHands, UiOp, UiQuery, UiRole,
    after_step, normalize,
};
use alfred_domain::WindowRef;

use crate::brush::{Brushes, calibrate};
use crate::canvas::Bitmap;
use crate::dabs::{Dabs, Located, WHITE};
use crate::painter::{Painting, Style, paint_plan};
use crate::plan::{CanvasRect, Plan, ScreenPt};
use crate::raster::Image;
use crate::run::{DrawIo, Drawn, Stop, Tools, run, why_failed, woke_up};
use crate::scene::Rgb;
use crate::wait::{bring_front, wait_palette, wait_sheet};

pub use crate::sheet::find_canvas;

/// Пиксели и окна экрана (только чтение, кроме одиночного нажатия по элементу интерфейса).
pub trait Screen {
    /// Цвет пикселя экрана.
    fn pixel(&mut self, x: i32, y: i32) -> Option<Rgb>;
    /// Прямоугольник окна на экране.
    fn window_rect(&mut self, window: WindowRef) -> Option<CanvasRect>;
    /// Окно впереди (корень).
    fn foreground(&mut self) -> Option<WindowRef>;
    /// Снимок холста для проверки результата. По умолчанию снимать нечем.
    fn grab(&mut self, canvas: CanvasRect) -> Option<Bitmap> {
        let _ = canvas;
        None
    }
}

/// Почему не нарисовалось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawError {
    /// Окно программы не вышло вперёд.
    NoFocus,
    /// Холст не найден (нет белого поля нужного размера).
    NoCanvas,
    /// Не нашлась кисть; в тексте что именно: ползунок толщины, цвет, измерение кистей.
    NoTool(&'static str),
    /// То же посреди рисунка: начатое уже на листе.
    Half(&'static str),
    /// Остановлено.
    Stopped(Stop),
}

const INVOKE_WAIT: Duration = Duration::from_millis(900);

/// Подписи ползунка толщины кисти.
const SIZE_LABELS: &[&str] = &[
    "размер",
    "толщин",
    "size",
    "width",
    "thickness",
    "größe",
    "breite",
    "stärke",
];
/// Подписи кнопки «отменить».
const UNDO_LABELS: &[&str] = &["отменить", "undo", "rückgängig", "rückgängig machen"];
/// Имена инструмента «взять цвет с холста», целиком. Двусмысленные последними: «палитра» и «выбор
/// цвета» бывают и кнопкой с окном цветов.
const PIPETTE: &[&str] = &[
    "пипетка",
    "color picker",
    "colour picker",
    "pick color",
    "eyedropper",
    "eyedropper tool",
    "pipette",
    "farbauswahl",
    "палитра",
    "выбор цвета",
];
/// Имена карандаша.
const PENCIL: &[&str] = &["карандаш", "pencil", "stift"];
/// Пауза после щелчка пипеткой, мс: щелчок идёт очередью мыши, а кисть нажимается мимо неё.
const PICK_MS: u64 = 30;
/// Столько раз через [`PICK_MS`] смотрим, отпустила ли программа пипетку.
const LET_GO_LOOKS: usize = 6;
/// Темнейший цвет для измерительных точек: на белом холсте он виден всегда.
const PROBE_COLOR: Rgb = Rgb(0, 0, 0);

/// Кисть программы через элементы интерфейса.
pub struct PaintTools<'a, D> {
    desktop: &'a D,
    pub(crate) window: WindowRef,
    pub(crate) palette: Vec<(Rgb, UiElement)>,
    /// Ползунок толщины.
    slider: Option<UiElement>,
    /// Измеренные кисти: значение ползунка для каждой ширины.
    pub(crate) brushes: Brushes,
    /// Выбранная сейчас ширина.
    pub(crate) size_now: Option<u8>,
    /// Память программы на последней проверке: от неё считается рост.
    memory_mark: Option<u64>,
    trace: Option<fn(&str)>,
    /// Краски на листе и инструменты, которыми берётся цвет: пипетка и кисть после неё.
    pub(crate) dabs: Option<Pick>,
    /// Что не вышло в последний раз: для понятного отказа.
    pub(crate) fail: std::cell::Cell<&'static str>,
}

/// Чем берётся точный цвет с листа.
pub(crate) struct Pick {
    pub(crate) dabs: Located,
    pub(crate) pipette: UiElement,
    pub(crate) pencil: UiElement,
    /// Программа оставляет пипетку в руке: ждать, пока отпустит, незачем.
    stays: std::cell::Cell<bool>,
}

impl<D: Desktop + UiHands> PaintTools<'_, D> {
    /// Взять цвет пипеткой с полоски красок и вернуться к кисти. `None` — как у [`Self::dip`].
    fn pick(&self, c: Rgb, io: &mut dyn DrawIo) -> Option<Rgb> {
        let clicked = self.dip(c, io)?;
        // Кисть возвращаем и после неудачного щелчка.
        (self.press(&self.dabs.as_ref()?.pencil) && clicked).then_some(c)
    }

    /// Щёлкнуть пипеткой по краске; кисть в руку не возвращается. `None` — такой краски нет, она
    /// закрыта или замазана, инструмент не нажался или вмешался хозяин; `Some(false)` — щелчок не
    /// ушёл.
    pub(crate) fn dip(&self, c: Rgb, io: &mut dyn DrawIo) -> Option<bool> {
        let pick = self.dabs.as_ref()?;
        let at = pick.dabs.find(c)?;
        // Поверх листа могло лечь уведомление, а краску мог задеть мазок: взялся бы чужой цвет.
        if io.pixel(at.x, at.y) != Some(c) {
            self.fail.set("краска на полоске закрыта или замазана");
            return None;
        }
        self.fail.set("цвет с полоски красок пипеткой не взялся");
        // Хозяин мог взять мышь: щелчок ушёл бы не туда.
        if !self.press(&pick.pipette) || io.interrupted().is_some() {
            return None;
        }
        let clicked = io.press(at);
        io.release();
        io.pause_ms(PICK_MS);
        self.let_go(io);
        // Программа могла замешкаться: ждём, как между мазками.
        if !woke_up(io) || io.interrupted().is_some() {
            return None;
        }
        Some(clicked)
    }

    /// Многие программы после взятого цвета сами возвращают прежний инструмент, и не сразу: взятый
    /// нами раньше этого выпал бы из руки. Ждём, пока пипетка отожмётся. Где она остаётся в руке,
    /// ждём один раз.
    fn let_go(&self, io: &mut dyn DrawIo) {
        let Some(pick) = self.dabs.as_ref().filter(|p| !p.stays.get()) else {
            return;
        };
        for _ in 0..LET_GO_LOOKS {
            if self.held(&pick.pipette) != Some(true) {
                return;
            }
            io.pause_ms(PICK_MS);
        }
        pick.stays.set(true);
    }

    /// Взят ли инструмент, по словам самой программы. `None`: она этого не говорит.
    pub(crate) fn held(&self, el: &UiElement) -> Option<bool> {
        if !el.patterns.contains(Patterns::TOGGLE) && !el.patterns.contains(Patterns::SELECT) {
            return None;
        }
        let state = self.desktop.read(self.window, el, INVOKE_WAIT).ok()?;
        state
            .toggle
            .map(|t| t == ToggleState::On)
            .or(state.selected)
    }

    /// Инструмент с таким именем целиком.
    pub(crate) fn tool(&self, names: &[&str]) -> Option<UiElement> {
        let roles = [
            UiRole::Button,
            UiRole::ListItem,
            UiRole::RadioButton,
            UiRole::MenuItem,
        ];
        names.iter().find_map(|n| {
            self.desktop
                .find(self.window, &UiQuery::new(n, None))
                .ok()?
                .into_iter()
                .find(|e| e.enabled && roles.contains(&e.role) && normalize(&e.name) == *n)
        })
    }

    /// Приготовить пипетку и краски: лист под `canvas` должен быть тем самым.
    fn ready_dabs(
        &mut self,
        dabs: Option<&Dabs>,
        canvas: CanvasRect,
        io: &mut dyn DrawIo,
    ) -> Result<(), DrawError> {
        let Some(dabs) = dabs else {
            return Ok(());
        };
        let found = dabs
            .locate(io, canvas)
            .ok_or(DrawError::NoTool("полоска красок на листе не видна"))?;
        let pipette = self
            .tool(PIPETTE)
            .ok_or(DrawError::NoTool("пипетка не найдена"))?;
        let pencil = self
            .tool(PENCIL)
            .ok_or(DrawError::NoTool("карандаш не найден"))?;
        self.dabs = Some(Pick {
            dabs: found,
            pipette,
            pencil,
            stays: std::cell::Cell::new(false),
        });
        Ok(())
    }

    /// Закрасить полоску красок белым: в готовом рисунке её нет. `Some` — не вышло, и почему.
    ///
    /// # Errors
    /// [`Stop`]: хозяин вмешался, ушло окно или отмена.
    pub(crate) fn hide_dabs(
        &mut self,
        io: &mut dyn DrawIo,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<&'static str>, Stop> {
        const LEFT: &str = "полоска красок под рисунком не закрасилась";
        let Some(dabs) = self.dabs.as_ref().map(|p| p.dabs.clone()) else {
            return Ok(None);
        };
        let Some(size) = self.brushes.widths().into_iter().find(|w| *w <= 20) else {
            return Ok(Some(LEFT));
        };
        let strokes = dabs.cover(WHITE, size);
        match run(&Plan { strokes }, dabs.strip, io, self, cancelled) {
            Ok(_) => {}
            Err(stop @ (Stop::Owner | Stop::Focus | Stop::Cancelled)) => return Err(stop),
            Err(_) => return Ok(Some(LEFT)),
        }
        // Последний мазок появляется на экране не сразу.
        let gone = (0..10).any(|_| {
            io.pause_ms(20);
            !dabs.visible(io)
        });
        Ok((!gone).then_some(LEFT))
    }

    /// Цвета, которые берутся точно: краски листа, а без них образцы палитры.
    fn ready_colors(&self, dabs: Option<&Dabs>) -> Vec<Rgb> {
        dabs.map_or_else(
            || self.palette.iter().map(|(c, _)| *c).collect(),
            |d| d.colors().to_vec(),
        )
    }

    pub(crate) fn press(&self, el: &UiElement) -> bool {
        self.desktop.invoke(self.window, el, INVOKE_WAIT).is_ok()
    }

    fn find_named(&self, names: &[&str], roles: &[UiRole]) -> Option<UiElement> {
        names.iter().find_map(|n| {
            self.desktop
                .find(self.window, &UiQuery::new(n, None))
                .ok()?
                .into_iter()
                .find(|e| e.enabled && roles.contains(&e.role))
        })
    }

    /// Выбрать карандаш (жёсткая кисть без сглаживания: толщина точна).
    pub fn pick_pencil(&self) -> bool {
        let roles = [
            UiRole::Button,
            UiRole::ListItem,
            UiRole::RadioButton,
            UiRole::MenuItem,
        ];
        self.find_named(PENCIL, &roles)
            .is_some_and(|el| self.press(&el))
    }

    /// Ползунок толщины: вытянутый элемент со значением и подписью про размер. Кнопки с этим
    /// словом («Изменить размер») не берутся: у ползунка нет кнопочного вида.
    fn find_slider(&self) -> Option<UiElement> {
        SIZE_LABELS.iter().find_map(|n| {
            self.desktop
                .find(self.window, &UiQuery::new(n, Some(UiRole::Number)))
                .ok()?
                .into_iter()
                .find(|e| {
                    e.enabled
                        && e.patterns.contains(Patterns::VALUE)
                        && e.rect.is_some_and(|r| {
                            let (w, h) = (r.right - r.left, r.bottom - r.top);
                            w > 2 * h || h > 2 * w
                        })
                })
        })
    }

    /// Поставить значение ползунка.
    pub(crate) fn set_slider(&self, value: i32) -> bool {
        self.slider.as_ref().is_some_and(|el| {
            self.desktop
                .act(
                    self.window,
                    el,
                    &UiOp::SetValue(value.to_string().into()),
                    INVOKE_WAIT,
                )
                .is_ok()
        })
    }

    /// Отменить последнее действие кнопкой программы.
    pub(crate) fn undo(&self) -> bool {
        UNDO_LABELS.iter().any(|n| {
            // Доступность не смотрим: снимок окна мог отстать от только что нарисованной точки.
            self.desktop
                .find(self.window, &UiQuery::new(n, Some(UiRole::Button)))
                .ok()
                .and_then(|v| v.into_iter().find(|e| normalize(&e.name) == *n))
                .is_some_and(|el| self.press(&el))
        })
    }

    /// Палитра есть, в ней найден тёмный цвет для проб, и нажатие на него проходит.
    fn check_probe_color(&mut self, io: &mut dyn DrawIo) -> Result<(), DrawError> {
        if self.dabs.is_some() {
            if self.color(PROBE_COLOR, io).is_none() {
                return Err(match why_failed(io) {
                    Stop::Tool => DrawError::NoTool(self.fail.get()),
                    stop => DrawError::Stopped(stop),
                });
            }
            // Под именем пипетки могла оказаться кнопка, открывающая своё окно.
            if !self.program_alive(io) {
                return Err(DrawError::NoTool(
                    "после нажатия на пипетку программа молчит или ждёт ответа",
                ));
            }
            return Ok(());
        }
        if self.palette.is_empty() {
            return Err(DrawError::NoTool("палитра на экране не найдена"));
        }
        if self.swatch(PROBE_COLOR).is_none() {
            return Err(DrawError::NoTool("в палитре нет тёмного цвета для проб"));
        }
        if self.color(PROBE_COLOR, io).is_none() {
            return Err(DrawError::NoTool("нажатие на тёмный образец не вышло"));
        }
        Ok(())
    }

    /// Отметка этапа: память программы в МБ (если читается) и пояснение.
    pub(crate) fn mark(&self, stage: &str) {
        if let Some(trace) = self.trace {
            let mb = self
                .desktop
                .process_memory(self.window.pid)
                .ok()
                .flatten()
                .map_or_else(|| "?".to_owned(), |b| (b >> 20).to_string());
            trace(&format!("этап «{stage}»: память программы {mb} МБ"));
        }
    }

    /// После шага, который мог открыть окно: программа цела? `false` — молчит или ждёт ответа,
    /// дальше ничего не нажимаем. Гаснущее окно на миг занимает программу, поэтому молчание
    /// считается настоящим, только если держится несколько проверок подряд.
    pub(crate) fn program_alive(&mut self, io: &mut dyn DrawIo) -> bool {
        let mut state = after_step(self.desktop, self.window, self.memory_mark);
        for _ in 0..SETTLE_LOOKS {
            if !matches!(state, AfterStep::Silent | AfterStep::Question(_)) {
                break;
            }
            io.pause_ms(SETTLE_GAP_MS);
            state = after_step(self.desktop, self.window, self.memory_mark);
        }
        self.memory_mark = self
            .desktop
            .process_memory(self.window.pid)
            .ok()
            .flatten()
            .or(self.memory_mark);
        if let Some(trace) = self.trace {
            trace(&format!("после шага: {state:?}"));
        }
        !matches!(state, AfterStep::Silent | AfterStep::Question(_))
    }

    /// Ближайший по цвету образец палитры: запасной путь, когда свой цвет завести нельзя.
    fn nearest_swatch(&self, c: Rgb) -> Option<(Rgb, &UiElement)> {
        self.palette
            .iter()
            .min_by_key(|(p, _)| p.dist2(c))
            .map(|(p, e)| (*p, e))
    }

    /// Образец палитры нужного цвета точно, без «ближайшего».
    fn swatch(&self, c: Rgb) -> Option<&UiElement> {
        self.palette.iter().find(|(p, _)| *p == c).map(|(_, e)| e)
    }
}

impl<D: Desktop + UiHands> Tools for PaintTools<'_, D> {
    fn color(&mut self, c: Rgb, io: &mut dyn DrawIo) -> Option<Rgb> {
        if let Some(pick) = &self.dabs
            && pick.dabs.find(c).is_some()
        {
            return self.pick(c, io);
        }
        if let Some(el) = self.swatch(c) {
            return self.press(el).then_some(c);
        }
        // Нужного образца нет (его не завели или он не появился): ближайший, рисунок беднее.
        let (real, el) = self.nearest_swatch(c)?;
        self.press(el).then_some(real)
    }

    fn size(&mut self, px: u8, _: &mut dyn DrawIo) -> bool {
        if self.size_now == Some(px) {
            return true;
        }
        let ok = self
            .brushes
            .value_of(px)
            .is_some_and(|v| self.set_slider(v));
        if ok {
            self.size_now = Some(px);
        } else {
            self.fail.set("толщина не поставилась ползунком");
        }
        ok
    }
}

/// Сколько раз и с каким шагом перепроверяем «молчит» после шага, пока окно гаснет.
const SETTLE_LOOKS: u32 = 8;
const SETTLE_GAP_MS: u64 = 150;

/// Итог живописи в программе.
#[derive(Debug, Clone)]
pub struct Painted {
    /// Сколько мазков и смен цвета.
    pub drawn: Drawn,
    /// Расчёт: план, образец и холст, каким его видит расчёт.
    pub painting: Painting,
    /// Измеренные кисти.
    pub brushes: Brushes,
    /// Холст на экране.
    pub canvas: CanvasRect,
    /// Снимок холста после последнего мазка, если снять было чем.
    pub shot: Option<Bitmap>,
    /// Чего программе не хватило и чем это заменено (честный отчёт для хозяина): незнакомая
    /// программа с другими подписями проходит тем же путём, но рисунок может выйти беднее.
    pub notes: Vec<&'static str>,
}

/// Настройки рисования в программе.
#[derive(Debug, Clone, Default)]
pub struct DrawOptions {
    /// Окно открыто на листе с этими красками: точные цвета берутся пипеткой с него.
    pub dabs: Option<Dabs>,
    /// Куда печатать отметки этапов (память программы, исходы проверок): для живых прогонов.
    pub trace: Option<fn(&str)>,
}

/// Нарисовать картинку слоями в окне программы, цветами её палитры ([`DrawOptions::default`]).
///
/// # Errors
/// См. [`draw_with`].
pub fn draw_in_paint<D, I>(
    desktop: &D,
    io: &mut I,
    window: WindowRef,
    image: &Image,
    max_strokes: Option<usize>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Painted, DrawError>
where
    D: Desktop + UiHands,
    I: DrawIo,
{
    draw_with(
        desktop,
        io,
        window,
        image,
        max_strokes,
        &DrawOptions::default(),
        cancelled,
    )
}

/// Вывести окно вперёд, найти лист, кисть, ползунок и краски.
///
/// # Errors
/// [`DrawError`]: окно не вышло вперёд, лист, ползунок или краски не найдены, остановлено.
pub(crate) fn prepare<'a, D: Desktop + UiHands>(
    desktop: &'a D,
    io: &mut dyn DrawIo,
    window: WindowRef,
    options: &DrawOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<(PaintTools<'a, D>, CanvasRect, Vec<&'static str>), DrawError> {
    bring_front(desktop, io, window, cancelled)?;
    // Дать окну отрисоваться после вывода вперёд.
    io.pause_ms(250);
    let canvas = wait_sheet(io, window, options.dabs.as_ref(), cancelled)?;
    let palette = wait_palette(desktop, io, window, cancelled);
    if cancelled() {
        return Err(DrawError::Stopped(Stop::Cancelled));
    }
    let mut tools = PaintTools {
        desktop,
        window,
        palette,
        slider: None,
        brushes: Brushes::default(),
        size_now: None,
        memory_mark: desktop.process_memory(window.pid).ok().flatten(),
        trace: options.trace,
        dabs: None,
        fail: std::cell::Cell::new("кисть или цвет не выбрались"),
    };
    let mut notes = Vec::new();
    if !tools.pick_pencil() {
        notes.push("кисть «карандаш» не найдена по подписи: рисую той, что выбрана в программе");
    }
    tools.slider = tools.find_slider();
    if tools.slider.is_none() {
        return Err(DrawError::NoTool("ползунок толщины не найден"));
    }
    tools.ready_dabs(options.dabs.as_ref(), canvas, io)?;
    tools.check_probe_color(io)?;
    Ok((tools, canvas, notes))
}

/// Нарисовать картинку слоями в окне программы. Окно уже существует; здесь оно выводится вперёд.
/// Толщина и цвет меняются через элементы окна; не вышло выбрать — рисование прекращается
/// ошибкой, текущей кистью не рисуем.
///
/// # Errors
/// [`DrawError`]: окно не вышло вперёд, холст или кисть не найдены, рисование остановлено.
pub fn draw_with<D, I>(
    desktop: &D,
    io: &mut I,
    window: WindowRef,
    image: &Image,
    max_strokes: Option<usize>,
    options: &DrawOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<Painted, DrawError>
where
    D: Desktop + UiHands,
    I: DrawIo,
{
    let (mut tools, canvas, mut notes) = prepare(desktop, io, window, options, cancelled)?;
    // Мерим кисти точками в середине чистого холста и стираем их отменой.
    let middle = ScreenPt {
        x: (canvas.left + canvas.right) / 2,
        y: (canvas.top + canvas.bottom) / 2,
    };
    // Что именно не вышло, чтобы отказ был понятен: ползунок, точка или отмена.
    let failed =
        std::cell::Cell::new("точка на холсте не видна: кисть не карандаш или цвет не выбрался");
    let brushes = calibrate(
        io,
        middle,
        &Style::default().brushes,
        &mut |v| {
            let ok = tools.set_slider(v);
            if !ok {
                failed.set("ползунок толщины не принял значение");
            }
            ok
        },
        &mut |_| {
            let ok = tools.undo();
            if !ok {
                failed.set("кнопка отмены не нажалась");
            }
            ok
        },
        cancelled,
    )
    .map_err(|stop| match stop {
        Stop::Tool => DrawError::NoTool(failed.get()),
        other => DrawError::Stopped(other),
    })?;
    let style = Style {
        brushes: brushes.widths(),
        square_max: brushes.square_max,
        fixed: tools.ready_colors(options.dabs.as_ref()),
        max_strokes: max_strokes.unwrap_or(Style::default().max_strokes),
        ..Style::default()
    };
    tools.brushes = brushes.clone();
    let painting = paint_plan(image, canvas, &style).ok_or(DrawError::NoCanvas)?;
    let drawn =
        run(&painting.plan, canvas, io, &mut tools, cancelled).map_err(|stop| match stop {
            Stop::Tool => DrawError::NoTool(tools.fail.get()),
            other => DrawError::Stopped(other),
        })?;
    tools.mark("после мазков");
    let shot = io
        .grab(canvas)
        .inspect(|_| tools.mark("после снимка холста"));
    notes.extend(tools.hide_dabs(io, cancelled).map_err(DrawError::Stopped)?);
    Ok(Painted {
        drawn,
        painting,
        brushes,
        canvas,
        shot,
        notes,
    })
}
