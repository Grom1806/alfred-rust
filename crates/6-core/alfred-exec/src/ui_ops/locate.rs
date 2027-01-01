//! Поиск элемента: нужная роль, точное и нечёткое имя, проверка опасного.

use super::{
    ActionKind, ActionOutcome, ActionRequest, AppId, Clock, Desktop, DesktopError, Executor,
    FailReason, IntentLog, Lexicon, Matcher, Patterns, Proof, RISKY_FOUND, Reversibility,
    UiElement, UiHands, UiQuery, UiRole, WindowRef, command_risk, done, fail, found_risk, known,
    normalize, pick_by,
};
use alfred_domain::{deletes, site_risk};

/// Ниже этой похожести имя не считается найденным нечётко.
pub(super) const FUZZY_MIN: f32 = 0.8;
/// Лучший должен обгонять второго не меньше, чем на столько, иначе это «несколько подходят».
pub(super) const FUZZY_MARGIN: f32 = 0.05;
/// Подпись длиннее это уже текст, и нужные слова в нём стоят случайно.
const LABEL_CHARS: usize = 120;
/// Дольше адрес одной ссылки не ждём.
const READ_LINK: std::time::Duration = std::time::Duration::from_millis(200);
/// Сколько символов значения читаем: дальше это уже содержимое документа, а не поле.
pub(super) const READ_CHARS: usize = 2000;

/// Какие элементы годятся для действия: по виду или по поддерживаемому образцу.
#[derive(Clone, Copy)]
pub(crate) struct Want {
    /// Виды, годные всегда.
    pub roles: &'static [UiRole],
    /// Образец, с которым годен любой вид (если элемент честно сообщил образцы).
    pub pattern: Patterns,
    /// Что ещё годится, когда назван именно этот элемент: номером или именем целиком. «Нажми
    /// «Авто»» значит переключатель «Авто», а не кнопку «Автосумма».
    pub named: Option<&'static Self>,
}

impl Want {
    pub(crate) fn fits(&self, e: &UiElement) -> bool {
        // `ALL` значит «образцы неизвестны»: тогда решает только вид.
        let known = e.patterns != Patterns::ALL;
        self.roles.contains(&e.role) || (known && e.patterns.intersects(self.pattern))
    }

    fn fits_named(&self, e: &UiElement) -> bool {
        self.fits(e) || self.named.is_some_and(|n| n.fits(e))
    }
}

/// Нажимаемое: то же, что у «нажми».
pub(crate) const PRESS: Want = Want {
    roles: crate::hands::PRESSABLE,
    pattern: Patterns::INVOKE,
    named: Some(&CHOSEN),
};
/// Нажатием выбирается или раскрывается.
const CHOSEN: Want = Want {
    roles: &[UiRole::RadioButton, UiRole::TreeItem, UiRole::ComboBox],
    pattern: Patterns::TOGGLE.with(Patterns::SELECT),
    named: None,
};
pub(super) const TOGGLE: Want = Want {
    roles: &[
        UiRole::CheckBox,
        UiRole::RadioButton,
        UiRole::Button,
        UiRole::MenuItem,
        UiRole::Tab,
    ],
    pattern: Patterns::TOGGLE,
    named: None,
};
pub(super) const SELECT: Want = Want {
    roles: &[
        UiRole::ListItem,
        UiRole::Tab,
        UiRole::RadioButton,
        UiRole::TreeItem,
        UiRole::MenuItem,
        UiRole::ComboBox,
    ],
    pattern: Patterns::SELECT,
    named: None,
};
pub(super) const EXPAND: Want = Want {
    roles: &[
        UiRole::ComboBox,
        UiRole::TreeItem,
        UiRole::MenuItem,
        UiRole::Button,
    ],
    pattern: Patterns::EXPAND,
    named: None,
};
pub(super) const VALUE: Want = Want {
    roles: &[
        UiRole::Edit,
        UiRole::ComboBox,
        UiRole::Number,
        UiRole::Document,
    ],
    pattern: Patterns::VALUE,
    named: None,
};
/// Контейнер текста без образца значения (поле макета в программе для документов): текст в него
/// идёт набором после фокуса.
pub(super) const TEXTLIKE: Want = Want {
    roles: &[UiRole::Other, UiRole::Text],
    pattern: Patterns::NONE,
    named: None,
};
pub(crate) const READ: Want = Want {
    roles: &[
        UiRole::Edit,
        UiRole::ComboBox,
        UiRole::Number,
        UiRole::Document,
        UiRole::Text,
        UiRole::ListItem,
        UiRole::Tab,
        UiRole::Button,
        UiRole::CheckBox,
        UiRole::RadioButton,
        UiRole::TreeItem,
        UiRole::MenuItem,
        UiRole::Hyperlink,
    ],
    pattern: Patterns::VALUE,
    named: None,
};
pub(super) const SCROLL: Want = Want {
    roles: &[UiRole::ListItem, UiRole::TreeItem, UiRole::Document],
    pattern: Patterns::SCROLL.with(Patterns::SCROLL_ITEM),
    named: None,
};

