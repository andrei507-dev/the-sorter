//! Окошко «Свои цвета…» для привычного вида.

use crate::look::{color, Look, DEFAULT_COLORS};
use crate::settings::Settings;
use eframe::egui::{self, Align, Color32, RichText};

const LABELS: [&str; 3] = ["Фон списков и полей", "Цвет текста", "Фон выбранной строки"];
const PRESETS: [(&str, [&str; 3]); 4] = [
    ("Светлая", DEFAULT_COLORS),
    ("Бумага", ["#f6efdf", "#3b2f1e", "#e8d6a8"]),
    ("Зелёная", ["#e6f2e6", "#1f3320", "#bfdcbf"]),
    ("Тёмная", ["#263343", "#e4edf5", "#3f5a78"]),
];
const KEYS: [&str; 3] = ["bg", "fg", "sel"];

pub struct Colors([Color32; 3]);

impl Colors {
    pub fn new(set: &Settings) -> Self {
        Colors(std::array::from_fn(|i| color(set.get(KEYS[i]), DEFAULT_COLORS[i])))
    }

    pub fn save(&self, set: &mut Settings) {
        let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        set.save(&[0, 1, 2].map(|i| (KEYS[i], hex(self.0[i]))));
    }

    /// Some(true) — применить, Some(false) — оставить как было.
    pub fn ui(&mut self, ctx: &egui::Context, look: Look) -> Option<bool> {
        let mut answer = None;
        let shown = egui::Modal::new(egui::Id::unique("colors")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading("Свои цвета");
            ui.add_space(8.0);
            for (c, label) in self.0.iter_mut().zip(LABELS) {
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgba(c);
                    ui.label(label);
                });
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Готовые:");
                for (name, set) in PRESETS {
                    if ui.button(name).clicked() {
                        self.0 = set.map(|c| color(None, c));
                    }
                }
            });
            ui.add_space(8.0);
            let [bg, fg, sel] = self.0;
            egui::Frame::new().fill(bg).stroke((1.0, Color32::GRAY)).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Азимов Айзек — Основание (1951)").color(fg));
                ui.label(RichText::new("Выбранная строка списка").color(fg).background_color(sel));
            });
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Отмена").clicked() {
                    answer = Some(false);
                }
                if ui.add(look.main_button("Применить")).clicked() {
                    answer = Some(true);
                }
            });
        });
        answer.or(shown.should_close().then_some(false))
    }
}
