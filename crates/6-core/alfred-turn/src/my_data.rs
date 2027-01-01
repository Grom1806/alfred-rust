//! «Заполни моими данными»: просил ли хозяин сам вписать их на этот сайт.
//!
//! Мозг пишет метку (`set форма = [мои данные]`), значение ставит рука (`alfred-exec`,
//! `screen/page/fill_mine.rs`). Здесь решается одно: можно ли на этом сайте. Просьба о странице, перед
//! которой хозяин сидит, и есть его разрешение, а о сайте, куда Альфред пришёл сам, он отвечает «да»
//! один раз. Короткую просьбу целиком делает код, остальные понимает мозг.

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, ActionRequest, Channel, Origin, ProtectionLevel, Target};
use alfred_exec::{CancelToken, Clock, FormEnd, IntentLog};
use alfred_pocket::{Label, Mine, Part, Piece, Site, Wanted};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};
use crate::reply_world::{form_told, named};
use crate::sign_in::said;

/// Начала слов, которыми просят вписать свои данные или оформить что-то на себя.
const ASKS: &[&str] = &[
    "заполн",
    "впиш",
    "впис",
    "вбей",
    "анкет",
    "заявк",
    "регистр",
    "зарегистр",
    "закаж",
    "заказ",
    "заброн",
    "брониру",
    "доставк",
    "доставь",
];
/// Эти бывают и о другом («введи в поиск», «запиши цену», «оформи текст»): нужно ещё слово о хозяине.
const MAY_ASK: &[&str] = &[
    "введ",
    "внес",
    "занес",
    "подстав",
    "простав",
    "оформ",
    "запиш",
    "запис",
];
const ABOUT_HIM: &[&str] = &["меня", "мне", "нас", "нам"];
/// «Форма» целым словом: «формула» и «формат» не о ней.
const FORMS: &[&str] = &["форма", "формы", "форме", "форму", "формой"];
/// После них просьба значит обратное.
const DENIES: &[&str] = &["не", "без", "кроме"];
/// «Мой», «моего», «своими».
const HIS: &[&str] = &["мой", "моя", "мое", "мои", "мою", "сво"];

const VERBS: &[&str] = &[
    "заполни",
    "заполняй",
    "впиши",
    "вписывай",
    "введи",
    "вставь",
    "подставь",
    "внеси",
    "занеси",
    "вбей",
    "проставь",
    "укажи",
];
/// Слова о форме целиком.
const FORM: &[&str] = &["форму", "анкету", "бланк", "поля", "все"];
const AROUND: &[&str] = &[
    "в",
    "на",
    "сюда",
    "здесь",
    "тут",
    "это",
    "эту",
    "этой",
    "этом",
    "поле",
    "странице",
    "страницу",
    "сайте",
    "сайт",
    "заказа",
    "доставки",
    "регистрации",
    "за",
    "меня",
];

/// Просьба, которую код делает сам.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fill {
    Form,
    One(Mine),
}

/// Что решено о шаге, который ставит данные хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MineStep {
    /// Шаг не об этом, или туда ничего не вписать, и рука скажет почему.
    Other,
    /// Об этом просил сам хозяин.
    Asked,
    /// Не просил: пусть ответит.
    Ask,
}

fn is_his(word: &str) -> bool {
    HIS.iter().any(|h| word.starts_with(h))
}

/// Говорит ли просьба о том, чтобы вписать его данные или оформить что-то на него. Решает только,
/// спросить ли ещё раз: нужны ли данные вообще, понимает мозг.
fn asks_to_fill(task: &str) -> bool {
    let low = task.to_lowercase().replace('ё', "е");
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let about_him = words.iter().any(|w| ABOUT_HIM.contains(w) || is_his(w));
    let mut found = false;
    for (i, word) in words.iter().enumerate() {
        let starts = |all: &[&str]| all.iter().any(|a| word.starts_with(a));
        let named = i > 0 && is_his(words[i - 1]) && !Part::named_in(word).is_empty();
        if !(named || FORMS.contains(word) || starts(ASKS) || about_him && starts(MAY_ASK)) {
            continue;
        }
        if words[i.saturating_sub(2)..i]
            .iter()
            .any(|w| DENIES.contains(w))
        {
            return false;
        }
        found = true;
    }
    found
}

