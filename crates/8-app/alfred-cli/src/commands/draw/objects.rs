//! Рисунок объектами: сцену пишет мозг, исполняют инструменты программы, потом мозг смотрит на
//! снимок своего листа и правит. Ни тема, ни сцена, ни снимок в журнал и историю не попадают.

#[cfg(not(windows))]
pub(super) fn test(
    _mode: &str,
    _what: &str,
    _dir: Option<&str>,
    _main_day: Option<&str>,
) -> Result<String, String> {
    Err("этот режим только на Windows".to_owned())
}

#[cfg(windows)]
pub(super) use real::*;

#[cfg(windows)]
mod real {
    use std::cell::Cell;
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use alfred_draw::{Outcome, Picture, Toolbox};
    use alfred_turn::MapStore;
    use alfred_windows::{CraftOrder, WinDraw, WindowsDesktop};

    /// Программа с листом, когда хозяин её не назвал: она есть в каждой Windows.
    pub(in super::super) const EASEL: &str = "mspaint";
    /// Сколько времени отдаётся опытам, когда хозяин просит научиться.
    const LEARN: Duration = Duration::from_secs(75);

    /// Где лежат карты программ и записи об их инструментах.
    fn maps() -> Option<PathBuf> {
        Some(crate::setup::data::process_data_dir()?.join("maps"))
    }

    /// Проба рисования.
    ///
    /// `learn ПРОГРАММА [ПАПКА]`: только опыты. `scene ФАЙЛ [ПАПКА]`: рисунок объектами, перед ним
    /// опыты; `scene-bare` — он же без опытов, как по просьбе хозяина. `theme ТЕМА [ПАПКА]`: сцену
    /// пишет мозг и правит по снимку. Картинки и текст сцены кладутся только в названную папку. `main_day` —
    /// день, на который хозяин разрешил основной экран; без него нужен второй. Это тоже учёба:
    /// рядом с чужим уроком и после «хватит учиться» проба не идёт.
    pub(in super::super) fn test(
        mode: &str,
        what: &str,
        dir: Option<&str>,
        main_day: Option<&str>,
    ) -> Result<String, String> {
        let maps = maps().ok_or("нет папки данных")?;
        let store = MapStore::new(&maps);
        if store.study_off() {
            return Err("хозяин сказал больше не учиться".to_owned());
        }
        let _alone = store.lock_study().ok_or("другой Альфред сейчас учится")?;
        // По этому следу голое «хватит» относится к пробе.
        store.mark_lesson();
        let halt = Halt::new(&store);
        let done = trial(mode, what, dir, main_day, &maps, &|| halt.said());
        store.mark_lesson();
        done
    }

