//! Вкладка «Сортировка»: откуда брать книги, куда класть, ход работы и журнал.

use fb2sorter::genres::{self, shown};
use fb2sorter::lang::{english, t};
use fb2sorter::tr;
use crate::look::Look;
use crate::past::{self, Past};
use crate::scan_list::{Outcome, ScanList, View};
use crate::settings::{self, Settings};
use crate::{gb, open_path, spaced};
use eframe::egui::{self, Align, Label, RichText, ScrollArea};
use fb2sorter::history::{self, Recorder};
use fb2sorter::sorting::{self, Options, Stats};
use fb2sorter::source::{long_path, Item, Source};
use fb2sorter::{index, names, text};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Сообщения рабочего потока.
enum Msg {
    Seen(Box<View>),
    Scanned(Option<Source>), // None — остановили во время просмотра
    Indexing(usize, usize),
    Progress { done: usize, bytes: u64, name: String, row: usize, outcome: Outcome },
    Listing(usize, usize), // книги разложены, обновляются списки серий
    Done(Box<Stats>, Option<PathBuf>, Option<String>), // последнее — почему не записалась история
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
    scan: Option<ScanList>, // что просмотрено и разложено
    dialog: Option<Dialog>,
    pub past: Option<Past>, // открыта история
    last: Option<LastSort>, // итоги прошлой сортировки, видны, пока журнал пуст
    last_unsaved: bool,
}

/// Итоги прошлой сортировки. В настройках хранятся одной строкой.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct LastSort {
    when: i64, // секунды с 1970 года
    dry: bool,
    total: usize,
    copied: usize,
    repeats: usize, // уже были в библиотеке или нашлась копия не хуже
    replaced: usize,
    errors: usize,
}

impl LastSort {
    fn parse(s: &str) -> Option<Self> {
        let v: Vec<i64> = s.split('|').map(|x| x.parse().ok()).collect::<Option<_>>()?;
        let &[when, dry, total, copied, repeats, replaced, errors] = v.as_slice() else { return None };
        let n = |x: i64| x.max(0) as usize;
        Some(LastSort { when, dry: dry != 0, total: n(total), copied: n(copied), repeats: n(repeats), replaced: n(replaced), errors: n(errors) })
    }

