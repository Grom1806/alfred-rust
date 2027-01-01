//! Метки вместо данных хозяина: `set форма = [мои данные]`, `set E-Mail = [моя почта]`.
//!
//! Мозг пишет метку, значение ставит карман (`screen/page/fill_mine.rs`), и только на сайте, о котором
//! хозяин попросил в этом деле: это решил слой хода ([`Executor::may_fill`]).

use alfred_desktop::normalize;
use alfred_pocket::{Piece, Wanted};

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, Executor, IntentLog, Proof,
    VALUE, already, cancelled_before, done, logged, prepare, refuse,
};
use crate::services::Detail;
use crate::{FormEnd, Halt};

const STRANGE: &str = "такого данного хозяина нет, есть [мои данные], [моё имя], [моя фамилия], [моя \
    почта], [мой телефон], [мой адрес], [мой индекс], [мой город], [моя страна], [моя дата рождения]";
const NOT_ASKED: &str = "вписать свои данные на этом сайте хозяин не просил, спросите его";
/// Так подсказка мозгу зовёт всю форму.
const FORM: &str = "форма";
const ONE_LINE: &str = "перевод строки рядом с меткой не ставлю";
/// Кончает дело (`hindered.rs`): недопечатанное в поле на новом экране под метку не спрятать.
const BROKEN: &str = "печать в поле оборвалась, проверить его должен хозяин";

/// Вписать данные, если `text` это метка. `place`: программа и поле, без него там, где курсор. `None`:
/// меток нет, это обычный текст.
pub(crate) fn mine_instead<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    place: Option<(Option<&AppId>, &str)>,
    text: &str,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let wanted = Wanted::of(text);
    if wanted == Wanted::Plain {
        return None;
    }
    let on_page = ex.front_browser().is_some();
    let what = match wanted {
        Wanted::Form => None,
        Wanted::Pieces(what) => Some(what),
        // В своём документе хозяин мог сказать и такое.
        Wanted::Strange if on_page => return Some(refuse(STRANGE)),
        Wanted::Strange | Wanted::Plain => return None,
    };
    if !on_page {
        return Some(told(ex, FormEnd::NoPage));
    }
    let Some(site) = ex.fill_allowed() else {
        // Спрашивать хозяина о банке или о странице без https незачем: «да» ничего не изменит.
        let shut = ex.form_shut();
        return Some(shut.map_or_else(|| refuse(NOT_ASKED), |why| told(ex, why)));
    };
    let Some(what) = what else {
        return Some(logged(ex, req, || {
            told(ex, ex.fill_form(Some(&site), cancel))
        }));
    };
    // `Enter` посреди строки отправил бы форму.
    let broken = |p: &Piece| matches!(p, Piece::Said(words) if words.contains(['\n', '\r']));
    if what.iter().any(broken) {
        return Some(refuse(ONE_LINE));
    }
    // «Форма» это не поле: тогда туда, где курсор, или в те поля, которые это просят.
    let place = place.filter(|(_, name)| normalize(name) != FORM);
    let field = match place.map(|(app, name)| prepare(ex, app, name, VALUE, cancel)) {
        Some(Ok((_, _, field))) => Some(field),
        Some(Err(outcome)) => return Some(outcome),
        None => None,
    };
    Some(logged(ex, req, || {
        let end = match (&field, &what[..]) {
            (None, [Piece::Mine(mine)]) => ex.fill_one(*mine, Some(&site), cancel),
            _ => ex.fill_field(field.as_ref(), &what, &site),
        };
        told(ex, end)
    }))
}

fn told<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, end: FormEnd) -> ActionOutcome {
    // Слова хозяину собирает слой хода: и о вписанном, и о том, почему не вышло.
    ex.put_detail(Detail::Form(end.clone()));
    let why = match end {
        FormEnd::Done(form) => {
            let Some(window) = ex.front_browser() else {
                return ActionOutcome::Unknown;
            };
            match (form.stopped, form.put.len(), form.kept) {
                (Some(Halt::Owner), ..) => alfred_desktop::MOUSE_TAKEN,
                (Some(Halt::Said), ..) => "остановлено",
                (Some(Halt::Broken), ..) => BROKEN,
                (None, 0, 0) => "этих данных хозяин о себе не вписал: window show mine",
                (None, 0, _) => return already(&ex.desktop, window),
                (None, ..) if form.doubt.is_empty() => {
                    return done(&ex.desktop, window, Proof::StateRead);
                }
                (None, ..) => return done(&ex.desktop, window, Proof::Typed),
            }
        }
        FormEnd::Cancelled => return cancelled_before(),
        FormEnd::Owner => alfred_desktop::MOUSE_TAKEN,
        FormEnd::Empty => "хозяин о себе ещё ничего не вписал: window show mine",
        FormEnd::NoForm => "поля для данных хозяина здесь не вижу",
        FormEnd::NoPage => "метки данных ставлю только в поля страницы сайта",
        FormEnd::Bank => "это банк, туда данные вписывает только хозяин",
        FormEnd::PrivateWindow => "это частное окно, туда не пишу",
        FormEnd::Unsafe => "у страницы нет https: введённое на ней видно посторонним",
        FormEnd::Moved => "впереди уже другой сайт",
        FormEnd::Message => "в строку переписки данные вписывает хозяин",
        FormEnd::NoFocus => "курсор в поле не встал",
        FormEnd::NoPocket => "данные хозяина не подключены",
    };
    refuse(why)
}
