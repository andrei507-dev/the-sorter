// Окно Сортировщика на Rust: вкладки «Сортировка», «Поиск», «Избранное».
#![windows_subsystem = "windows"] // без чёрного окна консоли

mod colors;
mod edit;
mod field;
mod help;
mod list;
mod look;
mod menu_bar;
mod past;
mod place;
mod reader;
mod scan_list;
mod search;
mod sift;
mod settings;
mod shot;
mod sort_tab;
mod voice;
mod web;
mod worker;

use fb2sorter::adult;
use fb2sorter::lang::{self, english, t};
use fb2sorter::tr;
use eframe::egui::{self, Align, Panel, RichText};
use fb2sorter::index::{Entry, Filter};
use colors::Colors;
use help::Help;
use list::{Action, BookList};
use look::{Look, LOOKS};
use search::Search;
use settings::Settings;
use sort_tab::SortTab;
use std::collections::HashSet;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use worker::{Check, Answer, Ask, Numbered};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Sort,
    Search,
    Favorites,
}

struct Window {
    look: Look,
    set: Settings,
    tab: Tab,
    ask: Sender<Ask>,
    answers: Receiver<Numbered>,
    number: u64,     // номер открытой библиотеки
    opened: PathBuf, // какая библиотека открыта
    sort: SortTab,
    search: Search,
    fav_list: BookList,
    favs: HashSet<String>,
    indexing: Option<(usize, usize)>,
    checking: bool,       // библиотека сверяется с папкой, а не просто открывается
    checked: Option<i64>, // когда сверили в последний раз
    alarm: Option<String>, // почему пора нажать «Обновить индекс»
    index_note: Option<(String, Instant)>, // сообщение об индексе, видно 10 секунд
    stats: Option<(usize, Option<i64>)>,   // книг в библиотеке и сколько они занимают
    disk: Option<(PathBuf, Instant, String)>,
    ask_quit: bool,
    close_later: bool,
    quitting: Option<Instant>, // ждём, пока остановится сортировка
    shot: Option<shot::Shot>,
    help: Help,
    colors: Option<Colors>,
    edit: Option<edit::EditBook>,
    sift: Option<sift::Sift>,
    edited: HashSet<String>, // исправленные книги
    place: place::Place,
    edit_shot: bool, // открыть «Исправить» на снимке
    sift_shot: bool, // открыть разбор на снимке
    menu_shot: bool, // показать меню «Вид» на снимке
    letters: Option<reader::Letters>, // просьбы из читалки
    asked: Vec<String>, // что ещё искать, если автор из читалки не нашёлся
    wheel: f32, // сколько накрутили колёсиком с Ctrl
    #[cfg(target_os = "macos")]
    mac_menu: menu_bar::Native,
}

impl Window {
    fn new(ctx: &egui::Context, set: Settings) -> Self {
        look::load_fonts(ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false); // Ctrl и плюс меняют только шрифт
        let look = set.get("look").and_then(look::by_key).unwrap_or(Look::Dark);
        look.apply(ctx, &set);
        adult::set_hidden(set.get("hide_adult") == Some("1"));
        fb2sorter::marks::set_second(set.get("backup_dir").map(PathBuf::from));
        let (ask, answers) = worker::start(ctx.clone());
        let mut search = Search::new();
        search.sift_mode = set.get("sift_mode") == Some("1");
        web::choose(set.get("search_engine").unwrap_or("yandex"));
        list::set_columns(set.get("columns").unwrap_or(""));
        search.side_open = set.get("side_panel") != Some("0");
        Window {
            look,
            tab: match set.get("open_tab") {
                Some("sort") => Tab::Sort,
                Some("favorites") => Tab::Favorites,
                _ => Tab::Search,
            },
            ask,
            answers,
            number: 0,
            opened: PathBuf::new(),
            sort: SortTab::new(&set),
            search,
            fav_list: BookList::new("favorites"),
            favs: HashSet::new(),
            indexing: None,
            checking: false,
            checked: None,
            alarm: None,
            index_note: None,
            stats: None,
            disk: None,
            ask_quit: false,
            close_later: false,
            quitting: None,
            shot: None,
            help: Help::default(),
            colors: None,
            edit: None,
            sift: None,
            edited: HashSet::new(),
            place: Default::default(),
            edit_shot: false,
            sift_shot: false,
            menu_shot: false,
            letters: None,
            asked: Vec::new(),
            wheel: 1.0,
            #[cfg(target_os = "macos")]
            mac_menu: Default::default(),
            set,
        }
    }

    fn send(&self, ask: Ask) {
        let _ = self.ask.send(ask);
    }

    /// Открывает библиотеку. Индекс сверяется с папкой, только если он мог отстать или попросили кнопкой (always).
    fn open_library(&mut self, library: PathBuf, always: bool) {
        self.number += 1;
        self.edit = None;
        self.sift = None;
        self.indexing = None;
        (self.checking, self.checked, self.alarm) = (false, None, None);
        self.search.list.show(Vec::new());
        self.search.list.status = t("Открываю индекс…", "Opening the index…").into();
        self.fav_list.show(Vec::new());
        self.fav_list.status.clear();
        self.favs.clear();
        self.set.save(&[("library", library.display().to_string())]);
        // во время сортировки индекс обновляет она сама
        let check = match always {
            _ if self.sort.running() => Check::Never,
            true => Check::Always,
            false => Check::IfNeeded,
        };
        if check != Check::Never && library.is_dir() {
            self.indexing = Some((0, 0)); // сразу: сортировка не должна начаться одновременно
        }
        self.opened = library.clone();
        self.send(Ask::Open { number: self.number, library, check });
    }

