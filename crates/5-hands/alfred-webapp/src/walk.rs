//! Хождение по сайту глазами: что видно на странице, куда ведут её ссылки, поиск самого сайта.
//!
//! Здесь только чтение. Шаг это переход по адресу этого же сайта, а не нажатие: обработчики
//! страницы не срабатывают, формы не отправляются. Адреса, в которых есть слово действия (выход,
//! удаление, корзина, одноразовый ключ), мозгу не показываются и не открываются.

use alfred_domain::{Reversibility, command_risk};
use alfred_web::{Browser, TabId, WebError, readable_address, readable_label};
use serde::Deserialize;

use crate::guard::origin_of;

/// Сколько знаков страницы читаем, чтобы выбрать нужное.
const READ_CHARS: usize = 30_000;
/// Сколько знаков текста показываем мозгу.
const TEXT_CHARS: usize = 2_800;
/// Сколько ссылок показываем мозгу.
const LINKS: usize = 40;
/// Соседних строк вокруг найденной.
const AROUND: usize = 2;
/// Короче этого слово просьбы ничего не отбирает.
const MIN_WORD: usize = 4;
/// Столько первых букв узнают слово в другой форме.
const STEM: usize = 5;

/// Подпись не длиннее этого проверяется как название кнопки.
const LABEL_WORDS: usize = 4;

/// Страница для мозга. Всё чужое.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// Адрес, на котором страница стоит сейчас (после переадресаций).
    pub url: String,
    /// Заголовок.
    pub title: String,
    /// Нужные строки текста.
    pub text: String,
    /// Страница показана не вся.
    pub cut: bool,
    /// Подписи ссылок, по которым можно пойти.
    pub links: Vec<String>,
    /// Есть своя строка поиска.
    pub search: bool,
    /// Страница просит войти.
    pub login: bool,
}

/// Где вкладка стоит сейчас. Всё чужое.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Here {
    /// Адрес.
    pub url: String,
    /// Заголовок.
    pub title: String,
    /// Страница просит войти: видно поле пароля, а другого текста почти нет.
    pub login: bool,
}

const HERE: &str = r"JSON.stringify({url:location.href,title:document.title||'',
login:[...document.querySelectorAll('input[type=password]')].some(e=>e.getClientRects().length>0)
 &&((document.body&&document.body.innerText)||'').length<1500})";

/// Где вкладка стоит сейчас.
///
/// # Errors
/// Браузер не ответил.
pub fn here<B: Browser + ?Sized>(b: &mut B, tab: &TabId) -> Result<Here, WebError> {
    let raw = b.eval(tab.as_str(), HERE)?;
    serde_json::from_str(&raw).map_err(|_| WebError::Protocol("адрес страницы"))
}

#[derive(Debug, Deserialize)]
struct Raw {
    url: String,
    links: Vec<Link>,
    /// Адрес, куда форма поиска отправила бы слово `@Q@`.
    find: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Link {
    t: String,
    h: String,
}

/// Метка слова в адресе поиска: на её место Rust ставит закодированный запрос.
const QUERY_SLOT: &str = "alfredqueryslot";

/// Видимые ссылки по порядку и адрес поиска. Форма поиска только `GET` с одним полем для слов.
const LOOK: &str = r"(()=>{
const vis=e=>{const r=e.getClientRects();return r.length>0&&getComputedStyle(e).visibility!=='hidden';};
const lab=a=>(a.innerText||a.getAttribute('aria-label')||a.title||'').replace(/\s+/g,' ').trim().slice(0,90);
const links=[];
for(const a of document.querySelectorAll('a[href]')){
 if(links.length>=600)break;
 if(a.hasAttribute('download')||a.getAttribute('role')==='button'||!vis(a))continue;
 const r=(a.getAttribute('href')||'').trim();if(!r||r[0]==='#')continue;
 const t=lab(a);if(t)links.push({t,h:a.href});
}
let find=null;
for(const f of document.querySelectorAll('form')){
 if((f.getAttribute('method')||'get').toLowerCase()!=='get')continue;
 const q=[...f.elements].filter(e=>e.tagName==='INPUT'&&(e.type==='search'||e.type==='text')&&e.name);
 if(q.length!==1||f.querySelector('input[type=password],input[type=file],input[type=email],textarea'))continue;
 const n=q[0].name.toLowerCase();
 if(!(q[0].type==='search'||f.getAttribute('role')==='search'||/^(q|s|search|query|text|keywords?|find)$/.test(n)))continue;
 try{const u=new URL(f.getAttribute('action')||location.pathname,location.href);u.search='';u.hash='';u.searchParams.set(q[0].name,'@Q@');find=u.href;}catch(_){}
 if(find)break;
}
return JSON.stringify({url:location.href,links,find});
})()";

