//! Текст книги: сколько в нём страниц, не мусор ли это, то же ли это издание.

use crate::lang::t;
use crate::tr;
use crate::fb2::{self, Book};
use crate::{genres, names};
use regex::Regex;
use std::cmp::Ordering;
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

/// Вставки сайтов в тексте книги: такие абзацы не считаются ни в длину, ни при сравнении текста.
const SITE_NOISE: &[&str] = &[
    "скачано с", "скачать книгу", "скачать бесплатно", "читайте также", "читать онлайн", "спасибо, что скачали",
    "все книги автора", "в других форматах", "litres", "литрес", "flibusta", "флибуста", "royallib", "litmir",
    "rulit", "aldebaran", "itexts", "bookz", "fb2.top", "author.today", "ознакомительный фрагмент",
];
const SMALL_IMAGE: usize = 3000; // столько знаков base64 (около 2 КБ) — значок или баннер, а не иллюстрация

static PARAGRAPH_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:\w+:)?(?:p|v|subtitle|text-author)>").unwrap());
static DOC_INFO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<(?:\w+:)?document-info\b[^>]*>(.*?)</(?:\w+:)?document-info>").unwrap());
static DOC_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<(?:\w+:)?id\b[^>]*>(.*?)</(?:\w+:)?id>").unwrap());
static DOC_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<(?:\w+:)?version\b[^>]*>\s*(\d+(?:[.,]\d+)?)").unwrap());
static BINARY_ID: LazyLock<BytesRegex> = LazyLock::new(|| BytesRegex::new(r#"<(?:\w+:)?binary\b[^>]*\bid\s*=\s*["']([^"']+)["'][^>]*>"#).unwrap());
static HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"href\s*=\s*["']#([^"']+)["']"#).unwrap());
static NOTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<(?:\w+:)?body\b[^>]*\bname\s*=\s*["'](?:notes|comments)["']"#).unwrap());
static SECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:\w+:)?section\b").unwrap());

/// Один файл книги: картинки, текст и его качество.
pub struct Variant {
    pub images: usize, // иллюстрации и обложка: картинки, которые стоят в книге и не совсем мелкие
    length: usize,     // знаков в словах, без вставок сайтов
    shingles: HashSet<u64, BuildHasherDefault<Mixed>>, // отрывки по четыре слова
    fragment: bool,    // ознакомительный фрагмент
    doc_id: String,    // внутренний номер документа: у разных версий одного файла он общий
    version: f64,      // версия файла, её повышает тот, кто вычитывал книгу
    quality: i32,      // оформление: сноски, главы, «ё», типографика, минус следы плохого распознавания
    described: i32,    // полнота описания: аннотация, обложка, серия, год, жанр, издательство
}

impl Variant {
    pub fn new(raw: &[u8]) -> Self {
        // картинки, на которые есть ссылка в книге (обложка или иллюстрация), и не значки
        let text = fb2::decode(&without_images(raw, &BINARY, &BINARY_END));
        let used: HashSet<&str> = HREF.captures_iter(&text).filter_map(|c| c.get(1)).map(|m| m.as_str()).collect();
        let mut images = 0;
        for c in BINARY_ID.captures_iter(raw) {
            let (Some(all), Some(id)) = (c.get(0), c.get(1)) else { continue };
            let size = BINARY_END.find_at(raw, all.end()).map_or(0, |e| e.start() - all.end());
            let id = String::from_utf8_lossy(id.as_bytes());
            images += (size >= SMALL_IMAGE && used.contains(id.as_ref())) as usize;
        }

        let body = body(&text);
        let mut words_all = Vec::new();
        let mut tail = String::new();
        // абзац — всё от конца прежнего до конца этого; поиск без захвата групп в разы быстрее
        let mut from = 0;
        for m in PARAGRAPH_END.find_iter(body) {
            let piece = &body[from..m.start()];
            from = m.end();
            let p = fb2::unescape(&fb2::strip_tags(piece, " ")).into_owned();
            let low = p.to_lowercase();
            if LINK.is_match(&low) || SITE_NOISE.iter().any(|n| low.contains(n)) {
                if low.contains("ознакомительн") {
                    tail = low;
                }
                continue;
            }
            words_all.extend(words(&p));
        }
        let fragment = tail.contains("ознакомительн") && tail.contains("фрагмент");

        let word = |w: &String| w.bytes().fold(0xcbf29ce484222325, |h: u64, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        let hashes: Vec<u64> = words_all.iter().map(word).collect();
        let mix = |four: &[u64]| {
            four.iter().fold(0u64, |h, x| {
                let h = (h.rotate_left(23) ^ x).wrapping_mul(0x9E3779B97F4A7C15);
                h ^ (h >> 29)
            })
        };

        let info = DOC_INFO.captures(&text).and_then(|c| c.get(1)).map_or("", |m| m.as_str());
        let doc_id = DOC_ID.captures(info).map_or(String::new(), |c| c[1].trim().to_string());
        let version = DOC_VERSION.captures(info).and_then(|c| c[1].replace(',', ".").parse().ok()).unwrap_or(0.0);

        Variant {
            images,
            length: words_all.iter().map(|w| w.chars().count()).sum(),
            shingles: hashes.windows(4).map(mix).collect(),
            fragment,
            doc_id,
            version,
            quality: quality(&text, body, words_all.len()),
            described: fb2::parse(raw).map_or(0, |b| described(&b)),
        }
    }

    pub fn same_text(&self, other: &Self) -> bool {
        let small = self.shingles.len().min(other.shingles.len());
        // половина общих отрывков и больше — текст тот же
        small > 0 && self.shingles.intersection(&other.shingles).count() * 2 >= small
    }

    /// Чем этот вариант лучше другого. None — не лучше.
    /// Порядок: не фрагмент; полный текст (короче 90 % — неполный); новее версия того же файла;
    /// больше картинок; заметно лучше оформление; больше текста; лучше оформление; полнее описание.
    pub fn better_reason(&self, other: &Self) -> Option<&'static str> {
        use std::cmp::Ordering::*;
        if self.fragment != other.fragment {
            return (!self.fragment).then(|| t("полная книга, а не ознакомительный фрагмент", "the full book, not a preview"));
        }
        let (short, long) = (self.length.min(other.length), self.length.max(other.length));
        if long > 0 && (short as f64 / long as f64) < 0.9 {
            return (self.length > other.length).then(|| t("полнее текст", "more complete text"));
        }
        if !self.doc_id.is_empty() && self.doc_id == other.doc_id && self.version != other.version {
            return (self.version > other.version).then(|| t("новее версия файла", "newer file version"));
        }
        let steps: [(Ordering, &str); 5] = [
            (self.images.cmp(&other.images), t("больше картинок", "more pictures")),
            ((self.quality - other.quality >= 2).cmp(&(other.quality - self.quality >= 2)), t("лучше оформлен текст", "better formatted text")),
            ((self.length * 50 > other.length * 51).cmp(&(other.length * 50 > self.length * 51)), t("больше текста", "more text")),
            (self.quality.cmp(&other.quality), t("лучше оформлен текст", "better formatted text")),
            (self.described.cmp(&other.described), t("полнее описание", "more complete description")),
        ];
        steps.into_iter().find(|(o, _)| *o != Equal).and_then(|(o, why)| (o == Greater).then_some(why))
    }

    /// Этот текст заметно короче другого и не помечен как ознакомительный фрагмент:
    /// скорее всего, это отдельная вещь внутри большой книги, например рассказ в сборнике с тем же названием.
    /// Такой файл не считается повтором и не заменяется.
    pub fn part_of(&self, other: &Self) -> bool {
        !self.fragment && other.length > 0 && (self.length as f64 / other.length as f64) < 0.9
    }

    pub fn better_than(&self, other: &Self) -> bool {
        self.better_reason(other).is_some()
    }
}

/// Оформление текста в очках. Сноски и главы делает человек, который готовил книгу,
/// а латинские буквы внутри русских слов и разорванные переносы остаются от плохого распознавания.
fn quality(text: &str, body: &str, words: usize) -> i32 {
    let mut score = 0;
    score += 2 * NOTES.is_match(text) as i32;
    score += (SECTION.find_iter(body).take(3).count() >= 3) as i32;
    score += body.contains('ё') as i32;
    score += (body.contains('—') && body.contains('«')) as i32;
    let plain = fb2::strip_tags(body, " ");
    let mut bad = 0;
    for w in plain.split(|c: char| !c.is_alphabetic()) {
        let cyr = w.chars().any(|c| ('а'..='я').contains(&c.to_lowercase().next().unwrap_or(c)));
        let lat = w.chars().any(|c| c.is_ascii_alphabetic());
        bad += (cyr && lat) as usize;
    }
    bad += plain.as_bytes().windows(3).filter(|w| w[1] == b'-' && w[2] == b' ' && w[0] >= 0x80).count(); // «пере- нос»
    let per_thousand = if words > 0 { bad * 1000 / words } else { 0 };
    score - match per_thousand {
        0..=1 => 0,
        2..=9 => 1,
        _ => 3,
    }
}

/// Полнота описания в очках.
fn described(b: &Book) -> i32 {
    let known = !matches!(genres::group(&b.genres), genres::NO_GENRE | genres::OTHER_GENRE);
    [!b.annotation.is_empty(), b.has_cover, !b.series.is_empty(), !b.year.is_empty(), known, !b.publisher.is_empty()]
        .iter()
        .map(|x| *x as i32)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Книга из слов с номерами; head — описание, extra — что добавить в тело.
    fn make(words: std::ops::Range<u32>, images: usize, head: &str, extra: &str) -> Variant {
        let p: String = words.map(|i| format!("<p>слово{i}</p>")).collect();
        let big = "A".repeat(SMALL_IMAGE + 10);
        let refs: String = (0..images).map(|i| format!("<image l:href='#i{i}'/>")).collect();
        let pictures: String = (0..images).map(|i| format!("<binary id='i{i}'>{big}</binary>")).collect();
        Variant::new(format!("<FictionBook><description>{head}</description><body>{refs}{p}{extra}</body>{pictures}</FictionBook>").as_bytes())
    }

    fn book(words: std::ops::Range<u32>, images: usize) -> Variant {
        make(words, images, "", "")
    }

    #[test]
    fn only_real_pictures() {
        let small = Variant::new(b"<FictionBook><body><image l:href='#a'/><p>x</p></body><binary id='a'>AAAA</binary></FictionBook>");
        let unused = Variant::new(format!("<FictionBook><body><p>x</p></body><binary id='a'>{}</binary></FictionBook>", "A".repeat(9000)).as_bytes());
        assert_eq!((small.images, unused.images, book(0..10, 2).images), (0, 0, 2));
    }

    #[test]
    fn site_inserts_do_not_count() {
        let ads: String = (0..200).map(|i| format!("<p>Скачано с сайта flibusta, читайте также {i}</p>")).collect();
        let (clean, noisy) = (book(0..1000, 0), make(0..1000, 0, "", &ads));
        assert!(!noisy.better_than(&clean) && noisy.same_text(&clean));
    }

    #[test]
    fn preview_never_wins() {
        let preview = make(0..1000, 3, "", "<p>Конец ознакомительного фрагмента. Полную версию можно купить на ЛитРес.</p>");
        let full = book(0..1000, 0);
        assert!(full.better_than(&preview) && !preview.better_than(&full));
    }

    #[test]
    fn newer_version_wins() {
        let info = |v: &str| format!("<document-info><id>abc-1</id><version>{v}</version></document-info>");
        let (old, new) = (make(0..1040, 0, &info("1.0"), ""), make(0..1000, 0, &info("2.1"), ""));
        assert_eq!(new.better_reason(&old), Some(t("новее версия файла", "newer file version")));
        assert!(!old.better_than(&new));
    }

    #[test]
    fn quality_and_description_decide_ties() {
        let notes = make(0..1000, 0, "", "</body><body name='notes'><section><p>сноска</p></section>");
        assert!(notes.better_than(&book(0..1000, 0)));
        let described = make(0..1000, 0, "<title-info><annotation><p>о книге</p></annotation><sequence name='Цикл'/></title-info>", "");
        assert!(described.better_than(&book(0..1000, 0)) && !book(0..1000, 0).better_than(&described));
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