    fn receive(&mut self) {
        while let Ok((number, a)) = self.answers.try_recv() {
            if number != self.number {
                continue; // это ещё про прежнюю библиотеку
            }
            match a {
                Answer::Lists { count, size, sections, series, favs, edited, checked } => {
                    self.checked = checked;
                    self.stats = Some((count, size));
                    let size = size.map_or(String::new(), |s| format!(", {}", gb(s)));
                    self.search.list.status = tr!("В библиотеке книг: {count}{size}, серий: {}", "Books in the library: {count}{size}, series: {}", series.len());
                    self.search.set_lists(sections, series);
                    (self.favs, self.edited) = (favs, edited);
                    if self.search.filter != Filter::default() {
                        self.send(Ask::Find(self.search.filter.clone()));
                    }
                    self.send(Ask::Favorites);
                }
                Answer::Found { filter, books, total, letters, ms } => {
                    // индекс ещё может пополниться, тогда поиск повторится сам
                    if total == 0 && self.indexing.is_none() && filter == self.search.filter && !self.asked.is_empty() {
                        self.search.filter.query = self.asked.remove(0);
                        self.send(Ask::Find(self.search.filter.clone()));
                        continue;
                    }
                    let cleared = filter == Filter::default();
                    self.search.found(filter, books, total, letters, ms);
                    if cleared {
                        self.search.list.status = t("Начните вводить запрос или выберите жанр или серию.", "Start typing, or pick a genre or a series.").into();
                    }
                }
                Answer::Favorites(books) => {
                    self.fav_list.status = match books.len() {
                        0 => t(
                            "В избранном пока пусто. Отметить книгу можно на вкладке «Поиск»: кнопкой «☆ В избранное», \
                             правой кнопкой мыши или клавишей Insert.",
                            "Favorites are empty. Mark a book on the Search tab: with the “☆ Add to favorites” button, \
                             the right mouse button or the Insert key.",
                        )
                        .into(),
                        n => tr!("В избранном книг: {n}", "Books in favorites: {n}"),
                    };
                    self.fav_list.show(books);
                }
                Answer::Favs(favs) => self.favs = favs,
                Answer::NoCheck => self.indexing = None,
                Answer::Updating(done, total) => (self.indexing, self.checking) = (Some((done, total)), true),
                Answer::Updated(result) => {
                    (self.indexing, self.checking) = (None, false);
                    self.alarm = result.as_ref().err().map(|e| tr!("Проверить библиотеку не удалось: {e}", "The library could not be checked: {e}"));
                    let note = match result {
                        Ok(n) => tr!("Индекс готов, книг: {n}", "Index is ready, books: {n}"),
                        Err(e) => tr!("Ошибка индекса: {e}", "Index error: {e}"),
                    };
                    self.index_note = Some((note, Instant::now()));
                    self.send(Ask::Reload);
                }
                Answer::Editing(done, total) => {
                    if let Some(d) = &mut self.edit {
                        d.progress = (done, total);
                    }
                }
                Answer::Edited { done, failed } => {
                    if let Some(d) = self.edit.as_mut().filter(|_| !failed.is_empty()) {
                        d.finish(done.len(), &failed); // об ошибках говорим в том же окошке
                    } else {
                        self.edit = None;
                    }
                    let Some(path) = done.first() else { continue };
                    let note = if done.len() == 1 { tr!("Исправлено: {path}", "Edited: {path}") } else { tr!("Исправлено книг: {}", "Books edited: {}", done.len()) };
                    self.index_note = Some((note, Instant::now()));
                    (self.search.list.find, self.fav_list.find) = (Some(path.clone()), Some(path.clone()));
                    self.send(Ask::Reload);
                }
                Answer::Sifting(done, total) => {
                    if let Some(s) = &mut self.sift {
                        s.progress(done, total);
                    }
                }
                Answer::Planned(plan) => {
                    if let Some(s) = &mut self.sift {
                        s.planned(plan);
                    }
                }
                Answer::FoundDupes(plan) => {
                    if let Some(s) = &mut self.sift {
                        s.found_dupes(plan);
                    }
                }
                Answer::FoundAdult(found) => {
                    if let Some(s) = &mut self.sift {
                        s.found(found);
                    }
                }
                Answer::Carried(done) => {
                    if let Some(s) = &mut self.sift {
                        s.done(done);
                    }
                    self.send(Ask::Reload);
                }
                Answer::SiftFailed(e) => {
                    if let Some(s) = &mut self.sift {
                        s.failed(e);
                    }
                    self.send(Ask::Reload);
                }
                Answer::Note(note) => self.index_note = Some((note, Instant::now())),
                Answer::Failed(e) => {
                    self.indexing = None;
                    self.search.list.status = tr!("Ошибка: {e}", "Error: {e}");
                    self.fav_list.status = self.search.list.status.clone();
                }
            }
        }
    }

    fn act(&mut self, action: Action, book: Option<Entry>) {
        let Some(book) = book else { return };
        let path = self.opened.join(&book.path);
        if !matches!(action, Action::ToggleFav | Action::Web) && !path.exists() {
            return self.missing(&book);
        }
        match action {
            Action::Open => open_path(&path),
            Action::ReadAloud => {
                if let Err(e) = voice::read(&path) {
                    self.index_note = Some((tr!("Не удалось открыть Pocket-TTS Reader: {e}", "Could not open Pocket-TTS Reader: {e}"), Instant::now()));
                }
            }
            Action::ShowInFolder => show_in_folder(&path),
            Action::ToggleFav => self.send(Ask::Toggle(book.path)),
            Action::Web => web::search(&book.author, &book.title),
            Action::Edit => {
                let list = if self.tab == Tab::Favorites { &self.fav_list } else { &self.search.list };
                self.edit = Some(edit::EditBook::new(&list.chosen(), &self.edited, &self.opened));
            }
        }
    }

