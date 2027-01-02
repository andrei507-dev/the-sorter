//! Индекс библиотеки: файл _индекс.sqlite, общий с Python-версией.
//! В нём список книг для поиска и «Избранное».

use crate::edit::{Change, Edit};
use crate::adult::{self, Found, Sign};
use crate::{fb2, genres, names, text};
use rayon::prelude::*;
use rusqlite::{functions::FunctionFlags, params, Connection, OptionalExtension, Row, ToSql};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub const INDEX_NAME: &str = "_индекс.sqlite";
pub const SEARCH_LIMIT: usize = 1000; // сколько найденных книг показывать
pub const SECTION_LIMIT: usize = 20000;

const FIELDS: &str = "path, mtime, size, author, title, series, num, year, annotation, section, pages, lang, publisher, translator, added";
const ORDER: &str = "author COLLATE NOCASE, series COLLATE NOCASE, CAST(num AS INTEGER), title COLLATE NOCASE";

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Одна книга в списке.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub path: String, // внутри библиотеки
    pub mtime: f64,   // когда файл изменён
    pub size: i64,
    pub author: String,
    pub title: String,
    pub series: String,
    pub num: String,
    pub year: String,
    pub annotation: String,
    pub section: String,
    pub pages: Option<i64>, // None — посчитать не удалось
    pub lang: String,       // язык самого текста: ru, en, uk…
    pub publisher: String,
    pub translator: String,
    pub added: f64, // когда книга появилась в библиотеке
}

fn entry(r: &Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        path: r.get(0)?,
        mtime: r.get(1)?,
        size: r.get(2)?,
        author: r.get(3)?,
        title: r.get(4)?,
        series: r.get(5)?,
        num: r.get(6)?,
        year: r.get(7)?,
        annotation: r.get(8)?,
        section: r.get(9)?,
        pages: r.get(10)?,
        lang: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
        publisher: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
        translator: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
        added: r.get::<_, Option<f64>>(14)?.unwrap_or_default(),
    })
}

/// Большие и маленькие буквы, Е и Ё при поиске не различаются.
fn norm(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

/// Первая буква автора для вкладки «Жанры».
fn letter(author: &str) -> String {
    match author.trim().chars().next() {
        Some('Ё' | 'ё') => "Е".to_string(),
        Some(c) if c.is_alphabetic() => c.to_uppercase().to_string(),
        _ => "#".to_string(),
    }
}

/// Что показать в списке книг. Пустые условия не учитываются.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub query: String,
    pub section: Option<String>,
    pub letter: Option<String>,
    pub series: Option<String>,
}

/// Слова запроса в том виде, который понимает поисковая таблица: "слово"* значит «начинается с».
fn match_words(query: &str) -> String {
    norm(query)
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Файл книги на диске.
pub struct BookFile {
    pub full: PathBuf,
    pub size: u64,
    pub mtime: f64,
}

/// Время изменения файла. Считаем так же, как Python, иначе он примет все книги за изменённые.
fn mtime(m: &std::fs::Metadata) -> io::Result<f64> {
    let t = m.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(t.as_secs() as f64 + 1e-9 * t.subsec_nanos() as f64)
}

/// Все книги fb2 в папке библиотеки.
pub fn library_files(root: &Path) -> io::Result<Vec<BookFile>> {
    let (mut out, mut queue) = (Vec::new(), vec![root.to_path_buf()]);
    while let Some(dir) = queue.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let m = e.metadata()?;
            if m.is_dir() {
                if dir == root && e.file_name() == names::REPLACED {
                    continue; // заменённые файлы — не книги библиотеки
                }
                queue.push(e.path());
            } else if e.file_name().to_string_lossy().to_lowercase().ends_with(".fb2") {
                out.push(BookFile { full: e.path(), size: m.len(), mtime: mtime(&m)? });
            }
        }
    }
    Ok(out)
}

