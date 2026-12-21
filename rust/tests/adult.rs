//! «18+»: сбор, снятые галочки, скрытие и новая сортировка. Отдельный файл: скрытие общее на всю программу.

use fb2sorter::adult::{self, SECTION};
use fb2sorter::edit::{self, Change};
use fb2sorter::index::{Filter, Index};
use fb2sorter::sift::{self, Plan};
use fb2sorter::{sorting, source::Source};

#[test]
fn collects_hides_and_keeps_collecting() {
    let dir = std::env::temp_dir().join(format!("sorter-adult-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, lib) = (dir.join("src"), dir.join("lib"));
    std::fs::create_dir_all(&src).unwrap();
    let put = |title: &str, genre: &str| {
        let text: String = (0..400).map(|i| format!("<p>{title} слово{i}</p>")).collect();
        let book = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook><description><title-info><genre>{genre}</genre><author><last-name>Лем</last-name></author>\
             <book-title>{title}</book-title><annotation><p>а</p></annotation><lang>ru</lang></title-info></description><body>{text}</body></FictionBook>"
        );
        std::fs::write(src.join(format!("{title}.fb2")), book).unwrap();
    };
    let sort = || {
        let mut s = Source::new(&src);
        s.scan(&|_| {}, &|| false).unwrap();
        let opt = sorting::Options { dry_run: false, min_pages: 0, sections: None };
        sorting::run(&s, &lib, &opt, &|_, _| {}, &|_, _, _| {}, &|_, _| {}, &|| false).unwrap().0
    };
    for t in ["Один", "Два", "Три"] {
        put(t, "love_erotica");
    }
    put("Обычная", "love_contemporary");
    assert_eq!(sort().copied, 4);
    let love = |t: &str| format!(r"Любовные романы\Л\Лем\{t}.fb2");
    assert!(lib.join(love("Один")).exists()); // пока раздел не собран, всё как раньше

    let mut ix = Index::open(&lib).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    let find = |ix: &Index| adult::search(ix, &|_, _| {}, &|| false).unwrap().books.into_iter().map(|b| b.path).collect::<Vec<_>>();
    assert_eq!(find(&ix).len(), 3);
    ix.keep(&[love("Три")]).unwrap(); // сняли галочку
    let plan = Plan { moves: find(&ix).into_iter().map(|p| (p, SECTION)).collect(), left: 0, from: vec![] };
    let list = adult::free_list(&lib).unwrap();
    assert_eq!(sift::carry(&mut ix, &plan, &list, &|_, _| {}, &|| false).unwrap().moved, 2);
    assert!(lib.join(r"18+\Л\Лем\Один.fb2").exists() && lib.join(love("Три")).exists());
    assert!(find(&ix).is_empty());

    // забрали одну книгу обратно: больше она не предлагается
    let back = edit::apply(&mut ix, r"18+\Л\Лем\Два.fb2", &Change { section: Some("Любовные романы".into()), ..Default::default() }).unwrap();
    assert_eq!(back, love("Два"));
    assert!(find(&ix).is_empty());
    // и отправили другую сами
    let sent = edit::apply(&mut ix, &love("Обычная"), &Change { section: Some(SECTION.into()), ..Default::default() }).unwrap();
    assert_eq!(sent, r"18+\Л\Лем\Обычная.fb2");

    ix.toggle_fav(&sent).unwrap();
    let all = || Filter { query: "лем".into(), ..Default::default() };
    assert_eq!((ix.count().unwrap(), ix.find(&all()).unwrap().1, ix.favorites().unwrap().len()), (4, 4, 1));
    adult::set_hidden(true);
    assert_eq!((ix.count().unwrap(), ix.find(&all()).unwrap().1, ix.favorites().unwrap().len()), (2, 2, 0));
    assert!(ix.sections().unwrap().iter().all(|s| s.0 != SECTION));
    assert_eq!(ix.find(&Filter { section: Some(SECTION.into()), ..Default::default() }).unwrap().1, 0);
    drop(ix);

    // новая сортировка, пока раздел скрыт: ничего не раздваивается, новая книга идёт в «18+»
    put("Новая", "love_erotica");
    let stats = sort();
    assert_eq!((stats.copied, stats.already), (1, 4));
    assert!(lib.join(r"18+\Л\Лем\Новая.fb2").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
