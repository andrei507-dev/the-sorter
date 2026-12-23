//! Обновляет индекс библиотеки, как это делает окно при открытии, и печатает, сколько книг на каком языке.
fn main() {
    let arg = std::path::PathBuf::from(std::env::args_os().nth(1).expect("укажите библиотеку"));
    let root = fb2sorter::source::long_path(&arg);
    let started = std::time::Instant::now();
    let mut ix = fb2sorter::index::Index::open(&root).unwrap();
    let done = ix.update(&|_, _| {}, &|| false).unwrap();
    println!("прочитано {}, убрано {}, за {:?}", done.read, done.removed, started.elapsed());
    let db = rusqlite::Connection::open(root.join("_индекс.sqlite")).unwrap();
    let mut q = db.prepare("SELECT COALESCE(lang,'NULL'), COUNT(*) FROM books GROUP BY 1 ORDER BY 2 DESC LIMIT 12").unwrap();
    for r in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).unwrap() {
        println!("{:?}", r.unwrap());
    }
    let mut q = db.prepare("SELECT COUNT(*), SUM(added IS NULL), SUM(publisher != ''), SUM(translator != '') FROM books").unwrap();
    println!("{:?}", q.query_row([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))).unwrap());
}
