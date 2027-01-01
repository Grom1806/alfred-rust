//! Как показать каждую просьбу: что собрать, где поставить и сколько это стоит само.
//!
//! Место говорит о смысле. Разговор идёт посередине внизу, дело стоит справа внизу и не закрывает
//! окно, в котором Альфред работает. Собеседник сидит посередине, его слова рядом с ним.

use std::f32::consts::TAU;
use std::sync::Arc;

use super::answer::{page_of, spoken};
use super::carry::Carried;
use super::line::{Deed, Wish};
use crate::cloud::Dot;
use crate::flow::Manner;
use crate::form::{Form, Rect, sweep};
use crate::scene::{Figure, Page, Tone};

/// Что собрать.
#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    /// Уйти с экрана.
    Away,
    /// Волна голоса.
    Wave,
    /// Готовая фигура.
    Figure {
        /// Имя среди готовых.
        name: &'static str,
        /// Рост в долях высоты экрана.
        tall: f32,
        /// Стоит справа, где дело, а не посередине.
        aside: bool,
    },
    /// Лист с текстом.
    Page {
        /// Что на нём.
        page: Page,
        /// Ширина.
        wide: f32,
    },
    /// Показ: картина и лист, которые растут вслед за речью.
    Show,
    /// Обхват окна, которое везут.
    Hug(Carried),
    /// Собеседник за своим столом.
    Company {
        /// Имя среди готовых фигур.
        name: &'static str,
        /// Рост в долях высоты экрана.
        tall: f32,
        /// Что он говорит и ширина листа с этим.
        says: Option<(Page, f32)>,
    },
}

/// Живой показ быстрее пробного: он идёт рядом с работой, а не вместо неё. Но глаз должен успеть
/// проводить точки: вдвое быстрее это уже мелькание.
pub const BRISK: Manner = Manner {
    spread: 0.55,
    flight: 0.75,
    swirl: 14.0,
    arc: 0.18,
    squeeze: [0.24, 0.24],
    thick: 24.0,
    drop: 0.30,
    stays: false,
};

/// Волна встаёт, пока хозяин ещё говорит первое слово.
pub const PROMPT: Manner = Manner {
    spread: 0.38,
    flight: 0.56,
    ..BRISK
};

/// Ненужное расходится тихо, взгляда на себя не тянет.
pub const LEAVES: Manner = Manner {
    spread: 0.7,
    flight: 0.9,
    ..BRISK
};

/// Собеседник садится не спеша: сначала он сам, потом стол перед ним.
pub const SITS_DOWN: Manner = Manner {
    spread: 1.0,
    flight: 0.75,
    ..BRISK
};

/// Чем показать просьбу.
pub fn role(wish: &Wish) -> Role {
    let figure = |name, tall, aside| Role::Figure { name, tall, aside };
    match wish {
        // Раздумье ничего не заслоняет: его видно маленьким знаком у края, см. `Room::sign`.
        Wish::Rest | Wish::Think => Role::Away,
        Wish::Listen => Role::Wave,
        Wish::Say(text) | Wish::Ask(text) => match page_of(text) {
            Some((page, wide)) => Role::Page { page, wide },
            None => Role::Wave,
        },
        Wish::Talk(_, text) => Role::Company {
            name: "человечек",
            tall: 0.5,
            says: spoken(text).map(|(page, wide)| (page, wide.min(BESIDE))),
        },
        // Показ ведёт свой проигрыватель, см. `play`.
        Wish::Show(_) | Wish::Work(_) => Role::Show,
        Wish::Carry(window) => Role::Hug(*window),
        Wish::Red(red) => Role::Page {
            page: red.page(),
            wide: 560.0,
        },
        Wish::Done => figure("галочка", 0.15, true),
        Wish::Fail => figure("нить", 0.18, true),
        Wish::Do(deed) => match deed {
            Deed::Find => figure("лупа", 0.28, true),
            Deed::Files => figure("папки", 0.26, true),
            Deed::Text => figure("перо", 0.34, true),
            Deed::Web => figure("компас", 0.27, true),
            Deed::App => figure("дверь", 0.34, true),
            Deed::Draw => figure("мольберт", 0.34, true),
            Deed::Count => figure("счёты", 0.26, true),
            Deed::Wait => figure("часы", 0.32, true),
            Deed::Other => figure("волчок", 0.27, true),
        },
    }
}

