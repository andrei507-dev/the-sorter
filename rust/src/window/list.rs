//! Список книг с аннотацией и кнопками, общий для «Поиска» и «Избранного».

use fb2sorter::lang::{english, t};
use fb2sorter::tr;
use crate::look::Look;
use eframe::egui::{self, Align, FontFamily, Key, Label, Panel, RichText, ScrollArea, TextStyle};
use egui_extras::{Column, TableBuilder};
use fb2sorter::genres::shown;
use fb2sorter::index::Entry;
use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Что просят сделать с выбранной книгой.
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Open,
    ReadAloud, // передать книгу в Pocket-TTS Reader
    ShowInFolder,
    ToggleFav,
    Edit,
    Web, // найти книгу в интернете
}

fn read_name() -> &'static str {
    t("Читать вслух", "Read aloud")
}

const COLUMNS: [(&str, &str, f32); 12] = [
    ("★", "★", 28.0),
    ("Автор", "Author", 200.0),
    ("Название", "Title", 280.0),
    ("Год", "Year", 60.0),
    ("Стр.", "Pages", 70.0),
    ("Серия", "Series", 170.0),
    ("Раздел", "Section", 160.0),
    ("Язык", "Language", 100.0),
    ("Издательство", "Publisher", 150.0),
    ("Переводчик", "Translator", 150.0),
    ("Размер", "Size", 80.0),
    ("Добавлена", "Added", 95.0),
];

/// Столбцы, которые растягиваются вместе с окном.
const WIDE: [usize; 5] = [1, 2, 5, 8, 9];
/// Автора и название убрать нельзя, иначе непонятно, что за книги.
const ALWAYS: [usize; 2] = [1, 2];
/// Какие столбцы видны: по биту на столбец. Сначала первые семь, как было раньше.
static SHOWN: AtomicU32 = AtomicU32::new(0b111_1111);
/// Выбор столбцов поменяли, его нужно запомнить.
static CHANGED: AtomicBool = AtomicBool::new(false);

/// Выбор столбцов из настроек: номера через запятую.
pub fn set_columns(saved: &str) {
    let mut mask = 0u32;
    for n in saved.split(',').filter_map(|x| x.trim().parse::<usize>().ok()).filter(|n| *n < COLUMNS.len()) {
        mask |= 1 << n;
    }
    if mask != 0 {
        SHOWN.store(mask | ALWAYS.iter().fold(0, |m, i| m | 1 << i), Ordering::Relaxed);
    }
}

/// Если выбор столбцов поменяли — что записать в настройки.
pub fn columns_to_save() -> Option<String> {
    CHANGED.swap(false, Ordering::Relaxed).then(|| visible().iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","))
}

fn visible() -> Vec<usize> {
    let mask = SHOWN.load(Ordering::Relaxed);
    (0..COLUMNS.len()).filter(|i| mask & (1 << i) != 0).collect()
}

fn toggle_column(i: usize) {
    SHOWN.fetch_xor(1 << i, Ordering::Relaxed);
    CHANGED.store(true, Ordering::Relaxed);
}

/// Название языка по коду.
fn language_name(code: &str) -> &str {
    match code {
        "ru" => t("русский", "Russian"),
        "en" => t("английский", "English"),
        "uk" => t("украинский", "Ukrainian"),
        "be" => t("белорусский", "Belarusian"),
        "de" => t("немецкий", "German"),
        "fr" => t("французский", "French"),
        "es" => t("испанский", "Spanish"),
        "it" => t("итальянский", "Italian"),
        "pl" => t("польский", "Polish"),
        "bg" => t("болгарский", "Bulgarian"),
        "cs" => t("чешский", "Czech"),
        "lv" => t("латышский", "Latvian"),
        "lt" => t("литовский", "Lithuanian"),
        "et" => t("эстонский", "Estonian"),
        "kk" => t("казахский", "Kazakh"),
        "ja" => t("японский", "Japanese"),
        "zh" => t("китайский", "Chinese"),
        "la" => t("латынь", "Latin"),
        other => other,
    }
}

/// Издательство без кавычек вокруг: "Азбука" и «Азбука» — одно и то же.
fn unquoted(s: &str) -> &str {
    let q = |c: char| matches!(c, '"' | '«' | '»' | '“' | '”' | '„');
    let inner = s.trim().trim_start_matches(q).trim_end_matches(q);
    if inner.contains(q) { s.trim() } else { inner.trim() }
}

/// Размер файла: КБ или МБ.
fn size_text(bytes: i64) -> String {
    let (kb, mb) = (bytes as f64 / 1024.0, bytes as f64 / 1_048_576.0);
    let s = if mb >= 1.0 { format!("{mb:.1} {}", t("МБ", "MB")) } else { format!("{} {}", kb.round().max(1.0), t("КБ", "KB")) };
    if english() { s } else { s.replace('.', ",") }
}

