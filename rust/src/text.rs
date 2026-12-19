//! Текст книги: сколько в нём страниц, не мусор ли это, то же ли это издание.

use crate::lang::t;
use crate::tr;
use crate::fb2::{self, Book};
use crate::{genres, names};
use regex::Regex;
use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::LazyLock;

pub const PAGE_CHARS: usize = 1800; // знаков на условную страницу
pub const SMALL_PAGES: usize = 8; // меньше этого — «мало текста»
const JUNK_SIGNALS: usize = 3; // столько признаков и больше — книга мусор
const JUNK_TITLES: &[&str] = &[
    "без названия", "untitled", "disclaimer", "новый документ", "document", "unknown", "noname", "книга", "текст", "-",
];

type BytesRegex = regex::bytes::Regex;
static BINARY: LazyLock<BytesRegex> = LazyLock::new(|| BytesRegex::new(r"<(?:\w+:)?binary\b").unwrap());
static BINARY_END: LazyLock<BytesRegex> = LazyLock::new(|| BytesRegex::new(r"</(?:\w+:)?binary>").unwrap());
static PLAIN_BINARY: LazyLock<BytesRegex> = LazyLock::new(|| BytesRegex::new(r"<binary\b").unwrap());
static PLAIN_BINARY_END: LazyLock<BytesRegex> = LazyLock::new(|| BytesRegex::new(r"</binary>").unwrap());
static OLD_ENCODING: LazyLock<BytesRegex> =
    LazyLock::new(|| BytesRegex::new(r#"(?i)encoding\s*=\s*["'](?:windows|cp|koi|iso)"#).unwrap());
static BODY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:\w+:)?body\b").unwrap());
static BODY_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:\w+:)?body>").unwrap());
static PARAGRAPH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:\w+:)?(?:p|v)\b").unwrap());
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://|www\.").unwrap());
static HTML_SCRAP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)&lt;/?(?:div|span|br|a|table|td|font)\b").unwrap());
static PUB_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:издательство|изд-во|издательский дом|изд|ид|литагент|ооо|оао|зао|ао)\b").unwrap()
});

/// Книга без картинок: вырезает всё от начала тега binary до его конца.
fn without_images(raw: &[u8], open: &BytesRegex, close: &BytesRegex) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(a) = open.find_at(raw, pos) {
        let Some(b) = close.find_at(raw, a.end()) else { break };
        out.extend_from_slice(&raw[pos..a.start()]);
        pos = b.end();
    }
    out.extend_from_slice(&raw[pos..]);
    out
}

/// Тело книги: от первого <body> до последнего </body>.
fn body(text: &str) -> &str {
    let Some(a) = BODY.find(text) else { return "" };
    match BODY_END.find_iter(&text[a.end()..]).last() {
        Some(b) => &text[a.start()..a.end() + b.end()],
        None => "",
    }
}

/// (знаков текста, абзацев, ссылок) в теле книги, без картинок.
fn body_stats(raw: &[u8]) -> (usize, usize, usize) {
    let text = fb2::decode(&without_images(raw, &PLAIN_BINARY, &PLAIN_BINARY_END));
    let body = body(&text);
    let paragraphs = PARAGRAPH.find_iter(body).count();
    let plain = fb2::strip_tags(body, "");
    let plain = fb2::unescape(&plain);
    // любое число пробелов и переводов строки подряд считается за один знак
    let (mut chars, mut in_space) = (0, false);
    for c in plain.chars() {
        let space = c.is_whitespace() || ('\x1c'..='\x1f').contains(&c);
        chars += (!space || !in_space) as usize;
        in_space = space;
    }
    let links = LINK.find_iter(&plain).count() + HTML_SCRAP.find_iter(body).count();
    (chars, paragraphs, links)
}

/// Причина не брать книгу в библиотеку. None — брать.
pub fn skip_reason(raw: &[u8], book: Option<&Book>, src_name: &str, min_pages: usize) -> Option<String> {
    let b = book?; // без описания — всего один признак, такие книги идут в «_Без описания»
    let (chars, paragraphs, links) = body_stats(raw);
    let mut sig = Vec::new();
    let short = chars < min_pages * PAGE_CHARS;
    if short {
        sig.push(tr!("мало текста (~{} стр.)", "too little text (~{} pages)", chars / PAGE_CHARS));
    }
    let mut add = |yes: bool, what: &str| {
        if yes {
            sig.push(what.to_string())
        }
    };
    add(chars < PAGE_CHARS, t("почти нет текста", "almost no text"));
    let author = b.authors.first().map_or("", |a| a.as_str());
    let low = author.trim().to_lowercase();
    let no_author = author.is_empty()
        || names::UNKNOWN_AUTHORS.contains(&low.as_str())
        || names::JUNK_AUTHORS.contains(&low.as_str())
        || (names::is_russian(b) && !author.starts_with(names::is_cyrillic));
    add(no_author, t("нет автора или он служебный", "no author or a placeholder"));
    let genre = genres::group(&b.genres);
    add(genre == genres::NO_GENRE || genre == genres::OTHER_GENRE, t("нет жанра или «other»", "no genre or “other”"));
    add(b.annotation.is_empty() && !b.has_cover, t("нет аннотации и обложки", "no annotation and no cover"));
    let title = b.title.trim().to_lowercase();
    let junk_title = title.is_empty()
        || JUNK_TITLES.contains(&title.as_str())
        || title == names::stem(src_name).to_lowercase();
    add(junk_title, t("пустое или мусорное название", "empty or junk title"));
    add(paragraphs < 5 || (links > 0 && chars < 300 * links), t("текст без абзацев или из ссылок", "text without paragraphs or made of links"));
    (short || sig.len() >= JUNK_SIGNALS).then(|| sig.join("; "))
}

