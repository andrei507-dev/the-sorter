//! Снимок окна для проверки без мышки:
//! --shot файл.bmp [--tab sort|favorites] [--query слова] [--genre жанр] [--series серия] [--look dark|light|usual] [--accent amber]
//! [--hover x,y] навести мышь, [--history] открыть историю, [--find текст] и искать в ней, [--start] начать сортировку, [--during] снять, не дожидаясь её конца, [--dry] пробный прогон, [--stop-after секунд] остановить, [--wait секунд] ждать до снимка,
//! [--lang en] язык, [--help-page] открыть справку, [--mark строк] выбрать несколько книг, [--edit] открыть «Исправить», [--new-genre название], [--right x,y] и щёлкнуть правой кнопкой, [--sift] открыть разбор «Прочего», [--adult] собрать «18+», [--dupes] убрать повторы, [--carry] и перенести книги, [--hide] скрыть «18+», [--colors] открыть выбор цветов, [--menu] показать содержимое меню «Вид».

use fb2sorter::lang::t;
use crate::colors::Colors;
use crate::search::Side;
use crate::worker::Ask;
use crate::{look, Tab, Window};
use eframe::egui;
use fb2sorter::index::Filter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Shot {
    path: PathBuf,
    frames: u32,
    ready: Instant,
    sorting: bool, // снимок после конца сортировки
    stop_at: Option<Instant>,
}

impl Window {
    pub fn prepare_shot(&mut self, ctx: &egui::Context) {
        let args: Vec<String> = std::env::args().collect();
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let Some(path) = value("--shot") else { return };
        let wait = value("--wait").and_then(|s| s.parse().ok()).unwrap_or(0);
        let start = args.iter().any(|a| a == "--start");
        let sorting = start && !args.iter().any(|a| a == "--during");
        let after = value("--stop-after").and_then(|s| s.parse().ok());
        self.sort.dry = args.iter().any(|a| a == "--dry");
        self.shot = Some(Shot {
            path: path.into(),
            frames: 0,
            ready: Instant::now() + Duration::from_secs(wait),
            sorting,
            stop_at: after.map(|s| Instant::now() + Duration::from_secs(s)),
        });
        if let Some(a) = value("--accent") {
            self.set.save(&[("accent", a)]);
            self.look.apply(ctx, &self.set);
        }
        if let Some(look) = value("--look").and_then(|l| look::by_key(&l)) {
            self.look = look;
            look.apply(ctx, &self.set);
        }
        if let Some(l) = value("--lang") {
            self.set_language(ctx, l == "en");
        }
        if args.iter().any(|a| a == "--help-page") {
            ctx.set_embed_viewports(!args.iter().any(|a| a == "--apart")); // на снимок попадает только главное окно
            self.help.show_topic(ctx, t("Поиск", "Search"));
        }
        self.edit_shot = args.iter().any(|a| a == "--edit");
        self.sift_shot = args.iter().any(|a| a == "--sift" || a == "--adult" || a == "--dupes");
        if args.iter().any(|a| a == "--hide") {
            self.hide_adult(true);
        }
        self.menu_shot = args.iter().any(|a| a == "--menu");
        if args.iter().any(|a| a == "--colors") {
            self.colors = Some(Colors::new(&self.set));
        }
        match value("--tab").as_deref() {
            Some("sort") => self.tab = Tab::Sort,
            Some("favorites") => self.tab = Tab::Favorites,
            _ => {
                self.search.filter =
                    Filter { query: value("--query").unwrap_or_default(), section: value("--genre"), series: value("--series"), letter: None };
                if self.search.filter.series.is_some() {
                    self.search.side = Side::Series;
                }
                self.send(Ask::Find(self.search.filter.clone()));
            }
        }
        if args.iter().any(|a| a == "--history") {
            let mut past = crate::past::Past::open(ctx, &self.sort.library_path());
            past.find = value("--find").unwrap_or_default();
            self.sort.past = Some(past);
        }
        if start {
            self.sort.start(ctx, &mut self.set, true);
        }
    }

