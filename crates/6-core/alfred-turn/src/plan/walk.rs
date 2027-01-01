//! Круг на сайте: шаг, взгляд на страницу, следующий шаг, ответ на просьбу.
//!
//! Мозг открывает сайт строкой `browse`, видит страницу и идёт дальше (`follow`, `site_search`,
//! `look`), пока не ответит хозяину. Всё, что стоит на странице, чужой текст, поэтому:
//! - открывается только сайт, который назвал хозяин, и только в браузере Альфреда;
//! - с первой увиденной страницы и до конца дела доступны одни шаги по сайту. Они только
//!   переходят по адресам. Всё остальное (нажать, заполнить, файлы, программы, поиск в интернете)
//!   защита отклоняет, как любое действие после чужого текста;
//! - банки, почта и переписка не показываются, даже если их назвали;
//! - вместе со страницей мозгу не уходит ничего с экрана хозяина.

use std::fmt::Write as _;

use alfred_domain::{
    ActionKind, ActionOutcome, FailReason, Origin, PdfOp, SITE_MARK, Target, WalkOp, WebAppOp,
};
use alfred_exec::{
    PageView, PaperText, ScreenBuilt, is_root, paper_cut, private_site as private, readable_address,
};
use alfred_intent::{address_named, bare_host, named_host, same_site, site_named};

use super::rounds::Rounds;
use super::spoken::admits;
use super::{
    ActionRequest, CancelToken, Clock, Desktop, Flow, IntentLog, Run, TurnEngine, TurnEvent,
};
use crate::provenance::{from_owner, own_words};
use crate::reply;

/// Заголовок страницы для мозга, знаков.
const TITLE_CHARS: usize = 160;
/// Подпись ссылки, знаков.
const LINK_CHARS: usize = 90;

/// Страницу показать нельзя или нечем: мозг говорит об этом хозяину.
const CLOSED: &str = "страницу показать нельзя: это личный сайт (банк, почта, переписка)";
const ELSEWHERE: &str = "страницу показать нельзя: сайт увёл на другой адрес";
const LOGIN: &str = "страницу показать нельзя: сайт просит войти, это делает только хозяин";
const NO_PAGE: &str = "страница не прочиталась";

/// Приписка в итогах, когда мозг кончил, ничего не сказав.
const UNANSWERED: &str =
    "not finished: the owner has heard nothing; compare the page with the request, then `say`";

/// Где дело с прочитанным текстом: страницей сайта в браузере Альфреда или документом.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Text {
    /// Такого текста не читали.
    #[default]
    None,
    /// Он перед мозгом вместо окна.
    Here,
    /// Мозг его прочёл, и дело снова идёт в окнах. Чужим этот текст остаётся до конца.
    Before,
}

/// Что известно о круге на сайте в этом деле.
#[derive(Debug, Default)]
pub(super) struct Walk {
    /// Узлы сайтов, которые назвал хозяин и которые уже открыты.
    hosts: Vec<Box<str>>,
    /// Видел ли мозг (или вот-вот увидит) страницу или документ.
    text: Text,
    /// После страницы хозяину что-то сказано.
    answered: bool,
    /// Мозгу уже напомнили ответить.
    reminded: bool,
    /// Взглядов подряд на одну и ту же страницу.
    looks: u8,
    /// Прочитанные документы: мозг видит их, а не страницу.
    papers: Vec<PaperText>,
    /// Сколько документов прочитано за дело и сколько просил мозг сверх предела.
    read: usize,
    unread: usize,
    /// Найденные, но не давшиеся документы. Прочитанный со второго раза отсюда уходит.
    failed: Vec<Box<str>>,
    /// Кругов, которые начались уже со страницы.
    pub(super) rounds: u32,
}

/// Итог прочитанного документа.
pub(crate) const PAPER_BELOW: &str = "done, its text is below";
/// Столько взглядов подряд страницу ещё стоит перечитывать другими словами.
const MAX_LOOKS: u8 = 2;
const SEEN_ENOUGH: &str = "refused: this page was already shown twice; now `say` the answer from it, or say it is not there";

