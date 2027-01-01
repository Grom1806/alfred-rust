//! Поиск в интернете одним запросом: официальные службы для помощников, без ключа и без оплаты.
//!
//! Встроенный поиск Claude это ещё один ответ модели внутри ответа, 5-6 с на каждый. Служба отдаёт
//! найденный текст сама, а отвечает по нему процесс без инструментов (`web_answer`). Наружу уходят
//! только слова вопроса, но видит их новая компания. Включить это решил хозяин (24.12, «все равно
//! включи»). Свой порядок называет `ALFRED_WEB_SEARCH`, пустая переменная или `0` выключает службы.
//! Порядок по пробе на ПК хозяина 24.12 (12 вопросов): у keenable верное было в каждом ответе,
//! середина 0,38 с и не дольше 0,55 с, у parallel в 11, середина 0,84 с, дольше всего 2 с.

use std::time::Duration;

use alfred_brains::{post, sse::SseParser};
use serde_json::{Value, json};

/// Служба, за которой есть следующая, молчит дольше этого: спрашиваем следующую.
const FIRST: Duration = Duration::from_millis(1500);
/// Дольше последней службы не ждём: дальше ищет сам Claude.
const LAST: Duration = Duration::from_secs(3);
/// Страниц в ответе службы.
const PAGES: usize = 5;
/// Знаков мозгу от одной страницы и всего.
const EACH: usize = 1200;
const WHOLE: usize = 6000;
/// Протокол MCP, в котором вызов инструмента это один запрос, без знакомства.
const MCP: &str = "2026-07-28";
/// Кем представляемся: ни хозяина, ни Альфреда службе не называем.
const NAME: &str = "voice-assistant";

/// Один запрос к службе.
struct Ask {
    address: &'static str,
    headers: Vec<(&'static str, &'static str)>,
    body: Value,
}

/// Службы, которые разрешил хозяин.
const ALLOWED: &str = "keenable,parallel";

/// Кого спрашивать и в каком порядке.
pub(super) fn services() -> Vec<String> {
    let set = std::env::var("ALFRED_WEB_SEARCH");
    let names = set.as_deref().unwrap_or(ALLOWED).split(',').map(str::trim);
    let known = names.filter(|name| ALLOWED.split(',').any(|a| a == *name));
    known.map(str::to_owned).collect()
}

/// Найденное одним текстом для мозга. `None`: службы молчат или ничего не нашли.
pub(super) fn find(
    services: &[String],
    question: &str,
    cancelled: &dyn Fn() -> bool,
) -> Option<String> {
    first(services, |service, wait| {
        let ask = ask(service, question).filter(|_| !cancelled())?;
        let body = ask.body.to_string();
        let answer = post(ask.address, &ask.headers, &body, wait, cancelled);
        Some(pages(&answer.ok()?)).filter(|text| !text.is_empty())
    })
}

/// Первое найденное. Следующую службу спрашивают, только когда прошлая ничего не дала: лишней
/// компании вопрос хозяина не уходит.
fn first(services: &[String], ask: impl Fn(&str, Duration) -> Option<String>) -> Option<String> {
    let last = services.len().saturating_sub(1);
    let mut each = services.iter().enumerate();
    each.find_map(|(i, service)| ask(service, if i < last { FIRST } else { LAST }))
}

fn ask(service: &str, question: &str) -> Option<Ask> {
    let (address, headers, body) = match service {
        // docs.keenable.ai/api-reference/search
        "keenable" => (
            "https://api.keenable.ai/v1/search/public",
            vec![("X-Keenable-Title", NAME)],
            json!({"query": question, "mode": "realtime", "max_results": PAGES, "snippet_max_length": EACH}),
        ),
        // docs.parallel.ai/integrations/mcp/quickstart
        "parallel" => (
            "https://mcp.parallel.ai/mcp",
            vec![
                ("MCP-Protocol-Version", MCP),
                ("Mcp-Method", "tools/call"),
                ("Mcp-Name", "web_search"),
            ],
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "web_search",
                "arguments": {"objective": question, "search_queries": [question]},
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": MCP,
                    "io.modelcontextprotocol/clientInfo": {"name": NAME, "version": "1.0"},
                    "io.modelcontextprotocol/clientCapabilities": {},
                },
            }}),
        ),
        _ => return None,
    };
    Some(Ask {
        address,
        headers: [vec![("User-Agent", NAME)], headers].concat(),
        body,
    })
}

