//! Окошко «Разобрать „Прочее“»: сначала показывает, сколько книг и куда переедет, потом переносит.

use crate::look::Look;
use crate::worker::Ask;
use eframe::egui::{self, Align, Label, RichText, ScrollArea};
use fb2sorter::genres::shown;
use fb2sorter::lang::t;
use fb2sorter::sift::{Done, Plan};
use fb2sorter::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

enum Step {
    Looking,
    Plan(Arc<Plan>),
    Moving,
    Done(Done),
    Failed(String),
}

pub struct Sift {
    step: Step,
    progress: (usize, usize),
    stop: Arc<AtomicBool>,
}

/// Что выбрали в окошке.
pub enum Act {
    Ask(Ask),
    OpenList(PathBuf),
    Close,
}

impl Sift {
    /// Окошко и вопрос потоку: посмотреть книги «Прочего».
    pub fn new() -> (Self, Ask) {
        let stop = Arc::new(AtomicBool::new(false));
        (Sift { step: Step::Looking, progress: (0, 0), stop: stop.clone() }, Ask::Sift(stop))
    }

    /// Книги сейчас переносятся.
    pub fn moving(&self) -> bool {
        matches!(self.step, Step::Moving)
    }

    /// Ждём ответа.
    pub fn working(&self) -> bool {
        matches!(self.step, Step::Looking | Step::Moving)
    }

    /// Начинает перенос, если уже известно, что куда.
    pub fn start(&mut self) -> Option<Ask> {
        let Step::Plan(plan) = &self.step else { return None };
        let plan = plan.clone();
        (self.step, self.progress) = (Step::Moving, (0, plan.moves.len()));
        Some(Ask::Carry(plan, self.stop.clone()))
    }

    /// Останавливает после текущей книги.
    pub fn halt(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn progress(&mut self, done: usize, total: usize) {
        self.progress = (done, total);
    }

    pub fn planned(&mut self, plan: Plan) {
        self.step = Step::Plan(Arc::new(plan));
    }

    pub fn done(&mut self, done: Done) {
        self.step = Step::Done(done);
    }

    pub fn failed(&mut self, e: String) {
        self.step = Step::Failed(e);
    }

    pub fn ui(&mut self, ctx: &egui::Context, look: Look, blocked: Option<&str>) -> Option<Act> {
        let mut act = None;
        let mut start = false;
        let shown_at = egui::Modal::new(egui::Id::unique("sift")).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.heading(t("Разобрать «Прочее»", "Sort out “Other”"));
            ui.add_space(8.0);
            let note = |ui: &mut egui::Ui, s: &str| ui.add(Label::new(RichText::new(s).weak()).wrap());
            match &self.step {
                Step::Looking | Step::Moving => {
                    let (done, total) = self.progress;
                    let text = match (self.moving(), self.stop.load(Ordering::Relaxed)) {
                        (true, true) => t("Останавливаю после текущей книги…", "Stopping after the current book…").to_string(),
                        (true, _) if total > 0 && done >= total => t("Обновляю списки серий…", "Updating the series lists…").to_string(),
                        (true, _) => tr!("Переношу книги: {done} из {total}", "Moving books: {done} of {total}"),
                        _ => tr!("Смотрю жанры книг: {done} из {total}", "Looking at the genres: {done} of {total}"),
                    };
                    ui.label(text);
                    ui.add_space(6.0);
                    look.bar(ui, if total > 0 { done as f32 / total as f32 } else { 0.0 }, None);
                }
                Step::Plan(plan) if plan.moves.is_empty() => {
                    ui.add(Label::new(t("Все книги здесь с такими жанрами, по которым раздел не понять. Переносить нечего.", "The genres of these books do not tell where they belong. There is nothing to move.")).wrap());
                }
                Step::Plan(plan) => {
                    ui.label(tr!("Переедут книг: {}", "Books to move: {}", plan.moves.len()));
                    ui.add_space(6.0);
                    ScrollArea::vertical().max_height((ctx.content_rect().height() - 320.0).max(120.0)).show(ui, |ui| {
                        egui::Grid::new("sift").num_columns(2).spacing([32.0, 4.0]).show(ui, |ui| {
                            for (s, n) in plan.sections() {
                                ui.label(shown(s));
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| ui.label(n.to_string()));
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    note(ui, &tr!("Останутся в «Прочем»: {}. Их жанр ничего не говорит о книге.", "Staying in “Other”: {}. Their genre says nothing about the book.", plan.left));
                    note(ui, t("Сами файлы не изменятся, только папка. «Избранное» останется. Список, что куда переехало, сохранится в папке библиотеки.", "The files themselves do not change, only the folder. Favorites are kept. A list of what went where is saved in the library folder."));
                    if let Some(b) = blocked {
                        ui.add_space(4.0);
                        ui.add(Label::new(b).wrap());
                    }
                }
                Step::Done(d) => {
                    ui.label(tr!("Готово. Перенесено книг: {}", "Done. Books moved: {}", d.moved));
                    if !d.failed.is_empty() {
                        ui.add_space(4.0);
                        let first: Vec<_> = d.failed.iter().take(3).map(|s| s.as_str()).collect();
                        let text = tr!("Не удалось перенести: {}. Эти книги остались на месте.\n{}", "Could not be moved: {}. These books stayed where they were.\n{}", d.failed.len(), first.join("\n"));
                        ui.add(Label::new(RichText::new(text).color(ui.visuals().error_fg_color)).wrap());
                    }
                }
                Step::Failed(e) => {
                    ui.add(Label::new(RichText::new(tr!("Ошибка: {e}", "Error: {e}")).color(ui.visuals().error_fg_color)).wrap());
                }
            }
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| match &self.step {
                Step::Moving => {
                    if ui.button(t("Остановить", "Stop")).clicked() {
                        self.halt();
                    }
                }
                Step::Plan(plan) if !plan.moves.is_empty() => {
                    if ui.button(t("Отмена", "Cancel")).clicked() {
                        act = Some(Act::Close);
                    }
                    if ui.add_enabled(blocked.is_none(), look.main_button(t("Перенести", "Move"))).clicked() {
                        start = true;
                    }
                }
                step => {
                    if ui.button(if matches!(step, Step::Looking) { t("Отмена", "Cancel") } else { t("Закрыть", "Close") }).clicked() {
                        act = Some(Act::Close);
                    }
                    if let Step::Done(Done { list: Some(list), .. }) = step {
                        if ui.button(t("Показать список", "Show the list")).clicked() {
                            act = Some(Act::OpenList(list.clone()));
                        }
                    }
                }
            });
        });
        if start {
            return self.start().map(Act::Ask);
        }
        if act.is_none() && !self.moving() && shown_at.should_close() {
            act = Some(Act::Close);
        }
        act
    }
}
