//! Листки программ в живом деле: что показать мозгу, что записать для разбора и чем дело кончилось.
//!
//! Запись дела живёт только в памяти и только до конца разбора: в ней просьба хозяина и экраны. Она
//! уходит тому, кто подключил листки ([`TurnEngine::with_leaves`]), и лишь когда код сам доказал итог
//! (`need`, см. `plan::need`). Из мест, где листок не ведётся (банк, вход, пароль, запрет хозяина),
//! не записывается ни шага.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, ActionOutcome, AppId, FailReason, Guard};
use alfred_exec::{Answer, Clock, Detail, IntentLog, ScreenBuilt, WhereNow};
use alfred_knowledge::leaf::{Deed, Leaves, Place, Places};

use crate::{PlanReply, TurnEngine, TurnInput, TurnReply, reply};

/// Подпись длиннее бывает у строки с чужим именем, а не у кнопки.
const CAPTION_WORDS: usize = 4;
/// Короче этого подпись в строке листка находится случайно.
const CAPTION_CHARS: usize = 3;
/// Строк листка в ответе хозяину.
const TOLD: usize = 3;

/// Что узнал тот, кто разбирает дела.
pub enum LeafNews {
    /// Дело доказано, его пора разобрать. Два дела: первое хозяин поправил, второе поправка.
    Study(Vec<Deed>),
    /// Хозяин сказал «не так» о последнем деле: если оно ещё не разобрано, не разбирать.
    Wrong,
}

/// Кто разбирает дела. Обязан вернуться сразу: просьба хозяина его ждать не должна.
type Study = Box<dyn Fn(LeafNews) + Send + Sync>;

struct Shelf {
    leaves: Leaves,
    places: Places,
    study: Study,
}

/// Место и окно, по которому оно узнано.
#[derive(Clone)]
struct Here {
    now: WhereNow,
    place: Place,
}

/// Строки листка, которые мозг видел в этом деле.
type Shown = Vec<(Place, Vec<(u32, String)>)>;

struct Live {
    deed: Deed,
    here: Option<Here>,
    /// Где шли шаги.
    been: Vec<Place>,
    shown: Shown,
    /// Все шаги вышли с первого раза.
    smooth: bool,
    /// Код доказал итог после последнего шага.
    proven: bool,
    /// Просьба о деньгах или пароле: не записывается ничего.
    mute: bool,
}

/// Последнее доказанное дело: к нему относится «не так».
struct Last {
    asked: String,
    deed: Deed,
    shown: Shown,
}

#[derive(Default)]
struct State {
    job: Option<Live>,
    last: Option<Last>,
    /// Что поправил хозяин и какое дело.
    fixing: Option<(String, Option<Deed>)>,
    /// Уже разобранные дела: повтор ничего нового не скажет.
    known: HashSet<u64>,
    odd: bool,
}

/// Листки движка; без полки ничего не делают.
#[derive(Default)]
pub(crate) struct Board {
    /// Идут ли здесь уроки программ по слову хозяина.
    pub(crate) lessons: bool,
    kit: Option<Shelf>,
    state: Mutex<State>,
}

