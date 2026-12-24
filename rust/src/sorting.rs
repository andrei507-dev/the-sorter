//! Сама сортировка: берёт книги из источника и раскладывает копии по библиотеке.

use crate::lang::t;
use crate::tr;
use crate::edit::{self, Edit};
use crate::fb2::{self, Book};
use crate::index::{self, Index};
use crate::report::Report;
use crate::source::{Item, Source};
use crate::utf8::{self, Recoded};
use crate::{adult, genres, names, text};
use rayon::prelude::*;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

pub struct Options {
    pub dry_run: bool,
    pub min_pages: usize,
    pub sections: Option<HashSet<String>>, // None — все разделы
}

#[derive(Debug, Default)]
pub struct Stats {
    pub total: usize,
    pub copied: usize,
    pub not_chosen: usize,
    pub junk: usize,
    pub already: usize,
    pub replaced: usize,
    pub same_edition: usize,
    pub duplicates: usize,
    pub no_description: usize,
    pub errors: usize,
    pub series_files: usize,
    pub stopped: bool,
    pub bytes_total: u64,
    pub bytes_copied: i64,
    pub bytes_skipped: u64,
    pub error_list: Vec<String>,
    pub swaps: Vec<String>,
    pub recoded: usize,           // книг переведено в utf-8
    pub odd_encoding: Vec<String>, // книги, кодировку которых узнать не удалось: они лежат как были
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut rows = vec![
            (t("всего", "total"), self.total),
            (t("скопировано", "copied"), self.copied),
            (t("пропущено (жанр не выбран)", "skipped (genre not chosen)"), self.not_chosen),
            (t("пропущено (мусор и короткие)", "skipped (junk and short)"), self.junk),
            (t("уже в библиотеке", "already in the library"), self.already),
            (t("заменено лучшим вариантом", "replaced with a better version"), self.replaced),
            (t("такое издание уже есть", "same edition already present"), self.same_edition),
            (t("дубликатов", "duplicates"), self.duplicates),
            (t("без описания", "without description"), self.no_description),
            (t("переведено в utf-8", "converted to utf-8"), self.recoded),
            (t("кодировка не распознана", "encoding not recognized"), self.odd_encoding.len()),
            (t("ошибок", "errors"), self.errors),
            (t("файлов серий", "series files"), self.series_files),
        ];
        if self.stopped {
            rows.push((t("прервано", "interrupted"), 1));
        }
        let text: Vec<_> = rows.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        f.write_str(&text.join(", "))
    }
}

/// Книга, с которой уже сделано всё, что можно делать на любом ядре независимо от других книг.
struct Prepared {
    item: Item,
    result: io::Result<Ready>,
}

struct Ready {
    data: Vec<u8>,
    book: Option<Book>,
    section: &'static str,
    verdict: Verdict,
    source: Option<SourceFile>,
    unsure: bool, // кодировку узнать не удалось
    recoded: bool, // книга переведена в utf-8
}

/// Каким был файл до перевода в utf-8. По нему узнаются книги, которые попали в библиотеку ещё в старой кодировке.
#[derive(Clone, Copy)]
struct SourceFile {
    size: u64,
    digest: [u8; 20],
}

impl SourceFile {
    fn is(&self, raw: &[u8]) -> bool {
        self.size == raw.len() as u64 && self.digest == <[u8; 20]>::from(Sha1::digest(raw))
    }
}

/// Книга такой, какой она ляжет в библиотеку: в utf-8, если кодировка понятна.
/// Возвращает (книга, каким был файл, если его меняли, кодировка не распознана, переведена в utf-8).
fn read_as_utf8(item: &Item) -> io::Result<(Vec<u8>, Option<SourceFile>, bool, bool)> {
    let raw = item.read()?;
    Ok(match utf8::recode(&raw) {
        Recoded::Already => (raw, None, false),
        Recoded::Unsure => (raw, None, true),
        Recoded::Done(new) => {
            let was = SourceFile { size: raw.len() as u64, digest: Sha1::digest(&raw).into() };
            (new, Some(was), false)
        }
    })
    .map(|(data, source, unsure)| {
        let recoded = source.is_some();
        match fb2::binaries_last(&data) {
            // картинки перед описанием уходят в конец файла, иначе описание не найти
            Some(new) => {
                let was = source.unwrap_or_else(|| SourceFile { size: data.len() as u64, digest: Sha1::digest(&data).into() });
                (new, Some(was), unsure, recoded)
            }
            None => (data, source, unsure, recoded),
        }
    })
}

