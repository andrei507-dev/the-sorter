//! Повторы в библиотеке. Без --go только показывает, что нашлось; список пишет во второй аргумент.

use fb2sorter::{dupes, marks};
use std::io::Write;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let lib = Path::new(&a[1]);
    let (mut ix, _) = marks::open(lib).unwrap();
    let t = std::time::Instant::now();
    let plan = dupes::plan(&ix, &|i, n| if i % 6400 == 0 { eprintln!("{i} из {n}") }, &|| false).unwrap().unwrap();
    println!("книг с повторами {}, лишних файлов {}, {:?}", plan.books, plan.dupes.len(), t.elapsed());
    let mut why = std::collections::BTreeMap::new();
    for d in &plan.dupes {
        *why.entry(if d.why.is_empty() { "одинаковы" } else { d.why }).or_insert(0) += 1;
    }
    for (w, n) in why {
        println!("{n:>8}  {w}");
    }
    if let Some(out) = a.get(2).filter(|x| !x.starts_with("--")) {
        let mut f = std::fs::File::create(out).unwrap();
        for d in &plan.dupes {
            writeln!(f, "{}\t{}\t{}", d.remove, d.keep, d.why).unwrap();
        }
    }
    if a.iter().any(|x| x == "--go") {
        let list = dupes::free_list(lib);
        let done = dupes::carry(&mut ix, &plan, &list, &|i, n| if i % 2000 == 0 { eprintln!("{i} из {n}") }, &|| false).unwrap();
        println!("убрано {}, ошибок {}, список {:?}", done.moved, done.failed.len(), done.list);
        for f in done.failed.iter().take(20) {
            println!("  {f}");
        }
        println!("{:?}", marks::save(lib));
    }
}