    /// Книга есть в индексе, а файла на месте нет.
    fn missing(&mut self, book: &Entry) {
        let text = if self.opened.is_dir() {
            self.alarm = Some(tr!("Книги «{}» нет на прежнем месте. Похоже, папку библиотеки меняли вручную.", "“{}” is no longer in its place. The library folder seems to have been changed by hand.", book.title));
            t("Этой книги нет на прежнем месте", "This book is no longer in its place")
        } else {
            t("Папка библиотеки недоступна. Подключён ли диск?", "The library folder is not available. Is the drive connected?")
        };
        let list = if self.tab == Tab::Favorites { &mut self.fav_list } else { &mut self.search.list };
        list.status = text.into();
    }

    /// Подсказка у кнопки «Обновить индекс»: причина, если она есть, и когда проверяли.
    fn renew_hint(&self) -> String {
        let mut text = self.alarm.as_ref().map_or(String::new(), |a| format!("{a}\n\n"));
        text += t("Нажмите, если сами добавили или убрали книги в папке библиотеки. После сортировки и «Исправить» это не нужно.", "Press it if you added or removed books in the library folder yourself. There is no need to after sorting or editing.");
        if let Some(when) = self.checked.and_then(|s| chrono::DateTime::from_timestamp(s, 0)) {
            let when = when.with_timezone(&chrono::Local);
            let time = when.format("%H:%M");
            text += &if when.date_naive() == chrono::Local::now().date_naive() {
                tr!("\nПоследняя проверка: сегодня в {time}.", "\nLast check: today at {time}.")
            } else {
                tr!("\nПоследняя проверка: {}, {time}.", "\nLast check: {}, {time}.", when.format("%d.%m.%Y"))
            };
        }
        text
    }

    // ------------------------------------------------------------ части окна

    fn set_look(&mut self, ctx: &egui::Context, look: Look) {
        self.look = look;
        look.apply(ctx, &self.set);
        if let Some(l) = LOOKS.iter().find(|l| l.0 == look) {
            self.set.save(&[("look", l.1.into())]);
        }
    }

    /// step — на сколько точек крупнее обычного.
    fn set_font(&mut self, ctx: &egui::Context, step: i32) {
        self.set.save(&[("font_step", step.clamp(-6, 20).to_string())]);
        self.look.apply(ctx, &self.set);
    }

    /// Ctrl с плюсом, минусом, нулём или колёсиком меняют шрифт, F1 открывает справку.
    fn hot_keys(&mut self, ctx: &egui::Context) {
        use egui::Key;
        self.wheel *= ctx.input(|i| i.zoom_delta());
        let wheel = (self.wheel > 1.1) as i32 - (self.wheel < 0.9) as i32;
        if wheel != 0 {
            self.wheel = 1.0;
        }
        let (keys, zero, help) = ctx.input(|i| {
            let on = |k| i.modifiers.command && i.key_pressed(k);
            let plus = on(Key::Plus) || on(Key::Equals);
            (plus as i32 - on(Key::Minus) as i32, on(Key::Num0), i.key_pressed(Key::F1))
        });
        if zero {
            self.set_font(ctx, 0);
        } else if keys + wheel != 0 {
            self.set_font(ctx, look::font_step(&self.set) + keys + wheel);
        }
        if help {
            self.show_help(ctx);
        }
    }

    fn show_help(&mut self, ctx: &egui::Context) {
        let topic = match self.tab {
            Tab::Sort => t("Сортировка", "Sorting"),
            Tab::Search => t("Поиск", "Search"),
            Tab::Favorites => t("Избранное", "Favorites"),
        };
        self.help.show_topic(ctx, topic);
    }