/// Язык текста книги: русский узнаём по самому тексту, остальные берём из описания.
fn language(book: &fb2::Book) -> String {
    if book.russian_text {
        return "ru".to_string();
    }
    let code: String = book.lang.trim().to_lowercase().chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    match code.as_str() {
        "rus" => "ru".to_string(),
        "eng" => "en".to_string(),
        "ukr" | "ua" => "uk".to_string(),
        "bel" | "by" => "be".to_string(),
        _ if code.len() == 2 || code.len() == 3 => code,
        _ => String::new(),
    }
}

/// Начало файла: в нём описание книги. Для книг, у которых уже есть число страниц.
fn read_head(full: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut raw = Vec::new();
    std::fs::File::open(full)?.take(fb2::HEAD_LIMIT as u64).read_to_end(&mut raw)?;
    Ok(raw)
}

/// Читает книгу с диска и готовит строку индекса. pages — число страниц, если оно уже известно:
/// тогда хватает начала файла.
fn read_entry_with(f: &BookFile, path: String, pages: Option<i64>) -> Entry {
    let (book, pages) = match pages {
        Some(n) => (read_head(&f.full).ok().and_then(|raw| fb2::parse(&raw)).unwrap_or_default(), Some(n)),
        None => match std::fs::read(&f.full) {
            Ok(raw) => (fb2::parse(&raw).unwrap_or_default(), Some(text::count_pages(&raw) as i64)),
            Err(_) => Default::default(),
        },
    };
    let lang = language(&book);
    let title = if book.title.is_empty() { names::stem(&path).to_string() } else { book.title };
    let section = path.split_once(['\\', '/']).map_or("", |x| x.0).to_string();
    Entry {
        mtime: f.mtime,
        size: f.size as i64,
        author: book.authors.join("; "),
        title,
        series: book.series,
        num: book.series_num,
        year: book.year,
        annotation: book.annotation,
        section,
        pages,
        lang,
        publisher: book.publisher,
        translator: book.translators.join("; "),
        added: 0.0, // insert() сохранит прежнюю дату или поставит сегодняшнюю
        path,
    }
}

fn read_entry(f: &BookFile, path: String) -> Entry {
    read_entry_with(f, path, None)
}

/// Кто проверял библиотеку. На Mac пути в индексе записаны иначе, чем в Windows, поэтому внешний диск
/// после другой системы надо проверить заново. Число меняется, если индекс станет хранить что-то новое.
const CHECKED_BY: &str = if cfg!(windows) { "1 windows" } else { "1 unix" };

/// Что изменилось при обновлении индекса.
#[derive(Debug, Default)]
pub struct Updated {
    pub read: usize,    // прочитано новых и изменённых книг
    pub removed: usize, // исчезнувших убрано
}

/// Узнаёт свои жанры библиотеки, не открывая её для работы. Индекса ещё нет — своих жанров тоже нет.
pub fn own_genres(library: &Path) {
    let read = || -> rusqlite::Result<Vec<String>> {
        let db = Connection::open_with_flags(library.join(INDEX_NAME), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        sections_of(&db)
    };
    genres::set_own(read().unwrap_or_default().iter().map(|s| s.as_str()));
}

fn sections_of(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT DISTINCT section FROM books WHERE section != ''")?.query_map([], |r| r.get(0))?.collect()
}

/// Условие запроса: книги «18+» не показывать, если их скрыли. field — «section» или «b.section».
fn visible(field: &str) -> &'static str {
    match (adult::hidden(), field) {
        (false, _) => "1",
        (_, "b.section") => "b.section != '18+'",
        _ => "section != '18+'",
    }
}

pub struct Index {
    library: PathBuf,
    db: Connection,
}

