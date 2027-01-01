//! Проверки `--real` (только Windows): настоящий Блокнот, Chrome Альфреда и чтение настроек.
//!
//! Осторожность: чужое не трогаем. Блокнот хозяина, если он уже открыт, остаётся как есть (проверка
//! пропускается), то же с Chrome Альфреда. Свой Блокнот по дороге возят точки, см. `dots`. Настройки
//! только читаются. Звука и микрофона нет.

use std::sync::Arc;

#[cfg(feature = "voice")]
use alfred_desktop::Desktop as _;
use alfred_domain::{ActionKind, AppId, Channel, Origin, ProtectionLevel};
use alfred_system::Kind;
use alfred_turn::{
    CancelToken, MemoryIntentLog, SystemClock, SystemSettings, TurnConfig, TurnEngine, TurnInput,
};

use super::Report;
use super::checks::judge;
use crate::setup::engine::{CliEngine, pick_desktop};
use crate::setup::log::CliLog;
use crate::setup::os_settings::OsSettings;

fn engine() -> CliEngine {
    TurnEngine::new(
        pick_desktop(true),
        SystemClock::new(),
        CliLog::Memory(MemoryIntentLog::new()),
        TurnConfig {
            protection: ProtectionLevel::Free,
            early_start: false,
            speculate: false,
            marks: false,
            ..TurnConfig::default()
        },
    )
    .with_settings(Arc::new(OsSettings))
    .with_hands(Arc::new(alfred_windows::WindowsDesktop::new()))
}

fn say(e: &mut CliEngine, phrase: &str) -> alfred_turn::TurnReply {
    e.handle(
        TurnInput {
            text: phrase,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        },
        &CancelToken::new(),
    )
}

/// Все проверки `--real`.
pub(super) fn run(r: &mut Report) {
    notepad(r);
    #[cfg(feature = "voice")]
    super::dots::light(r);
    #[cfg(feature = "voice")]
    super::own::check(r);
    chrome(r);
    #[cfg(feature = "voice")]
    voice(r);
    r.check(
        "real: чтение настроек (громкость, тема)",
        || {
            for kind in [Kind::Volume, Kind::DarkMode] {
                OsSettings
                    .read(kind)
                    .map_err(|e| format!("не прочиталась: {e}"))?;
            }
            Ok(())
        },
    );
}

/// Голос, которым Альфред говорит без сервисов. Фраза остаётся в памяти: звука нет.
#[cfg(feature = "voice")]
fn voice(r: &mut Report) {
    const NAME: &str = "real: голос Windows, без звука";
    let found = crate::speech::voice::russian();
    if matches!(found, Ok(None)) {
        r.skip(
            NAME,
            "русского голоса в Windows нет: без сервисов голоса Альфред будет писать",
        );
        return;
    }
    r.check(NAME, || {
        let voice = found?.ok_or("голоса нет")?;
        crate::speech::voice::say(&voice, "Проверка голоса.", 100).map(drop)
    });
}

fn notepad(r: &mut Report) {
    let mut e = engine();
    let busy = AppId::new("notepad").is_none_or(|a| e.executor().desktop().find_app_any(&a));
    if busy {
        r.skip(
            "real: Блокнот открыть и закрыть",
            "Блокнот уже открыт у хозяина",
        );
        return;
    }
    r.check("real: открыть Блокнот", || {
        let reply = say(&mut e, "открой блокнот");
        judge(reply, |k| matches!(k, ActionKind::OpenApp { .. })).map(drop)
    });
    #[cfg(feature = "voice")]
    if let Some(window) = AppId::new("notepad")
        .and_then(|a| e.executor().desktop().find_app(&a).ok())
        .and_then(|windows| windows.first().copied())
    {
        super::dots::check(r, window);
    }
    r.check("real: закрыть Блокнот", || {
        let reply = say(&mut e, "закрой блокнот");
        judge(reply, |k| matches!(k, ActionKind::CloseApp { .. })).map(drop)
    });
}

fn chrome(r: &mut Report) {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) else {
        r.skip("real: Chrome Альфреда", "нет LOCALAPPDATA");
        return;
    };
    if alfred_web::launch::attach(&alfred_web::launch::profile_for(
        &local,
        alfred_web::BrowserKind::Chrome,
    ))
    .is_ok()
    {
        r.skip(
            "real: Chrome Альфреда",
            "уже запущен: вкладки хозяина не трогаю",
        );
        return;
    }
    let mut chrome = None;
    r.check(
        "real: открыть Chrome Альфреда на example.com",
        || {
            let mut c = alfred_web::launch_or_attach(
                alfred_web::BrowserKind::Chrome,
                alfred_web::Room::Silent,
                true,
                &|_| (),
            )
            .map_err(|e| format!("{e}"))?;
            c.open("https://example.com/").map_err(|e| format!("{e}"))?;
            chrome = Some(c);
            Ok(())
        },
    );
    r.check("real: прочитать страницу", || {
        let c = chrome.as_mut().ok_or("Chrome не открыт")?;
        let page = c.read_page(2000).map_err(|e| format!("{e}"))?;
        // Текст страницы меняется (бывает и на русском); надёжны адрес, заголовок и непустой текст.
        let on_site = page.url.expose().contains("example.com");
        let titled = page.title.expose().contains("Example Domain");
        if on_site && titled && !page.text.expose().trim().is_empty() {
            Ok(())
        } else {
            Err("страница не та или пустая".into())
        }
    });
    r.check("real: закрыть Chrome Альфреда", || {
        let c = chrome.as_mut().ok_or("Chrome не открыт")?;
        c.close_browser().map_err(|e| format!("{e}"))
    });
}
