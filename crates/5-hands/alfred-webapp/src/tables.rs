//! Таблицы админки: найти строку, отсортировать по столбцу, открыть строку.
//!
//! Текст ячеек чужой и может нести личное (клиенты, заказы): наружу из страницы выходят только
//! число совпавших строк, подписи и адреса ссылок строки и хеш порядка строк; сами ячейки
//! сравниваются на месте скриптом. Открыть строку можно, только если подошла ровно одна, и только
//! настоящей ссылкой `<a href>` на тот же сайт без слов действия в подписи и адресе: кнопки не
//! нажимаются никогда («Завершить», «Оплачен», «Отклонить» — это кнопки). Строка перед нажатием
//! ищется заново и сверяется по словам, единственности, подписи и адресу.

use alfred_web::{Browser, TabId, WebError};
use serde::Deserialize;

use crate::explore::AVOID;
use crate::vocab::safe_to_probe;

/// Настоящая ссылка `<a href>` в строке.
#[derive(Debug, Clone, Deserialize)]
pub struct RowLink {
    /// Номер среди ссылок строки.
    pub i: u32,
    /// Подпись.
    #[serde(default)]
    pub t: Box<str>,
    /// Полный адрес ссылки.
    #[serde(default)]
    pub h: Box<str>,
    /// Адрес как написан в странице («#», пусто, `javascript:`).
    #[serde(default)]
    pub r: Box<str>,
}

/// Подошедшая строка.
#[derive(Debug, Clone, Deserialize)]
pub struct Hit {
    /// Номер строки в таблице.
    pub row: u32,
    /// Ссылки строки.
    #[serde(default)]
    pub links: Vec<RowLink>,
}

/// Итог поиска по таблице.
#[derive(Debug, Clone, Deserialize)]
pub struct Rows {
    /// Строк в таблице.
    pub total: u32,
    /// Источник страницы (`схема://хост:порт`).
    #[serde(default)]
    pub origin: Box<str>,
    /// Сколько строк подошло.
    pub n: u32,
    /// Первые подошедшие (не больше шести).
    #[serde(default)]
    pub hits: Vec<Hit>,
}

/// Общая часть скриптов: главная таблица страницы (с наибольшим числом строк), её строки, поиск
/// по словам (числа только целым словом) и ссылки строки (только настоящие `<a href>`).
const COMMON: &str = r"const vis=e=>e.getClientRects().length>0;
const tbs=[...document.querySelectorAll('table,[role=grid],[role=table]')].filter(vis);
let rs=[],tb0=null;for(const tb of tbs){const r=[...tb.querySelectorAll('tbody tr,[role=row]')].filter(r=>r.querySelector('td,[role=cell],[role=gridcell]'));if(r.length>rs.length){rs=r;tb0=tb;}}
const norm=s=>(s||'').toLowerCase().replace(/\s+/g,' ');
const W=@W@;
const match=r=>{const tx=norm(r.innerText);const tk=tx.split(/[^\p{L}\p{N}]+/u).filter(Boolean);return W.length>0&&W.every(w=>/^\d+$/.test(w)?tk.includes(w):tx.includes(w));};
const label=a=>(a.innerText||a.getAttribute('aria-label')||'').trim().slice(0,60);
const links=r=>[...r.querySelectorAll('a[href]')].slice(0,8).map((a,j)=>({i:j,t:label(a),h:a.href,r:a.getAttribute('href')||''}));
const hash=s=>{let x=5381;for(const c of s)x=((x<<5)+x+c.charCodeAt(0))|0;return x;};
const sig=()=>hash(rs.slice(0,3000).map(r=>norm(r.innerText)).join('|'));
";

