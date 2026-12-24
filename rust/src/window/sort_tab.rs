//! Вкладка «Сортировка»: откуда брать книги, куда класть, ход работы и журнал.

use fb2sorter::genres::{self, shown};
use fb2sorter::lang::{english, t};
use fb2sorter::tr;
use crate::look::Look;
use crate::settings::{self, Settings};
use crate::{gb, open_path};
use eframe::egui::{self, Align, Label, RichText, ScrollArea};
use fb2sorter::sorting::{self, Options, Stats};
use fb2sorter::source::{long_path, Source};
use fb2sorter::{index, names, text};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Сообщения рабочего потока.
enum Msg {
    Seen { folders: usize, books: usize, size: u64 },
    Scanned(Option<Source>), // None — остановили во время просмотра
    Indexing(usize, usize),
    Progress { done: usize, bytes: u64, name: String },
    Listing(usize, usize), // книги разложены, обновляются списки серий
    Done(Box<Stats>, Option<PathBuf>),
    Failed(String),
}

enum Phase {
    Scan,
    AskSpace(Source),  // ждём ответа про место на диске
    WaitIndex(Source), // «Поиск» обновляет индекс, двум обновлениям сразу нельзя
    Sort,
}

struct Job {
    source: PathBuf,
    library: PathBuf,
    dry: bool,
    min_pages: usize,
    sections: Option<HashSet<String>>,
    phase: Phase,
    messages: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    stopping: bool,
    started: Instant,
    total: usize,
    need: u64,
}

/// Вопросы и сообщения поверх окна.
enum Dialog {
    Info { title: String, text: String },
    CreateLibrary,
    LowSpace(String),
    Sections(HashSet<String>),
}

pub struct SortTab {
    pub source: String,
    pub library: String,
    pub dry: bool,
    min_pages: usize,
    sections: Option<HashSet<String>>, // None — все
    status: String,
    log: String,
    report: Option<PathBuf>,
    fraction: Option<f32>, // None — неизвестно, сколько всего работы
    job: Option<Job>,
    dialog: Option<Dialog>,
}

impl SortTab {
    pub fn new(set: &Settings) -> Self {
        index::own_genres(&PathBuf::from(set.get("library").unwrap_or_default().trim()));
        let sections = set.get("sections").filter(|s| *s != "*");
        let mut sections: Option<HashSet<String>> = sections.map(|s| s.split('|').map(String::from).collect());
        // «Периодика» и «Спорт» появились позже, раньше такие книги шли в «Прочее»
        if let Some(s) = sections.as_mut().filter(|s| set.get("genres") != Some("2") && s.contains(genres::OTHER_GENRE)) {
            s.extend(["Периодика", "Спорт"].map(String::from));
        }
        SortTab {
            source: set.get("source").unwrap_or_default().to_string(),
            library: set.get("library").unwrap_or_default().to_string(),
            dry: false,
            min_pages: set.get("min_pages").and_then(|s| s.parse().ok()).unwrap_or(text::SMALL_PAGES),
            sections,
            status: Self::hello(),
            log: String::new(),
            report: None,
            fraction: Some(0.0),
            job: None,
            dialog: None,
        }
    }

