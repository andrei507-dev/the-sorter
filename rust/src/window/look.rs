//! Вид окна: шрифты, цвета, кнопки.

use crate::place::text_scale;
use crate::settings::Settings;
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle};

pub const DEFAULT_COLORS: [&str; 3] = ["#ffffff", "#000000", "#cce4f7"]; // фон, текст, выбранная строка

pub fn color(s: Option<&str>, default: &str) -> Color32 {
    s.and_then(|s| Color32::from_hex(s).ok()).unwrap_or_else(|| Color32::from_hex(default).unwrap_or_default())
}

/// Системный шрифт Windows, Segoe UI; для заголовков он же, но плотнее.
pub fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in [("segoe", "segoeui.ttf"), ("symbols", "seguisym.ttf"), ("title", "seguisb.ttf")] {
        if let Ok(data) = std::fs::read(format!(r"C:\Windows\Fonts\{file}")) {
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

/// Вид окна: привычный, с цветами из настроек Сортировщика, или в цветах Claude.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Usual,
    ClaudeLight,
    ClaudeDark,
}

/// Вид, его имя в настройках, название по-русски и по-английски.
pub const LOOKS: [(Look, &str, &str, &str); 3] = [
    (Look::Usual, "usual", "Привычный", "Classic"),
    (Look::ClaudeLight, "claude", "Claude, светлый", "Claude, light"),
    (Look::ClaudeDark, "claude-dark", "Claude, тёмный", "Claude, dark"),
];

/// Краски одного вида.
pub struct Palette {
    pub back: &'static str,   // фон окна
    pub side: &'static str,   // боковая панель
    pub field: &'static str,  // списки и поля
    pub text: &'static str,
    pub weak: &'static str,   // второстепенный текст
    pub chosen: &'static str, // выбранная строка
    pub button: &'static str,
    pub hover: &'static str,
    pub line: &'static str,
}

const CLAUDE_FONT: f32 = 16.0; // как текст переписки в Claude
pub const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x77, 0x57); // терракотовый

const LIGHT: Palette = Palette {
    back: "#faf9f5", side: "#f5f4ed", field: "#ffffff", text: "#141413", weak: "#73726c",
    chosen: "#f0e4dc", button: "#f0eee6", hover: "#e8e6dc", line: "#e0ddd1",
};
const DARK: Palette = Palette {
    back: "#262624", side: "#1f1e1d", field: "#30302e", text: "#faf9f5", weak: "#b0aea5",
    chosen: "#4a3b34", button: "#3a3936", hover: "#45443f", line: "#45443f",
};

impl Look {
    pub fn is_claude(self) -> bool {
        self != Look::Usual
    }

    pub fn palette(self) -> &'static Palette {
        if self == Look::ClaudeDark { &DARK } else { &LIGHT }
    }

    /// Цвета, размер шрифта и форма кнопок.
    pub fn apply(self, ctx: &egui::Context, set: &Settings) {
        let hex = |s: &str| Color32::from_hex(s).unwrap_or_default();
        let (bg, fg) = (color(set.get("bg"), DEFAULT_COLORS[0]), color(set.get("fg"), DEFAULT_COLORS[1]));
        let dark = if self.is_claude() { self == Look::ClaudeDark } else { bg.intensity() < 0.5 };
        ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
        let points = set.get("font_size").and_then(|s| s.parse::<f32>().ok()).unwrap_or(10.0);
        let size = if self.is_claude() {
            CLAUDE_FONT * text_scale()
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
            if !self.is_claude() {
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
            v.selection.bg_fill = hex(p.chosen);
            v.selection.stroke = egui::Stroke::new(1.0, ACCENT);
            v.text_cursor.stroke.color = ACCENT;
            v.menu_corner_radius = 10.into();
            let w = &mut v.widgets;
            w.noninteractive.bg_stroke.color = hex(p.line); // разделители
            for (state, fill) in [(&mut w.inactive, p.button), (&mut w.hovered, p.hover), (&mut w.active, p.hover), (&mut w.open, p.hover)] {
                state.bg_fill = hex(fill);
                state.weak_bg_fill = hex(fill);
                state.bg_stroke = egui::Stroke::new(1.0, hex(p.line));
                state.fg_stroke.color = hex(p.text);
                state.corner_radius = 9.into();
                state.expansion = 0.0;
            }
        });
    }

    /// Главная кнопка вкладки, у Claude терракотовая, как «Отправить».
    pub fn main_button(self, text: &str) -> egui::Button<'_> {
        if self.is_claude() {
            egui::Button::new(egui::RichText::new(text).color(Color32::WHITE)).fill(ACCENT)
        } else {
            egui::Button::new(text)
        }
    }

    /// Подложка списка и аннотации: у Claude со скруглёнными углами и тонкой рамкой.
    pub fn card(self, ui: &egui::Ui) -> egui::Frame {
        let v = ui.visuals();
        let card = egui::Frame::new().fill(v.extreme_bg_color);
        if self.is_claude() {
            card.corner_radius(10).stroke(v.widgets.noninteractive.bg_stroke)
        } else {
            card
        }
    }

    /// Полоска хода работы.
    pub fn bar(self, ui: &mut egui::Ui, fraction: f32, width: Option<f32>) {
        let fill = if fraction <= 0.0 {
            Color32::TRANSPARENT // иначе в начале полоски видна точка
        } else if self.is_claude() {
            ACCENT
        } else {
            ui.visuals().selection.bg_fill
        };
        let bar = egui::ProgressBar::new(fraction).desired_height(10.0).fill(fill);
        ui.add(bar.desired_width(width.unwrap_or(ui.available_width())));
    }
}

/// На сколько точек шрифт крупнее (или мельче) обычного.
pub fn font_step(set: &Settings) -> i32 {
    set.get("font_step").and_then(|s| s.parse().ok()).unwrap_or(0).clamp(-6, 20)
}

pub fn by_key(key: &str) -> Option<Look> {
    LOOKS.iter().find(|l| l.1 == key.trim()).map(|l| l.0)
}
