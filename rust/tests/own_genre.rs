//! Свой жанр. Отдельный файл: список своих жанров общий на всю программу, другим тестам он мешал бы.

use fb2sorter::edit::{self, Change};
use fb2sorter::index::{self, Index};
use fb2sorter::{fb2, genres, names, sorting, source::Source};

#[test]
fn own_genre_lives_with_its_books() {
    let dir = std::env::temp_dir().join(format!("sorter-own-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, lib) = (dir.join("src"), dir.join("lib"));
    std::fs::create_dir_all(&src).unwrap();
    for n in 1..=3 {
        let text: String = (0..300).map(|i| format!("<p>номер{n} слово{i}</p>")).collect();
        let book = format!(
            "<?xml version=\"1.0\" encoding=\"windows-1251\"?><FictionBook><description><title-info><genre>странный</genre><author/>\
             <book-title>Цигун {n}</book-title><annotation><p>Журнал</p></annotation><lang>ru</lang></title-info></description><body>{text}</body></FictionBook>"
        );
        std::fs::write(src.join(format!("{n}.fb2")), encoding_rs::WINDOWS_1251.encode(&book).0).unwrap();
    }
    let sort = || {
        let mut s = Source::new(&src);
        s.scan(&|_| {}, &|| false).unwrap();
        let opt = sorting::Options { dry_run: false, min_pages: 0, sections: None };
        sorting::run(&s, &lib, &opt, &|_, _| {}, &|_, _, _| {}, &|_, _| {}, &|| false).unwrap().0
    };
    assert_eq!(sort().copied, 3);
    let mut ix = Index::open(&lib).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    let to = |s: &str| Change { section: Some(s.into()), ..Default::default() };
    let home = |n: u8| format!(r"Прочее\#\Неизвестный автор\Цигун {n}.fb2");

    for bad in ["", "Проверить", "а/б", "_Спорт", "..."] {
        assert!(edit::apply(&mut ix, &home(1), &to(bad)).is_err(), "{bad}");
    }
    let new = edit::apply(&mut ix, &home(1), &to("  Боевые  искусства & спорт ")).unwrap();
    let name = "Боевые искусства & спорт";
    assert_eq!(new, format!(r"{name}\#\Неизвестный автор\Цигун 1.fb2"));
    let second = edit::apply(&mut ix, &home(2), &to("боевые искусства & СПОРТ")).unwrap(); // тот же жанр
    assert!(second.starts_with(name));
    let b = fb2::parse(&std::fs::read(lib.join(&new)).unwrap()).unwrap();
    assert_eq!(b.genres, [name, "странный"]);
    assert!(genres::all().contains(&name) && names::all_sections().contains(&name));

    // после перезапуска жанр узнаётся по самой библиотеке
    genres::set_own([].into_iter());
    assert!(!genres::all().contains(&name));
    index::own_genres(&lib);
    assert!(genres::all().contains(&name));
    assert_eq!(genres::group(&b.genres), name);

    // из своего жанра в готовый: прежнее название из книги уходит
    let third = edit::apply(&mut ix, &second, &to("Проза")).unwrap();
    assert_eq!(fb2::parse(&std::fs::read(lib.join(&third)).unwrap()).unwrap().genres, ["prose", "странный"]);
    drop(ix);
    assert_eq!(sort().copied, 0); // исходники не раздваивают исправленное

    let mut ix = Index::open(&lib).unwrap();
    assert_eq!(edit::undo(&mut ix, &new).unwrap(), home(1));
    let source = fb2::decode(&std::fs::read(src.join("1.fb2")).unwrap());
    assert_eq!(std::fs::read_to_string(lib.join(home(1))).unwrap(), source.replace("windows-1251", "utf-8")); // в библиотеке книги лежат в utf-8
    ix.load_genres().unwrap();
    assert!(!genres::all().contains(&name)); // книг не осталось, жанра тоже
    drop(ix);
    let _ = std::fs::remove_dir_all(&dir);
}