/// Дата по числу секунд с 1970 года: 2026-12-23.
fn date_text(secs: f64) -> String {
    if secs <= 0.0 {
        return String::new();
    }
    // перевод дней в дату по известной формуле (Howard Hinnant, «days_from_civil» наоборот)
    let z = (secs / 86400.0).floor() as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02}")
}

pub struct BookList {
    id: &'static str,
    pub books: Vec<Entry>,
    pub selected: Option<usize>,
    marked: BTreeSet<usize>, // выбранные вместе с текущей: Ctrl, Shift
    anchor: usize,           // от какой строки тянется выбор с Shift
    pub status: String,
    pub hint: &'static str, // почему список пуст, вместо «Выберите книгу в списке»
    scroll_to: Option<usize>,
    pub find: Option<String>, // какую книгу выбрать, когда список обновится
    sorted: Option<(usize, bool)>, // столбец и «в обратном порядке»
}

impl BookList {
    pub fn new(id: &'static str) -> Self {
        BookList { id, books: Vec::new(), selected: None, marked: BTreeSet::new(), anchor: 0, status: String::new(), hint: "", scroll_to: None, find: None, sorted: None }
    }

    pub fn show(&mut self, books: Vec<Entry>) {
        self.books = books;
        self.hint = "";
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
        let lower = |s: &str| s.to_lowercase();
        match col {
            0 => self.books.sort_by_key(|b| favs.contains(&b.path)),
            1 => self.books.sort_by_cached_key(|b| b.author.to_lowercase()),
            2 => self.books.sort_by_cached_key(|b| b.title.to_lowercase()),
            3 => self.books.sort_by_key(|b| number(&b.year)),
            4 => self.books.sort_by_key(|b| b.pages),
            5 => self.books.sort_by_cached_key(|b| (b.series.to_lowercase(), number(&b.num))),
            7 => self.books.sort_by_cached_key(|b| lower(language_name(&b.lang))),
            8 => self.books.sort_by_cached_key(|b| lower(unquoted(&b.publisher))),
            9 => self.books.sort_by_cached_key(|b| lower(&b.translator)),
            10 => self.books.sort_by_key(|b| b.size),
            11 => self.books.sort_by(|a, b| a.added.total_cmp(&b.added)),
            _ => self.books.sort_by_cached_key(|b| shown(&b.section).to_lowercase()),
        }
        if back {
            self.books.reverse();
        }
        self.sorted = Some((col, back));
        self.to_start();
    }

    /// Нижняя строка с кнопками.
    /// Строка состояния списка: сколько найдено или выбрано. Видна внизу окна.
    pub fn status_line(&self) -> String {
        if self.marked.is_empty() {
            self.status.clone()
        } else {
            tr!("Выбрано книг: {}", "Books selected: {}", self.marked.len())
        }
    }

    /// Кнопки под аннотацией книги, главная «Открыть книгу» справа.
    fn buttons(&self, ui: &mut egui::Ui, look: Look, favs: &HashSet<String>) -> Option<Action> {
        let mut action = None;
        let book = self.current();
        if ui.add_enabled(book.is_some(), look.main_button(t("Открыть книгу", "Open book"))).clicked() {
            action = Some(Action::Open);
        }
        if crate::voice::program().is_some() && ui.add_enabled(book.is_some(), egui::Button::new(read_name())).clicked() {
            action = Some(Action::ReadAloud);
        }
        let name = fav_name(book.is_some_and(|b| favs.contains(&b.path)));
        if ui.add_enabled(book.is_some(), egui::Button::new(name)).clicked() {
            action = Some(Action::ToggleFav);
        }
        if ui.add_enabled(book.is_some(), egui::Button::new(edit_name())).clicked() {
            action = Some(Action::Edit);
        }
        if ui.add_enabled(book.is_some(), egui::Button::new(t("Показать в папке", "Show in folder"))).clicked() {
            action = Some(Action::ShowInFolder);
        }
        action
    }

