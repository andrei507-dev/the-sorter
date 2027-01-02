//! Вкладка «Поиск»: строка запроса и панель «Жанры» или «Серии».

use fb2sorter::genres::{shown, OTHER_GENRE};
use fb2sorter::lang::{english, t};
use fb2sorter::tr;
use crate::list::BookList;
use crate::look::Look;
use eframe::egui::{self, Align, Color32, ComboBox, Panel, RichText, ScrollArea, TextStyle};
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
    pub sift: bool, // нажали «Разобрать…»
    pub sift_mode: bool, // «Вид» → «Режим разбора»: показывать «Разобрать…»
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
            sift: false,
            sift_mode: false,
        }
    }

    pub fn set_lists(&mut self, sections: Vec<(String, usize)>, series: Vec<(String, usize)>) {
        (self.sections, self.series) = (sections, series);
        if english() {
            self.sections.sort_by_key(|s| shown(&s.0).to_string());
        }
        self.filter_series();
    }

    pub fn found(&mut self, filter: Filter, books: Vec<Entry>, total: usize, letters: Vec<(String, usize)>, ms: u128) {
        let first = if total > books.len() { tr!(", показаны первые {}", ", showing the first {}", books.len()) } else { String::new() };
        self.list.show(books);
        if filter != Filter::default() {
            self.list.status = tr!("Найдено: {total}{first} ({ms} мс)", "Found: {total}{first} ({ms} ms)");
            if total == 0 && !filter.query.trim().is_empty() {
                self.list.hint = t(
                    "Ничего не найдено. Если вы недавно сами положили книгу в папку библиотеки, нажмите «Обновить индекс».",
                    "Nothing found. If you recently put the book into the library folder yourself, press “Update index”.",
                );
            }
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
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let arrow = if self.side_open == look.is_modern() { "◂" } else { "▸" };
                if ui.button(tr!("Панель {arrow}", "Panel {arrow}")).clicked() {
                    self.side_open = !self.side_open;
                }
                let (edit, new) = crate::field::search(ui, &mut self.filter.query, "query", t("Автор, название или серия", "Author, title or series"));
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
            (Some(s), _) => tr!("Жанр: {}", "Genre: {}", shown(s)),
            (_, Some(s)) => tr!("Серия: {s}", "Series: {s}"),
            _ => return false,
        };
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).strong());
            if ui.button("✖").on_hover_text(t("Искать во всей библиотеке", "Search the whole library")).clicked() {
                (self.filter.section, self.filter.letter, self.filter.series) = (None, None, None);
                changed = true;
            }
            if self.sift_mode && self.filter.section.as_deref().is_some_and(fb2sorter::sift::can_sift) {
                let hint = if self.filter.section.as_deref() == Some(OTHER_GENRE) {
                    t("Найти книги, которым место в других разделах. Сначала покажу, сколько их и куда", "Find the books that belong in other sections. First you see how many and where to")
                } else {
                    t("Найти книги, которые лежат не там, где их положила бы сортировка сейчас: например, из «Фантастики» в «Фэнтези». Сначала покажу, сколько их и куда", "Find the books that are not where sorting would put them now, for example from Science fiction to Fantasy. First you see how many and where to")
                };
                self.sift |= ui.button(t("Разобрать…", "Sort out…")).on_hover_text(hint).clicked();
            }
            if self.filter.section.is_none() || self.shown.section != self.filter.section {
                return;
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            let all = [None].into_iter().chain(self.letters.iter().map(|(l, _)| Some(l.clone())));
            for l in all {
                if ui.selectable_label(self.filter.letter == l, l.as_deref().unwrap_or(t("Все", "All"))).clicked() {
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
        // в тёмном и светлом виде панель слева
        let mut panel = if look.is_modern() { Panel::left("side-left") } else { Panel::right("side") };
        if look.is_modern() {
            let fill = Color32::from_hex(look.palette().side).unwrap_or_default();
            panel = panel.frame(egui::Frame::side_top_panel(ui.style()).fill(fill));
        }
        panel.resizable(true).default_size(340.0).size_range(180.0..=700.0).show(ui, |ui| self.side(ui)).inner
    }

    fn side(&mut self, ui: &mut egui::Ui) -> bool {
        ui.add_space(4.0);
        let name = |s| if s == Side::Genres { t("Жанры", "Genres") } else { t("Серии", "Series") };
        ComboBox::from_id_salt("side").selected_text(name(self.side)).width(ui.available_width()).show_ui(ui, |ui| {
            for s in [Side::Genres, Side::Series] {
                ui.selectable_value(&mut self.side, s, name(s));
            }
        });
        if self.side == Side::Series {
            if crate::field::wide(ui, &mut self.series_query, "series", t("Найти серию…", "Find a series…"), true).1 {
                self.filter_series();
            }
        }
        ui.separator();
        let total = if self.side == Side::Genres { self.sections.len() } else { self.series_found.len() };
        let books: usize = self.sections.iter().map(|s| s.1).sum();
        let first = usize::from(books > 0); // первой строкой идёт «Все»
        let height = ui.text_style_height(&TextStyle::Body) + 2.0 * ui.spacing().button_padding.y;
        let mut picked = None;
        // рисуются только видимые строки, поэтому десятки тысяч серий не тормозят
        ScrollArea::vertical().id_salt(name(self.side)).auto_shrink(false).show_rows(ui, height, total + first, |ui, rows| {
            for i in rows {
                let (on, label, count, choice) = if i < first {
                    let on = self.filter.section.is_none() && self.filter.series.is_none();
                    (on, t("Все", "All").to_string(), books, None)
                } else {
                    let ((text, n), chosen) = match self.side {
                        Side::Genres => (&self.sections[i - first], &self.filter.section),
                        Side::Series => (&self.series[self.series_found[i - first]], &self.filter.series),
                    };
                    let on = chosen.as_ref() == Some(text);
                    let label = if self.side == Side::Genres { shown(text) } else { text };
                    // второй щелчок снимает выбор
                    (on, label.to_string(), *n, if on { None } else { Some(text.clone()) })
                };
                // число книг бледнее и по правому краю, чтобы названия читались ровным столбцом
                let button = egui::Button::selectable(on, label).truncate().right_text(RichText::new(count.to_string()).weak());
                let row = ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), height),
                    egui::Layout::left_to_right(Align::Center).with_main_justify(true).with_main_align(Align::Min),
                    |ui| ui.add(button),
                );
                if row.inner.clicked() {
                    picked = Some(choice);
                }
            }
        });
        let Some(p) = picked else { return false };
        self.filter.letter = None;
        (self.filter.section, self.filter.series) = if self.side == Side::Genres { (p, None) } else { (None, p) };
        true
    }
}

