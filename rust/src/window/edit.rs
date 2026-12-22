//! Окошко «Исправить книгу»: автор, название, серия, год, жанр и аннотация.

use crate::field;
use crate::look::Look;
use crate::worker::Ask;
use eframe::egui::{self, Align, ComboBox, Label, RichText, ScrollArea};
use fb2sorter::edit::{self, tidy, tidy_lines, Change};
use fb2sorter::genres::{self, shown};
use fb2sorter::index::Entry;
use fb2sorter::lang::{english, t};
use fb2sorter::tr;
use std::collections::HashSet;
use std::path::Path;

/// Что видно в окошке. Пусто — у выбранных книг это разное или не указано.
#[derive(Clone, Default)]
struct Fields {
    author: String,
    title: String,
    series: String,
    num: String,
    year: String,
    section: String,
    annotation: String,
}

pub struct EditBook {
    paths: Vec<String>,
    undo: Vec<String>, // какие из них уже исправляли, их можно вернуть
    title: String,
    now: Fields,
    was: Fields,
    pub new_genre: Option<String>, // название нового жанра, пока его вводят
    focus: bool,
    pub busy: bool, // ждём ответа, книги сейчас переписываются
    pub progress: (usize, usize),
    finished: bool,
    error: String,
}

const WIDTH: f32 = 380.0; // ширина длинных полей
const MANY: usize = 1000; // сколько книг можно исправить за один раз

impl EditBook {
    pub fn new(books: &[Entry], edited: &HashSet<String>, library: &Path) -> Self {
        // у нескольких книг показываем только то, что у всех одинаково
        let same = |get: fn(&Entry) -> &String| {
            let first = books.first().map(get).cloned().unwrap_or_default();
            if books.iter().all(|b| *get(b) == first) { first } else { String::new() }
        };
        let mut was =
            Fields { author: same(|b| &b.author), series: same(|b| &b.series), year: same(|b| &b.year), section: same(|b| &b.section), ..Default::default() };
        if let [b] = books {
            // в списке аннотация хранится одной строкой, абзацы берём из самой книги
            was.annotation = edit::annotation(&library.join(&b.path)).unwrap_or_else(|_| b.annotation.clone());
            (was.title, was.num) = (b.title.clone(), b.num.clone()); // у каждой книги свои, сразу всем их не меняем
        }
        EditBook {
            paths: books.iter().map(|b| b.path.clone()).collect(),
            undo: books.iter().filter(|b| edited.contains(&b.path)).map(|b| b.path.clone()).collect(),
            title: match books {
                [b] => format!("{} — {}", b.author, b.title),
                _ => tr!("Выбрано книг: {}. Изменится только то, что вы здесь поменяете.", "Books selected: {}. Only what you change here will change.", books.len()),
            },
            now: was.clone(),
            was,
            new_genre: None,
            focus: true,
            busy: false,
            progress: (0, 0),
            finished: false,
            error: String::new(),
        }
    }

    /// Часть книг исправить не удалось: показать почему. Повторить можно, открыв карточку заново.
    pub fn finish(&mut self, done: usize, failed: &[String]) {
        (self.busy, self.finished) = (false, true);
        let first: Vec<&str> = failed.iter().take(3).map(|s| s.as_str()).collect();
        self.error = tr!("Исправлено: {done}, не удалось: {}.\n{}", "Edited: {done}, failed: {}.\n{}", failed.len(), first.join("\n"));
    }

    fn change(&self) -> Change {
        let (now, was) = (&self.now, &self.was);
        let new = |now: &String, was: &String| (tidy(now) != tidy(was)).then(|| tidy(now));
        let section = match &self.new_genre {
            Some(n) => Some(n.split_whitespace().collect::<Vec<_>>().join(" ")),
            None => new(&now.section, &was.section),
        };
        let series = new(&now.series, &was.series);
        Change {
            author: new(&now.author, &was.author),
            title: new(&now.title, &was.title),
            num: if series.as_deref() == Some("") { None } else { new(&now.num, &was.num) },
            series,
            year: new(&now.year, &was.year),
            annotation: Some(tidy_lines(&now.annotation)).filter(|a| *a != tidy_lines(&was.annotation)),
            section,
        }
    }

