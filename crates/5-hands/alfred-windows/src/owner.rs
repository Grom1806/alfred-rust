//! Вернулся ли хозяин, пока Альфред сам нажимает клавиши.
//!
//! Счётчик простоя системы сбрасывает и свой ввод, поэтому он не отвечает на вопрос. Здесь перед
//! каждой своей отправкой сверяется метка последнего ввода: она либо прежняя, либо попадает в
//! промежуток собственной отправки, либо это рука хозяина. Во время слежения ввод, который
//! пришёл бы под его рукой, не посылается. Какие клавиши нажаты, не читается никогда.

#[cfg(windows)]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

/// Метка системы грубее настоящего времени.
const COARSE_MS: u32 = 16;
/// Посланное событие система отмечает позже, под нагрузкой заметно: вживую 22.12 своя клавиша
/// отметилась через 78 мс и сошла за хозяина. Рука хозяина видна в первой
/// же паузе длиннее этого; мазки мыши без пауз стережёт ещё и место курсора (`draw_io`).
const LAG_MS: u32 = 120;

/// Дольше этого действие через UI Automation своим не считается: нажатие, открывшее диалог, может
/// не возвращаться, пока диалог не закроют, а за это время хозяин успеет вернуться.
const ACT_MS: u32 = 1500;

/// Сколько раз Альфред посылал клавиши и мышь с запуска программы.
#[cfg(windows)]
static SENT: AtomicU32 = AtomicU32::new(0);

/// Место курсора на экране.
type Place = Option<(i32, i32)>;

/// Идущее действие через UI Automation.
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Acting {
    id: u32,
    from: u32,
    /// Где стоял курсор: клавиши поставщика его не двигают, рука хозяина двигает.
    cursor: Place,
}

#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
struct State {
    active: bool,
    /// Последняя метка, чьё происхождение известно.
    known: Option<u32>,
    /// Промежуток последней своей отправки.
    sent: Option<(u32, u32)>,
    acting: Option<Acting>,
    /// Где остался курсор после последнего действия; своя отправка это забывает.
    rest: Option<Place>,
    /// Курсор сдвинулся посреди своего действия.
    moved: bool,
    came: bool,
    /// Метка начала слежения.
    began: Option<u32>,
    /// Сколько раз посылали своё.
    sends: u32,
    /// Метка, из-за которой решили, что хозяин вернулся.
    odd: Option<u32>,
}

/// По чему решено, что хозяин вернулся. Только времена: что нажато, не читается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerSign {
    /// Мс от начала слежения.
    pub after_start: Option<u32>,
    /// Мс от конца последней своей отправки; отрицательное — чужой ввод был раньше неё.
    pub after_own: Option<i32>,
    /// Курсор сдвинулся, пока шло своё действие без мыши.
    pub moved: bool,
    /// Сколько раз Альфред посылал своё.
    pub sends: u32,
}

impl State {
    const fn idle() -> Self {
        Self {
            active: false,
            known: None,
            sent: None,
            acting: None,
            rest: None,
            moved: false,
            came: false,
            began: None,
            sends: 0,
            odd: None,
        }
    }

    const fn start(tick: Option<u32>) -> Self {
        Self {
            active: true,
            known: tick,
            sent: None,
            acting: None,
            rest: None,
            moved: false,
            came: false,
            began: tick,
            sends: 0,
            odd: None,
        }
    }

    /// Послать своё и запомнить, когда.
    #[cfg(windows)]
    fn record<T>(&mut self, send: impl FnOnce() -> T) -> T {
        SENT.fetch_add(1, Ordering::Relaxed);
        let from = crate::sys::tick_now();
        let out = send();
        self.sent = Some((from, crate::sys::tick_now()));
        self.sends = self.sends.saturating_add(1);
        // Послали сами, пока прежнее действие висит в диалоге: дальше оно ничего не оправдывает.
        self.acting = None;
        self.rest = None;
        out
    }