/// Программа окна: названная или та, чьё окно впереди.
pub(super) fn owner_app<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: Option<&AppId>,
    window: WindowRef,
) -> Option<AppId> {
    match app {
        Some(a) => Some(a.clone()),
        None => ex.desktop.observe(window).ok().map(|s| s.app),
    }
}

/// Найти элемент по имени: напрямую по `AutomationId` из карты, затем по подстроке, затем нечётко.
///
/// Нечёткий поиск включается, только когда подстрока ничего не нашла, и требует, чтобы лучший
/// заметно обгонял второго: лучше сказать «не нашёл», чем нажать соседнюю кнопку.
pub(crate) fn locate<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    app: Option<&AppId>,
    window: WindowRef,
    name: &str,
    want: Want,
    sounds_like: bool,
) -> Result<UiElement, ActionOutcome> {
    let el = locate_in(ex, hands, app, window, name, want, sounds_like)?;
    // Найденное становится опорой для следующих одноимённых.
    ex.anchor.set(el.rect);
    Ok(el)
}

pub(super) fn locate_in<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    app: Option<&AppId>,
    window: WindowRef,
    name: &str,
    want: Want,
    sounds_like: bool,
) -> Result<UiElement, ActionOutcome> {
    let real = ex.behind_label(name);
    let name = real.as_deref().unwrap_or(name);
    let query = UiQuery::new(name, None);
    if let (Some(maps), Some(owner)) = (ex.maps.as_ref(), owner_app(ex, app, window))
        && let Some(id) = maps.direct_id(&owner, name, want.roles, ex.clock.now())
    {
        match hands.find_by_id(window, &id) {
            // Прямой путь доверяем, только если имя совпало: после обновления программы
            // идентификатор мог перейти к другому элементу.
            Ok(Some(el))
                if want.fits(&el) && el.enabled && normalize(&el.name).contains(&*query.name) =>
            {
                return Ok(el);
            }
            // Программа занята: обход окна только отнял бы ещё один срок.
            Err(e @ DesktopError::UiBusy) => return Err(fail(&e)),
            _ => {}
        }
    }
    // `~понятие`: не подпись, а смысл кнопки на любом языке интерфейса. Слова всех языков
    // держит один словарь понятий; найденное дальше идёт теми же правилами и проверками.
    // Незнакомое слово после `~` это обычная подпись.
    let concept = name.strip_prefix('~').and_then(|c| known(c.trim()));
    let (query, found) = if concept.is_some() {
        let lex = Lexicon::default();
        let any = UiQuery::new("", None);
        let mut all = hands.find(window, &any).map_err(|e| fail(&e))?;
        // Самое точное понятие: «ширина столбца» не годится для «ширины».
        all.retain(|e| lex.concept_of(&e.name) == concept);
        let all = all.into_iter().map(|e| learned(hands, window, e));
        (any, all.collect())
    } else {
        let found = hands.find(window, &query).map_err(|e| fail(&e))?;
        (query, found)
    };
    // Одноимённые разрешаются по месту и состоянию, одинаково во всех программах. Среди
    // «Удалить» и «Отправить» сам не выбирает никогда: одинаковые кнопки стоят у разных строк,
    // и ближняя может оказаться чужой.
    let may_choose = command_risk(name) == Reversibility::Reversible;
    // Мозг назвал номер: из одноимённых нужен именно он.
    let pointed = ex.pointed(name);
    if may_choose
        && let Some(id) = &pointed
        && let Some(el) = found
            .iter()
            .find(|e| e.runtime_id == *id && e.enabled && want.fits_named(e))
    {
        return Ok(el.clone());
    }
    let whole = |e: &UiElement| normalize(&e.name) == *query.name;
    // Названного номером уже нет или он для этого не годится: похожий по имени это не он.
    let found: Vec<UiElement> = found
        .into_iter()
        .filter(|e| pointed.is_none() || whole(e))
        .collect();
    let picked = pick_by(&query, found.clone(), |e| {
        want.fits(e) || whole(e) && want.fits_named(e)
    });
    let picked = match picked {
        // Одно имя у кнопки и у списка рядом с ней: нажимают кнопку.
        Err(several @ ActionOutcome::Ambiguous { .. }) => {
            match pick_by(&query, found.clone(), |e| want.fits(e)) {
                Err(ActionOutcome::Failed(FailReason::NotFound)) => Err(several),
                other => other,
            }
        }
        other => other,
    };
    match picked {
        Err(ActionOutcome::Ambiguous { candidates }) if may_choose => {
            let fits = |e: &UiElement| want.fits(e);
            if let Some(link) = one_address(hands, window, &query, &found, fits) {
                return Ok(link);
            }
            // Посреди пути по ленте и меню есть опора: берём ближний к ней.
            match ex.anchor.get() {
                Some(a) => crate::resolve::best_in_context(&query, found, fits, a),
                None => crate::resolve::clear_winner(&query, found, fits),
            }
            .ok_or(ActionOutcome::Ambiguous { candidates })
        }
        Err(ActionOutcome::Failed(FailReason::NotFound)) if sounds_like => {
            let el = match fuzzy(hands, window, &query, want) {
                Err(ActionOutcome::Failed(FailReason::NotFound))
                    if may_choose && pointed.is_none() =>
                {
                    match by_words(hands, window, name, want)? {
                        Meant::One(el) => *el,
                        // Одинаковые подписи: какая из них, решают место и адрес, как у названной точно.
                        Meant::Label(label) => {
                            locate_in(ex, hands, app, window, &label, want, false)?
                        }
                    }
                }
                other => other?,
            };
            // У того же элемента имя могло смениться («Звук: 50 %»), другой с номером не спутать.
            match pointed {
                Some(id) if id != el.runtime_id => Err(ActionOutcome::Failed(FailReason::NotFound)),
                _ => Ok(el),
            }
        }
        other => other,
    }
}

