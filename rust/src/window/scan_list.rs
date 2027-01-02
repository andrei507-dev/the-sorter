//! Список архивов и папок источника: сначала что просмотрено, потом сколько книг из каждого разложено.

use crate::look::{accent, Look};
use crate::{gb, spaced};
use eframe::egui::{self, Align2, Color32, FontId, Rect, ScrollArea, Stroke};
pub use fb2sorter::history::Outcome;
use fb2sorter::lang::t;
use fb2sorter::source::{Row, Source};
use fb2sorter::tr;
use std::time::{Duration, Instant};

/// Просмотр короче этого не показываем: список только мелькнул бы.
const WORTH: Duration = Duration::from_millis(600);
/// Числа меняются не чаще: иначе их не прочитать.
const CALM: Duration = Duration::from_millis(200);
/// Столько ждём после прокрутки рукой, потом снова следим за текущей строкой.
const REST: Duration = Duration::from_secs(4);

/// Что известно об источнике на эту минуту.
#[derive(Clone)]
pub struct View {
    pub folders: usize,
    pub books: usize,
    pub size: u64,
    pub archives: usize,
    pub opened: usize,
    pub share: f32,
    rows: Vec<Row>,
    current: usize,
}

impl View {
    pub fn of(s: &Source) -> Self {
        View { folders: s.folders, books: s.books, size: s.size, archives: s.archives, opened: s.opened, share: s.share, rows: s.rows.clone(), current: s.current }
    }

    /// Папки обойдены, открываются архивы.
    pub fn inside(&self) -> bool {
        !self.rows.is_empty()
    }
}

/// Книги одной строки, с которыми уже разобрались.
#[derive(Clone, Copy, Default)]
struct Tally {
    done: usize,
    of: [usize; 4], // по порядку Outcome
}

pub struct ScanList {
    view: View,
    tally: Vec<Tally>, // пусто, пока сортировка не началась
    drawn: Vec<Tally>, // что сейчас на экране
    drawn_at: Instant,
    since: Instant,
    shown: bool,
    offset: f32,
    touched: Option<Instant>, // когда прокручивали рукой
}

impl ScanList {
    pub fn new(view: View) -> Self {
        let now = Instant::now();
        ScanList { view, tally: vec![], drawn: vec![], drawn_at: now, since: now, shown: false, offset: 0.0, touched: None }
    }

    pub fn update(&mut self, view: View) {
        self.view = view;
    }

    /// С одной книгой разобрались.
    pub fn book(&mut self, row: usize, outcome: Outcome) {
        if self.tally.is_empty() {
            self.tally = vec![Tally::default(); self.view.rows.len()];
            self.drawn = self.tally.clone();
            self.since = Instant::now();
        }
        let Some(t) = self.tally.get_mut(row) else { return };
        t.done += 1;
        t.of[outcome as usize] += 1;
        if self.view.current != row {
            self.view.current = row;
            self.drawn_at = self.since; // новая строка видна сразу
        }
    }

    fn sorting(&self) -> bool {
        !self.tally.is_empty()
    }

    /// Пора ли показать. Работу, которая вот-вот закончится, уже не показываем.
    pub fn worth(&mut self) -> bool {
        if !self.shown && self.since.elapsed() >= WORTH {
            let share = if self.sorting() {
                let all: usize = self.view.rows.iter().map(items).sum();
                self.tally.iter().map(|t| t.done).sum::<usize>() as f32 / all.max(1) as f32
            } else if self.view.opened < self.view.archives {
                self.view.share
            } else {
                1.0
            };
            self.shown = share < 0.85;
        }
        self.shown
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, look: Look, dry: bool) {
        if self.drawn_at.elapsed() >= CALM {
            self.drawn.clone_from(&self.tally);
            self.drawn_at = Instant::now();
        }
        let height = ui.text_style_height(&egui::TextStyle::Body) + 12.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = self.view.rows.len();
        let visible = ui.available_height();
        let end = (rows as f32 * height - visible).max(0.0);
        let follow = self.touched.is_none_or(|t| t.elapsed() >= REST);
        let mut area = ScrollArea::vertical().id_salt("scan").auto_shrink(false);
        if follow {
            // текущая строка держится чуть выше середины, список подъезжает плавно
            let goal = ((self.view.current as f32 + 0.5) * height - visible * 0.45).clamp(0.0, end);
            let step = 1.0 - (-ui.input(|i| i.stable_dt).min(0.1) * 9.0).exp();
            self.offset += (goal - self.offset) * step;
            if (goal - self.offset).abs() < 0.5 {
                self.offset = goal;
            } else {
                ui.ctx().request_repaint();
            }
            area = area.vertical_scroll_offset(self.offset);
        }
        let out = area.show_rows(ui, height, rows, |ui, range| {
            for n in range {
                self.row(ui, look, n, height, dry);
            }
        });
        let now = out.state.clamped_offset().y;
        if (now - self.offset).abs() > 1.0 {
            self.touched = Some(Instant::now());
        }
        self.offset = now;
    }