    /// Карточка выбранной книги: название, аннотация, файл и кнопки.
    pub fn annotation(&self, ui: &mut egui::Ui, look: Look, favs: &HashSet<String>) -> Option<Action> {
        let mut action = None;
        let panel = Panel::bottom(self.id.to_string() + "-annotation").resizable(true).default_size(240.0).min_size(130.0);
        panel.show(ui, |ui| {
            ui.add_space(6.0);
            look.card(ui).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                // внизу строка с кнопками, остальное место аннотации
                let id = self.id.to_string() + "-card-buttons";
                Panel::bottom(id).frame(egui::Frame::NONE).show_separator_line(false).resizable(false).show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            action = self.buttons(ui, look, favs);
                            ui.add_space(8.0);
                            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                                if let Some(b) = self.current() {
                                    ui.add(Label::new(RichText::new(&b.path).weak().small()).truncate()).on_hover_text(&b.path);
                                }
                            });
                        });
                    });
                });
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                    {
                        let id = (self.id, self.current().map(|b| b.path.as_str()));
                        ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
                            let Some(b) = self.current() else {
                                let text = if self.hint.is_empty() { t("Выберите книгу в списке.", "Choose a book in the list.") } else { self.hint };
                                ui.add(Label::new(RichText::new(text).weak()).wrap());
                                return;
                            };
                            let mut title = RichText::new(format!("{} — {}", b.author, b.title)).strong();
                            if look.is_modern() {
                                title = title.family(FontFamily::Name("title".into())).heading();
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.add(Label::new(title).selectable(true));
                                if !b.year.is_empty() {
                                    ui.label(RichText::new(&b.year).weak().heading());
                                }
                            });
                            let text = if b.annotation.is_empty() { t("Аннотации нет.", "No annotation.") } else { &b.annotation };
                            ui.add(Label::new(text).selectable(true).wrap());
                        });
                    }
                });
            });
        });
        action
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
        let cols = visible();
        // у каждого набора столбцов свои ширины, иначе они перепутаются
        let mut table = TableBuilder::new(ui).id_salt((self.id, SHOWN.load(Ordering::Relaxed))).striped(true).resizable(true).sense(egui::Sense::click()).auto_shrink(false);
        for (n, &i) in cols.iter().enumerate() {
            let width = COLUMNS[i].2;
            let last = n + 1 == cols.len();
            let column = if last { Column::remainder().at_least(80.0) } else { Column::initial(if WIDE.contains(&i) { width * fit } else { width }).at_least(width.min(40.0)) };
            table = table.column(column.clip(true));
        }
        if let Some(row) = self.scroll_to.take() {
            table = table.scroll_to_row(row, None);
        }
        let (mut sort, mut action, mut pick) = (None, None, None);
        table
            .header(height + 2.0, |mut header| {
                for &i in &cols {
                    let (ru, en, _) = COLUMNS[i];
                    let name = t(ru, en);
                    let mark = match self.sorted {
                        Some((c, back)) if c == i => if back { " ▼" } else { " ▲" },
                        _ => "",
                    };
                    let (_, cell) = header.col(|ui| {
                        let weak = ui.visuals().weak_text_color();
                        ui.add(Label::new(RichText::new(format!("{name}{mark}")).strong().color(weak)).truncate());
                        // черта под заголовком, без разрывов между столбцами
                        let r = ui.max_rect();
                        let half = ui.spacing().item_spacing.x;
                        let y = r.top() + height + 0.5;
                        ui.painter().with_clip_rect(ui.ctx().content_rect()).hline((r.left() - half)..=(r.right() + half), y, ui.visuals().widgets.noninteractive.bg_stroke);
                    });
                    if cell.clicked() {
                        sort = Some(i);
                    }
                    // правая кнопка по заголовку: какие столбцы показывать
                    cell.context_menu(|ui| {
                        ui.label(RichText::new(t("Столбцы", "Columns")).weak());
                        let mask = SHOWN.load(Ordering::Relaxed);
                        for (c, (ru, en, _)) in COLUMNS.iter().enumerate() {
                            let mut on = mask & (1 << c) != 0;
                            let fixed = ALWAYS.contains(&c);
                            let label = if c == 0 { t("★ Избранное", "★ Favorites") } else { t(ru, en) };
                            if ui.add_enabled(!fixed, egui::Checkbox::new(&mut on, label)).changed() {
                                toggle_column(c);
                            }
                        }
                    });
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
                    let (size, added) = (size_text(b.size), date_text(b.added));
                    let texts: [&str; 12] = [star, &b.author, &b.title, &b.year, &pages, series.trim_end(), shown(&b.section), language_name(&b.lang), unquoted(&b.publisher), &b.translator, &size, &added];
                    for &c in &cols {
                        row.col(|ui| {
                            ui.add(Label::new(texts[c]).truncate());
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
                        if crate::voice::program().is_some() {
                            item(ui, read_name(), Action::ReadAloud);
                        }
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
    fn small_helpers() {
        assert_eq!(unquoted("\"Азбука-классика\""), "Азбука-классика");
        assert_eq!(unquoted("«Азбука»"), "Азбука");
        assert_eq!(unquoted("Издательство «Мир»"), "Издательство «Мир»");
        assert_eq!(date_text(0.0), "");
        assert_eq!(date_text(1_766_448_000.0), "2025-12-23");
        assert_eq!(date_text(951_782_400.0), "2000-02-29");
    }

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