/// Верхняя из ссылок с одной подписью, если все ведут на один адрес: «Неккар» в статье о городе
/// стоит пять раз, и спрашивать, какую нажать, незачем. Разные адреса («Подробнее» у каждой
/// новости) остаются вопросом, и ссылка, которая не ведёт, а выходит или отписывает, тоже.
fn one_address(
    hands: &dyn UiHands,
    window: WindowRef,
    query: &UiQuery,
    found: &[UiElement],
    fits: impl Fn(&UiElement) -> bool,
) -> Option<UiElement> {
    /// Адрес каждой ссылки это поход в браузер.
    const MOST: usize = 12;
    let same = |e: &&UiElement| fits(e) && e.enabled && normalize(&e.name) == *query.name;
    let links: Vec<&UiElement> = found.iter().filter(same).collect();
    if !(2..=MOST).contains(&links.len()) || links.iter().any(|e| e.role != UiRole::Hyperlink) {
        return None;
    }
    let address = |e: &UiElement| {
        let state = hands.read(window, e, READ_LINK).ok()?;
        state.value.filter(|v| v.contains("://"))
    };
    let (first, rest) = links.split_first()?;
    let to = address(first)?;
    if ends_something(&first.name) || ends_something(&to) {
        return None;
    }
    rest.iter()
        .all(|e| address(e).as_ref() == Some(&to))
        .then(|| (*first).clone())
}

