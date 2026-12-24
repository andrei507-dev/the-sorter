//! Исправление книги в библиотеке: автор, название, серия, год, жанр и аннотация вписываются в сам файл fb2.
//! Меняются только нужные байты описания, остальная книга остаётся такой же до последнего знака.

use crate::fb2::{self, Book};
use crate::index::{self, Index};
use crate::lang::t;
use crate::{genres, names, sorting};
use regex::bytes::Regex;
use sha1::{Digest, Sha1};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

type Result<T> = index::Result<T>;

/// Что исправить. None — оставить как есть.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub author: Option<String>, // фамилия впереди, несколько авторов через точку с запятой
    pub title: Option<String>,
    pub series: Option<String>, // пустая строка убирает серию
    pub num: Option<String>,    // номер в серии, пустая строка убирает номер
    pub year: Option<String>,
    pub annotation: Option<String>, // каждый абзац с новой строки, пустая строка убирает аннотацию
    pub section: Option<String>, // жанр, то есть раздел библиотеки
}

impl Change {
    /// Новые исправления поверх прежних.
    fn over(self, old: Change) -> Change {
        Change {
            num: if self.series.as_deref() == Some("") { None } else { self.num.or(old.num) },
            author: self.author.or(old.author),
            title: self.title.or(old.title),
            series: self.series.or(old.series),
            year: self.year.or(old.year),
            annotation: self.annotation.or(old.annotation),
            section: self.section.or(old.section),
        }
    }

    /// Каким станет описание книги. Жанр не трогаем: кодов у него может быть несколько.
    fn expected(&self, old: &Book) -> Book {
        let mut b = old.clone();
        let set = |to: &mut String, new: &Option<String>| {
            if let Some(n) = new {
                *to = n.clone();
            }
        };
        if let Some(a) = &self.author {
            b.authors = authors(a);
        }
        set(&mut b.title, &self.title);
        set(&mut b.series, &self.series);
        set(&mut b.series_num, &self.num);
        if b.series.is_empty() && self.series.is_some() {
            b.series_num.clear();
        }
        set(&mut b.year, &self.year);
        set(&mut b.annotation, &self.annotation.as_deref().map(tidy));
        b
    }
}

/// «Стругацкий Аркадий; Стругацкий Борис» -> два автора.
fn authors(s: &str) -> Vec<String> {
    s.split(';').map(tidy).filter(|a| !a.is_empty()).collect()
}

/// Без лишних пробелов и служебных знаков.
pub fn tidy(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// То же для текста из нескольких абзацев, пустые строки не нужны.
pub fn tidy_lines(s: &str) -> String {
    s.lines().map(tidy).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Аннотация книги по абзацам.
pub fn annotation(path: &Path) -> io::Result<String> {
    Ok(fb2::annotation_lines(&sorting::read_head(path)?))
}

/// Запись об исправленной книге: по ней книгу можно вернуть, а сортировка узнаёт её исходник.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub change: Change,
    pub before: Vec<u8>, // описание книги до первого исправления
    pub digest: Vec<u8>, // отпечаток файла до исправления
    pub home: String,    // где книга лежала
}

// (?-u): образцы ищут прямо в байтах, кодировка книги не важна
static INFO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s-u)<((?:\w+:)?)title-info\b[^>]*>(.*?)</(?:\w+:)?title-info>").unwrap());
static GENRE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)<(?:\w+:)?genre\b[^>]*>.*?</(?:\w+:)?genre>").unwrap());
static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)<(?:\w+:)?date\b(?:[^>]*/>|[^>]*>.*?</(?:\w+:)?date>)").unwrap());
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)<(?:\w+:)?author\b[^>]*>.*?</(?:\w+:)?author>").unwrap());
static TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s-u)<(?:\w+:)?book-title\b(?:[^>]*/>|[^>]*>.*?</(?:\w+:)?book-title>)").unwrap());
static ANNOTATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s-u)<(?:\w+:)?annotation\b(?:[^>]*/>|[^>]*>.*?</(?:\w+:)?annotation>)").unwrap());
static SERIES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)</?(?:\w+:)?sequence\b[^>]*>").unwrap());
static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s-u)\bname\s*=\s*(?:"[^"]*"|'[^']*')"#).unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s-u)\bnumber\s*=\s*(?:"[^"]*"|'[^']*')"#).unwrap());
/// После чего в описании по правилам fb2 стоит дата.
static BEFORE_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s-u)</(?:\w+:)?(?:book-title|annotation|keywords)>|<(?:\w+:)?keywords\b[^>]*/>").unwrap());

fn fail<T>(ru: &'static str, en: &'static str) -> Result<T> {
    Err(t(ru, en).into())
}

/// Где в файле описание книги и с какой приставкой записаны теги («fb:» или пусто).
fn info(raw: &[u8]) -> Option<(Range<usize>, String)> {
    let c = INFO.captures(&raw[..raw.len().min(fb2::HEAD_LIMIT)])?;
    Some((c.get(2)?.range(), String::from_utf8_lossy(&c[1]).into_owned()))
}

fn splice(raw: &[u8], at: Range<usize>, new: &[u8]) -> Vec<u8> {
    [&raw[..at.start], new, &raw[at.end..]].concat()
}

