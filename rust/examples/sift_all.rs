//! Разбор больших разделов по узким жанрам и «Прочего». Без --go только показывает, что куда переедет.

use fb2sorter::{genres, marks, sift};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let lib = Path::new(&a[1]);
    let (mut ix, _) = marks::open(lib).unwrap();
    let mut from: Vec<&str> = vec![genres::OTHER_GENRE];
    from.extend(["Фантастика", "Проза", "Наука и образование", "Документальная литература"]);
    let plan = sift::plan(&ix, &from, &|_, _| {}, &|| false).unwrap().unwrap();
    println!("переедут {}, останутся {}", plan.moves.len(), plan.left);
    for (s, n) in plan.sections() {
        println!("{n:>8}  {s}");
    }
    if a.iter().any(|x| x == "--go") {
        let list = sift::free_list(lib, &plan);
        let done = sift::carry(&mut ix, &plan, &list, &|i, n| if i % 5000 == 0 { eprintln!("{i} из {n}") }, &|| false).unwrap();
        println!("перенесено {}, ошибок {}, список {:?}", done.moved, done.failed.len(), done.list);
        for f in done.failed.iter().take(20) {
            println!("  {f}");
        }
        println!("{:?}", marks::save(lib));
    }
}
