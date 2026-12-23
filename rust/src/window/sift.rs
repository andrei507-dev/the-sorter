//! Окошки «Разобрать» (раздел) и «Собрать 18+»: сначала показывают, какие книги переедут, потом переносят.

use crate::look::Look;
use crate::sort_tab::eta;
use crate::worker::Ask;
use eframe::egui::{self, Align, Label, RichText, ScrollArea};
use fb2sorter::adult::{self, Found, Sign};
use fb2sorter::dupes;
use fb2sorter::genres::shown;
use fb2sorter::lang::t;
use fb2sorter::sift::{Done, Plan};
use fb2sorter::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

enum Step {
    Looking,
    Plan(Arc<Plan>),
    Dupes(Arc<dupes::Plan>),
    Pick(Pick),
    Moving,
    Done(Done),
    Failed(String),
}

/// Найденные книги «18+» с галочками.
struct Pick {
    books: Vec<Found>,
    on: Vec<bool>,
    query: String,
    shown: Vec<usize>, // какие подходят под строку поиска
    stopped: bool,
}

impl Pick {
    fn filter(&mut self) {
        let words: Vec<String> = self.query.to_lowercase().split_whitespace().map(String::from).collect();
        let fits = |b: &Found| {
            let s = format!("{} {}", b.title, shown(&b.section)).to_lowercase();
            words.iter().all(|w| s.contains(w))
        };
        self.shown = (0..self.books.len()).filter(|i| fits(&self.books[*i])).collect();
    }

    fn count(&self) -> usize {
        self.on.iter().filter(|x| **x).count()
    }

    /// Список с галочками. Возвращает книгу, которую хотят посмотреть.
    fn ui(&mut self, ui: &mut egui::Ui, height: f32) -> Option<String> {
        ui.add(Label::new(tr!(
            "Найдено книг: {}. Сначала идут сомнительные: в них откровенного меньше всего. Снимите галочки с тех, что попали зря.",
            "Books found: {}. The doubtful ones come first: they have the least explicit text. Untick the ones that do not belong.",
            self.books.len()
        )).wrap());
        if self.stopped {
            ui.add(Label::new(RichText::new(t("Просмотрена не вся библиотека. Остальное можно собрать в другой раз.", "Not the whole library was checked. You can collect the rest another time.")).weak()).wrap());
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(t("Отметить", "Tick")).on_hover_text(t("Все книги, которые сейчас видны в списке", "All the books now shown in the list")).clicked() {
                self.shown.iter().for_each(|i| self.on[*i] = true);
            }
            if ui.button(t("Снять", "Untick")).on_hover_text(t("Со всех книг, которые сейчас видны в списке", "All the books now shown in the list")).clicked() {
                self.shown.iter().for_each(|i| self.on[*i] = false);
            }
            let hint = t("Найти в списке: автор, название или жанр", "Find in the list: author, title or genre");
            if crate::field::wide(ui, &mut self.query, "pick", hint, true).1 {
                self.filter();
            }
        });
        ui.add_space(6.0);
        let mut open = None;
        let row = ui.text_style_height(&egui::TextStyle::Body) + 2.0 * ui.spacing().button_padding.y;
        ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink(false).show_rows(ui, row, self.shown.len(), |ui, rows| {
            for i in rows {
                let n = self.shown[i];
                let b = &self.books[n];
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row), egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button(t("Открыть", "Open")).clicked() {
                        open = Some(b.path.clone());
                    }
                    let why = if b.sign == Sign::Genre { t("по жанру", "by genre") } else { t("по тексту", "by text") };
                    ui.label(RichText::new(format!("{}, {why}", shown(&b.section))).weak());
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.checkbox(&mut self.on[n], "");
                        ui.add(Label::new(&b.title).truncate());
                    });
                });
            }
        });
        open
    }
}

pub struct Sift {
    adult: bool, // собираем «18+», а не разбираем раздел
    dupes: bool, // убираем повторы
    section: String,
    started: Instant,
    step: Step,
    progress: (usize, usize),
    stop: Arc<AtomicBool>,
}

/// Что выбрали в окошке.
pub enum Act {
    Ask(Ask),
    OpenList(PathBuf),
    OpenBook(String),
    Close,
}

impl Sift {
    /// Окошко и вопрос потоку: посмотреть книги раздела.
    pub fn new(section: &str) -> (Self, Ask) {
        let stop = Arc::new(AtomicBool::new(false));
        let s = Sift { adult: false, dupes: false, section: section.to_string(), started: Instant::now(), step: Step::Looking, progress: (0, 0), stop: stop.clone() };
        (s, Ask::Sift(section.to_string(), stop))
    }

    /// То же для «18+»: просмотреть всю библиотеку.
    pub fn new_adult() -> (Self, Ask) {
        let (s, _) = Self::new("");
        let ask = Ask::FindAdult(s.stop.clone());
        (Sift { adult: true, ..s }, ask)
    }

    /// Повторы: просмотреть всю библиотеку.
    pub fn new_dupes() -> (Self, Ask) {
        let (s, _) = Self::new("");
        let ask = Ask::FindDupes(s.stop.clone());
        (Sift { dupes: true, ..s }, ask)
    }

