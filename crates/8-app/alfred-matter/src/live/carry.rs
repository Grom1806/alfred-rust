//! Перенос окна: точки обнимают настоящее окно и едут вместе с ним.
//!
//! Двигают окно руки Альфреда. Материя смотрит, где оно сейчас, и говорит рукам, когда держит его:
//! раньше они его не тронут. Здесь счёт: как обхват поспевает за окном, когда берётся крепче и когда
//! отпускает.

use serde::{Deserialize, Serialize};

use super::Reply;
use crate::flow::Manner;

/// Левый, верхний, правый и нижний край в точках всех экранов: у них одно начало, на какой бы экран
/// показ ни перешёл.
type Edges = [i32; 4];

/// Окно, которое сейчас повезут.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carried {
    /// Каким номером его знает Windows.
    pub id: u64,
    /// Где оно стоит.
    pub from: Edges,
    /// Где встанет.
    pub to: Edges,
}

impl Carried {
    /// Уехало ли окно без точек, если теперь его видно в `seen`. Задетое мышью стоит как стояло, а
    /// соседнее место бывает и ближе [`NEAR`], поэтому важно ещё, к какому из двух оно ближе.
    pub fn has_left(&self, seen: Edges) -> bool {
        let gone = apart(seen, self.from);
        gone > NEAR || apart(seen, self.to) < gone
    }
}

/// Слово рукам об окне с этим номером.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Word {
    /// Точки обняли его: можно везти.
    Held(u64),
    /// Точек у него не будет: везите сразу.
    Free(u64),
}

/// Обещание ответить рукам, которые ждут у окна. Отвечает оно само, когда его роняют, поэтому слово
/// всегда ровно одно: где бы просьбу ни бросили, руки услышат «везите без нас».
pub struct Promise<'a> {
    window: Carried,
    tell: &'a dyn Fn(Reply),
    is_kept: bool,
}

impl<'a> Promise<'a> {
    /// Руки просят обнять `window` и ждут слова.
    pub fn new(window: Carried, tell: &'a dyn Fn(Reply)) -> Self {
        Self {
            window,
            tell,
            is_kept: false,
        }
    }

    /// Об этом ли оно окне и об этой ли его дороге.
    pub fn is_about(&self, window: &Carried) -> bool {
        self.window == *window
    }

    /// Точки держат окно.
    pub fn keep(mut self) {
        self.is_kept = true;
    }
}

impl Drop for Promise<'_> {
    fn drop(&mut self) {
        let word = if self.is_kept { Word::Held } else { Word::Free };
        (self.tell)(Reply::Window(word(self.window.id)));
    }
}

/// Хлынуть к окну и обхватить его, пока оно стоит. Руки трогают его по слову точек, но ждут не
/// дольше 0,9 с, а в них входит и дорога строки, и расчёт. Каждая доля секунды здесь это ожидание
/// хозяина, поэтому полёт короче, чем у фигур.
pub const GRAB: Manner = Manner {
    spread: 0.18,
    flight: 0.26,
    ..Manner::HUG
};

/// Насколько крепко держат окно, пока точки собираются, всю дорогу и уже на месте.
pub(super) const TAKES: f32 = 0.45;
const HOLDS: f32 = 1.0;
const LEAVES: f32 = 0.3;

/// За столько до посадки последних точек рукам говорят «держим»: слово ещё в пути, а трогается окно
/// мягко.
const EARLY: f32 = 0.08;
/// Столько окно должно простоять, чтобы считаться доехавшим; там, где его и ждали, хватает меньшего.
/// Вдали от места оно замирает и посреди дела: развёрнутому сначала возвращают обычный вид.
const STANDS: f64 = 0.5;
const STANDS_THERE: f64 = 0.04;
/// Ближе этого к обещанному месту оно уже там.
const NEAR: i32 = 24;
/// Столько после слова «держим» ждут, пока окно тронется, и столько обхват держится самое большее.
const STARTS: f64 = 1.5;
const LONGEST: f64 = 4.0;
/// За новое берутся не раньше, чем через столько после посадки: иначе её не видно.
const SETTLES: f64 = 0.25;
/// Столько точки остаются у окна сами, если нового не попросили: дело сделано, висеть незачем.
const LINGERS: f64 = 0.55;
/// Как быстро точки стягиваются к окну, сменившему размер разом, в долях секунды: за те же две
/// десятых, за какие его сжимает или разворачивает сама Windows.
const GATHERS: f32 = 15.0;

