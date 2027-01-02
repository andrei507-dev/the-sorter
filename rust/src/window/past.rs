//! Окно «История сортировок»: слева сортировки, новые сверху, справа — что дала каждая.

use crate::look::{accent, Look};
use crate::scan_list::{self, Mark};
use crate::{gb, spaced};
use chrono::{DateTime, Local};
use eframe::egui::{self, Align2, FontId, Label, RichText, ScrollArea, TextStyle};
use fb2sorter::history::{self, Part, Sort};
use fb2sorter::lang::t;
use fb2sorter::tr;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};

/// «02.01.2027» или с временем. Номер сортировки — время в миллисекундах.
pub fn day(id: i64, time: bool) -> String {
    let form = if time { "%d.%m.%Y, %H:%M" } else { "%d.%m.%Y" };
    DateTime::from_timestamp_millis(id).map_or(String::new(), |d| d.with_timezone(&Local).format(form).to_string())
}

pub struct Past {
    sorts: Vec<Sort>,
    loading: Option<Receiver<Result<Vec<Sort>, String>>>, // внешний диск может просыпаться несколько секунд
    error: Option<String>,
    pub find: String,
    asked: Option<String>, // для какого запроса собраны списки ниже
    shown: Vec<usize>,
    chosen: usize, // номер в sorts
    parts: Vec<usize>,
}

fn plain(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

fn fits(name: &str, words: &[String]) -> bool {
    let name = plain(name);
    words.iter().all(|w| name.contains(w))
}

/// Путь, у которого вместо начала «…»: конец важнее, там имя папки.
fn short_path(ui: &egui::Ui, path: &str, font: &FontId, width: f32) -> String {
    let wide = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), egui::Color32::WHITE).size().x > width;
    let mut shown = path.to_string();
    let mut rest = path;
    while wide(&shown) {
        let Some(i) = rest.find(['\\', '/']) else { break };
        rest = &rest[i + 1..];
        shown = format!("…{}{rest}", std::path::MAIN_SEPARATOR);
    }
    shown
}

/// Части сортировки, подходящие к запросу. Подошла сама папка источника — видны все.
fn matching(s: &Sort, words: &[String]) -> Vec<usize> {
    let some: Vec<usize> = (0..s.parts.len()).filter(|&i| fits(&s.parts[i].name, words)).collect();
    if some.is_empty() && fits(&s.source, words) { (0..s.parts.len()).collect() } else { some }
}

