//! Список книг с аннотацией и кнопками, общий для «Поиска» и «Избранного».

use fb2sorter::lang::t;
use fb2sorter::tr;
use crate::look::Look;
use eframe::egui::{self, Align, FontFamily, Key, Label, Panel, RichText, ScrollArea, TextStyle};
use egui_extras::{Column, TableBuilder};
use fb2sorter::genres::shown;
use fb2sorter::index::Entry;
use std::collections::{BTreeSet, HashSet};

/// Что просят сделать с выбранной книгой.
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Open,
    ShowInFolder,
    ToggleFav,
    Edit,
    Web, // найти книгу в интернете
}

const COLUMNS: [(&str, &str, f32); 7] = [
    ("★", "★", 28.0),
    ("Автор", "Author", 200.0),
    ("Название", "Title", 280.0),
    ("Год", "Year", 60.0),
    ("Стр.", "Pages", 70.0),
    ("Серия", "Series", 170.0),
    ("Раздел", "Section", 160.0),
];

pub struct BookList {
    id: &'static str,
    pub books: Vec<Entry>,
    pub selected: Option<usize>,
    marked: BTreeSet<usize>, // выбранные вместе с текущей: Ctrl, Shift
    anchor: usize,           // от какой строки тянется выбор с Shift
    pub status: String,
    scroll_to: Option<usize>,
    pub find: Option<String>, // какую книгу выбрать, когда список обновится
    sorted: Option<(usize, bool)>, // столбец и «в обратном порядке»
}

impl BookList {
    pub fn new(id: &'static str) -> Self {
        BookList { id, books: Vec::new(), selected: None, marked: BTreeSet::new(), anchor: 0, status: String::new(), scroll_to: None, find: None, sorted: None }
    }

    pub fn show(&mut self, books: Vec<Entry>) {
        self.books = books;
        self.sorted = None;
        self.to_start();
        if let Some(i) = self.find.as_ref().and_then(|p| self.books.iter().position(|b| b.path == *p)) {
            (self.selected, self.scroll_to, self.anchor) = (Some(i), Some(i), i);
        }
    }

    fn to_start(&mut self) {
        self.selected = (!self.books.is_empty()).then_some(0);
        self.marked.clear();
        self.anchor = 0;
        self.scroll_to = self.selected;
    }

    pub fn current(&self) -> Option<&Entry> {
        self.books.get(self.selected?)
    }

    /// Все выбранные книги: одна или несколько.
    pub fn chosen(&self) -> Vec<Entry> {
        if self.marked.is_empty() {
            return self.current().cloned().into_iter().collect();
        }
        self.marked.iter().filter_map(|i| self.books.get(*i)).cloned().collect()
    }

    /// Щелчок по строке: просто, с Ctrl или с Shift.
    pub fn pick(&mut self, i: usize, ctrl: bool, shift: bool) {
        if shift {
            let (a, b) = (self.anchor.min(i), self.anchor.max(i));
            self.marked = (a..=b).collect();
        } else if ctrl {
            if self.marked.is_empty() {
                self.marked.extend(self.selected);
            }
            if !self.marked.remove(&i) {
                self.marked.insert(i);
            }
            self.anchor = i;
        } else {
            self.marked.clear();
            self.anchor = i;
        }
        self.selected = Some(i);
        if self.marked.len() == 1 {
            self.selected = self.marked.pop_first(); // осталась одна книга, это обычный выбор
        }
    }

    /// Щелчок по заголовку: сортировка, повторный щелчок — в обратном порядке.
    fn sort_by(&mut self, col: usize, favs: &HashSet<String>) {
        let back = self.sorted == Some((col, false));
        let number = |s: &str| s.parse::<u64>().unwrap_or(0);
        match col {
            0 => self.books.sort_by_key(|b| favs.contains(&b.path)),
            1 => self.books.sort_by_cached_key(|b| b.author.to_lowercase()),
            2 => self.books.sort_by_cached_key(|b| b.title.to_lowercase()),
            3 => self.books.sort_by_key(|b| number(&b.year)),
            4 => self.books.sort_by_key(|b| b.pages),
            5 => self.books.sort_by_cached_key(|b| (b.series.to_lowercase(), number(&b.num))),
            _ => self.books.sort_by_cached_key(|b| shown(&b.section).to_lowercase()),
        }
        if back {
            self.books.reverse();
        }
        self.sorted = Some((col, back));
        self.to_start();
    }

