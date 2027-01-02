//! Вопросы к индексу задаёт отдельный поток, чтобы окно не замирало.

use fb2sorter::lang::t;
use fb2sorter::tr;
use eframe::egui;
use fb2sorter::{adult, dupes};
use fb2sorter::edit::{self, Change};
use fb2sorter::marks;
use fb2sorter::sift::{self, Done, Plan};
use fb2sorter::index::{Entry, Filter, Index, Result};
use fb2sorter::source::long_path;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Что окно просит у потока.
pub enum Ask {
    Open { number: u64, library: PathBuf, check: Check },
    Find(Filter),
    Favorites,
    Toggle(String),
    Edit(Vec<String>, Change),
    Undo(Vec<String>), // вернуть книгу, какой она была до исправлений
    Sift(String, Arc<AtomicBool>),     // посмотреть, что можно переложить из раздела в другие жанры
    Carry(Arc<Plan>, Arc<AtomicBool>), // перенести
    FindAdult(Arc<AtomicBool>),        // найти книги «18+»
    CarryAdult { plan: Plan, keep: Vec<String>, stop: Arc<AtomicBool> }, // keep — эти больше не предлагать
    FindDupes(Arc<AtomicBool>),                        // найти повторы в библиотеке
    CarryDupes(Arc<dupes::Plan>, Arc<AtomicBool>),      // убрать лишние в «_Заменённые»
    Reload, // индекс обновился, списки нужно прочитать заново
    Backup, // сохранить копию отметок сейчас
}

/// Сверять ли индекс с папкой: на внешнем диске это несколько минут.
#[derive(Clone, Copy, PartialEq)]
pub enum Check {
    Never,    // идёт сортировка, она сверяет сама
    IfNeeded, // только если индекс мог отстать
    Always,   // попросили кнопкой
}

pub enum Answer {
    Lists { count: usize, size: Option<i64>, sections: Vec<(String, usize)>, series: Vec<(String, usize)>, favs: HashSet<String>, edited: HashSet<String>, checked: Option<i64> },
    Found { filter: Filter, books: Vec<Entry>, total: usize, letters: Vec<(String, usize)>, ms: u128 },
    Favorites(Vec<Entry>),
    Favs(HashSet<String>), // пути отмеченных книг
    NoCheck, // индекс и так верный
    Updating(usize, usize),
    Updated(std::result::Result<usize, String>),
    Editing(usize, usize),
    Edited { done: Vec<String>, failed: Vec<String> }, // новые пути книг и ошибки
    Sifting(usize, usize),
    Planned(Plan),
    FoundAdult(adult::Search),
    FoundDupes(dupes::Plan),
    Carried(Done),
    SiftFailed(String),
    Failed(String),
    Note(String), // короткое сообщение внизу окна
}

/// Ответ и номер библиотеки: ответы от прежней библиотеки окно пропускает.
pub type Numbered = (u64, Answer);

#[derive(Clone)]
struct Out {
    number: u64,
    answer: Sender<Numbered>,
    ctx: egui::Context,
}

impl Out {
    fn send(&self, a: Answer) {
        let _ = self.answer.send((self.number, a)); // окно уже закрыто — отвечать некому
        self.ctx.request_repaint();
    }
}

pub fn start(ctx: egui::Context) -> (Sender<Ask>, Receiver<Numbered>) {
    let (ask, questions) = channel();
    let (answer, answers) = channel();
    std::thread::spawn(move || run(questions, Out { number: 0, answer, ctx }));
    (ask, answers)
}

