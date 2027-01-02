//! Список просмотра источника: что уже просмотрено, что открыто сейчас и что впереди.

use crate::look::{accent, Look};
use crate::{gb, spaced};
use eframe::egui::{self, Align2, Color32, FontId, Rect, ScrollArea, Stroke};
use fb2sorter::lang::t;
use fb2sorter::source::{Row, Source};
use fb2sorter::tr;
use std::time::{Duration, Instant};

/// Просмотр короче этого не показываем: список только мелькнул бы.
const WORTH: Duration = Duration::from_millis(600);
/// Показанный список остаётся на экране хотя бы столько.
const LINGER: Duration = Duration::from_millis(1800);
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

pub struct ScanList {
    view: View,
    since: Instant,
    shown: Option<Instant>,
    offset: f32,
    touched: Option<Instant>, // когда прокручивали рукой
}

impl ScanList {
    pub fn new(view: View) -> Self {
        ScanList { view, since: Instant::now(), shown: None, offset: 0.0, touched: None }
    }

    pub fn update(&mut self, view: View) {
        self.view = view;
    }

    /// Пора ли показать. Просмотр, который вот-вот закончится, уже не показываем.
    pub fn worth(&mut self) -> bool {
        let waiting = self.view.opened < self.view.archives;
        if self.shown.is_none() && waiting && self.view.share < 0.85 && self.since.elapsed() >= WORTH {
            self.shown = Some(Instant::now());
        }
        self.shown.is_some()
    }

    /// Сортировка уже идёт, и список успели рассмотреть.
    pub fn seen_enough(&self) -> bool {
        self.shown.is_none_or(|s| s.elapsed() >= LINGER)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, look: Look) {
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
                self.row(ui, look, n, height);
            }
        });
        let now = out.state.clamped_offset().y;
        if (now - self.offset).abs() > 1.0 {
            self.touched = Some(Instant::now());
        }
        self.offset = now;
    }

    fn row(&self, ui: &mut egui::Ui, look: Look, n: usize, height: f32) {
        let r = &self.view.rows[n];
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
        let active = n == self.view.current && !r.ready();
        let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        let dark = ui.visuals().dark_mode;
        let (good, bad) = if dark {
            (Color32::from_rgb(0x7f, 0xd1, 0xa8), Color32::from_rgb(0xf0, 0x8a, 0x80))
        } else {
            (Color32::from_rgb(0x1d, 0x7a, 0x4f), Color32::from_rgb(0xb8, 0x3a, 0x2e))
        };
        let mark = if look.is_modern() { accent().color } else { ui.visuals().selection.stroke.color };
        if active {
            ui.painter().rect_filled(rect.shrink2(egui::vec2(0.0, 1.0)), 6.0, mark.gamma_multiply(0.14));
        }
        let size = height - 12.0;
        let center = egui::pos2(rect.left() + 10.0 + size / 2.0, rect.center().y);
        let broken = !r.folder && r.broken > 0;
        let s = size / 16.0;
        let at = |x: f32, y: f32| center + egui::vec2(x * s, y * s);
        if active {
            egui::Spinner::new().size(size * 0.8).color(mark).paint_at(ui, Rect::from_center_size(center, egui::Vec2::splat(size * 0.8)));
        } else if broken {
            let line = Stroke::new(2.0 * s, bad);
            ui.painter().line_segment([at(-4.0, -4.0), at(4.0, 4.0)], line);
            ui.painter().line_segment([at(4.0, -4.0), at(-4.0, 4.0)], line);
        } else if r.ready() {
            ui.painter().add(egui::Shape::line(vec![at(-5.5, 0.5), at(-1.5, 4.5), at(6.0, -4.5)], Stroke::new(2.0 * s, good)));
        } else {
            ui.painter().circle_filled(center, 1.8 * s, weak.gamma_multiply(0.6));
        }

        let font = FontId::proportional(ui.text_style_height(&egui::TextStyle::Body) * 0.78);
        let (note, color) = if broken {
            (t("не открывается", "cannot be opened").to_string(), bad)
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
        let note = ui.painter().text(egui::pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, note, font, color);

        let left = rect.left() + 20.0 + size;
        let name = if r.folder { tr!("Папка «{}»", "Folder “{}”", r.name) } else { r.name.clone() };
        let color = if active || r.ready() { text } else { weak };
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), egui::TextStyle::Body.resolve(ui.style()), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((note.left() - left - 16.0).max(40.0));
        let galley = ui.painter().layout_job(job);
        let cut = galley.elided;
        ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, color);
        if cut {
            response.on_hover_text(name);
        }
    }
}