    /// Действие начинается; возвращает его номер. Поздняя метка только что посланного тоже своя.
    /// `None`: между двумя действиями подряд курсор сдвинулся, это хозяин.
    #[cfg(any(windows, test))]
    fn act_from(&mut self, now: u32, cursor: Place) -> Option<u32> {
        let near = self
            .sent
            .map(|(_, to)| to)
            .filter(|to| now.wrapping_sub(*to) <= LAG_MS);
        if near.is_some() && self.rest.is_some_and(|rest| rest != cursor) {
            self.moved_by_owner();
            return None;
        }
        let id = self.sends;
        self.sends = self.sends.wrapping_add(1);
        self.acting = Some(Acting {
            id,
            from: near.unwrap_or(now),
            cursor,
        });
        Some(id)
    }

    /// Действие `id` кончилось: его промежуток, но не длиннее [`ACT_MS`], считается своей отправкой.
    /// Чужой номер: за это время началось или послалось новое, и прежнее его не затирает.
    #[cfg(any(windows, test))]
    fn act_to(&mut self, id: u32, now: u32, cursor: Place) {
        if self.acting.as_ref().is_none_or(|a| a.id != id) {
            return;
        }
        self.still(cursor);
        if let Some(Acting { from, .. }) = self.acting.take() {
            let spent = now.wrapping_sub(from).min(ACT_MS);
            self.sent = Some((from, from.wrapping_add(spent)));
            self.rest = Some(cursor);
        }
    }

    /// Стоит ли курсор там же, где при начале идущего действия.
    fn still(&mut self, cursor: Place) {
        if self.acting.as_ref().is_some_and(|a| a.cursor != cursor) {
            self.moved_by_owner();
        }
    }

    const fn moved_by_owner(&mut self) {
        if self.active && !self.came {
            self.came = true;
            self.moved = true;
        }
    }

    /// Учесть метку. Неизвестная метка считается вернувшимся хозяином.
    fn see(&mut self, tick: Option<u32>) -> bool {
        if !self.active || self.came {
            return self.came;
        }
        let ours = |t: u32| {
            // Действие ещё идёт: конца не знаем, поэтому только до предела.
            self.acting
                .as_ref()
                .is_some_and(|a| t.wrapping_sub(a.from.wrapping_sub(COARSE_MS)) <= ACT_MS)
                || self.sent.is_some_and(|(from, to)| {
                    let from = from.wrapping_sub(COARSE_MS);
                    t.wrapping_sub(from) <= to.wrapping_add(LAG_MS).wrapping_sub(from)
                })
        };
        match tick {
            Some(t) if self.known == Some(t) || ours(t) => self.known = tick,
            _ => {
                self.came = true;
                self.odd = tick;
            }
        }
        self.came
    }
}

static STATE: Mutex<State> = Mutex::new(State::idle());

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

fn place() -> Place {
    #[cfg(windows)]
    return crate::sys::cursor_at();
    #[cfg(not(windows))]
    None
}

/// Вернулся ли хозяин к этому мигу: по метке ввода, а посреди своего действия и по курсору.
fn came(s: &mut State) -> bool {
    if !s.active {
        return false;
    }
    if s.acting.is_some() {
        s.still(place());
    }
    s.see(crate::last_input_tick())
}

/// Слежение; кончается вместе со значением.
#[derive(Debug)]
pub struct OwnerWatch(());

/// Начать следить: с этого мига любой чужой ввод значит, что хозяин вернулся.
#[must_use]
pub fn watch_owner() -> OwnerWatch {
    with(begin);
    OwnerWatch(())
}

/// Только что посланное своё система могла ещё не отметить: его промежуток переходит в слежение.
fn begin(s: &mut State) {
    let sent = s.sent;
    *s = State::start(crate::last_input_tick());
    s.sent = sent;
}