/// Короткая просьба, которую код понимает целиком. Всё сказанное иначе мозг разберёт по смыслу.
fn wish(text: &str) -> Option<Fill> {
    let low = text.to_lowercase().replace('ё', "е");
    let words = said(&low);
    let (verb, rest) = words.split_first()?;
    if !VERBS.contains(verb) {
        return None;
    }
    let form = rest.iter().any(|w| FORM.contains(w));
    let data = |w: &&&str| !FORM.contains(w) && !AROUND.contains(w);
    let data: Vec<&str> = rest.iter().filter(data).copied().collect();
    let about = Part::named_in(&data.join(" "));
    match &data[..] {
        [] => form.then_some(Fill::Form),
        _ if about == Part::ALL => Some(Fill::Form),
        all if !form && all.iter().any(|w| is_his(w)) => Label::mine(&all.join(" ")).map(Fill::One),
        _ => None,
    }
}

/// Сделает ли эту фразу код сам: тогда мозгу её заранее не отправляют.
pub(crate) fn fills(text: &str) -> bool {
    wish(text).is_some()
}

/// «Введи мою почту и нажми далее» разбор фразы понимает буквально. Это просьба поставить данное, а не
/// напечатать два слова.
pub(crate) fn by_label(kind: ActionKind) -> ActionKind {
    let label = |text: &Target| {
        let text = text.as_str();
        let his = text.to_lowercase().replace('ё', "е");
        if !his.split_whitespace().any(is_his) {
            return None;
        }
        if Part::named_in(text) == Part::ALL {
            return Some(Target::new("[мои данные]"));
        }
        Label::mine(text).map(|mine| Target::new(&Label::Mine(mine).to_string()))
    };
    match kind {
        ActionKind::TypeText { text } => ActionKind::TypeText {
            text: label(&text).unwrap_or(text),
        },
        ActionKind::SetValue { app, mut spec } => {
            if let Some(label) = label(&spec.text) {
                spec.text = label;
            }
            ActionKind::SetValue { app, spec }
        }
        kind => kind,
    }
}