/// Ссылка с такой подписью или адресом не открывает страницу, а выходит, отписывает, отменяет.
fn ends_something(text: &str) -> bool {
    /// Пишутся и слитно, и через черту.
    const EXIT: &[&str] = &["logout", "logoff", "signout", "signoff"];
    /// Начала слов.
    const BEGIN: &[&str] = &[
        "unsubscr",
        "cancel",
        "confirm",
        "deactivat",
        "abmeld",
        "auslogg",
        "отпис",
        "отмен",
        "подтверд",
    ];
    let low = text.to_lowercase();
    let words = || {
        low.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
    };
    let joined: String = words().collect();
    EXIT.iter().any(|e| joined.contains(e))
        || words()
            .any(|w| ["выйти", "выход"].contains(&w) || BEGIN.iter().any(|b| w.starts_with(b)))
}

/// Широкий поиск образцы не спрашивает (это поход в программу за каждым элементом). У каждого
/// отобранного по имени они узнаются поиском по его подписи: по ним решается не только, годится
/// ли он, но и что с ним делать.
pub(super) fn learned(hands: &dyn UiHands, window: WindowRef, e: UiElement) -> UiElement {
    if e.patterns != Patterns::ALL {
        return e;
    }
    hands
        .find(window, &UiQuery::new(&e.name, Some(e.role)))
        .ok()
        .and_then(|found| found.into_iter().find(|f| f.runtime_id == e.runtime_id))
        .unwrap_or(e)
}

pub(super) fn fuzzy(
    hands: &dyn UiHands,
    window: WindowRef,
    query: &UiQuery,
    want: Want,
) -> Result<UiElement, ActionOutcome> {
    if query.name.is_empty() {
        return Err(ActionOutcome::Failed(FailReason::NotFound));
    }
    let all = hands
        .find(window, &UiQuery::new("", None))
        .map_err(|e| fail(&e))?;
    let mut matcher = Matcher::default();
    let mut scored: Vec<(f32, UiElement)> = all
        .into_iter()
        .filter(|e| e.enabled && !e.name.trim().is_empty())
        .map(|e| (matcher.similarity(&query.name, &normalize(&e.name)), e))
        .filter(|(s, _)| *s >= FUZZY_MIN)
        // Сначала по имени, и только у похожих узнаём, годятся ли они для действия.
        .map(|(s, e)| (s, learned(hands, window, e)))
        .filter(|(_, e)| want.fits(e))
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    match scored.as_slice() {
        [] => Err(ActionOutcome::Failed(FailReason::NotFound)),
        [(_, _)] => scored
            .pop()
            .map(|(_, e)| e)
            .ok_or(ActionOutcome::Failed(FailReason::NotFound)),
        [(a, _), (b, _), ..] if a - b >= FUZZY_MARGIN => scored
            .into_iter()
            .next()
            .map(|(_, e)| e)
            .ok_or(ActionOutcome::Failed(FailReason::NotFound)),
        many => Err(ActionOutcome::Ambiguous {
            candidates: many.len(),
        }),
    }
}

/// Что нашлось по словам.
enum Meant {
    One(Box<UiElement>),
    /// Несколько мест с этой одной подписью.
    Label(Box<str>),
}

/// Подписи, в которых стоят все слова просьбы, пусть в другом падеже, другими буквами и в другом
/// порядке: «вкладка с историей города» это «История города Гейдельберг». Подпись без лишних слов
/// берётся первой, две разные это уже вопрос, какая из них.
fn by_words(
    hands: &dyn UiHands,
    window: WindowRef,
    said: &str,
    want: Want,
) -> Result<Meant, ActionOutcome> {
    let missing = ActionOutcome::Failed(FailReason::NotFound);
    let all = hands
        .find(window, &UiQuery::new("", None))
        .map_err(|e| fail(&e))?;
    let mut hits: Vec<(usize, UiElement)> = all
        .into_iter()
        .filter(|e| e.enabled && e.name.chars().count() <= LABEL_CHARS)
        .filter_map(|e| {
            let said = without_kind(said, e.role);
            let extra = alfred_fuzzy::says(&said, &e.name)?;
            (extra == 0 || deed_named(&said, &e)).then_some((extra, e))
        })
        .map(|(extra, e)| (extra, learned(hands, window, e)))
        .filter(|(_, e)| want.fits(e))
        .collect();
    if hits.iter().any(|(extra, _)| *extra == 0) {
        hits.retain(|(extra, _)| *extra == 0);
    }
    let Some((_, first)) = hits.pop() else {
        return Err(missing);
    };
    if hits.is_empty() {
        return Ok(Meant::One(Box::new(first)));
    }
    let label = normalize(&first.name);
    if hits.iter().all(|(_, e)| normalize(&e.name) == label) {
        return Ok(Meant::Label(first.name));
    }
    Err(ActionOutcome::Ambiguous {
        candidates: hits.len() + 1,
    })
}

