//! Справка: отдельное окно, которое можно держать открытым рядом с программой.
//! Текст лежит в help.txt и help_en.txt, разделы в них идут в одном порядке: «=== » — раздел, «# » — подзаголовок, «- » — пункт, остальное — абзац.

use fb2sorter::lang::t;
use crate::look::Look;
use eframe::egui::{self, FontFamily, Label, Panel, RichText, ScrollArea};

const RUSSIAN: &str = include_str!("help.txt");
const ENGLISH: &str = include_str!("help_en.txt");

#[derive(Default)]
pub struct Help {
    open: bool,
    topic: usize,
}

fn topics() -> impl Iterator<Item = (&'static str, &'static str)> {
    split(t(RUSSIAN, ENGLISH))
}

fn split(text: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    text.split("=== ").skip(1).map(|t| t.split_once('\n').unwrap_or((t, ""))).map(|(name, body)| (name.trim(), body))
}

impl Help {
    /// Открывает справку на разделе текущей вкладки.
    pub fn show_topic(&mut self, ctx: &egui::Context, name: &str) {
        if self.open {
            ctx.send_viewport_cmd_to(Self::id(), egui::ViewportCommand::Focus);
            return;
        }
        self.open = true;
        self.topic = topics().position(|t| t.0 == name).unwrap_or(0);
    }

    fn id() -> egui::ViewportId {
        egui::ViewportId::from_hash_of("help")
    }

    pub fn ui(&mut self, ctx: &egui::Context, look: Look) {
        if !self.open {
            return;
        }
        let window = egui::ViewportBuilder::default().with_title(t("Справка — Сортировщик fb2", "Help — The Sorter")).with_inner_size([940.0, 680.0]);
        ctx.show_viewport_immediate(Self::id(), window, |ui, _| {
            if ui.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                self.open = false;
            }
            self.contents(ui, look);
        });
    }

    fn contents(&mut self, ui: &mut egui::Ui, look: Look) {
        Panel::left("topics").resizable(true).default_size(250.0).show(ui, |ui| {
            ui.add_space(6.0);
            for (i, (name, _)) in topics().enumerate() {
                ui.selectable_value(&mut self.topic, i, name);
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let Some((name, body)) = topics().nth(self.topic) else { return };
            look.card(ui).inner_margin(14.0).show(ui, |ui| {
                ScrollArea::vertical().id_salt(name).auto_shrink(false).show(ui, |ui| {
                    let title = |s: &str| RichText::new(s).family(FontFamily::Name("title".into()));
                    let put = |ui: &mut egui::Ui, t: RichText| ui.add(Label::new(t).selectable(true).wrap());
                    put(ui, title(name).heading());
                    for line in body.lines().filter(|l| !l.trim().is_empty()) {
                        let with_version;
                        let line = if line.contains("{version}") {
                            with_version = line.replace("{version}", env!("CARGO_PKG_VERSION"));
                            with_version.as_str()
                        } else {
                            line
                        };
                        if let Some(head) = line.strip_prefix("# ") {
                            ui.add_space(8.0);
                            put(ui, title(head));
                        } else if let Some(item) = line.strip_prefix("- ") {
                            ui.horizontal_top(|ui| {
                                ui.label("•");
                                put(ui, item.into());
                            });
                        } else {
                            put(ui, line.into());
                        }
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_tab_has_a_topic() {
        let names = |text| super::split(text).map(|t| t.0).collect::<Vec<_>>();
        let (ru, en) = (names(super::RUSSIAN), names(super::ENGLISH));
        for n in [("Сортировка", "Sorting"), ("Поиск", "Search"), ("Избранное", "Favorites"), ("Вид", "View")] {
            let at = ru.iter().position(|x| *x == n.0).expect(n.0);
            assert_eq!(en[at], n.1);
        }
        assert_eq!(ru.len(), en.len());
        for text in [super::RUSSIAN, super::ENGLISH] {
            assert!(super::split(text).all(|(_, body)| body.len() > 100));
        }
    }
}