impl OwnerWatch {
    /// Хозяин отошёл: прежний ввод забыт, с этого мига следим заново.
    pub fn again(&self) {
        with(begin);
    }
}

impl Drop for OwnerWatch {
    fn drop(&mut self) {
        with(|s| {
            let sent = s.sent;
            *s = State::idle();
            s.sent = sent;
        });
    }
}

/// Тронул ли хозяин ввод с начала слежения; без слежения `false`.
#[must_use]
pub fn owner_came() -> bool {
    with(came)
}

/// Почему решено, что хозяин вернулся. `None`: не вернулся или слежения нет.
#[must_use]
pub fn owner_sign() -> Option<OwnerSign> {
    with(|s| {
        (s.active && s.came).then(|| OwnerSign {
            after_start: s.odd.zip(s.began).map(|(t, from)| t.wrapping_sub(from)),
            after_own: s
                .odd
                .zip(s.sent)
                .map(|(t, (_, to))| t.wrapping_sub(to).cast_signed()),
            moved: s.moved,
            sends: s.sends,
        })
    })
}

/// Сторож своего листа: трогал ли хозяин окна этой программы. Кончается вместе со значением;
/// сторож один, новый отменяет прежнего.
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct SheetGuard {
    pid: u32,
    /// Хозяин уже был здесь, когда сторож встал: что он успел сделать, неизвестно.
    late: bool,
}

impl SheetGuard {
    /// Стеречь окна процесса `pid` с этого мига. Хозяин уже вернулся: сторож опоздал.
    #[must_use]
    pub fn new(pid: u32) -> Self {
        #[cfg(windows)]
        crate::sys::guard(pid);
        Self {
            pid,
            late: owner_came(),
        }
    }

    /// Точно ли хозяин не трогал их: ни клавиши, пока они впереди, ни кнопки мыши над ними. Не
    /// уследили: `false`.
    #[must_use]
    pub fn untouched(&self) -> bool {
        #[cfg(windows)]
        return !self.late && crate::sys::untouched(self.pid);
        #[cfg(not(windows))]
        false
    }
}

impl Drop for SheetGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        crate::sys::unguard(self.pid);
    }
}

/// Идёт ли слежение: хозяина нет, и работает урок в своём окне.
#[cfg(windows)]
pub(crate) fn watching() -> bool {
    with(|s| s.active)
}

/// Номер последней своей отправки: сменился, значит Альфред с тех пор что-то нажал или напечатал.
#[cfg(windows)]
pub(crate) fn last_sent() -> u32 {
    SENT.load(Ordering::Relaxed)
}

/// Своей ли отправкой оставлена эта метка последнего ввода.
#[cfg(windows)]
pub(crate) fn just_sent(tick: Option<u32>) -> bool {
    let sent = with(|s| s.sent);
    sent.zip(tick).is_some_and(|((from, to), tick)| {
        tick.wrapping_sub(from.wrapping_sub(COARSE_MS))
            <= to.wrapping_sub(from) + COARSE_MS + LAG_MS
    })
}

/// Идёт ли сейчас своя отправка или только что кончилась: клавиша без устройства тогда своя.
#[cfg(windows)]
pub(crate) fn sending() -> bool {
    with(|s| {
        let now = crate::sys::tick_now();
        s.sent.is_some_and(|(_, to)| now.wrapping_sub(to) <= LAG_MS)
            || s.acting
                .as_ref()
                .is_some_and(|a| now.wrapping_sub(a.from) <= ACT_MS)
    })
}

/// Своя отправка ввода: `send` не зовётся, если хозяин уже за компьютером.
#[cfg(windows)]
pub(crate) fn own_input<T>(send: impl FnOnce() -> T) -> Result<T, &'static str> {
    // Замок держится всю отправку: иначе соседний поток увидел бы свои клавиши раньше, чем
    // записан их промежуток, и принял бы их за руку хозяина.
    with(|s| {
        if came(s) {
            return Err("хозяин вернулся, ничего не нажимаю");
        }
        // Идёт дело хозяина, а он сам взялся за клавиатуру: буквы не должны смешаться.
        if crate::sys::owner_hand().is_some_and(alfred_desktop::OwnerHand::typing) {
            return Err("вы печатаете, дальше не продолжаю");
        }
        Ok(s.record(send))
    })
}

