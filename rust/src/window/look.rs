//! Вид окна: шрифты, цвета, кнопки.

use crate::place::text_scale;
use crate::settings::Settings;
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const DEFAULT_COLORS: [&str; 3] = ["#ffffff", "#000000", "#cce4f7"]; // фон, текст, выбранная строка

pub fn color(s: Option<&str>, default: &str) -> Color32 {
    s.and_then(|s| Color32::from_hex(s).ok()).unwrap_or_else(|| Color32::from_hex(default).unwrap_or_default())
}

/// Системные шрифты: на Windows Segoe UI, на Mac Arial. Первый для текста, второй для значков, третий для заголовков.
#[cfg(windows)]
const SYSTEM_FONTS: [(&str, &str); 3] = [("segoe", r"C:\Windows\Fonts\segoeui.ttf"), ("symbols", r"C:\Windows\Fonts\seguisym.ttf"), ("title", r"C:\Windows\Fonts\seguisb.ttf")];
#[cfg(not(windows))]
const SYSTEM_FONTS: [(&str, &str); 3] = [
    ("segoe", "/System/Library/Fonts/Supplemental/Arial.ttf"),
    ("symbols", "/Library/Fonts/Arial Unicode.ttf"),
    ("title", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"),
];

/// Системный шрифт; для заголовков он же, но плотнее.
pub fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in SYSTEM_FONTS {
        if let Ok(data) = std::fs::read(file) {
            fonts.font_data.insert(name.into(), egui::FontData::from_owned(data).into());
            if name != "title" {
                let list = fonts.families.entry(FontFamily::Proportional).or_default();
                let at = if name == "segoe" { 0 } else { list.len() };
                list.insert(at, name.into());
            }
        }
    }
    let mut title = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if fonts.font_data.contains_key("title") {
        title.insert(0, "title".into());
    }
    fonts.families.insert(FontFamily::Name("title".into()), title);
    ctx.set_fonts(fonts);
}

/// Вид окна: тёмный, светлый или привычный, с цветами из настроек Сортировщика.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Usual,
    Light,
    Dark,
}

/// Вид, его имя в настройках, название по-русски и по-английски.
pub const LOOKS: [(Look, &str, &str, &str); 3] = [
    (Look::Dark, "dark", "Тёмный", "Dark"),
    (Look::Light, "light", "Светлый", "Light"),
    (Look::Usual, "usual", "Привычный", "Classic"),
];

/// Цвет главной кнопки, полоски и курсора. Здесь только те цвета, что видны и на тёмном, и на светлом.
pub struct Accent {
    pub key: &'static str,
    pub ru: &'static str,
    pub en: &'static str,
    pub color: Color32,
    text: Color32, // надпись на кнопке
}

const INK: Color32 = Color32::from_rgb(0x1a, 0x1d, 0x20);
pub const ACCENTS: [Accent; 4] = [
    Accent { key: "amber", ru: "Янтарный", en: "Amber", color: Color32::from_rgb(0xdd, 0x87, 0x24), text: INK },
    Accent { key: "tangerine", ru: "Мандариновый", en: "Tangerine", color: Color32::from_rgb(0xfe, 0x86, 0x18), text: INK },
    Accent { key: "orange", ru: "Апельсиновый", en: "Orange", color: Color32::from_rgb(0xfc, 0x6d, 0x23), text: INK },
    Accent { key: "pumpkin", ru: "Тыквенный", en: "Pumpkin", color: Color32::from_rgb(0xcc, 0x59, 0x21), text: Color32::WHITE },
];
static CHOSEN: AtomicUsize = AtomicUsize::new(0); // какой из них выбран

pub fn accent() -> &'static Accent {
    &ACCENTS[CHOSEN.load(Ordering::Relaxed)]
}

/// Краски одного вида.
pub struct Palette {
    pub back: &'static str,   // фон окна
    pub side: &'static str,   // боковая панель
    pub field: &'static str,  // списки и поля
    pub text: &'static str,
    pub weak: &'static str,   // второстепенный текст
    pub button: &'static str,
    pub hover: &'static str,
    pub line: &'static str,
}

const FONT: f32 = 16.0;

const LIGHT: Palette = Palette {
    back: "#f7f8f9", side: "#eef0f2", field: "#ffffff", text: "#16181b", weak: "#676d75",
    button: "#e9ecef", hover: "#dfe3e7", line: "#d5dade",
};
const DARK: Palette = Palette {
    back: "#212428", side: "#1a1d20", field: "#2a2e33", text: "#f1f3f5", weak: "#a5acb4",
    button: "#353a40", hover: "#41474e", line: "#3e444b",
};

impl Look {
    pub fn is_modern(self) -> bool {
        self != Look::Usual
    }