/// Возвращает книге прежнее описание.
pub fn restore(raw: &[u8], before: &[u8]) -> Option<Vec<u8>> {
    Some(splice(raw, info(raw)?.0, before))
}

/// Описание книги, каким его надо запомнить до исправления.
pub fn description(raw: &[u8]) -> Option<Vec<u8>> {
    Some(raw[info(raw)?.0].to_vec())
}

/// Текст для записи в книгу. Русские буквы записаны номерами: так они не зависят от кодировки книги.
fn escape(s: &str) -> String {
    let plain = |c: char| c.is_ascii() && !"&<>\"'".contains(c);
    s.chars().map(|c| if plain(c) { c.to_string() } else { format!("&#{};", c as u32) }).collect()
}

/// Прежние авторы, которые остались, не переписываются: у них могут быть отчество, сайт и другое.
fn set_authors(desc: &[u8], tag: &str, old: &[String], new: &[String]) -> Option<Vec<u8>> {
    let places: Vec<Range<usize>> = AUTHOR.find_iter(desc).map(|m| m.range()).collect();
    if places.len() != old.len() {
        return None;
    }
    let one = |name: &String| match old.iter().position(|o| o == name) {
        Some(i) => desc[places[i].clone()].to_vec(),
        None => match name.split_once(' ') {
            Some((last, first)) => format!(
                "<{tag}author><{tag}first-name>{}</{tag}first-name><{tag}last-name>{}</{tag}last-name></{tag}author>",
                escape(first),
                escape(last)
            ),
            None => format!("<{tag}author><{tag}nickname>{}</{tag}nickname></{tag}author>", escape(name)),
        }
        .into_bytes(),
    };
    // авторов в книге нет — место для них сразу после жанров
    let start = places.first().map_or_else(|| GENRE.find_iter(desc).last().map_or(0, |m| m.end()), |p| p.start);
    let mut out = [&desc[..start], &new.iter().map(one).collect::<Vec<_>>().concat()].concat();
    let mut at = start;
    for p in &places {
        out.extend_from_slice(&desc[at..p.start]);
        at = p.end;
    }
    out.extend_from_slice(&desc[at..]);
    Some(out)
}

fn set_title(desc: &[u8], tag: &str, title: &str) -> Vec<u8> {
    let new = format!("<{tag}book-title>{}</{tag}book-title>", escape(title)).into_bytes();
    if let Some(m) = TITLE.find(desc) {
        return splice(desc, m.range(), &new);
    }
    let after = AUTHOR.find_iter(desc).last().or_else(|| GENRE.find_iter(desc).last());
    let at = after.map_or(0, |m| m.end());
    splice(desc, at..at, &new)
}

fn set_annotation(desc: &[u8], tag: &str, text: &str) -> Vec<u8> {
    if text.is_empty() {
        return ANNOTATION.replace_all(desc, &b""[..]).into_owned();
    }
    let lines: Vec<String> = text.lines().map(|l| format!("<{tag}p>{}</{tag}p>", escape(l))).collect();
    let new = format!("<{tag}annotation>{}</{tag}annotation>", lines.join("\n")).into_bytes();
    if let Some(m) = ANNOTATION.find(desc) {
        return splice(desc, m.range(), &new);
    }
    // по правилам fb2 аннотация стоит сразу после названия
    let after = [&*TITLE, &*AUTHOR, &*GENRE].into_iter().find_map(|r| r.find_iter(desc).last());
    let at = after.map_or(0, |m| m.end());
    splice(desc, at..at, &new)
}

/// Меняет первую серию книги. Пустое название убирает все.
fn set_series(desc: &[u8], tag: &str, name: Option<&str>, num: Option<&str>) -> Vec<u8> {
    if name == Some("") {
        return SERIES.replace_all(desc, &b""[..]).into_owned();
    }
    let place = SERIES.find(desc).map_or(desc.len()..desc.len(), |m| m.range()); // серия стоит в описании последней
    let was = &desc[place.clone()];
    let keep = |r: &Regex| r.find(was).map(|m| m.as_bytes().to_vec());
    let attr = |key: &str, new: Option<&str>, r: &Regex| match new {
        Some("") => None,
        Some(n) => Some(format!("{key}=\"{}\"", escape(n)).into_bytes()),
        None => keep(r),
    };
    let mut new = format!("<{tag}sequence").into_bytes();
    for a in [attr("name", name, &NAME), attr("number", num, &NUMBER)].into_iter().flatten() {
        new.push(b' ');
        new.extend(a);
    }
    new.extend_from_slice(if was.is_empty() || was.ends_with(b"/>") { b"/>" } else { b">" });
    splice(desc, place, &new)
}

fn set_year(desc: &[u8], tag: &str, year: &str) -> Vec<u8> {
    let date = format!("<{tag}date>{year}</{tag}date>").into_bytes();
    if let Some(m) = DATE.find(desc) {
        return splice(desc, m.range(), &date);
    }
    let at = BEFORE_DATE.find_iter(desc).last().map_or(desc.len(), |m| m.end());
    splice(desc, at..at, &date)
}

