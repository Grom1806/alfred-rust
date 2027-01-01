//! Списки плеера: что дальше и вся полка с поиском.

use std::path::Path;
use std::sync::Arc;

use super::deeds::Seen;
use super::{Ask, Do, Player, clock, pattern};
use crate::deed::{Did, Way};
use crate::kit::{EditAsk, Icon, Id, Rect, Side, Style, Ui};
use crate::shelf::{Section, Shown, Tags, Track};

/// Высота строки.
const ROW: f32 = 54.0;
/// Сторона маленького узора в строке.
const SMALL: f32 = 40.0;

/// Закладки над списком.
pub(super) const TABS: [&str; 2] = ["Дальше", "Записи"];
/// Столько записей видно в закладке «Дальше».
const AFTER: usize = 40;

/// Что открыто в списке.
#[derive(Debug)]
pub(super) struct List {
    /// 0: что дальше, 1: вся полка.
    tab: usize,
    shown: Shown,
    find: String,
    /// Что подошло. Собирается заново, только когда сменилось то, по чему ищут.
    rows: Vec<Track>,
    fresh: bool,
    /// Насколько список прокручен и насколько его можно прокрутить.
    gone: f32,
    far: f32,
    /// Куда просили прокрутить.
    roll: Option<Way>,
    /// Что об этом знает Альфред.
    pub(super) seen: Option<Seen>,
}

impl List {
    pub(super) fn new(shown: Shown) -> Self {
        Self {
            tab: 0,
            shown,
            find: String::new(),
            rows: Vec::new(),
            fresh: false,
            gone: 0.0,
            far: 0.0,
            roll: None,
            seen: None,
        }
    }

    /// Какая закладка открыта, по порядку [`TABS`].
    pub(super) fn tab(&self) -> usize {
        self.tab
    }

    /// Открыть закладку; `false`: она и так открыта.
    pub(super) fn turn_to(&mut self, tab: usize) -> bool {
        std::mem::replace(&mut self.tab, tab) != tab
    }

    /// Показать раздел целиком, с начала; `false`: он и так показан.
    pub(super) fn turn_to_shown(&mut self, shown: Shown) -> bool {
        if self.tab == 1 && self.shown == shown && self.find.is_empty() {
            return false;
        }
        self.open(shown, "");
        self.roll = Some(Way::Top);
        true
    }

    /// Прокрутить то, что открыто.
    pub(super) fn scroll(&mut self, way: Way) -> Did {
        if way.is_over(self.gone, self.far) {
            return Did::Same;
        }
        self.roll = Some(way);
        Did::Done
    }

    pub(super) fn shown(&self) -> Shown {
        self.shown
    }

    /// Открыта вся полка: ей нужно больше места.
    pub(super) fn is_wide(&self) -> bool {
        self.tab == 1
    }

    /// На полке что-то сменилось.
    pub(super) fn stale(&mut self) {
        self.fresh = false;
    }

    /// Показать полку: этот раздел и эти слова в поиске.
    pub(super) fn open(&mut self, shown: Shown, find: &str) {
        self.tab = 1;
        self.shown = shown;
        find.clone_into(&mut self.find);
        self.fresh = false;
    }

    /// Хозяин начал печатать, не выбрав поле.
    pub(super) fn type_in(&mut self, typed: &str) {
        self.tab = 1;
        self.find.push_str(typed);
        self.fresh = false;
    }

    pub(super) fn learn(&mut self, path: &Path, tags: &Tags) {
        for track in self.rows.iter_mut().filter(|t| *t.path == *path) {
            track.learn(tags);
        }
    }
}

/// Что сделали со строкой.
enum Hit {
    Play,
    Forget,
}

impl Player {
    /// Закладки и открытый список.
    pub(super) fn lists(&mut self, ui: &mut Ui<'_>, place: Rect) {
        const HIGH: f32 = 42.0;
        if place.h < HIGH {
            return;
        }
        let open = ui.tabs("tab", [place.x, place.y + 4.0], &TABS, self.list.tab);
        if let Some(tab) = open {
            self.list.tab = tab;
        }
        let [wide, _] = ui.measure("Добавить", Style::new(15.0), 200.0);
        let at = [place.right() - wide - 2.0, place.y + 4.0];
        if ui.link(Id("add", 0), at, "Добавить", 15.0).0 {
            self.asks.push(Ask::Pick);
        }
        let (_, rest) = place.cut_top(HIGH);
        if self.list.tab == 0 {
            self.after(ui, rest);
        } else {
            self.library(ui, rest);
        }
    }

