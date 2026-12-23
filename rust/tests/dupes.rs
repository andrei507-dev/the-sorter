//! Повторы в библиотеке и замена при сортировке: лучший вариант остаётся, лишний уходит в «_Заменённые».

use fb2sorter::edit::{self, Change};
use fb2sorter::index::Index;
use fb2sorter::{dupes, names, sorting, source::Source};

fn book(title: &str, extra: &str, version: &str) -> String {
    let text: String = (0..400).map(|i| format!("<p>{title} слово{i}</p>")).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><description><title-info><genre>sf</genre><author><last-name>Лем</last-name></author>\
         <book-title>{title}</book-title><lang>ru</lang></title-info><document-info><id>id-{title}</id><version>{version}</version></document-info></description>\
         <body>{text}{extra}</body></FictionBook>"
    )
}

#[test]
fn duplicates_go_aside() {
    let dir = std::env::temp_dir().join(format!("sorter-dupes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lib = dir.join("lib");
    let shelf = lib.join(r"Фантастика\Л\Лем");
    std::fs::create_dir_all(&shelf).unwrap();
    let ads = "<p>Скачано с сайта flibusta.is</p>".repeat(30);
    std::fs::write(shelf.join("Солярис.fb2"), book("Солярис", &ads, "1.0")).unwrap();
    std::fs::write(shelf.join("Солярис 2.fb2"), book("Солярис", "", "2.0")).unwrap(); // новее
    std::fs::write(shelf.join("Эдем.fb2"), book("Эдем", "", "1.0")).unwrap();
    std::fs::write(shelf.join("Эдем 2.fb2"), book("Эдем", "", "1.1")).unwrap();
    std::fs::write(shelf.join("Непобедимый.fb2"), book("Непобедимый", "", "1.0")).unwrap(); // повторов нет

    let mut ix = Index::open(&lib).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    ix.toggle_fav(r"Фантастика\Л\Лем\Солярис.fb2").unwrap();
    // «Эдем» вы исправили: эта книга останется, хоть версия у неё и старше
    let eden = edit::apply(&mut ix, r"Фантастика\Л\Лем\Эдем.fb2", &Change { year: Some("1959".into()), ..Default::default() }).unwrap();

    let plan = dupes::plan(&ix, &|_, _| {}, &|| false).unwrap().unwrap();
    assert_eq!((plan.books, plan.dupes.len()), (2, 2));
    let sol = plan.dupes.iter().find(|d| d.remove.contains("Солярис")).unwrap();
    assert_eq!((sol.remove.as_str(), sol.keep.as_str()), (r"Фантастика\Л\Лем\Солярис.fb2", r"Фантастика\Л\Лем\Солярис 2.fb2"));
    let ed = plan.dupes.iter().find(|d| d.remove.contains("Эдем")).unwrap();
    assert_eq!(ed.keep, eden);

    let done = dupes::carry(&mut ix, &plan, &dupes::free_list(&lib), &|_, _| {}, &|| false).unwrap();
    assert_eq!((done.moved, done.failed.len()), (2, 0));
    assert!(done.list.unwrap().ends_with("_Повторы 1.txt"));
    let aside = lib.join(names::REPLACED).join(r"Фантастика\Л\Лем\Солярис.fb2");
    assert_eq!(std::fs::read_to_string(&aside).unwrap(), book("Солярис", &ads, "1.0"));
    assert!(!shelf.join("Солярис.fb2").exists() && shelf.join("Солярис 2.fb2").exists());
    assert!(ix.fav_paths().unwrap().contains(r"Фантастика\Л\Лем\Солярис 2.fb2")); // избранное перешло
    assert_eq!(ix.count().unwrap(), 3);

    // заменённые файлы не попадают в индекс и при следующей проверке
    let mut again = Index::open(&lib).unwrap();
    again.update(&|_, _| {}, &|| false).unwrap();
    assert_eq!(again.count().unwrap(), 3);
    assert!(dupes::plan(&again, &|_, _| {}, &|| false).unwrap().unwrap().dupes.is_empty());

    // сортировка: новая версия «Непобедимого» заменяет прежнюю, прежняя уходит в «_Заменённые»
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("n.fb2"), book("Непобедимый", "", "3.0")).unwrap();
    drop(again);
    let mut source = Source::new(&src);
    source.scan(&|_| {}, &|| false).unwrap();
    let opt = sorting::Options { dry_run: false, min_pages: 0, sections: None };
    let s = sorting::run(&source, &lib, &opt, &|_, _| {}, &|_, _, _| {}, &|_, _| {}, &|| false).unwrap().0;
    assert_eq!(s.replaced, 1);
    assert!(s.swaps[0].contains("новее версия файла") || s.swaps[0].contains("newer file version"));
    assert!(std::fs::read_to_string(shelf.join("Непобедимый.fb2")).unwrap().contains("<version>3.0"));
    assert!(lib.join(names::REPLACED).join(r"Фантастика\Л\Лем\Непобедимый.fb2").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