fn run(questions: Receiver<Ask>, mut out: Out) {
    let mut index: Option<Index> = None;
    let mut stop = Arc::new(AtomicBool::new(false));
    while let Ok(first) = questions.recv() {
        let mut batch = vec![first];
        batch.extend(questions.try_iter());
        // пока искали, набрали ещё: из нескольких поисков нужен только последний
        let last = batch.iter().rposition(|a| matches!(a, Ask::Find(_)));
        for (i, ask) in batch.into_iter().enumerate() {
            if matches!(ask, Ask::Find(_)) && Some(i) != last {
                continue;
            }
            let done = match ask {
                Ask::Open { number, library, check } => {
                    stop.store(true, Ordering::Relaxed); // прежнюю библиотеку больше не обновляем
                    stop = Arc::new(AtomicBool::new(false));
                    out.number = number;
                    index = None;
                    open(&library).and_then(|(ix, note)| {
                        if let Some(n) = note {
                            out.send(Answer::Note(n));
                        }
                        lists(&ix, &out)?;
                        backup(ix.library().to_path_buf(), &out); // первая копия сразу, не дожидаясь изменений
                        let due = check == Check::Always || check == Check::IfNeeded && ix.check_due()?;
                        index = Some(ix);
                        if due {
                            refresh(library, stop.clone(), out.clone());
                        } else {
                            out.send(Answer::NoCheck);
                        }
                        Ok(())
                    })
                }
                other => match &mut index {
                    Some(ix) => answer(ix, other, &out),
                    None => Ok(()),
                },
            };
            if let Err(e) = done {
                out.send(Answer::Failed(e.to_string()));
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
}

fn open(library: &Path) -> Result<(Index, Option<String>)> {
    if !library.is_dir() {
        return Err(t("папка библиотеки не найдена, укажите её на вкладке «Сортировка»", "the library folder was not found, set it on the Sorting tab").into());
    }
    marks::open(library)
}

/// Копия отметок пишется в своём потоке: вторая папка может быть сетевой и медленной.
fn backup(library: PathBuf, out: &Out) {
    let out = out.clone();
    std::thread::spawn(move || {
        let note = match marks::save(&library) {
            Ok(None) => return,
            Ok(Some(far)) => tr!("Не удалось сохранить копию отметок во второй папке: {far}", "Could not save the backup of marks in the second folder: {far}"),
            Err(e) => tr!("Не удалось сохранить копию отметок: {e}", "Could not save the backup of marks: {e}"),
        };
        out.send(Answer::Note(note));
    });
}

fn lists(ix: &Index, out: &Out) -> Result<()> {
    ix.load_genres()?;
    out.send(Answer::Lists {
        count: ix.count()?,
        size: ix.total_size()?,
        sections: ix.sections()?,
        series: ix.series()?,
        favs: ix.fav_paths()?,
        edited: ix.edited_paths()?,
        checked: ix.checked()?,
    });
    Ok(())
}

/// Исправляет книги по очереди. Ошибка в одной не мешает остальным.
fn each(ix: &mut Index, paths: Vec<String>, out: &Out, act: impl Fn(&mut Index, &str) -> Result<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (i, path) in paths.iter().enumerate() {
        out.send(Answer::Editing(i, paths.len()));
        match act(ix, path) {
            Ok(new) => done.push(new),
            Err(e) => failed.push(format!("{path}: {e}")),
        }
    }
    out.send(Answer::Edited { done, failed });
}

fn carry(ix: &mut Index, plan: &Plan, list: &Path, stop: &AtomicBool, out: &Out) {
    let progress = |done, total| out.send(Answer::Sifting(done, total));
    match sift::carry(ix, plan, list, &progress, &|| stop.load(Ordering::Relaxed)) {
        Ok(done) => out.send(Answer::Carried(done)),
        Err(e) => out.send(Answer::SiftFailed(e.to_string())),
    }
}

fn answer(ix: &mut Index, ask: Ask, out: &Out) -> Result<()> {
    // после этого отметки могли измениться
    let marks = matches!(ask, Ask::Edit(..) | Ask::Undo(_) | Ask::Carry(..) | Ask::CarryAdult { .. } | Ask::CarryDupes(..) | Ask::Toggle(_) | Ask::Backup);
    let done = act(ix, ask, out);
    if marks {
        backup(ix.library().to_path_buf(), out);
    }
    done
}

fn act(ix: &mut Index, ask: Ask, out: &Out) -> Result<()> {
    match ask {
        Ask::Backup => {}
        Ask::Edit(paths, change) => each(ix, paths, out, |ix, path| edit::apply(ix, path, &change)),
        Ask::Undo(paths) => each(ix, paths, out, edit::undo),
        Ask::Sift(section, stop) => {
            match sift::plan(ix, &[&section], &|done, total| out.send(Answer::Sifting(done, total)), &|| stop.load(Ordering::Relaxed)) {
                Ok(Some(plan)) => out.send(Answer::Planned(plan)),
                Ok(None) => {} // окошко уже закрыли
                Err(e) => out.send(Answer::SiftFailed(e.to_string())),
            }
        }
        Ask::Carry(plan, stop) => {
            let list = sift::free_list(ix.library(), &plan);
            carry(ix, &plan, &list, &stop, out);
        }
        Ask::FindAdult(stop) => {
            match adult::search(ix, &|done, total| out.send(Answer::Sifting(done, total)), &|| stop.load(Ordering::Relaxed)) {
                Ok(found) => out.send(Answer::FoundAdult(found)),
                Err(e) => out.send(Answer::SiftFailed(e.to_string())),
            }
        }
        Ask::CarryAdult { plan, keep, stop } => match ix.keep(&keep).and_then(|_| Ok(adult::free_list(ix.library())?)) {
            Ok(list) => carry(ix, &plan, &list, &stop, out),
            Err(e) => out.send(Answer::SiftFailed(e.to_string())),
        },
        Ask::FindDupes(stop) => {
            match dupes::plan(ix, &|done, total| out.send(Answer::Sifting(done, total)), &|| stop.load(Ordering::Relaxed)) {
                Ok(Some(plan)) => out.send(Answer::FoundDupes(plan)),
                Ok(None) => {}
                Err(e) => out.send(Answer::SiftFailed(e.to_string())),
            }
        }
        Ask::CarryDupes(plan, stop) => {
            let list = dupes::free_list(ix.library());
            let progress = |done, total| out.send(Answer::Sifting(done, total));
            match dupes::carry(ix, &plan, &list, &progress, &|| stop.load(Ordering::Relaxed)) {
                Ok(done) => out.send(Answer::Carried(done)),
                Err(e) => out.send(Answer::SiftFailed(e.to_string())),
            }
        }
        Ask::Open { .. } => {}
        Ask::Reload => lists(ix, out)?,
        Ask::Favorites => out.send(Answer::Favorites(ix.favorites()?)),
        Ask::Toggle(path) => {
            ix.toggle_fav(&path)?;
            out.send(Answer::Favs(ix.fav_paths()?));
        }
        Ask::Find(filter) => {
            let started = std::time::Instant::now();
            let (books, total) = ix.find(&filter)?;
            let letters = match &filter.section {
                Some(s) => ix.letters(s)?,
                None => Vec::new(),
            };
            out.send(Answer::Found { filter, books, total, letters, ms: started.elapsed().as_millis() });
        }
    }
    Ok(())
}

/// Сверяет индекс с папкой в своём потоке и своём соединении: искать в это время можно.
fn refresh(library: PathBuf, stop: Arc<AtomicBool>, out: Out) {
    out.send(Answer::Updating(0, 0));
    std::thread::spawn(move || {
        let work = || -> Result<usize> {
            let mut ix = Index::open(&long_path(&library))?;
            ix.update(&|done, total| out.send(Answer::Updating(done, total)), &|| stop.load(Ordering::Relaxed))?;
            ix.count()
        };
        out.send(Answer::Updated(work().map_err(|e| e.to_string())));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait<T>(answers: &Receiver<Numbered>, pick: impl Fn(Answer) -> Option<T>) -> T {
        loop {
            let (_, a) = answers.recv_timeout(Duration::from_secs(20)).expect("нет ответа");
            if let Answer::Failed(e) = &a {
                panic!("{e}");
            }
            if let Some(x) = pick(a) {
                return x;
            }
        }
    }

    #[test]
    fn search_and_favorites() {
        let dir = std::env::temp_dir().join(format!("fb2sorter-window-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Проза")).unwrap();
        let book = "<FictionBook><description><title-info><author><last-name>Лем</last-name></author>\
                    <book-title>Солярис</book-title></title-info></description><body><p>а</p></body></FictionBook>";
        std::fs::write(dir.join("Проза/Солярис.fb2"), book).unwrap();

        let (ask, answers) = start(egui::Context::default());
        ask.send(Ask::Open { number: 1, library: dir.clone(), check: Check::IfNeeded }).unwrap();
        let n = wait(&answers, |a| if let Answer::Updated(n) = a { Some(n) } else { None });
        assert_eq!(n, Ok(1));
        // второй раз проверять нечего, а по кнопке проверка идёт всегда
        let checked = |a| match a {
            Answer::NoCheck => Some(false),
            Answer::Updated(_) => Some(true),
            _ => None,
        };
        for (check, want) in [(Check::IfNeeded, false), (Check::Always, true), (Check::IfNeeded, false), (Check::Never, false)] {
            ask.send(Ask::Open { number: 1, library: dir.clone(), check }).unwrap();
            assert_eq!(wait(&answers, checked), want);
        }
        ask.send(Ask::Find(Filter { query: "солярис".into(), ..Default::default() })).unwrap();
        let books = wait(&answers, |a| if let Answer::Found { books, .. } = a { Some(books) } else { None });
        assert_eq!(books.len(), 1);
        let favs = |a| if let Answer::Favs(f) = a { Some(f.len()) } else { None };
        ask.send(Ask::Toggle(books[0].path.clone())).unwrap();
        assert_eq!(wait(&answers, favs), 1);

        ask.send(Ask::Favorites).unwrap();
        let list = wait(&answers, |a| if let Answer::Favorites(b) = a { Some(b) } else { None });
        assert_eq!(list[0].title, "Солярис");
        ask.send(Ask::Toggle(books[0].path.clone())).unwrap();
        assert_eq!(wait(&answers, favs), 0);

        let change = Change { year: Some("1961".into()), section: Some("Фантастика".into()), ..Default::default() };
        ask.send(Ask::Edit(vec![books[0].path.clone()], change)).unwrap();
        let path = wait(&answers, |a| if let Answer::Edited { mut done, .. } = a { done.pop() } else { None });
        assert_eq!(path, r"Фантастика\Л\Лем\Солярис 1961.fb2");
        ask.send(Ask::Undo(vec![path])).unwrap();
        let path = wait(&answers, |a| if let Answer::Edited { mut done, .. } = a { done.pop() } else { None });
        assert_eq!(path, books[0].path);

        drop(ask);
        let _ = std::fs::remove_dir_all(dir);
    }
}
