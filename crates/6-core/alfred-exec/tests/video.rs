//! Ролик открыт: играет ли он на самом деле.

use std::sync::Arc;

use alfred_desktop::{ElementState, FakeDesktop, FakeUiHands, UiElement, UiRect, UiRole, UiScript};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Origin, Target, TurnId,
};
use alfred_exec::{
    CancelToken, Detail, ExecConfig, Executor, FakeWeb, ManualClock, MemoryIntentLog,
    SystemSettings, another_way,
};
use alfred_system::{Applied, Kind, Setting, SettingValue, SystemError, Undo};

const VIDEO: &str = "https://www.youtube.com/watch?v=1";

/// Плеер Windows: до ролика у хозяина на паузе стоит нашид.
struct Player {
    hands: Arc<FakeUiHands>,
    web: Arc<FakeWeb>,
    /// Ролик идёт сам или после кнопки.
    itself: bool,
    by_button: bool,
}

impl SystemSettings for Player {
    fn read(&self, kind: Kind) -> Result<SettingValue, SystemError> {
        let pressed = !self.hands.invoked().is_empty();
        let opened = !self.web.calls().is_empty();
        let on = self.itself && opened || self.by_button && pressed;
        match kind {
            Kind::Playing => Ok(SettingValue::Bool(on)),
            Kind::Track => Ok(SettingValue::Id("Нашид".to_owned())),
            _ => Err(SystemError::Unavailable),
        }
    }
    fn apply(&self, setting: &Setting) -> Result<Applied, SystemError> {
        panic!("чужой плеер запущен: {setting:?}")
    }
    fn undo(&self, _: &Undo) -> Result<Applied, SystemError> {
        Err(SystemError::Unavailable)
    }
}

/// Открыть ролик на странице с этими частями; ответ: итог, подробность, сколько раз нажали.
fn open(
    parts: &[(&str, UiRole)],
    (itself, by_button): (bool, bool),
) -> (ActionOutcome, Option<Detail>, usize) {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let window = desk.add_window(AppId::new("front").unwrap_or_else(|| unreachable!()));
    desk.set_exe(window, "chrome.exe");
    desk.set_title(window, "Коты - YouTube");
    desk.set_foreground(window);
    let hands = Arc::new(FakeUiHands::new());
    let page = [("Коты", UiRole::Document)];
    for (id, (name, role)) in (1..).zip(page.iter().chain(parts)) {
        let mut e = UiElement::new(vec![id].into_boxed_slice(), name, *role, true);
        e.rect = Some(UiRect {
            left: 0,
            top: 0,
            right: 900,
            bottom: if id == 1 { 800 } else { 40 },
        });
        hands.add(e, UiScript::Done);
    }
    let value = Some(VIDEO.into());
    hands.set_state(
        &[1],
        ElementState {
            value,
            ..ElementState::default()
        },
    );
    let web = Arc::new(FakeWeb::new());
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands))
    .with_web(Arc::<FakeWeb>::clone(&web))
    .with_settings(Arc::new(Player {
        hands: Arc::clone(&hands),
        web,
        itself,
        by_button,
    }));
    let req = ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::OpenSite {
            site: Target::new(VIDEO),
        },
        origin: Origin::OWNER_VOICE,
    };
    let out = ex.execute(&req, &CancelToken::new());
    (out, ex.take_detail(), hands.invoked().len())
}

fn why(out: &ActionOutcome) -> &str {
    match out {
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => detail,
        _ => "",
    }
}

#[test]
fn a_video_is_said_to_play_only_when_it_does() {
    let button = UiRole::Button;
    let play = [("Play all", button), ("Смотреть (k)", button)];
    // Пошёл сам: пуск не нажимается.
    let (out, detail, pressed) = open(&play, (true, false));
    assert!(out.is_success() && pressed == 0, "{out:?}");
    assert_eq!(detail, Some(Detail::VideoPlays));
    // Автозапуск запрещён: помогает пуск на странице.
    let (out, detail, pressed) = open(&play, (false, true));
    assert!(out.is_success() && pressed == 1, "{out:?}");
    assert_eq!(detail, Some(Detail::VideoPlays));
    // Windows молчит, а на странице «Пауза»: ролик идёт, нажатие его остановило бы.
    let (out, _, pressed) = open(&[("Пауза (k)", button)], (false, false));
    assert!(out.is_success() && pressed == 0, "{out:?}");
    // Не помогло и это: шаг не вышел.
    let (out, _, pressed) = open(&play, (false, false));
    assert_eq!((why(&out), pressed), ("ролик открыл, но он не пошёл", 1));
    // Страница ещё пустая: ничего не известно, и «не пошёл» было бы догадкой.
    let (out, detail, _) = open(&[], (false, false));
    assert!(out.is_success(), "{out:?}");
    assert_eq!(detail, Some(Detail::VideoUnseen));
    // Пуска нет, а нашид хозяина на паузе вместо ролика не включается.
    let login = [("Sign in to confirm you’re not a bot", UiRole::Text)];
    let (out, ..) = open(&login, (false, false));
    assert!(why(&out).contains("просит войти"), "{out:?}");
    assert!(!another_way(why(&out)), "дальше только хозяин");
}