    pub fn palette(self) -> &'static Palette {
        if self == Look::Dark { &DARK } else { &LIGHT }
    }

    /// Цвета, размер шрифта и форма кнопок.
    pub fn apply(self, ctx: &egui::Context, set: &Settings) {
        let chosen = ACCENTS.iter().position(|a| Some(a.key) == set.get("accent")).unwrap_or(0);
        CHOSEN.store(chosen, Ordering::Relaxed);
        let accent = accent().color;
        let hex = |s: &str| Color32::from_hex(s).unwrap_or_default();
        let (bg, fg) = (color(set.get("bg"), DEFAULT_COLORS[0]), color(set.get("fg"), DEFAULT_COLORS[1]));
        let dark = if self.is_modern() { self == Look::Dark } else { bg.intensity() < 0.5 };
        ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
        // заголовок окна Windows того же цвета, что и окно
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
        let points = set.get("font_size").and_then(|s| s.parse::<f32>().ok()).unwrap_or(10.0);
        let size = if self.is_modern() {
            FONT * text_scale()
        } else {
            points * 96.0 / 72.0 // пункты Windows -> точки экрана
        };
        let size = (size + font_step(set) as f32).clamp(10.0, 40.0);
        ctx.all_styles_mut(|st| {
            st.text_styles = [
                (TextStyle::Body, FontId::proportional(size)),
                (TextStyle::Button, FontId::proportional(size)),
                (TextStyle::Heading, FontId::proportional(size * 1.2)),
                (TextStyle::Small, FontId::proportional(size * 0.85)),
                (TextStyle::Monospace, FontId::monospace(size)),
            ]
            .into();
            st.spacing.button_padding = egui::vec2(8.0, 4.0);
            st.interaction.selectable_labels = false;
            st.visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            let v = &mut st.visuals;
            if !self.is_modern() {
                v.selection.bg_fill = color(set.get("sel"), DEFAULT_COLORS[2]);
                v.selection.stroke.color = fg;
                v.extreme_bg_color = bg;
                v.override_text_color = Some(fg);
                return;
            }
            let p = self.palette();
            v.panel_fill = hex(p.back);
            v.window_fill = hex(p.field);
            v.window_stroke.color = hex(p.line);
            v.extreme_bg_color = hex(p.field);
            v.override_text_color = Some(hex(p.text));
            v.weak_text_color = Some(hex(p.weak));
            v.selection.bg_fill = hex(p.field).lerp_to_gamma(accent, 0.28); // выбранная строка
            v.faint_bg_color = hex(p.field).lerp_to_gamma(hex(p.text), 0.035); // строки таблицы через одну
            v.selection.stroke = egui::Stroke::new(1.0, accent);
            v.text_cursor.stroke.color = accent;
            v.menu_corner_radius = 7.into();
            let w = &mut v.widgets;
            w.noninteractive.bg_stroke.color = hex(p.line); // разделители
            for (state, fill) in [(&mut w.inactive, p.button), (&mut w.hovered, p.hover), (&mut w.active, p.hover), (&mut w.open, p.hover)] {
                state.bg_fill = hex(fill);
                state.weak_bg_fill = hex(fill);
                state.bg_stroke = egui::Stroke::new(1.0, hex(p.line));
                state.fg_stroke.color = hex(p.text);
                state.corner_radius = 6.into();
                state.expansion = 0.0;
            }
        });
    }

    /// Главная кнопка вкладки.
    pub fn main_button(self, text: &str) -> egui::Button<'_> {
        if self.is_modern() {
            egui::Button::new(egui::RichText::new(text).color(accent().text)).fill(accent().color)
        } else {
            egui::Button::new(text)
        }
    }

    /// Подложка списка и аннотации, в тёмном и светлом виде со скруглёнными углами и тонкой рамкой.
    pub fn card(self, ui: &egui::Ui) -> egui::Frame {
        let v = ui.visuals();
        let card = egui::Frame::new().fill(v.extreme_bg_color);
        if self.is_modern() {
            card.corner_radius(7).stroke(v.widgets.noninteractive.bg_stroke)
        } else {
            card
        }
    }

    /// Полоска хода работы.
    pub fn bar(self, ui: &mut egui::Ui, fraction: f32, width: Option<f32>) {
        let fill = if fraction <= 0.0 {
            Color32::TRANSPARENT // иначе в начале полоски видна точка
        } else if self.is_modern() {
            accent().color
        } else {
            ui.visuals().selection.bg_fill
        };
        let bar = egui::ProgressBar::new(fraction).desired_height(10.0).fill(fill);
        ui.add(bar.desired_width(width.unwrap_or(ui.available_width())));
    }
}