enum Verdict {
    NotChosen,
    Junk(String),
    Take([u8; 20]), // отпечаток файла
}

/// adult: в библиотеке есть раздел «18+», и новые такие книги идут туда.
fn prepare(item: Item, opt: &Options, adult: bool) -> Prepared {
    let result = read_as_utf8(&item).map(|(data, source, unsure, recoded)| {
        let book = fb2::parse(&data);
        let mut section = names::section_of(book.as_ref());
        if adult && book.as_ref().is_some_and(|b| adult::check(section, b, &data)) {
            section = adult::SECTION;
        }
        let verdict = if opt.sections.as_ref().is_some_and(|s| !s.contains(section)) {
            Verdict::NotChosen
        } else if let Some(reason) = text::skip_reason(&data, book.as_ref(), &item.name, opt.min_pages) {
            Verdict::Junk(reason)
        } else {
            Verdict::Take(Sha1::digest(&data).into())
        };
        Ready { data, book, section, verdict, source, unsure, recoded }
    });
    Prepared { item: item.detached(), result }
}

/// Книга, которая уже есть в библиотеке.
struct Known {
    path: PathBuf, // внутри библиотеки
    size: u64,
    item: Option<Item>, // при пробном прогоне книги на диске нет, её читаем из источника
}

/// Строка файла «Серия ….txt».
struct SeriesBook {
    num: String,
    title: String,
    year: String,
    file: String,
    annotation: String,
}

struct Library<'a> {
    root: &'a Path,
    dry_run: bool,
    stats: Stats,
    catalog: HashMap<(String, String), Vec<Known>>, // автор и название -> книги
    seen: HashMap<[u8; 20], PathBuf>,
    edits: HashMap<PathBuf, Edit>, // книги, которые вы исправили в программе
    used: HashSet<String>, // занятые пути, без учёта больших и маленьких букв
    series: Vec<(PathBuf, String, Vec<SeriesBook>)>,
    series_at: HashMap<(String, String), usize>,
}

fn key(author: &str, title: &str) -> (String, String) {
    (text::norm(author), text::norm(title))
}

fn first_author(b: &Book) -> &str {
    b.authors.first().map_or("", |a| a.as_str())
}

/// Кладёт прежний файл книги в «_Заменённые» на то же место, что и в библиотеке. Занято — добавляет « 2», « 3»…
pub(crate) fn put_aside(root: &Path, path: &Path, raw: &[u8]) -> io::Result<PathBuf> {
    let base = root.join(names::REPLACED).join(path);
    let (stem, ext) = (names::stem(&name_of(&base)).to_string(), base.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())));
    let mut to = base.clone();
    let mut n = 2;
    while to.exists() {
        to = base.with_file_name(format!("{stem} {n}{ext}"));
        n += 1;
    }
    std::fs::create_dir_all(to.parent().unwrap_or(root))?;
    std::fs::write(&to, raw)?;
    Ok(to)
}

fn lower(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub(crate) fn read_head(path: &Path) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    std::fs::File::open(path)?.take(fb2::HEAD_LIMIT as u64).read_to_end(&mut head)?;
    Ok(head)
}

