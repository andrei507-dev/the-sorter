//! Куда попадут книги по их жанрам. Файл: строка на книгу, жанры через табуляцию.

use fb2sorter::genres;
use std::collections::BTreeMap;

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).expect("укажите файл с жанрами")).unwrap();
    let mut books: BTreeMap<&str, usize> = BTreeMap::new();
    let mut codes: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    for line in text.lines() {
        let g: Vec<String> = line.split('\t').map(String::from).collect();
        *books.entry(genres::group(&g)).or_default() += 1;
        for c in &g {
            *codes.entry(genres::group(std::slice::from_ref(c))).or_default().entry(c.clone()).or_default() += 1;
        }
    }
    println!("{books:#?}");
    for (s, c) in codes {
        let mut c: Vec<_> = c.into_iter().collect();
        c.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("\n{s}: {}", c.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(" | "));
    }
}
