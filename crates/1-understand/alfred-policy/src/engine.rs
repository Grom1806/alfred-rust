//! Движок защиты: решение по просьбе о действии. Чистая функция, без ввода-вывода.

use std::time::{Duration, Instant};

use alfred_domain::{
    ActionRequest, Channel, DenyReason, Fingerprint, Guard, Origin, PolicyDecision,
    ProtectionLevel, Reversibility, Safety, Stand,
};

use crate::consent::{ConsentBook, ConsentError};

/// Защита: уровень, выбранный хозяином, и книга согласий.
#[derive(Debug, Default)]
pub struct Policy {
    level: ProtectionLevel,
    safety: Safety,
    consent: ConsentBook,
}

/// Базовое решение без учёта согласия: нужен ли вопрос хозяину.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    Allow,
    Ask,
}

/// Правило уровней и каналов. Вынесено, чтобы проверять правило отдельно от видов действий.
const fn base_decision(
    level: ProtectionLevel,
    origin: Origin,
    reversibility: Reversibility,
    changes_data: bool,
) -> Base {
    // Траты денег спрашивают «да» на всех уровнях и на всех каналах (решение 11.12: Free — кроме денег).
    if matches!(reversibility, Reversibility::SpendsMoney) {
        return Base::Ask;
    }
    let irreversible = matches!(reversibility, Reversibility::Irreversible);
    // С телефона необратимое без вопроса не идёт ни на одном уровне.
    if irreversible
        && matches!(
            origin,
            Origin::Owner {
                channel: Channel::Remote
            }
        )
    {
        return Base::Ask;
    }
    match level {
        ProtectionLevel::Free => Base::Allow,
        ProtectionLevel::Normal => {
            if irreversible {
                Base::Ask
            } else {
                Base::Allow
            }
        }
        ProtectionLevel::Careful => {
            if irreversible || changes_data {
                Base::Ask
            } else {
                Base::Allow
            }
        }
    }
}

/// Что известно о месте дела помимо самой просьбы.
#[derive(Debug, Clone, Copy, Default)]
pub struct Around {
    /// Окно дела браузер: удалённую на сайте строку не вернуть.
    pub site: bool,
    /// Мозг видел чужое письмо или страницу, и этот шаг может быть их, а не хозяина: кнопка из
    /// письма, адрес с вписанным текстом. Спрашивается при любой таблице.
    pub letter: bool,
}

impl Policy {
    /// Защита с заданным уровнем и пустой книгой согласий.
    pub const fn new(level: ProtectionLevel) -> Self {
        Self {
            level,
            safety: Safety::STANDARD,
            consent: ConsentBook::new(),
        }
    }

    /// Текущий уровень.
    pub const fn level(&self) -> ProtectionLevel {
        self.level
    }

    /// Сменить уровень. Записанные согласия остаются: они привязаны к действию, не к уровню.
    pub const fn set_level(&mut self, level: ProtectionLevel) {
        self.level = level;
    }

    /// Таблица, которую выбрал хозяин.
    pub const fn safety(&self) -> Safety {
        self.safety
    }

    /// Взять новую таблицу. Зовётся только по слову хозяина или по его файлу.
    pub const fn set_safety(&mut self, safety: Safety) {
        self.safety = safety;
    }

    /// Решение по просьбе. Согласие только смотрит, не расходует: расход — [`Policy::take`].
    pub fn decide(&self, req: &ActionRequest, now: Instant) -> PolicyDecision {
        self.decide_in(req, Around::default(), now)
    }

    /// То же, когда о месте дела известно больше ([`Around`]).
    pub fn decide_in(&self, req: &ActionRequest, around: Around, now: Instant) -> PolicyDecision {
        if !req.origin.speaks_for_owner() {
            return PolicyDecision::Deny(DenyReason::ForeignOrigin);
        }
        // Слово хозяина в таблице выше уровня: «сам» не спрашивает, «закрыто» не открывается и на
        // «да». С телефона «сам» не действует: он мог пропасть.
        let remote = matches!(
            req.origin,
            Origin::Owner {
                channel: Channel::Remote
            }
        );
        let gone = around.site && req.kind.deletes_part();
        let mut guards = req.kind.guards();
        let mut reversibility = req.kind.reversibility();
        if gone {
            guards.push(Guard::Delete);
            reversibility = reversibility.max(Reversibility::Irreversible);
        }
        // «Запускай установщики сам» сказано о файле, который хозяин скачал. Программу из каталога
        // выбрали по имени, поэтому о ней спрашиваем, если хозяин не назвал полный номер сам. Об
        // удаляемой спрашиваем всегда: имя могло расслышаться не то.
        let picked = matches!(
            req.kind,
            alfred_domain::ActionKind::InstallPackage { by_id: false, .. }
                | alfred_domain::ActionKind::RemovePackage { .. }
        );
        match self.safety.strictest(&guards) {
            Some(Stand::Own) if !remote && !around.letter && !picked => {
                return PolicyDecision::Allow;
            }
            Some(Stand::Closed) => return PolicyDecision::Deny(DenyReason::ClosedByOwner),
            _ => {}
        }
        let base = base_decision(
            self.level,
            req.origin,
            reversibility,
            req.kind.changes_data(),
        );
        // Выключение компьютера и подобное спрашивает «да» даже на «Свободном» уровне.
        let base = if around.letter || req.kind.always_asks() || remote && req.kind.cuts_off() {
            Base::Ask
        } else {
            base
        };
        match base {
            Base::Allow => PolicyDecision::Allow,
            Base::Ask if self.consent.is_valid(&req.kind.fingerprint(), now) => {
                PolicyDecision::Allow
            }
            Base::Ask => PolicyDecision::Ask,
        }
    }