    /// Новый жанр сразу отмечен в «Какие жанры брать».
    pub fn allow(&mut self, section: &str, set: &mut Settings) {
        if let Some(chosen) = &mut self.sections {
            if chosen.insert(section.to_string()) {
                let mut v: Vec<_> = chosen.iter().cloned().collect();
                v.sort();
                set.save(&[("sections", v.join("|")), ("genres", "2".into())]);
            }
        }
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    pub fn library_path(&self) -> PathBuf {
        PathBuf::from(self.library.trim())
    }

    /// Останавливает после текущей книги.
    pub fn stop(&mut self) {
        if let Some(job) = &mut self.job {
            job.stopping = true;
            job.stop.store(true, Ordering::Relaxed);
            self.status = t("Останавливаю после текущей книги…", "Stopping after the current book…").into();
        }
    }

    /// Язык поменяли: прежняя строка состояния осталась на другом языке.
    pub fn new_language(&mut self) {
        if !self.running() {
            self.status = Self::hello();
            self.fraction = Some(0.0);
        }
    }

    fn hello() -> String {
        t("Выберите, откуда брать книги и где библиотека.", "Choose where to take books from and where the library is.").into()
    }

    fn info(&mut self, title: &str, text: impl Into<String>) {
        self.dialog = Some(Dialog::Info { title: title.into(), text: text.into() });
    }

    fn write(&mut self, text: &str) {
        self.log.push_str(text);
        self.log.push('\n');
    }

    // ------------------------------------------------------------ вид вкладки

    pub fn ui(&mut self, ui: &mut egui::Ui, look: Look, set: &mut Settings) {
        let free = !self.running();
        egui::Grid::new("paths").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label(t("Откуда брать книги:", "Take books from:"));
            let mut picked = None;
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(free, egui::Button::new(t("Папка…", "Folder…"))).clicked() {
                    picked = dialog_at(&self.source).set_title(t("Папка с книгами и архивами", "Folder with books and archives")).pick_folder();
                }
                if ui.add_enabled(free, egui::Button::new(t("Файл…", "File…"))).clicked() {
                    let d = dialog_at(&self.source).set_title(t("Архив или книга", "Archive or book"));
                    picked = d.add_filter(t("Книги и архивы", "Books and archives"), &["zip", "fb2"]).add_filter(t("Все файлы", "All files"), &["*"]).pick_file();
                }
                crate::field::wide(ui, &mut self.source, "source", "", free);
            });
            if let Some(p) = picked.take() {
                self.source = p.display().to_string();
            }
            ui.end_row();