/// Сколько секунд это стоит само, если Альфред молчит. Обычно решает он, а здесь то, что
/// кончается само: галочка мелькнула, лист прочитан.
pub fn stays(wish: &Wish) -> f64 {
    match wish {
        // Вопрос стоит, пока на него не ответят; стоящий лист кадров не просит.
        Wish::Rest | Wish::Ask(_) => f64::INFINITY,
        Wish::Done => 3.4,
        // Когда окно встало, срок назовёт сам обхват, см. `carry`.
        Wish::Fail | Wish::Carry(_) => 4.0,
        Wish::Listen => 30.0,
        // Молчание хозяина это «оставить как есть».
        Wish::Red(_) => 60.0,
        // Вслух это дольше, чем глазами; когда речь кончилась, Альфред скажет сам.
        Wish::Say(text) => 10.0 + text.chars().count() as f64 / 10.0,
        // Беседа сама кончается после трёх минут тишины, а лицо чуть терпеливее неё.
        Wish::Talk(..) => 200.0,
        // Если Альфред забыл о деле, материя не должна шевелиться весь день.
        Wish::Think | Wish::Do(_) | Wish::Show(_) | Wish::Work(_) => 600.0,
    }
}

/// Сколько секунд тишины значат, что голос правда кончился.
pub fn patience(wish: &Wish) -> f64 {
    match wish {
        Wish::Listen => 30.0,
        Wish::Say(_) | Wish::Show(_) | Wish::Work(_) => 1.5,
        // В беседе молчат и подолгу.
        Wish::Talk(..) => 180.0,
        _ => 0.0,
    }
}

/// Сколько подождать, не сменится ли просьба `wish`, пока на экране `shown`: дело в полсекунды
/// собирать незачем, видно было бы только суету. Слух, речь и итог показываются сразу.
pub fn hold(shown: &Wish, wish: &Wish) -> f64 {
    match (shown, wish) {
        // Собеседник договорил, а хозяин ещё дочитывает. И готовую картину он ещё рассматривает,
        // даже если Альфред уже думает дальше.
        (Wish::Talk(_, said), Wish::Talk(_, now)) if !said.is_empty() && now.is_empty() => 3.0,
        (Wish::Show(_), Wish::Think) => 8.0,
        (Wish::Show(_), Wish::Rest | Wish::Done) => 4.0,
        // Мозг чаще всего отвечает в эту же секунду. Волна лежит спокойно, и точки текут в сцену
        // прямо из неё; разойдись она раньше, сцена ждала бы, пока уйдёт последняя точка.
        (Wish::Listen, Wish::Think) => 1.2,
        // Сцену дела Альфред уже подержал сам, и второй раз ждать нечего.
        (Wish::Work(_), Wish::Rest | Wish::Done) | (_, Wish::Think | Wish::Do(_)) => 0.5,
        (_, Wish::Rest) => 0.3,
        _ => 0.0,
    }
}

/// Сколько показанное `shown` ещё видно, прежде чем уступить просьбе `wish`: столько секунд после
/// того, как собралось, и столько после своего последнего движения. Хозяин жаловался, что картинки
/// сменяются раньше, чем он успел их рассмотреть. Ни его голос, ни ответ, ни тревога этого не ждут.
pub fn seen_for(shown: &Wish, wish: &Wish) -> [f64; 2] {
    use Wish::{Do, Done, Fail, Listen, Rest, Say, Show, Think, Work};
    const AT_ONCE: f64 = f64::NEG_INFINITY;
    match (shown, wish) {
        // Точки уже уходят или хозяин заговорил: ждать, пока долетит последняя, незачем, они свернут
        // с полдороги.
        (Rest | Think, _) | (_, Listen) => [AT_ONCE; 2],
        // Те же слова встанут под сценой дела, дочитать их можно и там.
        (Say(_), Work(_)) => [0.8, AT_ONCE],
        (Work(_), Do(_) | Work(_)) => NEXT,
        // Главное в сцене дела как раз движение, и оно идёт, когда всё уже собралось.
        (Work(_), Rest | Think | Done | Fail) => [1.8, 1.5],
        (Say(_) | Do(_) | Done | Fail | Show(_), Rest | Think | Do(_) | Done | Fail | Work(_)) => {
            [1.8, AT_ONCE]
        }
        _ => [0.0, AT_ONCE],
    }
}