/// Выбранный жанр становится первым, а коды прежнего раздела убираются. Остальные жанры книги остаются.
fn set_genre(desc: &[u8], tag: &str, codes: &[String], section: &str) -> Option<Vec<u8>> {
    let places: Vec<Range<usize>> = GENRE.find_iter(desc).map(|m| m.range()).collect();
    if places.len() != codes.len() {
        return None;
    }
    let group = |c: &String| genres::group(std::slice::from_ref(c));
    let old = genres::group(codes);
    let ready = codes.iter().position(|c| group(c) == section); // такой жанр у книги уже есть, но не первый
    let first = match ready {
        Some(i) => desc[places[i].clone()].to_vec(),
        None => format!("<{tag}genre>{}</{tag}genre>", genres::code(section)?).into_bytes(),
    };
    let known = old != genres::OTHER_GENRE && old != genres::NO_GENRE;
    let start = places.first().map_or(0, |p| p.start);
    let mut out = [&desc[..start], &first].concat();
    let mut at = start;
    for (i, place) in places.iter().enumerate() {
        out.extend_from_slice(&desc[at..place.start]);
        // отметка узкого жанра увела бы книгу из выбранного раздела
        let narrower = genres::leads_narrower(section, &codes[i]);
        if ready != Some(i) && !(known && group(&codes[i]) == old) && !narrower {
            out.extend_from_slice(&desc[place.clone()]);
        }
        at = place.end;
    }
    out.extend_from_slice(&desc[at..]);
    Some(out)
}

/// Вписывает исправления. Ошибка, если после правки книга читается не так, как задумано.
pub fn patch(raw: &[u8], change: &Change) -> Result<Vec<u8>> {
    let (Some(old), Some((at, tag))) = (fb2::parse(raw), info(raw)) else {
        return fail("у книги нет описания, исправить его нельзя", "the book has no description to edit");
    };
    if change.year.as_ref().is_some_and(|y| y.len() != 4 || !y.bytes().all(|b| b.is_ascii_digit())) {
        return fail("год нужно записать четырьмя цифрами", "the year must be four digits");
    }
    if change.author.as_ref().is_some_and(|a| authors(a).is_empty()) {
        return fail("автор не может быть пустым", "the author cannot be empty");
    }
    if change.title.as_ref().is_some_and(|s| s.is_empty()) {
        return fail("название не может быть пустым", "the title cannot be empty");
    }
    let expected = change.expected(&old);
    if change.num.as_ref().is_some_and(|n| !n.bytes().all(|b| b.is_ascii_digit()) || (!n.is_empty() && expected.series.is_empty())) {
        return fail("номер записывается цифрами и только вместе с серией", "the number must be digits and needs a series");
    }
    let mut desc = raw[at.clone()].to_vec();
    if change.author.is_some() {
        desc = match set_authors(&desc, &tag, &fb2::all_authors(raw), &expected.authors) {
            Some(d) => d,
            None => return fail("не удалось вписать автора в эту книгу", "could not write the author into this book"),
        };
    }
    if let Some(s) = &change.title {
        desc = set_title(&desc, &tag, s);
    }
    if let Some(s) = &change.annotation {
        desc = set_annotation(&desc, &tag, s);
    }
    if change.series.is_some() || change.num.is_some() {
        desc = set_series(&desc, &tag, change.series.as_deref(), change.num.as_deref());
    }
    if let Some(y) = &change.year {
        desc = set_year(&desc, &tag, y);
    }
    if let Some(s) = change.section.as_ref().filter(|s| genres::group(&old.genres) != s.as_str()) {
        desc = match set_genre(&desc, &tag, &old.genres, s) {
            Some(d) => d,
            None => return fail("не удалось вписать жанр в эту книгу", "could not write the genre into this book"),
        };
    }
    let new = splice(raw, at, &desc);
    // проверяем: изменилось только то, что просили
    let Some(got) = fb2::parse(&new) else { return fail("не удалось исправить описание", "could not edit the description") };
    let genre = match &change.section {
        Some(s) => genres::group(&got.genres) == s.as_str(),
        None => got.genres == old.genres,
    };
    if !genre || (Book { genres: old.genres.clone(), ..got }) != expected {
        return fail("не удалось исправить описание, книга оставлена как была", "could not edit the description, the book is left as it was");
    }
    Ok(new)
}

