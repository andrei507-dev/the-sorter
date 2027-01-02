// Сортировщик fb2 на Rust. Шаг 4: сортировка и поиск из командной строки.
//   sorter.exe -i откуда -o библиотека [--dry-run] [--min-pages 8] [--sections "Проза|Юмор"]
//   sorter.exe --search библиотека слова  найти книги
//   sorter.exe --show книга.fb2 ...      показать сведения о книгах
//   sorter.exe --batch библиотека        вопросы к индексу построчно, для compare_index.py
// Источник только читается.

use fb2sorter::{fb2, index, names, sorting, source, text};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--show") {
        args[1..].iter().for_each(show);
        return ExitCode::SUCCESS;
    }
    let done = match args.first().and_then(|a| a.to_str()) {
        Some("--search") if args.len() > 2 => search(&args[1], &args[2..]),
        Some("--batch") if args.len() == 2 => batch(&args[1]),
        _ => sort(args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Ошибка: {e}");
            ExitCode::FAILURE
        }
    }
}

fn sort(args: Vec<OsString>) -> index::Result<()> {
    let (mut input, mut output) = (None, None);
    let mut opt = sorting::Options { dry_run: false, min_pages: text::SMALL_PAGES, sections: None };
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("после {} нужно значение", a.to_string_lossy()));
        match a.to_str() {
            Some("-i") => input = Some(PathBuf::from(value()?)),
            Some("-o") => output = Some(PathBuf::from(value()?)),
            Some("--min-pages") => opt.min_pages = value()?.to_string_lossy().parse()?,
            Some("--sections") => {
                let chosen: HashSet<_> = value()?.to_string_lossy().split('|').map(String::from).collect();
                if let Some(x) = chosen.iter().find(|x| !names::all_sections().contains(&x.as_str())) {
                    return Err(format!("нет такого раздела: {x}").into());
                }
                opt.sections = Some(chosen);
            }
            Some("--dry-run") => opt.dry_run = true,
            _ => return Err(format!("непонятно: {}", a.to_string_lossy()).into()),
        }
    }
    let (Some(input), Some(output)) = (input, output) else {
        return Err("укажите, откуда брать книги и куда класть: -i откуда -o библиотека".into());
    };
    let lower = |p: &PathBuf| PathBuf::from(source::long_path(p).to_string_lossy().to_lowercase());
    if lower(&output).starts_with(lower(&input)) {
        return Err("библиотека не может лежать внутри папки с источником".into());
    }
    println!("Источник: {}\nБиблиотека: {}", input.display(), output.display());
    let started = Instant::now();
    let mut src = source::Source::new(&input);
    src.scan(&|_| {}, &|| false)?;
    println!("Книг найдено: {}", src.books);
    let progress = |s: &sorting::Stats, _: &source::Item| {
        let n = s.total;
        if n % 500 == 0 {
            println!("  обработано {n}...");
        }
    };
    let (stats, report) = sorting::run(&src, &output, &opt, &|_, _| {}, &progress, &|_, _| {}, &|| false)?;
    if !opt.dry_run {
        index::Index::open(&source::long_path(&output))?.update(&|_, _| {}, &|| false)?; // новые книги сразу видны в поиске
    }
    println!("Готово: {stats}");
    let mb = |n: i64| format!("{:.1} МБ", n as f64 / 1048576.0);
    let (all, copied, skipped) = (stats.bytes_total as i64, stats.bytes_copied, stats.bytes_skipped as i64);
    println!("Размер книг: всего {}, легло в библиотеку {}, пропущено {}", mb(all), mb(copied), mb(skipped));
    stats.swaps.iter().for_each(|s| println!("Заменено: {s}"));
    stats.odd_encoding.iter().for_each(|s| println!("Кодировка не распознана: {s}"));
    stats.error_list.iter().for_each(|s| println!("Ошибка: {s}"));
    if let Some(r) = report {
        println!("Отчёт: {}", r.display());
    }
    println!("Заняло: {:.1} с", started.elapsed().as_secs_f64());
    Ok(())
}