    /// Ok(что сделать) или Err(()) — закрыть окошко. blocked — почему сейчас исправлять нельзя.
    pub fn ui(&mut self, ctx: &egui::Context, look: Look, blocked: Option<&str>) -> Option<Result<Ask, ()>> {
        let mut answer = None;
        let mut writing = false; // в аннотации Enter начинает новый абзац
        let shown_at = egui::Modal::new(egui::Id::unique("edit")).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.heading(if self.paths.len() == 1 { t("Исправить книгу", "Edit book") } else { t("Исправить книги", "Edit books") });
            ui.add_space(4.0);
            ui.add(Label::new(&self.title).wrap());
            ui.add_space(10.0);
            egui::Grid::new("edit").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                let one = self.paths.len() == 1;
                let hint = if one { "" } else { t("не менять", "leave as is") };
                ui.label(t("Автор:", "Author:"));
                let first = field::line(ui, &mut self.now.author, "author", hint, WIDTH, 300);
                let first = first.on_hover_text(t("Сначала фамилия, потом имя. Несколько авторов пишите через точку с запятой", "Last name first, then the first name. Separate several authors with a semicolon"));
                if self.new_genre.is_none() && std::mem::take(&mut self.focus) {
                    first.request_focus();
                }
                ui.end_row();
                if one {
                    ui.label(t("Название:", "Title:"));
                    field::line(ui, &mut self.now.title, "title", hint, WIDTH, 300);
                    ui.end_row();
                }
                ui.label(t("Серия:", "Series:"));
                ui.horizontal(|ui| {
                    if !one {
                        field::line(ui, &mut self.now.series, "series", hint, WIDTH, 200);
                        return;
                    }
                    field::line(ui, &mut self.now.series, "series", hint, WIDTH - 100.0, 200);
                    ui.label("№");
                    field::line(ui, &mut self.now.num, "num", hint, 60.0, 6).on_hover_text(t("Номер книги в серии", "Number of the book in the series"));
                    self.now.num.retain(|c| c.is_ascii_digit());
                });
                ui.end_row();
                ui.label(t("Год:", "Year:"));
                field::line(ui, &mut self.now.year, "year", hint, 110.0, 4);
                self.now.year.retain(|c| c.is_ascii_digit());
                ui.end_row();
                ui.label(t("Жанр:", "Genre:"));
                self.genres(ui);
                ui.end_row();
                if one {
                    ui.label(t("Аннотация:", "Annotation:"));
                    let height = (ctx.content_rect().height() - 520.0).clamp(60.0, 220.0);
                    ScrollArea::vertical().id_salt("annotation").max_height(height).min_scrolled_height(height).show(ui, |ui| {
                        writing = field::area(ui, &mut self.now.annotation, "annotation", WIDTH, 3, 20_000).has_focus();
                    });
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            let change = self.change();
            let bad_year = change.year.as_ref().is_some_and(|y| y.len() != 4);
            let empty = |s: &Option<String>| s.as_ref().is_some_and(|s| s.trim_matches([' ', ';']).is_empty());
            let no_author = empty(&change.author) || empty(&change.title);
            let no_series = change.num.as_ref().is_some_and(|n| !n.is_empty()) && self.now.series.trim().is_empty();
            let no_name = change.section.as_ref().is_some_and(|s| s.is_empty());
            let many = self.paths.len() > MANY;
            let note = match blocked {
                Some(b) => b,
                None if many => t("За один раз можно исправить не больше 1000 книг.", "No more than 1000 books can be edited at once."),
                None if no_author => t("Автор и название не могут быть пустыми.", "The author and title cannot be empty."),
                None if no_series => t("Чтобы указать номер, впишите и название серии.", "To set the number, type the series name too."),
                None if bad_year => t("Год нужно записать четырьмя цифрами.", "The year must be four digits."),
                None => t(
                    "Исправления впишутся в книгу в библиотеке, а файл при необходимости сменит имя и папку.",
                    "The changes are written into the book in the library, and the file gets a new name and folder if needed.",
                ),
            };
            ui.add(Label::new(RichText::new(note).weak()).wrap());
            if !self.error.is_empty() {
                ui.add_space(4.0);
                ui.add(Label::new(RichText::new(&self.error).color(ui.visuals().error_fg_color)).wrap());
            }
            ui.add_space(12.0);
            let free = blocked.is_none() && !self.busy && !self.finished && !many;
            ui.horizontal(|ui| {
                if !self.undo.is_empty() {
                    let back = ui.add_enabled(free, egui::Button::new(t("Вернуть как было", "Restore original")));
                    if back.on_hover_text(t("Книга станет такой, какой была до ваших исправлений", "The book becomes what it was before your edits")).clicked() {
                        answer = Some(Ok(Ask::Undo(self.undo.clone())));
                    }
                }
                let found = ui.add_enabled(!self.now.title.trim().is_empty(), egui::Button::new(t("Найти в интернете", "Search the web")));
                if found.on_hover_text(t("Откроется браузер, в поиске будут автор и название. Нужное можно скопировать и вставить сюда", "Your browser opens with the author and title in the search. Copy what you need and paste it here")).clicked() {
                    crate::web::search(&self.now.author, &self.now.title);
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!self.busy, egui::Button::new(if self.finished { t("Закрыть", "Close") } else { t("Отмена", "Cancel") })).clicked() {
                        answer = Some(Err(()));
                    }
                    let ready = free && !bad_year && !no_name && !no_author && !no_series && change != Change::default();
                    let save = ui.add_enabled(ready, look.main_button(t("Сохранить", "Save")));
                    if save.clicked() || (ready && !writing && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        answer = Some(Ok(Ask::Edit(self.paths.clone(), change)));
                    }
                    if self.busy {
                        ui.spinner();
                        if self.progress.1 > 1 {
                            ui.label(tr!("{} из {}", "{} of {}", self.progress.0, self.progress.1));
                        }
                    }
                });
            });
        });
        // название нового жанра проверяем сразу, чтобы не начинать зря
        if let Some(Ok(Ask::Edit(_, Change { section: Some(s), .. }))) = &mut answer {
            match genres::find_or_new(s) {
                Ok(name) => *s = name.to_string(),
                Err(e) => {
                    self.error = tr!("Жанр «{s}»: {e}", "Genre “{s}”: {e}");
                    return None;
                }
            }
        }
        if matches!(answer, Some(Ok(_))) {
            self.busy = true;
            self.error.clear();
        }
        answer.or((shown_at.should_close() && !self.busy).then_some(Err(())))
    }

    fn genres(&mut self, ui: &mut egui::Ui) {
        if let Some(name) = &mut self.new_genre {
            let mut back = false;
            ui.horizontal(|ui| {
                let hint = t("Название, например Спорт", "Name, for example Sports");
                let field = field::line(ui, name, "genre", hint, 280.0, 40);
                if std::mem::take(&mut self.focus) {
                    field.request_focus();
                }
                back = ui.button("✖").on_hover_text(t("Выбрать из готовых", "Choose from the list")).clicked();
            });
            if back {
                self.new_genre = None;
            }
            return;
        }
        let mut all = genres::all();
        if english() {
            all.sort_by_key(|s| shown(s));
        }
        if !all.contains(&self.was.section.as_str()) {
            all.insert(0, self.was.section.as_str()); // «Без жанра», «Проверить» и другие: можно оставить как есть
        }
        let name = |s: &str| if s.is_empty() { t("не менять", "leave as is").to_string() } else { shown(s).to_string() };
        let mut picked = None;
        let mut new = false;
        ComboBox::from_id_salt("genre").selected_text(name(&self.now.section)).width(320.0).height(420.0).show_ui(ui, |ui| {
            new = ui.selectable_label(false, t("+ Новый жанр…", "+ New genre…")).clicked();
            ui.separator();
            for s in &all {
                if ui.selectable_label(self.now.section == *s, name(s)).clicked() {
                    picked = Some(s.to_string());
                }
            }
        });
        if let Some(s) = picked {
            self.now.section = s;
        }
        if new {
            (self.new_genre, self.focus) = (Some(String::new()), true);
        }
    }
}
