//! Проверка на пробной библиотеке (не на настоящей!): исправляет все книги и возвращает их обратно.
//! Каждая книга после этого должна совпасть с прежней до последнего байта.

use fb2sorter::edit::{self, Change};
use fb2sorter::index::{library_files, Index};
use fb2sorter::{fb2, genres, source};
use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let root = source::long_path(Path::new(&std::env::args().nth(1).expect("укажите пробную библиотеку")));
    let keep = std::env::args().any(|a| a == "--keep"); // не возвращать
    let files = || -> BTreeMap<String, Vec<u8>> {
        let name = |p: &Path| p.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
        library_files(&root).unwrap().iter().map(|f| (name(&f.full), std::fs::read(&f.full).unwrap())).collect()
    };
    let mut ix = Index::open(&root).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    let before = files();
    let (mut moved, mut failed) = (Vec::new(), BTreeMap::new());
    let start = std::time::Instant::now();
    for (i, (path, raw)) in before.iter().enumerate() {
        let all = genres::all();
        let section = all[i % all.len()].to_string();
        let some = |s: &str| Some(format!("{s} {i} «ё» & <b>"));
        let change = Change {
            author: some("Новый"),
            title: some("Название"),
            series: some("Серия"),
            annotation: some("Абзац первый\nи второй"),
            num: Some(format!("{}", i % 9)),
            year: Some(format!("{}", 1900 + i % 100)),
            section: Some(section.clone()),
        };
        match edit::apply(&mut ix, path, &change) {
            Ok(new) => {
                let b = fb2::parse(&std::fs::read(root.join(&new)).unwrap()).unwrap();
                assert!(Some(&b.year) == change.year.as_ref() && genres::group(&b.genres) == section && Some(&b.authors[0]) == change.author.as_ref() && Some(&b.title) == change.title.as_ref() && new.starts_with(&section), "{new}");
                moved.push((path.clone(), new));
            }
            Err(e) => {
                assert!(std::fs::read(root.join(path)).unwrap() == *raw, "испорчена {path}");
                *failed.entry(e.to_string()).or_insert(0) += 1;
            }
        }
    }
    println!("исправлено {} из {}, {:?}, отказы: {failed:?}", moved.len(), before.len(), start.elapsed());
    let u = ix.update(&|_, _| {}, &|| false).unwrap();
    println!("индекс после исправлений: {u:?}, книг на диске {}", files().len());
    if keep {
        return;
    }
    for (old, new) in moved.iter().rev() {
        assert_eq!(&edit::undo(&mut ix, new).unwrap(), old);
    }
    let u = ix.update(&|_, _| {}, &|| false).unwrap();
    println!("возвращено {}, индекс: {u:?}, всё как было: {}", moved.len(), files() == before);
}