    pub fn found_dupes(&mut self, plan: dupes::Plan) {
        self.step = Step::Dupes(Arc::new(plan));
    }

    pub fn found(&mut self, s: adult::Search) {
        let (n, stopped) = (s.books.len(), s.stopped);
        self.stop = Arc::new(AtomicBool::new(false)); // прежний флажок уже мог быть нажат
        self.step = Step::Pick(Pick { on: vec![true; n], shown: (0..n).collect(), books: s.books, query: String::new(), stopped });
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
        let (total, ask) = match &self.step {
            Step::Plan(plan) => (plan.moves.len(), Ask::Carry(plan.clone(), self.stop.clone())),
            Step::Dupes(plan) => (plan.dupes.len(), Ask::CarryDupes(plan.clone(), self.stop.clone())),
            Step::Pick(p) => {
                let mut plan = Plan::default();
                let mut keep = Vec::new();
                for (b, on) in p.books.iter().zip(&p.on) {
                    if *on { plan.moves.push((b.path.clone(), adult::SECTION)) } else { keep.push(b.path.clone()) }
                }
                (plan.moves.len(), Ask::CarryAdult { plan, keep, stop: self.stop.clone() })
            }
            _ => return None,
        };
        (self.step, self.progress) = (Step::Moving, (0, total));
        Some(ask)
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
        let moving = self.moving();
        let stopping = self.stop.load(Ordering::Relaxed);
        // у каждого шага своё окошко, иначе после длинного списка остаётся пустое место
        let part = match self.step {
            Step::Looking => 0,
            Step::Plan(_) | Step::Pick(_) | Step::Dupes(_) => 1,
            Step::Moving => 2,
            _ => 3,
        };
        let shown_at = egui::Modal::new(egui::Id::unique(("sift", part))).show(ctx, |ui| {
            let wide = matches!(self.step, Step::Pick(_));
            ui.set_width(if wide { (ctx.content_rect().width() - 80.0).clamp(500.0, 1000.0) } else { 500.0 });
            let title = if self.dupes {
                t("Убрать повторы", "Remove duplicates").to_string()
            } else if self.adult { t("Собрать 18+", "Collect 18+").to_string() } else { tr!("Разобрать «{}»", "Sort out “{}”", shown(&self.section)) };
            ui.heading(title);
            ui.add_space(8.0);
            let note = |ui: &mut egui::Ui, s: &str| ui.add(Label::new(RichText::new(s).weak()).wrap());
            match &mut self.step {
                Step::Looking | Step::Moving => {
                    let (done, total) = self.progress;
                    let text = match (moving, stopping) {
                        (true, true) => t("Останавливаю после текущей книги…", "Stopping after the current book…").to_string(),
                        (true, _) if total > 0 && done >= total => t("Обновляю списки серий…", "Updating the series lists…").to_string(),
                        (true, _) if self.dupes => tr!("Убираю лишние файлы: {done} из {total}", "Putting aside extra files: {done} of {total}"),
                        (true, _) => tr!("Переношу книги: {done} из {total}", "Moving books: {done} of {total}"),
                        (_, true) => t("Останавливаю…", "Stopping…").to_string(),
                        _ if self.dupes => {
                            let left = if total > 0 { eta(self.started.elapsed().as_secs_f64(), done as u64, total as u64) } else { String::new() };
                            tr!("Сравниваю книги с одинаковыми названиями: {done} из {total}{left}", "Comparing books with the same title: {done} of {total}{left}")
                        }
                        _ if self.adult => {
                            let left = if total > 0 { eta(self.started.elapsed().as_secs_f64(), done as u64, total as u64) } else { String::new() };
                            tr!("Просматриваю книги: {done} из {total}{left}", "Looking through the books: {done} of {total}{left}")
                        }
                        _ => tr!("Смотрю жанры книг: {done} из {total}", "Looking at the genres: {done} of {total}"),
                    };
                    ui.label(text);
                    ui.add_space(6.0);
                    look.bar(ui, if total > 0 { done as f32 / total as f32 } else { 0.0 }, None);
                    if self.adult && !moving {
                        ui.add_space(6.0);
                        note(ui, t("Программа смотрит жанр, а если он ничего не говорит, то и сам текст. Пока ничего не переносится. Окно можно свернуть.", "The program looks at the genre, and if it says nothing, at the text itself. Nothing is moved yet. You can minimize the window."));
                    }
                }
                Step::Pick(p) if p.books.is_empty() => {
                    ui.label(t("Таких книг больше не нашлось.", "No more such books were found."));
                }
                Step::Pick(p) => {
                    if let Some(path) = p.ui(ui, (ctx.content_rect().height() - 330.0).max(120.0)) {
                        act = Some(Act::OpenBook(path));
                    }
                    ui.add_space(6.0);
                    note(ui, t("Книги переедут в папку «18+», сами файлы не изменятся. Книги без галочки останутся на месте, и больше программа их не предложит.", "The books move to the “18+” folder, the files themselves do not change. Unticked books stay where they are, and the program will not suggest them again."));
                    if let Some(b) = blocked {
                        ui.add(Label::new(b).wrap());
                    }
                }
                Step::Dupes(plan) if plan.dupes.is_empty() => {
                    ui.label(t("Повторов не нашлось.", "No duplicates were found."));
                }
                Step::Dupes(plan) => {
                    ui.add(Label::new(tr!(
                        "У {} книг нашлись повторы: то же издание с тем же текстом в нескольких файлах. Лишних файлов: {}.",
                        "{} books have duplicates: the same edition with the same text in several files. Extra files: {}.",
                        plan.books, plan.dupes.len()
                    )).wrap());
                    ui.add_space(6.0);
                    let mut why: Vec<(&str, usize)> = Vec::new();
                    for d in &plan.dupes {
                        let w = if d.why.is_empty() { t("файлы одинаковы", "the files are the same") } else { d.why };
                        match why.iter_mut().find(|x| x.0 == w) {
                            Some(x) => x.1 += 1,
                            None => why.push((w, 1)),
                        }
                    }
                    why.sort_by_key(|x| std::cmp::Reverse(x.1));
                    ui.label(t("Чем оставленный вариант лучше:", "Why the kept copy is better:"));
                    egui::Grid::new("dupes").num_columns(2).spacing([32.0, 4.0]).show(ui, |ui| {
                        for (w, n) in why {
                            ui.label(w);
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| ui.label(n.to_string()));
                            ui.end_row();
                        }
                    });
                    ui.add_space(6.0);
                    note(ui, t("Лишние файлы уйдут в папку «_Заменённые» в библиотеке, оттуда их можно вернуть или удалить. Книги, которые вы исправляли, остаются всегда. «Избранное» перейдёт к оставленному варианту. Список, что куда ушло, сохранится в папке библиотеки.", "Extra files go to the “_Заменённые” folder in the library, where you can bring them back or delete them. Books you edited always stay. Favorites move to the kept copy. A list of what went where is saved in the library folder."));
                    if let Some(b) = blocked {
                        ui.add_space(4.0);
                        ui.add(Label::new(b).wrap());
                    }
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
                    let left = if self.section == fb2sorter::genres::OTHER_GENRE {
                        tr!("Останутся в «Прочем»: {}. Их жанр ничего не говорит о книге.", "Staying in “Other”: {}. Their genre says nothing about the book.", plan.left)
                    } else {
                        tr!("Останутся в разделе «{}»: {}. Им здесь и место, или жанр вы выбрали сами.", "Staying in “{}”: {}. They belong here, or you chose their genre yourself.", shown(&self.section), plan.left)
                    };
                    note(ui, &left);
                    note(ui, t("Сами файлы не изменятся, только папка. «Избранное» останется. Список, что куда переехало, сохранится в папке библиотеки.", "The files themselves do not change, only the folder. Favorites are kept. A list of what went where is saved in the library folder."));
                    if let Some(b) = blocked {
                        ui.add_space(4.0);
                        ui.add(Label::new(b).wrap());
                    }
                }
                Step::Done(d) => {
                    if self.dupes {
                        ui.label(tr!("Готово. Убрано лишних файлов: {}", "Done. Extra files put aside: {}", d.moved));
                    } else {
                        ui.label(tr!("Готово. Перенесено книг: {}", "Done. Books moved: {}", d.moved));
                    }
                    if self.adult {
                        ui.add_space(4.0);
                        note(ui, t("Чтобы этих книг не было видно в программе, откройте «Вид» и включите «Скрыть 18+».", "To keep these books out of sight in the program, open “View” and turn on “Hide 18+”."));
                    }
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
                Step::Dupes(plan) if !plan.dupes.is_empty() => {
                    if ui.button(t("Отмена", "Cancel")).clicked() {
                        act = Some(Act::Close);
                    }
                    if ui.add_enabled(blocked.is_none(), look.main_button(&tr!("Убрать: {}", "Put aside: {}", plan.dupes.len()))).clicked() {
                        start = true;
                    }
                }
                Step::Looking if self.adult => {
                    if ui.button(t("Отмена", "Cancel")).clicked() {
                        act = Some(Act::Close);
                    }
                    if ui.add_enabled(!stopping, egui::Button::new(t("Показать найденное", "Show what was found"))).clicked() {
                        self.halt();
                    }
                }
                Step::Pick(p) if !p.books.is_empty() => {
                    if ui.button(t("Отмена", "Cancel")).clicked() {
                        act = Some(Act::Close);
                    }
                    let n = p.count();
                    if ui.add_enabled(blocked.is_none() && n > 0, look.main_button(&tr!("Перенести: {n}", "Move: {n}"))).clicked() {
                        start = true;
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
        // долгий просмотр и снятые галочки не должны пропасть от случайного щелчка мимо окошка
        let long = (self.adult || self.dupes) && matches!(self.step, Step::Looking | Step::Pick(_) | Step::Dupes(_));
        if act.is_none() && !self.moving() && !long && shown_at.should_close() {
            act = Some(Act::Close);
        }
        act
    }
}
