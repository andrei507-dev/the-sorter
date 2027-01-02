//! Библиотека сверяется с папкой, только когда индекс мог отстать.

use fb2sorter::index::Index;
use fb2sorter::sorting::{self, Options};
use fb2sorter::source::Source;

#[test]
fn checked_only_when_needed() {
    let dir = std::env::temp_dir().join(format!("sorter-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, lib) = (dir.join("src"), dir.join("lib"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    let text: String = (0..400).map(|i| format!("<p>слово{i}</p>")).collect();
    let book = |title: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><description><title-info><genre>sf</genre><author><last-name>Лем</last-name></author>\
             <book-title>{title}</book-title><lang>ru</lang></title-info></description><body>{text}</body></FictionBook>"
        )
    };
    std::fs::write(src.join("а.fb2"), book("Солярис")).unwrap();
    let sort = |dry_run| {
        let mut s = Source::new(&src);
        s.scan(&|_| {}, &|| false).unwrap();
        let opt = Options { dry_run, min_pages: 0, sections: None };
        sorting::run(&s, &lib, &opt, &|_, _| {}, &|_, _| {}, &|_, _| {}, &|| false).unwrap().0
    };
    let due = || Index::open(&lib).unwrap().check_due().unwrap();
    assert!(due()); // ещё ни разу не проверяли
    sort(true);
    assert!(!due()); // пробный прогон сверил, но ничего не добавил
    assert_eq!(sort(false).copied, 1);
    assert!(due()); // новой книги в индексе пока нет
    let mut ix = Index::open(&lib).unwrap();
    ix.update(&|_, _| {}, &|| true).unwrap();
    assert!(ix.check_due().unwrap()); // остановили на полпути
    ix.update(&|_, _| {}, &|| false).unwrap();
    assert!(!ix.check_due().unwrap() && ix.checked().unwrap().is_some());
    assert_eq!((ix.count().unwrap(), sort(false).already), (1, 1));
    assert!(!due()); // всё уже было в библиотеке
    drop(ix);
    std::fs::remove_dir_all(&dir).unwrap();
}