    /// Сказал ли хозяин «хватит», пока идёт проба. Спрашивают на каждом шаге мыши, а файл
    /// смотрится не чаще [`Halt::EACH`].
    struct Halt<'a> {
        store: &'a MapStore,
        seen: Cell<(Instant, bool)>,
    }

    impl<'a> Halt<'a> {
        const EACH: Duration = Duration::from_millis(100);

        fn new(store: &'a MapStore) -> Self {
            let seen = Cell::new((Instant::now(), false));
            Self { store, seen }
        }

        fn said(&self) -> bool {
            let (at, said) = self.seen.get();
            if said || at.elapsed() < Self::EACH {
                return said;
            }
            let said = self.store.study_off();
            self.seen.set((Instant::now(), said));
            said
        }
    }

    fn trial(
        mode: &str,
        what: &str,
        dir: Option<&str>,
        main_day: Option<&str>,
        maps: &Path,
        stop: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let program = if mode == "learn" { what } else { EASEL };
        let program = alfred_draw::easel(program).ok_or("не программа для рисования")?;
        let dir = dir.map(Path::new);
        if let Some(dir) = dir {
            std::fs::create_dir_all(dir).map_err(|e| format!("папка: {}", e.kind()))?;
        }
        let put = |name: &str, bytes: &[u8]| {
            if let Some(dir) = dir {
                let _ = std::fs::write(dir.join(name), bytes);
            }
        };
        let started = Instant::now();
        let scene = match mode {
            "learn" => None,
            "theme" => Some(imagine(what, maps, stop)?),
            _ => {
                let text = super::super::read_svg(what)?;
                let picture = parse(&text).ok_or("в файле нет сцены")?;
                Some((text, picture))
            }
        };
        let thought = started.elapsed().as_secs_f32();
        if let Some((text, _)) = &scene {
            put("scene.txt", text.as_bytes());
        }
        let main = crate::lessons::learn_app::allowed(main_day)?;
        if stop() {
            return Err("хозяин сказал больше не учиться".to_owned());
        }
        let looked = |jpeg: &[u8], round: usize| {
            let (text, _) = scene.as_ref()?;
            let (fix, picture) = look_again(what, text, jpeg, stop)?;
            put(&format!("fix{}.txt", round + 1), fix.as_bytes());
            Some(picture)
        };
        let shots = Cell::new(0_u32);
        let shown = |what: &str, sheet: &alfred_draw::canvas::Bitmap| {
            shots.set(shots.get() + 1);
            let name: String = what
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == ' ')
                .take(40)
                .collect();
            if let Some(png) = sheet.png() {
                put(&format!("опыт-{:02}-{name}.png", shots.get()), &png);
            }
        };
        let temp = std::env::temp_dir();
        let order = CraftOrder {
            program,
            picture: scene.as_ref().map(|s| &s.1),
            sheets: dir.unwrap_or(&temp),
            maps,
            learn: if mode == "scene-bare" {
                Duration::ZERO
            } else {
                LEARN
            },
            aside: main.is_none(),
            review: (mode == "theme").then_some(&looked),
            show: dir.is_some().then_some(&shown),
        };
        let started = Instant::now();
        let out = WinDraw::new(WindowsDesktop::new()).craft(&order, stop);
        let known = Toolbox::last(maps, program);
        let out = out.map_err(|e| {
            let mut why = format!(
                "рисование: {e:?} за {:.1} с",
                started.elapsed().as_secs_f32()
            );
            list(&mut why, known.as_ref());
            why
        })?;
        let mut text = format!(
            "мозг {thought:.1} с, программа {:.1} с",
            started.elapsed().as_secs_f32()
        );
        if let Some((_, p)) = &scene {
            let _ = write!(
                text,
                "\nсцена: объектов {}, цветов {}, непонятых строк {}",
                p.objects.len(),
                p.colors().len(),
                p.skipped
            );
        }
        describe(&mut text, &out, known.as_ref());
        let pictures = [
            ("draft", &out.draft),
            ("sheet", &out.shot),
            ("expected", &out.expected),
        ];
        for (name, b) in pictures {
            if let Some(png) = b.as_ref().and_then(alfred_draw::canvas::Bitmap::png) {
                put(&format!("{mode}-{name}.png"), &png);
            }
        }
        Ok(text)
    }

    /// Что уже известно об инструментах: нужно и после остановки.
    fn list(text: &mut String, known: Option<&Toolbox>) {
        let Some(known) = known else { return };
        for t in &known.tools {
            let _ = write!(
                text,
                "\n  {}: {:?}, чистый {}, {} мс",
                t.name, t.effect, t.clean, t.ms
            );
        }
        let _ = write!(
            text,
            "\nкисти {:?}, заливка не различает {}",
            known.widths, known.fill_gap
        );
    }

    fn describe(text: &mut String, out: &Outcome, known: Option<&Toolbox>) {
        if let Some(l) = &out.lesson {
            let _ = write!(
                text,
                "\nопыты: испытано {}, {} мс, прерваны: {:?}",
                l.tried, l.ms, l.cut
            );
            list(text, known);
        }
        if let Some(d) = out.done {
            let _ = write!(text, "\nрисунок: {d:?}, кругов правки {}", out.fixes);
        }
        // Расчёт сделан до правок: сравнивать его с поправленным листом нечестно.
        if let Some((shot, expected)) = out
            .draft
            .as_ref()
            .or(out.shot.as_ref())
            .zip(out.expected.as_ref())
        {
            let _ = write!(
                text,
                "\nсходство листа с расчётом {:.1}",
                alfred_draw::score(expected, shot)
            );
        }
        for note in &out.notes {
            let _ = write!(text, "\nзаметка: {note}");
        }
    }

    /// Разобрать сцену и уложить её в число красок на листе.
    fn parse(text: &str) -> Option<Picture> {
        let mut picture = Picture::parse(text)?;
        picture.limit_colors(alfred_draw::dabs::COLORS);
        Some(picture)
    }

    #[cfg(feature = "brain")]
    fn imagine(
        topic: &str,
        maps: &Path,
        stop: &dyn Fn() -> bool,
    ) -> Result<(String, Picture), String> {
        let known = Toolbox::last(maps, EASEL);
        think(topic, known.as_ref(), stop).ok_or_else(|| "мозг не дал рисунок".to_owned())
    }

    #[cfg(not(feature = "brain"))]
    fn imagine(_: &str, _: &Path, _: &dyn Fn() -> bool) -> Result<(String, Picture), String> {
        Err("эта сборка без мозга".to_owned())
    }

    #[cfg(not(feature = "brain"))]
    fn look_again(_: &str, _: &str, _: &[u8], _: &dyn Fn() -> bool) -> Option<(String, Picture)> {
        None
    }

    #[cfg(feature = "brain")]
    pub(in super::super) use thinking::draw;
    #[cfg(feature = "brain")]
    use thinking::{look_again, think};

    #[cfg(feature = "brain")]
    mod thinking {
        use alfred_draw::{DrawError, Stop};
        use alfred_exec::{Drew, HandsError};
        use alfred_windows::DrawFail;

        use super::super::super::live::{ask_brain, ask_brain_seeing, pictures, warm_system};
        use super::{CraftOrder, Duration, Instant, Picture, Toolbox, WinDraw, maps, parse};

        /// Позже этого от начала просьбы новый круг правки не начинается: хозяин ждёт.
        const REVIEW_UNTIL: Duration = Duration::from_secs(75);
        /// Меньше объектов — это не рисунок, а отписка.
        const FEW: usize = 8;

        /// Сцена от мозга: текст и разбор. Негодный ответ просится ещё один раз.
        pub(super) fn think(
            topic: &str,
            known: Option<&Toolbox>,
            cancel: &dyn Fn() -> bool,
        ) -> Option<(String, Picture)> {
            let ready: Vec<&str> = known.map_or_else(Vec::new, |k| k.ready().collect());
            let system = alfred_plan::scene_system(&ready);
            let user = alfred_plan::draw_user(topic, None);
            let scene = (0..2).find_map(|_| {
                if cancel() {
                    return None;
                }
                let text = ask_brain(&system, &user, cancel)?;
                let picture = parse(&text).filter(|p| p.objects.len() >= FEW)?;
                Some((text, picture))
            })?;
            // Смотреть на рисунок будет другой мозг: он поднимается, пока программа рисует.
            warm_system(&alfred_plan::scene_review_system());
            Some(scene)
        }

        /// Показать мозгу снимок листа. `None`: рисунок хорош или мозг картинок не видит.
        pub(super) fn look_again(
            topic: &str,
            painted: &str,
            jpeg: &[u8],
            cancel: &dyn Fn() -> bool,
        ) -> Option<(String, Picture)> {
            // Хозяин мог выключить снимки совсем.
            if !crate::mind::self_check::enabled() {
                return None;
            }
            let system = alfred_plan::scene_review_system();
            let user = alfred_plan::scene_review_user(topic, painted);
            let text = ask_brain_seeing(&system, &user, jpeg, cancel)?;
            let fix = Picture::parse_over(painted, &text)?;
            warm_system(&system);
            Some((text, fix))
        }

        /// Нарисовать по просьбе хозяина: в одном своём окне и без опытов с инструментами.
        pub(in super::super::super) fn draw(
            hands: &WinDraw,
            program: &str,
            topic: &str,
            cancel: &dyn Fn() -> bool,
        ) -> Result<Drew, HandsError> {
            let started = Instant::now();
            let maps = maps().ok_or(HandsError::Failed("нет папки данных"))?;
            let known = Toolbox::last(&maps, program);
            let scene = think(topic, known.as_ref(), cancel);
            if cancel() {
                return Ok(Drew::Stopped);
            }
            let (text, picture) = scene.ok_or(HandsError::Failed("мозг не дал рисунок"))?;
            let looked = |jpeg: &[u8], _: usize| {
                if started.elapsed() > REVIEW_UNTIL {
                    return None;
                }
                look_again(topic, &text, jpeg, cancel).map(|(_, fix)| fix)
            };
            let order = CraftOrder {
                program,
                picture: Some(&picture),
                sheets: &pictures().unwrap_or_else(std::env::temp_dir),
                maps: &maps,
                learn: Duration::ZERO,
                aside: false,
                review: Some(&looked),
                show: None,
            };
            match hands.craft(&order, cancel) {
                Ok(out) if out.done.is_some() => Ok(Drew::ByHand),
                Ok(_) => Err(HandsError::Failed("инструменты программы не поддались")),
                Err(DrawFail::Draw(DrawError::Stopped(
                    Stop::Owner | Stop::Focus | Stop::Cancelled,
                ))) => Ok(Drew::Stopped),
                Err(DrawFail::Unavailable) => Err(HandsError::Unavailable),
                Err(DrawFail::NoPaint) => {
                    Err(HandsError::Failed("программа для рисования не открылась"))
                }
                Err(DrawFail::Draw(DrawError::NoCanvas)) => {
                    Err(HandsError::Failed("лист в программе не найден"))
                }
                Err(DrawFail::Draw(DrawError::NoTool(why))) => Err(HandsError::Failed(why)),
                Err(DrawFail::Draw(DrawError::Half(_))) => Err(HandsError::Failed(
                    "дорисовал не всё, лист с начатым оставил открытым",
                )),
                Err(_) => Err(HandsError::Failed("не удалось нарисовать")),
            }
        }
    }
}
