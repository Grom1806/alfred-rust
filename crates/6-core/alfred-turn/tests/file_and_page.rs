//! Файл и страница в одной просьбе: прочитав файл, мозг снова видит окна и читает страницу впереди.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, LaunchScript, OpenText, UiElement, UiRect, UiRole,
    UiScript,
};
use alfred_domain::{AppId, Origin};
use alfred_exec::{
    CancelToken, DraftOf, DrawHands, Drew, FakeFiles, FakeWeb, ForeignText, HandsError,
    ManualClock, MemoryIntentLog,
};
use alfred_turn::{Asked, AskedJudge, PlanReply, Rounds, TurnConfig, TurnEngine, TurnInput};

const FILE: &str = "Плитка: 40 евро";
const PAGE: &str = "Плитка на складе стоит 52 евро. Доставка завтра.";
const TASK: &str = "сравни цену плитки в файле закупка с ценой на открытой странице и запиши разницу \
в файл итог";

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

struct Deed {
    e: Engine,
    rounds: Rounds,
    files: Arc<FakeFiles>,
    web: Arc<FakeWeb>,
    task: &'static str,
}

/// Судья отвечает одно и то же.
struct Judge(bool);

impl AskedJudge for Judge {
    fn asked(&mut self, _: &str, _: &str, _: &CancelToken) -> Option<Asked> {
        Some(if self.0 { Asked::Yes } else { Asked::No })
    }
}

const SITE: &str = "sklad.example.com/plitka";

fn deed(task: &'static str, judge: bool) -> Deed {
    deed_at(task, judge, SITE)
}

fn deed_at(task: &'static str, judge: bool, url: &str) -> Deed {
    let mut d = unfinished(task, judge, url);
    d.told();
    d.e.screen_context_for(task);
    d
}

/// Он ещё договаривает просьбу.
fn unfinished(task: &'static str, judge: bool, url: &str) -> Deed {
    let chrome = AppId::new("chrome").unwrap();
    let d = FakeDesktop::new();
    d.install(
        AppId::new("calculator").unwrap(),
        LaunchScript::OpensWindowAfter { polls: 1 },
    );
    let w = d.add_window(chrome);
    d.set_foreground(w);
    d.set_title(w, "Плитка — Склад - Google Chrome")
        .set_exe(w, "chrome.exe");
    let page = |id, name, role, top, bottom| {
        let mut e = UiElement::new([5, id].into(), name, role, true);
        e.rect = Some(UiRect {
            left: 0,
            top,
            right: 800,
            bottom,
        });
        e
    };
    let hands = Arc::new(FakeUiHands::new());
    let bar = page(2, "Адресная строка", UiRole::Edit, 40, 70);
    let body = page(7, "Плитка", UiRole::Document, 100, 600);
    hands
        .add(bar, UiScript::Done)
        .add(body, UiScript::Done)
        .set_state(
            &[5, 2],
            ElementState {
                enabled: true,
                value: Some(url.into()),
                ..ElementState::default()
            },
        )
        .set_focused_runtime_id(&[5, 7]);
    let text = OpenText {
        text: PAGE.into(),
        selected: false,
        cut: false,
    };
    hands.set_open_text(w, text);
    let files = Arc::new(FakeFiles::with_names(&[]).with_text("закупка.txt", FILE));
    let web = Arc::new(FakeWeb::new());
    let e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(hands)
    .with_files(Arc::<FakeFiles>::clone(&files))
    .with_web(Arc::<FakeWeb>::clone(&web))
    .with_judge(Box::new(Judge(judge)));
    Deed {
        e,
        rounds: Rounds::default(),
        files,
        web,
        task,
    }
}

impl Deed {
    /// Он договорил, и вся просьба досталась мозгу.
    fn told(&mut self) {
        let (text, origin) = (self.task, Origin::OWNER_VOICE);
        let first = (self.e).handle(TurnInput { text, origin }, &CancelToken::new());
        assert_eq!(first.for_brain(text), Some(text), "{}", first.text);
    }

    fn round(&mut self, lines: &str) -> PlanReply {
        let cancel = CancelToken::new();
        self.e
            .run_round([lines], &mut self.rounds, &cancel, &mut |_| {})
    }

    fn screen(&mut self) -> String {
        let screen = self.e.screen_context_round(self.task, &self.rounds);
        let screen = screen.unwrap();
        assert!(!screen.redacted.contains("евро"), "{}", screen.redacted);
        screen.full
    }
}

#[test]
fn a_page_is_read_after_a_file_and_the_deed_is_finished() {
    let mut d = deed(TASK, false);
    assert!(d.round("read_file закупка\n").more);
    let paper = d.screen();
    assert!(paper.contains(FILE) && !paper.contains(PAGE), "{paper}");
    assert!(d.round("read\n").more);
    let page = d.screen();
    assert!(page.contains(PAGE) && !page.contains(FILE), "{page}");
    let last = d.round("write_file итог | разница 12 евро\nsay Разница 12 евро.\ndone\n");
    assert!(!last.more, "{last:?}");
    let calls = d.files.calls();
    assert!(
        calls.iter().any(|c| c.starts_with("write итог")),
        "{calls:?}"
    );
    // Пустой браузер Альфреда ради страницы хозяина не поднимается.
    assert!(d.web.calls().is_empty(), "{:?}", d.web.calls());
}

#[test]
fn a_file_and_a_page_asked_for_together_come_together() {
    let mut d = deed(TASK, false);
    assert!(d.round("read_file закупка\nread\n").more);
    let both = d.screen();
    assert!(both.contains(FILE) && both.contains(PAGE), "{both}");
}