    /// Строки открытой закладки, все сразу.
    pub(super) fn open_rows(&mut self) -> &[Track] {
        if self.list.tab == 0 {
            return self.deck.after(AFTER);
        }
        if !self.list.fresh {
            self.list.rows = self.shelf.list(self.list.shown, &self.list.find);
            self.list.fresh = true;
        }
        &self.list.rows
    }

    /// Играть эту строку открытой закладки.
    pub(super) fn play_row(&mut self, n: usize) {
        self.on = true;
        if self.list.tab == 0 {
            self.deck.step(n as isize + 1);
            self.begin(None);
        } else if let Some(track) = self.list.rows.get(n).cloned() {
            self.load(self.list.rows.clone(), &track.path, None);
        }
    }

    /// Что дальше.
    fn after(&mut self, ui: &mut Ui<'_>, place: Rect) {
        let rows = self.open_rows().to_vec();
        if rows.is_empty() {
            let soft = ui.look.soft;
            let said = "Дальше ничего нет. Другие записи в закладке «Записи».";
            let place = Rect::new(place.x, place.y + 6.0, place.w, place.h);
            ui.words(said, Style::new(15.0).lines(3), place, soft);
            return;
        }
        if let Some((n, Hit::Play)) = self.rows(ui, "after", place, &rows) {
            self.play_row(n);
        }
    }

    /// Вся полка: поиск, разделы, записи.
    fn library(&mut self, ui: &mut Ui<'_>, place: Rect) {
        let (search, rest) = place.cut_top(38.0);
        let mut find = std::mem::take(&mut self.list.find);
        let ask = EditAsk {
            hint: "Найти запись",
            size: 15.5,
            many: false,
        };
        if ui.edit(Id("find", 0), search, &mut find, &ask).changed {
            self.list.fresh = false;
        }
        self.list.find = find;
        let high = self.sections(ui, Rect::new(rest.x, rest.y + 6.0, rest.w, rest.h));
        let (_, rest) = rest.cut_top(high + 10.0);
        if self.open_rows().is_empty() {
            self.nothing(ui, rest);
            return;
        }
        let rows = std::mem::take(&mut self.list.rows);
        let hit = self.rows(ui, "library", rest, &rows);
        self.list.rows = rows;
        let Some((n, hit)) = hit else { return };
        let Some(track) = self.list.rows.get(n).cloned() else {
            return;
        };
        match hit {
            // Эта и играет: нажатие ставит на паузу и пускает дальше, а не с начала.
            Hit::Play if self.deck.now().is_some_and(|now| now.path == track.path) => {
                self.act(Do::Flip);
            }
            Hit::Play => self.play_row(n),
            Hit::Forget => {
                self.shelf.forget(&track.path);
                self.list.stale();
                self.asks.push(Ask::Save);
            }
        }
    }

    /// Разделы словами в строку, лишнее переносится. Отвечает высотой.
    fn sections(&mut self, ui: &mut Ui<'_>, place: Rect) -> f32 {
        const LINE: f32 = 30.0;
        let style = Style::new(14.5);
        let (mut x, mut y) = (place.x, place.y);
        for (n, shown) in Shown::ALL.into_iter().enumerate() {
            let optional = matches!(shown, Shown::Only(Section::Mine) | Shown::Starred(_));
            if optional && self.list.shown != shown && self.shelf.list(shown, "").is_empty() {
                continue;
            }
            let [wide, high] = ui.measure(shown.name(), style.strong(), 200.0);
            if x + wide > place.right() && x > place.x {
                (x, y) = (place.x, y + LINE);
            }
            let word = Rect::new(x, y + (LINE - high) / 2.0, wide + 2.0, high);
            let touch = ui.button(Id("section", n), word.inset(-6.0, -5.0));
            let on = self.list.shown == shown;
            let (style, ink) = if on {
                (style.strong(), ui.look.accent)
            } else {
                (style, ui.look.soft.mix(ui.look.ink, touch.warm))
            };
            ui.words(shown.name(), style, word, ink);
            if touch.clicked {
                self.list.shown = shown;
                self.list.fresh = false;
                ui.scroll_to(Id("library", 0), 0.0);
                self.asks.push(Ask::Save);
            }
            x += wide + 16.0;
        }
        y + LINE - place.y
    }

