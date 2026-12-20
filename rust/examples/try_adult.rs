//! Сколько книг «18+» находится среди данных файлов (только чтение). Аргументы: папка библиотеки и список путей внутри неё.

use fb2sorter::adult::{check_file, Sign};
use rayon::prelude::*;
use std::collections::BTreeMap;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = fb2sorter::source::long_path(std::path::Path::new(&args[1]));
    let text = std::fs::read_to_string(&args[2]).unwrap();
    let start = std::time::Instant::now();
    let paths: Vec<&str> = text.lines().collect();
    let found: Vec<_> = paths.par_iter().map(|p| check_file(p.split('\\').next().unwrap(), &root.join(p)).ok().flatten()).collect();
    println!("{} книг, {:?}", paths.len(), start.elapsed());
    let mut count: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for (p, s) in paths.iter().zip(&found) {
        let c = count.entry(p.split('\\').next().unwrap()).or_default();
        c[0] += 1;
        match s {
            Some(Sign::Genre) => c[1] += 1,
            Some(Sign::Text(d)) => {
                c[2] += 1;
                println!("{d:.1}\t{p}");
            }
            None => {}
        }
    }
    for (s, [n, g, t]) in count {
        eprintln!("{s}: книг {n}, по жанру {g}, по тексту {t} ({:.1} %)", 100.0 * t as f32 / n as f32);
    }
}