#[test]
fn after_a_file_the_brain_sees_the_window_it_has_opened() {
    let mut d = deed(
        "по файлу закупка найди цену, потом нужен калькулятор",
        false,
    );
    assert!(d.round("read_file закупка\n").more);
    assert!(d.screen().contains(FILE));
    assert!(d.round("open calc\nlook\n").more);
    let window = d.screen();
    assert!(
        window.contains("программа:") && !window.contains(FILE),
        "{window}"
    );
}

/// О странице в просьбе нет ни слова: попросить её мог и сам файл, поэтому решает судья.
#[test]
fn a_file_alone_does_not_open_the_page_in_front() {
    for judge in [true, false] {
        let mut d = deed("запиши в файл итог всё важное из файла закупка", judge);
        assert!(d.round("read_file закупка\n").more);
        d.screen();
        d.round("read\n");
        assert_eq!(d.screen().contains(PAGE), judge);
    }
}

/// Страница впереди закрыта, и на экране снова один файл: мозг не должен принять его за страницу.
#[test]
fn a_shut_page_is_not_mistaken_for_the_file() {
    let mut d = deed_at(TASK, false, "www.sparkasse.de/konto");
    assert!(d.round("read_file закупка\n").more);
    d.screen();
    assert!(d.round("read\n").more);
    let shut = d.e.screen_context_round(d.task, &d.rounds).unwrap().full;
    assert!(!shut.contains(PAGE), "{shut}");
    assert!(shut.contains("the page in front gives no text"), "{shut}");
}

/// Мозг макета: что ему дали прочитать к каждому документу, начатое наперёд тоже.
#[derive(Default)]
struct Paper(Mutex<Vec<String>>);

impl DrawHands for Paper {
    fn edits(&self, app: &AppId) -> bool {
        ["excel", "word"].contains(&app.as_str())
    }

    fn think_ahead(&self, _app: &AppId, phrase: &str, of: DraftOf, source: &ForeignText) {
        let begun = format!("{of:?} {phrase}: {}", source.expose());
        self.0.lock().unwrap().push(begun);
    }

    fn source(&self, text: ForeignText) {
        self.0.lock().unwrap().push(text.expose().to_owned());
    }

    fn draw(
        &self,
        _app: Option<&AppId>,
        _by_hand: bool,
        _topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<Drew, HandsError> {
        Ok(Drew::Made {
            place: "Word".into(),
            failed: 0,
        })
    }
}

/// Документ составляет другой мозг, и страницы он не видит: без её текста цены он бы придумал.
#[test]
fn a_document_is_made_from_the_page_and_the_file_he_read() {
    let paper = Arc::new(Paper::default());
    let mut d = deed(
        "сделай в ворде письмо о ценах плитки из файла закупка и с открытой страницы",
        false,
    );
    d.e = d.e.with_draw(Arc::<Paper>::clone(&paper));
    d.round("read_file закупка\n");
    d.screen();
    d.round("read\n");
    d.screen();
    d.round("draw письмо о ценах плитки @ word\ndone\n");
    let given = paper.0.lock().unwrap().clone();
    assert!(
        matches!(&given[..], [one] if one.contains(FILE) && one.contains(PAGE)),
        "{given:?}"
    );
}

/// По голосу мозг начинает в паузе: экран собран раньше, чем кончилась фраза, и второго не будет.
/// Прочитанное тогда остаётся у просьбы, а прошлая просьба своего не добавляет.
#[test]
fn what_was_read_while_he_spoke_stays_with_his_request() {
    let paper = Arc::new(Paper::default());
    let mut d = deed(
        "сделай в ворде письмо о ценах плитки из файла закупка",
        false,
    );
    d.e = d.e.with_draw(Arc::<Paper>::clone(&paper));
    d.round("read_file закупка\n");
    d.task = "глянь, сколько тут стоит плитка, и сделай в ворде письмо о цене";
    let early =
        d.e.screen_context_for("Глянь, сколько тут стоит плитка, и сделай в ворде письмо о цене.");
    assert!(early.full.contains(PAGE), "{}", early.full);
    d.told();
    d.round("draw письмо о цене плитки @ word\ndone\n");
    let given = paper.0.lock().unwrap().clone();
    assert!(
        matches!(&given[..], [one] if one.contains(PAGE) && !one.contains(FILE)),
        "{given:?}"
    );
}

/// «По этой странице»: её текст стоит у мозга сразу, и документ начинается с ним, пока тот думает. По
/// голосу экран собран ещё в паузе. Закрытую страницу первый мозг попросит сам.
#[test]
fn a_document_by_the_page_is_begun_at_once() {
    let task = "сделай по этой странице таблицу цен в экселе";
    for (site, spoken) in [
        (SITE, false),
        (SITE, true),
        ("www.sparkasse.de/konto", false),
    ] {
        let paper = Arc::new(Paper::default());
        let mut d = unfinished(task, false, site);
        d.e = d.e.with_draw(Arc::<Paper>::clone(&paper));
        let paused = spoken.then(|| d.e.screen_context_for(task).full);
        d.told();
        d.e.think_ahead(task);
        let screen = paused.unwrap_or_else(|| d.e.screen_context_for(task).full);
        d.e.draft_ahead();
        d.round("draw as said @ excel\n");
        let given = paper.0.lock().unwrap().clone();
        if site == SITE {
            assert!(
                screen.contains(PAGE) && screen.contains("draw as said"),
                "{screen}"
            );
            assert!(
                matches!(&given[..], [begun, made]
                    if begun.starts_with("New сделай") && begun.contains(PAGE) && made.contains(PAGE)),
                "{given:?}"
            );
        } else {
            assert!(!screen.contains("draw as said"), "{screen}");
            assert!(given.is_empty(), "{given:?}");
        }
    }
}
