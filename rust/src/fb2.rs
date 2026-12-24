//! Чтение сведений о книге из файла fb2.
//! Правила те же, что в parse_fb2 из sorter.py.

use crate::entities::ENTITIES;
use encoding_rs::{Encoding, UTF_8, WINDOWS_1251};
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

/// Описание книги всегда в начале файла, дальше 256 КБ не смотрим.
pub const HEAD_LIMIT: usize = 256 * 1024;

/// Сведения о книге. struct это «карточка» с именованными полями.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Book {
    pub authors: Vec<String>, // Vec это список
    pub title: String,
    pub genres: Vec<String>,
    pub year: String,
    pub lang: String,
    pub series: String,
    pub series_num: String,
    pub annotation: String,
    pub publisher: String,
    pub pub_year: String,
    pub translators: Vec<String>,
    pub has_cover: bool,
    pub russian_text: bool, // сам текст книги русский, что бы ни было записано в <lang>
}

/// Готовит образец для поиска. Образцы записаны в коде, ошибки в них ловят тесты.
fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("ошибка в образце")
}

/// Образец для пары тегов: <имя ...>содержимое</имя>, с приставкой вроде «fb:» или без неё.
fn pair(name: &str) -> Regex {
    re(&format!(r"(?s)<(?:\w+:)?{name}\b[^>]*>(.*?)</(?:\w+:)?{name}>"))
}

