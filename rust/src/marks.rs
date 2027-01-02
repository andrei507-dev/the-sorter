//! Запасные копии ваших отметок: «Избранное», исправления книг и снятые галочки «18+», а с ними история сортировок.
//! Список книг для поиска программа всегда соберёт заново, а эти отметки взять больше неоткуда.
//! Копия лежит рядом с индексом, а по желанию ещё и во второй папке, хоть сетевой. Хранятся три последние, по одной в день.

use crate::history;
use crate::index::{self, Index, INDEX_NAME};
use crate::lang::t;
use crate::source::long_path;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

type Result<T> = index::Result<T>;

const BASE: &str = "_Отметки";
const KEEP: usize = 3;
const TABLES: [&str; 3] = ["favorites", "edits", "not_adult"];

static SECOND: RwLock<Option<PathBuf>> = RwLock::new(None);
static WRITING: Mutex<()> = Mutex::new(()); // две копии одновременно не пишем

/// Вторая папка для копий из настроек.
pub fn set_second(dir: Option<PathBuf>) {
    if let Ok(mut s) = SECOND.write() {
        *s = dir.filter(|d| !d.as_os_str().is_empty());
    }
}

fn second() -> Option<PathBuf> {
    SECOND.read().ok().and_then(|s| s.clone())
}

/// Копии в папке, от последней к старым. Во второй папке в имени есть и название библиотеки: туда могут писать несколько.
fn copies(dir: &Path, library: &Path) -> Vec<PathBuf> {
    let base = if dir == library {
        BASE.to_string()
    } else {
        let name = library.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        format!("{BASE} {name}")
    };
    (1..=KEEP).map(|i| dir.join(if i == 1 { format!("{base}.sqlite") } else { format!("{base} {i}.sqlite") })).collect()
}

/// SQLite не открывает пути вида \\?\C:\…, ему нужен обычный.
fn plain(p: &Path) -> String {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(net) => format!(r"\\{net}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
    }
}

fn day(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 86_400
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

/// Пишет копию в папку. Прежняя копия сдвигается, только если она сделана в другой день.
fn save_to(db: &Connection, dir: &Path, library: &Path) -> Result<()> {
    let files = copies(dir, library);
    let tmp = files[0].with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    db.execute("ATTACH DATABASE ?1 AS m", [plain(&tmp)])?;
    let written = (|| -> rusqlite::Result<()> {
        for table in TABLES.iter().chain(&history::TABLES) {
            db.execute_batch(&format!("CREATE TABLE m.{table} AS SELECT * FROM main.{table}"))?;
        }
        db.execute_batch("CREATE TABLE m.info(key TEXT PRIMARY KEY, value)")?;
        db.execute("INSERT INTO m.info VALUES ('saved', ?1)", [now()])?;
        Ok(())
    })();
    db.execute_batch("DETACH DATABASE m")?;
    written?;
    let old = std::fs::metadata(&files[0]).and_then(|m| m.modified());
    if old.is_ok_and(|t| day(t) != day(SystemTime::now())) {
        for i in (1..KEEP).rev() {
            if files[i - 1].exists() {
                std::fs::rename(&files[i - 1], &files[i])?;
            }
        }
    }
    std::fs::rename(&tmp, &files[0])?;
    Ok(())
}

/// Сохраняет отметки рядом с индексом и во второй папке. Ошибка — только если не удалось нигде.
/// Ok(Some(текст)) — во вторую папку записать не удалось.
pub fn save(library: &Path) -> Result<Option<String>> {
    let _one = WRITING.lock();
    let library = long_path(library);
    let db = Connection::open_with_flags(library.join(INDEX_NAME), OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?; // без CREATE не создать и файл копии
    db.busy_timeout(Duration::from_secs(30))?;
    save_to(&db, &library, &library)?;
    let Some(dir) = second() else { return Ok(None) };
    let far = (|| -> Result<()> {
        std::fs::create_dir_all(long_path(&dir))?;
        save_to(&db, &long_path(&dir), &library)
    })();
    Ok(far.err().map(|e| format!("{}: {e}", dir.display())))
}

/// Есть ли в индексе хоть одна отметка.
fn has_marks(db: &Connection) -> Result<bool> {
    for table in TABLES {
        if db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table})"), [], |r| r.get::<_, bool>(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Когда сделана копия. Испорченная копия не годится.
fn saved_at(path: &Path) -> Option<f64> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    db.query_row("SELECT value FROM info WHERE key='saved'", [], |r| r.get(0)).ok()
}

/// Новый индекс без отметок: берёт их из самой свежей копии. Возвращает, сколько отметок вернулось.
pub fn restore(ix: &Index) -> Result<usize> {
    let db = ix.connection();
    if has_marks(db)? {
        return Ok(0);
    }
    let library = ix.library().to_path_buf();
    let mut all: Vec<PathBuf> = copies(&library, &library);
    if let Some(dir) = second() {
        all.extend(copies(&long_path(&dir), &library));
    }
    let best = all.iter().filter_map(|p| Some((saved_at(p)?, p))).max_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, path)) = best else { return Ok(0) };
    db.execute("ATTACH DATABASE ?1 AS m", [plain(path)])?;
    let copied = (|| -> rusqlite::Result<usize> {
        let mut n = 0;
        for table in TABLES.iter().chain(&history::TABLES) {
            // копию могла сделать прежняя версия, в которой столбцов было меньше
            let columns = |schema: &str| -> rusqlite::Result<Vec<String>> {
                let mut q = db.prepare(&format!("SELECT name FROM {schema}.pragma_table_info('{table}')"))?;
                let rows = q.query_map([], |r| r.get(0))?;
                rows.collect()
            };
            let theirs = columns("m")?;
            let both: Vec<String> = columns("main")?.into_iter().filter(|c| theirs.contains(c)).collect();
            if both.is_empty() {
                continue;
            }
            let list = both.join(", ");
            let back = db.execute(&format!("INSERT OR IGNORE INTO main.{table}({list}) SELECT {list} FROM m.{table}"), [])?;
            if TABLES.contains(table) {
                n += back; // история сортировок возвращается молча
            }
        }
        Ok(n)
    })();
    db.execute_batch("DETACH DATABASE m")?;
    Ok(copied?)
}

