//! Книги «18+»: как их узнать и где они лежат.
//! Сначала смотрим на жанр, а если он ничего не говорит, считаем откровенные слова в самом тексте.

use crate::fb2::{self, Book};
use crate::index::{Index, Result};
use crate::names;
use rayon::prelude::*;
use regex::Regex;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

/// Раздел и папка.
pub const SECTION: &str = "18+";

static HIDDEN: AtomicBool = AtomicBool::new(false);

/// Скрыть раздел: его книг не будет ни в поиске, ни в списках. Файлы остаются на месте.
pub fn set_hidden(on: bool) {
    HIDDEN.store(on, Ordering::Relaxed);
}

pub fn hidden() -> bool {
    HIDDEN.load(Ordering::Relaxed)
}

/// По чему узнали книгу.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sign {
    Text(f32), // откровенных слов на 100 тысяч знаков
    Genre,
}

const DENSE: f32 = 6.0; // столько откровенных слов на 100 тысяч знаков — уже «18+»
const DENSE_IF_WARNED: f32 = 3.0; // если об этом предупреждает и аннотация
const KINDS: usize = 4; // и слова должны быть разные: одно слово может повторяться и в обычной книге
const LONGEST: u64 = 16 << 20; // больше текста не читаем

/// В этих разделах те же слова стоят в медицинских, научных и детских книгах, поэтому смотрим только на жанр.
const NOT_BY_TEXT: &[&str] = &[
    "Наука и образование", "Дом и семья", "Документальная литература", "Религия и эзотерика", "Справочная литература", "Бизнес и экономика",
    "Компьютеры и интернет", "Детская литература", "Искусство", "Военное дело", "Старинная литература", "Периодика", "Спорт",
];
/// Эти разделы не трогаем совсем.
const SKIP: &[&str] = &[SECTION, names::FOREIGN, names::NO_DESCRIPTION, names::BAD_ENCODING];

static GENRE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"erot|эроти|porn|порн|bdsm|бдсм|hentai|хентай|18\+|nc-17|sexual_perv|^adult$").unwrap());
static KEYWORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<(?:\w+:)?keywords\b[^>]*>(.*?)</").unwrap());
static KEYWORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"эроти|порно|бдсм|bdsm|хентай|hentai").unwrap());
static WARNING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"18\s?\+|\+\s?18|nc-?17|эротик|эротич|порно|бдсм|bdsm|хентай|только для взрослых|строго 18|(?:откровенн|постельн|сексуальн)\S* (?:сцен|постел)").unwrap()
});
/// Начала откровенных слов.
const WORDS: &[&str] = &[
    "пенис", "фаллос", "влагалищ", "вагин", "клитор", "промежност", "оргазм", "сперм", "эрекци", "эрегир", "минет", "куннилинг", "мастурб", "анальн", "трахн", "траха",
    "эякул", "ягодиц", "лобк", "сосок", "соски", "сосков", "соскам", "соску",
];

/// Видно ли по жанру и ключевым словам. head — начало файла.
fn by_genre(book: &Book, head: &str) -> bool {
    book.genres.iter().any(|g| GENRE.is_match(&g.to_lowercase())) || KEYWORDS.captures(head).is_some_and(|c| KEYWORD.is_match(&c[1].to_lowercase()))
}

/// Откровенных слов на 100 тысяч знаков. Разных слов мало — ноль.
fn density(text: &str) -> f32 {
    let body = &text[text.find("<body").or_else(|| text.find(":body")).unwrap_or(0)..];
    let (mut chars, mut found, mut kinds, mut in_tag) = (0u32, 0u32, 0u32, false);
    let mut word = String::new();
    for c in body.chars().chain([' ']) {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => chars += !in_tag as u32,
        }
        if names::is_cyrillic(c) && !in_tag {
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            let known = |w: &&str| word.starts_with(*w);
            if let Some(i) = WORDS.iter().position(|w| known(&w)).filter(|_| !word.starts_with("спермац")) {
                found += 1;
                kinds |= 1 << i;
            }
            word.clear();
        }
    }
    if chars < 1000 || (kinds.count_ones() as usize) < KINDS {
        return 0.0;
    }
    found as f32 * 100_000.0 / chars as f32
}