    fn row(&self, ui: &mut egui::Ui, look: Look, n: usize, height: f32, dry: bool) {
        let r = &self.view.rows[n];
        let tally = self.drawn.get(n).copied();
        let ready = tally.map_or(r.ready(), |t| t.done >= items(r));
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
        let active = n == self.view.current && !ready;
        let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        let (good, bad) = colors(ui);
        let mark = if look.is_modern() { accent().color } else { ui.visuals().selection.stroke.color };
        if active {
            let back = rect.shrink2(egui::vec2(0.0, 1.0));
            ui.painter().rect_filled(back, 6.0, mark.gamma_multiply(0.14));
            if let Some(t) = tally {
                // сама строка заполняется, как полоска
                let id = egui::Id::unique(("scan row", n));
                let part = ui.ctx().animate_value_with_time(id, t.done as f32 / items(r).max(1) as f32, 0.2);
                let full = Rect::from_min_max(back.min, egui::pos2(back.left() + back.width() * part, back.bottom()));
                ui.painter().with_clip_rect(full.intersect(ui.clip_rect())).rect_filled(back, 6.0, mark.gamma_multiply(0.16));
            }
        }
        let size = height - 12.0;
        let center = egui::pos2(rect.left() + 10.0 + size / 2.0, rect.center().y);
        let broken = !r.folder && r.broken > 0;
        if active {
            egui::Spinner::new().size(size * 0.8).color(mark).paint_at(ui, Rect::from_center_size(center, egui::Vec2::splat(size * 0.8)));
        } else if broken {
            paint_mark(ui, center, size, Mark::Cross, bad);
        } else if ready {
            paint_mark(ui, center, size, Mark::Check, good);
        } else {
            paint_mark(ui, center, size, Mark::Dot, weak);
        }

        let font = FontId::proportional(ui.text_style_height(&egui::TextStyle::Body) * 0.78);
        let (note, color) = if broken {
            (t("не открывается", "cannot be opened").to_string(), bad)
        } else if let Some(t) = tally {
            (result(r, t, dry), if t.of[Outcome::Error as usize] > 0 { bad } else { weak })
        } else if r.opened == 0 && r.archives > 0 {
            let note = if active { t("просматриваю…", "scanning…").to_string() } else if r.folder { tr!("архивов {}", "archives {}", spaced(r.archives)) } else { String::new() };
            (note, weak)
        } else {
            let mut note = tr!("книг {} · {}", "books {} · {}", spaced(r.books), gb(r.size as i64));
            if r.folder && !r.ready() {
                note = tr!("архивов {} из {} · {note}", "archives {} of {} · {note}", spaced(r.opened), spaced(r.archives));
            }
            if r.broken > 0 {
                note = tr!("не открылось {} · {note}", "not opened {} · {note}", spaced(r.broken));
            }
            (note, if r.broken > 0 { bad } else { weak })
        };
        let note = ui.painter().text(egui::pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, note, font.clone(), color);

        let left = rect.left() + 20.0 + size;
        let name = if r.folder { tr!("Папка «{}»", "Folder “{}”", r.name) } else { r.name.clone() };
        let color = if active || ready { text } else { weak };
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), egui::TextStyle::Body.resolve(ui.style()), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((note.left() - left - 16.0).max(40.0));
        let galley = ui.painter().layout_job(job);
        let (cut, right) = (galley.elided, left + galley.size().x);
        ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, color);
        let mut hint = if cut { name } else { String::new() };
        if let Some(past) = past_note(r) {
            let tag = ui.painter().layout_no_wrap(past.clone(), font, mark);
            let place = Rect::from_min_size(egui::pos2(right + 12.0, rect.center().y - tag.size().y / 2.0 - 2.0), tag.size() + egui::vec2(14.0, 4.0));
            if place.right() + 12.0 < note.left() {
                ui.painter().rect_filled(place, 5.0, mark.gamma_multiply(0.16));
                ui.painter().galley(place.min + egui::vec2(7.0, 2.0), tag, mark);
            } else {
                hint += if hint.is_empty() { "" } else { "\n" };
                hint += &past; // пометка не поместилась
            }
        }
        if !hint.is_empty() {
            response.on_hover_text(hint);
        }
    }
}

