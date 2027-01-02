//! Библиотека сверяется с папкой, только когда индекс мог отстать.

use fb2sorter::history::{self, Outcome, Recorder};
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

#[test]
fn history_remembers_archives() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("sorter-history-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, lib) = (dir.join("src"), dir.join("lib"));
    std::fs::create_dir_all(src.join("Россыпь")).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    let mut z = zip::ZipWriter::new(std::fs::File::create(src.join("Архив.zip")).unwrap());
    for i in 0..3 {
        z.start_file(format!("{i}.fb2"), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"<FictionBook/>").unwrap();
    }
    z.finish().unwrap();
    std::fs::write(src.join("битый.zip"), "не архив").unwrap();
    std::fs::write(src.join("Россыпь/а.fb2"), "а").unwrap();
    std::fs::write(src.join("Россыпь/б.fb2"), "б").unwrap();
    let scan = || {
        let mut s = Source::new(&src);
        s.known = history::known(&lib);
        s.scan(&|_| {}, &|| false).unwrap();
        s
    };
    assert!(history::known(&lib).is_empty() && history::load(&lib).unwrap().is_empty());
    assert!(!lib.join(fb2sorter::index::INDEX_NAME).exists()); // чтение ничего не создаёт

    // остановили на второй книге архива
    let record = |limit: usize, whole| {
        let s = scan();
        let mut r = Recorder::new(&lib, &src, &s);
        for item in s.items().take(limit) {
            r.book(&item, if item.read().is_ok() { Outcome::Added } else { Outcome::Error });
        }
        assert_eq!(r.finish(whole), None);
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    record(2, false);
    let s = scan();
    let seen: Vec<_> = s.seen.iter().map(|(n, p)| (n.as_str(), p.whole)).collect();
    assert_eq!(seen, [("Архив.zip", false)]);
    record(9, true);
    record(1, false);
    let s = scan(); // полный разбор важнее более нового прерванного
    assert_eq!((s.seen.len(), s.seen[0].1.whole, s.rows.iter().map(|r| r.seen).sum::<usize>()), (1, true, 1));
    record(0, false); // ни одной книги — и записи нет

    let all = history::load(&lib).unwrap();
    assert_eq!(all.iter().map(|s| s.whole).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!((all[1].books(), all[1].of()), (6, [5, 0, 0, 1]));
    let parts: Vec<_> = all[1].parts.iter().map(|p| (p.name.as_str(), p.folder, p.books, p.done())).collect();
    assert_eq!(parts, [("Архив.zip", false, 3, 3), ("битый.zip", false, 1, 1), ("Россыпь", true, 2, 2)]);

    // индекс удалили: история возвращается из копии отметок
    fb2sorter::marks::save(&lib).unwrap();
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(lib.join(format!("{}{ext}", fb2sorter::index::INDEX_NAME)));
    }
    let (ix, note) = fb2sorter::marks::open(&lib).unwrap();
    assert!(note.is_none());
    drop(ix);
    assert_eq!(history::load(&lib).unwrap().len(), 3);
    std::fs::remove_dir_all(&dir).unwrap();
}