/// Книга «18+»? section — раздел, куда она попала бы без этого. text отдаёт файл без картинок, он нужен не всегда.
fn sign(section: &str, book: &Book, head: &[u8], text: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<Option<Sign>> {
    if SKIP.contains(&section) {
        return Ok(None);
    }
    if by_genre(book, &fb2::decode(head)) {
        return Ok(Some(Sign::Genre));
    }
    if NOT_BY_TEXT.contains(&section) {
        return Ok(None);
    }
    let warned = WARNING.is_match(&book.annotation.to_lowercase());
    let d = density(&fb2::decode(&text()?));
    Ok((d >= if warned { DENSE_IF_WARNED } else { DENSE }).then_some(Sign::Text(d)))
}

const IMAGES: &[u8] = b"<binary";

fn images_at(raw: &[u8]) -> Option<usize> {
    // «<» встречается редко, поэтому так быстрее, чем сравнивать с каждого места
    (0..raw.len().saturating_sub(IMAGES.len() - 1)).find(|&i| raw[i] == b'<' && raw[i..].starts_with(IMAGES))
}

/// То же для книги, которая уже прочитана целиком.
pub fn check(section: &str, book: &Book, raw: &[u8]) -> bool {
    let end = images_at(raw).unwrap_or(raw.len()).min(LONGEST as usize);
    matches!(sign(section, book, fb2::head(raw), || Ok(raw[..end].to_vec())), Ok(Some(_)))
}

/// То же для файла на диске. Картинки не читаются: они в конце файла и занимают больше всего места.
pub fn check_file(section: &str, path: &Path) -> io::Result<Option<Sign>> {
    let mut file = std::fs::File::open(path)?;
    let mut raw = Vec::new();
    file.by_ref().take(fb2::HEAD_LIMIT as u64).read_to_end(&mut raw)?;
    let Some(book) = fb2::parse(&raw) else { return Ok(None) };
    let head = fb2::head(&raw).to_vec();
    sign(section, &book, &head, move || {
        let mut from = 0;
        loop {
            if let Some(i) = images_at(&raw[from..]) {
                raw.truncate(from + i);
                return Ok(raw);
            }
            from = raw.len().saturating_sub(IMAGES.len());
            let more = file.by_ref().take(512 * 1024).read_to_end(&mut raw)?;
            if more == 0 || raw.len() as u64 > LONGEST {
                return Ok(raw);
            }
        }
    })
}

/// Найденная книга.
#[derive(Debug, Clone)]
pub struct Found {
    pub path: String,
    pub title: String, // автор и название
    pub section: String,
    pub sign: Sign,
}

#[derive(Debug, Clone, Default)]
pub struct Search {
    pub books: Vec<Found>, // сначала сомнительные
    pub stopped: bool,     // просмотрена не вся библиотека
}

/// Ищет книги «18+» во всей библиотеке, ничего не меняя. Книги, раздел которых выбрали вы сами, не предлагает.
pub fn search(ix: &Index, progress: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> Result<Search> {
    let (root, kept) = (ix.library(), ix.kept()?);
    let books: Vec<_> = ix.titles()?.into_iter().filter(|b| !SKIP.contains(&b.section.as_str()) && !kept.contains(&b.path)).collect();
    let mut out = Search::default();
    for (i, part) in books.chunks(512).enumerate() {
        if stop() {
            out.stopped = true;
            break;
        }
        progress(i * 512, books.len());
        let signs: Vec<_> = part.par_iter().map(|b| check_file(&b.section, &root.join(&b.path)).ok().flatten()).collect();
        for (b, sign) in part.iter().zip(signs) {
            if let Some(sign) = sign {
                out.books.push(Found { sign, ..b.clone() });
            }
        }
    }
    let order = |f: &Found| if let Sign::Text(d) = f.sign { d } else { f32::MAX };
    out.books.sort_by(|a, b| order(a).total_cmp(&order(b)));
    Ok(out)
}

/// Куда писать список перенесённых книг: он лежит в самом разделе, чтобы не быть на виду.
pub fn free_list(root: &Path) -> io::Result<std::path::PathBuf> {
    let dir = root.join(SECTION);
    std::fs::create_dir_all(&dir)?;
    Ok(crate::sift::free_name(&dir, "_Откуда собрано"))
}

/// Раскладывать ли новые книги в «18+» сразу: да, если вы уже собрали этот раздел.
pub fn in_use(root: &Path) -> bool {
    root.join(SECTION).is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(genre: &str, note: &str, text: &str) -> Vec<u8> {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><description><title-info><genre>{genre}</genre><book-title>а</book-title>\
             <annotation><p>{note}</p></annotation></title-info></description><body><p>{text}</p></body><binary>оргазм</binary></FictionBook>"
        )
        .into_bytes()
    }

    #[test]
    fn by_genre_and_text() {
        let is = |section: &str, raw: &[u8]| check(section, &fb2::parse(raw).unwrap(), raw);
        let filler = "обычные слова рассказа ".repeat(2000); // 46 тысяч знаков
        let some = |n: usize| format!("{filler}{}", ["оргазм ", "ягодицы ", "сосок ", "трахать "].iter().cycle().take(n).copied().collect::<String>());
        assert!(is("Любовные романы", &book("love_erotica", "", &filler)));
        assert!(!is("Любовные романы", &book("love_contemporary", "", &filler)));
        assert!(is("Проза", &book("prose", "", &some(4))));
        assert!(!is("Наука и образование", &book("sci_medicine", "", &some(40)))); // справочник
        assert!(!is("Проза", &book("prose", "", &format!("{filler}{}", "ягодицы ".repeat(40))))); // слово одно и то же
        assert!(!is("Проза", &book("prose", "18+", &filler))); // пометка без откровенного текста ничего не значит
        assert!(!is("Проза", &book("young_adult", "", "присоски и страхи, минута")));
        assert!(!is(SECTION, &book("love_erotica", "", "")));
    }
}