fn lower(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn taken(root: &Path, p: &Path, now: &Path) -> bool {
    lower(p) != lower(now) && root.join(p).exists()
}

/// Свободное имя: само p, имена другого издания, потом « 2», « 3»…
pub(crate) fn free(root: &Path, p: PathBuf, now: &Path, book: Option<&Book>) -> PathBuf {
    if !taken(root, &p, now) {
        return p;
    }
    if let Some(x) = names::edition_names(&p, book).into_iter().find(|x| !taken(root, x, now)) {
        return x;
    }
    let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let numbers = (2..).map(|n| p.with_file_name(format!("{} {n}.fb2", names::stem(&file))));
    numbers.into_iter().find(|x| !taken(root, x, now)).unwrap_or(p)
}

/// Куда переедет книга. Имя, которое дали вы сами, и прежняя папка без нужды не меняются.
fn destination(root: &Path, now: &Path, old: &Book, new: &Book, change: &Change) -> PathBuf {
    let file = now.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let usual = !old.title.is_empty() && names::usual_file(old, &file).to_lowercase() == file.to_lowercase();
    let name = if usual || change.title.is_some() { names::usual_file(new, &file) } else { file };
    let here = now.iter().next().unwrap_or_default().to_string_lossy();
    let folder = match &change.section {
        Some(s) => names::folder(s, new),
        // автор теперь записан как надо, проверять больше нечего
        None if change.author.is_some() && here == names::CHECK => names::folder(names::section_of(Some(new)), new),
        None if change.author.is_some() => names::folder(&here, new),
        None => now.parent().unwrap_or(Path::new("")).to_path_buf(),
    };
    free(root, folder.join(name), now, Some(new))
}

/// Создаёт папку книги. Если такая уже есть, но записана другими буквами («кузнецов» и «Кузнецов»), путь берётся как на диске.
pub(crate) fn make_folder(root: &Path, dest: &Path) -> io::Result<PathBuf> {
    let dir = dest.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(root.join(dir))?;
    let real = || Some(root.join(dir).canonicalize().ok()?.strip_prefix(root.canonicalize().ok()?).ok()?.join(dest.file_name()?));
    Ok(real().unwrap_or_else(|| dest.to_path_buf()))
}

/// Кладёт новые байты и переносит файл. Если что-то не вышло, книга остаётся прежней.
fn store(ix: &mut Index, path: &str, dest: &Path, raw: &[u8], new: &[u8], edit: Option<&Edit>) -> Result<String> {
    let root = ix.library().to_path_buf();
    let dest = make_folder(&root, dest)?;
    let (from, to) = (root.join(path), root.join(&dest));
    let to_name = dest.to_string_lossy().into_owned();
    sorting::write_book(&from, new)?;
    let moved = ix.moved(path, &to_name, &from, edit, || if from == to { Ok(()) } else { std::fs::rename(&from, &to) });
    if let Err(e) = moved {
        if !from.exists() && to.exists() {
            std::fs::rename(&to, &from)?;
        }
        sorting::write_book(&from, raw)?;
        return Err(e);
    }
    // списки серий лежат рядом с книгами; их неудача книгу не портит
    let (old_dir, new_dir) = (from.parent().unwrap_or(&root), to.parent().unwrap_or(&root));
    let series = |raw| fb2::parse(raw).map(|b| b.series).unwrap_or_default();
    let (was, now) = (series(raw), series(new));
    if !now.is_empty() {
        let _ = sorting::renew_series(new_dir, &now);
    }
    if !was.is_empty() && (was != now || lower(old_dir) != lower(new_dir)) {
        let _ = sorting::renew_series(old_dir, &was);
    }
    // пустые папки автора и буквы больше не нужны; непустую папку Windows удалить не даст
    let mut dir = old_dir;
    while dir != root && std::fs::remove_dir(dir).is_ok() {
        let Some(up) = dir.parent() else { break };
        dir = up;
    }
    Ok(to_name)
}

/// Исправляет книгу библиотеки. Возвращает её новый путь внутри библиотеки.
pub fn apply(ix: &mut Index, path: &str, change: &Change) -> Result<String> {
    let mut change = change.clone();
    for s in [&mut change.author, &mut change.title, &mut change.series].into_iter().flatten() {
        *s = tidy(s);
    }
    if let Some(s) = &mut change.annotation {
        *s = tidy_lines(s);
    }
    if let Some(s) = &mut change.section {
        *s = genres::find_or_new(s)?.to_string(); // новый жанр появляется вместе с первой книгой
    }
    let raw = with_description(std::fs::read(ix.library().join(path))?, names::stem(path));
    let new = patch(&raw, &change)?;
    let (Some(old_book), Some(new_book)) = (fb2::parse(&raw), fb2::parse(&new)) else {
        return fail("у книги нет описания, исправить его нельзя", "the book has no description to edit");
    };
    let dest = destination(ix.library(), Path::new(path), &old_book, &new_book, &change);
    let mut edit = match ix.edit(path)? {
        Some(e) => e, // книгу уже исправляли: помним самое первое состояние
        None => Edit {
            change: Change::default(),
            before: description(&raw).unwrap_or_default(),
            digest: Sha1::digest(&raw).to_vec(),
            home: path.to_string(),
        },
    };
    edit.change = change.over(edit.change);
    store(ix, path, &dest, &raw, &new, Some(&edit))
}

/// Книга, которую можно исправить. Если описание стоит за картинками, картинки уходят в конец файла.
/// Если описания нет совсем, появляется пустое: только название файла и язык.
/// Дальше таким файл и считается «прежним»: к нему возвращает «Вернуть как было».
fn with_description(raw: Vec<u8>, stem: &str) -> Vec<u8> {
    if info(&raw).is_some() {
        return raw;
    }
    if let Some(moved) = fb2::binaries_last(&raw) {
        return moved;
    }
    if fb2::has_title_info(&raw) {
        return raw; // описание есть, но прочитать его не получилось: не трогаем
    }
    // описание без title-info: дописываем title-info в него; описания нет — ставим его первым в книге
    static DESC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)<((?:\w+:)?)description\b[^>]*>").unwrap());
    static OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s-u)<((?:\w+:)?)FictionBook\b[^>]*>").unwrap());
    let (inside, c) = match DESC.captures(&raw) {
        Some(c) => (true, c),
        None => match OPEN.captures(&raw) {
            Some(c) => (false, c),
            None => return raw,
        },
    };
    let (at, tag) = (c.get(0).map_or(0, |m| m.end()), String::from_utf8_lossy(&c[1]).into_owned());
    let info = format!("<{tag}title-info><{tag}book-title>{}</{tag}book-title><{tag}lang>ru</{tag}lang></{tag}title-info>", escape(stem));
    let new = if inside { info } else { format!("<{tag}description>{info}</{tag}description>") };
    splice(&raw, at..at, new.as_bytes())
}