    /// Щелчок правой кнопкой для снимка с открытым меню.
    pub fn shot_click(&self, input: &mut egui::RawInput) {
        let Some(n) = self.shot.as_ref().map(|s| s.frames) else { return };
        let args: Vec<String> = std::env::args().collect();
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)?.split_once(','));
        if let Some((x, y)) = value("--hover").filter(|_| n == 1) {
            input.events.push(egui::Event::PointerMoved(egui::pos2(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0))));
        }
        let Some((x, y)) = args.iter().position(|a| a == "--right").and_then(|i| args.get(i + 1)?.split_once(',')) else { return };
        let pos = egui::pos2(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
        input.events.push(egui::Event::PointerMoved(pos));
        if n == 8 || n == 10 {
            let button = egui::PointerButton::Secondary;
            input.events.push(egui::Event::PointerButton { pos, button, pressed: n == 8, modifiers: Default::default() });
        }
    }

    pub fn take_shot(&mut self, ctx: &egui::Context) {
        let busy = match self.tab {
            Tab::Search => !self.search.answered,
            Tab::Favorites => self.fav_list.status.is_empty(),
            Tab::Sort => false,
        };
        let ready = self.shot.as_ref().is_some_and(|s| Instant::now() >= s.ready);
        if !busy && ready && std::mem::take(&mut self.edit_shot) {
            let args: Vec<String> = std::env::args().collect();
            if let Some(n) = args.iter().position(|a| a == "--mark").and_then(|i| args.get(i + 1)?.parse().ok()) {
                self.search.list.pick(n, false, true);
            }
            self.act(crate::list::Action::Edit, self.search.list.current().cloned());
            if let (Some(d), Some(i)) = (&mut self.edit, args.iter().position(|a| a == "--new-genre")) {
                d.new_genre = args.get(i + 1).cloned();
            }
        }
        if !busy && ready && std::mem::take(&mut self.sift_shot) {
            if std::env::args().any(|a| a == "--dupes") {
                let (dialog, ask) = crate::sift::Sift::new_dupes();
                self.sift = Some(dialog);
                self.send(ask);
            } else if std::env::args().any(|a| a == "--adult") {
                let (dialog, ask) = crate::sift::Sift::new_adult();
                self.sift = Some(dialog);
                self.send(ask);
            } else {
                self.search.sift = true;
            }
        }
        if std::env::args().any(|a| a == "--carry") {
            if let Some(ask) = self.sift.as_mut().and_then(|s| s.start()) {
                self.send(ask);
            }
        }
        let busy = busy || self.sift.as_ref().is_some_and(|s| s.working());
        let Some(shot) = &mut self.shot else { return };
        ctx.request_repaint();
        if shot.stop_at.is_some_and(|t| Instant::now() > t) {
            shot.stop_at = None;
            self.sort.stop();
        }
        let early = Instant::now() < shot.ready;
        if busy || early || (shot.sorting && self.sort.running()) {
            return;
        }
        shot.frames += 1;
        let last = if std::env::args().any(|a| a == "--hover") { 120 } else { 20 }; // подсказка появляется не сразу
        if shot.frames == last {
            let (path, ctx2) = (shot.path.clone(), ctx.clone());
            let _ = std::fs::write(path.with_extension("log"), self.sort.log());
            let save = egui::ScreenshotCallback::new(move |image| {
                let _ = save_bmp(&path, &image);
                ctx2.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(save));
        }
    }
}

fn save_bmp(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let [w, h] = image.resolution();
    let mut out = b"BM".to_vec();
    for n in [54 + w * h * 4, 0, 54, 40, w, h] {
        out.extend((n as u32).to_le_bytes());
    }
    out.extend([1, 0, 32, 0]);
    out.extend([0; 24]);
    for row in image.pixels().chunks(w).rev() {
        out.extend(row.iter().flat_map(|c| [c.b(), c.g(), c.r(), 255]));
    }
    std::fs::write(path, out)
}