    fn save(&self) -> String {
        let v = [self.when, self.dry as i64, self.total as i64, self.copied as i64, self.repeats as i64, self.replaced as i64, self.errors as i64];
        v.map(|x| x.to_string()).join("|")
    }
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
            scan: None,
            dialog: None,
            past: None,
            last: set.get("last_sort").and_then(LastSort::parse),
            last_unsaved: false,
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
        if std::mem::take(&mut self.last_unsaved) {
            if let Some(l) = self.last {
                set.save(&[("last_sort", l.save())]);
            }
        }
        let free = !self.running();
        ui.add_space(6.0);
        let gap = 14.0;
        let full = ui.available_width();
        let left_w = ((full - gap) * 0.6).floor();
        let right_w = full - gap - left_w;
        // обе рамки одной высоты: по правой, в ней три строки
        let same = ui.text_style_height(&egui::TextStyle::Small) + 4.0 + 3.0 * (row_height(ui) + 8.0) + ui.spacing().item_spacing.y;
        let mut picked = None;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            look.panel_in(ui, left_w, |ui| {
                look.section_title(ui, t("Откуда и куда", "From where and to where"));
                ui.add_space(4.0);
                egui::Grid::new("paths").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    row_label(ui, t("Откуда брать книги", "Take books from"));
                    right_row(ui, |ui| {
                        if ui.add_enabled(free, egui::Button::new(t("Папка…", "Folder…"))).clicked() {
                            picked = dialog_at(&self.source).set_title(t("Папка с книгами и архивами", "Folder with books and archives")).pick_folder().map(|p| (0, p));
                        }
                        if ui.add_enabled(free, egui::Button::new(t("Файл…", "File…"))).clicked() {
                            let d = dialog_at(&self.source).set_title(t("Архив или книга", "Archive or book"));
                            let d = d.add_filter(t("Книги и архивы", "Books and archives"), &["zip", "fb2"]).add_filter(t("Все файлы", "All files"), &["*"]);
                            picked = d.pick_file().map(|p| (0, p));
                        }
                        crate::field::wide(ui, &mut self.source, "source", "", free);
                    });
                    ui.end_row();
                    row_label(ui, t("Где библиотека", "Library folder"));
                    right_row(ui, |ui| {
                        if ui.add_enabled(free, egui::Button::new(t("Папка…", "Folder…"))).clicked() {
                            let title = t("Папка библиотеки (можно создать новую)", "Library folder (you can create a new one)");
                            picked = dialog_at(&self.library).set_title(title).pick_folder().map(|p| (1, p));
                        }
                        crate::field::wide(ui, &mut self.library, "library", "", free);
                    });
                    ui.end_row();
                });
                let used = ui.min_rect().height();
                ui.add_space((same - used).max(0.0));
            });
            look.panel_in(ui, right_w, |ui| {
                look.section_title(ui, t("Что брать", "What to take"));
                ui.add_space(4.0);
                egui::Grid::new("what").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    row_label(ui, t("Короче не брать", "Skip shorter than"));
                    right_row(ui, |ui| ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.add_enabled(free, egui::DragValue::new(&mut self.min_pages).range(0..=100));
                        ui.label(RichText::new(t("стр., 0 — брать все", "pages, 0 = take all")).weak());
                    }).response)
                    .on_hover_text(t("Мусор не берётся всегда", "Junk is always skipped"));
                    ui.end_row();
                    row_label(ui, t("Жанры", "Genres"));
                    right_row(ui, |ui| {
                        if ui.add_enabled(free, egui::Button::new(t("Выбрать…", "Choose…"))).clicked() {
                            if !self.running() {
                                index::own_genres(&self.library_path());
                            }
                            let all = || names::all_sections().into_iter().map(String::from).collect();
                            self.dialog = Some(Dialog::Sections(self.sections.clone().unwrap_or_else(all)));
                        }
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            ui.add(Label::new(RichText::new(self.sections_text()).strong()).truncate());
                        });
                    });
                    ui.end_row();
                    row_label(ui, t("Пробный прогон", "Dry run"));
                    right_row(ui, |ui| ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        look.toggle(ui, &mut self.dry, free);
                        ui.add(Label::new(RichText::new(t("только отчёт, книги не копировать", "report only, books are not copied")).weak()).truncate());
                    }));
                    ui.end_row();
                });
                let used = ui.min_rect().height();
                ui.add_space((same - used).max(0.0));
            });
        });
        match picked {
            Some((0, p)) => self.source = p.display().to_string(),
            Some((_, p)) => self.library = p.display().to_string(),
            None => {}
        }

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if look.big_button(ui, t("Сортировать", "Sort"), free).clicked() {
                self.start(ui.ctx(), set, false);
            }
            let stopping = self.job.as_ref().is_some_and(|j| j.stopping);
            let stop = egui::Button::new(t("Остановить", "Stop")).min_size(egui::vec2(0.0, ui.min_rect().height().max(ui.spacing().interact_size.y)));
            if ui.add_enabled(!free && !stopping, stop).clicked() {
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
                let button = egui::Button::new(t("История…", "History…"));
                if ui.add_enabled(free, button).on_hover_text(t("Какие папки и архивы уже добавлены в эту библиотеку", "Which folders and archives are already in this library")).clicked() {
                    self.past = Some(Past::open(ui.ctx(), &self.library_path()));
                }
            });
        });
        ui.add_space(8.0);
        if self.running() || self.fraction.is_some_and(|f| f > 0.0) {
            match self.fraction {
                // при просмотре доли приходят рывками, по целому архиву
                Some(f) if self.job.as_ref().is_some_and(|j| matches!(j.phase, Phase::Scan)) => {
                    let f = ui.ctx().animate_value_with_time(egui::Id::unique(("scan bar", self.job.as_ref().map(|j| j.started))), f, 0.25);
                    look.bar(ui, f, None);
                }
                Some(f) => look.bar(ui, f, None),
                None => look.busy_bar(ui),
            }
        }
        ui.horizontal(|ui| {
            if self.fraction.is_none() {
                ui.spinner();
            }
            ui.add(Label::new(RichText::new(&self.status).weak()).truncate());
        });
        ui.add_space(6.0);
        if self.log.is_empty() && free {
            self.welcome(ui, look);
            return;
        }
        if let Some(scan) = self.scan.as_mut().filter(|_| !free) {
            if scan.worth() {
                look.card(ui).inner_margin(8.0).show(ui, |ui| scan.ui(ui, look, self.dry));
                return;
            }
        }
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

    /// Пока журнал пуст: как начать и итоги прошлой сортировки.
    fn welcome(&self, ui: &mut egui::Ui, look: Look) {
        let gap = 14.0;
        let w = ((ui.available_width() - gap) / 2.0).floor();
        let h = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            look.panel_in(ui, w, |ui| {
                ui.set_min_height(h - 32.0);
                ui.label(RichText::new(t("Как начать", "How to start")).heading().strong());
                ui.add_space(6.0);
                let steps = [
                    (t("Откуда брать книги", "Where to take books from"), t("Выберите папку или архив с новыми книгами. Исходники программа не меняет.", "Choose a folder or an archive with new books. The program never changes the originals.")),
                    (t("Где библиотека", "Where the library is"), t("Сюда книги лягут по жанрам и авторам. Папку можно выбрать новую или уже знакомую.", "Books go here by genre and author. The folder can be new or one you already have.")),
                    (t("Сортировать", "Sort"), t("Повторы и обрывки в библиотеку не попадут. Ход работы виден здесь же.", "Duplicates and fragments stay out of the library. You see the progress right here.")),
                ];
                for (n, (title, text)) in steps.into_iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        look.step_badge(ui, n + 1);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(title).strong());
                            ui.add(Label::new(RichText::new(text).weak()).wrap());
                        });
                    });
                    ui.add_space(8.0);
                }
            });
            look.panel_in(ui, w, |ui| {
                ui.set_min_height(h - 32.0);
                let Some(l) = self.last else {
                    ui.label(RichText::new(t("Прошлая сортировка", "Last sorting")).heading().strong());
                    ui.add_space(6.0);
                    ui.label(RichText::new(t("Здесь появятся итоги первой сортировки.", "The results of the first sorting will appear here.")).weak());
                    return;
                };
                ui.horizontal(|ui| {
                    let title = if l.dry { t("Прошлый пробный прогон", "Last dry run") } else { t("Прошлая сортировка", "Last sorting") };
                    ui.label(RichText::new(title).heading().strong());
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if let Some(d) = chrono::DateTime::from_timestamp(l.when, 0) {
                            ui.label(RichText::new(d.with_timezone(&chrono::Local).format("%d.%m.%Y, %H:%M").to_string()).weak());
                        }
                    });
                });
                ui.add_space(6.0);
                let added = if l.dry { t("было бы добавлено", "would be added") } else { t("добавлено", "added") };
                let tiles = [(l.copied, added, true), (l.repeats, t("уже были или повторы", "already there or duplicates"), false), (l.errors, t("ошибок", "errors"), false)];
                let tile_w = ((ui.available_width() - 2.0 * 10.0) / 3.0).floor();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (n, label, good) in tiles {
                        let tile = egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 10));
                        ui.allocate_ui_with_layout(egui::vec2(tile_w, 0.0), egui::Layout::top_down(Align::Min), |ui| tile.show(ui, |ui| {
                            ui.set_width(tile_w - 24.0);
                            let size = ui.text_style_height(&egui::TextStyle::Body) * 1.7;
                            let mut num = RichText::new(n.to_string()).size(size).strong();
                            if good && n > 0 && look.is_modern() {
                                num = num.color(if look == Look::Dark { egui::Color32::from_rgb(0x7f, 0xd1, 0xa8) } else { egui::Color32::from_rgb(0x1d, 0x7a, 0x4f) });
                            }
                            ui.label(num);
                            ui.add(Label::new(RichText::new(label).weak()).truncate());
                        }));
                    }
                });
                ui.add_space(8.0);
                let mut text = tr!("Просмотрено книг: {}.", "Books checked: {}.", l.total);
                if l.replaced > 0 {
                    text += &tr!(" Заменено лучшими копиями: {}.", " Replaced with better copies: {}.", l.replaced);
                }
                if l.errors == 0 {
                    text += t(" Ошибок нет.", " No errors.");
                }
                ui.add(Label::new(RichText::new(text).weak()).wrap());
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
        if self.past.as_mut().is_some_and(|p| p.ui(ctx, look)) {
            self.past = None;
        }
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
            let (source, library, stop) = (source.clone(), library.clone(), stop.clone());
            in_thread(ctx, move |send| {
                let mut s = Source::new(&source);
                s.known = history::known(&library);
                // окну хватает двадцати снимков в секунду и ещё одного при переходе к новой строке,
                // последний придёт вместе с итогом
                let last = std::cell::Cell::new(None::<(Instant, usize)>);
                let seen = |s: &Source| {
                    if last.get().is_none_or(|(t, row)| row != s.current || t.elapsed() >= Duration::from_millis(50)) {
                        last.set(Some((Instant::now(), s.current)));
                        let _ = send.send(Msg::Seen(Box::new(View::of(s))));
                    }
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
        self.scan = None;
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
                Ok(Msg::Progress { done, bytes, name, row, outcome }) => {
                    if let Some(scan) = &mut self.scan {
                        scan.book(row, outcome);
                    }
                    last = Some((done, bytes, name));
                }
                Ok(Msg::Seen(view)) => {
                    let sec = job.started.elapsed().as_secs();
                    let View { folders, books, size, .. } = *view;
                    if view.inside() {
                        self.fraction = Some(view.share);
                        if !job.stopping {
                            self.status = tr!(
                                "Просматриваю архивы: {} из {} · найдено книг {} ({}), прошло {}:{:02}",
                                "Scanning archives: {} of {} · books found {} ({}), elapsed {}:{:02}",
                                spaced(view.opened), spaced(view.archives), spaced(books), gb(size as i64), sec / 60, sec % 60
                            );
                        }
                        match &mut self.scan {
                            Some(scan) => scan.update(*view),
                            None => self.scan = Some(ScanList::new(*view)),
                        }
                    } else if !job.stopping {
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
                Ok(Msg::Done(stats, report, lost)) => {
                    let changed = self.finish(*stats, report);
                    if let Some(e) = lost {
                        self.write(&tr!("История сортировок не записалась: {e}", "The sorting history was not saved: {e}"));
                    }
                    return changed;
                }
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
                let word = if job.dry { t("Проверяю", "Checking") } else { t("Раскладываю", "Sorting") };
                self.status = tr!("{word}: {} из {}{left} · {}", "{word}: {} of {}{left} · {}", spaced(done), spaced(job.total), names::file_name(&name));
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
        match &mut self.scan {
            Some(scan) => scan.update(View::of(&source)), // последние галочки
            None => self.scan = Some(ScanList::new(View::of(&source))),
        }
        self.fraction = None;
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
        if source.archives > 0 {
            text += &tr!("\nАрхивов: {}", "\nArchives: {}", source.archives);
            if !source.broken.is_empty() {
                text += &tr!(", не открылось {}:\n{}", ", could not be opened {}:\n{}", source.broken.len(), first(&source.broken));
            }
        }
        if !source.seen.is_empty() {
            let lines: Vec<String> = (source.seen.iter())
                .map(|(name, p)| {
                    let part = if p.whole { "" } else { t(", не до конца", ", partly") };
                    format!("{name} — {}{part}", past::day(p.id, false))
                })
                .collect();
            text += &tr!("\nУже добавлялись раньше, архивов {}:\n{}", "\nAdded before, archives {}:\n{}", lines.len(), first(&lines));
        }
        if job.dry {
            text += t("\nПробный прогон, книги не копируются.", "\nDry run, books are not copied.");
        }
        if let Some(s) = &job.sections {
            let mut v: Vec<_> = s.iter().map(|n| shown(n)).collect();
            v.sort();
            text += &tr!("\nБерём жанры: {}", "\nGenres to take: {}", v.join(", "));
        }
        job.started = Instant::now();
        let (from, library, stop) = (job.source.clone(), job.library.clone(), job.stop.clone());
        let opt = Options { dry_run: job.dry, min_pages: job.min_pages, sections: job.sections.clone() };
        job.messages = in_thread(ctx, move |send| {
            let indexing = |done, total| drop(send.send(Msg::Indexing(done, total)));
            let before = std::cell::Cell::new([0, 0, source.errors.len()]);
            // пробный прогон ничего не добавляет, в истории ему нечего делать
            let history = std::cell::RefCell::new((!opt.dry_run).then(|| Recorder::new(&library, &from, &source)));
            let progress = |s: &Stats, item: &Item| {
                // что прибавилось в итогах, то с этой книгой и случилось
                let now = [s.copied + s.replaced, s.already + s.duplicates + s.same_edition, s.errors];
                let was = before.replace(now);
                let outcome = match (0..3).find(|&i| now[i] > was[i]) {
                    Some(2) => Outcome::Error,
                    Some(0) => Outcome::Added,
                    Some(_) => Outcome::Repeat,
                    None => Outcome::Skipped,
                };
                if let Some(h) = history.borrow_mut().as_mut() {
                    h.book(item, outcome);
                }
                let _ = send.send(Msg::Progress { done: s.total, bytes: s.bytes_total, name: item.name.clone(), row: item.row, outcome });
            };
            let listing = |done, total| drop(send.send(Msg::Listing(done, total)));
            let done = sorting::run(&source, &library, &opt, &indexing, &progress, &listing, &|| stop.load(Ordering::Relaxed));
            let whole = done.as_ref().is_ok_and(|(s, _)| !s.stopped);
            let lost = history.take().and_then(|h| h.finish(whole));
            match done {
                Ok((stats, report)) => Msg::Done(Box::new(stats), report, lost),
                Err(e) => Msg::Failed(e.to_string()),
            }
        });
        self.write(&text);
    }

    fn finish(&mut self, stats: Stats, report: Option<PathBuf>) -> Option<PathBuf> {
        let job = self.job.take()?;
        let dry = job.dry;
        self.last = Some(LastSort {
            when: chrono::Local::now().timestamp(),
            dry,
            total: stats.total,
            copied: stats.copied,
            repeats: stats.already + stats.duplicates + stats.same_edition,
            replaced: stats.replaced,
            errors: stats.errors,
        });
        self.last_unsaved = true;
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

/// Строка ячейки, заполняемая справа налево, высотой в одну кнопку.
fn right_row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let size = egui::vec2(ui.available_width(), row_height(ui));
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(Align::Center), add).inner
}

/// Высота строки рамки: по самому высокому, полю ввода.
fn row_height(ui: &egui::Ui) -> f32 {
    ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body) + 2.0 * ui.spacing().button_padding.y + 6.0)
}

/// Подпись строки рамки, по середине высоты строки.
fn row_label(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(egui::vec2(0.0, row_height(ui)), egui::Layout::left_to_right(Align::Center), |ui| ui.label(text));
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