impl Library<'_> {
    /// Узнаёт из индекса, какие книги уже лежат в библиотеке.
    fn load(&mut self, indexing: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> index::Result<()> {
        let mut ix = Index::open(self.root)?;
        ix.update(indexing, stop)?;
        ix.load_genres()?;
        self.edits = ix.edited()?.into_iter().map(|(path, e)| (PathBuf::from(path), e)).collect();
        for (path, size, author, title) in ix.catalog()? {
            let first = author.split("; ").next().unwrap_or("");
            let known = Known { path: PathBuf::from(path), size, item: None };
            self.catalog.entry(key(first, &title)).or_default().push(known);
        }
        // книги, у которых вы исправили автора или название, надо узнавать и по прежним: так они записаны в исходниках
        for (path, e) in &self.edits {
            let Some(b) = edit::original(e).filter(|b| !b.title.is_empty()) else { continue };
            let Ok(m) = std::fs::metadata(self.root.join(path)) else { continue };
            let twins = self.catalog.entry(key(first_author(&b), &b.title)).or_default();
            if twins.iter().all(|k| k.path != *path) {
                twins.push(Known { path: path.clone(), size: m.len(), item: None });
            }
        }
        Ok(())
    }

    fn note_series(&mut self, b: &Book, path: &Path) {
        if b.series.is_empty() {
            return;
        }
        let folder = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let at = *self.series_at.entry((lower(&folder), b.series.clone())).or_insert_with(|| {
            self.series.push((folder, b.series.clone(), Vec::new()));
            self.series.len() - 1
        });
        self.series[at].2.push(SeriesBook {
            num: b.series_num.clone(),
            title: b.title.clone(),
            year: b.year.clone(),
            file: name_of(path),
            annotation: b.annotation.clone(),
        });
    }

    fn taken(&self, rel: &Path) -> bool {
        self.used.contains(&lower(rel)) || self.root.join(rel).exists()
    }

    /// Кладёт книгу в библиотеку. Возвращает (что сделано, путь внутри библиотеки).
    fn place(
        &mut self,
        item: &Item,
        data: &[u8],
        book: Option<&Book>,
        section: &str,
        digest: [u8; 20],
        source: Option<SourceFile>,
    ) -> io::Result<(&'static str, PathBuf)> {
        if let Some(path) = self.seen.get(&digest) {
            self.stats.duplicates += 1;
            return Ok((t("дубликат", "duplicate"), path.clone()));
        }
        // исходник книги, которую вы исправили: в библиотеке лежит её исправленный вариант
        if let Some((path, _)) = self.edits.iter().find(|(_, e)| e.digest == digest || source.is_some_and(|s| e.digest == s.digest)) {
            let path = path.clone();
            self.stats.already += 1;
            self.seen.insert(digest, path.clone());
            return Ok((t("уже в библиотеке, исправлена вами", "already in the library, edited by you"), path));
        }
        let root = self.root;
        let read = |k: &Known| match &k.item {
            Some(i) => read_as_utf8(i).map(|(data, ..)| data), // пробный прогон: книга ещё не записана
            None => std::fs::read(root.join(&k.path)),
        };
        let titled = book.filter(|b| !b.title.is_empty());
        let catalog_key = titled.map(|b| key(first_author(b), &b.title));
        let twins = catalog_key.as_ref().and_then(|k| self.catalog.get(k)).map_or(&[][..], |v| v);
        let had_twins = !twins.is_empty();

        // 1. ровно этот файл уже есть, в utf-8 или в прежней кодировке
        let size_fits = |n: u64| n == data.len() as u64 || source.is_some_and(|s| n == s.size);
        let is_same = |d: &[u8]| d == data || source.is_some_and(|s| s.is(d));
        let same = twins.iter().find(|k| size_fits(k.size) && read(k).is_ok_and(|d| is_same(&d)));
        if let (Some(path), Some(b)) = (same.map(|k| k.path.clone()), book) {
            self.stats.already += 1;
            self.seen.insert(digest, path.clone());
            self.note_series(b, &path);
            return Ok((t("уже в библиотеке", "already in the library"), path));
        }

        // 2. то же издание в другом варианте: остаётся лучший
        if let (Some(b), Some(k), true) = (book, &catalog_key, had_twins) {
            let new = text::Variant::new(data);
            let mut best: Option<(usize, text::Variant, usize, Vec<u8>)> = None;
            for (i, twin) in twins.iter().enumerate() {
                let Ok(raw) = read(twin) else { continue };
                if !fb2::parse(&raw).is_some_and(|old| text::same_edition(b, &old)) {
                    continue;
                }
                let old = text::Variant::new(&raw);
                if new.same_text(&old) && best.as_ref().is_none_or(|x| old.better_than(&x.1)) {
                    best = Some((i, old, text::count_pages(&raw), raw));
                }
            }
            // рассказ в библиотеке сборник с тем же названием не вытесняет: оба остаются как разные издания
            if let Some((i, old, old_pages, old_raw)) = best.filter(|(_, old, _, _)| !old.part_of(&new)) {
                let (path, old_size) = (twins[i].path.clone(), twins[i].size);
                let Some(why) = new.better_reason(&old) else {
                    self.seen.insert(digest, path.clone());
                    self.stats.same_edition += 1;
                    return Ok((t("такое издание уже есть, вариант в библиотеке не хуже", "same edition already present, the library copy is no worse"), path));
                };
                // путь прежний: на нём держатся «Избранное» и место книги в библиотеке
                // если вы исправляли эту книгу, исправления вписываются и в новый вариант
                let again = self.edits.get(&path).and_then(|e| edit::repeat(&old_raw, data, e));
                let data = again.as_ref().map_or(data, |(d, _)| d);
                if !self.dry_run {
                    // прежний вариант не пропадает: его можно вернуть из «_Заменённые»
                    put_aside(root, &path, &old_raw)?;
                    write_book(&root.join(&path), data)?;
                    if let Some((_, e)) = again.as_ref() {
                        Index::open(root).and_then(|ix| ix.save_edit(&path.to_string_lossy(), e)).map_err(io::Error::other)?;
                    }
                }
                let edited = again.as_ref().and_then(|(d, _)| fb2::parse(d));
                let b = edited.as_ref().unwrap_or(b);
                if let Some((_, e)) = &again {
                    self.edits.insert(path.clone(), e.clone());
                }
                self.seen.insert(digest, path.clone());
                self.stats.replaced += 1;
                self.stats.bytes_copied += data.len() as i64 - old_size as i64;
                self.stats.swaps.push(tr!(
                    "{} ({why}; картинок: было {}, стало {}; страниц: было {old_pages}, стало {})",
                    "{} ({why}; pictures: {} before, {} now; pages: {old_pages} before, {} now)",
                    path.display(),
                    old.images,
                    new.images,
                    text::count_pages(data)
                ));
                if let Some(known) = self.catalog.get_mut(k).and_then(|v| v.get_mut(i)) {
                    known.size = data.len() as u64;
                    known.item = self.dry_run.then(|| item.clone());
                }
                self.note_series(b, &path);
                return Ok((t("заменяет вариант похуже", "replaces a worse version"), path));
            }
        }

        // 3. новая книга или другое издание
        let base = names::target_path(section, book, &item.name);
        let mut dest = base.clone();
        if self.taken(&dest) {
            if std::fs::read(root.join(&dest)).is_ok_and(|d| is_same(&d)) {
                self.stats.already += 1;
                self.seen.insert(digest, dest.clone());
                return Ok((t("уже в библиотеке", "already in the library"), dest));
            }
            if let Some(p) = names::edition_names(&dest, book).into_iter().find(|p| !self.taken(p)) {
                dest = p;
            }
        }
        let file = name_of(&base);
        let stem = names::stem(&file);
        let mut n = 2;
        while self.taken(&dest) {
            dest = base.with_file_name(format!("{stem} {n}{}", &file[stem.len()..])); // отличить нечем -> « 2», « 3»…
            n += 1;
        }
        if !self.dry_run {
            let full = root.join(&dest);
            std::fs::create_dir_all(full.parent().unwrap_or(root))?;
            write_book(&full, data)?;
        }
        self.seen.insert(digest, dest.clone());
        self.used.insert(lower(&dest));
        if let Some(k) = catalog_key {
            let item = self.dry_run.then(|| item.clone());
            self.catalog.entry(k).or_default().push(Known { path: dest.clone(), size: data.len() as u64, item });
        }
        if let Some(b) = book {
            self.note_series(b, &dest);
        }
        self.stats.copied += 1;
        self.stats.bytes_copied += data.len() as i64;
        Ok((if had_twins { t("другое издание", "another edition") } else { "ok" }, dest))
    }

    /// Файлы «Серия ….txt»: список книг по порядку, годы и короткие аннотации.
    /// Папку автора читаем один раз, даже если серий в ней много, а папки делим между ядрами.
    fn write_series(&mut self, progress: &dyn Fn(usize, usize)) -> io::Result<()> {
        let mut folders: Vec<(PathBuf, Vec<(String, Vec<SeriesBook>)>)> = Vec::new();
        let mut at = HashMap::new();
        for (folder, name, books) in std::mem::take(&mut self.series) {
            let i = *at.entry(lower(&folder)).or_insert_with(|| {
                folders.push((folder, Vec::new()));
                folders.len() - 1
            });
            folders[i].1.push((name, books));
        }
        let total = folders.len();
        progress(0, total);
        let mut done = 0;
        while !folders.is_empty() {
            let part: Vec<_> = folders.drain(..folders.len().min(32)).collect();
            done += part.len();
            let root = self.root;
            let dry_run = self.dry_run;
            let written: io::Result<Vec<usize>> =
                part.into_par_iter().map(|(folder, series)| write_folder(&root.join(folder), series, dry_run)).collect();
            self.stats.series_files += written?.iter().sum::<usize>();
            progress(done, total);
        }
        Ok(())
    }
}