/// Край окна. Программа двигает его рывками от кадра к кадру: обхват идёт ровно, не дрожит вместе с
/// ним и на ровном ходу не отстаёт.
#[derive(Clone, Copy, Debug)]
struct Edge {
    at: f32,
    speed: f32,
    /// Насколько точки ещё в стороне: окно сменило размер разом, а они к нему стягиваются.
    aside: f32,
}

impl Edge {
    /// Прошло `dt` секунд, и край теперь видно в `seen`.
    fn follow(&mut self, seen: f32, dt: f32) {
        /// Чем больше, тем быстрее забывается прежнее, в долях секунды.
        const QUICK: f32 = 55.0;
        let keep = (-QUICK * dt).exp();
        let guess = self.at + self.speed * dt;
        let miss = seen - guess;
        self.at = guess + miss * (1.0 - keep * keep);
        self.speed += miss * (1.0 - keep) * (1.0 - keep) / dt;
        self.aside *= (-GATHERS * dt).exp();
    }

    /// Край разом оказался в `seen`, а всё окно идёт со скоростью `speed`.
    fn jump(&mut self, seen: f32, speed: f32) {
        self.aside += self.at - seen;
        self.at = seen;
        self.speed = speed;
    }

    /// Где он будет через `ahead` секунд.
    fn soon(&self, ahead: f32) -> f32 {
        self.at + self.speed * ahead + self.aside
    }
}

/// Обхват в этом кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    /// Где он: левый, верхний, правый и нижний край.
    pub edges: [f32; 4],
    /// Насколько крепок, от 0 до 1.
    pub grip: f32,
    /// Окно только что встало на место.
    pub lands: bool,
}

/// Обхват одного окна от начала до конца. Время в секундах.
#[derive(Clone, Debug)]
pub struct Grasp {
    window: Carried,
    edges: [Edge; 4],
    grip: f32,
    /// Где окно видели в последний раз и с какой секунды оно там стоит.
    seen: Edges,
    stands: f64,
    began: f64,
    /// Когда сядут последние точки, по часам полёта, и с какой секунды они держат окно.
    gathers: f32,
    held: Option<f64>,
    /// Тронулось ли оно уже у них в руках и когда встало.
    moved: bool,
    landed: Option<f64>,
    /// Держать нечего: окна не видно или оно уехало раньше точек.
    gone: bool,
}

impl Grasp {
    /// Точки тронулись к окну `window`, которое видно в `seen`; последние сядут, когда на часах
    /// полёта будет `gathers`.
    pub fn new(window: Carried, seen: Edges, gathers: f32, now: f64) -> Self {
        let still = |at: i32| Edge {
            at: at as f32,
            speed: 0.0,
            aside: 0.0,
        };
        Self {
            window,
            edges: seen.map(still),
            grip: TAKES,
            seen,
            stands: now,
            began: now,
            gathers,
            held: None,
            moved: false,
            landed: None,
            gone: false,
        }
    }

    /// Прошло `dt` секунд, и окно теперь видно в `seen`; `None`: его больше нет. Кадр появится на
    /// экране через `ahead` секунд, обхват рисуется уже там.
    ///
    /// У полёта свои часы, `flown`: после долгого кадра точки не прыгают, а отстают, и слово ждёт их,
    /// а не срока. Окно, которое уехало раньше точек, они не догоняют: обхват остаётся, где был, и
    /// отпускает.
    pub fn step(
        &mut self,
        seen: Option<Edges>,
        (now, flown): (f64, f32),
        dt: f32,
        ahead: f32,
    ) -> Hold {
        let dt = dt.max(0.001);
        let mut lands = false;
        let is_late = |seen: Edges| self.held.is_none() && self.window.has_left(seen);
        if let Some(seen) = seen.filter(|seen| !self.gone && !is_late(*seen)) {
            if seen != self.seen {
                if is_resized(self.seen, seen) {
                    self.reshape(seen);
                }
                self.moved = self.held.is_some();
                self.stands = now;
                self.seen = seen;
            }
            if self.held.is_none() && flown >= self.gathers - EARLY {
                self.held = Some(now);
            }
            let there = apart(seen, self.window.to) < NEAR;
            let enough = if there { STANDS_THERE } else { STANDS };
            if self.landed.is_none() && self.moved && now - self.stands >= enough {
                self.landed = Some(now);
                lands = true;
            }
        } else {
            self.gone = true;
        }
        for (edge, seen) in self.edges.iter_mut().zip(self.seen) {
            edge.follow(seen as f32, dt);
        }
        let grip = match (self.held, self.landed) {
            (_, Some(_)) => LEAVES,
            (Some(_), None) => HOLDS,
            (None, None) => TAKES,
        };
        self.grip += (grip - self.grip) * (1.0 - (-9.0 * dt).exp());
        Hold {
            edges: self.edges.map(|edge| edge.soon(ahead)),
            grip: self.grip,
            lands,
        }
    }