/// Метки в тексте, который шаг ставит в поле. `None`: шаг не о данных хозяина.
fn labels(kind: &ActionKind) -> Option<Wanted> {
    let text = match kind {
        ActionKind::TypeText { text } => text,
        ActionKind::SetValue { spec, .. } => &spec.text,
        _ => return None,
    };
    Some(Wanted::of(text.as_str())).filter(|w| matches!(w, Wanted::Form | Wanted::Pieces(_)))
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Мозгу показали экран к началу дела: запомнить, перед каким сайтом хозяин это сказал.
    pub(crate) fn note_page(&mut self, wish: &str) {
        let site = || self.exec.form_site();
        self.smart.asked_at = asks_to_fill(wish).then(site).flatten();
    }

    /// Просил ли хозяин вписать данные на сайте впереди. `read`: он просил только прочитать страницу.
    pub(crate) fn mine_step(&self, req: &ActionRequest, read: bool) -> MineStep {
        if labels(&req.kind).is_none() {
            return MineStep::Other;
        }
        // Мозг писал строку о странице, которую видел, а код и выученный способ о той, что впереди.
        let by_brain = matches!(req.origin, Origin::Model { .. }) && !self.smart.replays();
        let site = if by_brain {
            self.exec.form_site()
        } else {
            self.exec.site_ahead()
        };
        let Some(site) = site else {
            return MineStep::Other;
        };
        if self.exec.may_fill(&site) {
            return MineStep::Asked;
        }
        // Издалека не видно, что открыто: там спрашиваем всегда.
        let himself = matches!(req.origin, Origin::Owner { channel } if channel != Channel::Remote);
        let here = |at: &Site| at.same_home(&site);
        let by_request = !self.remote_task
            && asks_to_fill(self.his_words())
            && (self.smart.asked_at.as_ref().is_some_and(here)
                || alfred_intent::site_named(self.his_words(), site.as_str(), false));
        if himself || by_request {
            self.exec.let_fill(site);
            return MineStep::Asked;
        }
        // Банк, страница без https и пустой карман: «да» здесь ничего не изменит.
        if read || self.exec.form_shut().is_some() {
            return MineStep::Other;
        }
        MineStep::Ask
    }

    /// Сайт, на который шаг просит вписать данные: «да» хозяина будет о нём.
    pub(crate) fn mine_site(&self, kind: &ActionKind) -> Option<Site> {
        labels(kind)?;
        self.exec.site_ahead()
    }

    /// Выученный способ исполняет код, экрана для него не было: сайт, перед которым хозяин сказал
    /// `text`, читается сейчас и только если среди строк есть метки.
    pub(crate) fn note_way(&mut self, text: &str, lines: &[String]) {
        let fills = lines.iter().any(|l| l.contains("[мо"));
        let site = || self.exec.site_ahead();
        self.smart.asked_at = (fills && asks_to_fill(text)).then(site).flatten();
    }

    /// Вопрос о таком шаге. Сайт называем всегда: Альфред мог прийти на него сам.
    pub(crate) fn mine_question(&self, kind: &ActionKind) -> Option<String> {
        let what = match labels(kind)? {
            Wanted::Pieces(all) => named(all.iter().filter_map(|p| match p {
                Piece::Mine(mine) => Some(*mine),
                Piece::Said(_) => None,
            })),
            _ => "ваши данные".to_owned(),
        };
        let site = self.exec.site_ahead()?;
        let site = site.shown().trim_start_matches("www.");
        Some(format!("Вписать {what} на {site}? Скажите «да»."))
    }

    /// Просьба вписать свои данные на странице впереди. `None`: не она, или форму должен понять мозг.
    pub(crate) fn data_command(
        &mut self,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> Option<TurnReply> {
        let fill = wish(input.text).filter(|_| Self::at_the_desk(input))?;
        // Кто просил спрашивать о каждом изменении, услышит вопрос на общем пути.
        if self.policy.level() == ProtectionLevel::Careful {
            return None;
        }
        self.exec.turn_events(true);
        let end = match fill {
            Fill::Form => self.exec.fill_form(None, cancel),
            Fill::One(mine) => self.exec.fill_one(mine, None, cancel),
        };
        self.exec.turn_events(false);
        self.exec.end_task();
        let unknown_form = fill == Fill::Form && matches!(end, FormEnd::NoPage | FormEnd::NoForm);
        if unknown_form || end == FormEnd::NoPocket {
            return None;
        }
        Some(self.told_reply(form_told(&end)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_request_is_told_from_the_rest() {
        for (text, want) in [
            ("Альфред, заполни форму", Some(Fill::Form)),
            ("заполни форму заказа моими данными", Some(Fill::Form)),
            ("впиши сюда мои данные", Some(Fill::Form)),
            ("впиши мою почту", Some(Fill::One(Mine::One(Part::Email)))),
            ("введи моё имя и фамилию", Some(Fill::One(Mine::FullName))),
            ("введи свой адрес в поле", Some(Fill::One(Mine::Address))),
            ("заполни поле", None),
            ("заполни таблицу", None),
            ("введи адрес Анны", None),
            ("введи почту", None),
            ("заполни форму оплаты", None),
            ("впиши мою почту и нажми далее", None),
            ("вставь код", None),
        ] {
            assert_eq!(wish(text), want, "{text}");
        }
    }

    #[test]
    fn a_request_about_his_data_is_not_asked_again() {
        for (text, asks) in [
            ("зарегистрируй меня здесь", true),
            ("Закажи пиццу на вечер", true),
            ("запиши меня к врачу", true),
            ("отправь им мой телефон", true),
            ("помоги с этой формой", true),
            ("не заполняй форму", false),
            ("закажи без моих данных", false),
            ("что на этой странице", false),
            ("оформи доставку домой", true),
            ("вставь формулу", false),
            ("запиши цену в блокнот", false),
            ("введи в поиск кроссовки", false),
            ("найди дешевле", false),
        ] {
            assert_eq!(asks_to_fill(text), asks, "{text}");
        }
    }

    #[test]
    fn his_words_become_a_label_and_the_rest_is_typed_as_said() {
        for (text, want) in [
            ("мою почту", "[моя почта]"),
            ("моё имя и фамилию", "[мои имя и фамилия]"),
            ("мои данные", "[мои данные]"),
            ("почту", "почту"),
            ("мой дом стоит у реки", "мой дом стоит у реки"),
        ] {
            let typed = |t: &str| ActionKind::TypeText {
                text: Target::new(t),
            };
            assert_eq!(by_label(typed(text)), typed(want), "{text}");
        }
    }
}