            ui.label(t("Где библиотека:", "Library folder:"));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(free, egui::Button::new(t("Папка…", "Folder…"))).clicked() {
                    let title = t("Папка библиотеки (можно создать новую)", "Library folder (you can create a new one)");
                    picked = dialog_at(&self.library).set_title(title).pick_folder();
                }
                crate::field::wide(ui, &mut self.library, "library", "", free);
            });
            if let Some(p) = picked {
                self.library = p.display().to_string();
            }
            ui.end_row();
        });

        ui.add_space(4.0);
        ui.add_enabled(free, egui::Checkbox::new(&mut self.dry, t("Пробный прогон: создать отчёт, книги не копировать", "Dry run: create a report, do not copy books")));
        ui.horizontal(|ui| {
            ui.label(t("Не брать книги короче", "Skip books shorter than"));
            ui.add_enabled(free, egui::DragValue::new(&mut self.min_pages).range(0..=100));
            ui.label(t("стр. (0 — брать все), мусор не берётся всегда", "pages (0 = take all), junk is always skipped"));
        });
        ui.horizontal(|ui| {
            ui.label(t("Какие жанры брать:", "Genres to take:"));
            ui.label(RichText::new(self.sections_text()).strong());
            if ui.add_enabled(free, egui::Button::new(t("Выбрать…", "Choose…"))).clicked() {
                if !self.running() {
                    index::own_genres(&self.library_path());
                }
                let all = || names::all_sections().into_iter().map(String::from).collect();
                self.dialog = Some(Dialog::Sections(self.sections.clone().unwrap_or_else(all)));
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(free, look.main_button(t("Сортировать", "Sort"))).clicked() {
                self.start(ui.ctx(), set, false);
            }
            let stopping = self.job.as_ref().is_some_and(|j| j.stopping);
            if ui.add_enabled(!free && !stopping, egui::Button::new(t("Остановить", "Stop"))).clicked() {
                self.stop();
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(self.report.is_some(), egui::Button::new(t("Открыть отчёт", "Open report"))).clicked() {
                    self.report.iter().for_each(|p| open_path(p));
                }
                if ui.button(t("Открыть библиотеку", "Open library")).clicked() {
                    match self.library_path() {
                        p if p.is_dir() => open_path(&p),
                        _ => self.info(t("Сортировщик", "The Sorter"), t("Такой папки пока нет.", "This folder does not exist yet.")),
                    }
                }
            });
        });
        ui.add_space(4.0);
        look.bar(ui, self.fraction.unwrap_or(0.0), None);
        ui.horizontal(|ui| {
            if self.fraction.is_none() {
                ui.spinner();
            }
            ui.add(Label::new(&self.status).truncate());
        });
        ui.add_space(4.0);
        look.card(ui).inner_margin(8.0).show(ui, |ui| {
            ScrollArea::vertical().id_salt("log").auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                let log = ui.add(Label::new(&self.log).selectable(true).wrap());
                log.context_menu(|ui| {
                    if ui.button(t("Скопировать весь журнал", "Copy the whole log")).clicked() {
                        ui.ctx().copy_text(self.log.clone());
                        ui.close();
                    }
                });
            });
        });
    }

    fn sections_text(&self) -> String {
        let Some(chosen) = &self.sections else { return t("все", "all").into() };
        let names: Vec<_> = names::all_sections().into_iter().filter(|n| chosen.contains(*n)).collect();
        let more = if names.len() > 3 { tr!(" и ещё {}", " and {} more", names.len() - 3) } else { String::new() };
        let names: Vec<_> = names.iter().take(3).map(|n| shown(n)).collect();
        names.join(", ") + &more
    }

    /// Вопрос или сообщение поверх окна.
    pub fn dialogs(&mut self, ctx: &egui::Context, look: Look, set: &mut Settings) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let answer = match &mut dialog {
            Dialog::Info { title, text } => modal(ctx, look, title, text, t("Понятно", "OK"), None),
            Dialog::CreateLibrary => {
                let text = tr!("Папки нет. Создать библиотеку здесь?\n{}", "The folder does not exist. Create the library here?\n{}", self.library.trim());
                modal(ctx, look, t("Сортировщик", "The Sorter"), &text, t("Создать", "Create"), Some(t("Отмена", "Cancel")))
            }
            Dialog::LowSpace(text) => modal(ctx, look, t("Сортировщик", "The Sorter"), text, t("Всё равно начать", "Start anyway"), Some(t("Отмена", "Cancel"))),
            Dialog::Sections(chosen) => sections_dialog(ctx, look, chosen),
        };
        match (dialog, answer) {
            (d, None) => self.dialog = Some(d), // ещё не ответили
            (Dialog::CreateLibrary, Some(true)) => self.start(ctx, set, true),
            (Dialog::LowSpace(_), Some(yes)) => self.space_answer(yes),
            (Dialog::Sections(chosen), Some(true)) => {
                let all = names::all_sections().iter().all(|n| chosen.contains(*n));
                let mut v: Vec<_> = chosen.iter().cloned().collect();
                v.sort();
                set.save(&[("sections", if all { "*".into() } else { v.join("|") }), ("genres", "2".into())]);
                self.sections = (!all).then_some(chosen);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ работа

    /// create — создать библиотеку уже разрешили.
    pub fn start(&mut self, ctx: &egui::Context, set: &mut Settings, create: bool) {
        if self.running() {
            return;
        }
        let (source, library) = (PathBuf::from(self.source.trim()), self.library_path());
        if self.source.trim().is_empty() || !source.exists() {
            return self.info(t("Сортировщик", "The Sorter"), tr!("Источник не найден:\n{}", "Source not found:\n{}", source.display()));
        }
        if self.library.trim().is_empty() {
            return self.info(t("Сортировщик", "The Sorter"), t("Укажите папку библиотеки.", "Set the library folder."));
        }
        let lower = |p: &Path| PathBuf::from(long_path(p).to_string_lossy().to_lowercase());
        if lower(&library).starts_with(lower(&source)) {
            return self.info(t("Сортировщик", "The Sorter"), t("Библиотека не может лежать внутри папки с источником.", "The library cannot be inside the source folder."));
        }
        if !library.is_dir() && !create {
            self.dialog = Some(Dialog::CreateLibrary);
            return;
        }
        set.save(&[
            ("source", source.display().to_string()),
            ("library", library.display().to_string()),
            ("min_pages", self.min_pages.to_string()),
        ]);
        let stop = Arc::new(AtomicBool::new(false));
        let messages = {
            let (source, stop) = (source.clone(), stop.clone());
            in_thread(ctx, move |send| {
                let mut s = Source::new(&source);
                let seen = |s: &Source| {
                    let _ = send.send(Msg::Seen { folders: s.folders, books: s.books, size: s.size });
                };
                match s.scan(&seen, &|| stop.load(Ordering::Relaxed)) {
                    Ok(done) => Msg::Scanned(done.then_some(s)),
                    Err(e) => Msg::Failed(e.to_string()),
                }
            })
        };
        self.job = Some(Job {
            source,
            library,
            dry: self.dry,
            min_pages: self.min_pages,
            sections: self.sections.clone(),
            phase: Phase::Scan,
            messages,
            stop,
            stopping: false,
            started: Instant::now(),
            total: 0,
            need: 1,
        });
        self.fraction = None;
        self.status = t("Просматриваю источник…", "Scanning the source…").into();
    }

    /// Читает сообщения рабочего потока. indexing — «Поиск» сейчас обновляет индекс.
    /// Отвечает библиотекой, в которой появились новые книги.
    pub fn tick(&mut self, ctx: &egui::Context, indexing: bool) -> Option<PathBuf> {
        self.job.as_ref()?;
        ctx.request_repaint_after(Duration::from_millis(100));
        let mut last = None;
        while let Some(job) = &mut self.job {
            match job.messages.try_recv() {
                Ok(Msg::Progress { done, bytes, name }) => last = Some((done, bytes, name)),
                Ok(Msg::Seen { folders, books, size }) => {
                    let sec = job.started.elapsed().as_secs();
                    if !job.stopping {
                        self.status = tr!(
                            "Просматриваю источник: папок {folders}, найдено книг {books} ({}), прошло {}:{:02}",
                            "Scanning the source: folders {folders}, books found {books} ({}), elapsed {}:{:02}",
                            gb(size as i64), sec / 60, sec % 60
                        );
                    }
                }
                Ok(Msg::Scanned(source)) => self.scanned(source),
                Ok(Msg::Indexing(done, total)) => {
                    job.started = Instant::now(); // время сортировки считаем после проверки
                    if !job.stopping {
                        let n = if total > 0 { tr!(" {done} из {total} новых", " {done} of {total} new") } else { String::new() };
                        self.status = tr!("Проверяю, какие книги уже есть в библиотеке…{n}", "Checking which books are already in the library…{n}");
                    }
                }
                Ok(Msg::Listing(done, total)) => {
                    last = None;
                    self.fraction = Some(done as f32 / total.max(1) as f32);
                    self.status = tr!("Книги разложены. Обновляю списки серий: папок {done} из {total}", "Books are in place. Updating series lists: folders {done} of {total}");
                }
                Ok(Msg::Done(stats, report)) => return self.finish(*stats, report),
                Ok(Msg::Failed(e)) => {
                    self.failed(e);
                    return None;
                }
                Err(TryRecvError::Empty) => break,
                // пока ждём ответа или индекса, потока нет, и это не ошибка
                Err(TryRecvError::Disconnected) if matches!(job.phase, Phase::AskSpace(_) | Phase::WaitIndex(_)) => break,
                Err(TryRecvError::Disconnected) => {
                    self.failed(t("Работа неожиданно прервалась.", "The work stopped unexpectedly.").into());
                    return None;
                }
            }
        }
        if let (Some(job), Some((done, bytes, name))) = (&self.job, last) {
            self.fraction = Some(done as f32 / job.total.max(1) as f32);
            if job.stopping {
                // не затираем «Останавливаю…»
            } else {
                let left = eta(job.started.elapsed().as_secs_f64(), bytes, job.need);
                self.status = tr!("{done} из {}{left} · {}", "{done} of {}{left} · {}", job.total, names::file_name(&name));
            }
        }
        self.sort_when_ready(ctx, indexing);
        None
    }

    fn failed(&mut self, e: String) {
        self.job = None;
        self.fraction = Some(0.0);
        self.status = t("Ошибка.", "Error.").into();
        self.write(&tr!("Ошибка: {e}", "Error: {e}"));
        self.info(t("Сортировщик", "The Sorter"), e);
    }

    fn cancel(&mut self, status: &str) {
        self.job = None;
        self.fraction = Some(0.0);
        self.status = status.into();
    }

    /// Источник просмотрен: проверяем, есть ли книги и хватит ли места.
    fn scanned(&mut self, source: Option<Source>) {
        let Some(source) = source else {
            return self.cancel(t("Остановлено во время просмотра источника. Книги не копировались.", "Stopped while scanning the source. No books were copied."));
        };
        if source.books == 0 {
            self.cancel(t("Книг не найдено.", "No books found."));
            let mut text = t("В источнике не нашлось книг fb2 или fb2.zip.", "No fb2 or fb2.zip books were found in the source.").to_string();
            if !source.errors.is_empty() {
                text += &tr!("\n\nНе удалось прочитать папок: {}, список в журнале.", "\n\nFolders that could not be read: {}, see the log.", source.errors.len());
                self.write(&tr!("Не удалось прочитать:\n{}\n", "Could not read:\n{}\n", first(&source.errors)));
            }
            return self.info(t("Сортировщик", "The Sorter"), text);
        }
        let Some(job) = &mut self.job else { return };
        (job.total, job.need) = (source.books, source.size.max(1));
        let free = disk_space(&job.library).map(|(_, free, _)| free);
        match free {
            Some(free) if !job.dry && source.size as f64 * 1.05 > free as f64 => {
                let text = tr!(
                    "Места может не хватить.\nКниги займут до {}, а свободно {}.",
                    "There may not be enough space.\nThe books need up to {}, and {} is free.",
                    gb(source.size as i64), gb(free as i64)
                );
                job.phase = Phase::AskSpace(source);
                self.dialog = Some(Dialog::LowSpace(text));
            }
            _ => job.phase = Phase::WaitIndex(source),
        }
    }

    fn space_answer(&mut self, yes: bool) {
        if !yes {
            return self.cancel(t("Отменено: мало места на диске.", "Cancelled: not enough disk space."));
        }
        if let Some(job) = &mut self.job {
            if let Phase::AskSpace(source) = std::mem::replace(&mut job.phase, Phase::Scan) {
                job.phase = Phase::WaitIndex(source);
            }
        }
    }

    fn sort_when_ready(&mut self, ctx: &egui::Context, indexing: bool) {
        let Some(job) = &mut self.job else { return };
        if !matches!(job.phase, Phase::AskSpace(_) | Phase::WaitIndex(_)) {
            return;
        }
        if job.stopping {
            self.dialog = None;
            return self.cancel(t("Остановлено. Книги не копировались.", "Stopped. No books were copied."));
        }
        if matches!(job.phase, Phase::AskSpace(_)) {
            return;
        }
        if indexing {
            self.status = t("Жду, пока обновится индекс (ход виден внизу окна)…", "Waiting for the index update (see the bottom of the window)…").into();
            return;
        }
        let Phase::WaitIndex(source) = std::mem::replace(&mut job.phase, Phase::Sort) else { return };
        let mut text = tr!(
            "Источник: {}\nБиблиотека: {}\nКниг найдено: {}\nРазмер в распакованном виде (вместе с мусором): {}",
            "Source: {}\nLibrary: {}\nBooks found: {}\nUnpacked size (including junk): {}",
            job.source.display(), job.library.display(), source.books, gb(source.size as i64)
        );
        if job.dry {
            text += t("\nПробный прогон, книги не копируются.", "\nDry run, books are not copied.");
        }
        if let Some(s) = &job.sections {
            let mut v: Vec<_> = s.iter().map(|n| shown(n)).collect();
            v.sort();
            text += &tr!("\nБерём жанры: {}", "\nGenres to take: {}", v.join(", "));
        }
        job.started = Instant::now();
        let (library, stop) = (job.library.clone(), job.stop.clone());
        let opt = Options { dry_run: job.dry, min_pages: job.min_pages, sections: job.sections.clone() };
        job.messages = in_thread(ctx, move |send| {
            let indexing = |done, total| drop(send.send(Msg::Indexing(done, total)));
            let progress = |done, name: &str, bytes| drop(send.send(Msg::Progress { done, bytes, name: name.into() }));
            let listing = |done, total| drop(send.send(Msg::Listing(done, total)));
            match sorting::run(&source, &library, &opt, &indexing, &progress, &listing, &|| stop.load(Ordering::Relaxed)) {
                Ok((stats, report)) => Msg::Done(Box::new(stats), report),
                Err(e) => Msg::Failed(e.to_string()),
            }
        });
        self.write(&text);
    }

    fn finish(&mut self, stats: Stats, report: Option<PathBuf>) -> Option<PathBuf> {
        let job = self.job.take()?;
        let dry = job.dry;
        let pick = |a: &'static str, b: &'static str| if dry { a } else { b };
        self.fraction = Some(stats.total as f32 / job.total.max(1) as f32);
        self.report = report;
        let copied = pick(t("Было бы скопировано", "Would be copied"), t("Скопировано", "Copied"));
        let word = if stats.stopped { t("Остановлено", "Stopped") } else { t("Готово", "Done") };
        let sec = job.started.elapsed().as_secs_f64();
        let spent = if sec >= 60.0 { tr!("{:.0} мин", "{:.0} min", sec / 60.0) } else { tr!("{sec:.0} с", "{sec:.0} s") };
        self.status = tr!("{word}. {copied} книг: {} из {} просмотренных, заняло {spent}.", "{word}. {copied}: {} of {} books checked, took {spent}.", stats.copied, stats.total);

        let mut summary = stats.to_string();
        if dry {
            summary = summary.replacen(t("скопировано:", "copied:"), t("было бы скопировано:", "would be copied:"), 1);
            summary = summary.replacen(t("заменено лучшим", "replaced with"), t("было бы заменено лучшим", "would be replaced with"), 1);
        }
        let mut log = tr!(
            "{word}. {summary}\n{}{} (обработано {}, из них мусор и короткие: {})\n",
            "{word}. {summary}\n{}{} (processed {}, of which junk and short: {})\n",
            pick(t("Займёт в библиотеке: ", "Will take up in the library: "), t("Фактический размер в библиотеке: ", "Actual size in the library: ")),
            gb(stats.bytes_copied), gb(stats.bytes_total as i64), gb(stats.bytes_skipped as i64)
        );
        if let Some(r) = &self.report {
            log += &tr!("Отчёт: {}\n", "Report: {}\n", settings::plain(r));
        }
        if !stats.swaps.is_empty() {
            log += &tr!("{} лучшим вариантом:\n{}\n", "{} with a better version:\n{}\n", pick(t("Были бы заменены", "Would be replaced"), t("Заменены", "Replaced")), first(&stats.swaps));
        }
        if !stats.odd_encoding.is_empty() {
            log += &tr!("Кодировка не распознана, книги оставлены как есть:\n{}\n", "Encoding not recognized, books left as they are:\n{}\n", first(&stats.odd_encoding));
        }
        if !stats.error_list.is_empty() {
            log += &tr!("Не удалось обработать:\n{}\n", "Could not process:\n{}\n", first(&stats.error_list));
        }
        self.write(&log);

        let title = match (dry, stats.stopped) {
            (true, true) => t("Пробный прогон остановлен", "Dry run stopped"),
            (true, false) => t("Пробный прогон завершён", "Dry run finished"),
            (false, true) => t("Сортировка остановлена", "Sorting stopped"),
            (false, false) => t("Сортировка завершена", "Sorting finished"),
        };
        let mut text = tr!("Просмотрено книг: {}\n{copied}: {}", "Books checked: {}\n{copied}: {}", stats.total, stats.copied);
        if !stats.swaps.is_empty() {
            text += &tr!("\n{} лучшим вариантом: {}", "\n{} with a better version: {}", pick(t("Было бы заменено", "Would be replaced"), t("Заменено", "Replaced")), stats.swaps.len());
        }
        if stats.same_edition > 0 {
            text += &tr!("\nТакое издание уже есть: {}", "\nSame edition already present: {}", stats.same_edition);
        }
        if stats.stopped {
            text += &tr!("\nУже было в библиотеке: {}\nПропущено (мусор и короткие): {}", "\nAlready in the library: {}\nSkipped (junk and short): {}", stats.already, stats.junk);
            if !dry {
                text += t("\n\nУже разложенные книги остаются на месте. При следующем запуске они будут пропущены.", "\n\nBooks already placed stay where they are. They will be skipped next time.");
            }
        }
        if stats.errors > 0 {
            text += &tr!("\n\nОшибок: {}, список в журнале.", "\n\nErrors: {}, see the log.", stats.errors);
        }
        self.info(title, text);
        Some(job.library)
    }

    pub fn log(&self) -> &str {
        &self.log
    }
}

/// Запускает работу в отдельном потоке; её ответ приходит последним сообщением.
fn in_thread(ctx: &egui::Context, work: impl FnOnce(&Sender<Msg>) -> Msg + Send + 'static) -> Receiver<Msg> {
    let (send, receive) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let last = work(&send);
        let _ = send.send(last);
        ctx.request_repaint();
    });
    receive
}