    /// Окно сменило размер разом: развёрнутому вернули обычный вид, или оно прижалось к краю. Гнаться
    /// за такими краями нельзя: точки проскочили бы их и сжали окно в полоску.
    fn reshape(&mut self, seen: Edges) {
        let [left, top, right, bottom] = self.edges.map(|edge| edge.speed);
        let speeds = [f32::midpoint(left, right), f32::midpoint(top, bottom)];
        for (k, edge) in self.edges.iter_mut().enumerate() {
            edge.jump(seen[k] as f32, speeds[k % 2]);
        }
    }

    /// Какое окно в обхвате.
    pub fn window(&self) -> &Carried {
        &self.window
    }

    /// Где окно видели в последний раз.
    pub fn seen(&self) -> [i32; 4] {
        self.seen
    }

    /// Обняли ли его точки: можно везти.
    pub fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// Отпустить окно сейчас же.
    pub fn let_go(&mut self) {
        self.gone = true;
    }

    /// Отпускает ли он окно: можно браться за следующее.
    pub fn is_over(&self, now: f64) -> bool {
        self.gone
            || self.landed.is_some_and(|landed| now - landed > SETTLES)
            || now > self.longest()
    }

    /// Когда точкам пора уходить самим, если нового не попросили.
    pub fn leaves(&self) -> f64 {
        match self.landed {
            _ if self.gone => self.began,
            Some(landed) => landed + LINGERS,
            None => self.longest(),
        }
    }

    /// До этой секунды ждут окно, которое всё не трогается или никак не встанет.
    fn longest(&self) -> f64 {
        if self.moved {
            self.began + LONGEST
        } else {
            self.held.unwrap_or(self.began) + STARTS
        }
    }
}

/// Другого ли окно размера: сдвинутое то же самое, а мелкую поправку программы не видно и так.
fn is_resized(was: Edges, is: Edges) -> bool {
    let sides = |edges: Edges| [edges[2] - edges[0], edges[3] - edges[1]];
    let pairs = sides(was).into_iter().zip(sides(is));
    pairs.into_iter().any(|(was, is)| (was - is).abs() >= NEAR)
}