/// Списки всех нужных серий одной папки. Возвращает, сколько их получилось.
fn write_folder(dir: &Path, series: Vec<(String, Vec<SeriesBook>)>, dry_run: bool) -> io::Result<usize> {
    // пересобираем по всей папке автора, чтобы учесть книги из прошлых запусков
    let mut all = if !dry_run && dir.is_dir() { scan_series(dir, &series)? } else { HashMap::new() };
    let mut files = 0;
    for (name, books) in series {
        let mut books = all.remove(&name).unwrap_or(books);
        if books.len() < 2 {
            continue; // одна книга — обычно издательская серия, файл не нужен
        }
        let number = |b: &SeriesBook| match b.num.as_str() {
            "" => 1_000_000,
            n => n.parse().unwrap_or(u128::MAX),
        };
        books.sort_by(|a, b| (number(a), &a.title).cmp(&(number(b), &b.title)));
        let mut lines = vec![format!("Серия: {name}"), format!("Книг в папке: {}", books.len()), String::new()];
        for b in &books {
            let num = if b.num.is_empty() { "—  ".to_string() } else { format!("{}. ", b.num) };
            let year = if b.year.is_empty() { String::new() } else { format!(" ({})", b.year) };
            lines.push(format!("{num}{}{year}", b.title));
            lines.push(format!("    Файл: {}", b.file));
            if !b.annotation.is_empty() {
                lines.push(format!("    {}", shorten(&b.annotation)));
            }
            lines.push(String::new());
        }
        if !dry_run {
            std::fs::write(series_file(dir, &name), format!("\u{feff}{}", lines.join("\r\n")))?;
        }
        files += 1;
    }
    Ok(files)
}