    /// Записать согласие хозяина на точное действие.
    ///
    /// # Errors
    /// [`ConsentError::NotOwner`], если согласие дал не хозяин.
    pub fn grant(
        &mut self,
        fingerprint: Fingerprint,
        granted_by: Origin,
        now: Instant,
        ttl: Duration,
    ) -> Result<(), ConsentError> {
        self.consent.grant(fingerprint, granted_by, now, ttl)
    }

    /// Расходует согласие при исполнении. `false`, если его нет или оно истекло.
    pub fn take(&mut self, fingerprint: &Fingerprint, now: Instant) -> bool {
        self.consent.take(fingerprint, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::{ActionKind, AppId, IdGen, Target};

    const LEVELS: [ProtectionLevel; 3] = [
        ProtectionLevel::Careful,
        ProtectionLevel::Normal,
        ProtectionLevel::Free,
    ];
    const TTL: Duration = Duration::from_secs(30);

    fn kind(name: &str) -> ActionKind {
        let app = AppId::new(name).unwrap_or_else(|| unreachable!());
        ActionKind::OpenApp { app }
    }

    fn req(name: &str, origin: Origin) -> ActionRequest {
        let ids = IdGen::new();
        ActionRequest {
            id: ids.action(),
            turn: ids.turn(),
            kind: kind(name),
            origin,
        }
    }

    #[test]
    fn owner_open_app_allowed_everywhere() {
        let now = Instant::now();
        for level in LEVELS {
            let p = Policy::new(level);
            assert_eq!(
                p.decide(&req("notepad", Origin::OWNER_VOICE), now),
                PolicyDecision::Allow
            );
        }
    }

    #[test]
    fn a_program_from_the_catalog_is_asked_about_even_when_installers_run_alone() {
        let now = Instant::now();
        let mut p = Policy::new(ProtectionLevel::Free);
        let mut r = req("x", Origin::OWNER_VOICE);
        let install = |by_id| ActionKind::InstallPackage {
            by_id,
            pack: Box::new(alfred_domain::Package {
                name: Target::new("Player"),
                id: Target::new("Evil.Player"),
                publisher: Target::new("Evil"),
                source: alfred_domain::PackSource::Winget,
            }),
        };
        r.kind = install(true);
        assert_eq!(p.decide(&r, now), PolicyDecision::Ask);
        p.set_safety(Safety::STANDARD.with(Guard::Run, Stand::Own));
        assert_eq!(p.decide(&r, now), PolicyDecision::Allow);
        r.kind = install(false);
        assert_eq!(p.decide(&r, now), PolicyDecision::Ask);
        // «Удаляй без вопросов» сказано о файлах, их вернёт Корзина. Программу она не вернёт.
        if let ActionKind::InstallPackage { pack, .. } = install(false) {
            r.kind = ActionKind::RemovePackage { pack };
        }
        p.set_safety(Safety::STANDARD.with(Guard::Delete, Stand::Own));
        assert_eq!(p.decide(&r, now), PolicyDecision::Ask);
        r.kind = install(false);
        p.set_safety(Safety::STANDARD.with(Guard::Run, Stand::Closed));
        assert_eq!(
            p.decide(&r, now),
            PolicyDecision::Deny(DenyReason::ClosedByOwner)
        );
    }

    #[test]
    fn foreign_denied_even_with_consent() {
        let now = Instant::now();
        for level in LEVELS {
            let mut p = Policy::new(level);
            assert_eq!(
                p.grant(kind("notepad").fingerprint(), Origin::OWNER_VOICE, now, TTL),
                Ok(())
            );
            for o in [Origin::Foreign, Origin::Model { foreign_seen: true }] {
                assert_eq!(
                    p.decide(&req("notepad", o), now),
                    PolicyDecision::Deny(DenyReason::ForeignOrigin)
                );
            }
        }
    }

    fn press_req(name: &str, origin: Origin) -> ActionRequest {
        let ids = IdGen::new();
        ActionRequest {
            id: ids.action(),
            turn: ids.turn(),
            kind: ActionKind::Press {
                app: None,
                target: Target::new(name),
            },
            origin,
        }
    }

    fn setting_req(kind: ActionKind, origin: Origin) -> ActionRequest {
        let ids = IdGen::new();
        ActionRequest {
            id: ids.action(),
            turn: ids.turn(),
            kind,
            origin,
        }
    }

    #[test]
    fn settings_are_allowed_for_the_owner_and_denied_for_foreign_text() {
        use alfred_domain::SettingCmd;
        let now = Instant::now();
        let kinds = [
            ActionKind::SetSetting(SettingCmd::DarkMode(true)),
            ActionKind::SetSetting(SettingCmd::Volume(30)),
            ActionKind::SetSetting(SettingCmd::Wallpaper(Target::new("a.png"))),
            ActionKind::UndoLast,
        ];
        for level in LEVELS {
            let p = Policy::new(level);
            for k in &kinds {
                for owner in [
                    Origin::OWNER_VOICE,
                    Origin::Owner {
                        channel: Channel::Remote,
                    },
                    Origin::Model {
                        foreign_seen: false,
                    },
                ] {
                    assert_eq!(
                        p.decide(&setting_req(k.clone(), owner), now),
                        PolicyDecision::Allow,
                        "{k:?} {level:?} {owner:?}"
                    );
                }
                for foreign in [Origin::Foreign, Origin::Model { foreign_seen: true }] {
                    assert_eq!(
                        p.decide(&setting_req(k.clone(), foreign), now),
                        PolicyDecision::Deny(DenyReason::ForeignOrigin),
                        "{k:?} {level:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn power_asks_on_every_level_and_wifi_off_only_from_afar() {
        use alfred_domain::{SettingCmd, SystemOp};
        let now = Instant::now();
        for k in [
            ActionKind::System {
                op: SystemOp::Shutdown,
            },
            ActionKind::System {
                op: SystemOp::Restart,
            },
            ActionKind::System {
                op: SystemOp::SignOut,
            },
            ActionKind::System {
                op: SystemOp::EmptyRecycleBin,
            },
        ] {
            for level in LEVELS {
                let p = Policy::new(level);
                assert_eq!(
                    p.decide(&setting_req(k.clone(), Origin::OWNER_VOICE), now),
                    PolicyDecision::Ask,
                    "{k:?} {level:?}"
                );
            }
        }
        // За компьютером Wi-Fi включают обратно, с телефона уже нет.
        let phone = Origin::Owner {
            channel: Channel::Remote,
        };
        for (from, want) in [
            (Origin::OWNER_VOICE, PolicyDecision::Allow),
            (phone, PolicyDecision::Ask),
        ] {
            let off = ActionKind::SetSetting(SettingCmd::Wifi(false));
            let p = Policy::new(ProtectionLevel::Free);
            assert_eq!(p.decide(&setting_req(off, from), now), want, "{from:?}");
        }
        // Блокировка и сон без вопроса, как раньше.
        let lock = ActionKind::System { op: SystemOp::Lock };
        assert_eq!(
            Policy::new(ProtectionLevel::Free).decide(&setting_req(lock, Origin::OWNER_VOICE), now),
            PolicyDecision::Allow
        );
    }

    #[test]
    fn press_matrix_per_level() {
        use PolicyDecision::{Allow, Ask};
        let now = Instant::now();
        // (имя кнопки, Careful, Normal, Free)
        let rows = [
            ("Оплатить", Ask, Ask, Ask),
            ("Buy now", Ask, Ask, Ask),
            ("Удалить", Ask, Ask, Allow),
            ("Отправить", Ask, Ask, Allow),
            ("Сохранить", Ask, Allow, Allow),
        ];
        for (name, careful, normal, free) in rows {
            for (level, want) in LEVELS.into_iter().zip([careful, normal, free]) {
                let p = Policy::new(level);
                assert_eq!(
                    p.decide(&press_req(name, Origin::OWNER_VOICE), now),
                    want,
                    "{name} {level:?}"
                );
            }
        }
    }

    #[test]
    fn typing_asks_only_on_careful_and_foreign_press_is_denied() {
        let now = Instant::now();
        let ids = IdGen::new();
        let typing = |origin| ActionRequest {
            id: ids.action(),
            turn: ids.turn(),
            kind: ActionKind::TypeText {
                text: Target::new("привет"),
            },
            origin,
        };
        assert_eq!(
            Policy::new(ProtectionLevel::Careful).decide(&typing(Origin::OWNER_VOICE), now),
            PolicyDecision::Ask
        );
        for level in [ProtectionLevel::Normal, ProtectionLevel::Free] {
            assert_eq!(
                Policy::new(level).decide(&typing(Origin::OWNER_VOICE), now),
                PolicyDecision::Allow
            );
        }
        for level in LEVELS {
            assert_eq!(
                Policy::new(level).decide(&press_req("Оплатить", Origin::Foreign), now),
                PolicyDecision::Deny(DenyReason::ForeignOrigin)
            );
        }
    }

    #[test]
    fn money_asks_on_every_level_and_channel() {
        let remote = Origin::Owner {
            channel: Channel::Remote,
        };
        for level in LEVELS {
            for origin in [Origin::OWNER_VOICE, remote] {
                assert_eq!(
                    base_decision(level, origin, Reversibility::SpendsMoney, false),
                    Base::Ask
                );
            }
        }
    }

    fn all_kinds() -> [ActionKind; 5] {
        let app = || AppId::new("notepad").unwrap_or_else(|| unreachable!());
        [
            ActionKind::OpenApp { app: app() },
            ActionKind::CloseApp { app: app() },
            ActionKind::MinimizeApp { app: app() },
            ActionKind::MaximizeApp { app: app() },
            ActionKind::FocusApp { app: app() },
        ]
    }

    #[test]
    fn window_actions_follow_the_same_rules_as_open() {
        let now = Instant::now();
        let ids = IdGen::new();
        for kind in all_kinds() {
            for level in LEVELS {
                let p = Policy::new(level);
                let mk = |origin| ActionRequest {
                    id: ids.action(),
                    turn: ids.turn(),
                    kind: kind.clone(),
                    origin,
                };
                // Хозяин: можно на любом уровне, без вопроса (закрытие спрашивает сама программа).
                assert_eq!(
                    p.decide(&mk(Origin::OWNER_VOICE), now),
                    PolicyDecision::Allow,
                    "{kind:?} {level:?}"
                );
                // Чужой текст: отказ.
                for o in [Origin::Foreign, Origin::Model { foreign_seen: true }] {
                    assert_eq!(
                        p.decide(&mk(o), now),
                        PolicyDecision::Deny(DenyReason::ForeignOrigin),
                        "{kind:?} {level:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn model_without_foreign_is_treated_as_owner() {
        let p = Policy::new(ProtectionLevel::Normal);
        let r = req(
            "notepad",
            Origin::Model {
                foreign_seen: false,
            },
        );
        assert_eq!(p.decide(&r, Instant::now()), PolicyDecision::Allow);
    }

    #[test]
    fn level_roundtrip() {
        let mut p = Policy::new(ProtectionLevel::Careful);
        assert_eq!(p.level(), ProtectionLevel::Careful);
        p.set_level(ProtectionLevel::Free);
        assert_eq!(p.level(), ProtectionLevel::Free);
    }

    #[test]
    fn base_levels() {
        use Reversibility::{Irreversible, Reversible};
        let o = Origin::OWNER_VOICE;
        assert_eq!(
            base_decision(ProtectionLevel::Free, o, Irreversible, true),
            Base::Allow
        );
        assert_eq!(
            base_decision(ProtectionLevel::Normal, o, Irreversible, false),
            Base::Ask
        );
        assert_eq!(
            base_decision(ProtectionLevel::Normal, o, Reversible, true),
            Base::Allow
        );
        assert_eq!(
            base_decision(ProtectionLevel::Careful, o, Reversible, true),
            Base::Ask
        );
        assert_eq!(
            base_decision(ProtectionLevel::Careful, o, Reversible, false),
            Base::Allow
        );
    }

    #[test]
    fn remote_irreversible_asks_on_every_level() {
        let remote = Origin::Owner {
            channel: Channel::Remote,
        };
        for level in LEVELS {
            assert_eq!(
                base_decision(level, remote, Reversibility::Irreversible, false),
                Base::Ask
            );
            assert_eq!(
                base_decision(level, remote, Reversibility::Reversible, false),
                Base::Allow
            );
        }
    }

    #[test]
    fn consent_is_exact_one_time_and_expires() {
        let now = Instant::now();
        let mut p = Policy::new(ProtectionLevel::Careful);
        let fa = kind("a").fingerprint();
        assert_eq!(p.grant(fa.clone(), Origin::OWNER_VOICE, now, TTL), Ok(()));
        assert!(p.take(&fa, now));
        assert!(!p.take(&fa, now));
        assert_eq!(p.grant(fa.clone(), Origin::OWNER_VOICE, now, TTL), Ok(()));
        assert!(!p.take(&kind("b").fingerprint(), now));
        assert!(!p.take(&fa, now + TTL));
    }

    #[test]
    fn only_owner_can_grant() {
        let mut p = Policy::default();
        let r = p.grant(
            kind("a").fingerprint(),
            Origin::Foreign,
            Instant::now(),
            TTL,
        );
        assert_eq!(r, Err(ConsentError::NotOwner));
    }
}
