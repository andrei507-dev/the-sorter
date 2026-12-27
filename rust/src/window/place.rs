//! Размер и место окна: запоминаются при закрытии.

use crate::settings::Settings;
use eframe::egui::{self, Pos2, Rect, Vec2};

/// Последнее место окна, когда оно не развёрнуто на весь экран и не свёрнуто.
#[derive(Default)]
pub struct Place {
    normal: Option<(Vec2, Pos2)>,
    maximized: bool,
}

impl Place {
    pub fn watch(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) {
                return;
            }
            self.maximized = v.maximized == Some(true);
            if let (false, Some(inner), Some(outer)) = (self.maximized, v.inner_rect, v.outer_rect) {
                // на Mac место окна задаётся по его содержимому, без строки заголовка,
                // иначе окно при каждом запуске уезжает вверх на высоту заголовка
                let at = if cfg!(target_os = "macos") { inner.min } else { outer.min };
                self.normal = Some((inner.size(), at));
            }
        });
    }

    pub fn save(&self, set: &mut Settings) {
        let mut values = vec![("maximized", (self.maximized as u8).to_string())];
        if let Some((s, p)) = self.normal {
            values.push(("window", format!("{:.0} {:.0} {:.0} {:.0}", s.x, s.y, p.x, p.y)));
        }
        set.save(&values);
    }
}

/// Окно на прежнем месте. Если монитор отключили и место не видно, берётся обычное.
pub fn restore(set: &Settings) -> egui::ViewportBuilder {
    let mut b = egui::ViewportBuilder::default().with_inner_size([1400.0, 850.0]).with_min_inner_size([760.0, 560.0]);
    let v: Vec<f32> = set.get("window").unwrap_or_default().split(' ').filter_map(|s| s.parse().ok()).collect();
    if let [w, h, x, y] = v[..] {
        if visible(w, h, x, y, screens()) {
            b = b.with_inner_size([w, h]).with_position([x, y]);
        }
    }
    b.with_maximized(set.get("maximized") == Some("1"))
}

fn visible(w: f32, h: f32, x: f32, y: f32, all: Rect) -> bool {
    let top = Rect::from_min_max(
        Pos2::new(all.left() - w + 100.0, all.top() - 10.0),
        Pos2::new(all.right() - 100.0, all.bottom() - 100.0),
    );
    w >= 300.0 && h >= 200.0 && top.contains(Pos2::new(x, y))
}

/// На Mac размер экранов не спрашиваем: окно и так не теряется за краем.
#[cfg(not(windows))]
fn screens() -> Rect {
    Rect::from_min_size(Pos2::new(-10_000.0, -10_000.0), Vec2::new(30_000.0, 30_000.0))
}

/// На Mac текст увеличивают иначе, система сама учитывает это.
#[cfg(not(windows))]
pub fn text_scale() -> f32 {
    1.0
}

/// Прямоугольник, в который входят все мониторы.
#[cfg(windows)]
fn screens() -> Rect {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    // SAFETY: функция только возвращает число
    let get = |i| unsafe { GetSystemMetrics(i) } as f32;
    Rect::from_min_size(Pos2::new(get(76), get(77)), Vec2::new(get(78), get(79)))
}

/// Во сколько раз увеличен текст в параметрах Windows (Специальные возможности), обычно 1.
#[cfg(windows)]
pub fn text_scale() -> f32 {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: isize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u32, size: *mut u32) -> i32;
    }
    const CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const ONLY_DWORD: u32 = 0x10;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (sub, name) = (wide(r"Software\Microsoft\Accessibility"), wide("TextScaleFactor"));
    let (mut value, mut size) = (100u32, 4u32);
    // SAFETY: строки заканчиваются нулём, под ответ отведено ровно 4 байта
    let code = unsafe {
        RegGetValueW(CURRENT_USER, sub.as_ptr(), name.as_ptr(), ONLY_DWORD, std::ptr::null_mut(), &mut value, &mut size)
    };
    if code == 0 { value.clamp(100, 225) as f32 / 100.0 } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_monitor() {
        let one = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        assert!(visible(1400.0, 850.0, 52.0, 52.0, one));
        assert!(visible(1400.0, 850.0, -300.0, 0.0, one)); // немного за краем
        assert!(!visible(1400.0, 850.0, 2500.0, 100.0, one)); // второй монитор отключили
        assert!(!visible(10.0, 10.0, 0.0, 0.0, one));
    }
}