    fn view_menu(&mut self, ui: &mut egui::Ui) {
        for (l, _, ru, en) in LOOKS {
            if ui.selectable_label(self.look == l, t(ru, en)).clicked() {
                self.set_look(ui.ctx(), l);
                ui.close();
            }
        }
        if ui.button(t("Свои цвета…", "Custom colors…")).clicked() {
            self.colors = Some(Colors::new(&self.set));
            ui.close();
        }
        if self.look.is_modern() {
            ui.separator();
            ui.label(t("Цвет кнопок", "Button color"));
            for a in &look::ACCENTS {
                let on = a.key == look::accent().key;
                let picked = ui.horizontal(|ui| {
                    let high = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(16.0, high), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 6.0, a.color);
                    ui.selectable_label(on, t(a.ru, a.en)).clicked()
                });
                if picked.inner {
                    self.set_accent(ui.ctx(), a.key);
                }
            }
        }
        ui.separator();
        // меню не закрывается, чтобы нажать несколько раз подряд
        let now = look::font_step(&self.set);
        for (name, key, step) in [(t("Крупнее шрифт", "Larger font"), "Ctrl +", now + 1), (t("Мельче шрифт", "Smaller font"), "Ctrl −", now - 1), (t("Обычный размер", "Default size"), "Ctrl 0", 0)] {
            if ui.add(egui::Button::new(name).shortcut_text(key)).clicked() {
                self.set_font(ui.ctx(), step);
            }
        }
        ui.separator();
        let hint = t("Показать «Разобрать…» у всех жанров и пункты для книг 18+. Без этой галочки окно проще, например чтобы показать библиотеку другим", "Show “Sort out…” for every genre and the items for 18+ books. Without this tick the window is simpler, for example to show the library to others");
        let mut sift_mode = self.search.sift_mode;
        if ui.checkbox(&mut sift_mode, t("Режим разбора", "Sorting-out mode")).on_hover_text(hint).changed() {
            self.set_sift_mode(sift_mode);
        }
        if self.search.sift_mode {
            let mut hide = adult::hidden();
            let hint = t("Книг раздела «18+» не будет ни в поиске, ни в списках, ни в избранном. Сами файлы остаются в папке библиотеки", "Books of the “18+” section disappear from the search, the lists and the favorites. The files stay in the library folder");
            if ui.checkbox(&mut hide, t("Скрыть 18+", "Hide 18+")).on_hover_text(hint).changed() {
                self.hide_adult(hide);
            }
            let free = self.free();
            let collect = ui.add_enabled(free, egui::Button::new(t("Собрать 18+…", "Collect 18+…")));
            let hint = t("Найти такие книги во всей библиотеке. Сначала покажу список", "Find such books in the whole library. You see the list first");
            if collect.on_hover_text(hint).on_disabled_hover_text(t("Подождите, пока закончится сортировка или обновление индекса", "Wait until the sorting or the index update finishes")).clicked() {
                self.start_sift(sift::Sift::new_adult());
                ui.close();
            }
            let dupes = ui.add_enabled(free, egui::Button::new(t("Убрать повторы…", "Remove duplicates…")));
            let hint = t("Найти одно и то же издание в нескольких файлах и оставить лучший. Сначала покажу, что нашлось", "Find the same edition in several files and keep the best one. You see what was found first");
            if dupes.on_hover_text(hint).on_disabled_hover_text(t("Подождите, пока закончится сортировка или обновление индекса", "Wait until the sorting or the index update finishes")).clicked() {
                self.start_sift(sift::Sift::new_dupes());
                ui.close();
            }
        }
        ui.separator();
        self.backup_menu(ui);
        ui.separator();
        ui.label("Язык / Language");
        for (on, name) in [(false, "Русский"), (true, "English")] {
            if ui.selectable_label(english() == on, name).clicked() && english() != on {
                self.set.save(&[("language", if on { "en" } else { "ru" }.into())]);
                self.set_language(ui.ctx(), on);
                ui.close();
            }
        }
        ui.separator();
        ui.label(t("Поиск в интернете", "Web search")).on_hover_text(t("Где искать книгу по «Найти в интернете» в меню правой кнопки и в «Исправить…»", "Where “Search the web” in the right-click menu and in “Edit…” looks for the book"));
        for (name, key, _) in web::ENGINES {
            let name = if *key == "yandex" { t("Яндекс", "Yandex") } else { name };
            if ui.selectable_label(web::chosen() == *key, name).clicked() {
                web::choose(key);
                self.set.save(&[("search_engine", key.to_string())]);
            }
        }
    }

    /// Вторая папка для копий отметок: выбрать или убрать.
    fn backup_menu(&mut self, ui: &mut egui::Ui) {
        let now = self.set.get("backup_dir").unwrap_or("").to_string();
        let hint = t(
            "Копия «Избранного» и ваших исправлений всегда лежит рядом с библиотекой. Вторая папка, например на другом диске или в сети, спасёт их, если откажет сам диск",
            "A backup of the Favorites and your edits is always kept next to the library. A second folder, for example on another disk or on the network, saves them if the disk itself fails",
        );
        if ui.button(t("Вторая папка для копий…", "Second folder for backups…")).on_hover_text(hint).clicked() {
            self.pick_backup();
            ui.close();
        }
        if !now.is_empty() {
            ui.horizontal(|ui| {
                let n = now.chars().count();
                let short = if n > 40 { format!("…{}", now.chars().skip(n - 40).collect::<String>()) } else { now.clone() };
                ui.label(RichText::new(short).weak()).on_hover_text(&now);
                if ui.small_button("✖").on_hover_text(t("Не делать копий во второй папке", "Stop making backups in the second folder")).clicked() {
                    self.set_backup(String::new());
                }
            });
        }
    }

    fn pick_backup(&mut self) {
        let now = self.set.get("backup_dir").unwrap_or("").to_string();
        let start = if now.is_empty() { self.opened.clone() } else { PathBuf::from(&now) };
        let dialog = rfd::FileDialog::new().set_title(t("Папка для копий отметок", "Folder for backups of marks"));
        let dialog = if start.is_dir() { dialog.set_directory(&start) } else { dialog };
        if let Some(dir) = dialog.pick_folder() {
            self.set_backup(dir.to_string_lossy().into_owned());
        }
    }

    /// Можно ли сейчас начать разбор всей библиотеки.
    fn free(&self) -> bool {
        !self.sort.running() && self.indexing.is_none() && self.opened.is_dir()
    }

    fn start_sift(&mut self, (dialog, ask): (sift::Sift, Ask)) {
        self.sift = Some(dialog);
        self.send(ask);
    }

    fn set_accent(&mut self, ctx: &egui::Context, key: &str) {
        self.set.save(&[("accent", key.into())]);
        self.look.apply(ctx, &self.set);
    }

    fn set_sift_mode(&mut self, on: bool) {
        self.search.sift_mode = on;
        self.set.save(&[("sift_mode", if on { "1" } else { "0" }.into())]);
    }

    /// Показывает книги автора, по которому щёлкнули в читалке.
    fn show_author(&mut self, author: &str) {
        self.asked = reader::queries(author);
        if self.asked.is_empty() {
            return;
        }
        self.switch_tab(Tab::Search);
        self.search.list.find = None;
        self.search.filter = Filter { query: self.asked.remove(0), ..Default::default() };
        // если библиотека ещё не открыта, поиск пойдёт сразу после открытия
        if self.opened == self.sort.library_path() {
            self.send(Ask::Find(self.search.filter.clone()));
        }
    }

    fn switch_tab(&mut self, tab: Tab) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.search.focus = tab == Tab::Search;
        if tab == Tab::Favorites {
            self.send(Ask::Favorites);
        }
    }

    fn set_backup(&mut self, dir: String) {
        fb2sorter::marks::set_second(Some(PathBuf::from(&dir)));
        self.set.save(&[("backup_dir", dir)]);
        if self.opened.is_dir() {
            self.send(Ask::Backup); // сразу проверить, что туда можно писать
        }
    }

    /// Скрывает или показывает раздел «18+» во всей программе.
    fn hide_adult(&mut self, on: bool) {
        adult::set_hidden(on);
        self.set.save(&[("hide_adult", if on { "1" } else { "0" }.into())]);
        if on && self.search.filter.section.as_deref() == Some(adult::SECTION) {
            self.search.filter = Filter::default();
            self.search.list.show(Vec::new());
        }
        if !self.opened.as_os_str().is_empty() {
            self.send(Ask::Reload);
        }
    }

    /// Меняет язык сразу, без перезапуска. Журнал сортировки остаётся как был.
    fn set_language(&mut self, ctx: &egui::Context, english: bool) {
        lang::set_english(english);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title().into()));
        self.sort.new_language();
        (self.disk, self.index_note) = (None, None);
        if !self.opened.as_os_str().is_empty() {
            self.send(Ask::Reload); // строки под списками придут уже на новом языке
        }
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tabs = [
                (Tab::Sort, look::Icon::Sort, t("Сортировка", "Sorting")),
                (Tab::Search, look::Icon::Search, t("Поиск", "Search")),
                (Tab::Favorites, look::Icon::Star, t("Избранное", "Favorites")),
            ];
            for (tab, icon, name) in tabs {
                if self.look.tab(ui, self.tab == tab, icon, name).clicked() {
                    self.switch_tab(tab);
                }
            }
            // на Mac «Вид» и «Справка» живут в верхней строке экрана
            #[cfg(not(target_os = "macos"))]
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(t("Справка", "Help")).frame(false)).clicked() {
                    self.show_help(ui.ctx());
                }
                let menu = egui::containers::menu::MenuButton::from_button(egui::Button::new(t("Вид ▾", "View ▾")).frame(false));
                let stay = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                menu.config(stay).ui(ui, |ui| self.view_menu(ui));
            });
        });
    }

    /// Самый низ окна: место на диске и ход индексации, видно на любой вкладке.
    fn foot(&mut self, ui: &mut egui::Ui) {
        let library = self.sort.library_path();
        let old = |d: &(PathBuf, Instant, String)| d.0 != library || d.1.elapsed() > Duration::from_secs(30);
        if self.disk.as_ref().is_none_or(old) {
            let text = match sort_tab::disk_space(&library) {
                Some((drive, free, total)) => {
                    let drive = drive.trim_end_matches(':');
                    tr!("диск {drive}: свободно {} из {}", "drive {drive}: {} free of {}", gb(free as i64), gb(total as i64))
                }
                None => t("Свободное место: не удалось узнать", "Free space: unknown").into(),
            };
            self.disk = Some((library, Instant::now(), text));
        }
        if self.index_note.as_ref().is_some_and(|n| n.1.elapsed() > Duration::from_secs(10)) {
            self.index_note = None;
        }
        let mut renew = false;
        let status = match self.tab {
            Tab::Sort => None,
            Tab::Search => Some(self.search.list.status_line()),
            Tab::Favorites => Some(self.fav_list.status_line()),
        };
        // сведения о библиотеке видны всегда, справа внизу
        let disk = self.disk.as_ref().map_or(String::new(), |d| d.2.clone());
        let library_text = match self.stats.filter(|_| self.opened.is_dir()) {
            Some((n, size)) => {
                let size = size.map_or(String::new(), |s| tr!(", занимает {}", ", {}", gb(s)));
                tr!("Библиотека: {} книг{size}  ·  {disk}", "Library: {} books{size}  ·  {disk}", spaced(n))
            }
            None => disk,
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(status.as_deref().unwrap_or("")).weak());
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| { match (self.indexing, &self.index_note) {
                (Some((done, total)), _) if total > 0 => {
                    self.look.bar(ui, done as f32 / total as f32, Some(140.0));
                    ui.label(tr!("Обновляю индекс для поиска: {done} из {total}", "Updating the search index: {done} of {total}"));
                }
                (Some(_), _) => {
                    ui.spinner();
                    ui.label(if self.checking { t("Проверяю библиотеку…", "Checking the library…") } else { t("Открываю индекс…", "Opening the index…") });
                }
                (None, Some((note, _))) => {
                    ui.label(note);
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
                _ if self.sort.running() || !self.opened.is_dir() => {}
                _ => {
                    let button = ui.small_button(t("Обновить индекс", "Update index"));
                    renew = button.on_hover_text(self.renew_hint()).clicked();
                    if self.alarm.is_some() {
                        let red = if ui.visuals().dark_mode { egui::Color32::from_rgb(0xff, 0x6b, 0x5e) } else { egui::Color32::from_rgb(0xd0, 0x2b, 0x1f) };
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.look.alarm(ui, red).on_hover_text(self.renew_hint());
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_space(6.0);
                    }
                }
            }
            if !library_text.is_empty() {
                let library = self.sort.library_path();
                if library.is_dir() {
                    if folder_link(ui, &library_text).clicked() {
                        open_path(&library);
                    }
                } else {
                    ui.label(RichText::new(library_text).weak());
                }
            }
            });
        });
        if renew {
            self.open_library(self.opened.clone(), true);
        }
    }

    fn search_tab(&mut self, ui: &mut egui::Ui) {
        let mut changed = self.search.side_panel(ui, self.look);
        let mut action = self.search.list.annotation(ui, self.look, &self.favs);
        egui::CentralPanel::default().show(ui, |ui| {
            changed |= self.search.top(ui, self.look);
            ui.add_space(4.0);
            action = self.search.list.table(ui, self.look, &self.favs).or(action);
        });
        if changed {
            self.asked.clear(); // дальше ищет человек
            self.search.list.find = None;
            self.send(Ask::Find(self.search.filter.clone()));
        }
        if std::mem::take(&mut self.search.sift) {
            let (dialog, ask) = sift::Sift::new(self.search.filter.section.as_deref().unwrap_or(fb2sorter::genres::OTHER_GENRE));
            self.sift = Some(dialog);
            self.send(ask);
        }
        if let Some(a) = action {
            self.act(a, self.search.list.current().cloned());
        }
    }

    fn favorites_tab(&mut self, ui: &mut egui::Ui) {
        let mut action = self.fav_list.annotation(ui, self.look, &self.favs);
        egui::CentralPanel::default().show(ui, |ui| {
            action = self.fav_list.table(ui, self.look, &self.favs).or(action);
        });
        if let Some(a) = action {
            self.act(a, self.fav_list.current().cloned());
        }
    }

    fn sift_dialog(&mut self, ctx: &egui::Context) {
        let blocked = if self.sort.running() {
            Some(t("Идёт сортировка. Перенести книги можно будет, когда она закончится.", "Sorting is running. You can move the books when it finishes."))
        } else if self.indexing.is_some() {
            Some(t("Обновляется индекс, подождите немного.", "The index is being updated, please wait."))
        } else {
            None
        };
        match self.sift.as_mut().and_then(|s| s.ui(ctx, self.look, blocked)) {
            Some(sift::Act::Ask(ask)) => {
                if matches!(ask, Ask::CarryAdult { .. }) {
                    self.sort.allow(adult::SECTION, &mut self.set);
                }
                self.send(ask);
            }
            Some(sift::Act::OpenBook(path)) => open_path(&self.opened.join(path)),
            Some(sift::Act::OpenList(list)) => open_path(&list),
            Some(sift::Act::Close) => {
                if let Some(s) = self.sift.take() {
                    s.halt();
                }
            }
            None => {}
        }
    }

    /// Книги библиотеки сейчас переписываются или переезжают.
    fn changing(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| e.busy) || self.sift.as_ref().is_some_and(|s| s.moving())
    }

    fn edit_dialog(&mut self, ctx: &egui::Context) {
        // пока меняется вся библиотека, по одной книге её не трогаем
        let blocked = if self.sort.running() {
            Some(t("Идёт сортировка. Исправить книгу можно будет, когда она закончится.", "Sorting is running. You can edit the book when it finishes."))
        } else if self.indexing.is_some() {
            Some(t("Обновляется индекс, подождите немного.", "The index is being updated, please wait."))
        } else {
            None
        };
        match self.edit.as_mut().and_then(|e| e.ui(ctx, self.look, blocked)) {
            Some(Ok(ask)) => {
                if let Ask::Edit(_, fb2sorter::edit::Change { section: Some(s), .. }) = &ask {
                    self.sort.allow(s, &mut self.set);
                }
                self.send(ask);
            }
            Some(Err(())) => self.edit = None,
            None => {}
        }
    }

    /// Закрытие окна: если книги ещё раскладываются, сначала спросить и дождаться остановки.
    fn closing(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.sort.running() && self.quitting.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ask_quit = true;
        }
        // книги, которые исправляются прямо сейчас, тоже дописываются до конца
        let busy = self.changing();
        if busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_later = true;
            if let Some(s) = &self.sift {
                s.halt();
            }
        }
        if self.close_later && !busy {
            self.close_later = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.ask_quit {
            let text = t("Сортировка ещё идёт. Остановить и выйти?", "Sorting is still running. Stop it and exit?");
            match sort_tab::modal(ctx, self.look, t("Сортировщик", "The Sorter"), text, t("Остановить и выйти", "Stop and exit"), Some(t("Продолжить", "Continue"))) {
                Some(true) => {
                    self.ask_quit = false;
                    self.sort.stop();
                    self.quitting = Some(Instant::now());
                }
                Some(false) => self.ask_quit = false,
                None => {}
            }
        }
        // книга, которую кладут прямо сейчас, успевает лечь целиком
        if self.quitting.is_some_and(|t| !self.sort.running() || t.elapsed() > Duration::from_secs(15)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Меню в верхней строке экрана Mac. Те же пункты, что в «Виде» и «Справке» окна на Windows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Window {
    fn menu_bar(&self) -> menu_bar::Bar {
        use menu_bar::Entry as E;
        let app = vec![
            E::action("about", t("О программе", "About Sorter")),
            E::Separator,
            E::Standard("hide"),
            E::Standard("hide_others"),
            E::Standard("show_all"),
            E::Separator,
            E::action("quit", t("Завершить «Сортировщик»", "Quit Sorter")).key("CmdOrCtrl+Q"),
        ];
        let go = vec![
            E::check("tab:sort", t("Сортировка", "Sorting"), self.tab == Tab::Sort).key("CmdOrCtrl+1"),
            E::check("tab:search", t("Поиск", "Search"), self.tab == Tab::Search).key("CmdOrCtrl+2"),
            E::check("tab:favorites", t("Избранное", "Favorites"), self.tab == Tab::Favorites).key("CmdOrCtrl+3"),
        ];
        let mut view: Vec<E> = LOOKS.iter().map(|(l, key, ru, en)| E::check(format!("look:{key}"), t(ru, en), self.look == *l)).collect();
        view.push(E::action("colors", t("Свои цвета…", "Custom colors…")));
        if self.look.is_modern() {
            let accents = look::ACCENTS.iter().map(|a| E::check(format!("accent:{}", a.key), t(a.ru, a.en), a.key == look::accent().key)).collect();
            view.push(E::Sub { text: t("Цвет кнопок", "Button color").into(), entries: accents });
        }
        view.extend([
            E::Separator,
            E::action("font:+", t("Крупнее шрифт", "Larger font")),
            E::action("font:-", t("Мельче шрифт", "Smaller font")),
            E::action("font:0", t("Обычный размер", "Default size")),
            E::Separator,
            E::check("sift_mode", t("Режим разбора", "Sorting-out mode"), self.search.sift_mode),
        ]);
        if self.search.sift_mode {
            let free = self.free();
            view.extend([
                E::check("hide18", t("Скрыть 18+", "Hide 18+"), adult::hidden()),
                E::action("collect18", t("Собрать 18+…", "Collect 18+…")).enabled(free),
                E::action("dupes", t("Убрать повторы…", "Remove duplicates…")).enabled(free),
            ]);
        }
        view.extend([E::Separator, E::action("backup", t("Вторая папка для копий…", "Second folder for backups…"))]);
        let backup = self.set.get("backup_dir").unwrap_or("");
        let n = backup.chars().count();
        let backup = if n > 40 { format!("…{}", backup.chars().skip(n - 40).collect::<String>()) } else { backup.to_string() };
        if !backup.is_empty() {
            view.push(E::action("backup:off", tr!("Не делать копий в {backup}", "Stop making backups in {backup}")));
        }
        view.push(E::Separator);
        let languages = [(false, "Русский", "lang:ru"), (true, "English", "lang:en")].map(|(on, name, id)| E::check(id, name, english() == on));
        view.push(E::Sub { text: "Язык / Language".into(), entries: languages.into() });
        let engines = web::ENGINES
            .iter()
            .map(|(name, key, _)| E::check(format!("web:{key}"), if *key == "yandex" { t("Яндекс", "Yandex") } else { name }, web::chosen() == *key))
            .collect();
        view.push(E::Sub { text: t("Поиск в интернете", "Web search").into(), entries: engines });
        let window = vec![E::Standard("minimize"), E::Standard("zoom"), E::Separator, E::Standard("fullscreen")];
        let help = vec![E::action("help", t("Справка «Сортировщика»", "Sorter Help")), E::action("about", t("О программе", "About Sorter"))];
        vec![
            (t("Сортировщик", "Sorter").into(), app),
            (t("Переход", "Go").into(), go),
            (t("Вид", "View").into(), view),
            (t("Окно", "Window").into(), window),
            (t("Справка", "Help").into(), help),
        ]
    }

    /// Выбран пункт меню в верхней строке экрана.
    fn menu_action(&mut self, ctx: &egui::Context, id: &str) {
        let (what, arg) = id.split_once(':').unwrap_or((id, ""));
        match what {
            "about" => self.help.show_topic(ctx, t("О программе", "About")),
            "help" => self.show_help(ctx),
            "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            "tab" => self.switch_tab(match arg {
                "sort" => Tab::Sort,
                "favorites" => Tab::Favorites,
                _ => Tab::Search,
            }),
            "look" => {
                if let Some((l, ..)) = LOOKS.iter().find(|l| l.1 == arg) {
                    self.set_look(ctx, *l);
                }
            }
            "colors" => self.colors = Some(Colors::new(&self.set)),
            "accent" => self.set_accent(ctx, arg),
            "font" => {
                let now = look::font_step(&self.set);
                self.set_font(ctx, match arg { "+" => now + 1, "-" => now - 1, _ => 0 });
            }
            "sift_mode" => self.set_sift_mode(!self.search.sift_mode),
            "hide18" => self.hide_adult(!adult::hidden()),
            "collect18" if self.free() => self.start_sift(sift::Sift::new_adult()),
            "dupes" if self.free() => self.start_sift(sift::Sift::new_dupes()),
            "backup" if arg == "off" => self.set_backup(String::new()),
            "backup" => self.pick_backup(),
            "lang" => {
                let on = arg == "en";
                if english() != on {
                    self.set.save(&[("language", arg.into())]);
                    self.set_language(ctx, on);
                }
            }
            "web" => {
                if let Some((_, key, _)) = web::ENGINES.iter().find(|e| e.1 == arg) {
                    web::choose(key);
                    self.set.save(&[("search_engine", key.to_string())]);
                }
            }
            _ => {}
        }
    }
}

