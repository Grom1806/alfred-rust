//! Кнопка на другом языке. Хозяин говорит «нажми разрешить», а на кнопке стоит «Allow once»: имена
//! сравниваются по буквам, и нажатие кончалось словами «не нашёл». Годится только слово самого
//! хозяина и только подпись целиком: «Allow always» разрешает больше, чем он сказал.

use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, normalize};
use alfred_domain::{ActionKind, ActionOutcome, ActionRequest, Origin, WindowRef};

use crate::ui_ops::PRESS;
use crate::{Clock, Executor, IntentLog};

/// Первые подписи первого ряда: только на один раз.
const ONCE: usize = 4;

/// Подписи с одним значением. Стоящая раньше берётся первой: на один раз, а не навсегда.
const SAME: &[&[&str]] = &[
    &[
        "разрешить один раз",
        "allow once",
        "einmal zulassen",
        "einmal erlauben",
        "разрешить",
        "allow",
        "zulassen",
        "erlauben",
    ],
    &[
        "отклонить",
        "запретить",
        "не разрешать",
        "deny",
        "reject",
        "decline",
        "don't allow",
        "ablehnen",
        "nicht zulassen",
    ],
    &["да", "yes", "ja"],
    &["нет", "no", "nein"],
    &["отмена", "отменить", "cancel", "abbrechen"],
    &["продолжить", "continue", "fortfahren"],
    &["далее", "дальше", "next", "weiter"],
    &["назад", "back", "zurück"],
    &["готово", "done", "fertig"],
    &["закрыть", "close", "schließen"],
    &["сохранить", "save", "speichern"],
    &["повторить", "retry", "try again", "erneut versuchen"],
    &["остановить", "стоп", "stop", "stopp", "anhalten"],
];

/// Кнопка окна, подпись которой значит то же, что слово хозяина `target`. Две такие кнопки это уже
/// вопрос, какая из них: `None`.
pub(super) fn find<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    target: &str,
) -> Option<UiElement> {
    if !matches!(req.origin, Origin::Owner { .. }) || ex.stop.is_cancelled() {
        return None;
    }
    let said = normalize(target);
    let group = SAME.iter().find(|g| g.contains(&said.as_str()))?;
    // «Один раз» это меньше, чем просто «Allow».
    let only_once = SAME[0][..ONCE].contains(&said.as_str());
    let group = if only_once { &group[..ONCE] } else { group };
    group.iter().filter(|name| **name != said).find_map(|name| {
        let mut found = hands.find(window, &UiQuery::new(name, None)).ok()?;
        found.retain(|e| e.enabled && PRESS.fits(e) && normalize(&e.name) == *name);
        let one = found.pop()?;
        found.is_empty().then_some(one)
    })
}

/// То же для кнопки, которую нашли по картинке: надпись под точкой или под номером.
pub(crate) fn seen_not_wider(req: &ActionRequest, label: &str) -> Result<(), ActionOutcome> {
    match &req.kind {
        ActionKind::Press { target, .. } => not_wider(target.as_str(), label),
        ActionKind::Mouse { act } => not_wider(act.what.as_str(), label),
        _ => Ok(()),
    }
}

/// Найденная по части имени кнопка разрешает навсегда, а хозяин этого не говорил: «разрешить» и
/// «Разрешить всегда». Пусть назовёт её целиком.
pub(super) fn not_wider(target: &str, label: &str) -> Result<(), ActionOutcome> {
    const FOREVER: &[&str] = &[
        "всегда",
        "навсегда",
        "больше не спр",
        "always",
        "don't ask",
        "don’t ask",
        "immer",
        "nicht mehr fragen",
    ];
    let (said, label) = (normalize(target), normalize(label));
    let consent = SAME[0].contains(&said.as_str()) || matches!(&*said, "да" | "yes" | "ja");
    let forever = |text: &str| FOREVER.iter().any(|w| text.contains(w));
    if consent && forever(&label) && !forever(&said) {
        return Err(ActionOutcome::Ambiguous { candidates: 2 });
    }
    Ok(())
}