/// Шаг по сайту, если это он.
pub(super) fn step_of(kind: &ActionKind) -> Option<&WalkOp> {
    match kind {
        ActionKind::WebApp { op } => match &**op {
            WebAppOp::Walk(step) => Some(step),
            _ => None,
        },
        _ => None,
    }
}

/// Чужая строка одной строкой и в пределах.
fn line(text: &str, max: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

/// Страница в виде, который получает мозг.
fn render(v: &PageView) -> String {
    let mut s = format!(
        "{SITE_MARK}\nадрес: {}\nзаголовок: {}\nтекст:\n{}",
        line(&v.url, 200),
        line(&v.title, TITLE_CHARS),
        v.text.expose()
    );
    if v.cut {
        s.push_str("\n(показано не всё: `look <слова>` покажет другое место)");
    }
    if !v.links.is_empty() {
        s.push_str("\nссылки (`follow <подпись>`):");
        for l in &v.links {
            let _ = write!(s, "\n- {}", line(l, LINK_CHARS));
        }
    }
    if v.search {
        s.push_str("\nу сайта есть поиск: `site_search <слова>`");
    }
    s
}

impl Rounds {
    /// Перед мозгом страница сайта или документ, а не окно хозяина.
    pub(crate) const fn on_site(&self) -> bool {
        matches!(self.walk.text, Text::Here)
    }

    /// Мозг прочёл в этом деле сайт или документ: чужое в его словах возможно до конца дела.
    pub(crate) const fn read_text(&self) -> bool {
        !matches!(self.walk.text, Text::None)
    }

    /// Документ мозг прочёл, и он остаётся в разговоре: дальше перед мозгом снова окна. 25.12 после
    /// файла он до конца дела видел один этот файл, а страница в Chrome так и не прочиталась.
    pub(super) const fn paper_seen(&mut self) {
        if self.on_site() && self.on_pdf() {
            self.walk.text = Text::Before;
        }
    }

    /// Шаг увёл дело с сайта в окна хозяина.
    pub(super) const fn leave_site(&mut self) {
        if self.on_site() && !self.on_pdf() {
            self.walk.text = Text::Before;
        }
    }

    /// Мозг просит другие места документа, который не поместился целиком, а в окнах ещё ничего не
    /// сделал.
    pub(super) fn back_to_paper(&mut self, about: &str) {
        if !about.is_empty() && self.on_pdf() && !self.acted() && paper_cut(&self.walk.papers) {
            self.walk.text = Text::Here;
        }
    }

    fn known(&self, host: &str) -> bool {
        self.walk.hosts.iter().any(|h| same_site(host, h))
    }

    /// Вместо страницы сайта перед мозгом документ.
    pub(crate) const fn on_pdf(&self) -> bool {
        !self.walk.papers.is_empty()
    }

    /// Документ сверх предела дела. Истина: он такой первый.
    pub(super) const fn leave_unread(&mut self) -> bool {
        self.walk.unread += 1;
        self.walk.unread == 1
    }

    /// Прочитано и просили всего, если до части документов дело не дошло.
    pub(crate) const fn unread(&self) -> Option<(usize, usize)> {
        let Walk { read, unread, .. } = self.walk;
        if unread == 0 {
            None
        } else {
            Some((read, read + unread))
        }
    }

    /// Чем кончилось чтение документа. Ненайденное имя не в счёт: чаще это мозг ошибся буквой.
    pub(super) fn paper_tried(&mut self, kind: &ActionKind, outcome: &ActionOutcome) {
        let ActionKind::Pdf { op } = kind else { return };
        let PdfOp::Read { file } = &**op else { return };
        let named = file.as_str().trim();
        let name = named.rsplit(['\\', '/']).next().unwrap_or(named);
        let failed = &mut self.walk.failed;
        failed.retain(|f| !f.eq_ignore_ascii_case(name));
        let broken = matches!(outcome, ActionOutcome::Failed(why)
            if !matches!(why, FailReason::NotFound | FailReason::WaitingForOwner));
        if broken && !PdfOp::here(file) {
            failed.push(name.into());
        }
    }

    /// Не прочитанные файлы, о которых в этих словах ничего нет.
    pub(super) fn hushed(&self, told: &str) -> Vec<&str> {
        let told = told.to_lowercase();
        if told.contains("не прочит") || admits(&told) && told.contains("прочит") {
            return Vec::new();
        }
        let names = self.walk.failed.iter().map(|f| &**f);
        names
            .filter(|f| !told.contains(&f.to_lowercase()))
            .collect()
    }

    /// Почему после прочитанного нельзя ничего другого.
    pub(super) const fn read_only(&self) -> &'static str {
        if self.on_pdf() {
            reply::PDF_READ_ONLY
        } else {
            reply::SITE_READ_ONLY
        }
    }

    /// Что сказать, когда читать дальше нет смысла.
    pub(super) const fn too_long(&self) -> &'static str {
        if self.on_pdf() {
            reply::PDF_TOO_LONG
        } else {
            reply::SITE_TOO_LONG
        }
    }

    /// Мозг хочет ещё раз взглянуть на ту же страницу. Третий взгляд подряд нового не даёт.
    pub(super) fn look_at_page(&mut self) {
        self.walk.looks = self.walk.looks.saturating_add(1);
        if self.walk.looks > MAX_LOOKS {
            self.note("look", SEEN_ENOUGH);
        }
    }

    /// Страницу перечитывают впустую и после предупреждения.
    pub(super) const fn stuck_on_page(&self) -> bool {
        self.walk.looks > MAX_LOOKS + 1
    }

    /// Дело на сайте кончилось молча: один раз возвращаем мозг к просьбе.
    pub(super) fn remind_to_answer(&mut self) -> bool {
        let again =
            self.read_text() && !self.walk.answered && !self.walk.reminded && !self.is_last();
        if again {
            self.walk.reminded = true;
            self.note("done", UNANSWERED);
        }
        again
    }

    pub(super) const fn answered(&mut self) {
        self.walk.answered = self.read_text();
    }
}

