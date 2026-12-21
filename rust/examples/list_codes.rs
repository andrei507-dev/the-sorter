//! Только чтение: жанровые отметки всех книг библиотеки. Строка на книгу: путь и коды через табуляцию.

use fb2sorter::index::library_files;
use fb2sorter::{fb2, source};
use rayon::prelude::*;
use std::io::{Read, Write};
use std::path::Path;

fn main() {
    let root = source::long_path(Path::new(&std::env::args().nth(1).expect("библиотека")));
    let out = std::env::args().nth(2).expect("файл для списка");
    let files = library_files(&root).unwrap();
    eprintln!("книг {}", files.len());
    let lines: Vec<String> = files
        .par_iter()
        .map(|f| {
            let mut head = Vec::new();
            let _ = std::fs::File::open(&f.full).and_then(|h| h.take(fb2::HEAD_LIMIT as u64).read_to_end(&mut head));
            let codes = fb2::parse(&head).map(|b| b.genres.join("\t")).unwrap_or_default();
            let rel = f.full.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
            format!("{rel}\t{codes}")
        })
        .collect();
    let mut w = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    for l in lines {
        writeln!(w, "{}", l.replace('\n', " ")).unwrap();
    }
}