fn look<B: Browser + ?Sized>(b: &mut B, tab: &TabId) -> Result<Raw, WebError> {
    let raw = b.eval(tab.as_str(), &LOOK.replace("@Q@", QUERY_SLOT))?;
    serde_json::from_str(&raw).map_err(|_| WebError::Protocol("ссылки страницы"))
}

fn same_origin(a: &str, b: &str) -> bool {
    matches!((origin_of(&a.to_lowercase()), origin_of(&b.to_lowercase())), (Some(a), Some(b)) if a == b)
}

/// Можно ли перейти: тот же источник, и сам адрес только читает.
fn walkable(href: &str, page: &str) -> bool {
    same_origin(href, page) && readable_address(href)
}

/// То же для ссылки: ещё и подпись не обещает действия.
fn harmless(l: &Link, page: &str) -> bool {
    let low = l.t.to_lowercase();
    // Название раздела, а не команда.
    let named = ["оплата", "оплаты", "оплате", "payments", "payment"]
        .iter()
        .fold(low, |s, w| s.replace(w, " "));
    // У длинной подписи («Удалить мой аккаунт навсегда сейчас») действие называет первое слово.
    let checked = if l.t.split_whitespace().count() > LABEL_WORDS {
        named.split_whitespace().next().unwrap_or("")
    } else {
        &named
    };
    walkable(&l.h, page)
        && readable_label(&l.t)
        && command_risk(checked) == Reversibility::Reversible
}

/// Можно ли искать этой формой: имя поля решает сайт, а слова в нём хозяина.
fn searchable(find: &str, page: &str) -> bool {
    let (path, query) = find.split_once('?').unwrap_or((find, ""));
    walkable(path, page) && query.split('=').next().is_some_and(readable_label)
}

fn stems(words: &str) -> Vec<String> {
    words
        .to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= MIN_WORD || w.chars().any(|c| c.is_ascii_digit()))
        .map(|w| w.chars().take(STEM).collect())
        .collect()
}

fn score(line: &str, stems: &[String]) -> usize {
    let low = line.to_lowercase().replace('ё', "е");
    stems.iter().filter(|s| low.contains(s.as_str())).count()
}

/// Строки страницы в пределах бюджета: сначала те, где больше слов просьбы, с соседями; порядок
/// страницы сохраняется. Слов нет, значит начало страницы. Второе: показано не всё.
fn pick_text(text: &str, about: &str) -> (String, bool) {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let stems = stems(about);
    let mut ranked: Vec<(usize, usize)> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| (score(l, &stems), i))
        .filter(|(s, _)| *s > 0)
        .collect();
    ranked.sort_by_key(|(s, i)| (std::cmp::Reverse(*s), *i));
    let near = ranked
        .into_iter()
        .flat_map(|(_, i)| i.saturating_sub(AROUND)..=i + AROUND);
    let mut keep = std::collections::BTreeSet::new();
    let mut room = TEXT_CHARS;
    for i in near.chain(0..lines.len()) {
        let Some(line) = lines.get(i) else { continue };
        let n = line.chars().count().min(TEXT_CHARS / 2) + 1;
        if keep.contains(&i) {
            continue;
        }
        if n > room {
            break;
        }
        room -= n;
        keep.insert(i);
    }
    let mut out = String::new();
    let mut last = None;
    for i in &keep {
        if last.is_some_and(|l| i - l > 1) {
            out.push_str("…\n");
        }
        out.extend(lines[*i].chars().take(TEXT_CHARS / 2));
        out.push('\n');
        last = Some(*i);
    }
    (out, keep.len() < lines.len())
}

