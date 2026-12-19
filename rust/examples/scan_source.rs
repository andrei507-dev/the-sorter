//! Обходит источник, ничего не меняя: сколько книг видно и какие папки не читаются.

use fb2sorter::source::Source;
use std::path::Path;

fn main() {
    let start = std::time::Instant::now();
    for path in std::env::args().skip(1) {
        let mut s = Source::new(Path::new(&path));
        let done = s.scan(&|_| {}, &|| false);
        println!("{path}: {done:?}, папок {}, книг {}, не читается {}, {:?}", s.folders, s.books, s.errors.len(), start.elapsed());
        for e in &s.errors {
            println!("  {e}");
        }
    }
}
