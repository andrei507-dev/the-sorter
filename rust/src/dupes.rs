//! Повторы, которые уже лежат в библиотеке: то же издание в нескольких файлах.
//! Остаётся лучший вариант по тем же правилам, что и при сортировке, остальные уходят в «_Заменённые»,
//! откуда их можно вернуть. Книги, которые вы исправляли, не убираются никогда.

use crate::fb2::{self, Book};
use crate::index::{Index, Result};
use crate::sift::{self, Done};
use crate::text::{self, Variant};
use crate::sorting;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Лишний файл и тот, что остаётся вместо него.
#[derive(Debug, Clone)]
pub struct Dupe {
    pub remove: String,
    pub keep: String,
    pub why: &'static str, // чем оставленный лучше; пусто — файлы одинаковы
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub dupes: Vec<Dupe>,
    pub books: usize, // у скольких книг нашлись повторы
}

/// Имя для списка: «_Повторы 1.txt», потом 2, 3…
pub fn free_list(root: &Path) -> PathBuf {
    sift::free_name(root, "_Повторы")
}

/// Находит повторы, ничего не меняя. None — остановили.
pub fn plan(ix: &Index, progress: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> Result<Option<Plan>> {
    // кандидаты — книги с одинаковыми автором и названием
    let mut groups: HashMap<(String, String), Vec<String>> = HashMap::new();
    for (path, _, author, title) in ix.catalog()? {
        let first = author.split("; ").next().unwrap_or("");
        if !title.trim().is_empty() {
            groups.entry((text::norm(first), text::norm(&title))).or_default().push(path);
        }
    }
    let mut groups: Vec<Vec<String>> = groups.into_values().filter(|g| g.len() > 1).collect();
    for g in &mut groups {
        g.sort();
    }
    groups.sort();
    let edited = ix.edited_paths()?;
    let root = ix.library().to_path_buf();
    let mut plan = Plan::default();
    for (i, part) in groups.chunks(64).enumerate() {
        if stop() {
            return Ok(None);
        }
        progress(i * 64, groups.len());
        let found: Vec<Vec<Dupe>> = part.par_iter().map(|g| decide(&root, g, &edited)).collect();
        for d in found.into_iter().filter(|d| !d.is_empty()) {
            plan.books += d.iter().map(|x| &x.keep).collect::<HashSet<_>>().len();
            plan.dupes.extend(d);
        }
    }
    progress(groups.len(), groups.len());
    Ok(Some(plan))
}

/// Книги одной группы: какие из них — то же издание, и какой вариант лучший.
fn decide(root: &Path, group: &[String], edited: &HashSet<String>) -> Vec<Dupe> {
    let read: Vec<(String, Book, Variant)> = group
        .iter()
        .filter_map(|p| {
            let raw = std::fs::read(root.join(p)).ok()?;
            Some((p.clone(), fb2::parse(&raw)?, Variant::new(&raw)))
        })
        .collect();
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    for (i, (_, book, var)) in read.iter().enumerate() {
        let same = clusters.iter_mut().find(|c| {
            let (_, b, v) = &read[c[0]];
            text::same_edition(book, b) && var.same_text(v) && !var.part_of(v) && !v.part_of(var)
        });
        match same {
            Some(c) => c.push(i),
            None => clusters.push(vec![i]),
        }
    }
    let mut out = Vec::new();
    for c in clusters.into_iter().filter(|c| c.len() > 1) {
        let mine: Vec<usize> = c.iter().copied().filter(|i| edited.contains(&read[*i].0)).collect();
        // исправленная вами книга остаётся всегда, а среди прочих — лучшая
        let keep = match mine.first() {
            Some(k) => *k,
            None => c.iter().copied().fold(c[0], |best, i| if read[i].2.better_than(&read[best].2) { i } else { best }),
        };
        for i in c.into_iter().filter(|i| *i != keep && !mine.contains(i)) {
            let why = read[keep].2.better_reason(&read[i].2).unwrap_or("");
            out.push(Dupe { remove: read[i].0.clone(), keep: read[keep].0.clone(), why });
        }
    }
    out
}

/// Убирает лишние файлы в «_Заменённые». Остановить можно после любого файла.
pub fn carry(ix: &mut Index, plan: &Plan, list: &Path, progress: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> Result<Done> {
    let root = ix.library().to_path_buf();
    let mut done = Done::default();
    if plan.dupes.is_empty() {
        return Ok(done);
    }
    let mut log = std::io::BufWriter::new(std::fs::File::create(list)?);
    write!(log, "\u{feff}")?;
    done.list = Some(list.to_path_buf());
    let mut left = HashSet::new();
    for (i, d) in plan.dupes.iter().enumerate() {
        if stop() {
            break;
        }
        progress(i, plan.dupes.len());
        let mut one = || -> Result<PathBuf> {
            let from = root.join(&d.remove);
            let raw = std::fs::read(&from)?;
            let series = fb2::parse(&raw).map(|b| b.series).unwrap_or_default();
            let aside = sorting::put_aside(&root, Path::new(&d.remove), &raw)?;
            if let Err(e) = ix.forget(&d.remove, &d.keep, || std::fs::remove_file(&from)) {
                let _ = std::fs::remove_file(&aside);
                return Err(e);
            }
            left.insert((from.parent().unwrap_or(&root).to_path_buf(), series));
            Ok(aside)
        };
        match one() {
            Ok(aside) => {
                done.moved += 1;
                let rel = aside.strip_prefix(&root).unwrap_or(&aside).display().to_string();
                let why = if d.why.is_empty() { String::new() } else { format!(" ({})", d.why) };
                writeln!(log, "{}  ->  {rel}   остаётся: {}{why}\r", d.remove, d.keep)?;
            }
            Err(e) => done.failed.push(format!("{}: {e}", d.remove)),
        }
    }
    log.flush()?;
    progress(plan.dupes.len(), plan.dupes.len());
    sift::tidy(&root, left, Default::default());
    Ok(done)
}