fn words_json(words: &str) -> String {
    let list: Vec<String> = words
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

fn js(tail: &str, words: &str) -> String {
    format!("(()=>{{{COMMON}{tail}}})()").replace("@W@", &words_json(words))
}

/// Найти строки, где есть все слова (числа целым словом).
///
/// # Errors
/// Браузер не ответил или ответ не разобран.
pub fn find_rows<B: Browser + ?Sized>(
    b: &mut B,
    tab: &TabId,
    words: &str,
) -> Result<Rows, WebError> {
    let script = js(
        "const hits=[];let n=0;rs.forEach((r,i)=>{if(match(r)){n++;if(hits.length<6)hits.push({row:i,links:links(r)});}});\
return JSON.stringify({total:rs.length,origin:location.origin,n,hits});",
        words,
    );
    let raw = b.eval(tab.as_str(), &script)?;
    serde_json::from_str(&raw).map_err(|_| WebError::Protocol("таблица не разобрана"))
}

/// Слова действия: в подписи и в адресе ссылки строки их быть не должно.
const ACT: &[&str] = &[
    "complete",
    "paid",
    "ship",
    "cancel",
    "archive",
    "reject",
    "refund",
    "resend",
    "approve",
    "spam",
    "mark",
    "confirm",
    "publish",
    "send",
    "pay",
    "delete",
    "remove",
    "trash",
    "logout",
    "activate",
    "disable",
    "revoke",
    "export",
    "download",
    "nonce",
    "token",
    "do=",
    "action=",
    "action/",
    "завер",
    "выполн",
    "оплач",
    "отклон",
    "отмен",
    "архив",
    "спам",
    "отправ",
    "подтверд",
    "удал",
    "актив",
];
/// Файлы по адресу не открываются.
const FILES: &[&str] = &[
    ".pdf", ".zip", ".csv", ".xls", ".xlsx", ".doc", ".docx", ".exe", ".msi", ".png", ".jpg",
];

/// Безобидная ссылка строки: http(s), тот же источник, настоящий адрес, без слов действия в
/// подписи и в пути, без файла.
fn openable(l: &RowLink, origin: &str) -> bool {
    let h = l.h.to_lowercase();
    let raw = l.r.trim();
    let same = origin_of(&h).is_some_and(|o| origin_of(origin).is_some_and(|p| p == o));
    let label = l.t.to_lowercase();
    // Слова действия ищем в пути и запросе, не в имени сайта (`shipping.example`); «action=edit» и
    // «action=view» открывают запись, остальные действия нет.
    let after_host = h
        .split_once("://")
        .and_then(|(_, r)| r.find('/').map(|i| &r[i..]))
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
        .replace("action=edit", "")
        .replace("action=view", "");
    let file_path = after_host.split('?').next().unwrap_or("");
    same && !raw.is_empty()
        && !raw.starts_with('#')
        && (h.starts_with("http://") || h.starts_with("https://"))
        && !label.trim().is_empty()
        && safe_to_probe(&l.t, true)
        && !ACT
            .iter()
            .any(|w| label.contains(w) || after_host.contains(w))
        && !AVOID.iter().any(|w| after_host.contains(w))
        && !FILES.iter().any(|e| file_path.ends_with(e))
}

fn origin_of(url: &str) -> Option<String> {
    crate::guard::origin_of(url)
}

/// Первая безобидная ссылка строки.
fn pick_link<'a>(links: &'a [RowLink], origin: &str) -> Option<&'a RowLink> {
    links.iter().find(|l| openable(l, origin))
}

/// Открыть единственную подошедшую строку безобидной ссылкой. Перед нажатием строка ищется заново
/// и сверяется (слова, единственность, подпись и адрес): обновлённая таблица не откроет чужое.
/// `false`: нажато, а адрес страницы за полторы секунды не сменился.
///
/// # Errors
/// [`WebError::ElementNotFound`] — ничего не подошло, нет безобидной ссылки или таблица изменилась,
/// [`WebError::Ambiguous`] — подошло несколько.
pub fn open_row<B: Browser + ?Sized>(
    b: &mut B,
    tab: &TabId,
    words: &str,
) -> Result<bool, WebError> {
    let rows = find_rows(b, tab, words)?;
    match rows.n {
        0 => return Err(WebError::ElementNotFound),
        1 => {}
        n => return Err(WebError::Ambiguous(n as usize)),
    }
    let hit = rows.hits.first().ok_or(WebError::ElementNotFound)?;
    let link = pick_link(&hit.links, &rows.origin).ok_or(WebError::ElementNotFound)?;
    let want = serde_json::to_string(&(link.t.as_ref(), link.h.as_ref()))
        .map_err(|_| WebError::Protocol("ссылка"))?;
    let script = js(
        &format!(
            "const want={want};const m=rs.filter(match);if(m.length!==1)return 'changed';\
const a=[...m[0].querySelectorAll('a[href]')].find(a=>label(a)===want[0]&&a.href===want[1]);\
if(!a)return 'changed';a.click();return 'ok';"
        ),
        words,
    );
    let here = "location.href";
    let before = b.eval(tab.as_str(), here)?;
    if b.eval(tab.as_str(), &script)? != "ok" {
        return Err(WebError::ElementNotFound);
    }
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(120));
        // В миг перехода чтение может не удаться: это не отказ.
        if b.eval(tab.as_str(), here).is_ok_and(|now| now != before) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Отсортировать по столбцу, нажав его заголовок в шапке главной таблицы. Истина: порядок строк