/// Окно выбора, открытое в нужной папке.
fn dialog_at(path: &str) -> rfd::FileDialog {
    let here = Path::new(path.trim()).ancestors().find(|p| p.is_dir());
    let d = rfd::FileDialog::new();
    match here {
        Some(p) => d.set_directory(p),
        None => d,
    }
}

/// Первые 50 строк списка.
fn first(lines: &[String]) -> String {
    let more = if lines.len() > 50 { tr!("\n…и ещё {}", "\n…and {} more", lines.len() - 50) } else { String::new() };
    lines[..lines.len().min(50)].join("\n") + &more
}

/// « · осталось примерно N мин» по объёму уже обработанного.
pub fn eta(spent: f64, done: u64, need: u64) -> String {
    if spent < 10.0 || done == 0 {
        return t(" · считаю, сколько осталось…", " · estimating the time left…").into();
    }
    let left = need.saturating_sub(done) as f64 * spent / done as f64;
    let m = (left / 60.0).round() as u64;
    match m {
        _ if left < 60.0 => t(" · осталось меньше минуты", " · less than a minute left").into(),
        0..=59 => tr!(" · осталось примерно {m} мин", " · about {m} min left"),
        _ => tr!(" · осталось примерно {} ч {} мин", " · about {} h {} min left", m / 60, m % 60),
    }
}