/// То же, когда за сценой дела идёт сцена следующего: руки уже заняты им, и отстать от них хуже, чем
/// поторопиться.
const NEXT: [f64; 2] = [1.4, 0.4];
/// То же, когда следующее дело началось раньше, чем собралась сцена этого: руки далеко впереди.
/// Собранной её всё равно видно, но дольше она не стоит.
const BEHIND: [f64; 2] = [0.7, 0.1];
/// Сколько ещё следующее дело ждёт, чтобы стоящая сцена кончила начатое движение. Файл за это время
/// успевает лечь в папку: оборви его на полпути, и смысла картинки не видно. Длиннее не ждёт: файл
/// записан мигом, а перо выводит строки три секунды, и досмотри мы их все, дальше шёл бы показ того,
/// что давно кончено.
const TAIL: f64 = 1.1;

/// С какой секунды на место сцены дела может прийти следующая, которая уже ждёт. Эту в последний раз
/// тронули в секунду `moved`, а движение в ней кончится в секунду `still`. `is_behind`: следующее дело
/// началось раньше, чем эта собралась.
pub fn yields(is_behind: bool, moved: f64, still: f64) -> f64 {
    let [seen, after] = if is_behind { BEHIND } else { NEXT };
    let (seen, ends) = (moved + seen, still + after);
    if ends > seen + TAIL {
        seen
    } else {
        ends.max(seen)
    }
}

/// Сила волны, когда голос звучит с громкостью `level`. Альфред меряет её в децибелах, а в них речь
/// почти ровная, и волна слилась бы в сплошную полосу. Поэтому тихое здесь ещё тише, а поверх идут
/// слоги.
pub fn swell(level: f32, now: f64) -> f32 {
    // Часы идут неделями, а слогам нужна точность: раз в час они начинаются заново.
    let turn = (now % 3600.0) as f32 * TAU;
    let syllable = 0.5 + 0.5 * (turn * 3.7 + 1.4 * (turn * 0.6).sin()).sin();
    level.clamp(0.0, 1.0).powf(1.5) * (0.35 + 0.65 * syllable)
}

/// Рабочая часть экрана, без панели задач, в единицах Windows.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// Где можно стоять.
    pub free: Rect,
    /// Масштаб экрана: лист стоит точно по его точкам, иначе буквы станут мыльными.
    pub scale: f32,
}

impl Room {
    /// Место волны. Она узкая и у самого края: над ней хозяин пишет и читает.
    pub fn wave(&self) -> Rect {
        let Rect { x, y, w, h } = self.free;
        let size = [(w * 0.92).min(700.0), (h * 0.12).clamp(64.0, 112.0)];
        Rect {
            x: x + (w - size[0]) / 2.0,
            y: y + h - size[1] - 10.0,
            w: size[0],
            h: size[1],
        }
    }

    /// Поставить фигуру из точек `dots`, которая в своих единицах `[рост, ширина]`. Что бы она ни
    /// делала, край экрана её не режет.
    pub fn stand(
        &self,
        figure: Arc<Figure>,
        dots: &[Dot],
        size: [f32; 2],
        tall: f32,
        aside: bool,
    ) -> Form {
        const EDGE: f32 = 56.0;
        let Rect { x, y, w, h } = self.free;
        // Широкая фигура меньше ростом: места справа немного.
        let grow = (tall * h / size[0].max(1.0)).min(0.3 * w / size[1].max(1.0));
        let foot = if aside {
            x + w - EDGE - size[1] * grow / 2.0
        } else {
            x + w / 2.0
        };
        self.fit(figure, dots, size, grow, [foot, y + h - EDGE])
    }

    /// Посадить собеседника: он посередине внизу, а справа от него остаётся место для листа.
    pub fn seat(&self, figure: Arc<Figure>, dots: &[Dot], size: [f32; 2], tall: f32) -> Form {
        const EDGE: f32 = 30.0;
        let Rect { x, y, w, h } = self.free;
        let grow = (tall * h / size[0].max(1.0)).min(0.42 * w / size[1].max(1.0));
        let half = size[1] * grow / 2.0;
        // На узком экране он отсаживается влево, иначе лист не поместится.
        let sheet = BESIDE * self.letters(Tone::Spoken);
        let across = (w / 2.0).min(w - half - sheet - 2.0 * GAP).max(half + GAP);
        self.fit(figure, dots, size, grow, [x + across, y + h - EDGE])
    }

