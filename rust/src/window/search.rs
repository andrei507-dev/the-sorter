//! Вкладка «Поиск»: строка запроса и панель «Жанры» или «Серии».

use crate::list::BookList;
use crate::look::Look;
use eframe::egui::{self, Align, Color32, ComboBox, Panel, RichText, ScrollArea, TextEdit, TextStyle};
use fb2sorter::index::{Entry, Filter};

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Genres,
    Series,
}

pub struct Search {
    pub list: BookList,
    pub filter: Filter, // что выбрано сейчас
    shown: Filter,      // что показано в списке
    letters: Vec<(String, usize)>,
    sections: Vec<(String, usize)>,
    series: Vec<(String, usize)>,
    series_query: String,
    series_found: Vec<usize>, // какие серии подходят под строку над списком
    pub side: Side,
    pub side_open: bool,
    pub focus: bool, // поставить курсор в строку поиска
    pub answered: bool,
}

impl Search {
    pub fn new() -> Self {
        Search {
            list: BookList::new("search"),
            filter: Filter::default(),
            shown: Filter::default(),
            letters: Vec::new(),
            sections: Vec::new(),
            series: Vec::new(),
            series_query: String::new(),
            series_found: Vec::new(),
            side: Side::Genres,
            side_open: true,
            focus: true,
            answered: false,
        }
    }

    pub fn set_lists(&mut self, sections: Vec<(String, usize)>, series: Vec<(String, usize)>) {
        (self.sections, self.series) = (sections, series);
        self.filter_series();
    }

    pub fn found(&mut self, filter: Filter, books: Vec<Entry>, total: usize, letters: Vec<(String, usize)>, ms: u128) {
        let first = if total > books.len() { format!(", показаны первые {}", books.len()) } else { String::new() };
        self.list.show(books);
        if filter != Filter::default() {
            self.list.status = format!("Найдено: {total}{first} ({ms} мс)");
            self.answered = true;
        }
        (self.letters, self.shown) = (letters, filter);
    }

    fn filter_series(&mut self) {
        let plain = |s: &str| s.to_lowercase().replace('ё', "е");
        let q = plain(&self.series_query);
        let words: Vec<&str> = q.split_whitespace().collect();
        let fits = |i: &usize| {
            let s = plain(&self.series[*i].0);
            words.iter().all(|w| s.contains(w))
        };
        self.series_found = (0..self.series.len()).filter(fits).collect();
    }

    /// Строка поиска и то, что выбрано на панели. true — условия изменились.
    pub fn top(&mut self, ui: &mut egui::Ui, look: Look) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Автор, название или серия:");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let arrow = if self.side_open == look.is_claude() { "◂" } else { "▸" };
                if ui.button(format!("Панель {arrow}")).clicked() {
                    self.side_open = !self.side_open;
                }
                let (edit, new) = text_field(ui, &mut self.filter.query, true);
                changed = new;
                if std::mem::take(&mut self.focus) {
                    edit.request_focus(); // сразу можно печатать
                }
            });
        });
        self.chosen_row(ui) || changed
    }

    /// Что выбрано на панели, и буквы авторов для жанра.
    fn chosen_row(&mut self, ui: &mut egui::Ui) -> bool {
        let name = match (&self.filter.section, &self.filter.series) {
            (Some(s), _) => format!("Жанр: {s}"),
            (_, Some(s)) => format!("Серия: {s}"),
            _ => return false,
        };
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).strong());
            if ui.button("✖").on_hover_text("Искать во всей библиотеке").clicked() {
                (self.filter.section, self.filter.letter, self.filter.series) = (None, None, None);
                changed = true;
            }
            if self.filter.section.is_none() || self.shown.section != self.filter.section {
                return;
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            let all = [None].into_iter().chain(self.letters.iter().map(|(l, _)| Some(l.clone())));
            for l in all {
                if ui.selectable_label(self.filter.letter == l, l.as_deref().unwrap_or("Все")).clicked() {
                    self.filter.letter = l;
                    changed = true;
                }
            }
        });
        changed
    }

    pub fn side_panel(&mut self, ui: &mut egui::Ui, look: Look) -> bool {
        if !self.side_open {
            return false;
        }
        // в виде «Claude» панель слева, как список разговоров
        let mut panel = if look.is_claude() { Panel::left("side-left") } else { Panel::right("side") };
        if look.is_claude() {
            let fill = Color32::from_hex(look.palette().side).unwrap_or_default();
            panel = panel.frame(egui::Frame::side_top_panel(ui.style()).fill(fill));
        }
        panel.resizable(true).default_size(340.0).size_range(180.0..=700.0).show(ui, |ui| self.side(ui)).inner
    }

    fn side(&mut self, ui: &mut egui::Ui) -> bool {
        ui.add_space(4.0);
        let name = |s| if s == Side::Genres { "Жанры" } else { "Серии" };
        ComboBox::from_id_salt("side").selected_text(name(self.side)).width(ui.available_width()).show_ui(ui, |ui| {
            for s in [Side::Genres, Side::Series] {
                ui.selectable_value(&mut self.side, s, name(s));
            }
        });
        if self.side == Side::Series {
            let hint = TextEdit::singleline(&mut self.series_query).hint_text("Найти серию…").desired_width(f32::INFINITY);
            if ui.add(hint).changed() {
                self.filter_series();
            }
        }
        ui.separator();
        let total = if self.side == Side::Genres { self.sections.len() } else { self.series_found.len() };
        let height = ui.text_style_height(&TextStyle::Body) + 2.0 * ui.spacing().button_padding.y;
        let mut picked = None;
        // рисуются только видимые строки, поэтому десятки тысяч серий не тормозят
        ScrollArea::vertical().id_salt(name(self.side)).auto_shrink(false).show_rows(ui, height, total, |ui, rows| {
            for i in rows {
                let ((text, n), chosen) = match self.side {
                    Side::Genres => (&self.sections[i], &self.filter.section),
                    Side::Series => (&self.series[self.series_found[i]], &self.filter.series),
                };
                let on = chosen.as_ref() == Some(text);
                let button = egui::Button::selectable(on, format!("{text}  ({n})")).truncate();
                let row = ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), height),
                    egui::Layout::left_to_right(Align::Center).with_main_justify(true).with_main_align(Align::Min),
                    |ui| ui.add(button),
                );
                if row.inner.clicked() {
                    picked = Some(if on { None } else { Some(text.clone()) }); // второй щелчок снимает выбор
                }
            }
        });
        let Some(p) = picked else { return false };
        self.filter.letter = None;
        (self.filter.section, self.filter.series) = if self.side == Side::Genres { (p, None) } else { (None, p) };
        true
    }
}

/// Поле ввода на всю ширину с меню правой кнопки. Второй ответ — текст изменился.
pub fn text_field(ui: &mut egui::Ui, text: &mut String, on: bool) -> (egui::Response, bool) {
    let edit = ui.add_enabled(on, TextEdit::singleline(text).desired_width(f32::INFINITY));
    let mut changed = edit.changed();
    edit.context_menu(|ui| {
        if ui.button("Вставить").clicked() {
            edit.request_focus();
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            ui.close();
        }
        if ui.button("Скопировать всё").clicked() {
            ui.ctx().copy_text(text.clone());
            ui.close();
        }
        if ui.button("Очистить").clicked() {
            text.clear();
            changed = true;
            ui.close();
        }
    });
    (edit, changed)
}
