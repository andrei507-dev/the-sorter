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
            v.selection.bg_fill = hex(p.field).lerp_to_gamma(accent, 0.2); // выбранная строка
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

/// На сколько точек шрифт крупнее (или мельче) обычного.
pub fn font_step(set: &Settings) -> i32 {
    set.get("font_step").and_then(|s| s.parse().ok()).unwrap_or(0).clamp(-6, 20)
}

pub fn by_key(key: &str) -> Option<Look> {
    LOOKS.iter().find(|l| l.1 == key.trim()).map(|l| l.0)
}