/// Возвращает книгу такой, какой она была до исправлений, и на прежнее место.
pub fn undo(ix: &mut Index, path: &str) -> Result<String> {
    let Some(edit) = ix.edit(path)? else { return fail("эту книгу не исправляли", "this book was not edited") };
    let raw = std::fs::read(ix.library().join(path))?;
    let Some(new) = restore(&raw, &edit.before).filter(|n| Sha1::digest(n).as_slice() == edit.digest) else {
        return fail("файл книги с тех пор изменился, вернуть прежний вариант нельзя", "the book file has changed since, it cannot be restored");
    };
    let dest = free(ix.library(), PathBuf::from(&edit.home), Path::new(path), fb2::parse(&new).as_ref());
    store(ix, path, &dest, &raw, &new, None)
}

/// Буквы, которые прочли не в той кодировке: «РђР»РµСЃСЊ» вместо «Алесь».
fn garbled(s: &str) -> bool {
    static PAIR: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new("[РСТ][°±²³µ¶·‚ѓ„…†‡€‰‹›ђ‘’“”•–—™љњќћџЎўЈ¤Ґ¦§©Є«¬®Ї´іґ№є»јЅѕїЂЃЉЊЌЋЏ]").unwrap()
    });
    PAIR.find_iter(s).count() >= 2
}

/// Возвращает словам прежние буквы, если это получается без потерь.
fn ungarble(s: &str) -> String {
    let one = |w: &str| {
        let (bytes, _, bad) = encoding_rs::WINDOWS_1251.encode(w);
        let fixed = (!bad && garbled(w)).then(|| String::from_utf8(bytes.into_owned()).ok()).flatten();
        fixed.unwrap_or_else(|| w.to_string())
    };
    s.split(' ').map(one).collect::<Vec<_>>().join(" ")
}

/// Книга с испорченным именем: где лежит, куда её переложить и, если испорчено и само описание, правильное название.
#[derive(Debug, Clone, PartialEq)]
pub struct Broken {
    pub path: String,
    pub dest: String,
    pub title: Option<String>,
}

/// Книги, которым прежняя ошибка чтения испортила имя файла или папки. Сам текст у них обычно цел.
pub fn broken(ix: &Index) -> Result<Vec<Broken>> {
    let mut out = Vec::new();
    for (path, _, _, _) in ix.catalog()? {
        if !garbled(&path) {
            continue;
        }
        let Some(book) = fb2::parse(&sorting::read_head(&ix.library().join(&path))?) else { continue };
        let title = garbled(&book.title).then(|| ungarble(&book.title)).filter(|t| !garbled(t));
        let new = Book { title: title.clone().unwrap_or_else(|| book.title.clone()), ..book.clone() };
        if garbled(&new.title) || new.authors.iter().any(|a| garbled(a)) {
            continue; // как исправить, неизвестно
        }
        let now = Path::new(&path);
        let here = now.iter().next().unwrap_or_default().to_string_lossy().into_owned();
        let section = if here == names::CHECK { names::section_of(Some(&new)).to_string() } else { here };
        let file = names::usual_file(&new, &names::file_name(&path));
        let dest = free(ix.library(), names::folder(&section, &new).join(file), now, Some(&new));
        out.push(Broken { path, dest: dest.to_string_lossy().into_owned(), title });
    }
    Ok(out)
}

/// Перекладывает книгу с испорченным именем. Возвращает её новый путь.
pub fn repair(ix: &mut Index, b: &Broken) -> Result<String> {
    if let Some(title) = &b.title {
        // описание тоже испорчено: исправляем как обычно, с возможностью вернуть
        return apply(ix, &b.path, &Change { title: Some(title.clone()), ..Default::default() });
    }
    let raw = std::fs::read(ix.library().join(&b.path))?;
    let edit = ix.edit(&b.path)?;
    let dest = free(ix.library(), PathBuf::from(&b.dest), Path::new(&b.path), fb2::parse(&raw).as_ref());
    store(ix, &b.path, &dest, &raw, &raw, edit.as_ref())
}

/// Лучший вариант исправленной книги: вписывает в него те же исправления, если их можно повторить.
pub fn repeat(old: &[u8], better: &[u8], edit: &Edit) -> Option<(Vec<u8>, Edit)> {
    let now = fb2::parse(old)?;
    let same = edit.change.expected(&now) == now
        && edit.change.section.as_ref().is_none_or(|s| genres::group(&now.genres) == s.as_str());
    if !same {
        return None; // в библиотеке уже другой файл
    }
    let new = patch(better, &edit.change).ok()?;
    let edit = Edit { before: description(better)?, digest: Sha1::digest(better).to_vec(), ..edit.clone() };
    Some((new, edit))
}