/// Отпустить своё нажатое: посылается всегда, иначе клавиша или кнопка залипла бы у хозяина.
#[cfg(windows)]
pub(crate) fn own_release<T>(send: impl FnOnce() -> T) -> T {
    with(|s| {
        came(s);
        s.record(send)
    })
}

/// Своё действие через UI Automation. Классические меню программ система раскрывает и закрывает
/// клавишами, посланными от нашего имени (`WindowsMenu` в поставщиках Microsoft), и без этого
/// промежутка они сходили за руку хозяина. `None`: хозяин вернулся, действие не начато. Замок на
/// время действия не держится: чужая программа может отвечать долго.
#[cfg(windows)]
pub(crate) fn own_action<T>(act: impl FnOnce() -> T) -> Option<T> {
    let begun = with(|s| {
        if came(s) {
            return Err(());
        }
        if !s.active {
            return Ok(None);
        }
        s.act_from(crate::sys::tick_now(), place())
            .map(Some)
            .ok_or(())
    });
    let id = begun.ok()?;
    let out = act();
    if let Some(id) = id {
        with(|s| s.act_to(id, crate::sys::tick_now(), place()));
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn own_keys_are_told_from_the_owners_hand() {
        let mut s = State::start(Some(1000));
        assert!(!s.see(Some(1000)));
        s.sent = Some((5000, 5003));
        assert!(!s.see(Some(4990)), "метка своей отправки");
        assert!(!s.see(Some(4990)), "и дальше она известна");
        assert!(s.see(Some(5200)), "рука хозяина");
        assert!(s.see(Some(4990)), "возвращение не забывается");
        // Счётчик системы переполняется раз в 49 дней.
        let mut s = State::start(Some(1));
        s.sent = Some((u32::MAX - 1, 3));
        assert!(!s.see(Some(5)));
        // Без слежения вопроса нет, неизвестная метка при слежении это «вернулся».
        assert!(!State::idle().see(Some(7)));
        assert!(State::start(Some(1)).see(None));
    }

    #[test]
    fn menus_opened_through_uia_send_keys_of_their_own() {
        let here = Some((10, 10));
        let begin = || {
            let mut s = State::start(Some(1000));
            let id = s.act_from(6000, here).unwrap();
            (s, id)
        };
        let (mut s, id) = begin();
        assert!(!s.see(Some(7400)), "метка посреди своего действия");
        s.act_to(id, 7450, here);
        assert!(!s.see(Some(7500)), "поздняя метка действия");
        assert!(s.see(Some(7700)), "рука хозяина после действия");
        // Нажатие висит в диалоге: дальше предела своего нет ни сразу, ни задним числом.
        let (mut s, id) = begin();
        assert!(s.see(Some(9000)));
        let (mut s, _) = begin();
        s.act_to(id, 12_000, here);
        assert!(s.see(Some(9000)));
        // Прежнее действие кончилось позже нового: новое не затирается.
        let (mut s, old) = begin();
        let new = s.act_from(9000, here).unwrap();
        s.act_to(new, 9100, here);
        s.act_to(old, 9200, here);
        assert_eq!(s.sent, Some((9000, 9100)));
        // Мышь двигает хозяин: посреди действия и между двумя подряд.
        let (mut s, _) = begin();
        s.still(Some((11, 10)));
        assert!(s.came && s.moved);
        let (mut s, id) = begin();
        s.act_to(id, 6100, here);
        assert_eq!(s.act_from(6150, Some((11, 10))), None);
        assert!(s.came);
    }
}