/// сменился или у нажатого заголовка появилась сортировка.
///
/// # Errors
/// [`WebError::ElementNotFound`] — нет такого заголовка или его ссылка опасна,
/// [`WebError::Ambiguous`] — подходят два.
pub fn sort_by<B: Browser + ?Sized>(
    b: &mut B,
    tab: &TabId,
    header: &str,
) -> Result<bool, WebError> {
    let danger = serde_json::to_string(ACT).map_err(|_| WebError::Protocol("слова"))?;
    let script = js(
        &format!(
            "if(!tb0)return 'none';const D={danger};const bad=t=>D.some(d=>(t||'').toLowerCase().includes(d));\
const match1=h=>{{const t=norm(h.innerText);return W.length>0&&W.every(w=>t.includes(w));}};\
const all=[...tb0.querySelectorAll('thead th,[role=columnheader]')].filter(vis);\
const hs=all.filter(match1);\
if(hs.length===0)return 'none';if(hs.length>1)return 'many';\
const h=hs[0];const k=all.indexOf(h);const inner=h.querySelector('a[href],button');\
if(bad(h.innerText)||(inner&&bad(inner.innerText)))return 'danger';\
if(inner&&inner.tagName==='A'){{let o='';try{{o=new URL(inner.href).origin;}}catch(e){{}}if(o!==location.origin||bad(new URL(inner.href).pathname+new URL(inner.href).search))return 'danger';}}\
if(inner&&inner.tagName==='BUTTON'&&(inner.type||'')==='submit')return 'danger';\
const before=sig();const s0=h.getAttribute('aria-sort')||'';(inner||h).click();return 'ok:'+before+':'+s0+':'+k;"
        ),
        header,
    );
    let said = b.eval(tab.as_str(), &script)?;
    let (before, s0, k) = match said.as_str() {
        "none" | "danger" => return Err(WebError::ElementNotFound),
        "many" => return Err(WebError::Ambiguous(2)),
        s => {
            let mut p = s.strip_prefix("ok:").unwrap_or("").splitn(3, ':');
            (
                p.next().unwrap_or("").to_owned(),
                p.next().unwrap_or("").to_owned(),
                p.next().unwrap_or("0").parse::<u32>().unwrap_or(0),
            )
        }
    };
    let after = js("return String(sig());", "");
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(120));
        // Ссылка в заголовке перезагружает страницу: ошибка чтения в этот миг не отказ.
        if let Ok(now) = b.eval(tab.as_str(), &after)
            && now != before
        {
            return Ok(true);
        }
    }
    // Порядок не сменился: успех только если у нажатого заголовка появилась сортировка.
    let marked = b.eval(
        tab.as_str(),
        &js(
            &format!(
                "const hs=tb0?[...tb0.querySelectorAll('thead th,[role=columnheader]')].filter(vis):[];\
const h=hs[{k}];const a=h?(h.getAttribute('aria-sort')||''):'';return a!==''&&a!=='none'?a:'';"
            ),
            "",
        ),
    );
    Ok(marked.is_ok_and(|m| !m.is_empty() && m != s0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://shop.example";

    fn link(t: &str, h: &str) -> RowLink {
        RowLink {
            i: 0,
            t: t.into(),
            h: h.into(),
            r: h.rsplit_once(".example").map_or(h, |x| x.1).into(),
        }
    }

    #[test]
    fn only_harmless_same_site_links_open() {
        for ok in [
            link("Edit", "https://shop.example/post.php?id=5"),
            link("Edit", "https://shop.example/post.php?post=5&action=edit"),
            link("Order 12", "https://shop.example/orders/12"),
        ] {
            assert!(openable(&ok, ORIGIN), "{ok:?}");
        }
        for bad in [
            link("Trash", "https://shop.example/posts?trash=5"),
            link("Complete", "https://shop.example/orders/5/complete"),
            link("Edit", "https://shop.example/orders/5?do=mark_paid"),
            link("Edit", "https://shop.example/post.php?id=5&_wpnonce=abc"),
            link("Edit", "mailto:a@b.c"),
            link("Edit", "https://other.example/orders/5"),
            link("Edit", "https://shop.example.evil/orders/5"),
            link("Edit", "https://shop.example/post.php?post=5&action=trash"),
            link("Edit", "https://shop.example/files/a.pdf"),
            link("Спам", "https://shop.example/x"),
            link("", "https://shop.example/x"),
        ] {
            assert!(!openable(&bad, ORIGIN), "{bad:?}");
        }
        // Слово действия в имени сайта не в счёт.
        let pay = link("Order", "https://pay.example/orders/9");
        assert!(openable(&pay, "https://pay.example"));
        let mut hash_only = link("Edit", "https://shop.example/#");
        hash_only.r = "#".into();
        assert!(!openable(&hash_only, ORIGIN));
    }

    #[test]
    fn a_row_with_complete_first_opens_edit() {
        let links = vec![
            link("Complete", "https://shop.example/orders/5/complete"),
            link("Edit", "https://shop.example/orders/5/edit"),
        ];
        assert_eq!(
            pick_link(&links, ORIGIN).map(|l| l.t.as_ref()),
            Some("Edit")
        );
    }

    #[test]
    fn words_become_a_json_list() {
        assert_eq!(words_json("Лампа  Синяя"), r#"["лампа","синяя"]"#);
    }
}
