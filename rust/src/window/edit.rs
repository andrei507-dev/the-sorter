//! Окошко «Исправить книгу»: год и жанр.

use crate::look::Look;
use crate::worker::Ask;
use eframe::egui::{self, Align, ComboBox, Label, RichText, ScrollArea, TextEdit};
use fb2sorter::edit::Change;
use fb2sorter::genres::{self, shown};
use fb2sorter::index::Entry;
use fb2sorter::lang::{english, t};

pub struct EditBook {
    path: String,
    title: String,
    year: String,
    section: String,
    was: (String, String),
    edited: bool, // книгу уже исправляли, можно вернуть
    focus: bool,
    pub busy: bool, // ждём ответа, книга сейчас переписывается
    pub error: String,
}

impl EditBook {
    pub fn new(b: &Entry, edited: bool) -> Self {
        EditBook {
            path: b.path.clone(),
            title: format!("{} — {}", b.author, b.title),
            year: b.year.clone(),
            section: b.section.clone(),
            was: (b.year.clone(), b.section.clone()),
            edited,
            focus: true,
            busy: false,
            error: String::new(),
        }
    }

    fn change(&self) -> Change {
        let new = |now: &String, was: &String| (now != was).then(|| now.clone());
        Change { year: new(&self.year, &self.was.0), section: new(&self.section, &self.was.1) }
    }

    /// Ok(что сделать) или Err(()) — закрыть окошко. blocked — почему сейчас исправлять нельзя.
    pub fn ui(&mut self, ctx: &egui::Context, look: Look, blocked: Option<&str>) -> Option<Result<Ask, ()>> {
        let mut answer = None;
        let shown_at = egui::Modal::new(egui::Id::unique("edit")).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.heading(t("Исправить книгу", "Edit book"));
            ui.add_space(4.0);
            ui.add(Label::new(&self.title).wrap());
            ui.add_space(10.0);
            egui::Grid::new("edit").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label(t("Год:", "Year:"));
                let field = ui.add(TextEdit::singleline(&mut self.year).char_limit(4).desired_width(80.0));
                self.year.retain(|c| c.is_ascii_digit());
                if std::mem::take(&mut self.focus) {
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
            let note = match blocked {
                Some(b) => b,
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
            let free = blocked.is_none() && !self.busy;
            ui.horizontal(|ui| {
                if self.edited {
                    let back = ui.add_enabled(free, egui::Button::new(t("Вернуть как было", "Restore original")));
                    if back.on_hover_text(t("Книга станет такой, какой была до ваших исправлений", "The book becomes what it was before your edits")).clicked() {
                        answer = Some(Ok(Ask::Undo(self.path.clone())));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!self.busy, egui::Button::new(t("Отмена", "Cancel"))).clicked() {
                        answer = Some(Err(()));
                    }
                    let ready = free && !bad_year && change != Change::default();
                    let save = ui.add_enabled(ready, look.main_button(t("Сохранить", "Save")));
                    if save.clicked() || (ready && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        answer = Some(Ok(Ask::Edit(self.path.clone(), change)));
                    }
                    if self.busy {
                        ui.spinner();
                    }
                });
            });
        });
        if matches!(answer, Some(Ok(_))) {
            self.busy = true;
            self.error.clear();
        }
        answer.or((shown_at.should_close() && !self.busy).then_some(Err(())))
    }

    fn genres(&mut self, ui: &mut egui::Ui) {
        let mut all = genres::all();
        if english() {
            all.sort_by_key(|s| shown(s));
        }
        if !all.contains(&self.was.1.as_str()) {
            all.insert(0, self.was.1.as_str()); // «Без жанра», «Проверить» и другие: можно оставить как есть
        }
        let mut picked = None;
        ComboBox::from_id_salt("genre").selected_text(shown(&self.section)).width(320.0).height(420.0).show_ui(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                for s in &all {
                    if ui.selectable_label(self.section == *s, shown(s)).clicked() {
                        picked = Some(s.to_string());
                    }
                }
            });
        });
        if let Some(s) = picked {
            self.section = s;
        }
    }
}
