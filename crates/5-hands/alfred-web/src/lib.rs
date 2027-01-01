//! Браузеры с сайтами: открыть адрес БЕЗ лишних окон, найти в поиске, прочитать страницу, вкладки.
//!
//! Chromium-браузеры (Chrome, Edge, Brave, Opera, Vivaldi, Яндекс) управляются по CDP, Firefox по
//! `WebDriver` `BiDi`; везде по одному постоянному локальному WebSocket и у каждого свой профиль
//! Альфреда (см. [`launch`]). Все операции одни и те же: трейт [`Browser`].
//! Всё, что пришло со страницы, это [`ForeignText`]: данные, а не инструкции. Такой текст нельзя
//! отдавать планировщику, в историю и журнал; страница не может просить действие от имени хозяина.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::assert_is_empty))]

mod address;
mod api;
mod bidi;
mod controller;
mod driver;
mod error;
mod foreign;
mod kind;
pub mod launch;
mod links;
mod plan;
mod port;
mod rpc;
mod scripts;
mod serp;
mod sites;
mod url;
mod video;
mod ws;

pub use address::{is_root, readable_address, readable_label};
pub use api::{Browser, FindReport, Pressable};
pub use bidi::{Bidi, BidiClient, FirefoxController};
pub use controller::{
    ChromeController, OpenHow, OpenReport, PageEvidence, PageText, ScrollDir, Tab, TabId,
};
pub use driver::{Driver, Screenshot, TabInfo, Timing, Timings, Work};
pub use error::WebError;
pub use foreign::ForeignText;
pub use kind::{BrowserKind, Protocol, choose};
pub use launch::{LiveBrowser, LiveChrome, Room, launch_or_attach};
pub use links::{asks_human, is_search_page, pick_result, results_in, same_search};
pub use port::{DebugEndpoint, parse_devtools_active_port};
pub use rpc::{Cdp, Event, RpcClient, Transport};
pub use serp::{Pick, ResultKind, SerpItem, SerpPage, digest as serp_digest};
pub use sites::SiteBook;
pub use url::{HttpUrl, SearchEngine, parse_http, search_url};
pub use video::is_video;
pub use ws::WsTransport;