/// Зелёный и красный, видные на фоне окна.
pub fn colors(ui: &egui::Ui) -> (Color32, Color32) {
    if ui.visuals().dark_mode {
        (Color32::from_rgb(0x7f, 0xd1, 0xa8), Color32::from_rgb(0xf0, 0x8a, 0x80))
    } else {
        (Color32::from_rgb(0x1d, 0x7a, 0x4f), Color32::from_rgb(0xb8, 0x3a, 0x2e))
    }
}

pub enum Mark {
    Check,
    Cross,
    Dot,
}

pub fn paint_mark(ui: &egui::Ui, center: egui::Pos2, size: f32, mark: Mark, color: Color32) {
    let s = size / 16.0;
    let at = |x: f32, y: f32| center + egui::vec2(x * s, y * s);
    let line = Stroke::new(2.0 * s, color);
    match mark {
        Mark::Check => drop(ui.painter().add(egui::Shape::line(vec![at(-5.5, 0.5), at(-1.5, 4.5), at(6.0, -4.5)], line))),
        Mark::Cross => {
            ui.painter().line_segment([at(-4.0, -4.0), at(4.0, 4.0)], line);
            ui.painter().line_segment([at(4.0, -4.0), at(-4.0, 4.0)], line);
        }
        Mark::Dot => drop(ui.painter().circle_filled(center, 1.8 * s, color.gamma_multiply(0.6))),
    }
}

/// «уже добавлялся 02.01.2027»
fn past_note(r: &Row) -> Option<String> {
    let past = r.past?;
    let when = crate::past::day(past.id, false);
    Some(if r.folder {
        tr!("уже добавлялись: {} из {}", "added before: {} of {}", spaced(r.seen), spaced(r.archives))
    } else if past.whole {
        tr!("уже добавлялся {when}", "already added {when}")
    } else {
        tr!("добавлялся {when}, не до конца", "partly added {when}")
    })
}

/// Сколько книг строки дойдёт до сортировки: неоткрывшийся архив считается за одну.
fn items(r: &Row) -> usize {
    r.books + r.broken
}

/// «1 200 из 28 412 · добавлено 1 100 · повторов 100»
fn result(r: &Row, tally: Tally, dry: bool) -> String {
    if tally.done == 0 {
        return tr!("книг {}", "books {}", spaced(r.books));
    }
    let counts = counts(tally.of, dry);
    if tally.done < items(r) {
        return tr!("{} из {} · {counts}", "{} of {} · {counts}", spaced(tally.done), spaced(items(r)));
    }
    counts
}

/// «повторов 100 · добавлено 1 100»
pub fn counts([added, repeats, skipped, errors]: [usize; 4], dry: bool) -> String {
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(tr!("ошибок {}", "errors {}", spaced(errors)));
    }
    if skipped > 0 {
        parts.push(tr!("пропущено {}", "skipped {}", spaced(skipped)));
    }
    if repeats > 0 {
        parts.push(tr!("повторов {}", "duplicates {}", spaced(repeats)));
    }
    let word = if dry { t("новых", "new") } else { t("добавлено", "added") };
    parts.push(format!("{word} {}", spaced(added)));
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fill_up() {
        let row = |books, broken| Row { books, broken, archives: 1, opened: 1, ..Default::default() };
        let view = View { folders: 1, books: 4, size: 0, archives: 2, opened: 2, share: 1.0, rows: vec![row(3, 0), row(0, 1)], current: 1 };
        let mut list = ScanList::new(view);
        assert!(!list.sorting());
        list.book(0, Outcome::Added);
        list.book(0, Outcome::Repeat);
        assert_eq!((list.view.current, list.tally[0].done), (0, 2));
        assert_eq!(result(&list.view.rows[0], list.tally[0], false), "2 из 3 · повторов 1 · добавлено 1");
        list.book(0, Outcome::Added);
        list.book(1, Outcome::Error);
        assert_eq!(result(&list.view.rows[0], list.tally[0], true), "повторов 1 · новых 2");
        assert!(list.view.rows.iter().zip(&list.tally).all(|(r, t)| t.done == items(r)));
        list.book(9, Outcome::Added); // такой строки нет, и это не беда
    }
}
