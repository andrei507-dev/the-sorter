//! Разбор «Прочего»: книги переезжают целыми, а индекс, избранное, исправления и серии едут с ними.

use fb2sorter::edit::{self, Change};
use fb2sorter::index::Index;
use fb2sorter::{sift, sorting, source::Source};
use std::cell::Cell;

#[test]
fn other_books_find_their_place() {
    let dir = std::env::temp_dir().join(format!("sorter-sift-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, lib) = (dir.join("src"), dir.join("lib"));
    std::fs::create_dir_all(&src).unwrap();
    let book = |title: &str, genre: &str| {
        let text: String = (0..300).map(|i| format!("<p>{title} слово{i}</p>")).collect();
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><description><title-info><genre>{genre}</genre><author><last-name>Лем</last-name></author>\
             <book-title>{title}</book-title><annotation><p>а</p></annotation><lang>ru</lang><sequence name=\"Цикл\"/></title-info></description><body>{text}</body></FictionBook>"
        )
    };
    let all = [("Один", "litrpg"), ("Два", "sf_litrpg"), ("Три", "russian_contemporary"), ("Четыре", "other"), ("Пять", "periodic")];
    for (t, g) in all {
        std::fs::write(src.join(format!("{t}.fb2")), book(t, g)).unwrap();
    }
    // как разложила прежняя версия: все в «Прочем»
    let old = lib.join(r"Прочее\Л\Лем");
    std::fs::create_dir_all(&old).unwrap();
    for (t, g) in all {
        std::fs::write(old.join(format!("{t}.fb2")), book(t, g)).unwrap();
    }
    std::fs::create_dir_all(lib.join(r"Проза\Л\лем")).unwrap();
    std::fs::write(lib.join(r"Проза\Л\Лем\Три.fb2"), book("Три другое", "prose")).unwrap(); // имя занято

    let mut ix = Index::open(&lib).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    ix.toggle_fav(r"Прочее\Л\Лем\Один.fb2").unwrap();
    let two = edit::apply(&mut ix, r"Прочее\Л\Лем\Два.fb2", &Change { year: Some("1961".into()), ..Default::default() }).unwrap();
    assert_eq!(two, r"Прочее\Л\Лем\Два 1961.fb2");

    let plan = sift::plan(&ix, &["Прочее"], &|_, _| {}, &|| false).unwrap().unwrap();
    assert_eq!((plan.moves.len(), plan.left), (4, 1));
    assert_eq!(plan.sections()[0], ("ЛитРПГ", 2)); // ЛитРПГ, проза, периодика
    assert!(sift::plan(&ix, &["Прочее"], &|_, _| {}, &|| true).unwrap().is_none());

    // остановили после первой книги, потом продолжили
    let n = Cell::new(0);
    let stop = || n.replace(n.get() + 1) == 1;
    let first = sift::carry(&mut ix, &plan, &sift::free_list(&lib, &plan), &|_, _| {}, &stop).unwrap();
    assert_eq!((first.moved, first.failed.len()), (1, 0));
    let plan = sift::plan(&ix, &["Прочее"], &|_, _| {}, &|| false).unwrap().unwrap();
    let done = sift::carry(&mut ix, &plan, &sift::free_list(&lib, &plan), &|_, _| {}, &|| false).unwrap();
    assert_eq!((done.moved, done.failed.len()), (3, 0));
    assert!(done.list.unwrap().ends_with("_Разбор Прочего 2.txt"));

    assert_eq!(std::fs::read_to_string(lib.join(r"ЛитРПГ\Л\Лем\Один.fb2")).unwrap(), book("Один", "litrpg"));
    assert!(lib.join(r"ЛитРПГ\Л\Лем\Два 1961.fb2").exists());
    assert!(ix.paths_in("Проза").unwrap().contains(&r"Проза\Л\лем\Три 2.fb2".to_string())); // папка названа как на диске
    assert!(lib.join(r"Периодика\Л\Лем\Пять.fb2").exists());
    assert!(lib.join(r"Прочее\Л\Лем\Четыре.fb2").exists());
    assert!(lib.join(r"ЛитРПГ\Л\Лем\Серия Цикл.txt").exists());
    assert_eq!(ix.favorites().unwrap()[0].path, r"ЛитРПГ\Л\Лем\Один.fb2");
    let same = ix.update(&|_, _| {}, &|| false).unwrap();
    assert_eq!((same.read, same.removed), (0, 0)); // индекс уже верен
    assert_eq!(edit::undo(&mut ix, r"ЛитРПГ\Л\Лем\Два 1961.fb2").unwrap(), r"Прочее\Л\Лем\Два.fb2");
    drop(ix);

    let mut s = Source::new(&src);
    s.scan(&|_| {}, &|| false).unwrap();
    let opt = sorting::Options { dry_run: false, min_pages: 0, sections: None };
    let stats = sorting::run(&s, &lib, &opt, &|_, _| {}, &|_, _, _| {}, &|_, _| {}, &|| false).unwrap().0;
    assert_eq!((stats.copied, stats.already), (0, 5)); // новая сортировка ничего не раздваивает
    let _ = std::fs::remove_dir_all(&dir);
}