/// Быстрая оценка числа страниц: считает знаки прямо в байтах, без перекодировки.
pub fn count_pages(raw: &[u8]) -> usize {
    let find =
        |what: &[u8], from: usize| raw[from..].windows(what.len()).position(|w| w == what).map(|i| i + from);
    let start = find(b"<body", 0).unwrap_or(0);
    let body = &raw[start..find(b"<binary", start).unwrap_or(raw.len())];
    let utf8 = !OLD_ENCODING.is_match(&raw[..raw.len().min(300)]);
    let (mut chars, mut gap, mut i) = (0usize, false, 0);
    while i < body.len() {
        let c = body[i];
        if c == b'<' {
            if let Some(n) = body[i..].iter().position(|b| *b == b'>') {
                gap = true;
                i += n + 1;
                continue;
            }
        }
        if matches!(c, b' ' | 9..=13) {
            gap = true;
        } else {
            chars += (gap && chars > 0) as usize; // промежуток между словами — один знак
            gap = false;
            chars += !(utf8 && (0x80..0xC0).contains(&c)) as usize;
        }
        i += 1;
    }
    ((chars as f64 / PAGE_CHARS as f64).round_ties_even() as usize).max(1)
}

/// Слова строки для сравнения: маленькими буквами, Ё как Е, без знаков препинания.
fn words(s: &str) -> Vec<String> {
    let s = s.to_lowercase().replace('ё', "е").replace(['\u{301}', '\u{ad}'], "");
    s.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(String::from).collect()
}

pub fn norm(s: &str) -> String {
    words(s).join(" ")
}

/// Не противоречат ли друг другу данные издания. Незаполненное поле противоречием не считается.
pub fn same_edition(a: &Book, b: &Book) -> bool {
    if !a.pub_year.is_empty() && !b.pub_year.is_empty() && a.pub_year != b.pub_year {
        return false;
    }
    let publisher = |x: &Book| -> HashSet<String> {
        words(&PUB_NOISE.replace_all(&x.publisher.to_lowercase(), " ")).into_iter().collect()
    };
    let (pa, pb) = (publisher(a), publisher(b));
    if !pa.is_empty() && !pb.is_empty() && !pa.is_subset(&pb) && !pb.is_subset(&pa) {
        return false;
    }
    let translators = |x: &Book| -> HashSet<String> { x.translators.iter().map(|t| norm(t)).collect() };
    let (ta, tb) = (translators(a), translators(b));
    ta.is_empty() || tb.is_empty() || !ta.is_disjoint(&tb)
}

/// Отрывки уже превращены в случайные на вид числа, второй раз перемешивать их незачем.
#[derive(Default)]
struct Mixed(u64);

impl Hasher for Mixed {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!()
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n
    }
}

/// Один файл книги: картинки и текст.
pub struct Variant {
    pub images: usize,
    length: usize,
    shingles: HashSet<u64, BuildHasherDefault<Mixed>>, // отрывки по четыре слова
}

impl Variant {
    pub fn new(raw: &[u8]) -> Self {
        let text = fb2::decode(&without_images(raw, &BINARY, &BINARY_END));
        let plain = fb2::strip_tags(body(&text), " ");
        let words = words(&fb2::unescape(&plain));
        let word = |w: &String| w.bytes().fold(0xcbf29ce484222325, |h: u64, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        let hashes: Vec<u64> = words.iter().map(word).collect();
        let mix = |four: &[u64]| {
            four.iter().fold(0u64, |h, x| {
                let h = (h.rotate_left(23) ^ x).wrapping_mul(0x9E3779B97F4A7C15);
                h ^ (h >> 29)
            })
        };
        Variant {
            images: BINARY.find_iter(raw).count(),
            length: words.iter().map(|w| w.chars().count()).sum(),
            shingles: hashes.windows(4).map(mix).collect(),
        }
    }

    pub fn same_text(&self, other: &Self) -> bool {
        let small = self.shingles.len().min(other.shingles.len());
        // половина общих отрывков и больше — текст тот же
        small > 0 && self.shingles.intersection(&other.shingles).count() * 2 >= small
    }

    /// Лучше тот, где больше картинок, при равенстве — где больше текста.
    /// Но текст короче 90 % другого считается неполным и полный не вытесняет.
    pub fn better_than(&self, other: &Self) -> bool {
        let (short, long) = (self.length.min(other.length), self.length.max(other.length));
        if long > 0 && (short as f64 / long as f64) < 0.9 {
            return self.length > other.length;
        }
        (self.images, self.length) > (other.images, other.length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(words: std::ops::Range<u32>, images: usize) -> Variant {
        let p: String = words.map(|i| format!("<p>слово{i}</p>")).collect();
        let pictures = "<binary id='1'>AAAA</binary>".repeat(images);
        Variant::new(format!("<FictionBook><body>{p}</body>{pictures}</FictionBook>").as_bytes())
    }

    #[test]
    fn variants() {
        let (full, pictures, part, other) = (book(0..1000, 0), book(0..1000, 2), book(0..300, 5), book(5000..6000, 0));
        assert!(pictures.better_than(&full) && !full.better_than(&pictures));
        assert!(part.same_text(&full) && !part.better_than(&full)); // отрывок полную книгу не вытесняет
        assert!(!other.same_text(&full));
    }

    #[test]
    fn editions() {
        let b = |year: &str, publisher: &str| Book {
            pub_year: year.into(),
            publisher: publisher.into(),
            ..Default::default()
        };
        assert!(same_edition(&b("2015", "Эксмо"), &b("", "ООО «Издательство Эксмо»")));
        assert!(!same_edition(&b("2015", ""), &b("2016", "")));
        assert!(!same_edition(&b("", "АСТ"), &b("", "Эксмо")));
    }
}