/// На сколько разошёлся самый далёкий край.
fn apart(a: Edges, b: Edges) -> i32 {
    let gaps = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    gaps.max().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const FRAME: f32 = 1.0 / 240.0;
    /// Развёрнутое окно.
    const WHOLE: Edges = [0, 0, 1920, 1040];

    fn window(x: i32) -> Edges {
        [x, 100, x + 800, 700]
    }

    /// Точки летят к окну, которое стоит в `from`, и сядут через 0,49 с.
    fn grasp(from: Edges) -> Grasp {
        let to = window(2560);
        Grasp::new(Carried { id: 7, from, to }, from, 0.49, 0.0)
    }

    /// Развёрнутое окно ждёт точек, принимает обычный вид, замирает, пока программа раскладывает
    /// себя заново, едет и встаёт. Ответ: где обхват был на каждом кадре и где тогда было само окно.
    fn ride(grasp: &mut Grasp) -> Vec<(f32, f32, Hold)> {
        let mut seen = Vec::new();
        for frame in 0..480 {
            let now = f64::from(frame) * f64::from(FRAME);
            let part = ((now - 0.75) / 0.9).clamp(0.0, 1.0) as f32;
            let x = 2560.0 * part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
            let place = if now < 0.45 {
                WHOLE
            } else {
                window(x.round() as i32)
            };
            let hold = grasp.step(Some(place), (now, now as f32), FRAME, 0.0);
            assert_eq!(grasp.holds(), now >= 0.41, "{now}");
            seen.push((now as f32, x, hold));
        }
        seen
    }

    #[test]
    fn the_grasp_keeps_up_with_the_window_and_lets_go_when_it_stands() {
        let mut grasp = grasp(WHOLE);
        let ride = ride(&mut grasp);
        // Самый быстрый миг: пять точек экрана за тысячную секунды, а отстаёт он на несколько.
        for (now, x, hold) in ride.iter().filter(|(now, ..)| *now > 0.95) {
            let [left, _, right, _] = hold.edges;
            assert!((left - x).abs() < 30.0, "{now}: {x} {hold:?}");
            assert!((right - left - 800.0).abs() < 1.0);
        }
        // Развёрнутое сжалось разом: точки стягиваются к нему ровно и ни разу его не пережимают.
        let mut wide = 1920.0;
        for (now, _, hold) in ride.iter().filter(|(now, ..)| (0.44..0.75).contains(now)) {
            let [left, _, right, _] = hold.edges;
            assert!((800.0..=wide).contains(&(right - left)), "{now}: {hold:?}");
            wide = right - left;
        }
        assert!(wide < 820.0, "{wide}");
        let grip = |at: f32| ride[(at / FRAME) as usize].2.grip;
        assert!(grip(0.40) < 0.46 && grip(0.75) > 0.95 && grip(1.60) > 0.99);
        // Обычный вид развёрнутого окна ещё не конец дороги: встаёт оно один раз, на своём месте.
        let landed: Vec<f32> = ride
            .iter()
            .filter(|(.., hold)| hold.lands)
            .map(|(now, ..)| *now)
            .collect();
        assert!(
            matches!(landed[..], [at] if (1.60..1.70).contains(&at)),
            "{landed:?}"
        );
        let (.., last) = ride[ride.len() - 1];
        assert!((last.edges[0] - 2560.0).abs() < 0.1 && last.grip < 0.4);
        assert!(!grasp.is_over(1.8) && grasp.is_over(2.0));
        assert!((2.15..2.25).contains(&grasp.leaves()));
    }

    #[test]
    fn a_window_that_stays_or_vanishes_does_not_hold_the_dots() {
        let still = window(0).map(|edge| edge as f32);
        let mut stays = grasp(window(0));
        // Кадр вышел долгим: точки по нему ещё в пути, хотя срок их посадки уже настал.
        stays.step(Some(window(0)), (0.45, 0.2), FRAME, FRAME);
        assert!(!stays.holds());
        let hold = stays.step(Some(window(0)), (0.5, 0.42), FRAME, FRAME);
        assert!(stays.holds() && !hold.lands);
        assert!(!stays.is_over(1.9) && stays.is_over(2.1));
        assert_eq!(hold.edges, still);

        let mut vanishes = grasp(window(0));
        let hold = vanishes.step(None, (0.1, 0.1), FRAME, FRAME);
        assert_eq!(hold.edges, still);
        assert!(vanishes.is_over(0.1) && !vanishes.holds());
    }

    #[test]
    fn dots_that_come_late_do_not_chase_the_window() {
        let mut late = grasp(window(0));
        // Чуть задетое окно стоит на месте, а уехавшее раньше точек им уже не нужно.
        late.step(Some(window(9)), (0.1, 0.1), FRAME, 0.0);
        assert!(!late.is_over(0.1));
        late.step(Some(window(700)), (0.2, 0.2), FRAME, 0.0);
        assert!(late.is_over(0.2) && late.leaves() < 0.2);
        // Они не держат его и тогда, когда собрались, и остались, где были.
        late.step(Some(window(2560)), (0.6, 0.6), FRAME, 0.0);
        assert!(late.is_over(0.6) && !late.holds() && late.seen() == window(9));
        // Соседнее место ближе, чем «рядом», но окно уже на нём.
        let (id, from, to) = (7, window(0), window(12));
        let near = Carried { id, from, to };
        assert!(near.has_left(to) && !near.has_left(from) && !near.has_left(window(3)));
    }

    #[test]
    fn every_request_gets_exactly_one_word() {
        let lines = RefCell::new(Vec::new());
        let tell = |reply| {
            let line = serde_json::to_string(&reply).unwrap();
            lines.borrow_mut().push(line);
        };
        let (from, to) = (window(0), window(2560));
        let promise = |id| Promise::new(Carried { id, from, to }, &tell);
        promise(5).keep();
        // Вместо окна попросили другое, а потом и о нём забыли.
        let mut waits = Some(promise(6));
        waits.replace(promise(5));
        drop(waits);
        let right = [r#"{"held":5}"#, r#"{"free":6}"#, r#"{"free":5}"#];
        assert_eq!(*lines.borrow(), right);
    }
}