impl Look {
    /// Полоска, пока неизвестно, сколько всего работы: по ней бежит отрезок.
    pub fn busy_bar(self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::hover());
        let v = ui.visuals();
        let fill = if self.is_modern() { accent().color } else { v.selection.bg_fill };
        ui.painter().rect_filled(rect, 5.0, v.extreme_bg_color);
        let run = (ui.input(|i| i.time) * 0.55).fract() as f32;
        let run = run * run * (3.0 - 2.0 * run); // мягкий разгон и торможение
        let part = rect.width() * 0.22;
        let x = rect.left() - part + (rect.width() + part) * run;
        let piece = egui::Rect::from_min_max(egui::pos2(x.max(rect.left()), rect.top()), egui::pos2((x + part).min(rect.right()), rect.bottom()));
        if piece.width() > 1.0 {
            ui.painter().rect_filled(piece, 5.0, fill);
        }
        ui.ctx().request_repaint();
    }
}

impl Look {
    /// Красный кружок с восклицательным знаком.
    pub fn alarm(self, ui: &mut egui::Ui, color: Color32) -> egui::Response {
        let h = ui.text_style_height(&TextStyle::Body) * 0.95;
        let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(h), egui::Sense::hover());
        let (c, s) = (rect.center(), h / 16.0);
        ui.painter().circle_filled(c, h / 2.0, color);
        ui.painter().line_segment([c - egui::vec2(0.0, 4.2 * s), c + egui::vec2(0.0, 1.0 * s)], egui::Stroke::new(2.2 * s, Color32::WHITE));
        ui.painter().circle_filled(c + egui::vec2(0.0, 4.2 * s), 1.3 * s, Color32::WHITE);
        response
    }
}

/// На сколько точек шрифт крупнее (или мельче) обычного.
pub fn font_step(set: &Settings) -> i32 {
    set.get("font_step").and_then(|s| s.parse().ok()).unwrap_or(0).clamp(-6, 20)
}

pub fn by_key(key: &str) -> Option<Look> {
    LOOKS.iter().find(|l| l.1 == key.trim()).map(|l| l.0)
}

/// Значок вкладки, нарисованный линиями: так он одинаков на любом компьютере.
#[derive(Clone, Copy)]
pub enum Icon {
    Sort,
    Search,
    Star,
}

pub fn paint_icon(painter: &egui::Painter, icon: Icon, center: egui::Pos2, size: f32, color: Color32) {
    let s = size / 16.0;
    let at = |x: f32, y: f32| center + egui::vec2((x - 8.0) * s, (y - 8.0) * s);
    let line = egui::Stroke::new(1.6 * s.max(0.8), color);
    match icon {
        Icon::Sort => {
            for (y, w) in [(3.0, 9.0), (8.0, 6.0), (13.0, 3.0)] {
                painter.line_segment([at(1.0, y), at(1.0 + w, y)], line);
            }
            painter.line_segment([at(9.5, 10.0), at(15.0, 10.0)], line);
            painter.add(egui::Shape::line(vec![at(12.5, 7.5), at(15.0, 10.0), at(12.5, 12.5)], line));
        }
        Icon::Search => {
            painter.circle_stroke(at(7.0, 7.0), 4.8 * s, line);
            painter.line_segment([at(10.6, 10.6), at(14.5, 14.5)], line);
        }
        Icon::Star => {
            let points = (0..10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
                    let r = if i % 2 == 0 { 7.0 } else { 3.0 };
                    at(8.0 + r * a.cos(), 8.5 + r * a.sin())
                })
                .collect::<Vec<_>>();
            painter.add(egui::Shape::closed_line(points, line));
        }
    }
}