impl Past {
    pub fn open(ctx: &egui::Context, library: &Path) -> Self {
        let (send, loading) = channel();
        let (library, ctx) = (library.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(history::load(&library).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        Past { sorts: vec![], loading: Some(loading), error: None, find: String::new(), asked: None, shown: vec![], chosen: 0, parts: vec![] }
    }

    fn receive(&mut self) {
        let Some(answer) = self.loading.as_ref().and_then(|l| l.try_recv().ok()) else { return };
        self.loading = None;
        self.asked = None;
        match answer {
            Ok(sorts) => self.sorts = sorts,
            Err(e) => self.error = Some(e),
        }
    }

    fn select(&mut self) {
        if self.asked.as_ref() == Some(&self.find) {
            return;
        }
        let words: Vec<String> = plain(&self.find).split_whitespace().map(String::from).collect();
        self.shown = (0..self.sorts.len()).filter(|&i| fits(&self.sorts[i].source, &words) || self.sorts[i].parts.iter().any(|p| fits(&p.name, &words))).collect();
        if !self.shown.contains(&self.chosen) {
            self.chosen = self.shown.first().copied().unwrap_or(0);
        }
        self.parts = self.sorts.get(self.chosen).map_or(vec![], |s| matching(s, &words));
        self.asked = Some(self.find.clone());
    }

    /// true — окно закрыли.
    pub fn ui(&mut self, ctx: &egui::Context, look: Look) -> bool {
        self.receive();
        self.select();
        let screen = ctx.content_rect().size();
        let (w, h) = ((screen.x - 80.0).clamp(400.0, 1100.0), (screen.y - 90.0).clamp(300.0, 760.0));
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("history")).show(ctx, |ui| {
            ui.set_width(w);
            ui.heading(t("История сортировок", "Sorting history"));
            ui.add_space(8.0);
            if !self.sorts.is_empty() {
                crate::field::search(ui, &mut self.find, "history", t("Имя архива или папки", "Name of an archive or a folder"));
                ui.add_space(8.0);
            }
            let bottom = ui.spacing().interact_size.y + 30.0;
            let size = egui::vec2(w, (h - ui.min_rect().height() - bottom).max(120.0));
            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.set_min_size(size);
                let text = if self.loading.is_some() {
                    Some(t("Читаю историю…", "Reading the history…").to_string())
                } else if let Some(e) = &self.error {
                    Some(tr!("Историю не удалось прочитать: {e}", "The history could not be read: {e}"))
                } else if self.sorts.is_empty() {
                    Some(t("Здесь появятся ваши сортировки: когда и какие папки и архивы добавлены в эту библиотеку.\n\nИстория ведётся с версии 1.24, более ранних сортировок в ней нет. Пробные прогоны не записываются.", "Your sortings will appear here: when and which folders and archives were added to this library.\n\nThe history is kept since version 1.24, earlier sortings are not in it. Dry runs are not recorded.").to_string())
                } else if self.shown.is_empty() {
                    Some(t("Такого архива или папки в истории нет.", "There is no such archive or folder in the history.").to_string())
                } else {
                    None
                };
                if let Some(text) = text {
                    ui.add(Label::new(RichText::new(text).weak()).wrap());
                    return;
                }
                let gap = 14.0;
                ui.spacing_mut().item_spacing.x = gap;
                let left = ((w - gap) * 0.38).floor();
                ui.allocate_ui_with_layout(egui::vec2(left, size.y), egui::Layout::top_down(egui::Align::Min), |ui| self.sorts_ui(ui, look));
                ui.allocate_ui_with_layout(egui::vec2(w - gap - left, size.y), egui::Layout::top_down(egui::Align::Min), |ui| self.parts_ui(ui, look));
            });
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                close = ui.add(look.main_button(t("Закрыть", "Close"))).clicked();
            });
        });
        close || modal.should_close()
    }

    fn sorts_ui(&mut self, ui: &mut egui::Ui, look: Look) {
        let (body, small) = (ui.text_style_height(&TextStyle::Body), ui.text_style_height(&TextStyle::Body) * 0.82);
        let height = body + 2.0 * small + 22.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut picked = None;
        ScrollArea::vertical().id_salt("sorts").auto_shrink(false).show_rows(ui, height, self.shown.len(), |ui, range| {
            for n in range {
                let i = self.shown[n];
                let s = &self.sorts[i];
                let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
                let mark = if look.is_modern() { accent().color } else { ui.visuals().selection.stroke.color };
                let back = rect.shrink2(egui::vec2(0.0, 2.0));
                if i == self.chosen {
                    ui.painter().rect_filled(back, 6.0, mark.gamma_multiply(0.22));
                } else if response.hovered() {
                    ui.painter().rect_filled(back, 6.0, mark.gamma_multiply(0.08));
                }
                let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
                let mut y = rect.top() + 8.0;
                let when = if s.whole { day(s.id, true) } else { tr!("{} · не до конца", "{} · not finished", day(s.id, true)) };
                let lines = [(when, body, text), (short_path(ui, &s.source, &FontId::proportional(small * 0.78), rect.width() - 20.0), small, weak), (scan_list::counts(s.of(), false), small, weak)];
                for (line, size, color) in lines {
                    let mut job = egui::text::LayoutJob::simple_singleline(line, FontId::proportional(size * 0.78), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 20.0);
                    let galley = ui.painter().layout_job(job);
                    ui.painter().galley(egui::pos2(rect.left() + 10.0, y), galley, color);
                    y += size + 3.0;
                }
                if response.on_hover_text(&s.source).clicked() {
                    picked = Some(i);
                }
            }
        });
        if let Some(i) = picked {
            self.chosen = i;
            self.asked = None;
        }
    }

    fn parts_ui(&self, ui: &mut egui::Ui, look: Look) {
        let Some(s) = self.sorts.get(self.chosen) else { return };
        ui.add(Label::new(RichText::new(&s.source).strong()).selectable(true).truncate()).on_hover_text(&s.source);
        let [.., errors] = s.of();
        let mut text = tr!("Книг в источнике: {}", "Books in the source: {}", spaced(s.books()));
        if !s.whole {
            text += t(". Сортировка остановилась раньше.", ". The sorting stopped before the end.");
        } else if errors == 0 {
            text += t(". Ошибок нет.", ". No errors.");
        }
        ui.add(Label::new(RichText::new(text).weak()).truncate());
        ui.add_space(4.0);
        let height = ui.text_style_height(&TextStyle::Body) + 12.0;
        look.card(ui).inner_margin(6.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt(("parts", s.id)).auto_shrink(false).show_rows(ui, height, self.parts.len(), |ui, range| {
                for n in range {
                    part_row(ui, &s.parts[self.parts[n]], height);
                }
            });
        });
    }
}