/// Диск, на котором лежит путь: имя, свободно, всего байт. На Mac имя — название тома.
#[cfg(not(windows))]
pub fn disk_space(path: &Path) -> Option<(String, u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let full = std::path::absolute(path).ok()?;
    let folder = full.ancestors().find(|p| p.exists())?;
    let name: Vec<u8> = folder.as_os_str().as_bytes().iter().copied().chain([0]).collect();
    // SAFETY: строка заканчивается нулём, ответ пишется в свою переменную
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(name.as_ptr().cast(), &mut st) } != 0 {
        return None;
    }
    let block = st.f_frsize as u64;
    let parts: Vec<_> = full.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let volume = match parts.as_slice() {
        [_, v, name, ..] if v == "Volumes" => name.clone(),
        _ => "Macintosh HD".to_string(),
    };
    Some((volume, st.f_bavail as u64 * block, st.f_blocks as u64 * block))
}

/// Диск, на котором лежит путь: имя, свободно, всего байт.
#[cfg(windows)]
pub fn disk_space(path: &Path) -> Option<(String, u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(folder: *const u16, free: *mut u64, total: *mut u64, all_free: *mut u64) -> i32;
    }
    let full = std::path::absolute(path).ok()?;
    let folder = full.ancestors().find(|p| p.exists())?;
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    // SAFETY: строка заканчивается нулём, а числа живут до конца вызова
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    let drive = full.components().next()?.as_os_str().to_string_lossy().to_string();
    (ok != 0).then_some((drive, free, total))
}

