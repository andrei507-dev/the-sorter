//! История сортировок: когда, откуда и что добавляли в библиотеку. Лежит вместе с индексом, поэтому у каждой
//! библиотеки своя. Пробные прогоны в неё не попадают.

use crate::index::{Index, Result, INDEX_NAME};
use crate::source::{long_path, Item, Source};
use rusqlite::{params, Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const TABLES: [&str; 2] = ["sorts", "sort_parts"];

/// Номер сортировки — её начало в миллисекундах с 1970 года.
pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS sorts(id INTEGER PRIMARY KEY, source TEXT, whole INTEGER);
    CREATE TABLE IF NOT EXISTS sort_parts(
        sort INTEGER, n INTEGER, name TEXT, folder INTEGER, size INTEGER, books INTEGER,
        added INTEGER, repeats INTEGER, skipped INTEGER, errors INTEGER, PRIMARY KEY(sort, n)) WITHOUT ROWID;";

/// Чем кончилось дело с книгой.
#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Added,
    Repeat,
    Skipped,
    Error,
}

/// Архив источника или папка с отдельными книгами.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    pub books: usize,
    pub of: [usize; 4], // по порядку Outcome
}

impl Part {
    pub fn done(&self) -> usize {
        self.of.iter().sum()
    }
}

#[derive(Clone, Debug)]
pub struct Sort {
    pub id: i64,
    pub source: String,
    pub whole: bool, // дошла до конца
    pub parts: Vec<Part>,
}

impl Sort {
    pub fn books(&self) -> usize {
        self.parts.iter().map(|p| p.books).sum()
    }

    pub fn of(&self) -> [usize; 4] {
        std::array::from_fn(|i| self.parts.iter().map(|p| p.of[i]).sum())
    }
}

/// Когда архив уже добавляли.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Past {
    pub id: i64,
    pub whole: bool, // разобрали все его книги
}

/// Архивы, которые уже добавляли: по имени файла и размеру.
pub type Known = HashMap<(String, u64), Past>;

pub fn key(name: &str, size: u64) -> (String, u64) {
    (name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase(), size)
}

/// Индекса или истории ещё нет — значит, ничего и не добавляли.
pub fn known(library: &Path) -> Known {
    let read = || -> rusqlite::Result<Known> {
        let db = Connection::open_with_flags(long_path(library).join(INDEX_NAME), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        // неоткрывшийся архив добавленным не считается; полный разбор важнее прерванного, новый — старого
        let mut q = db.prepare(
            "SELECT name, size, sort, added+repeats+skipped+errors >= books AS whole FROM sort_parts
             WHERE folder=0 AND added+repeats+skipped > 0 ORDER BY whole, sort",
        )?;
        let rows = q.query_map([], |r| Ok((key(&r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64), Past { id: r.get(2)?, whole: r.get(3)? })))?;
        rows.collect()
    };
    read().unwrap_or_default()
}

/// Все сортировки, новые сверху.
pub fn load(library: &Path) -> Result<Vec<Sort>> {
    let library = long_path(library);
    if !library.join(INDEX_NAME).is_file() {
        return Ok(Vec::new());
    }
    let ix = Index::open(&library)?;
    let db = ix.connection();
    let mut parts: HashMap<i64, Vec<Part>> = HashMap::new();
    let mut q = db.prepare("SELECT sort, name, folder, size, books, added, repeats, skipped, errors FROM sort_parts ORDER BY sort, n")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let n = |i| r.get::<_, i64>(i).map(|x| x.max(0) as usize);
        let part = Part { name: r.get(1)?, folder: r.get(2)?, size: n(3)? as u64, books: n(4)?, of: [n(5)?, n(6)?, n(7)?, n(8)?] };
        parts.entry(r.get(0)?).or_default().push(part);
    }
    let mut q = db.prepare("SELECT id, source, whole FROM sorts ORDER BY id DESC")?;
    let sorts = q.query_map([], |r| Ok(Sort { id: r.get(0)?, source: r.get(1)?, whole: r.get(2)?, parts: vec![] }))?;
    sorts.map(|s| s.map(|s| Sort { parts: parts.remove(&s.id).unwrap_or_default(), ..s }).map_err(Into::into)).collect()
}

/// Ведёт запись об идущей сортировке. Начало записывается с первой книгой: если компьютер выключится,
/// в истории останется след «не до конца».
pub struct Recorder {
    library: PathBuf,
    source: String,
    parts: Vec<Part>,
    part_of: Vec<usize>, // часть каждого файла источника
    id: Option<i64>,
    failed: Option<String>,
}

impl Recorder {
    pub fn new(library: &Path, from: &Path, source: &Source) -> Self {
        let (parts, part_of) = source.parts();
        Recorder { library: long_path(library), source: from.display().to_string(), parts, part_of, id: None, failed: None }
    }

    /// С книгой разобрались.
    pub fn book(&mut self, item: &Item, outcome: Outcome) {
        if let Some(p) = self.part_of.get(item.file).and_then(|&n| self.parts.get_mut(n)) {
            p.of[outcome as usize] += 1;
        }
        if self.id.is_none() {
            let id = chrono::Local::now().timestamp_millis();
            self.id = Some(id);
            self.failed = self.write(id, false).err().map(|e| e.to_string());
        }
    }

    /// Сортировка кончилась; whole — дошла до конца. Ошибка записи самой сортировке не мешает.
    pub fn finish(mut self, whole: bool) -> Option<String> {
        if let Some(id) = self.id {
            self.failed = self.write(id, whole).err().map(|e| e.to_string());
        }
        self.failed
    }

    fn write(&self, id: i64, whole: bool) -> Result<()> {
        let ix = Index::open(&self.library)?;
        let tx = ix.connection().unchecked_transaction()?;
        tx.execute("INSERT OR REPLACE INTO sorts VALUES(?1, ?2, ?3)", params![id, self.source, whole])?;
        {
            let mut q = tx.prepare("INSERT OR REPLACE INTO sort_parts VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?;
            for (n, p) in self.parts.iter().enumerate() {
                let of = p.of.map(|x| x as i64);
                q.execute(params![id, n as i64, p.name, p.folder, p.size as i64, p.books as i64, of[0], of[1], of[2], of[3]])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