fn part_row(ui: &mut egui::Ui, p: &Part, height: f32) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let (good, bad) = scan_list::colors(ui);
    let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let [.., errors] = p.of;
    let (mark, color) = match p.done() {
        0 => (Mark::Dot, weak),
        n if n == errors => (Mark::Cross, bad),
        n if n < p.books => (Mark::Dot, weak),
        _ => (Mark::Check, good),
    };
    let size = height - 12.0;
    scan_list::paint_mark(ui, egui::pos2(rect.left() + 8.0 + size / 2.0, rect.center().y), size, mark, color);
    let note = if p.done() == 0 {
        t("не дошла очередь", "not reached").to_string()
    } else if p.done() < p.books {
        tr!("{} из {} · {}", "{} of {} · {}", spaced(p.done()), spaced(p.books), scan_list::counts(p.of, false))
    } else {
        scan_list::counts(p.of, false)
    };
    let font = FontId::proportional(ui.text_style_height(&TextStyle::Body) * 0.72);
    let color = if errors > 0 { bad } else { weak };
    let note_at = ui.painter().text(egui::pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, &note, font, color);
    let left = rect.left() + 16.0 + size;
    let name = if p.folder { tr!("Папка «{}»", "Folder “{}”", p.name) } else { p.name.clone() };
    let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), TextStyle::Body.resolve(ui.style()), text);
    job.wrap = egui::text::TextWrapping::truncate_at_width((note_at.left() - left - 12.0).max(40.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, text);
    response.on_hover_text(format!("{name}\n{}\n{note}", tr!("книг {}, размер {}", "books {}, size {}", spaced(p.books), gb(p.size as i64))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_picks_sorts_and_parts() {
        let part = |name: &str| Part { name: name.into(), books: 1, ..Default::default() };
        let sort = |id, source: &str, names: &[&str]| Sort { id, source: source.into(), whole: true, parts: names.iter().map(|n| part(n)).collect() };
        let (_s, loading) = channel();
        let mut p = Past {
            sorts: vec![sort(2, r"D:\Новые", &["Ёлка.zip", "б.zip"]), sort(1, r"E:\Архив", &["в.zip"])],
            loading: Some(loading), error: None, find: String::new(), asked: None, shown: vec![], chosen: 0, parts: vec![],
        };
        p.select();
        assert_eq!((p.shown.len(), p.parts.len()), (2, 2));
        p.find = "елка".into();
        p.select();
        assert_eq!((&p.shown[..], &p.parts[..]), (&[0][..], &[0][..]));
        p.find = "архив".into(); // подошла папка: видно всё, что в ней было
        p.select();
        assert_eq!((&p.shown[..], p.chosen, p.parts.len()), (&[1][..], 1, 1));
        p.find = "нет такого".into();
        p.select();
        assert!(p.shown.is_empty());
    }
}