impl Board {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Деньги или пароль в словах.
fn secret(words: &str) -> bool {
    alfred_app_maps::title_guards(words)
        .iter()
        .any(|g| matches!(g, Guard::Bank | Guard::Secrets))
}

/// Где записать шаг: там, где он сделан, или там, куда он привёл.
enum Side {
    Before,
    After,
}

/// `None`: шаг не в программе (напоминание, память, файл на диске).
fn side(kind: &ActionKind) -> Option<Side> {
    match kind {
        ActionKind::OpenApp { .. }
        | ActionKind::FocusApp { .. }
        | ActionKind::OpenFile { .. }
        | ActionKind::OpenSite { .. }
        | ActionKind::OpenResult { .. }
        | ActionKind::WebSearch { .. }
        | ActionKind::WebTab { .. }
        | ActionKind::UseBrowser { .. } => Some(Side::After),
        ActionKind::FrontWindow { .. }
        | ActionKind::ClickPoint { .. }
        | ActionKind::ClickNumber { .. }
        | ActionKind::ClickText { .. }
        | ActionKind::AppCommand { .. }
        | ActionKind::Draw { .. }
        | ActionKind::ReadPage
        | ActionKind::FindOnPage { .. }
        | ActionKind::WebBack
        | ActionKind::WebScroll { .. } => Some(Side::Before),
        _ if kind.app().is_some() || crate::check::in_front_window(kind) => Some(Side::Before),
        _ => None,
    }
}

/// Программа, названная в самом шаге.
fn named(kind: &ActionKind) -> Option<AppId> {
    match kind {
        ActionKind::Draw { app, .. } => app.clone(),
        ActionKind::AppCommand { cmd } => AppId::new(cmd.app.as_deref()?),
        _ => kind.app().cloned(),
    }
}

/// Что нажато или заполнено.
fn target(kind: &ActionKind) -> Option<&str> {
    Some(match kind {
        ActionKind::Press { target, .. }
        | ActionKind::Toggle { target, .. }
        | ActionKind::Select { target, .. }
        | ActionKind::Expand { target, .. }
        | ActionKind::ReadValue { target, .. } => target.as_str(),
        ActionKind::ClickText { text } => text.as_str(),
        ActionKind::MenuSelect { path, .. } => path.as_str(),
        ActionKind::SetValue { spec, .. } => spec.target.as_str(),
        _ => return None,
    })
}

/// Данные хозяина в шаге.
fn typed(kind: &ActionKind) -> Option<&str> {
    Some(match kind {
        ActionKind::TypeText { text } | ActionKind::FindOnPage { text } => text.as_str(),
        ActionKind::SetValue { spec, .. } => spec.text.as_str(),
        ActionKind::EditText { edit } => edit.with.as_str(),
        ActionKind::OpenFile { query, .. } | ActionKind::WebSearch { query, .. } => query.as_str(),
        _ => return None,
    })
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Подключить листки программ. `study` получает доказанные дела и разбирает их в стороне: внутри
    /// просьба хозяина и экраны, поэтому дальше они идут только мозгу по подписке.
    #[must_use]
    pub fn with_leaves(
        mut self,
        leaves: Leaves,
        places: Places,
        study: impl Fn(LeafNews) + Send + Sync + 'static,
    ) -> Self {
        self.leaves.kit = Some(Shelf {
            leaves,
            places,
            study: Box::new(study),
        });
        self
    }

    /// Мозг берётся за просьбу.
    pub(crate) fn leaf_begins(&self, wish: &str) {
        if self.leaves.kit.is_none() {
            return;
        }
        let mut state = self.leaves.state();
        state.odd = !state.odd;
        // Два дела подряд разбираются вместе: по отметке видно, чей это шаг.
        let mark = if state.odd { "а" } else { "б" };
        state.job = Some(Live {
            deed: Deed::new(mark, wish),
            here: None,
            been: Vec::new(),
            shown: Vec::new(),
            smooth: true,
            proven: false,
            mute: secret(wish),
        });
    }

    /// Программа по имени из шага, если впереди сейчас не она.
    fn leaf_app(&self, app: &AppId, version: &str) -> Place {
        let name = self.parser.catalog().display(app);
        Place::app(app.as_str(), name.unwrap_or(app.as_str()), version)
    }

    /// Где дело сейчас. `before`: место прошлого шага, `shown`: окно только что показано мозгу.
    /// Адрес страницы хозяина известен, только пока её заголовок тот же, что на том экране; иначе это
    /// неизвестная страница, и она закрыта.
    fn leaf_here(&self, before: Option<&Here>, shown: bool) -> Option<Here> {
        let now = self.exec.where_now(self.exec.on_site())?;
        let same = before.filter(|b| b.now.window == now.window && b.now.title == now.title);
        if let Some(b) = same.filter(|b| b.now == now || now.browser && now.window.is_some()) {
            return Some(b.clone());
        }
        let fresh = shown || now.window.is_none();
        let place = match (&now.url, &now.app) {
            (Some(url), _) if fresh => Place::site(url).titled(&now.title),
            (_, Some(app)) if now.browser => self.leaf_app(app, "").shut(true),
            (_, Some(app)) => {
                let same = before.filter(|b| b.now.window == now.window);
                let version = same.map(|b| b.place.version().to_owned()).or_else(|| {
                    let version = |w| self.exec.desktop().version_hint(w).into_string();
                    now.window.map(version)
                });
                self.leaf_app(app, &version.unwrap_or_default())
                    .titled(&now.title)
            }
            _ => return None,
        };
        let place = place.shut(now.login);
        Some(Here { now, place })
    }

    /// Экран уходит мозгу: записать его и один раз за дело приложить листок этого места. `true`:
    /// листок приложен, прежние подсказки не нужны. `read`: это страница или письмо, о которых
    /// спросили, а не место работы.
    pub(crate) fn leaf_screen(&self, screen: &mut ScreenBuilt, read: bool) -> bool {
        let Some(kit) = &self.leaves.kit else {
            return false;
        };
        let mut state = self.leaves.state();
        let Some(job) = &mut state.job else {
            return false;
        };
        // Записанное здесь мозг прочтёт ещё раз, уже для листка.
        self.exec.hide_mine(screen);
        if read || self.exec.letters_seen() {
            job.deed.read_foreign();
        }
        // Имён мозгу не показали: и записывать нечего.
        job.here = self
            .leaf_here(None, true)
            .filter(|_| screen.full != screen.redacted);
        let here = job.here.as_ref().filter(|_| !read);
        let Some(place) = here.map(|h| &h.place).filter(|p| kit.places.allow(p)) else {
            return false;
        };
        if !job.mute {
            job.deed.screen(place, &screen.full);
            // Имена и названия из данных в листок не идут и строчными буквами.
            for data in self.exec.shown_data() {
                let capital = |w: &&str| w.chars().next().is_some_and(char::is_uppercase);
                let words = data.split(|c: char| !c.is_alphanumeric());
                words.filter(capital).for_each(|w| job.deed.own(w));
            }
        }
        if job.shown.iter().any(|(p, _)| p.key() == place.key()) {
            return false;
        }
        let leaf = kit.leaves.get(place).unwrap_or_default();
        let lines = leaf.lines.iter().map(|l| (l.id, l.text.to_lowercase()));
        job.shown.push((place.clone(), lines.collect()));
        let text = leaf.show(place.version());
        if text.is_empty() {
            return false;
        }
        screen.full.push('\n');
        screen.full.push_str(&text);
        true
    }

    /// Шаг сделан.
    pub(crate) fn leaf_step(
        &self,
        kind: &ActionKind,
        line: &str,
        outcome: &ActionOutcome,
        detail: Option<&Detail>,
    ) {
        let Some(kit) = &self.leaves.kit else {
            return;
        };
        let mut state = self.leaves.state();
        let Some(job) = state.job.as_mut().filter(|_| !self.smart.replays()) else {
            return;
        };
        job.proven = false;
        let answer = detail.map_or(Answer::Nothing, Detail::answer);
        if matches!(answer, Answer::Foreign(_)) {
            job.deed.read_foreign();
        }
        let Some(side) = side(kind) else {
            return;
        };
        job.smooth &= outcome.is_success();
        let before = job.here.take();
        job.here = self.leaf_here(before.as_ref(), false);
        let here = match side {
            Side::Before => before.as_ref().or(job.here.as_ref()),
            Side::After => job.here.as_ref(),
        };
        let place = match (named(kind), here) {
            (Some(app), Some(h)) if h.now.app.as_ref() == Some(&app) => h.place.clone(),
            (Some(app), _) => self.leaf_app(&app, ""),
            (None, Some(h)) => h.place.clone(),
            (None, None) => return,
        };
        let target = target(kind);
        // Поле пароля видно и по имени, даже если экран его не показал.
        let place = place.shut(target.is_some_and(secret));
        if job.mute || !kit.places.allow(&place) {
            return;
        }
        let mut saw = reply::spoken(outcome, kind, self.parser.catalog(), detail);
        if let Answer::Local(told) = &answer {
            saw.push(' ');
            saw.push_str(told);
        }
        job.deed
            .step(&place, line.trim(), &self.exec.without_mine(saw));
        if !job.been.iter().any(|p| p.key() == place.key()) {
            job.been.push(place.clone());
        }
        for own in typed(kind)
            .into_iter()
            .chain(detail.into_iter().flat_map(Detail::places))
        {
            job.deed.own(own);
        }
        if let Some(target) = target {
            self.leaf_name(job, &place, kind, target);
            let missed = matches!(
                outcome,
                ActionOutcome::Failed(FailReason::NotFound) | ActionOutcome::Ambiguous { .. }
            );
            if missed && target.chars().count() >= CAPTION_CHARS {
                job.let_down(kit, &place, &target.to_lowercase());
            }
        }
    }

    /// Подпись программы можно назвать в листке, а строку списка, чат и ссылку нельзя.
    fn leaf_name(&self, job: &mut Live, place: &Place, kind: &ActionKind, target: &str) {
        let row = matches!(kind, ActionKind::Select { .. });
        let field = matches!(
            kind,
            ActionKind::SetValue { .. } | ActionKind::Toggle { .. } | ActionKind::Expand { .. }
        );
        let closed = place.is_private() && (!place.is_site() || self.exec.letters_seen());
        for name in target.split('>').map(str::trim).filter(|n| !n.is_empty()) {
            let mapped = || {
                let app = AppId::new(place.key())?;
                self.exec.map_label(&app, name)
            };
            let short = name.split_whitespace().count() <= CAPTION_WORDS
                && !name.contains(|c: char| c.is_ascii_digit());
            let caption = || self.exec.is_caption(name) || field && !place.is_private();
            if mapped().is_some() || short && !row && !closed && caption() {
                job.deed.label(name);
            } else if row || place.is_private() {
                job.deed.own(name);
            }
        }
    }

    /// Код сам прочитал то, чем мозг обещал доказать «готово».
    pub(crate) fn leaf_proven(&self) {
        if let Some(job) = &mut self.leaves.state().job {
            job.proven = true;
        }
    }

    /// Учебное дело сделано верно по слову судей урока: это доказательство не слабее `need`.
    pub fn lesson_passed(&self, asked: &str, plan: &PlanReply) {
        self.leaf_proven();
        self.leaf_done(asked, plan);
    }

    /// Дело кончено. Доказанное уходит на разбор, а прошедшее по листку гладко только подтверждает
    /// его строки.
    pub(crate) fn leaf_done(&self, asked: &str, plan: &PlanReply) {
        let Some(kit) = &self.leaves.kit else {
            return;
        };
        let mut state = self.leaves.state();
        let fixing = state.fixing.take();
        state.last = None;
        let Some(mut job) = state.job.take() else {
            return;
        };
        let whole = job.proven && plan.ignored == 0 && plan.pending_consent.is_none();
        let mute = job.mute || secret(asked) || job.been.is_empty();
        if !whole || mute || self.exec.owner_took_over() {
            return;
        }
        job.deed.ask(asked);
        job.deed.prove();
        if plan.foreign {
            job.deed.read_foreign();
        }
        let helped = |p: &Place| {
            let mut shown = job.shown.iter();
            shown.any(|(s, lines)| s.key() == p.key() && !lines.is_empty())
        };
        let by_leaf = fixing.is_none() && job.smooth && job.been.iter().all(helped);
        let mut hash = DefaultHasher::new();
        asked.to_lowercase().hash(&mut hash);
        job.been.iter().for_each(|p| p.key().hash(&mut hash));
        if by_leaf {
            for (place, lines) in &job.shown {
                let _ = kit.leaves.helped(place, &ids(lines));
            }
        } else if state.known.insert(hash.finish()) || fixing.is_some() {
            let mut deeds = Vec::new();
            match fixing {
                Some((_, Some(was))) => deeds.push(was),
                Some((said, None)) => job.deed.correct(&said),
                None => {}
            }
            deeds.push(job.deed.clone());
            (kit.study)(LeafNews::Study(deeds));
        }
        state.last = Some(Last {
            asked: asked.to_owned(),
            deed: job.deed,
            shown: job.shown,
        });
    }

    /// Хозяин сказал «не так» словами `said` о деле `ask`: строки, по которым оно шло, уходят, а
    /// поправка разбирается первой.
    pub(crate) fn leaf_corrected(&self, ask: &str, said: &str) {
        let Some(kit) = &self.leaves.kit else {
            return;
        };
        let mut state = self.leaves.state();
        let last = state.last.take().filter(|l| ask.contains(&*l.asked));
        let was = last.map(|mut last| {
            for (place, lines) in &last.shown {
                let _ = kit.leaves.corrected(place, &ids(lines));
            }
            (kit.study)(LeafNews::Wrong);
            last.deed.correct(said);
            last.deed
        });
        state.fixing = Some((said.to_owned(), was));
    }

    /// Новая просьба: прошлая поправка к ней не относится.
    pub(crate) fn leaf_unfix(&self) {
        self.leaves.state().fixing = None;
    }

    /// «Что ты знаешь про Excel?», «забудь про Excel». `None`: листка нет, слова идут обычным путём.
    pub(crate) fn leaf_command(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        self.leaves.kit.as_ref()?;
        if !input.origin.speaks_for_owner() {
            return None;
        }
        let (forget, words) = about_leaf(input.text)?;
        let place = if words.contains('.') && !words.contains(' ') {
            Place::site(&words)
        } else {
            let known = self.app_by_words(&words).map(|a| self.leaf_app(&a, ""));
            known.or_else(|| self.leaves.kit.as_ref()?.leaves.find(&words))?
        };
        let leaves = &self.leaves.kit.as_ref()?.leaves;
        let Some(leaf) = leaves.get(&place) else {
            // Листка нет, но учиться просили: чем кончилось.
            let app = AppId::new(place.key()).filter(|_| !forget)?;
            let end = self.exec.map_store()?.study_end(&app)?;
            let text = if end.is_empty() {
                "Просьбу помню, но этой программе ещё не учился: жду, когда вы отойдёте и она будет \
                 закрыта."
            } else {
                &end
            };
            return Some(self.plain_reply(input, text));
        };
        let name = &leaf.name;
        let text = if forget {
            match leaves.forget(&place) {
                Ok(()) => format!("Стёр всё, чему научился в «{name}»."),
                Err(_) => format!("Стереть заметки о «{name}» не получилось."),
            }
        } else {
            let all = leaf.lines.len();
            let main = leaf.lines.iter().rev().take(TOLD).map(|l| &*l.text);
            let main: Vec<&str> = main.collect();
            format!(
                "О «{name}» записано строк: {all}. Главное: {}",
                main.join("; ")
            )
        };
        Some(self.plain_reply(input, &text))
    }

    /// «Забудь весь свой опыт»: листки уходят вместе с дневником.
    pub(crate) fn leaves_clear(&self) -> bool {
        *self.leaves.state() = State::default();
        let kit = self.leaves.kit.as_ref();
        kit.is_none_or(|s| s.leaves.clear().is_ok())
    }
}

impl Live {
    /// В окне нет того, что назвала строка листка: она подвела. За дело не больше одного раза.
    fn let_down(&mut self, kit: &Shelf, place: &Place, target: &str) {
        let shown = self.shown.iter_mut().find(|(p, _)| p.key() == place.key());
        let Some((_, lines)) = shown else {
            return;
        };
        let bad: Vec<_> = lines.extract_if(.., |(_, l)| l.contains(target)).collect();
        if !bad.is_empty() {
            let _ = kit.leaves.failed(place, &ids(&bad));
        }
    }
}

fn ids(lines: &[(u32, String)]) -> Vec<u32> {
    lines.iter().map(|(id, _)| *id).collect()
}

/// Забыть ли и о чём речь.
fn about_leaf(text: &str) -> Option<(bool, String)> {
    const ASK: [&str; 3] = ["что ты знаешь ", "что знаешь ", "чему ты научился "];
    const DROP: [&str; 4] = [
        "забудь все что знаешь ",
        "забудь что знаешь ",
        "забудь все ",
        "забудь ",
    ];
    let low = text.trim().trim_end_matches(['?', '.', '!']).to_lowercase();
    let low = low.replace('ё', "е").replace(',', "");
    let cut = |starts: &[&str]| {
        let rest = starts.iter().find_map(|s| low.strip_prefix(s))?;
        let about = ["про ", "об ", "о ", "в "];
        let words = about.iter().find_map(|s| rest.strip_prefix(s))?.trim();
        (!words.is_empty()).then(|| words.to_owned())
    };
    cut(&ASK)
        .map(|w| (false, w))
        .or_else(|| cut(&DROP).map(|w| (true, w)))
}