impl Index {
    pub fn open(library: &Path) -> Result<Self> {
        let db = Connection::open(library.join(INDEX_NAME))?;
        db.busy_timeout(Duration::from_secs(60))?; // файл может быть занят другой программой
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS books(
                 id INTEGER PRIMARY KEY, path TEXT UNIQUE, mtime REAL, size INTEGER,
                 author TEXT, title TEXT, series TEXT, num TEXT, year TEXT,
                 annotation TEXT, section TEXT, key TEXT);
             CREATE TABLE IF NOT EXISTS favorites(path TEXT PRIMARY KEY, added REAL);
             CREATE TABLE IF NOT EXISTS edits(
                 path TEXT PRIMARY KEY, year TEXT, section TEXT, before BLOB, digest BLOB, home TEXT);
             CREATE TABLE IF NOT EXISTS not_adult(path TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS info(key TEXT PRIMARY KEY, value);",
        )?;
        db.execute_batch(crate::history::SCHEMA)?;
        let has_pages = db.prepare("SELECT 1 FROM pragma_table_info('books') WHERE name='pages'")?.exists([])?;
        if !has_pages {
            db.execute_batch("ALTER TABLE books ADD COLUMN pages INTEGER")?;
        }
        for (column, kind) in [("lang", "TEXT"), ("publisher", "TEXT"), ("translator", "TEXT"), ("added", "REAL")] {
            if !db.prepare("SELECT 1 FROM pragma_table_info('books') WHERE name=?1")?.exists([column])? {
                db.execute_batch(&format!("ALTER TABLE books ADD COLUMN {column} {kind}"))?;
            }
        }
        for column in ["title", "series", "num", "author", "annotation"] {
            if !db.prepare("SELECT 1 FROM pragma_table_info('edits') WHERE name=?1")?.exists([column])? {
                db.execute_batch(&format!("ALTER TABLE edits ADD COLUMN {column} TEXT"))?;
            }
        }
        db.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS books_fts USING fts5(
                 key, content='books', content_rowid='id', tokenize='unicode61')",
        )?;
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        db.create_scalar_function("letter", 1, flags, |c| {
            Ok(letter(&c.get::<Option<String>>(0)?.unwrap_or_default()))
        })?;
        Ok(Index { library: library.to_path_buf(), db })
    }

    /// Свои жанры этой библиотеки попадают в общий список.
    pub fn load_genres(&self) -> Result<()> {
        genres::set_own(sections_of(&self.db)?.iter().map(|s| s.as_str()));
        Ok(())
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.db
    }

    pub fn library(&self) -> &Path {
        &self.library
    }

    /// Когда индекс в последний раз полностью сверили с папкой (секунды с 1970 года).
    pub fn checked(&self) -> Result<Option<i64>> {
        Ok(self.db.query_row("SELECT value FROM info WHERE key='checked'", [], |r| r.get(0)).optional()?)
    }

    /// Пора ли сверить индекс с папкой: этого ещё не делали, прошлая проверка не дошла до конца
    /// или сортировка добавила книги, которых в индексе пока нет.
    pub fn check_due(&self) -> Result<bool> {
        let fresh = "SELECT EXISTS(SELECT 1 FROM info WHERE key='checked')
                     AND EXISTS(SELECT 1 FROM info WHERE key='checked_by' AND value=?1)
                     AND NOT EXISTS(SELECT 1 FROM info WHERE key='behind')";
        Ok(!self.db.query_row(fresh, [CHECKED_BY], |r| r.get::<_, bool>(0))?)
    }

    /// Отмечает, что индекс отстал от папки, или снимает отметку.
    pub fn set_behind(&self, behind: bool) -> Result<()> {
        let sql = if behind { "INSERT OR REPLACE INTO info VALUES('behind', 1)" } else { "DELETE FROM info WHERE key='behind'" };
        self.db.execute(sql, [])?;
        Ok(())
    }

    /// Исправляли ли книгу и какой она была.
    pub fn edit(&self, path: &str) -> Result<Option<Edit>> {
        let sql = format!("SELECT {EDIT} FROM edits WHERE path=?1");
        Ok(self.db.query_row(&sql, [path], |r| Ok(read_edit(r)?.1)).optional()?)
    }

    /// Все исправленные книги, которые есть в библиотеке.
    pub fn edited(&self) -> Result<Vec<(String, Edit)>> {
        let sql = format!("SELECT {EDIT} FROM edits WHERE path IN (SELECT path FROM books)");
        let mut q = self.db.prepare(&sql)?;
        let rows = q.query_map([], read_edit)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn edited_paths(&self) -> Result<HashSet<String>> {
        let mut q = self.db.prepare("SELECT path FROM edits")?;
        let rows = q.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_edit(&self, path: &str, e: &Edit) -> Result<()> {
        write_edit(&self.db, path, e)?;
        Ok(())
    }

    /// Книгу исправили: файл уже записан на прежнем месте, rename() переносит его на новое.
    /// Индекс, «Избранное» и запись об исправлении меняются вместе с файлом или не меняются совсем.
    pub fn moved(
        &mut self,
        old: &str,
        new: &str,
        file: &Path,
        edit: Option<&Edit>,
        rename: impl FnOnce() -> io::Result<()>,
    ) -> Result<()> {
        let m = std::fs::metadata(file)?;
        let f = BookFile { full: file.to_path_buf(), size: m.len(), mtime: mtime(&m)? };
        let mut row = read_entry(&f, new.to_string());
        let t = self.db.transaction()?;
        // книга та же, только переехала: дата добавления остаётся
        let was: Option<(Option<f64>, f64)> =
            t.query_row("SELECT added, mtime FROM books WHERE path=?1", [old], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((a, m)) = was {
            row.added = a.unwrap_or(m);
        }
        delete(&t, old)?;
        insert(&t, &row)?;
        t.execute("UPDATE OR REPLACE favorites SET path=?2 WHERE path=?1", [old, new])?;
        t.execute("UPDATE OR REPLACE not_adult SET path=?2 WHERE path=?1", [old, new])?;
        t.execute("DELETE FROM edits WHERE path=?1", [old])?;
        if let Some(e) = edit {
            write_edit(&t, new, e)?;
        }
        rename()?;
        t.commit()?;
        Ok(())
    }

    pub fn count(&self) -> Result<usize> {
        Ok(self.db.query_row(&format!("SELECT COUNT(*) FROM books WHERE {}", visible("section")), [], |r| r.get(0))?)
    }

    /// Размер всех книг в байтах, посчитанный при последнем обновлении.
    pub fn total_size(&self) -> Result<Option<i64>> {
        Ok(self.db.query_row("SELECT value FROM info WHERE key='total_size'", [], |r| r.get(0)).optional()?)
    }

    /// Сверяет индекс с папкой: читает новые и изменённые книги, убирает исчезнувшие.
    /// stop() -> true прерывает, остальное дочитается в следующий раз.
    pub fn update(&mut self, progress: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> Result<Updated> {
        self.set_behind(true)?; // если проверка оборвётся, в следующий раз она пройдёт снова
        let mut known: HashMap<String, (f64, i64, Option<i64>, bool)> = HashMap::new();
        {
            let mut q = self.db.prepare("SELECT path, mtime, size, pages, lang IS NOT NULL FROM books")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))?;
            for row in rows {
                let (path, v) = row?;
                known.insert(path, v);
            }
        }
        let mut todo = Vec::new();
        for f in library_files(&self.library)? {
            let path = f.full.strip_prefix(&self.library)?.to_string_lossy().into_owned();
            // книги без числа страниц или языка (из старого индекса) тоже перечитываем;
            // если страницы уже посчитаны, хватит начала файла
            match known.remove(&path) {
                Some((m, s, Some(_), true)) if m == f.mtime && s == f.size as i64 => {}
                Some((m, s, Some(n), false)) if m == f.mtime && s == f.size as i64 => todo.push((f, path, Some(n))),
                _ => todo.push((f, path, None)),
            }
        }
        let mut done = Updated::default();
        self.db.execute_batch("CREATE INDEX IF NOT EXISTS books_section ON books(section, author)")?;
        let t = self.db.transaction()?;
        for path in known.keys() {
            delete(&t, path)?; // осталось то, чего в папке уже нет
            done.removed += 1;
        }
        t.commit()?;
        // Книги читают все ядра, в индекс они попадают порциями. Между порциями файл свободен,
        // и окно может отметить книгу в «Избранном».
        let mut whole = true;
        for part in todo.chunks(64) {
            if stop() {
                whole = false;
                break;
            }
            let rows: Vec<Entry> = part.par_iter().map(|(f, path, pages)| read_entry_with(f, path.clone(), *pages)).collect();
            let t = self.db.transaction()?;
            for row in &rows {
                insert(&t, row)?;
            }
            t.commit()?;
            done.read += rows.len();
            progress(done.read, todo.len());
        }
        self.db.execute_batch(
            "INSERT OR REPLACE INTO info SELECT 'total_size', COALESCE(SUM(size), 0) FROM books;
             PRAGMA wal_checkpoint(PASSIVE);",
        )?;
        if whole {
            let sql = "INSERT OR REPLACE INTO info VALUES('checked', CAST(strftime('%s','now') AS INTEGER)), ('checked_by', ?1)";
            self.db.execute(sql, [CHECKED_BY])?;
            self.set_behind(false)?;
        }
        Ok(done)
    }

    /// Путь, размер, автор и название каждой книги: по ним сортировка ищет повторы.
    /// Убирает книгу из индекса: её файл ушёл. «Избранное» переходит к книге, которая остаётся вместо неё.
    pub fn forget(&mut self, path: &str, heir: &str, remove: impl FnOnce() -> io::Result<()>) -> Result<()> {
        let t = self.db.transaction()?;
        t.execute("UPDATE OR IGNORE favorites SET path=?2 WHERE path=?1", [path, heir])?;
        t.execute("DELETE FROM favorites WHERE path=?1", [path])?;
        t.execute("DELETE FROM not_adult WHERE path=?1", [path])?;
        delete(&t, path)?;
        remove()?;
        t.commit()?;
        Ok(())
    }

    pub fn catalog(&self) -> Result<Vec<(String, u64, String, String)>> {
        let mut q = self.db.prepare("SELECT path, size, author, title FROM books ORDER BY id")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn list(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Entry>> {
        let mut q = self.db.prepare(sql)?;
        let rows = q.query_map(args, entry)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Все слова запроса должны встретиться в авторе, названии или серии, хотя бы началом.
    /// Возвращает (книги, сколько найдено всего).
    pub fn search(&self, query: &str) -> Result<(Vec<Entry>, usize)> {
        let m = match_words(query);
        if m.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let found = format!("id IN (SELECT rowid FROM books_fts WHERE books_fts MATCH ?1) AND {}", visible("section"));
        let total = self.db.query_row(&format!("SELECT COUNT(*) FROM books WHERE {found}"), [&m], |r| r.get(0))?;
        let sql = format!("SELECT {FIELDS} FROM books WHERE {found} ORDER BY {ORDER} LIMIT {SEARCH_LIMIT}");
        Ok((self.list(&sql, [&m])?, total))
    }

    /// Книги, которые подходят под все условия сразу: запрос, жанр, буква, серия.
    /// Возвращает (книги, сколько найдено всего); без условий список пуст.
    pub fn find(&self, f: &Filter) -> Result<(Vec<Entry>, usize)> {
        let mut words = match_words(&f.query);
        if let Some(s) = &f.series {
            // слова серии есть и в поисковой таблице, с ней не нужно перебирать все книги
            let more = match_words(s);
            words = [words, more].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" AND ");
        }
        let (mut rules, mut args): (Vec<&str>, Vec<&dyn ToSql>) = (Vec::new(), Vec::new());
        if !words.is_empty() {
            rules.push("id IN (SELECT rowid FROM books_fts WHERE books_fts MATCH ?)");
            args.push(&words);
        }
        for (rule, value) in [("section=?", &f.section), ("letter(author)=?", &f.letter), ("series=?", &f.series)] {
            if let Some(v) = value {
                rules.push(rule);
                args.push(v);
            }
        }
        if rules.is_empty() {
            return Ok((Vec::new(), 0));
        }
        rules.push(visible("section"));
        let filter = rules.join(" AND ");
        let total = self.db.query_row(&format!("SELECT COUNT(*) FROM books WHERE {filter}"), &args[..], |r| r.get(0))?;
        // серия показывается по номерам, книги без номера в конце
        let order = match &f.series {
            Some(_) => format!("num='', CAST(num AS INTEGER), {ORDER}"),
            None => ORDER.to_string(),
        };
        let sql = format!(
            "SELECT {FIELDS} FROM books WHERE id IN
             (SELECT id FROM books WHERE {filter} ORDER BY {order} LIMIT {SECTION_LIMIT}) ORDER BY {order}"
        );
        Ok((self.list(&sql, &args[..])?, total))
    }

    /// Все серии по алфавиту и число книг в каждой.
    pub fn series(&self) -> Result<Vec<(String, usize)>> {
        let mut q = self.db.prepare(&format!("SELECT series, COUNT(*) FROM books WHERE series != '' AND {} GROUP BY series", visible("section")))?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut v: Vec<(String, usize)> = rows.collect::<rusqlite::Result<_>>()?;
        // сначала русские названия, потом латинские, потом цифры; кавычки и тире в начале не в счёт
        v.sort_by_cached_key(|(s, _)| {
            let s = norm(s.trim_start_matches(|c: char| !c.is_alphanumeric()));
            let group = match s.chars().next() {
                Some(c) if names::is_cyrillic(c) => 0,
                Some(c) if c.is_alphabetic() => 1,
                _ => 2,
            };
            (group, s)
        });
        Ok(v)
    }

    /// Разделы библиотеки и число книг в каждом.
    pub fn sections(&self) -> Result<Vec<(String, usize)>> {
        let mut q = self.db.prepare(&format!(
            r"SELECT section, COUNT(*) FROM books WHERE section != '' AND {}
              GROUP BY section ORDER BY section LIKE '\_%' ESCAPE '\', section COLLATE NOCASE",
            visible("section")
        ))?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Пути всех книг раздела.
    pub fn paths_in(&self, section: &str) -> Result<Vec<String>> {
        let mut q = self.db.prepare("SELECT path FROM books WHERE section=?1 ORDER BY path")?;
        let rows = q.query_map([section], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Все книги без аннотаций: путь, автор с названием, раздел.
    pub fn titles(&self) -> Result<Vec<Found>> {
        let mut q = self.db.prepare("SELECT path, author, title, section FROM books ORDER BY path")?;
        let rows = q.query_map([], |r| {
            let (author, title): (String, String) = (r.get(1)?, r.get(2)?);
            Ok(Found { path: r.get(0)?, title: if author.is_empty() { title } else { format!("{author} — {title}") }, section: r.get(3)?, sign: Sign::Genre })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Книги, которые не нужно предлагать в «18+»: вы сняли с них галочку или сами выбрали им жанр.
    pub fn kept(&self) -> Result<HashSet<String>> {
        let mut q = self.db.prepare("SELECT path FROM not_adult UNION SELECT path FROM edits WHERE section IS NOT NULL")?;
        let rows = q.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn keep(&mut self, paths: &[String]) -> Result<()> {
        let t = self.db.transaction()?;
        for p in paths {
            t.execute("INSERT OR IGNORE INTO not_adult(path) VALUES (?1)", [p])?;
        }
        Ok(t.commit()?)
    }

    /// Буквы, с которых начинаются фамилии авторов раздела: русские, латинские, «#».
    pub fn letters(&self, section: &str) -> Result<Vec<(String, usize)>> {
        let mut q = self.db.prepare("SELECT letter(author), COUNT(*) FROM books WHERE section=?1 GROUP BY 1")?;
        let rows = q.query_map([section], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut v: Vec<(String, usize)> = rows.collect::<rusqlite::Result<_>>()?;
        v.sort_by_key(|(ch, _)| {
            let group = match ch.as_str() {
                "#" => 2,
                c if ("А"..="Я").contains(&c) => 0,
                _ => 1,
            };
            (group, ch.clone())
        });
        Ok(v)
    }

    /// Книги раздела, а если дана буква, то только авторов на неё. Возвращает (книги, всего).
    pub fn by_section(&self, section: &str, letter: Option<&str>) -> Result<(Vec<Entry>, usize)> {
        let filter = "section=?1 AND (?2 IS NULL OR letter(author)=?2)";
        let sql = format!("SELECT COUNT(*) FROM books WHERE {filter}");
        let total = self.db.query_row(&sql, params![section, letter], |r| r.get(0))?;
        // сначала порядок, потом сами книги: так аннотации читаются только у показанных
        let sql = format!(
            "SELECT {FIELDS} FROM books WHERE id IN
             (SELECT id FROM books WHERE {filter} ORDER BY {ORDER} LIMIT {SECTION_LIMIT}) ORDER BY {ORDER}"
        );
        Ok((self.list(&sql, params![section, letter])?, total))
    }

    pub fn fav_paths(&self) -> Result<HashSet<String>> {
        let mut q = self.db.prepare("SELECT path FROM favorites")?;
        let rows = q.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Отмечает книгу или снимает отметку. true — теперь она в «Избранном».
    pub fn toggle_fav(&self, path: &str) -> Result<bool> {
        if self.db.execute("DELETE FROM favorites WHERE path=?1", [path])? > 0 {
            return Ok(false);
        }
        self.db.execute("INSERT INTO favorites(path, added) VALUES (?1, julianday('now'))", [path])?;
        Ok(true)
    }

    /// «Избранное», последние отмеченные сверху.
    pub fn favorites(&self) -> Result<Vec<Entry>> {
        let fields = FIELDS.split(", ").map(|f| format!("b.{f}")).collect::<Vec<_>>().join(", ");
        self.list(
            &format!("SELECT {fields} FROM favorites f JOIN books b ON b.path = f.path WHERE {} ORDER BY f.added DESC", visible("b.section")),
            [],
        )
    }
}

const EDIT: &str = "path, year, section, before, digest, home, author, title, series, num, annotation";

fn read_edit(r: &Row) -> rusqlite::Result<(String, Edit)> {
    let change = Change {
        year: r.get(1)?,
        section: r.get(2)?,
        author: r.get(6)?,
        title: r.get(7)?,
        series: r.get(8)?,
        num: r.get(9)?,
        annotation: r.get(10)?,
    };
    Ok((r.get(0)?, Edit { change, before: r.get(3)?, digest: r.get(4)?, home: r.get(5)? }))
}

fn write_edit(db: &Connection, path: &str, e: &Edit) -> rusqlite::Result<()> {
    let c = &e.change;
    db.execute(
        &format!("INSERT OR REPLACE INTO edits({EDIT}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"),
        params![path, c.year, c.section, e.before, e.digest, e.home, c.author, c.title, c.series, c.num, c.annotation],
    )?;
    Ok(())
}

/// Записывает книгу. Дата добавления у книги, которая уже была, остаётся прежней;
/// у книг из старого индекса это время файла, у новых — сейчас.
fn insert(db: &Connection, e: &Entry) -> rusqlite::Result<()> {
    let before: Option<(Option<f64>, f64)> = db
        .prepare_cached("SELECT added, mtime FROM books WHERE path=?1")?
        .query_row([&e.path], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let added = match before {
        _ if e.added > 0.0 => e.added,
        Some((Some(a), _)) => a,
        Some((None, m)) => m,
        None => std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()),
    };
    delete(db, &e.path)?;
    let key = norm(&[e.author.as_str(), &e.title, &e.series].join(" "));
    db.prepare_cached(&format!(
        "INSERT INTO books({FIELDS}, key) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
    ))?
    .execute(params![
        e.path, e.mtime, e.size, e.author, e.title, e.series, e.num, e.year, e.annotation, e.section, e.pages,
        e.lang, e.publisher, e.translator, added, key
    ])?;
    db.prepare_cached("INSERT INTO books_fts(rowid, key) VALUES (?1, ?2)")?.execute(params![db.last_insert_rowid(), key])?;
    Ok(())
}

fn delete(db: &Connection, path: &str) -> rusqlite::Result<()> {
    let old: Option<(i64, String)> = db
        .prepare_cached("SELECT id, key FROM books WHERE path=?1")?
        .query_row([path], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    if let Some((id, key)) = old {
        // поисковой таблице нужно назвать прежний текст, иначе она его не забудет
        db.prepare_cached("INSERT INTO books_fts(books_fts, rowid, key) VALUES ('delete', ?1, ?2)")?
            .execute(params![id, key])?;
        db.prepare_cached("DELETE FROM books WHERE id=?1")?.execute([id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_favorites() {
        let dir = std::env::temp_dir().join(format!("sorter-test-{}", std::process::id()));
        let folder = dir.join("Фантастика").join("А");
        std::fs::create_dir_all(&folder).unwrap();
        let book = |title: &str| {
            let num = if title == "Другая" { 2 } else { 10 };
            format!(
                "<FictionBook><title-info><author><last-name>Ёлкин</last-name></author>\
                 <book-title>{title}</book-title><sequence name=\"«Цикл»\" number=\"{num}\"/></title-info><body><p>текст</p></body></FictionBook>"
            )
        };
        std::fs::write(folder.join("1.fb2"), book("Основание")).unwrap();
        std::fs::write(folder.join("2.fb2"), book("Другая")).unwrap();
        let mut ix = Index::open(&dir).unwrap();
        let update = |ix: &mut Index| ix.update(&|_, _| {}, &|| false).unwrap();
        assert_eq!(update(&mut ix).read, 2);
        assert_eq!(update(&mut ix).read, 0); // второй раз читать нечего
        let (found, total) = ix.search("ЕЛК осн").unwrap();
        assert_eq!((total, found[0].title.as_str()), (1, "Основание"));
        assert_eq!(ix.letters("Фантастика").unwrap(), [("Е".to_string(), 2)]);
        assert!(ix.toggle_fav(&found[0].path).unwrap());

        assert_eq!(ix.series().unwrap(), [("«Цикл»".to_string(), 2)]);
        let mut f = Filter { series: Some("«Цикл»".into()), ..Default::default() };
        let titles = |f: &Filter| ix.find(f).unwrap().0.into_iter().map(|b| b.title).collect::<Vec<_>>();
        assert_eq!(titles(&f), ["Другая", "Основание"]); // по номерам
        f.query = "осн".into();
        assert_eq!(titles(&f), ["Основание"]);
        f.section = Some("Проза".into());
        assert_eq!(ix.find(&f).unwrap().1, 0);
        assert_eq!(ix.find(&Filter::default()).unwrap().1, 0);

        // книгу заменили: прежнее название забыто, отметка цела
        std::fs::write(folder.join("1.fb2"), book("Новое имя")).unwrap();
        std::fs::remove_file(folder.join("2.fb2")).unwrap();
        let u = update(&mut ix);
        assert_eq!((u.read, u.removed), (1, 1));
        assert_eq!(ix.search("основание").unwrap().1, 0);
        assert_eq!(ix.favorites().unwrap()[0].title, "Новое имя");
        assert!(!ix.toggle_fav(&found[0].path).unwrap());
        drop(ix);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    #[test]
    fn language_codes() {
        let b = |lang: &str, ru: bool| fb2::Book { lang: lang.into(), russian_text: ru, ..Default::default() };
        assert_eq!(language(&b("en", true)), "ru");
        assert_eq!(language(&b("EN", false)), "en");
        assert_eq!(language(&b("eng", false)), "en");
        assert_eq!(language(&b("uk-UA", false)), "uk");
        assert_eq!(language(&b("", false)), "");
    }
}