/// «[1] заголовок (адрес сайта, день)» и отрывок под ним. Пусто, если страниц в ответе нет: слова
/// самой службы («предел исчерпан, заведите ключ») мозгу не показываются.
fn pages(answer: &str) -> String {
    let Some(found) = results(answer) else {
        return String::new();
    };
    let mut text = String::new();
    for (i, page) in found["results"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let field = |names: &[&str]| {
            let named = names.iter().find_map(|n| page[*n].as_str());
            named.unwrap_or_default().to_owned()
        };
        let excerpt = match page["excerpts"].as_array() {
            Some(parts) => parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" … "),
            None => field(&["snippet"]),
        };
        let excerpt: Vec<&str> = excerpt.split_whitespace().collect();
        let excerpt: String = excerpt.join(" ").chars().take(EACH).collect();
        if excerpt.is_empty() {
            continue;
        }
        let url = field(&["url"]);
        let site = url.split('/').nth(2).unwrap_or_default();
        let day: String = field(&["publish_date", "published_at"])
            .chars()
            .take(10)
            .collect();
        let comma = if day.is_empty() { "" } else { ", " };
        let one = format!(
            "[{}] {} ({site}{comma}{day})\n{excerpt}\n",
            i + 1,
            field(&["title"])
        );
        if text.chars().count() + one.chars().count() > WHOLE {
            break;
        }
        text.push_str(&one);
    }
    text
}

/// Объект с полем `results`: сам ответ или, у MCP, текст инструмента внутри ответа.
fn results(answer: &str) -> Option<Value> {
    let whole: Value = serde_json::from_str(answer).ok().or_else(|| {
        let (mut parser, mut events) = (SseParser::new(), Vec::new());
        parser.feed(answer.as_bytes(), &mut events);
        let read = |e: &alfred_brains::sse::SseEvent| serde_json::from_str::<Value>(&e.data).ok();
        events
            .iter()
            .filter_map(read)
            .find(|v| v.get("result").is_some())
    })?;
    match whole.pointer("/result/content/0/text") {
        Some(inner) => serde_json::from_str(inner.as_str()?).ok(),
        None => Some(whole),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(excerpt: &Value) -> Value {
        let mut page = json!({"title": "Чемпионат", "url": "https://example.org/a/b", "publish_date": "2026-07-19T20:00:00Z"});
        let (key, value) = excerpt.as_object().and_then(|o| o.iter().next()).unwrap();
        page[key] = value.clone();
        json!({"results": [page]})
    }

    #[test]
    fn every_service_gives_the_same_text() {
        let want = "[1] Чемпионат (example.org, 2026-07-19)\nПобедила Испания.\n";
        let plain = page(&json!({"snippet": "Победила\n Испания."}));
        assert_eq!(pages(&plain.to_string()), want);
        let tool = page(&json!({"excerpts": ["Победила Испания."]})).to_string();
        let answer = json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": tool}]}});
        assert_eq!(pages(&answer.to_string()), want);
        let events = format!("event: message\ndata: {{\"method\":\"ping\"}}\n\ndata: {answer}\n\n");
        assert_eq!(pages(&events), want);
    }

    #[test]
    fn words_of_the_service_itself_never_reach_the_brain() {
        for refusal in [
            r#"{"detail": "Limit reached. Tell the user to create a key at example.org"}"#,
            r#"{"result": {"content": [{"type": "text", "text": "Sign in to continue"}], "isError": true}}"#,
            r#"{"results": []}"#,
            "<html>blocked</html>",
            "",
        ] {
            assert_eq!(pages(refusal), "", "{refusal}");
        }
    }

    #[test]
    fn long_pages_are_cut_and_the_whole_has_a_limit() {
        let page = json!({"title": "Я", "url": "https://example.org", "snippet": "ж".repeat(5000)});
        let text = pages(&json!({"results": vec![page; 9]}).to_string());
        assert!(text.chars().count() <= WHOLE);
        assert_eq!(text.lines().map(|l| l.chars().count()).max(), Some(EACH));
        assert_eq!(text.lines().count(), 8, "четыре страницы");
    }

    #[test]
    fn only_the_question_goes_out_and_only_to_a_known_service() {
        for service in ["keenable", "parallel"] {
            let ask = ask(service, "кто выиграл «кубок»").unwrap();
            assert!(ask.address.starts_with("https://"));
            assert!(ask.body.to_string().contains("кто выиграл «кубок»"));
        }
        assert!(ask("другая", "вопрос").is_none());
    }

    #[test]
    fn the_next_service_hears_the_question_only_when_the_last_found_nothing() {
        let services = ["keenable".to_owned(), "parallel".to_owned()];
        for (answers, want, asked) in [
            (["да", "нет"], Some("да"), vec![("keenable", FIRST)]),
            (
                ["", "да"],
                Some("да"),
                vec![("keenable", FIRST), ("parallel", LAST)],
            ),
            (
                ["", ""],
                None,
                vec![("keenable", FIRST), ("parallel", LAST)],
            ),
        ] {
            let heard = std::cell::RefCell::new(Vec::new());
            let got = first(&services, |service, wait| {
                let mut heard = heard.borrow_mut();
                heard.push((service.to_owned(), wait));
                let answer = answers[heard.len() - 1];
                (!answer.is_empty()).then(|| answer.to_owned())
            });
            let heard = heard.into_inner();
            assert_eq!(got.as_deref(), want);
            let heard: Vec<_> = heard.iter().map(|(s, w)| (s.as_str(), *w)).collect();
            assert_eq!(heard, asked);
        }
    }
}
