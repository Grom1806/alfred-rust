//! Личная ли программа по описанию и продукту из её файла.
//!
//! Имя файла короткое, и личные программы ищутся в нём куском. Описание состоит из обычных слов:
//! кусок «opera» есть в «Operating System», «gram» в «Program», «explorer» в продукте «Internet
//! Explorer» у системных утилит. Поэтому описание сверяется целыми словами, а слова, которые
//! бывают и у обычных программ, закрывают, только если это всё название.

use super::rules::{
    MONEY_APPS, PRIVATE_APPS, PRIVATE_NAMES, PROGRAM_WORDS, SECRET_APPS, SERVICES, TITLE_PAIRS,
    TITLE_PREFIXES, TITLE_WORDS, bank_name, title_tokens,
};

/// Из [`PRIVATE_APPS`] и [`SECRET_APPS`] с [`MONEY_APPS`]: обычные слова. «Console» личная, «Backup Console» нет.
const WEAK: &[&str] = &[
    "bank",
    "cmd",
    "commander",
    "console",
    "edge",
    "element",
    "exodus",
    "explorer",
    "gram",
    "keeper",
    "mail",
    "mercury",
    "notion",
    "phone",
    "signal",
    "telefon",
    "terminal",
    "unknown",
];

/// Клиенты Telegram и соцсетей: имя файла их выдаёт куском (`gram`), описание целым словом.
const GRAMS: &[&str] = &[
    "64gram",
    "ayugram",
    "forkgram",
    "instagram",
    "kotatogram",
    "materialgram",
    "nekogram",
    "unigram",
    "вконтакте",
];

/// Слова, которые к названию ничего не добавляют: «Signal Desktop», «Почта и календарь».
const FILLERS: &[&str] = &[
    "agent",
    "and",
    "app",
    "application",
    "beta",
    "bit",
    "calendar",
    "client",
    "desktop",
    "for",
    "free",
    "kalender",
    "microsoft",
    "portable",
    "pro",
    "ru",
    "the",
    "und",
    "windows",
    "x64",
    "x86",
    "агент",
    "для",
    "и",
    "календарь",
    "клиент",
    "приложение",
];

/// С такой длины имя узнаётся и внутри слитного слова: `TelegramDesktop`.
const DISTINCT_CHARS: usize = 7;
/// Из скольких слов может быть составлено слитное имя: «Safe In Cloud».
const MAX_JOINED: usize = 3;

/// Описание или продукт из файла программы называют личную программу: браузер, переписку, почту,
/// банк, пароли, удалённый доступ.
#[must_use]
pub fn private_about(about: &str) -> bool {
    let words = title_tokens(about);
    if words.iter().any(|w| {
        TITLE_WORDS.iter().any(|(_, list)| list.contains(&w.as_str()))
            || TITLE_PREFIXES.iter().any(|(_, p)| w.starts_with(p))
            || bank_name(w)
            || GRAMS.contains(&w.as_str())
            // В заголовке страницы это слово бывает и в статье, а у программы это её имя.
            || SERVICES.contains(&w.as_str())
    }) || words
        .windows(2)
        .any(|p| TITLE_PAIRS.contains(&(p[0].as_str(), p[1].as_str())))
    {
        return true;
    }
    let strong = |name: &str| {
        let long = |p: &str| p.chars().count() >= DISTINCT_CHARS && name.contains(p);
        let known = |list: &'static [&'static str]| list.iter().filter(|p| !WEAK.contains(p));
        // Деньги и пароли ещё и по началу слова: «ElsterFormular».
        known(PRIVATE_APPS).any(|p| name == *p || long(p))
            || [MONEY_APPS, SECRET_APPS]
                .into_iter()
                .flat_map(known)
                .any(|p| name.starts_with(p) || long(p))
    };
    // «The Bat!» и «eM Client» в списке записаны слитно.
    let joined = (2..=MAX_JOINED).flat_map(|n| words.windows(n)).any(|part| {
        let (glued, spaced) = (part.concat(), part.join(" "));
        PRIVATE_APPS.contains(&glued.as_str())
            || [MONEY_APPS, SECRET_APPS]
                .iter()
                .any(|l| l.contains(&glued.as_str()) || l.contains(&spaced.as_str()))
    });
    if joined || words.iter().any(|w| strong(w)) {
        return true;
    }
    let name: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !FILLERS.contains(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let whole = matches!(name.as_slice(), [w] if WEAK.contains(w) || PRIVATE_NAMES.contains(w));
    whole
        || alfred_domain::is_browser(&name.join("-"))
        || name.last().is_some_and(|w| PROGRAM_WORDS.contains(w))
}

#[cfg(test)]
mod tests {
    use super::private_about;

    #[test]
    fn a_description_is_read_by_words_not_by_pieces() {
        for about in [
            "Telegram Desktop",
            "TelegramDesktop",
            "AyuGram Desktop",
            "WhatsApp",
            "Discord",
            "Signal",
            "Signal Desktop",
            "Element",
            "Microsoft Teams",
            "Zoom Workplace",
            "Rakuten Viber",
            "Google Chat",
            "Microsoft Outlook",
            "Mozilla Thunderbird",
            "The Bat!",
            "eM Client",
            "Windows Mail",
            "Proton Mail",
            "Gmail",
            "ВКонтакте",
            "Почта и календарь",
            "Google Chrome",
            "Microsoft Edge",
            "Opera GX Internet Browser",
            "Yandex Browser",
            "Tor Browser",
            "Comet",
            "KeePass Password Safe",
            "Safe In Cloud",
            "1Password",
            "Bitwarden",
            "Keeper",
            "Sparkasse Banking",
            "Сбербанк Онлайн",
            "StarMoney 14",
            "ElsterFormular",
            "WISO Steuer 2026",
            "Ledger Live",
            "Госуслуги",
            "Exodus Wallet",
            "Windows PowerShell",
            "Windows Terminal",
            "Windows Explorer",
            "TeamViewer",
            "AnyDesk",
            "ChatGPT",
        ] {
            assert!(private_about(about), "{about}");
        }
        for about in [
            "Internet Explorer",
            "Wizard",
            "Microsoft® Windows® Operating System",
            "Операционная система Microsoft® Windows®",
            "Betriebssystem Microsoft® Windows®",
            "Microsoft Management Console",
            "Character Map",
            "Program Compatibility Assistant",
            "Diagram Editor",
            "Histogram Viewer",
            "Process Explorer",
            "Registry Explorer",
            "Element Inspector",
            "Knowledge Base Editor",
            "Edge Detection Tool",
            "Signal Generator",
            "Serial Port Terminal Emulator",
            "Phone Number Formatter",
            "Mail Merge Toolkit",
            "Beekeeper Studio",
            "Autodesk 3ds Max 2027",
            "Arc Welding Calculator",
            "Mailand Reiseplaner",
            "Datenbank Designer",
            "Message Compiler",
            "LibreOffice Writer",
            "Notepad++",
            "Blender",
            "VLC media player",
            "7-Zip File Manager",
            "Audacity",
            "Paint.NET",
            "GIMP",
            "Inkscape",
            "Cooperative Planner",
            "Backup Console",
            "Midnight Commander",
            "Zenmap",
            "File Signature Verification",
            "DiskPart",
        ] {
            assert!(!private_about(about), "{about}");
        }
    }
}