/// Названо ли само дело кнопки, а не только предмет: «заказ» это не «Отменить заказ», а «экспорт» это
/// «Экспорт в PDF». У кнопок и пунктов меню дело стоит первым словом; ссылку или вкладку зовут предметом.
fn deed_named(said: &str, e: &UiElement) -> bool {
    let command = matches!(e.role, UiRole::Button | UiRole::MenuItem | UiRole::CheckBox);
    let first = |w: &&str| w.chars().any(char::is_alphanumeric);
    !command
        || e.name
            .split_whitespace()
            .find(first)
            .is_some_and(|w| alfred_fuzzy::says(w, said).is_some())
}

/// Просьба без названия самого вида: «кнопка поиска» у кнопки это «поиска».
fn without_kind(said: &str, role: UiRole) -> String {
    let kind = crate::screen::role_word(role);
    let left: Vec<&str> = said
        .split_whitespace()
        .filter(|w| !alfred_fuzzy::same_word(&w.to_lowercase(), kind))
        .collect();
    if left.is_empty() {
        said.to_owned()
    } else {
        left.join(" ")
    }
}

/// Успех «уже так»: ничего не нажато, состояние прочитано.
pub(super) fn already<D: Desktop>(desktop: &D, window: WindowRef) -> ActionOutcome {
    match done(desktop, window, Proof::StateRead) {
        ActionOutcome::Done { evidence } => ActionOutcome::AlreadyDone { evidence },
        other => other,
    }
}

/// Отказ с этой причиной.
pub(crate) fn risky() -> ActionOutcome {
    refuse(RISKY_FOUND)
}

/// Отказ, если настоящая подпись элемента опаснее просьбы (см. `found_risk`): тогда хозяин
/// называет кнопку целиком, и защита решает уже по ней. Строки списков, вкладки и ветки не
/// проверяются: это содержимое («Счёт на оплату.pdf»), выбор его ничего не тратит.
pub(crate) fn vet(req: &ActionRequest, el: &UiElement) -> Result<(), ActionOutcome> {
    vet_name(req, el)?;
    // Как `Enter` в окне печати. Хозяин, назвавший кнопку сам, её нажимает.
    print_vet(req, el)
}

/// То же без кнопки «Печать»: о ней спрашивают [`crate::key::vet_print`] прямо перед нажатием.
pub(crate) fn vet_name(req: &ActionRequest, el: &UiElement) -> Result<(), ActionOutcome> {
    let command = matches!(
        el.role,
        UiRole::Button | UiRole::MenuItem | UiRole::Hyperlink | UiRole::CheckBox
    );
    // «Нажми строку» не значит «Удалить строку»: удаление названо только самим хозяином.
    let named = match &req.kind {
        ActionKind::Press { target, .. }
        | ActionKind::Toggle { target, .. }
        | ActionKind::Select { target, .. }
        | ActionKind::Expand { target, .. } => deletes(target.as_str()),
        ActionKind::MenuSelect { path, .. } => deletes(path.as_str()),
        _ => true,
    };
    let link = el.role == UiRole::Hyperlink;
    let risk = if named || link {
        found_risk(&el.name, link)
    } else {
        site_risk(&el.name)
    };
    if command && risk > req.kind.reversibility() {
        return Err(risky());
    }
    Ok(())
}

/// Кнопку «Печать» мозг не нажимает: ни по имени, ни по точке на снимке.
pub(crate) fn print_vet(req: &ActionRequest, el: &UiElement) -> Result<(), ActionOutcome> {
    if el.role == UiRole::Button
        && matches!(req.origin, alfred_domain::Origin::Model { .. })
        && crate::key::prints(&el.name)
    {
        return Err(refuse(crate::key::PRINT_YOURSELF));
    }
    Ok(())
}

pub(super) fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}
