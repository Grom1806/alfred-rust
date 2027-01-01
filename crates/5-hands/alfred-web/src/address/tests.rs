//! Тесты: что можно открыть ради чтения, а что нельзя.

use super::*;

#[test]
fn pages_are_readable() {
    for path in [
        "",
        "/",
        "/wiki/Denmark",
        "/wiki/%D0%A0%D0%B8%D0%BC",
        "/how-to-delete-a-file-in-windows",
        "/?q=buy+a+lamp&page=2",
        "/search?q=%D0%BA%D1%83%D0%BF%D0%B8%D1%82%D1%8C",
        "/delivery-and-payment",
        "/annual-report",
        "/orders",
        "/lamps.html#top",
        "/docs/v1.2/intro",
        "/category/lamps?sort=price&color=blue",
        "/wiki/Category:Lamps",
        "/order-status",
        "/lamp?variant=3&price_from=100&gclid=Ab1",
        "/node.js",
        "/wiki/K%C3%B6ln",
        "/index.php?p=5",
    ] {
        let url = format!("https://shop.example{path}");
        assert!(readable_address(&url), "{url}");
    }
}

#[test]
fn actions_files_and_other_sites_are_not() {
    for path in [
        "/connect/endsession",
        "/end-session",
        "/session/end",
        "/killSession",
        "/ausloggen",
        "/wyloguj",
        "/newsletter/opt-out",
        "/optout",
        "/unregister",
        "/transfer/5",
        "/withdraw",
        "/topup",
        "/renew/5",
        "/bid/5",
        "/clear-history",
        "/generate-key",
        "/regenerate",
        "/shutdown",
        "/reboot",
        "/posts/5/pin",
        "/comment/5/hide",
        "/verify?id=5",
        "/lоgout",
        "/l%D0%BEgout",
        "/ｌogout",
        "/logout",
        "/log-out",
        "/sign-out",
        "/users/sign_out",
        "/%6cogout",
        "/%256cogout",
        "/%64elete/5",
        "/removeItem/5",
        "/RemoveItem/5",
        "/deleteUser?id=5",
        "/doDelete/5",
        "/deleteitem/5",
        "/item/5/delete",
        "/account/delete?confirm=1",
        "/?add-to-cart=5",
        "/x?cmd=delete+all",
        "/x?act=del&id=5",
        "/x?view=delete",
        "/abmelden",
        "/exit",
        "/basket/5/plus",
        "/cart?product=5&qty=1",
        "/toggle/5",
        "/likePost/3",
        "/mark-paid/3",
        "/doAction",
        "/logout.php",
        "/delete5",
        "/unlink/3",
        "/rate/5/up",
        "/go?url=https://evil.org",
        "/go/https://evil.org",
        "/file.pdf/",
        "/price.PDF",
        "/dl/file.tar",
        "/x?file=a.zip",
        "/x?_wpnonce=1",
        "/a;do=remove",
        "/a/../logout",
        "/%zz",
        "/выход",
        "/%D0%B2%D1%8B%D1%85%D0%BE%D0%B4",
    ] {
        let url = format!("https://shop.example{path}");
        assert!(!readable_address(&url), "{url}");
    }
    for url in [
        "javascript:alert(1)",
        "https://evil.org\\@shop.example/",
        "https://a@shop.example/",
    ] {
        assert!(!readable_address(url), "{url}");
    }
    for label in ["Выйти", "Log out", "Add to cart", "Корзина", "Abmelden"] {
        assert!(!readable_label(label), "{label}");
    }
    for label in ["Лампы", "Доставка и оплата", "About us", "Настольная лампа"]
    {
        assert!(readable_label(label), "{label}");
    }
}
