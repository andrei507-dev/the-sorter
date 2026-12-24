//! Разбор раздела: книги «Прочего», чей жанр программа теперь узнаёт, переезжают в свои разделы,
//! а книги больших разделов — в узкие жанры внутри них («Фантастика» → «Фэнтези»).
//! Сами файлы не меняются, меняется только папка.

use crate::index::{Index, Result};
use crate::{edit, fb2, genres, names, sorting};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Какие книги куда переедут.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub moves: Vec<(String, &'static str)>, // путь и новый раздел
    pub left: usize,                        // останутся на месте
    pub from: Vec<String>,                  // какие разделы смотрели
}

impl Plan {
    /// Сколько книг уйдёт в каждый раздел, большие сверху.
    pub fn sections(&self) -> Vec<(&'static str, usize)> {
        let mut v: Vec<(&'static str, usize)> = Vec::new();
        for (_, s) in &self.moves {
            match v.iter_mut().find(|x| x.0 == *s) {
                Some(x) => x.1 += 1,
                None => v.push((s, 1)),
            }
        }
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v
    }
}

#[derive(Debug, Clone, Default)]
pub struct Done {
    pub moved: usize,
    pub failed: Vec<String>,
    pub list: Option<PathBuf>, // файл со списком: что откуда и куда переехало
}

/// Имя для нового списка: «_Разбор Прочего 1.txt», потом 2, 3…
pub fn free_list(root: &Path, plan: &Plan) -> PathBuf {
    match plan.from.as_slice() {
        [one] if one == genres::OTHER_GENRE => free_name(root, "_Разбор Прочего"),
        [one] if one == names::FOREIGN => free_name(root, "_Разбор Иностранных"),
        [one] => free_name(root, &format!("_Разбор {one}")),
        _ => free_name(root, "_Разбор жанров"),
    }
}

/// Разделы, которые можно разбирать: все, кроме «18+» и книг без описания.
pub fn can_sift(section: &str) -> bool {
    section != crate::adult::SECTION && section != names::NO_DESCRIPTION && section != names::BAD_ENCODING
}

pub(crate) fn free_name(dir: &Path, name: &str) -> PathBuf {
    let names = (1..).map(|n| dir.join(format!("{name} {n}.txt")));
    names.into_iter().find(|p| !p.exists()).unwrap_or_default()
}

/// Смотрит книги разделов, ничего не меняя. None — остановили.
/// Книга переезжает туда, куда её положила бы сортировка по нынешним правилам. Из «Прочего» не уходит в «Без жанра»,
/// раздел «18+» не разбирается: туда книги попадают по тексту, а не по жанру.
pub fn plan(ix: &Index, sections: &[&str], progress: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> Result<Option<Plan>> {
    let mut paths = Vec::new();
    for s in sections {
        paths.extend(ix.paths_in(s)?);
    }
    // книгу, которой вы сами выбрали жанр, не трогаем
    let chosen: HashSet<String> = ix.edited()?.into_iter().filter(|(_, e)| e.change.section.is_some()).map(|(p, _)| p).collect();
    let root = ix.library();
    let section = |path: &String| -> Option<&'static str> {
        let now = path.split(['\\', '/']).next()?;
        let book = fb2::parse(&sorting::read_head(&root.join(path)).ok()?)?;
        let new = names::section_of(Some(&book));
        // в «Прочее» и «Без жанра» книга уходит, только если её жанр — одинокий «antique»: в остальных случаях
        // прежнее место, выбранное старой версией программы, говорит о книге больше, чем пустой жанр
        let lone = !book.genres.is_empty() && book.genres.iter().all(|c| c.trim().is_empty() || c.trim().eq_ignore_ascii_case("antique"));
        let empty = [genres::OTHER_GENRE, genres::NO_GENRE].contains(&new);
        let fits = new != now && (!empty || (lone && now != genres::OTHER_GENRE));
        (fits && !chosen.contains(path)).then_some(new)
    };
    let mut plan = Plan { from: sections.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    for (i, part) in paths.chunks(256).enumerate() {
        if stop() {
            return Ok(None);
        }
        progress(i * 256, paths.len());
        let found: Vec<_> = part.par_iter().map(section).collect();
        for (path, s) in part.iter().zip(found) {
            match s {
                Some(s) => plan.moves.push((path.clone(), s)),
                None => plan.left += 1,
            }
        }
    }
    Ok(Some(plan))
}

/// Переносит книги. Остановить можно после любой книги, остальные останутся на прежнем месте.
pub fn carry(ix: &mut Index, plan: &Plan, list: &Path, progress: &dyn Fn(usize, usize), stop: &dyn Fn() -> bool) -> Result<Done> {
    let root = ix.library().to_path_buf();
    let mut done = Done::default();
    if plan.moves.is_empty() {
        return Ok(done);
    }
    let mut log = std::io::BufWriter::new(std::fs::File::create(list)?);
    write!(log, "\u{feff}")?;
    done.list = Some(list.to_path_buf());
    let (mut left, mut came) = (HashSet::new(), BTreeSet::new());
    for (i, (path, section)) in plan.moves.iter().enumerate() {
        if stop() {
            break;
        }
        progress(i, plan.moves.len());
        match one(ix, path, section) {
            Ok((new, series)) => {
                done.moved += 1;
                writeln!(log, "{path}  ->  {new}\r")?;
                let dir = |p: &str| root.join(p).parent().unwrap_or(&root).to_path_buf();
                if !series.is_empty() {
                    came.insert((dir(&new), series.clone()));
                }
                left.insert((dir(path), series));
            }
            Err(e) => done.failed.push(format!("{path}: {e}")),
        }
    }
    log.flush()?;
    progress(plan.moves.len(), plan.moves.len());
    tidy(&root, left, came);
    Ok(done)
}

/// Переносит одну книгу. Возвращает новый путь и серию.
fn one(ix: &mut Index, path: &str, section: &str) -> Result<(String, String)> {
    let (root, now) = (ix.library().to_path_buf(), Path::new(path));
    let from = root.join(now);
    let book = fb2::parse(&sorting::read_head(&from)?).ok_or("нет описания")?;
    let dest = edit::free(&root, names::folder(section, &book).join(now.file_name().unwrap_or_default()), now, Some(&book));
    let dest = edit::make_folder(&root, &dest)?;
    let to = root.join(&dest);
    let edit = ix.edit(path)?; // исправления книги едут вместе с ней
    let new = dest.to_string_lossy().into_owned();
    let moved = ix.moved(path, &new, &from, edit.as_ref(), || std::fs::rename(&from, &to));
    if let Err(e) = moved {
        if !from.exists() && to.exists() {
            std::fs::rename(&to, &from)?;
        }
        return Err(e);
    }
    Ok((new, book.series))
}

/// Списки серий и пустые папки. Неудача здесь книгам не вредит.
pub(crate) fn tidy(root: &Path, left: HashSet<(PathBuf, String)>, came: BTreeSet<(PathBuf, String)>) {
    let came: Vec<_> = came.into_iter().collect();
    let dirs: Vec<_> = came.chunk_by(|a, b| a.0 == b.0).collect();
    dirs.par_iter().for_each(|d| {
        let _ = sorting::add_series(&d[0].0, d.iter().map(|x| x.1.clone()));
    });
    for (dir, series) in &left {
        if !series.is_empty() {
            let _ = sorting::renew_series(dir, series);
        }
    }
    for (dir, _) in &left {
        // непустую папку Windows удалить не даст
        let mut dir = dir.as_path();
        while dir != root && std::fs::remove_dir(dir).is_ok() {
            let Some(up) = dir.parent() else { break };
            dir = up;
        }
    }
}