    /// Поставить фигуру ногами на `foot`, но сдвинуть, если край экрана что-нибудь от неё отрежет.
    fn fit(
        &self,
        figure: Arc<Figure>,
        dots: &[Dot],
        size: [f32; 2],
        grow: f32,
        foot: [f32; 2],
    ) -> Form {
        let mut form = Form::figure(figure, size, foot, grow);
        let found = sweep(&form, dots);
        let [right, down] = self.keep(found);
        if let Form::Figure { foot, taken, .. } = &mut form {
            *foot = [foot[0] + right, foot[1] + down];
            *taken = Rect {
                x: found.x + right,
                y: found.y + down,
                ..found
            };
        }
        form
    }

    /// На сколько сдвинуть то, что занимает `taken`, чтобы оно поместилось целиком.
    fn keep(&self, taken: Rect) -> [f32; 2] {
        let free = self.free;
        let shift = |from: f32, long: f32, at: f32, side: f32| {
            at.min(from + long - GAP - side).max(from + GAP) - at
        };
        [
            shift(free.x, free.w, taken.x, taken.w),
            shift(free.y, free.h, taken.y, taken.h),
        ]
    }

    /// Место листа размером `size`: у лица собеседника, если `form` это он, а иначе посередине внизу.
    pub fn sheet(&self, form: Option<&Form>, size: [f32; 2]) -> Rect {
        match form {
            Some(Form::Figure { taken, .. }) => self.beside(*taken, size),
            _ => self.page(size),
        }
    }

    /// Место листа справа от того, кто занимает `taken`. Новые строки растут вниз, прочитанное
    /// остаётся на месте.
    fn beside(&self, taken: Rect, [wide, high]: [f32; 2]) -> Rect {
        let Rect { x, y, w, h } = self.free;
        let right = (taken.x + taken.w + GAP).min(x + w - wide - GAP);
        let down = taken.y.min(y + h - high - GAP);
        Rect {
            x: self.whole(right),
            y: self.whole(down.max(y + 12.0)),
            w: wide,
            h: high,
        }
    }

    /// Место листа посередине внизу.
    fn page(&self, [wide, high]: [f32; 2]) -> Rect {
        let Rect { x, y, w, h } = self.free;
        Rect {
            x: self.whole(x + (w - wide) / 2.0),
            y: self.whole((y + h - high - 48.0).max(y + 12.0)),
            w: wide,
            h: high,
        }
    }

    /// Середина знака раздумья или голоса. Он у самого края экрана: чужих кнопок и полей ввода там
    /// нет, и лист до него не достаёт.
    pub fn sign(&self) -> [f32; 2] {
        let Rect { x, y, w, h } = self.free;
        [x + w / 2.0, y + h - 14.0 * self.zoom()]
    }

    /// Место красного окна: посередине экрана, перед глазами.
    pub fn centre(&self, [wide, high]: [f32; 2]) -> Rect {
        let [x, y] = self.free.middle();
        Rect {
            x: self.whole(x - wide / 2.0),
            y: self.whole((y - high / 2.0).max(self.free.y + 12.0)),
            w: wide,
            h: high,
        }
    }

    /// Во сколько раз крупнее обычных буквы показа и предупреждений: на высоком экране их читают
    /// издалека.
    pub fn zoom(&self) -> f32 {
        (self.free.h / 1040.0).clamp(0.9, 1.3)
    }

    /// Во сколько раз крупнее обычных буквы листа `tone`. На низком экране мельче обычного пишется
    /// только предупреждение: оно должно поместиться целиком.
    pub fn letters(&self, tone: Tone) -> f32 {
        match tone {
            Tone::Red => self.zoom(),
            Tone::Paper | Tone::Spoken => self.zoom().max(1.0),
        }
    }

    /// Место буквы точно по точкам экрана.
    fn whole(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
}

/// Ближе к краю экрана и к соседу ничего не стоит.
const GAP: f32 = 24.0;
/// Шире этого лист рядом с собеседником не бывает: место для него держится заранее.
const BESIDE: f32 = 480.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::{Halt, PAPER, sculpt};
    use crate::mood::Turn;
    use crate::scene::ready_figures;

    const DEEDS: [Deed; 9] = [
        Deed::Find,
        Deed::Files,
        Deed::Text,
        Deed::Web,
        Deed::App,
        Deed::Draw,
        Deed::Count,
        Deed::Wait,
        Deed::Other,
    ];

    #[test]
    fn every_deed_has_a_figure() {
        let known = ready_figures().unwrap();
        let wishes = DEEDS.map(Wish::Do);
        for wish in wishes.iter().chain(&[Wish::Done, Wish::Fail]) {
            let Role::Figure { name, .. } = role(wish) else {
                panic!("{wish:?} показан не фигурой");
            };
            assert!(known.contains_key(name), "фигуры «{name}» нет");
        }
    }

