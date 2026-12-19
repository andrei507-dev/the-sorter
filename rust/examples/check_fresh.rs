//! Только чтение: сколько книг новая версия сочтёт изменёнными в готовой библиотеке.
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::PathBuf;

fn main() {
    let arg = PathBuf::from(std::env::args_os().nth(1).expect("укажите библиотеку"));
    let root = fb2sorter::source::long_path(&arg);
    let db = Connection::open_with_flags(arg.join("_индекс.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut q = db.prepare("SELECT path, mtime, size, pages FROM books").unwrap();
    let rows = q.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))).unwrap();
    let mut known: HashMap<String, (f64, i64, Option<i64>)> = rows.map(|r| r.unwrap()).collect();
    let (total, mut same, mut changed, mut new) = (known.len(), 0, 0, 0);
    for f in fb2sorter::index::library_files(&root).unwrap() {
        match known.remove(f.full.strip_prefix(&root).unwrap().to_str().unwrap()) {
            Some((m, s, Some(_))) if m == f.mtime && s == f.size as i64 => same += 1,
            Some(_) => changed += 1,
            None => new += 1,
        }
    }
    println!("в индексе {total}, совпало {same}, изменено {changed}, новых {new}, исчезло {}", known.len());
}