// LazyLock: образец готовится один раз, при первом обращении.
static ENCODING: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r#"encoding\s*=\s*["']([^"']+)["']"#).expect("ошибка в образце")
});
static YEAR: LazyLock<Regex> = LazyLock::new(|| re(r"\b(\d{4})\b"));
static TITLE_INFO: LazyLock<Regex> = LazyLock::new(|| pair("title-info"));
static PUBLISH_INFO: LazyLock<Regex> = LazyLock::new(|| pair("publish-info"));
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| pair("author"));
static TRANSLATOR: LazyLock<Regex> = LazyLock::new(|| pair("translator"));
static GENRE: LazyLock<Regex> = LazyLock::new(|| pair("genre"));
static LAST: LazyLock<Regex> = LazyLock::new(|| pair("last-name"));
static FIRST: LazyLock<Regex> = LazyLock::new(|| pair("first-name"));
static NICK: LazyLock<Regex> = LazyLock::new(|| pair("nickname"));
static TITLE: LazyLock<Regex> = LazyLock::new(|| pair("book-title"));
static ANNOTATION: LazyLock<Regex> = LazyLock::new(|| pair("annotation"));
static LANG: LazyLock<Regex> = LazyLock::new(|| pair("lang"));
static PUBLISHER: LazyLock<Regex> = LazyLock::new(|| pair("publisher"));
static PUB_YEAR: LazyLock<Regex> = LazyLock::new(|| pair("year"));
static COVER: LazyLock<Regex> = LazyLock::new(|| re(r"<(?:\w+:)?coverpage\b"));
static SEQUENCE: LazyLock<Regex> = LazyLock::new(|| re(r"<(?:\w+:)?sequence\b([^>]*)/?>"));
static SEQ_NAME_DOUBLE: LazyLock<Regex> = LazyLock::new(|| re(r#"name\s*=\s*"([^"]*)""#));
static SEQ_NAME_SINGLE: LazyLock<Regex> = LazyLock::new(|| re(r"name\s*=\s*'([^']*)'"));
static SEQ_NUM: LazyLock<Regex> = LazyLock::new(|| re(r#"number\s*=\s*["']\s*(\d+)"#));
static DATE: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<(?:\w+:)?date\b([^>]*)>(.*?)</(?:\w+:)?date>"));
static DATE_EMPTY: LazyLock<Regex> = LazyLock::new(|| re(r"<(?:\w+:)?date\b([^>]*)/>"));

/// Байты файла -> текст. Сначала кодировка, указанная в книге, затем utf-8 и windows-1251.
pub fn decode(raw: &[u8]) -> String {
    let start = &raw[..raw.len().min(300)];
    let mut first = ENCODING
        .captures(start)
        .and_then(|c| Encoding::for_label(&c[1]))
        .unwrap_or(UTF_8);
    if raw.starts_with(b"\xef\xbb\xbf") {
        first = UTF_8;
    }
    for enc in [first, UTF_8, WINDOWS_1251] {
        // в windows-1251 нет знака с кодом 0x98: если он встретился, кодировка не та
        if enc == WINDOWS_1251 && raw.contains(&0x98) {
            continue;
        }
        if let Some(text) = enc.decode_without_bom_handling_and_without_replacement(raw) {
            return text.into_owned();
        }
    }
    String::from_utf8_lossy(raw).into_owned()
}

/// Знак по его номеру, по тем же правилам, что в Python.
fn push_number(out: &mut String, n: Option<u32>) {
    match n {
        Some(0x0D) => out.push('\r'),
        // номера 128–159 в старых книгах означают знаки windows-1252 (тире, кавычки)
        Some(n @ 0x80..=0x9F) => {
            out.push_str(&encoding_rs::WINDOWS_1252.decode_without_bom_handling(&[n as u8]).0)
        }
        // служебные номера просто выбрасываются
        Some(0x01..=0x08 | 0x0B | 0x0E..=0x1F | 0x7F | 0xFDD0..=0xFDEF) => {}
        Some(n) if n <= 0x10FFFF && n & 0xFFFE == 0xFFFE => {}
        _ => out.push(n.filter(|n| *n != 0).and_then(char::from_u32).unwrap_or('\u{FFFD}')),
    }
}

/// Ищет знак в таблице, например «nbsp;».
fn entity(name: &str) -> Option<&'static str> {
    ENTITIES.binary_search_by(|e| e.0.cmp(name)).ok().map(|i| ENTITIES[i].1)
}

/// &amp; -> &, &#1040; -> А и так далее.
pub fn unescape(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s); // менять нечего, копию не делаем
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(num) = rest.strip_prefix('#') {
            let (digits, radix) = match num.strip_prefix(['x', 'X']) {
                Some(hex) => (hex, 16),
                None => (num, 10),
            };
            let len = digits.bytes().take_while(|b| (*b as char).is_digit(radix)).count();
            if len == 0 {
                out.push('&');
                continue;
            }
            push_number(&mut out, u32::from_str_radix(&digits[..len], radix).ok());
            rest = &digits[len..];
            rest = rest.strip_prefix(';').unwrap_or(rest);
            continue;
        }
        // имя: до 32 знаков, затем, возможно, точка с запятой
        let mut len: usize =
            rest.chars().take(32).take_while(|c| !"\t\n\x0C <&#;".contains(*c)).map(char::len_utf8).sum();
        if len > 0 && rest[len..].starts_with(';') {
            len += 1;
        }
        // точного имени может не быть, тогда годится самое длинное начало: &ampтекст
        let found = (2..=len)
            .rev()
            .filter(|n| rest.is_char_boundary(*n))
            .find_map(|n| entity(&rest[..n]).map(|text| (n, text)));
        match found {
            Some((n, text)) => {
                out.push_str(text);
                rest = &rest[n..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Заменяет каждый тег <...> на gap. Делает то же, что образец <[^>]+>, но быстрее.
pub fn strip_tags(s: &str, gap: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        let after = &rest[i + 1..];
        if after.starts_with('>') {
            out.push_str(&rest[..i + 1]); // «<>» тегом не считается
            rest = after;
            continue;
        }
        let Some(end) = after.find('>') else { break };
        out.push_str(&rest[..i]);
        out.push_str(gap);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Убирает теги и лишние пробелы.
fn clean(s: &str) -> String {
    let text = strip_tags(s, "");
    unescape(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Первое совпадение с образцом, без обработки. Нет совпадения — пустая строка.
fn find<'a>(pattern: &Regex, text: &'a str) -> &'a str {
    pattern.captures(text).and_then(|c| c.get(1)).map_or("", |m| m.as_str())
}

/// Содержимое тега обычным текстом.
fn tag(pattern: &Regex, text: &str) -> String {
    clean(find(pattern, text))
}

/// Начало файла. Режем перед тегом: разрезанная пополам буква сбила бы кодировку всей книги.
pub(crate) fn head(raw: &[u8]) -> &[u8] {
    if raw.len() < HEAD_LIMIT {
        return raw;
    }
    let head = &raw[..HEAD_LIMIT];
    head.iter().rposition(|b| *b == b'<').map_or(head, |i| &head[..i])
}

/// Есть ли в файле описание хоть где-нибудь.
pub fn has_title_info(raw: &[u8]) -> bool {
    use regex::bytes::Regex as Bytes;
    static INFO_START: LazyLock<Bytes> = LazyLock::new(|| Bytes::new(r"(?-u)<(?:\w+:)?title-info\b").unwrap());
    INFO_START.is_match(raw)
}

/// Картинки в начале файла. В некоторых книгах они стоят перед описанием, и тогда описание
/// оказывается дальше начала файла, где его ищут. По правилам fb2 картинкам место в конце:
/// переносим их туда, больше в файле ничего не меняется. None — переносить нечего или не нужно.
pub fn binaries_last(raw: &[u8]) -> Option<Vec<u8>> {
    use regex::bytes::Regex as Bytes;
    static INFO_START: LazyLock<Bytes> = LazyLock::new(|| Bytes::new(r"(?-u)<(?:\w+:)?title-info\b").unwrap());
    static BINARY: LazyLock<Bytes> = LazyLock::new(|| Bytes::new(r"(?s-u)<(?:\w+:)?binary\b[^>]*>.*?</(?:\w+:)?binary>\s*").unwrap());
    static END: LazyLock<Bytes> = LazyLock::new(|| Bytes::new(r"(?-u)</(?:\w+:)?FictionBook\s*>").unwrap());
    let info = INFO_START.find(raw)?.start();
    if info < HEAD_LIMIT / 2 {
        return None; // описание и так в начале
    }
    let moved: Vec<_> = BINARY.find_iter(&raw[..info]).map(|m| m.range()).collect();
    if moved.is_empty() {
        return None;
    }
    let end = END.find_iter(raw).last()?.start();
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    for r in &moved {
        out.extend_from_slice(&raw[at..r.start]);
        at = r.end;
    }
    out.extend_from_slice(&raw[at..end]);
    for r in &moved {
        out.extend_from_slice(&raw[r.clone()]);
    }
    out.extend_from_slice(&raw[end..]);
    let found = INFO_START.find(&out)?.start();
    (out.len() == raw.len() && found < HEAD_LIMIT / 2).then_some(out)
}

/// Аннотация по абзацам, каждый с новой строки.
pub(crate) fn annotation_lines(raw: &[u8]) -> String {
    static BREAK: LazyLock<Regex> = LazyLock::new(|| re(r"</(?:\w+:)?(?:p|v|subtitle|text-author)>|<(?:\w+:)?(?:empty-line|br)\b[^>]*>"));
    let text = decode(head(raw));
    let info = TITLE_INFO.captures(&text).map_or("", |c| c.get(1).map_or("", |m| m.as_str()));
    let flat = find(&ANNOTATION, info).split_whitespace().collect::<Vec<_>>().join(" ");
    let lines = BREAK.replace_all(&flat, "\n");
    lines.lines().map(clean).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Имена из всех тегов <author> по порядку, у безымянных — пустая строка.
fn author_names(info: &str) -> Vec<String> {
    let name = |a: &str| {
        let parts = [tag(&LAST, a), tag(&FIRST, a)];
        let name = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
        if name.is_empty() { tag(&NICK, a) } else { name }
    };
    AUTHOR.captures_iter(info).map(|a| name(&a[1])).collect()
}

/// То же для файла целиком.
pub(crate) fn all_authors(raw: &[u8]) -> Vec<String> {
    let text = decode(head(raw));
    TITLE_INFO.captures(&text).map_or(Vec::new(), |c| author_names(&c[1]))
}

/// Разбирает книгу. Option значит «может и не быть»: None, если в файле нет описания.
pub fn parse(raw: &[u8]) -> Option<Book> {
    let text = decode(head(raw));
    let info = TITLE_INFO.captures(&text)?.get(1)?.as_str(); // «?» — если не нашлось, сразу вернуть None

    let authors = author_names(info).into_iter().filter(|n| !n.is_empty()).collect();

    let sequence = find(&SEQUENCE, info);
    let series = SEQ_NAME_DOUBLE.captures(sequence).or_else(|| SEQ_NAME_SINGLE.captures(sequence));

    // год написания: из тега <date>, в его тексте или в атрибуте
    let dates = match DATE.captures(info) {
        Some(c) => format!("{} {}", &c[1], &c[2]),
        None => find(&DATE_EMPTY, info).to_string(),
    };
    let written = find(&YEAR, &dates).to_string();
    let publish = find(&PUBLISH_INFO, &text);
    let pub_year = find(&YEAR, &tag(&PUB_YEAR, publish)).to_string();

    let translators = TRANSLATOR
        .captures_iter(info)
        .map(|t| {
            let last = tag(&LAST, &t[1]);
            if last.is_empty() { tag(&NICK, &t[1]) } else { last }
        })
        .filter(|t| !t.is_empty())
        .collect();

    Some(Book {
        authors,
        title: tag(&TITLE, info),
        genres: GENRE.captures_iter(info).map(|g| clean(&g[1])).collect(),
        // нет года написания — берём год издания
        year: if written.is_empty() { pub_year.clone() } else { written },
        lang: tag(&LANG, info).to_lowercase(),
        series: series.map_or(String::new(), |c| clean(&c[1])),
        series_num: find(&SEQ_NUM, sequence).to_string(),
        annotation: tag(&ANNOTATION, info),
        publisher: tag(&PUBLISHER, publish),
        pub_year,
        translators,
        has_cover: COVER.is_match(info),
        russian_text: russian_text(&text),
    })
}

/// Русский ли текст книги. Язык в описании бывает записан неверно: «en» у русского перевода.
/// Украинский и белорусский тоже кириллица, их отличают буквы і, ї, є, ґ, ў и редкие ы, э, ъ.
fn russian_text(text: &str) -> bool {
    let Some(at) = text.find("<body") else { return false };
    let (mut letters, mut cyr, mut ours, mut theirs) = (0usize, 0usize, 0usize, 0usize);
    let mut tag = false;
    for ch in text[at..].chars() {
        match ch {
            '<' => tag = true,
            '>' => tag = false,
            _ if tag || !ch.is_alphabetic() => {}
            _ => {
                letters += 1;
                let low = ch.to_lowercase().next().unwrap_or(ch);
                if ('а'..='я').contains(&low) || low == 'ё' {
                    cyr += 1;
                }
                if matches!(low, 'ы' | 'э' | 'ъ') {
                    ours += 1;
                }
                if matches!(low, 'і' | 'ї' | 'є' | 'ґ' | 'ў') {
                    theirs += 1;
                }
                if letters >= 50_000 {
                    break;
                }
            }
        }
    }
    letters >= 300 && cyr * 10 >= letters * 8 && ours * 200 >= letters && theirs * 300 < letters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_text_despite_lang() {
        let book = |lang: &str, text: &str| format!("<FictionBook><description><title-info><book-title>Т</book-title><lang>{lang}</lang></title-info></description><body><p>{}</p></body></FictionBook>", text.repeat(40));
        assert!(parse(book("en", "Съешь же ещё этих мягких французских булок, да выпей чаю. ").as_bytes()).unwrap().russian_text);
        assert!(!parse(book("uk", "Чуєш їх, доцю, га? Кумедна ж ти, прощайся без ґольфів! ").as_bytes()).unwrap().russian_text);
        assert!(!parse(book("be", "У рудым вераб'і ў сховішчы пад фатэлем ляжаць нейкія гаючыя зёлкі. ").as_bytes()).unwrap().russian_text);
        assert!(!parse(book("en", "The quick brown fox jumps over the lazy dog. ").as_bytes()).unwrap().russian_text);
    }

    const BOOK: &str = r#"<?xml version="1.0" encoding="windows-1251"?><FictionBook><description><title-info>
        <genre>sf</genre><genre>prose</genre>
        <author><first-name>Айзек</first-name><last-name>Азимов</last-name></author>
        <author><nickname>Ник</nickname></author>
        <book-title>Основание &amp; Империя &#151; 1</book-title><date value="1951-01-01"/><lang>RU</lang>
        <sequence name="Академия" number="2"/><translator><last-name>Сосновская</last-name></translator>
        <annotation><p>Первый</p>
        <p>абзац</p></annotation></title-info>
        <publish-info><publisher>Эксмо</publisher><year>2015</year></publish-info></description></FictionBook>"#;

    fn check(b: &Book) {
        assert_eq!(b.authors, ["Азимов Айзек", "Ник"]);
        assert_eq!(b.title, "Основание & Империя — 1");
        assert_eq!(b.genres, ["sf", "prose"]);
        assert_eq!((b.year.as_str(), b.pub_year.as_str()), ("1951", "2015"));
        assert_eq!((b.series.as_str(), b.series_num.as_str()), ("Академия", "2"));
        assert_eq!((b.lang.as_str(), b.publisher.as_str()), ("ru", "Эксмо"));
        assert_eq!(b.annotation, "Первый абзац");
        assert_eq!(b.translators, ["Сосновская"]);
        assert!(!b.has_cover);
    }

    #[test]
    fn reads_windows_1251() {
        let (bytes, _, _) = WINDOWS_1251.encode(BOOK);
        check(&parse(&bytes).unwrap());
    }

    #[test]
    fn reads_utf8() {
        check(&parse(BOOK.replace("windows-1251", "utf-8").as_bytes()).unwrap());
    }

    #[test]
    fn year_falls_back_to_edition() {
        let b = parse(BOOK.replace(r#"<date value="1951-01-01"/>"#, "").replace("windows-1251", "utf-8").as_bytes());
        assert_eq!(b.unwrap().year, "2015");
    }

    #[test]
    fn entities_like_python() {
        for (from, to) in [
            ("&nbspТекст", "\u{a0}Текст"),
            ("&mdash &mdash;", "&mdash —"),
            ("&#150;&#x41&", "–A&"),
            ("AT&T &foo; &", "AT&T &foo; &"),
            ("&notit;", "¬it;"),
            ("&#0;&#1;", "\u{FFFD}"),
        ] {
            assert_eq!(unescape(from), to);
        }
        assert_eq!(strip_tags("а<b>б</b> <> <в", "-"), "а-б- <> <в");
    }

    #[test]
    fn long_book_keeps_encoding() {
        // без буквы «И» windows-1251 подошла бы к любым байтам
        for shift in 0..2 {
            let text = format!("{}<p>{}</p>", "a".repeat(shift), "я".repeat(HEAD_LIMIT));
            let raw = format!("<FictionBook><title-info><book-title>Собор</book-title></title-info><body>{text}</body></FictionBook>");
            assert_eq!(parse(raw.as_bytes()).unwrap().title, "Собор");
        }
    }

    #[test]
    fn no_description() {
        assert_eq!(parse(b"<FictionBook></FictionBook>"), None);
    }
}
