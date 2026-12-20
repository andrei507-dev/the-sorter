//! Окошко «Исправить книгу»: год и жанр.

use crate::look::Look;
use crate::worker::Ask;
use eframe::egui::{self, Align, ComboBox, Label, RichText, TextEdit};
use fb2sorter::edit::Change;
use fb2sorter::genres::{self, shown};
use fb2sorter::index::Entry;
use fb2sorter::lang::{english, t};
use fb2sorter::tr;
use std::collections::HashSet;

pub struct EditBook {
    paths: Vec<String>,
    undo: Vec<String>, // какие из них уже исправляли, их можно вернуть
    title: String,
    year: String,
    section: String,               // пусто — у выбранных книг жанры разные
    pub new_genre: Option<String>, // название нового жанра, пока его вводят
    was: (String, String),
    focus: bool,
    pub busy: bool, // ждём ответа, книги сейчас переписываются
    pub progress: (usize, usize),
    finished: bool,
    error: String,
}

const MANY: usize = 1000; // сколько книг можно исправить за один раз

impl EditBook {
    pub fn new(books: &[Entry], edited: &HashSet<String>) -> Self {
        // у нескольких книг показываем только то, что у всех одинаково
        let same = |get: fn(&Entry) -> &String| {
            let first = books.first().map(get).cloned().unwrap_or_default();
            if books.iter().all(|b| *get(b) == first) { first } else { String::new() }
        };
        let (year, section) = (same(|b| &b.year), same(|b| &b.section));
        EditBook {
            paths: books.iter().map(|b| b.path.clone()).collect(),
            undo: books.iter().filter(|b| edited.contains(&b.path)).map(|b| b.path.clone()).collect(),
            title: match books {
                [b] => format!("{} — {}", b.author, b.title),
                _ => tr!("Выбрано книг: {}. Изменится только то, что вы здесь поменяете.", "Books selected: {}. Only what you change here will change.", books.len()),
            },
            was: (year.clone(), section.clone()),
            year,
            section,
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
        let new = |now: &String, was: &String| (now != was).then(|| now.clone());
        let section = match &self.new_genre {
            Some(n) => Some(n.split_whitespace().collect::<Vec<_>>().join(" ")),
            None => new(&self.section, &self.was.1),
        };
        Change { year: new(&self.year, &self.was.0), section }
    }

    /// Ok(что сделать) или Err(()) — закрыть окошко. blocked — почему сейчас исправлять нельзя.
    pub fn ui(&mut self, ctx: &egui::Context, look: Look, blocked: Option<&str>) -> Option<Result<Ask, ()>> {
        let mut answer = None;
        let shown_at = egui::Modal::new(egui::Id::unique("edit")).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.heading(if self.paths.len() == 1 { t("Исправить книгу", "Edit book") } else { t("Исправить книги", "Edit books") });
            ui.add_space(4.0);
            ui.add(Label::new(&self.title).wrap());
            ui.add_space(10.0);
            egui::Grid::new("edit").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label(t("Год:", "Year:"));
                let field = ui.add(TextEdit::singleline(&mut self.year).hint_text(if self.paths.len() > 1 { t("не менять", "leave as is") } else { "" }).char_limit(4).desired_width(110.0));
                self.year.retain(|c| c.is_ascii_digit());
                if self.new_genre.is_none() && std::mem::take(&mut self.focus) {
                    field.request_focus();
                }
                ui.end_row();
                ui.label(t("Жанр:", "Genre:"));
                self.genres(ui);
                ui.end_row();
            });
            ui.add_space(10.0);
            let change = self.change();
            let bad_year = change.year.as_ref().is_some_and(|y| y.len() != 4);
            let no_name = change.section.as_ref().is_some_and(|s| s.is_empty());
            let many = self.paths.len() > MANY;
            let note = match blocked {
                Some(b) => b,
                None if many => t("За один раз можно исправить не больше 1000 книг.", "No more than 1000 books can be edited at once."),
                None if bad_year => t("Год нужно записать четырьмя цифрами.", "The year must be four digits."),
                None => t(
                    "Год и жанр впишутся в книгу в библиотеке, а файл при необходимости сменит имя и папку. Исходники не меняются.",
                    "The year and genre are written into the book in the library, and the file gets a new name and folder if needed. The originals are not changed.",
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
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!self.busy, egui::Button::new(if self.finished { t("Закрыть", "Close") } else { t("Отмена", "Cancel") })).clicked() {
                        answer = Some(Err(()));
                    }
                    let ready = free && !bad_year && !no_name && change != Change::default();
                    let save = ui.add_enabled(ready, look.main_button(t("Сохранить", "Save")));
                    if save.clicked() || (ready && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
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
                let field = ui.add(TextEdit::singleline(name).hint_text(hint).char_limit(40).desired_width(280.0));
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
        if !all.contains(&self.was.1.as_str()) {
            all.insert(0, self.was.1.as_str()); // «Без жанра», «Проверить» и другие: можно оставить как есть
        }
        let name = |s: &str| if s.is_empty() { t("не менять", "leave as is").to_string() } else { shown(s).to_string() };
        let mut picked = None;
        let mut new = false;
        ComboBox::from_id_salt("genre").selected_text(name(&self.section)).width(320.0).height(420.0).show_ui(ui, |ui| {
            new = ui.selectable_label(false, t("+ Новый жанр…", "+ New genre…")).clicked();
            ui.separator();
            for s in &all {
                if ui.selectable_label(self.section == *s, name(s)).clicked() {
                    picked = Some(s.to_string());
                }
            }
        });
        if let Some(s) = picked {
            self.section = s;
        }
        if new {
            (self.new_genre, self.focus) = (Some(String::new()), true);
        }
    }
}