/// Подписи ссылок для мозга: сначала со словами просьбы, дальше по порядку страницы.
fn pick_links(links: &[Link], page: &str, about: &str) -> Vec<String> {
    let stems = stems(about);
    let mut seen = std::collections::HashSet::new();
    let mut good: Vec<(usize, &str)> = links
        .iter()
        .filter(|l| harmless(l, page) && seen.insert(l.t.to_lowercase()))
        .map(|l| (score(&l.t, &stems), l.t.as_str()))
        .collect();
    good.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    good.into_iter()
        .take(LINKS)
        .map(|(_, t)| t.to_owned())
        .collect()
}

/// Что видно на странице вкладки; `about` это слова, которые ищем.
///
/// # Errors
/// Браузер не ответил, или страница сменилась посреди чтения.
pub fn view<B: Browser + ?Sized>(b: &mut B, tab: &TabId, about: &str) -> Result<View, WebError> {
    let page = b.read_page(READ_CHARS)?;
    let raw = look(b, tab)?;
    let bare = |u: &str| u.split('#').next().unwrap_or(u).to_owned();
    if bare(&raw.url) != bare(page.url.expose()) {
        return Err(WebError::NavigationFailed);
    }
    let login = here(b, tab)?.login;
    let (text, cut) = pick_text(page.text.expose(), about);
    Ok(View {
        links: pick_links(&raw.links, &raw.url, about),
        search: raw.find.as_deref().is_some_and(|f| searchable(f, &raw.url)),
        login,
        title: page.title.expose().to_owned(),
        url: raw.url,
        text,
        cut,
    })
}

/// Единственный адрес ссылки с такой подписью: сначала точная подпись, затем часть.
fn address<'a>(links: &'a [Link], page: &str, label: &str) -> Result<&'a str, WebError> {
    let want = label.trim().to_lowercase();
    if want.is_empty() {
        return Err(WebError::ElementNotFound);
    }
    for exact in [true, false] {
        let mut found: Vec<&Link> = links
            .iter()
            .filter(|l| {
                let t = l.t.to_lowercase();
                if exact { t == want } else { t.contains(&want) }
            })
            .collect();
        found.sort_by(|a, b| a.h.cmp(&b.h));
        found.dedup_by(|a, b| a.h == b.h);
        match found.as_slice() {
            [] => {}
            [one] if harmless(one, page) => return Ok(&one.h),
            [_] => {
                return Err(WebError::Refused(
                    "эта ссылка уводит с сайта или что-то меняет",
                ));
            }
            many => return Err(WebError::Ambiguous(many.len())),
        }
    }
    Err(WebError::ElementNotFound)
}

/// Прочитать ссылки, только если вкладка всё ещё на том сайте, который проверили.
fn look_from<B: Browser + ?Sized>(b: &mut B, tab: &TabId, from: &str) -> Result<Raw, WebError> {
    let raw = look(b, tab)?;
    if same_origin(&raw.url, from) {
        Ok(raw)
    } else {
        Err(WebError::Refused("вкладка ушла на другой сайт"))
    }
}

/// Перейти по ссылке страницы с такой подписью. `from`: адрес из [`here`], который проверили.
///
/// # Errors
/// Ссылки нет, подходят несколько, ссылка ведёт на другой сайт, к файлу или к действию.
pub fn follow<B: Browser + ?Sized>(
    b: &mut B,
    tab: &TabId,
    from: &str,
    label: &str,
) -> Result<(), WebError> {
    let raw = look_from(b, tab, from)?;
    let href = address(&raw.links, &raw.url, label)?.to_owned();
    b.open(&href).map(drop)
}

