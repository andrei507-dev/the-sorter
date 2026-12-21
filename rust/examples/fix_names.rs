//! Книги с испорченными именами: показывает, куда их переложить, а с --go перекладывает
//! и записывает список в библиотеку, в файл «_Исправленные имена.txt».

use fb2sorter::edit;
use fb2sorter::index::Index;
use fb2sorter::source;
use std::path::Path;

fn main() {
    let root = source::long_path(Path::new(&std::env::args().nth(1).expect("укажите библиотеку")));
    let go = std::env::args().any(|a| a == "--go");
    let mut ix = Index::open(&root).unwrap();
    ix.update(&|_, _| {}, &|| false).unwrap();
    let found = edit::broken(&ix).unwrap();
    let mut lines = Vec::new();
    for b in &found {
        let fix = b.title.as_ref().map_or(String::new(), |t| format!(" (название: {t})"));
        let result = if go { edit::repair(&mut ix, b).map_err(|e| e.to_string()) } else { Ok(b.dest.clone()) };
        let line = match result {
            Ok(new) => format!("{}\r\n    -> {new}{fix}", b.path),
            Err(e) => format!("{}\r\n    не удалось: {e}", b.path),
        };
        println!("{}", line.replace("\r\n", "\n"));
        lines.push(line);
    }
    println!("книг: {}", found.len());
    if go && !lines.is_empty() {
        let text = format!("\u{feff}Книги с испорченными именами, переложены на верные места.\r\n\r\n{}\r\n", lines.join("\r\n"));
        std::fs::write(root.join("_Исправленные имена.txt"), text).unwrap();
    }
}