    /// В этом разделе ничего нет: сказать, что сделать.
    fn nothing(&mut self, ui: &mut Ui<'_>, place: Rect) {
        let said = match self.list.shown {
            _ if !self.list.find.trim().is_empty() => {
                format!("«{}» здесь нет.", self.list.find.trim())
            }
            Shown::Only(Section::Mine) => "Бросьте файлы в это окно, и они появятся здесь.".into(),
            Shown::Starred(_) => "Нажмите звезду у записи, и она появится здесь.".into(),
            Shown::Only(section) => {
                let folder = self.shelf.folder(section).unwrap_or_default();
                format!(
                    "В папке «{}» пока пусто: {}",
                    section.name(),
                    folder.display()
                )
            }
            Shown::All => "Записей пока нет. Бросьте файлы в это окно.".into(),
        };
        let soft = ui.look.soft;
        ui.words(&said, Style::new(15.0).lines(4), place, soft);
    }

    /// Строки записей с прокруткой. Рисуются только те, что видны.
    fn rows(
        &mut self,
        ui: &mut Ui<'_>,
        id: &'static str,
        area: Rect,
        rows: &[Track],
    ) -> Option<(usize, Hit)> {
        let tall = rows.len() as f32 * ROW;
        let far = (tall - area.h).max(0.0);
        if let Some(way) = self.list.roll.take() {
            ui.scroll_to(Id(id, 0), way.from(self.list.gone, area.h, far));
        }
        let gone = ui.scroll(Id(id, 0), area, tall);
        (self.list.gone, self.list.far) = (gone, far);
        let first = (gone / ROW).floor().max(0.0) as usize;
        let last = ((gone + area.h) / ROW).ceil().max(0.0) as usize;
        let mut hit = None;
        ui.within(area.inset(-8.0, 0.0), |ui| {
            for (n, track) in rows.iter().enumerate().take(last).skip(first) {
                let y = area.y + n as f32 * ROW - gone;
                let place = Rect::new(area.x - 8.0, y, area.w - 4.0, ROW);
                if let Some(what) = self.one_row(ui, Id(id, n + 1), place, track) {
                    hit = Some((n, what));
                }
            }
        });
        hit
    }

    fn one_row(&mut self, ui: &mut Ui<'_>, id: Id, place: Rect, track: &Track) -> Option<Hit> {
        let playing = self.deck.now().is_some_and(|now| now.path == track.path);
        let mut hit = None;
        // Крестик лежит на строке, поэтому спрашивает о пальце раньше неё.
        let warm = ui.warmth(id);
        if track.section == Section::Mine && id.0 == "library" && warm > 0.05 {
            let cross = Rect::new(place.right() - 42.0, place.y + 9.0, 36.0, 36.0);
            let soft = ui.look.soft.faded(warm);
            let name = "Убрать из списка, файл останется";
            if ui.icon_button(Id("forget", id.1), cross, Icon::Close, 13.0, soft, name) {
                hit = Some(Hit::Forget);
            }
        }
        if ui.row(id, place, playing) && hit.is_none() {
            hit = Some(Hit::Play);
        }
        let face = self.small(&track.path, SMALL);
        let version = self.wave(&track.path).1;
        if version == 0 {
            self.asks.push(Ask::Measure(Arc::clone(&track.path)));
        }
        let at = [place.x + 6.0, place.y + (ROW - SMALL) / 2.0];
        let time = playing.then(|| self.part());
        pattern::small(ui, &face, at, time, ui.warmth(id));
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let x = place.x + SMALL + 18.0;
        let length = if track.secs > 0.0 {
            clock(track.secs)
        } else {
            String::new()
        };
        let right = Rect::new(place.right() - 76.0, place.y, 66.0, ROW);
        let own = track.section == Section::Mine && id.0 == "library";
        if !own || warm < 0.4 {
            ui.line_in(&length, Style::new(14.0).side(Side::Right), right, soft);
        }
        let room = right.x - x + if length.is_empty() { 60.0 } else { 0.0 };
        let title = Style::new(15.5);
        if track.author.is_empty() {
            ui.line_in(&track.title, title, Rect::new(x, place.y, room, ROW), ink);
        } else {
            let top = Rect::new(x, place.y + 8.0, room, 21.0);
            ui.words(&track.title, title, top, ink);
            let below = Rect::new(x, place.y + 28.0, room, 18.0);
            ui.words(&track.author, Style::new(13.0), below, soft);
        }
        hit
    }
}