/// Списки серий папки, куда добавились книги.
pub(crate) fn add_series(dir: &Path, series: impl Iterator<Item = String>) -> io::Result<()> {
    write_folder(dir, series.map(|s| (s, Vec::new())).collect(), false).map(|_| ())
}

/// Обновляет список серии после исправления книги. Книг меньше двух — прежний список убирается.
pub(crate) fn renew_series(dir: &Path, series: &str) -> io::Result<()> {
    if dir.is_dir() && write_folder(dir, vec![(series.to_string(), Vec::new())], false)? == 0 {
        let path = series_file(dir, series);
        // только список, который написала сама программа
        if std::fs::read_to_string(&path).is_ok_and(|s| s.starts_with(&format!("\u{feff}Серия: {series}"))) {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn series_file(dir: &Path, name: &str) -> PathBuf {
    dir.join(names::safe_name(&format!("Серия {name}"), 100) + ".txt")
}

/// Аннотация до 400 знаков, обрезается по целому слову.
fn shorten(ann: &str) -> String {
    match ann.char_indices().nth(400) {
        None => ann.to_string(),
        Some((i, _)) => format!("{}…", ann[..i].rsplit_once(' ').map_or(&ann[..i], |x| x.0)),
    }
}

/// Книги нужных серий в папке, по сериям.
fn scan_series(dir: &Path, series: &[(String, Vec<SeriesBook>)]) -> io::Result<HashMap<String, Vec<SeriesBook>>> {
    let paths: Vec<PathBuf> = std::fs::read_dir(dir)?.map(|e| Ok(e?.path())).collect::<io::Result<_>>()?;
    let read = |path: &PathBuf| -> io::Result<Option<(String, SeriesBook)>> {
        let file = name_of(path);
        if !file.to_lowercase().ends_with(".fb2") {
            return Ok(None);
        }
        let book = fb2::parse(&read_head(path)?).filter(|b| series.iter().any(|s| s.0 == b.series));
        Ok(book.map(|b| (b.series, SeriesBook { num: b.series_num, title: b.title, year: b.year, file, annotation: b.annotation })))
    };
    let found: Vec<Option<(String, SeriesBook)>> = paths.par_iter().map(read).collect::<io::Result<_>>()?;
    let mut out: HashMap<String, Vec<SeriesBook>> = HashMap::new();
    for (name, book) in found.into_iter().flatten() {
        out.entry(name).or_default().push(book);
    }
    Ok(out)
}

/// Пишет книгу рядом под временным именем и только потом даёт ей настоящее:
/// обрыв работы не оставит обрезанную книгу и не испортит прежнюю.
pub(crate) fn write_book(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let done = std::fs::write(&tmp, data).and_then(|_| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Готовит книги порциями на всех ядрах и отправляет дальше в исходном порядке.
fn prepare_all(source: &Source, opt: &Options, adult: bool, send: mpsc::SyncSender<Vec<Prepared>>) {
    let (mut batch, mut size) = (Vec::new(), 0);
    let flush = |batch: &mut Vec<Item>| {
        let ready = std::mem::take(batch).into_par_iter().map(|i| prepare(i, opt, adult)).collect();
        send.send(ready).is_ok() // не отправилось — значит, работу остановили
    };
    for item in source.items() {
        size += item.size;
        batch.push(item);
        // не больше 128 книг или 256 МБ сразу, чтобы не занять всю память
        if batch.len() >= 128 || size >= 256 << 20 {
            size = 0;
            if !flush(&mut batch) {
                return;
            }
        }
    }
    flush(&mut batch);
}

/// Раскладывает книги. indexing(готово, всего) — ход обновления индекса перед сортировкой,
/// progress(обработано, имя, байт) вызывается после каждой, listing(готово, всего) —
/// когда книги разложены и обновляются списки серий в папках, stop() -> true прерывает.
/// Возвращает итоги и путь отчёта (он создаётся только при пробном прогоне).
pub fn run(
    source: &Source,
    root: &Path,
    opt: &Options,
    indexing: &dyn Fn(usize, usize),
    progress: &dyn Fn(usize, &str, u64),
    listing: &dyn Fn(usize, usize),
    stop: &dyn Fn() -> bool,
) -> io::Result<(Stats, Option<PathBuf>)> {
    let root = crate::source::long_path(root);
    std::fs::create_dir_all(&root)?;
    let mut lib = Library {
        root: &root,
        dry_run: opt.dry_run,
        stats: Stats { errors: source.errors.len(), error_list: source.errors.clone(), ..Default::default() },
        catalog: HashMap::new(),
        seen: HashMap::new(),
        edits: HashMap::new(),
        used: HashSet::new(),
        series: Vec::new(),
        series_at: HashMap::new(),
    };
    lib.load(indexing, stop).map_err(io::Error::other)?;
    let now = chrono::Local::now().format("%Y-%m-%d %H-%M-%S");
    let report_path = opt.dry_run.then(|| root.join(tr!("_отчёт {now}.xlsx", "_report {now}.xlsx")));
    let mut report = report_path.as_deref().map(Report::create).transpose()?;

    // Раскладывает книги одно ядро, строго по порядку: от порядка зависит,
    // какая из похожих книг окажется первой. Остальные ядра тем временем готовят следующие.
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::scope(|scope| -> io::Result<()> {
        let adult = adult::in_use(&root);
        scope.spawn(move || prepare_all(source, opt, adult, send));
        let mut unread = 0; // сколько книг подряд не прочиталось
        for p in receive.into_iter().flatten() {
            if stop() {
                lib.stats.stopped = true;
                break;
            }
            lib.stats.total += 1;
            let name = p.item.name.as_str();
            unread = if p.result.is_err() { unread + 1 } else { 0 };
            if let Err(e) = p.result.and_then(|r| handle(&mut lib, &mut report, &p.item, r)) {
                // одна битая книга не должна останавливать всё
                lib.stats.errors += 1;
                lib.stats.error_list.push(format!("{name}: {e}"));
                if let Some(w) = &mut report {
                    w.row(&[name, &tr!("ошибка: {e}", "error: {e}")])?;
                }
            }
            if unread >= 10 {
                if !source.alive() {
                    lib.stats.stopped = true;
                    let text = t("Источник перестал отвечать, работа остановлена. Проверьте подключение и запустите ещё раз.", "The source stopped responding, so the work was stopped. Check the connection and start again.");
                    lib.stats.error_list.push(text.into());
                    break;
                }
                unread = 0;
            }
            progress(lib.stats.total, name, lib.stats.bytes_total);
        }
        Ok(())
    })?;
    lib.write_series(listing)?;
    if let Some(w) = report {
        w.finish()?;
    }
    Ok((lib.stats, report_path))
}

/// Одна подготовленная книга: кладёт её в библиотеку или пропускает и пишет строку отчёта.
fn handle(lib: &mut Library, report: &mut Option<Report>, item: &Item, r: Ready) -> io::Result<()> {
    let size = r.data.len() as u64;
    lib.stats.bytes_total += size;
    lib.stats.no_description += r.book.is_none() as usize;
    let (status, section, dest) = match r.verdict {
        Verdict::NotChosen => {
            lib.stats.not_chosen += 1;
            (t("пропущено: жанр не выбран", "skipped: genre not chosen").to_string(), genres::shown(r.section).to_string(), String::new())
        }
        Verdict::Junk(reason) => {
            lib.stats.junk += 1;
            lib.stats.bytes_skipped += size;
            (tr!("пропущено: {reason}", "skipped: {reason}"), String::new(), String::new())
        }
        Verdict::Take(digest) => {
            let written = lib.stats.copied + lib.stats.replaced;
            let (status, dest) = lib.place(item, &r.data, r.book.as_ref(), r.section, digest, r.source)?;
            let dest = dest.to_string_lossy().into_owned();
            let mut status = status.to_string();
            if lib.stats.copied + lib.stats.replaced > written {
                if r.recoded {
                    lib.stats.recoded += 1;
                    status += t("; переведена в utf-8", "; converted to utf-8");
                } else if r.unsure {
                    lib.stats.odd_encoding.push(dest.clone());
                    status += t("; кодировка не распознана, оставлена как есть", "; encoding not recognized, left as is");
                }
            }
            (status, genres::shown(dest.split(['\\', '/']).next().unwrap_or("")).to_string(), dest)
        }
    };
    if let Some(w) = report {
        let b = r.book.unwrap_or_default();
        let (authors, codes) = (b.authors.join("; "), b.genres.join(", "));
        w.row(&[
            &item.name, &status, &section, &authors, &b.series, &b.series_num, &b.title, &b.year, &b.lang, &codes, &dest,
        ])?;
    }
    Ok(())
}