    /// Нижняя строка с кнопками.
    pub fn buttons(&self, ui: &mut egui::Ui, look: Look, favs: &HashSet<String>) -> Option<Action> {
        let mut action = None;
        Panel::bottom(self.id.to_string() + "-buttons").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if self.marked.is_empty() {
                    ui.label(&self.status);
                } else {
                    ui.label(tr!("Выбрано книг: {}", "Books selected: {}", self.marked.len()));
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let book = self.current();
                    if ui.add_enabled(book.is_some(), egui::Button::new(t("Показать в папке", "Show in folder"))).clicked() {
                        action = Some(Action::ShowInFolder);
                    }
                    if ui.add_enabled(book.is_some(), egui::Button::new(edit_name())).clicked() {
                        action = Some(Action::Edit);
                    }
                    let name = fav_name(book.is_some_and(|b| favs.contains(&b.path)));
                    if ui.add_enabled(book.is_some(), egui::Button::new(name)).clicked() {
                        action = Some(Action::ToggleFav);
                    }
                    if ui.add_enabled(book.is_some(), look.main_button(t("Открыть книгу", "Open book"))).clicked() {
                        action = Some(Action::Open);
                    }
                });
            });
            ui.add_space(4.0);
        });
        action
    }

    pub fn annotation(&self, ui: &mut egui::Ui, look: Look) {
        let panel = Panel::bottom(self.id.to_string() + "-annotation").resizable(true).default_size(170.0).min_size(60.0);
        panel.show(ui, |ui| {
            look.card(ui).inner_margin(8.0).show(ui, |ui| {
                let id = (self.id, self.current().map(|b| b.path.as_str()));
                ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
                    let Some(b) = self.current() else { return };
                    let year = if b.year.is_empty() { String::new() } else { format!(" ({})", b.year) };
                    let text = if b.annotation.is_empty() { t("Аннотации нет.", "No annotation.") } else { &b.annotation };
                    let mut title = RichText::new(format!("{} — {}{year}", b.author, b.title)).strong();
                    if look.is_modern() {
                        title = title.family(FontFamily::Name("title".into())).heading();
                    }
                    ui.add(Label::new(title).selectable(true).wrap());
                    ui.add(Label::new(text).selectable(true).wrap());
                    ui.add(Label::new(RichText::new(tr!("Файл: {}", "File: {}", b.path)).weak()).selectable(true).wrap());
                });
            });
        });
    }

    pub fn table(&mut self, ui: &mut egui::Ui, look: Look, favs: &HashSet<String>) -> Option<Action> {
        let mut action = self.keys(ui.ctx());
        look.card(ui).inner_margin(4.0).show(ui, |ui| {
            // в узком окне столбцы не помещаются, тогда таблицу можно двигать вбок
            egui::ScrollArea::horizontal().id_salt(self.id).auto_shrink(false).show(ui, |ui| {
                action = self.rows(ui, favs).or(action);
            });
        });
        action
    }

    fn rows(&mut self, ui: &mut egui::Ui, favs: &HashSet<String>) -> Option<Action> {
        // текст выбранной строки обычного цвета, иначе цветной на цветном плохо читается
        let text = ui.visuals().text_color();
        ui.visuals_mut().selection.stroke.color = text;
        let height = ui.text_style_height(&TextStyle::Body) + 6.0;
        // ширина столбцов вначале подстраивается под окно, дальше её меняют мышкой
        let fit = (ui.available_width() / 1080.0).clamp(0.65, 1.8);
        let mut table = TableBuilder::new(ui).striped(false).resizable(true).sense(egui::Sense::click()).auto_shrink(false);
        for (i, (_, _, width)) in COLUMNS.iter().enumerate() {
            let last = i + 1 == COLUMNS.len();
            let column = if last { Column::remainder().at_least(80.0) } else { Column::initial(if (1..=2).contains(&i) || i == 5 { width * fit } else { *width }).at_least(width.min(40.0)) };
            table = table.column(column.clip(true));
        }
        if let Some(row) = self.scroll_to.take() {
            table = table.scroll_to_row(row, None);
        }
        let (mut sort, mut action, mut pick) = (None, None, None);
        table
            .header(height + 2.0, |mut header| {
                for (i, (ru, en, _)) in COLUMNS.iter().enumerate() {
                    let name = t(ru, en);
                    let mark = match self.sorted {
                        Some((c, back)) if c == i => if back { " ▼" } else { " ▲" },
                        _ => "",
                    };
                    let (_, cell) = header.col(|ui| {
                        ui.add(Label::new(RichText::new(format!("{name}{mark}")).strong()).truncate());
                    });
                    if cell.clicked() {
                        sort = Some(i);
                    }
                }
            })
            .body(|body| {
                body.rows(height, self.books.len(), |mut row| {
                    let i = row.index();
                    let b = &self.books[i];
                    row.set_selected(if self.marked.is_empty() { self.selected == Some(i) } else { self.marked.contains(&i) });
                    let fav = favs.contains(&b.path);
                    let star = if fav { "★" } else { "" };
                    let pages = b.pages.map_or(String::new(), |p| format!("~{p}"));
                    let series = format!("{} {}", b.series, if b.series.is_empty() { "" } else { &b.num });
                    for text in [star, &b.author, &b.title, &b.year, &pages, series.trim_end(), shown(&b.section)] as [&str; 7] {
                        row.col(|ui| {
                            ui.add(Label::new(text).truncate());
                        });
                    }
                    let r = row.response();
                    // правая кнопка на одной из выбранных книг выбор не сбрасывает
                    if r.clicked() || (r.secondary_clicked() && !self.marked.contains(&i)) {
                        pick = Some(i);
                    }
                    if r.double_clicked() {
                        action = Some(Action::Open);
                    }
                    r.context_menu(|ui| {
                        let mut item = |ui: &mut egui::Ui, name: &str, a| {
                            if ui.button(name).clicked() {
                                action = Some(a);
                                ui.close();
                            }
                        };
                        item(ui, t("Открыть книгу", "Open book"), Action::Open);
                        item(ui, t("Показать в папке", "Show in folder"), Action::ShowInFolder);
                        ui.separator();
                        item(ui, fav_name(fav), Action::ToggleFav);
                        item(ui, edit_name(), Action::Edit);
                        ui.separator();
                        item(ui, t("Найти в интернете", "Search the web"), Action::Web);
                    });
                });
            });
        if let Some(i) = pick {
            let keys = ui.input(|i| i.modifiers);
            self.pick(i, keys.command, keys.shift);
        }
        if let Some(c) = sort {
            self.sort_by(c, favs);
        }
        action
    }

    /// Стрелки и PageUp/PageDown листают список, Enter открывает книгу, Insert отмечает.
    fn keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let now = self.selected?;
        let typing = ctx.memory(|m| m.focused().is_some());
        let (step, enter, insert, all, shift) = ctx.input(|i| {
            let k = |key, n: isize| i.num_presses(key) as isize * n;
            let step = k(Key::ArrowDown, 1) + k(Key::ArrowUp, -1) + k(Key::PageDown, 15) + k(Key::PageUp, -15);
            (step, i.key_pressed(Key::Enter), i.key_pressed(Key::Insert) && i.modifiers.is_none(), i.modifiers.command && i.key_pressed(Key::A), i.modifiers.shift)
        });
        if step != 0 {
            let new = now.saturating_add_signed(step).min(self.books.len() - 1);
            self.pick(new, false, shift && !typing);
            self.scroll_to = Some(new);
        }
        if all && !typing && self.books.len() > 1 {
            self.marked = (0..self.books.len()).collect();
        }
        match () {
            _ if enter && !typing => Some(Action::Open),
            _ if insert => Some(Action::ToggleFav),
            _ => None,
        }
    }
}

fn edit_name() -> &'static str {
    t("Исправить…", "Edit…")
}

fn fav_name(fav: bool) -> &'static str {
    if fav { t("★ Убрать из избранного", "★ Remove from favorites") } else { t("☆ В избранное", "☆ Add to favorites") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_several() {
        let mut l = BookList::new("test");
        l.show((0..6).map(|i| Entry { path: i.to_string(), ..Default::default() }).collect());
        let paths = |l: &BookList| l.chosen().iter().map(|b| b.path.clone()).collect::<String>();
        assert_eq!(paths(&l), "0");
        l.pick(1, false, false);
        l.pick(4, false, true);
        assert_eq!(paths(&l), "1234");
        l.pick(2, false, true); // выбор тянется от первой строки
        assert_eq!(paths(&l), "12");
        l.pick(5, true, false);
        assert_eq!(paths(&l), "125");
        l.pick(1, true, false);
        l.pick(5, true, false); // осталась одна
        assert_eq!((paths(&l).as_str(), l.marked.len(), l.selected), ("2", 0, Some(2)));
        l.pick(3, true, false); // с Ctrl прежняя книга остаётся
        assert_eq!(paths(&l), "23");
        l.pick(0, false, false);
        assert_eq!(paths(&l), "0");
    }
}