/// Какой книга была до исправлений.
pub fn original(edit: &Edit) -> Option<Book> {
    fb2::parse(&[b"<title-info>", &edit.before[..], b"</title-info>"].concat())
}

/// Можно ли исправить файл: есть ли у него описание.
pub fn editable(path: &Path) -> io::Result<bool> {
    Ok(info(&sorting::read_head(path)?).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Source;

    fn book(author: &str, title: &str, genres: &str, rest: &str, text: &str) -> Vec<u8> {
        let s = format!(
            "<?xml version=\"1.0\" encoding=\"windows-1251\"?><FictionBook><description><title-info>{genres}\
             <author><last-name>{author}</last-name></author><book-title>{title}</book-title>{rest}<lang>ru</lang>\
             <sequence name=\"Цикл\" number=\"1\"/></title-info></description><body>{text}</body></FictionBook>"
        );
        encoding_rs::WINDOWS_1251.encode(&s).0.into_owned()
    }

    #[test]
    fn description_behind_pictures_or_missing() {
        let pic = format!("<binary id=\"a.jpg\" content-type=\"image/jpeg\">{}</binary>", "A".repeat(fb2::HEAD_LIMIT));
        let desc = "<description><title-info><genre>sf</genre><author><first-name>Иван</first-name><last-name>Петров</last-name></author><book-title>Книга</book-title><lang>ru</lang></title-info></description>";
        let late = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook>{pic}{desc}<body><p>Текст</p></body></FictionBook>");
        assert!(fb2::parse(late.as_bytes()).is_none());
        let fixed = with_description(late.clone().into_bytes(), "x");
        assert_eq!(fixed.len(), late.len());
        assert_eq!(fb2::parse(&fixed).unwrap().title, "Книга");
        assert!(String::from_utf8(fixed).unwrap().ends_with("</binary></FictionBook>"));

        let none = "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><body><p>Текст</p></body></FictionBook>";
        let made = with_description(none.as_bytes().to_vec(), "Том 1");
        assert_eq!(fb2::parse(&made).unwrap().title, "Том 1");
        let change = Change { author: Some("Якан Вараu".into()), title: Some("Как стать тёмным владыкой".into()), year: Some("2016".into()), ..Default::default() };
        let done = fb2::parse(&patch(&made, &change).unwrap()).unwrap();
        assert_eq!((done.authors[0].as_str(), done.title.as_str(), done.year.as_str()), ("Якан Вараu", "Как стать тёмным владыкой", "2016"));
    }

    fn as_utf8(raw: &[u8]) -> Vec<u8> {
        fb2::decode(raw).replace("windows-1251", "utf-8").into_bytes()
    }

    fn change(year: &str, section: &str) -> Change {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Change { year: some(year), section: some(section), ..Default::default() }
    }

    #[test]
    fn writes_year_and_genre() {
        for date in ["", "<date/>", "<date value=\"1999-01-01\">1999</date>", "<date></date>"] {
            for (genres, left) in [
                ("", vec!["prose"]),
                ("<genre>sf</genre>", vec!["prose"]),
                ("<genre>sf</genre>\n<genre match=\"50\">prose_classic</genre><genre>humor</genre>", vec!["prose", "humor"]), // «Классическая проза» увела бы книгу из выбранной «Прозы»
                ("<genre>странный</genre>", vec!["prose", "странный"]),
            ] {
                let raw = book("Лем", "Солярис", genres, date, "<p>а</p>");
                let new = patch(&raw, &change("1961", "Проза")).unwrap();
                let b = fb2::parse(&new).unwrap();
                assert_eq!((b.year.as_str(), b.genres, b.title.as_str()), ("1961", left.iter().map(|s| s.to_string()).collect(), "Солярис"));
                assert_eq!(restore(&new, &description(&raw).unwrap()).unwrap(), raw);
            }
        }
        let raw = book("Лем", "Солярис", "", "", "");
        assert!(patch(&raw, &change("61", "")).is_err());
        assert!(patch(b"<FictionBook></FictionBook>", &change("1961", "")).is_err());
    }

    #[test]
    fn writes_author_title_and_series() {
        let some = |s: &str| Some(s.to_string());
        let sample = |author: &str, title: &str, series: &str| {
            let s = format!(
                "<?xml version=\"1.0\" encoding=\"windows-1251\"?><FictionBook><title-info><genre>sf</genre>{author}{title}<lang>ru</lang>{series}</title-info></FictionBook>"
            );
            encoding_rs::WINDOWS_1251.encode(&s).0.into_owned()
        };
        let full = "<author><first-name>Аркадий</first-name><middle-name>Натанович</middle-name><last-name>Стругацкий</last-name></author>";
        for author in ["", "<author/>", "<author><last-name>Лем</last-name></author>", full] {
            for title in ["", "<book-title/>", "<book-title>Собор</book-title>"] {
                for (series, num) in [("", ""), ("<sequence name='А' number='7'/>", "7"), ("<sequence number=\"3\"><sequence name=\"Б\"/></sequence>", "3")] {
                    let raw = sample(author, title, series);
                    let c = Change {
                        author: some("Стругацкий Аркадий; Ник"),
                        title: some("«Пикник» <на> \"обочине\" & ещё 日本"),
                        series: some("Мир 'Полдня'"),
                        ..Default::default()
                    };
                    let new = patch(&raw, &c).unwrap();
                    let b = fb2::parse(&new).unwrap();
                    assert_eq!(b.authors, ["Стругацкий Аркадий", "Ник"]);
                    assert_eq!((b.title.as_str(), b.series.as_str(), b.series_num.as_str()), (c.title.as_deref().unwrap(), "Мир 'Полдня'", num));
                    let middle = encoding_rs::WINDOWS_1251.encode("Натанович").0.into_owned();
                    assert_eq!(new.windows(middle.len()).any(|w| w == &middle[..]), author == full); // отчество не потерялось
                    assert_eq!(restore(&new, &description(&raw).unwrap()).unwrap(), raw);
                    let none = patch(&new, &Change { series: some(""), ..Default::default() }).unwrap();
                    let b = fb2::parse(&none).unwrap();
                    assert_eq!((b.series.as_str(), b.series_num.as_str()), ("", ""));
                    let two = patch(&new, &Change { num: some("12"), ..Default::default() }).unwrap();
                    assert_eq!(fb2::parse(&two).unwrap().series_num, "12");
                }
            }
        }
        let raw = sample(full, "", "");
        for bad in [
            Change { author: some(" ; "), ..Default::default() },
            Change { title: some(""), ..Default::default() },
            Change { num: some("2"), ..Default::default() },
        ] {
            assert!(patch(&raw, &bad).is_err());
        }
    }

    #[test]
    fn finds_and_repairs_broken_names() {
        assert_eq!(ungarble("Эльфицид: РЎР»СѓР¶Р±Р°"), "Эльфицид: Служба");
        assert_eq!(ungarble("Р“Р°СћСЂС‹Р»РѕРІС–С‡ РЈР»Р°РґР·С–РјС–СЂ"), "Гаўрыловіч Уладзімір");
        assert!(!garbled("Ревизор: возвращение в СССР") && !garbled("Ромер Сакс"));
        let dir = std::env::temp_dir().join(format!("sorter-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = dir.join("lib");
        let put = |path: &str, author: &str, title: &str| {
            let full = lib.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            let s = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><description><title-info><genre>prose</genre><author><last-name>{author}</last-name></author>\
                 <book-title>{title}</book-title><lang>be</lang></title-info></description><body><p>Тэкст</p></body></FictionBook>"
            );
            std::fs::write(full, s).unwrap();
        };
        put(r"Проза\Р\РђР»РµСЃСЊ\РўСЌРєСЃС‚.fb2", "Алесь", "Тэкст");
        put(r"Проза\Б\Беренцев\Эльфицид_ РЎР»СѓР¶Р±Р°.fb2", "Беренцев", "Эльфицид: РЎР»СѓР¶Р±Р°");
        put(r"Проза\Р\Ромер\Спящий.fb2", "Ромер", "Спящий");
        let mut ix = Index::open(&lib).unwrap();
        ix.update(&|_, _| {}, &|| false).unwrap();
        ix.toggle_fav(r"Проза\Р\РђР»РµСЃСЊ\РўСЌРєСЃС‚.fb2").unwrap();
        let found = broken(&ix).unwrap();
        assert_eq!(found.len(), 2);
        let done: Vec<String> = found.iter().map(|b| repair(&mut ix, b).unwrap()).collect();
        assert_eq!(done, [r"Проза\А\Алесь\Тэкст.fb2", r"Проза\Б\Беренцев\Эльфицид_ Служба.fb2"]);
        assert_eq!(ix.favorites().unwrap()[0].path, done[0]);
        assert_eq!(ix.favorites().unwrap()[0].author, "Алесь");
        assert!(!lib.join("Проза\\Р\\РђР»РµСЃСЊ").exists() && lib.join(r"Проза\Р\Ромер\Спящий.fb2").exists());
        assert!(broken(&ix).unwrap().is_empty());
        assert_eq!(undo(&mut ix, &done[1]).unwrap(), r"Проза\Б\Беренцев\Эльфицид_ РЎР»СѓР¶Р±Р°.fb2");
        drop(ix);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_annotation() {
        for old in ["", "<annotation/>", "<annotation><p>Был</p>\n <p><strong>один</strong>&nbsp;текст</p><empty-line/><p>ещё</p></annotation>"] {
            for date in ["", "<date>1961</date>"] {
                let raw = book("Лем", "Солярис", "<genre>sf</genre>", &format!("{old}{date}"), "<p>а</p>");
                let was = fb2::annotation_lines(&raw);
                assert_eq!(was, if old.len() > 20 { "Был\nодин текст\nещё" } else { "" });
                let write = |raw: &[u8], s: &str| patch(raw, &Change { annotation: Some(s.into()), ..Default::default() }).unwrap();
                let new = write(&raw, "Первый <абзац> & ещё\n«Второй»");
                assert_eq!(fb2::annotation_lines(&new), "Первый <абзац> & ещё\n«Второй»");
                assert_eq!(fb2::parse(&new).unwrap().annotation, "Первый <абзац> & ещё «Второй»");
                assert_eq!(restore(&new, &description(&raw).unwrap()).unwrap(), raw);
                assert_eq!(fb2::parse(&write(&new, "")).unwrap().annotation, "");
            }
        }
    }

    #[test]
    fn moves_remembers_and_returns() {
        let dir = std::env::temp_dir().join(format!("sorter-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (src, lib) = (dir.join("src"), dir.join("lib"));
        std::fs::create_dir_all(&src).unwrap();
        let text = |n: usize| (0..n).map(|i| format!("<p>слово{i} ещё</p>")).collect::<String>();
        let one = book("Лем", "Солярис", "<genre>sf</genre>", "", &text(400));
        std::fs::write(src.join("1.fb2"), &one).unwrap();
        std::fs::write(src.join("2.fb2"), book("Лем", "Эдем", "<genre>sf</genre>", "", &text(300))).unwrap();
        let sort = || {
            let mut s = Source::new(&src);
            s.scan(&|_| {}, &|| false).unwrap();
            let opt = sorting::Options { dry_run: false, min_pages: 0, sections: None };
            sorting::run(&s, &lib, &opt, &|_, _| {}, &|_, _, _| {}, &|_, _| {}, &|| false).unwrap().0
        };
        assert_eq!(sort().copied, 2);
        let open = || {
            let mut ix = Index::open(&lib).unwrap();
            ix.update(&|_, _| {}, &|| false).unwrap();
            ix
        };
        let mut ix = open();
        let home = r"Фантастика\Л\Лем\Солярис.fb2";
        ix.toggle_fav(home).unwrap();
        assert!(lib.join(r"Фантастика\Л\Лем\Серия Цикл.txt").exists());

        let new = apply(&mut ix, home, &change("1961", "Проза")).unwrap();
        assert_eq!(new, r"Проза\Л\Лем\Солярис 1961.fb2");
        assert!(!lib.join(home).exists() && lib.join(&new).exists());
        assert!(!lib.join(r"Фантастика\Л\Лем\Серия Цикл.txt").exists()); // в серии осталась одна книга
        assert_eq!(ix.favorites().unwrap()[0].path, new);
        assert_eq!(ix.favorites().unwrap()[0].section, "Проза");
        let same = ix.update(&|_, _| {}, &|| false).unwrap();
        assert_eq!((same.read, same.removed), (0, 0)); // индекс уже верен

        // прежний исходник не возвращается второй книгой
        drop(ix);
        let s = sort();
        assert_eq!((s.copied, s.replaced, s.already), (0, 0, 2));

        // лучший вариант с картинкой заменяет книгу, но исправления остаются
        let picture = format!("<binary id=\"1\">{}</binary></FictionBook>", "A".repeat(4000));
        // картинка, которая стоит в тексте и не значок
        let with_picture = |raw: &[u8], id: &str| -> Vec<u8> {
            let end = raw.windows(7).position(|w| w == b"</body>").unwrap();
            let tail = picture.replace("id=\"1\"", &format!("id=\"{id}\""));
            [&raw[..end], format!("<image l:href=\"#{id}\"/>").as_bytes(), &raw[end..raw.len() - 14], tail.as_bytes()].concat()
        };
        let better = with_picture(&one, "1");
        std::fs::write(src.join("3.fb2"), &better).unwrap();
        assert_eq!(sort().replaced, 1);
        let b = fb2::parse(&std::fs::read(lib.join(&new)).unwrap()).unwrap();
        assert_eq!((b.year.as_str(), genres::group(&b.genres)), ("1961", "Проза"));
        assert_eq!(sort().copied, 0);

        let mut ix = open();
        // автор, название и серия: книга переезжает, а при сортировке узнаётся и по прежним
        let c = Change { author: Some("Лемм  Станислав".into()), title: Some("Океан".into()), series: Some("Другой".into()), annotation: Some("Раз\n\nДва".into()), ..Default::default() };
        let new = apply(&mut ix, &new, &c).unwrap();
        assert_eq!(new, r"Проза\Л\Лемм Станислав\Океан 1961.fb2");
        assert_eq!(ix.favorites().unwrap()[0].author, "Лемм Станислав");
        drop(ix);
        assert_eq!(sort().copied, 0);
        let better = with_picture(&better, "2");
        std::fs::write(src.join("4.fb2"), &better).unwrap();
        let s = sort();
        assert_eq!((s.copied, s.replaced), (0, 1));
        let b = fb2::parse(&std::fs::read(lib.join(&new)).unwrap()).unwrap();
        assert_eq!((b.authors[0].as_str(), b.title.as_str(), b.series.as_str(), b.year.as_str(), b.annotation.as_str()), ("Лемм Станислав", "Океан", "Другой", "1961", "Раз Два"));
        assert_eq!(sort().copied, 0);
        let mut ix = open();

        assert_eq!(undo(&mut ix, &new).unwrap(), home);
        assert_eq!(std::fs::read(lib.join(home)).unwrap(), as_utf8(&better)); // в библиотеке книги лежат в utf-8
        assert!(!lib.join("Проза").exists());
        assert_eq!(ix.favorites().unwrap()[0].path, home);
        assert!(ix.edited().unwrap().is_empty());
        drop(ix);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