impl eframe::App for Window {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        self.shot_click(input);
    }

    /// Просьбы из читалки приходят и к свёрнутому окну.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(author) = self.letters.as_ref().and_then(|l| l.last()) {
            self.show_author(&author);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// Запоминает место окна и открытую вкладку.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.shot.is_some() {
            return; // окно открывала проверка
        }
        let tab = match self.tab {
            Tab::Sort => "sort",
            Tab::Search => "search",
            Tab::Favorites => "favorites",
        };
        self.set.save(&[("open_tab", tab.into()), ("side_panel", (self.search.side_open as u8).to_string())]);
        self.place.save(&mut self.set);
    }

    /// Фон под панелями: при масштабе экрана 125% между ними бывает щель в одну точку.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(cols) = list::columns_to_save() {
            self.set.save(&[("columns", cols)]);
        }
        self.receive();
        let ctx = ui.ctx().clone();
        #[cfg(target_os = "macos")]
        for id in self.mac_menu.update(&ctx, self.menu_bar()) {
            self.menu_action(&ctx, &id);
        }
        self.place.watch(&ctx);
        self.hot_keys(&ctx);
        if let Some(library) = self.sort.tick(&ctx, self.indexing.is_some() || self.changing()) {
            self.disk = None;
            self.open_library(library, false); // новые книги сразу видны в поиске
        }
        // на «Сортировке» знакомую библиотеку тоже открываем сразу, чтобы внизу были её сведения;
        // пока путь только набирают, индекса там нет и ничего не открывается
        let library = self.sort.library_path();
        let known = library.join(fb2sorter::index::INDEX_NAME).is_file() && !self.sort.running();
        if (self.tab != Tab::Sort || known) && self.opened != library {
            self.open_library(library, false);
        }
        let side = if self.look.is_modern() { self.look.palette().side } else { "" };
        let mut top = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin { left: 10, right: 12, top: 0, bottom: 0 });
        if let Ok(c) = egui::Color32::from_hex(side) {
            top = top.fill(c);
        }
        Panel::top("tabs").frame(top).show(ui, |ui| self.tabs(ui));
        let mut bottom = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(12, 4));
        if let Ok(c) = egui::Color32::from_hex(side) {
            bottom = bottom.fill(c);
        }
        Panel::bottom("foot").frame(bottom).show(ui, |ui| self.foot(ui));
        match self.tab {
            Tab::Sort => {
                egui::CentralPanel::default().show(ui, |ui| self.sort.ui(ui, self.look, &mut self.set));
            }
            Tab::Search => self.search_tab(ui),
            Tab::Favorites => self.favorites_tab(ui),
        }
        self.sort.dialogs(&ctx, self.look, &mut self.set);
        if let Some(answer) = self.colors.as_mut().and_then(|c| c.ui(&ctx, self.look)) {
            if let (Some(c), true) = (self.colors.take(), answer) {
                c.save(&mut self.set);
                self.set_look(&ctx, Look::Usual);
            }
        }
        self.edit_dialog(&ctx);
        self.sift_dialog(&ctx);
        self.help.ui(&ctx, self.look);
        if self.menu_shot {
            egui::Window::new("menu").show(&ctx, |ui| self.view_menu(ui));
        }
        self.closing(&ctx);
        self.take_shot(&ctx);
    }
}

