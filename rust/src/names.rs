//! Куда положить книгу и как назвать файл.

use crate::fb2::Book;
use crate::genres;
use std::path::{Path, PathBuf};

pub const FOREIGN: &str = "Иностранные";
/// Сюда уходят файлы, которые заменил вариант получше, и убранные повторы. В индекс и поиск они не попадают.
pub const REPLACED: &str = "_Заменённые";
pub const CHECK: &str = "Проверить";
pub const NO_DESCRIPTION: &str = "_Без описания";
/// Книги, кодировку которых узнать не удалось: прочитать их, скорее всего, не получится.
pub const BAD_ENCODING: &str = "_Кодировка не распознана";
const NO_AUTHOR: &str = "Неизвестный автор";
/// Служебные «авторы», которые оставляют конвертеры и сборщики.
pub const JUNK_AUTHORS: &[&str] = &["computers", "fb2fix", "disclaimer", "unknown", "-", "- -"];
pub const UNKNOWN_AUTHORS: &[&str] = &["автор неизвестен", "неизвестный автор", "неизвестен", "аноним"];

pub fn is_cyrillic(c: char) -> bool {
    matches!(c, 'А'..='я' | 'Ё' | 'ё')
}

/// Первые n знаков строки (не байтов: русская буква занимает два байта).
fn first_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// Имя, которое примет Windows: без запретных знаков и не слишком длинное.
pub fn safe_name(s: &str, max: usize) -> String {
    let s: String = s.chars().map(|c| if c < ' ' || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = first_chars(&s, max).trim_end().trim_end_matches(['.', ' ']);
    let s = if s.is_empty() { "_" } else { s };
    let head = s.split('.').next().unwrap_or("").to_uppercase();
    let numbered = |p: &str| head.strip_prefix(p).is_some_and(|d| d.len() == 1 && ("1"..="9").contains(&d));
    if ["CON", "PRN", "AUX", "NUL"].contains(&head.as_str()) || numbered("COM") || numbered("LPT") {
        return format!("_{s}");
    }
    s.to_string()
}

/// Имя файла без папок. В имени книги из архива встречаются и «/», и «\».
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Имя файла без папок и расширения.
pub fn stem(path: &str) -> &str {
    let name = file_name(path);
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

pub fn is_russian(b: &Book) -> bool {
    if b.russian_text {
        return true; // язык в описании записан неверно, а текст русский
    }
    if !b.lang.is_empty() {
        return b.lang.starts_with("ru");
    }
    // язык не указан: решаем по кириллице в названии и авторе
    b.title.chars().chain(b.authors.iter().flat_map(|a| a.chars())).any(is_cyrillic)
}

/// Русская книга, а автор записан не кириллицей или служебный: нужно проверить руками.
fn suspicious_author(author: &str) -> bool {
    author != NO_AUTHOR
        && (JUNK_AUTHORS.contains(&author.trim().to_lowercase().as_str()) || !author.starts_with(is_cyrillic))
}

/// Папка-буква: первая буква фамилии, Ё считается как Е, не буква даёт «#».
fn letter_of(author: &str) -> String {
    if author == NO_AUTHOR {
        return "#".to_string();
    }
    match author.chars().next() {
        Some('Ё' | 'ё') => "Е".to_string(),
        Some(ch) if ch.is_alphabetic() => ch.to_uppercase().to_string(),
        _ => "#".to_string(),
    }
}

fn author_of(b: &Book) -> &str {
    let a = b.authors.first().map_or(NO_AUTHOR, |a| a.as_str());
    if UNKNOWN_AUTHORS.contains(&a.trim().to_lowercase().as_str()) {
        NO_AUTHOR
    } else {
        a
    }
}

/// В какой раздел попадёт книга.
pub fn section_of(book: Option<&Book>) -> &'static str {
    match book {
        None => NO_DESCRIPTION,
        Some(b) if !is_russian(b) => FOREIGN,
        Some(b) if suspicious_author(author_of(b)) => CHECK,
        Some(b) => genres::group(&b.genres),
    }
}

/// Путь книги внутри библиотеки.
pub fn target_path(section: &str, book: Option<&Book>, src_name: &str) -> PathBuf {
    let Some(b) = book.filter(|_| section != BAD_ENCODING) else {
        return PathBuf::from(safe_name(section, 80)).join(safe_name(file_name(src_name), 80));
    };
    folder(section, b).join(usual_file(b, src_name))
}

/// Папка книги в разделе: буква и автор.
pub fn folder(section: &str, b: &Book) -> PathBuf {
    let mut p = PathBuf::from(safe_name(section, 80));
    let author = author_of(b); // книги соавторов кладём к первому автору
    if section != FOREIGN && section != CHECK {
        p.push(letter_of(author));
    }
    p.push(safe_name(author, 80));
    p
}

/// Обычное имя файла: название и год.
pub fn usual_file(b: &Book, src_name: &str) -> String {
    let title = if b.title.is_empty() { stem(src_name) } else { &b.title };
    book_name(title, &[&b.year]) + ".fb2"
}

/// Имя файла: длинное название укорачивается, а год и издательство в конце остаются.
fn book_name(title: &str, extra: &[&str]) -> String {
    let tail = extra.iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ");
    if tail.is_empty() {
        return safe_name(title, 100);
    }
    safe_name(&format!("{} {}", safe_name(title, 100), safe_name(&tail, 40)), 145)
}

/// Имена для другого издания, если обычное занято: с годом издания, потом с издательством.
pub fn edition_names(dest: &Path, book: Option<&Book>) -> Vec<PathBuf> {
    let Some(b) = book else { return Vec::new() };
    let file = dest.file_name().unwrap_or_default().to_string_lossy();
    let base = if b.title.is_empty() { stem(&file) } else { &b.title };
    let mut names = Vec::new();
    if !b.pub_year.is_empty() {
        names.push(book_name(base, &[&b.pub_year]));
    }
    let year = if b.pub_year.is_empty() { &b.year } else { &b.pub_year };
    let translators = b.translators.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
    for extra in [&b.publisher, &translators] {
        if !extra.is_empty() {
            names.push(book_name(base, &[year, extra]));
        }
    }
    names.into_iter().map(|n| dest.with_file_name(n + ".fb2")).collect()
}

/// Все разделы библиотеки в порядке для выбора.
pub fn all_sections() -> Vec<&'static str> {
    let mut v = genres::all();
    v.extend([genres::NO_GENRE, genres::OTHER_GENRE, FOREIGN, CHECK, NO_DESCRIPTION, BAD_ENCODING]);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name(" Кто?  Где: ... ", 80), "Кто_ Где_");
        assert_eq!(safe_name("con.txt", 80), "_con.txt");
        assert_eq!(safe_name("COM1", 80), "_COM1");
        assert_eq!(safe_name("...", 80), "_");
        assert_eq!(safe_name(&"я".repeat(200), 100).chars().count(), 100);
        assert_eq!(book_name("Основание", &["1951"]), "Основание 1951");
        assert_eq!(stem("a.zip/кн.1.fb2"), "кн.1");
        assert_eq!(file_name("a.zip/кн.1.fb2"), "кн.1.fb2");
        assert_eq!(letter_of("Ёлкин"), "Е");
        assert_eq!(letter_of("123"), "#");
    }

    #[test]
    fn paths() {
        let mut b = Book {
            authors: vec!["Азимов Айзек".into()],
            title: "Основание".into(),
            year: "1951".into(),
            lang: "ru".into(),
            genres: vec!["sf".into()],
            ..Default::default()
        };
        let path = |b: &Book| target_path(section_of(Some(b)), Some(b), "1.fb2").to_string_lossy().replace('\\', "/");
        assert_eq!(path(&b), "Фантастика/А/Азимов Айзек/Основание 1951.fb2");
        b.authors = vec!["Asimov".into()];
        assert_eq!(path(&b), "Проверить/Asimov/Основание 1951.fb2");
        b.lang = "en".into();
        assert_eq!(path(&b), "Иностранные/Asimov/Основание 1951.fb2");
    }
}
