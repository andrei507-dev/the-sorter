//! «Найти в интернете»: открывает браузер, выбранный в Windows, с автором и названием книги в поиске.
//! Какой поисковик выбран в самом браузере, программа узнать не может, поэтому он выбирается в «Виде».

#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::sync::RwLock;

/// Название для меню, ключ для настроек, адрес поиска.
pub const ENGINES: &[(&str, &str, &str)] = &[
    ("Яндекс", "yandex", "https://yandex.ru/search/?text="),
    ("Google", "google", "https://www.google.com/search?q="),
    ("Bing", "bing", "https://www.bing.com/search?q="),
    ("DuckDuckGo", "duckduckgo", "https://duckduckgo.com/?q="),
];

static CHOSEN: RwLock<&str> = RwLock::new("yandex");

pub fn chosen() -> &'static str {
    let key = CHOSEN.read().map(|k| *k).unwrap_or("yandex");
    ENGINES.iter().find(|e| e.1 == key).map_or(ENGINES[0].1, |e| e.1)
}

pub fn choose(key: &str) {
    if let (Some(e), Ok(mut k)) = (ENGINES.iter().find(|e| e.1 == key), CHOSEN.write()) {
        *k = e.1;
    }
}

/// Буквы и знаки, которые нельзя писать в адресе как есть, записываются кодами: «%D0%9B».
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Адрес поиска по автору и названию.
pub fn address(author: &str, title: &str) -> String {
    let query = format!("{} {}", author.trim(), title.trim());
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = ENGINES.iter().find(|e| e.1 == chosen()).map_or(ENGINES[0].2, |e| e.2);
    format!("{base}{}", encode(&query))
}

pub fn search(author: &str, title: &str) {
    // в адресе нет пробелов и кавычек, поэтому его можно отдать проводнику как есть
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").raw_arg(format!("\"{}\"", address(author, title))).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("open").arg(address(author, title)).spawn();
}

#[cfg(test)]
mod tests {
    #[test]
    fn address() {
        super::choose("google");
        assert_eq!(super::address(" Лем  Станислав", "Солярис & Эдем"), "https://www.google.com/search?q=%D0%9B%D0%B5%D0%BC+%D0%A1%D1%82%D0%B0%D0%BD%D0%B8%D1%81%D0%BB%D0%B0%D0%B2+%D0%A1%D0%BE%D0%BB%D1%8F%D1%80%D0%B8%D1%81+%26+%D0%AD%D0%B4%D0%B5%D0%BC");
        super::choose("yandex");
    }
}