/// Число с пробелами между тысячами: 518 217, по-английски 518,217.
fn spaced(n: usize) -> String {
    let digits = n.to_string();
    let sep = if english() { ',' } else { '\u{a0}' };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// Байты в «12,3 ГБ» / «850 МБ», по-английски «12.3 GB».
fn gb(n: i64) -> String {
    let n = n as f64 / 1048576.0;
    if n >= 1024.0 {
        let n = format!("{:.1}", n / 1024.0);
        return if english() { n + " GB" } else { n.replace('.', ",") + " ГБ" };
    }
    tr!("{n:.0} МБ", "{n:.0} MB")
}

#[cfg(windows)]
fn explorer(arg: String) {
    let _ = Command::new("explorer").raw_arg(arg).spawn();
}

/// Открывает книгу, отчёт или папку той программой, которую выбрали в системе.
#[cfg(windows)]
fn open_path(path: &Path) {
    explorer(format!("\"{}\"", settings::plain(path)));
}

#[cfg(windows)]
fn show_in_folder(path: &Path) {
    explorer(format!("/select,\"{}\"", settings::plain(path)));
}

#[cfg(not(windows))]
fn open_path(path: &Path) {
    let _ = Command::new("open").arg(path).spawn();
}

/// На Mac: окно Finder с выделенным файлом.
#[cfg(not(windows))]
fn show_in_folder(path: &Path) {
    let _ = Command::new("open").arg("-R").arg(path).spawn();
}

/// Сведения о библиотеке: под мышкой строка светлеет, а щелчок показывает папку.
fn folder_link(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let galley = egui::WidgetText::from(RichText::new(text)).into_galley(ui, None, f32::INFINITY, egui::TextStyle::Body);
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    let color = if response.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
    ui.painter().galley_with_override_text_color(rect.min, galley, color);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, color));
    }
    let hint = if cfg!(windows) { t("Показать папку библиотеки в Проводнике", "Show the library folder in Explorer") } else { t("Показать папку библиотеки в Finder", "Show the library folder in Finder") };
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint)
}

/// Значок окна: самая большая картинка из icon.ico.
fn icon() -> egui::IconData {
    let ico = include_bytes!("../../../icon.ico");
    let start = ico.windows(4).rposition(|w| w == b"\x89PNG").unwrap_or(0);
    eframe::icon_data::from_png_bytes(&ico[start..]).unwrap_or_default()
}

fn title() -> &'static str {
    t("Сортировщик fb2", "The Sorter")
}

fn main() -> eframe::Result {
    let author = reader::asked();
    if author.as_deref().is_some_and(reader::deliver) {
        return Ok(()); // автора показало уже открытое окно
    }
    let mut set = Settings::load();
    lang::set_english(set.english());
    let options = eframe::NativeOptions { viewport: place::restore(&set).with_icon(icon()), ..Default::default() };
    eframe::run_native(
        title(),
        options,
        Box::new(|cc| {
            let mut w = Window::new(&cc.egui_ctx, set);
            w.prepare_shot(&cc.egui_ctx);
            if let Some(a) = &author {
                w.show_author(a);
            }
            if w.shot.is_none() {
                reader::leave_address();
                w.letters = reader::Letters::listen(cc.egui_ctx.clone());
            }
            Ok(Box::new(w))
        }),
    )
}