/// Поискать слова строкой поиска самого сайта. `from` как у [`follow`].
///
/// # Errors
/// [`WebError::ElementNotFound`], если простой строки поиска на странице нет.
pub fn search<B: Browser + ?Sized>(
    b: &mut B,
    tab: &TabId,
    from: &str,
    words: &str,
) -> Result<(), WebError> {
    let raw = look_from(b, tab, from)?;
    let find = raw
        .find
        .filter(|f| searchable(f, &raw.url))
        .ok_or(WebError::ElementNotFound)?;
    b.open(&find.replace(QUERY_SLOT, &encoded(words.trim())))
        .map(drop)
}

/// Слова в виде значения параметра адреса.
fn encoded(words: &str) -> String {
    use std::fmt::Write as _;
    words.bytes().fold(String::new(), |mut out, c| {
        match c {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(c.into()),
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{c:02X}");
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://shop.example/catalog";

    fn link(t: &str, h: &str) -> Link {
        Link {
            t: t.into(),
            h: h.into(),
        }
    }

    #[test]
    fn only_plain_pages_of_the_same_site_are_walkable() {
        for ok in ["https://shop.example/", "https://shop.example/wiki/Denmark"] {
            assert!(walkable(ok, PAGE), "{ok}");
        }
        for bad in [
            "https://other.example/",
            "https://shop.example.evil/",
            "http://shop.example/",
            "javascript:alert(1)",
            "https://shop.example/logout",
        ] {
            assert!(!walkable(bad, PAGE), "{bad}");
        }
    }

    #[test]
    fn a_link_is_followed_by_its_only_address() {
        let links = [
            link("Лампы", "https://shop.example/lamps"),
            link("Лампы и свет", "https://shop.example/light"),
            link("Каталог", "https://shop.example/a"),
            link("Каталог", "https://shop.example/b"),
            link("Выйти", "https://shop.example/logout"),
            link("Удалить всё", "https://shop.example/a5"),
            link("Доставка и оплата", "https://shop.example/delivery"),
        ];
        assert_eq!(
            address(&links, PAGE, "лампы").ok(),
            Some("https://shop.example/lamps")
        );
        assert!(matches!(
            address(&links, PAGE, "Каталог"),
            Err(WebError::Ambiguous(2))
        ));
        assert!(matches!(
            address(&links, PAGE, "Выйти"),
            Err(WebError::Refused(_))
        ));
        // Адрес безобидный, а подпись обещает действие.
        assert!(matches!(
            address(&links, PAGE, "Удалить всё"),
            Err(WebError::Refused(_))
        ));
        let long = |t| harmless(&link(t, "https://shop.example/a6"), PAGE);
        assert!(!long("Удалить мой аккаунт навсегда сейчас"));
        assert!(long("Как удалить пятно с белой лампы"));
        assert!(address(&links, PAGE, "Доставка и оплата").is_ok());
        assert!(searchable("https://shop.example/find?w=1", PAGE));
        assert!(!searchable("https://shop.example/x?delete=1", PAGE));
        assert_eq!(pick_links(&links, PAGE, "свет")[0], "Лампы и свет");
        assert!(!pick_links(&links, PAGE, "").contains(&"Выйти".to_owned()));
    }

    #[test]
    fn long_page_shows_the_lines_the_owner_asked_about() {
        use std::fmt::Write as _;
        let mut page = String::new();
        for i in 0..900 {
            let _ = writeln!(page, "строка номер {i}");
        }
        page.push_str("Доставка\nпо городу 300 рублей\n");
        let (text, cut) = pick_text(&page, "сколько стоит доставка");
        assert!(cut);
        assert!(text.contains("300 рублей"), "{text}");
        assert!(text.chars().count() <= TEXT_CHARS + 100);
    }
}
