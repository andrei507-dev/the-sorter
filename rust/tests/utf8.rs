//! Перевод книг в utf-8 при сортировке: повторы и исправленные книги узнаются и после него.

use encoding_rs::WINDOWS_1251;
use fb2sorter::edit::{self, Change};
use fb2sorter::index::Index;
use fb2sorter::sorting::{self, Options, Stats};
use fb2sorter::source::Source;
use std::path::{Path, PathBuf};

fn book(title: &str, label: &str) -> String {
    let text: String = (0..400).map(|i| format!("<p>{title} слово{i}</p>")).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"{label}\"?><FictionBook><description><title-info><genre>sf</genre><author><last-name>Лем</last-name></author>\
         <book-title>{title}</book-title><date>1961</date><lang>ru</lang></title-info></description><body>{text}</body></FictionBook>"
    )
}

fn old(title: &str) -> Vec<u8> {
    WINDOWS_1251.encode(&book(title, "windows-1251")).0.into_owned()
}

fn sort(src: &Path, lib: &Path, dry_run: bool) -> Stats {
    let mut s = Source::new(src);
    s.scan(&|_| {}, &|| false).unwrap();
    let opt = Options { dry_run, min_pages: 0, sections: None };
    sorting::run(&s, lib, &opt, &|_, _| {}, &|_, _, _| {}, &|_, _| {}, &|| false).unwrap().0
}

/// Пути книг библиотеки, как они записаны в индексе.
fn paths(lib: &Path) -> Vec<String> {
    let mut ix = Index::open(lib).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    ix.catalog().unwrap().into_iter().map(|c| c.0).collect()
}

fn dirs(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("sorter-utf8-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, lib) = (dir.join("src"), dir.join("lib"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    (dir, src, lib)
}

fn change() -> Change {
    Change { year: Some("1970".into()), ..Default::default() }
}

#[test]
fn new_books_become_utf8() {
    let (dir, src, lib) = dirs("new");
    std::fs::write(src.join("1.fb2"), old("Солярис")).unwrap();
    std::fs::write(src.join("2.fb2"), book("Солярис", "utf-8")).unwrap(); // та же книга, но уже в utf-8
    let odd = WINDOWS_1251.encode(&book("Эдем", "koi8-r")).0.into_owned(); // кодировка указана неверно
    std::fs::write(src.join("3.fb2"), &odd).unwrap();

    let s = sort(&src, &lib, true);
    assert_eq!((s.copied, s.recoded, s.duplicates, s.odd_encoding.len()), (2, 1, 1, 1));
    let s = sort(&src, &lib, false);
    assert_eq!((s.copied, s.recoded, s.duplicates, s.odd_encoding.len()), (2, 1, 1, 1));
    assert_eq!(std::fs::read(lib.join(&s.odd_encoding[0])).unwrap(), odd);
    assert_eq!(Path::new(&s.odd_encoding[0]), Path::new("_Кодировка не распознана/3.fb2")); // своя папка, имя файла прежнее
    let sol = paths(&lib).into_iter().find(|p| p.contains("Солярис")).unwrap();
    assert_eq!(std::fs::read_to_string(lib.join(&sol)).unwrap(), book("Солярис", "utf-8"));
    assert_eq!(std::fs::read(src.join("1.fb2")).unwrap(), old("Солярис")); // исходник не тронут

    let s = sort(&src, &lib, false);
    assert_eq!((s.copied, s.replaced, s.recoded, s.already), (0, 0, 0, 2));

    // исправили уже переведённую книгу: исходник узнаётся, отмена возвращает прежний файл
    let mut ix = Index::open(&lib).unwrap();
    let now = edit::apply(&mut ix, &sol, &change()).unwrap();
    drop(ix);
    let s = sort(&src, &lib, false);
    assert_eq!((s.copied, s.replaced, paths(&lib).len()), (0, 0, 2));
    let back = edit::undo(&mut Index::open(&lib).unwrap(), &now).unwrap();
    assert_eq!(std::fs::read_to_string(lib.join(back)).unwrap(), book("Солярис", "utf-8"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_library_books_are_recognized() {
    let (dir, src, lib) = dirs("old");
    std::fs::write(src.join("1.fb2"), old("Солярис")).unwrap();
    let shelf = lib.join("Фантастика").join("Л").join("Лем");
    std::fs::create_dir_all(&shelf).unwrap();
    std::fs::write(shelf.join("Солярис 1961.fb2"), old("Солярис")).unwrap(); // положена прежней версией программы

    let s = sort(&src, &lib, false);
    assert_eq!((s.already, s.copied, s.replaced, s.recoded), (1, 0, 0, 0));
    let path = paths(&lib).remove(0);
    assert_eq!(std::fs::read(lib.join(&path)).unwrap(), old("Солярис"));

    // её же исправили прежней версией, название и автор стали другими
    let other = Change { title: Some("Другая".into()), author: Some("Иванов Иван".into()), ..change() };
    let mut ix = Index::open(&lib).unwrap();
    let now = edit::apply(&mut ix, &path, &other).unwrap();
    drop(ix);
    let s = sort(&src, &lib, false);
    assert_eq!((s.already, s.copied, s.replaced, paths(&lib).len()), (1, 0, 0, 1));
    let back = edit::undo(&mut Index::open(&lib).unwrap(), &now).unwrap();
    assert_eq!(std::fs::read(lib.join(back)).unwrap(), old("Солярис"));
    let _ = std::fs::remove_dir_all(&dir);
}