/// Вопрос поверх окна: Some(true) — первая кнопка, Some(false) — вторая или Esc.
pub fn modal(ctx: &egui::Context, look: Look, title: &str, text: &str, yes: &str, no: Option<&str>) -> Option<bool> {
    let mut answer = None;
    let shown = egui::Modal::new(egui::Id::unique("question")).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.heading(title);
        ui.add_space(8.0);
        ui.add(Label::new(text).wrap());
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if no.is_some_and(|no| ui.button(no).clicked()) {
                answer = Some(false);
            }
            if ui.add(look.main_button(yes)).clicked() {
                answer = Some(true);
            }
        });
    });
    answer.or(shown.should_close().then_some(false))
}

/// Галочки по разделам: какие жанры брать в библиотеку.
fn sections_dialog(ctx: &egui::Context, look: Look, chosen: &mut HashSet<String>) -> Option<bool> {
    let mut answer = None;
    let shown = egui::Modal::new(egui::Id::unique("sections")).show(ctx, |ui| {
        ui.set_width(700.0);
        ui.heading(t("Какие жанры брать", "Genres to take"));
        ui.add(Label::new(t("В библиотеку попадут только книги отмеченных разделов.", "Only books from the ticked sections go into the library.")).wrap());
        ui.add_space(8.0);
        let mut all = names::all_sections();
        if english() {
            let genres = genres::all().len(); // особые разделы остаются в конце
            all[..genres].sort_by_key(|s| shown(s));
        }
        let half = all.len().div_ceil(2);
        ScrollArea::vertical().max_height(ctx.content_rect().height() - 220.0).show(ui, |ui| {
            egui::Grid::new("sections").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                for i in 0..half {
                    for name in [all.get(i), all.get(i + half)].into_iter().flatten() {
                        let label = match *name {
                            names::NO_DESCRIPTION => t("Без описания (битые файлы)", "No description (damaged files)"),
                            names::BAD_ENCODING => t("Кодировка не распознана", "Encoding not recognized"),
                            names::CHECK => t("Проверить (странный автор)", "To check (odd author)"),
                            names::FOREIGN => t("Иностранные (не на русском)", "Foreign (not in Russian)"),
                            n => shown(n),
                        };
                        let mut on = chosen.contains(*name);
                        if ui.checkbox(&mut on, label).changed() {
                            if on { chosen.insert(name.to_string()); } else { chosen.remove(*name); }
                        }
                    }
                    ui.end_row();
                }
            });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(t("Все", "All")).clicked() {
                chosen.extend(all.iter().map(|s| s.to_string()));
            }
            if ui.button(t("Ни одного", "None")).clicked() {
                chosen.clear();
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button(t("Отмена", "Cancel")).clicked() {
                    answer = Some(false);
                }
                let apply = ui.add_enabled(!chosen.is_empty(), look.main_button(t("Применить", "Apply")));
                if apply.on_disabled_hover_text(t("Отметьте хотя бы один раздел", "Tick at least one section")).clicked() {
                    answer = Some(true);
                }
            });
        });
    });
    answer.or(shown.should_close().then_some(false))
}