    #[test]
    fn no_figure_is_cut_by_the_edge_whatever_it_does() {
        let known = ready_figures().unwrap();
        let wishes = DEEDS.map(Wish::Do);
        for wish in wishes.iter().chain(&[Wish::Done, Wish::Fail]) {
            let Role::Figure { name, tall, aside } = role(wish) else {
                continue;
            };
            let figure = Arc::new(known[name].unfinished());
            let made = sculpt(&figure, 3000, 3000, 11, &Halt::default()).unwrap();
            for [w, h] in [[2560.0, 1440.0], [1920.0, 1032.0], [1280.0, 680.0]] {
                let (x, y) = (0.0, 0.0);
                let room = Room {
                    free: Rect { x, y, w, h },
                    scale: 1.0,
                };
                let form = room.stand(Arc::clone(&figure), &made.dots, made.size, tall, aside);
                let taken = sweep(&form, &made.dots);
                let fits = taken.x > 20.0
                    && taken.y > 20.0
                    && taken.x + taken.w < w - 20.0
                    && taken.y + taken.h < h - 20.0;
                assert!(fits, "«{name}» на {w}x{h}: {taken:?}");
                // Дело стоит в стороне и не закрывает окно, с которым Альфред работает.
                assert!(
                    !aside || taken.x > w * 0.6,
                    "«{name}» на {w}x{h}: {taken:?}"
                );
            }
        }
    }

    /// Пока он думает, посреди экрана ничего не встаёт, а рассмотренное не исчезает из-под глаз.
    #[test]
    fn a_thought_covers_nothing_and_a_picture_is_seen_before_it_goes() {
        assert_eq!(role(&Wish::Think), Role::Away);
        let calm = [Wish::Rest, Wish::Think, Wish::Work(2), Wish::Do(Deed::Find)];
        for wish in &calm {
            let [seen, still] = seen_for(&Wish::Work(1), wish);
            assert!(seen > 1.0 && still > 0.3, "{wish:?}");
            assert!(seen_for(&Wish::Listen, wish)[0] < 0.1, "{wish:?}");
            assert!(seen_for(&Wish::Rest, wish)[0] < 0.0, "{wish:?}");
        }
        let said = Wish::Say("Готово".into());
        for wish in [Wish::Listen, said, Wish::Show(2)] {
            let [seen, still] = seen_for(&Wish::Work(1), &wish);
            let waits = hold(&Wish::Work(1), &wish) + seen;
            assert!(waits < 0.1 && still < 0.0, "{wish:?}");
        }
    }

    #[test]
    fn a_companion_and_his_words_fit_side_by_side() {
        let long = "Давай выберем одно дело. ".repeat(38);
        let Role::Company {
            name,
            tall,
            says: Some((_, wide)),
        } = role(&Wish::Talk(Turn::Say, long.into()))
        else {
            panic!("собеседник молчит");
        };
        let figure = &ready_figures().unwrap()[name];
        // Лист выходит из его блокнота и занимает в памяти видеокарты место последней части.
        assert!(figure.words.is_some() && figure.parts.len() <= usize::from(PAPER));
        let made = sculpt(figure, 3000, 3000, 11, &Halt::default()).unwrap();
        for [w, h] in [
            [2560.0, 1440.0],
            [1920.0, 1032.0],
            [1280.0, 680.0],
            [960.0, 600.0],
        ] {
            let (x, y) = (0.0, 0.0);
            let room = Room {
                free: Rect { x, y, w, h },
                scale: 1.0,
            };
            let form = room.seat(Arc::clone(figure), &made.dots, made.size, tall);
            let taken = sweep(&form, &made.dots);
            let wide = wide * room.letters(Tone::Spoken);
            let sheet = room.sheet(Some(&form), [wide, h * 0.6]);
            let fits = taken.x > 0.0
                && taken.y > 0.0
                && taken.y + taken.h < h
                && sheet.x > taken.x + taken.w
                && sheet.x + sheet.w < w
                && sheet.y + sheet.h < h;
            assert!(fits, "на {w}x{h}: он {taken:?}, лист {sheet:?}");
        }
    }

    #[test]
    fn a_page_stays_on_the_screen() {
        let free = Rect {
            x: 0.0,
            y: 0.0,
            w: 1920.0,
            h: 1032.0,
        };
        let room = Room { free, scale: 1.0 };
        assert!(room.page([600.0, 1100.0]).y > 0.0);
    }
}