impl Look {
    /// Вкладка наверху окна: значок и название, у выбранной цветная полоска снизу.
    pub fn tab(self, ui: &mut egui::Ui, selected: bool, icon: Icon, text: &str) -> egui::Response {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let color = if selected { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
        let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), color);
        let icon_size = font.size;
        let pad = egui::vec2(14.0, 10.0);
        let size = egui::vec2(pad.x * 2.0 + icon_size + 8.0 + galley.size().x, pad.y * 2.0 + galley.size().y);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let hovered = response.hovered() && !selected;
            let color = if hovered { ui.visuals().text_color() } else { color };
            if hovered {
                painter.rect_filled(rect.shrink2(egui::vec2(2.0, 4.0)), 6.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(0.6));
            }
            paint_icon(painter, icon, egui::pos2(rect.left() + pad.x + icon_size / 2.0, rect.center().y), icon_size, color);
            let text_pos = egui::pos2(rect.left() + pad.x + icon_size + 8.0, rect.center().y - galley.size().y / 2.0);
            painter.galley_with_override_text_color(text_pos, galley, color);
            if selected {
                let mark = if self.is_modern() { accent().color } else { ui.visuals().selection.stroke.color };
                let bar = egui::Rect::from_min_max(egui::pos2(rect.left() + 6.0, rect.bottom() - 2.5), egui::pos2(rect.right() - 6.0, rect.bottom()));
                painter.rect_filled(bar, 1.0, mark);
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// Мелкий заголовок рамки заглавными буквами.
    pub fn section_title(self, ui: &mut egui::Ui, text: &str) {
        let text = egui::RichText::new(text.to_uppercase()).small().strong().color(ui.visuals().weak_text_color());
        ui.label(text.extra_letter_spacing(0.6));
    }

    /// Рамка-карточка с полями.
    pub fn panel(self, ui: &egui::Ui) -> egui::Frame {
        let v = ui.visuals();
        let fill = if self.is_modern() { v.panel_fill.lerp_to_gamma(v.extreme_bg_color, 0.55) } else { v.faint_bg_color };
        egui::Frame::new().fill(fill).stroke(v.widgets.noninteractive.bg_stroke).corner_radius(9).inner_margin(egui::Margin::symmetric(16, 14))
    }

    /// Рамка шириной width (вместе с полями) с содержимым сверху вниз.
    pub fn panel_in<R>(self, ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let frame = self.panel(ui);
        let inner = width - frame.total_margin().sum().x;
        ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            frame.show(ui, |ui| {
                ui.set_width(inner);
                add(ui)
            })
            .inner
        })
        .inner
    }

    /// Переключатель вместо галочки.
    pub fn toggle(self, ui: &mut egui::Ui, on: &mut bool, enabled: bool) -> egui::Response {
        let h = ui.text_style_height(&egui::TextStyle::Body) + 2.0;
        let size = egui::vec2(h * 1.8, h);
        let (rect, mut response) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        let t = ui.ctx().animate_bool(response.id, *on);
        let v = ui.visuals();
        let off = v.widgets.inactive.bg_fill.lerp_to_gamma(v.text_color(), 0.25);
        let on_color = if self.is_modern() { accent().color } else { v.selection.bg_fill };
        let mut fill = off.lerp_to_gamma(on_color, t);
        let mut knob = if t > 0.5 && self.is_modern() { accent().text } else if v.dark_mode { v.text_color() } else { Color32::WHITE };
        if !enabled {
            fill = fill.gamma_multiply(0.5);
            knob = knob.gamma_multiply(0.5);
        }
        let painter = ui.painter();
        painter.rect_filled(rect, h / 2.0, fill);
        let x = egui::lerp((rect.left() + h / 2.0)..=(rect.right() - h / 2.0), t);
        painter.circle_filled(egui::pos2(x, rect.center().y), h / 2.0 - 3.0, knob);
        response.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
    }

    /// Крупная главная кнопка с треугольником «пуск».
    pub fn big_button(self, ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
        let font = egui::FontId::proportional(ui.text_style_height(&egui::TextStyle::Button) * 1.1);
        let (fill, ink) = if self.is_modern() { (accent().color, accent().text) } else { (ui.visuals().widgets.inactive.bg_fill, ui.visuals().text_color()) };
        let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), ink);
        let tri = font.size * 0.7;
        let size = egui::vec2(28.0 * 2.0 + tri + 10.0 + galley.size().x, galley.size().y + 22.0);
        let (rect, response) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
        let hover = enabled && response.hovered();
        let (fill, ink) = if enabled { (fill, ink) } else { (fill.gamma_multiply(0.45), ink.gamma_multiply(0.6)) };
        let fill = if hover { fill.lerp_to_gamma(Color32::WHITE, 0.12) } else { fill };
        let painter = ui.painter();
        painter.rect(rect, 8.0, fill, if self.is_modern() { egui::Stroke::NONE } else { ui.visuals().widgets.inactive.bg_stroke }, egui::StrokeKind::Inside);
        let x = rect.left() + 28.0;
        let c = rect.center().y;
        painter.add(egui::Shape::convex_polygon(vec![egui::pos2(x, c - tri / 2.0), egui::pos2(x + tri * 0.9, c), egui::pos2(x, c + tri / 2.0)], ink, egui::Stroke::NONE));
        painter.galley_with_override_text_color(egui::pos2(x + tri + 10.0, c - galley.size().y / 2.0), galley, ink);
        response.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
    }

    /// Кружок с номером шага.
    pub fn step_badge(self, ui: &mut egui::Ui, n: usize) {
        let h = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(h, h), egui::Sense::hover());
        let base = if self.is_modern() { accent().color } else { ui.visuals().selection.bg_fill };
        let v = ui.visuals();
        ui.painter().circle_filled(rect.center(), h / 2.0, v.panel_fill.lerp_to_gamma(base, 0.22));
        let ink = if self.is_modern() { base } else { v.text_color() };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(h * 0.55), ink);
    }
}