/// Поиск. Индекс при этом не обновляется.
fn search(library: &OsString, words: &[OsString]) -> index::Result<()> {
    let ix = open_existing(library)?;
    let query: Vec<_> = words.iter().map(|w| w.to_string_lossy()).collect();
    let (books, total) = ix.search(&query.join(" "))?;
    for b in &books {
        let year = if b.year.is_empty() { String::new() } else { format!(" ({})", b.year) };
        println!("{} — {}{year}\n    {}", b.author, b.title, b.path);
    }
    println!("Найдено: {total}, показано: {}", books.len());
    Ok(())
}

fn open_existing(library: &OsString) -> index::Result<index::Index> {
    let root = source::long_path(&PathBuf::from(library));
    if !root.join(index::INDEX_NAME).exists() {
        return Err("в этой папке нет индекса".into());
    }
    index::Index::open(&root)
}

/// Отвечает на вопросы к индексу, по одному в строке: так его удобно сверять с Python-версией.
fn batch(library: &OsString) -> index::Result<()> {
    use std::io::{BufRead, Write};
    let root = source::long_path(&PathBuf::from(library));
    let mut ix = index::Index::open(&root)?;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let started = Instant::now();
        let ask: Vec<_> = line.split('\t').collect();
        let pairs = |v: Vec<(String, usize)>| v.into_iter().map(|(k, n)| format!("{k}\t{n}")).collect::<Vec<_>>();
        let books = |v: Vec<index::Entry>| {
            v.into_iter()
                .map(|b| {
                    let pages = b.pages.map_or(String::new(), |p| p.to_string());
                    [&b.path, &b.size.to_string(), &b.author, &b.title, &b.series, &b.num, &b.year, &b.annotation, &b.section, &pages]
                        .map(|s| s.as_str())
                        .join("\t")
                })
                .collect::<Vec<_>>()
        };
        let (total, rows) = match ask[..] {
            ["update"] => {
                let u = ix.update(&|_, _| {}, &|| false)?;
                (ix.count()?, vec![format!("{}\t{}\t{}", u.read, u.removed, ix.total_size()?.unwrap_or(-1))])
            }
            ["search", q] => {
                let (v, n) = ix.search(q)?;
                (n, books(v))
            }
            ["sections"] => (0, pairs(ix.sections()?)),
            ["letters", s] => (0, pairs(ix.letters(s)?)),
            ["section", s, letter] => {
                let (v, n) = ix.by_section(s, Some(letter).filter(|l| !l.is_empty()))?;
                (n, books(v))
            }
            ["favorites"] => (ix.fav_paths()?.len(), books(ix.favorites()?)),
            ["toggle", path] => (ix.toggle_fav(path)? as usize, Vec::new()),
            _ => return Err(format!("непонятный вопрос: {line}").into()),
        };
        writeln!(out, "{total}\t{}\t{}", rows.len(), started.elapsed().as_micros())?;
        for r in rows {
            writeln!(out, "{r}")?;
        }
        out.flush()?;
    }
    Ok(())
}

fn show(file: &OsString) {
    println!("Файл: {}", file.to_string_lossy());
    // чтение может не получиться, и Rust заставляет решить, что делать тогда
    let raw = match std::fs::read(file) {
        Ok(raw) => raw,
        Err(e) => return println!("Не читается: {e}\n"),
    };
    let Some(b) = fb2::parse(&raw) else {
        return println!("Описания в файле нет\n");
    };
    println!("Авторы: {}", b.authors.join("; "));
    println!("Название: {}", b.title);
    println!("Жанры: {}", b.genres.join("; "));
    println!("Год: {}", b.year);
    println!("Язык: {}", b.lang);
    println!("Серия: {}", b.series);
    println!("Номер: {}", b.series_num);
    println!("Издательство: {}", b.publisher);
    println!("Год издания: {}", b.pub_year);
    println!("Переводчики: {}", b.translators.join("; "));
    println!("Обложка: {}", if b.has_cover { "есть" } else { "нет" });
    println!("Аннотация: {}\n", b.annotation);
}