/// Индекс не открывается: файл испорчен. Откладывает его в сторону, чтобы собрать новый.
pub fn set_aside(library: &Path) -> Result<()> {
    let library = long_path(library);
    for ext in ["", "-wal", "-shm"] {
        let from = library.join(format!("{INDEX_NAME}{ext}"));
        if from.exists() {
            let to = library.join(format!("{INDEX_NAME}{ext}.испорчен"));
            let _ = std::fs::remove_file(&to);
            std::fs::rename(&from, &to)?;
        }
    }
    Ok(())
}

/// Испорчен ли файл индекса, судя по ошибке.
pub fn damaged(e: &(dyn std::error::Error + 'static)) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    matches!(e.downcast_ref::<rusqlite::Error>(), Some(rusqlite::Error::SqliteFailure(f, _)) if matches!(f.code, DatabaseCorrupt | NotADatabase))
}

/// Открывает индекс библиотеки. Испорченный откладывает и начинает новый, отметки возвращаются из копии.
/// Второй ответ — что сказать человеку.
pub fn open(library: &Path) -> Result<(Index, Option<String>)> {
    let mut note = None;
    let ix = match Index::open(&long_path(library)) {
        Err(e) if damaged(e.as_ref()) => {
            set_aside(library)?;
            note = Some(t("Файл индекса был испорчен, программа собирает его заново.", "The index file was damaged, the program is rebuilding it.").to_string());
            Index::open(&long_path(library))?
        }
        other => other?,
    };
    let back = restore(&ix)?;
    if back > 0 {
        note = Some(crate::tr!("Отметки взяты из запасной копии: {back}", "Marks restored from the backup: {back}"));
    }
    Ok((ix, note))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{self, Change};

    #[test]
    fn saves_rotates_and_brings_back() {
        let dir = std::env::temp_dir().join(format!("sorter-marks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (lib, far) = (dir.join("Библиотека"), dir.join("сеть"));
        std::fs::create_dir_all(lib.join("Проза")).unwrap();
        for t in ["Солярис", "Эдем"] {
            let book = format!("<FictionBook><description><title-info><genre>prose</genre><author><last-name>Лем</last-name></author><book-title>{t}</book-title><lang>ru</lang></title-info></description><body><p>а</p></body></FictionBook>");
            std::fs::write(lib.join(format!("Проза/{t}.fb2")), book).unwrap();
        }
        set_second(Some(far.clone()));
        let (mut ix, note) = open(&lib).unwrap();
        assert!(note.is_none());
        ix.update(&|_, _| {}, &|| false).unwrap();
        ix.toggle_fav(r"Проза\Солярис.fb2").unwrap();
        let new = edit::apply(&mut ix, r"Проза\Эдем.fb2", &Change { year: Some("1959".into()), ..Default::default() }).unwrap();
        ix.keep(&[r"Проза\Солярис.fb2".into()]).unwrap();
        assert_eq!(save(&lib).unwrap(), None);
        let near = copies(&lib, &lib);
        assert!(near[0].exists() && copies(&far, &lib)[0].exists() && !near[1].exists());
        // копия вчерашняя: сегодня она сдвигается, а не переписывается
        let yesterday = SystemTime::now() - Duration::from_secs(86_400);
        std::fs::File::options().write(true).open(&near[0]).unwrap().set_modified(yesterday).unwrap();
        save(&lib).unwrap();
        assert!(near[1].exists() && !near[2].exists());
        drop(ix);

        // индекс испорчен: его откладывают, собирают заново и возвращают отметки
        for ext in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(lib.join(format!("{INDEX_NAME}{ext}")));
        }
        std::fs::write(lib.join(INDEX_NAME), vec![7u8; 4096]).unwrap();
        let (mut ix, note) = open(&lib).unwrap();
        assert!(note.is_some_and(|n| n.contains('3')), "три отметки");
        assert!(lib.join(format!("{INDEX_NAME}.испорчен")).exists());
        ix.update(&|_, _| {}, &|| false).unwrap();
        assert_eq!(ix.favorites().unwrap()[0].path, r"Проза\Солярис.fb2");
        assert_eq!(edit::undo(&mut ix, &new).unwrap(), r"Проза\Эдем.fb2");
        assert!(open(&lib).unwrap().1.is_none(), "отметки уже есть, второй раз не берутся");
        drop(ix);

        // индекс удалили, рядом копии нет: берётся из второй папки
        for f in std::fs::read_dir(&lib).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with('_') {
                std::fs::remove_file(f.path()).unwrap();
            }
        }
        let (ix, note) = open(&lib).unwrap();
        assert!(note.is_some());
        drop(ix);
        set_second(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