impl Run<'_> {
    pub(super) fn on_site(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.on_site())
    }

    /// Мозг прочёл в этом деле сайт или документ.
    pub(super) fn read_text(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.read_text())
    }

    /// Документ есть чем показать и без окна: дело с ним идёт, даже если хозяин занял экран.
    pub(super) fn shows_apart(&self) -> bool {
        let shows = |r: &Rounds| r.on_site() || r.on_pdf();
        self.rounds.as_ref().is_some_and(|r| shows(r))
    }

    /// Дело на сайте кончил сам мозг: не обрыв, не вопрос и не последний круг.
    fn walked_to_the_end(&self, cancel: &CancelToken) -> bool {
        self.finished
            && !self.more
            && self.pending.is_none()
            && !cancel.is_cancelled()
            && self
                .rounds
                .as_ref()
                .is_some_and(|r| r.on_site() && !r.is_last())
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Разрешён ли шаг по сайту словами хозяина. Пока страниц не видели, сайт можно назвать и
    /// без зоны («shopify»); потом только так, как его назвал сам хозяин.
    pub(super) fn walk_allowed(&self, step: &WalkOp, run: &Run<'_>) -> bool {
        let foreign = run.origin == Origin::Model { foreign_seen: true };
        // Чужой текст видели, но не в круге на сайте (план без кругов, `read`): правило общее.
        if foreign && !run.read_text() {
            return false;
        }
        match step {
            WalkOp::Open(url) => {
                let host = bare_host(url.as_str());
                !private(url.as_str(), "")
                    && self.open_address(url.as_str(), run)
                    && (site_named(self.his_words(), url.as_str(), !foreign)
                        || run.rounds.as_ref().is_some_and(|r| r.known(&host)))
            }
            // Без открытого в этом деле сайта идти неоткуда: вкладка могла остаться от другого.
            // И прямо перед шагом вкладка должна стоять на названном, не личном сайте.
            WalkOp::Follow(_) | WalkOp::Search(_) => {
                run.read_text()
                    && self.exec.page_at().is_some_and(|p| {
                        !p.login
                            && !private(&p.url, &p.title)
                            && run
                                .rounds
                                .as_ref()
                                .is_some_and(|r| r.known(&bare_host(&p.url)))
                    })
            }
        }
    }

    /// Можно ли открыть этот адрес названного сайта. Адрес из уст хозяина можно; иначе он должен
    /// только читать, а после страницы это лишь начало сайта: путь мозг мог взять со страницы.
    fn open_address(&self, url: &str, run: &Run<'_>) -> bool {
        address_named(self.his_words(), url)
            || (readable_address(url) && (!run.read_text() || is_root(url)))
    }

    /// Первый шаг: сайт назвал хозяин, а путь на нём мозг придумал сам или в пути слово с экрана
    /// («найди на хабре про раст»: `hub/rust`, а в окне впереди открыт `main.rs`). Открываем
    /// начало сайта: такой адрес не открывается никогда, а дело не бросаем.
    pub(super) fn start_of_site(&self, kind: ActionKind, run: &Run<'_>) -> ActionKind {
        // Вопрос поисковику уходит без слов с экрана, которых хозяин не говорил.
        if let ActionKind::WebApp { op } = &kind
            && let WebAppOp::Lookup(words) = &**op
        {
            let own = own_words(words.as_str(), self.his_words(), self.smart.foreign());
            if !own.is_empty() {
                return ActionKind::WebApp {
                    op: Box::new(WebAppOp::Lookup(Target::new(&own))),
                };
            }
        }
        let Some(WalkOp::Open(url)) = step_of(&kind) else {
            return kind;
        };
        let url = url.as_str();
        let invented = !run.read_text()
            && run.origin != Origin::Model { foreign_seen: true }
            && (!self.open_address(url, run)
                || !from_owner(&kind, self.his_words(), self.smart.foreign()));
        // Узел берётся из слов хозяина: в поддомен слово с экрана тоже могло попасть.
        let named = named_host(self.his_words(), url, true).filter(|_| invented);
        let Some(host) = named else {
            return kind;
        };
        let root = Target::new(&format!("https://{host}/"));
        ActionKind::WebApp {
            op: Box::new(WebAppOp::Walk(WalkOp::Open(root))),
        }
    }

    /// Сайт тот, а адрес нельзя: мозгу говорим, как идти дальше, дело не бросаем.
    pub(super) fn walk_redirected(&self, step: &WalkOp, text: &str, run: &mut Run<'_>) -> bool {
        let early = !run.read_text() && run.origin != Origin::Model { foreign_seen: true };
        let hint = match step {
            // Сайт выбрал мозг, а не хозяин: ответ ищем в выдаче поиска.
            WalkOp::Open(url)
                if early
                    && !private(url.as_str(), "")
                    && !site_named(self.his_words(), url.as_str(), true) =>
            {
                Some("refused: the owner did not name this site; use `lookup <words>`")
            }
            // «Проверь входящие»: читать почту, переписку и банк отсюда нельзя, а показать их хозяину
            // можно, и просил он об этом.
            WalkOp::Open(url) if early && private(url.as_str(), "") => Some(
                "refused: mail, chats, banks and accounts are not read this way; if he wants to see it, \
                 open it in his browser: `site <address>`",
            ),
            WalkOp::Open(_) => None,
            // Сайт в этом деле ещё не открыт: подсказываем, с чего начать.
            WalkOp::Follow(_) | WalkOp::Search(_) if early => {
                Some("refused: first `browse` the site the owner named")
            }
            _ => return false,
        };
        if let Some(hint) = hint {
            let next = run.rounds.as_mut().filter(|r| !r.is_last());
            let redirected = next.is_some();
            if let Some(r) = next {
                r.note(text, hint);
                run.more = true;
            }
            return redirected;
        }
        let WalkOp::Open(url) = step else {
            return false;
        };
        let known = !private(url.as_str(), "")
            && !self.open_address(url.as_str(), run)
            && run.rounds.as_ref().is_some_and(|r| {
                r.read_text() && !r.is_last() && r.known(&bare_host(url.as_str()))
            });
        if let (true, Some(r)) = (known, run.rounds.as_mut()) {
            r.note(text, "refused: use `follow` or `site_search` on this site");
            run.more = true;
        }
        known
    }

    /// Итог шага по сайту. Удался: мозг смотрит на страницу следующим кругом. Не удался: если
    /// страницу уже видели, мозг ищет другой путь; иначе хозяин слышит обычный ответ.
    pub(super) fn after_walk(
        &self,
        step: &WalkOp,
        text: &str,
        outcome: &ActionOutcome,
        run: &mut Run<'_>,
    ) -> bool {
        let Some(r) = run.rounds.as_mut() else {
            return false;
        };
        let went = outcome.is_success();
        if went {
            r.walk.looks = 0;
            r.walk.papers.clear();
        }
        if let (true, WalkOp::Open(url)) = (went, step) {
            let host = bare_host(url.as_str());
            if !r.known(&host) {
                r.walk.hosts.push(host.into());
            }
        }
        let was = r.read_text();
        if went {
            r.walk.text = Text::Here;
        }
        r.walk.answered &= !went;
        r.note(
            text,
            match outcome {
                o if o.is_success() => "done, the page is below",
                ActionOutcome::Failed(FailReason::NotFound) => "failed: not found on the page",
                ActionOutcome::Ambiguous { .. } => "failed: several match, be more exact",
                _ => "failed: it leaves the site, changes something or did not open",
            },
        );
        self.checkpoint_progress(r);
        if !(went || was) || matches!(outcome, ActionOutcome::Cancelled { .. }) {
            return false;
        }
        if went {
            run.origin = Origin::Model { foreign_seen: true };
        }
        if run.rounds.as_ref().is_some_and(|r| r.is_last()) {
            run.say(reply::SITE_TOO_LONG);
        } else {
            run.more = true;
        }
        true
    }

    /// Дошли, куда просили: в следующий раз без мозга.
    pub(super) fn keep_walked(&mut self, cancel: &CancelToken, run: &mut Run<'_>) {
        if run.walked_to_the_end(cancel)
            && let Some(noted) = self.note_walk()
        {
            run.say(&noted);
        }
    }

    /// Страница названного сайта для следующего круга, и ничего с экрана хозяина.
    pub(crate) fn site_context(&self, wish: &str, rounds: &Rounds) -> ScreenBuilt {
        let started = std::time::Instant::now();
        let about = match rounds.about() {
            "" => wish,
            words => words,
        };
        if rounds.on_pdf() {
            return ScreenBuilt {
                full: self.exec.show_papers(&rounds.walk.papers, about, true),
                redacted: "документ прочитан, но этому мозгу его показать нельзя: скажи хозяину, \
что без подписки ответить о документе не можешь\n"
                    .to_owned(),
                app: None,
                elements: 0,
                took: started.elapsed(),
                image: None,
            };
        }
        let full = match self.exec.page_view(about) {
            Some(v) if private(&v.url, &v.title) => CLOSED.to_owned(),
            // Вкладка могла уйти на другой сайт сама (переадресация) или её занял хозяин.
            Some(v) if !rounds.known(&bare_host(&v.url)) => ELSEWHERE.to_owned(),
            Some(v) if v.login => LOGIN.to_owned(),
            Some(v) => render(&v),
            None => NO_PAGE.to_owned(),
        };
        ScreenBuilt {
            full,
            redacted: "страница сайта открыта, показать её этому мозгу нельзя\n".to_owned(),
            app: None,
            elements: 0,
            took: started.elapsed(),
            image: None,
        }
    }
}

/// Документ прочитан: следующим кругом мозг видит его текст и отвечает. Остаток ответа писался
/// вслепую: из него исполняется только чтение других документов.
pub(super) fn paper_read(
    text: PaperText,
    req: &ActionRequest,
    line: &str,
    outcome: ActionOutcome,
    run: &mut Run<'_>,
) -> Flow {
    run.events.push(TurnEvent::Outcome {
        action: req.id,
        outcome,
    });
    run.before_text.get_or_insert(run.origin);
    run.origin = Origin::Model { foreign_seen: true };
    let Some(r) = run.rounds.as_mut().filter(|r| !r.is_last()) else {
        run.say(reply::PDF_NO_ANSWER);
        return run.stop();
    };
    r.walk.looks = 0;
    r.walk.text = Text::Here;
    r.walk.answered = false;
    r.answers.reads();
    r.walk.papers.push(text);
    r.walk.read += 1;
    r.note(line, PAPER_BELOW);
    run.more = true;
    Flow::Go
}
