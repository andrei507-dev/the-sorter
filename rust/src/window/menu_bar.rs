//! Меню в верхней строке экрана Mac, рядом с яблоком. Окно описывает пункты, здесь они
//! превращаются в настоящее меню Mac. Меню собирается заново, только когда пункты изменились.

/// Пункт меню. id приходит обратно, когда пункт выбран.
#[derive(Clone, PartialEq, Debug)]
pub enum Entry {
    Action { id: String, text: String, enabled: bool, key: Option<&'static str> },
    Check { id: String, text: String, on: bool, enabled: bool, key: Option<&'static str> },
    Separator,
    /// Пункт, который Mac делает сам: hide, hide_others, show_all, minimize, zoom, fullscreen.
    Standard(&'static str),
    Sub { text: String, entries: Vec<Entry> },
}

impl Entry {
    pub fn action(id: impl Into<String>, text: impl Into<String>) -> Self {
        Entry::Action { id: id.into(), text: text.into(), enabled: true, key: None }
    }

    pub fn check(id: impl Into<String>, text: impl Into<String>, on: bool) -> Self {
        Entry::Check { id: id.into(), text: text.into(), on, enabled: true, key: None }
    }

    /// Сочетание клавиш, например "CmdOrCtrl+1".
    pub fn key(mut self, k: &'static str) -> Self {
        match &mut self {
            Entry::Action { key, .. } | Entry::Check { key, .. } => *key = Some(k),
            _ => {}
        }
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        match &mut self {
            Entry::Action { enabled, .. } | Entry::Check { enabled, .. } => *enabled = on,
            _ => {}
        }
        self
    }
}

/// Всё меню: заголовки сверху и их пункты. Первое меню Mac показывает под именем программы.
pub type Bar = Vec<(String, Vec<Entry>)>;

#[cfg(target_os = "macos")]
pub use native::Native;

#[cfg(target_os = "macos")]
mod native {
    use super::{Bar, Entry};
    use muda::{accelerator::Accelerator, CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Native {
        menu: Option<Menu>,
        shown: Bar,
        picked: Arc<Mutex<Vec<String>>>, // выбранные пункты, ещё не обработанные окном
    }

    impl Native {
        /// Показывает меню, если оно изменилось, и возвращает выбранные с прошлого раза пункты.
        pub fn update(&mut self, ctx: &eframe::egui::Context, bar: Bar) -> Vec<String> {
            if self.menu.is_none() {
                let (ctx, picked) = (ctx.clone(), self.picked.clone());
                // выбор в меню должен сразу будить окно
                MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
                    if let Ok(mut p) = picked.lock() {
                        p.push(e.id.0);
                    }
                    ctx.request_repaint();
                })));
            }
            if self.menu.is_none() || bar != self.shown {
                let menu = Menu::new();
                for (title, entries) in &bar {
                    let sub = Submenu::new(title, true);
                    fill(&sub, entries);
                    let _ = menu.append(&sub);
                }
                menu.init_for_nsapp();
                self.menu = Some(menu);
                self.shown = bar;
            }
            self.picked.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default()
        }
    }

    fn fill(sub: &Submenu, entries: &[Entry]) {
        for e in entries {
            let key = |k: &Option<&str>| k.and_then(|k| k.parse::<Accelerator>().ok());
            let item: Box<dyn IsMenuItem> = match e {
                Entry::Action { id, text, enabled, key: k } => Box::new(MenuItem::with_id(id.as_str(), text, *enabled, key(k))),
                Entry::Check { id, text, on, enabled, key: k } => Box::new(CheckMenuItem::with_id(id.as_str(), text, *enabled, *on, key(k))),
                Entry::Separator => Box::new(PredefinedMenuItem::separator()),
                Entry::Standard(name) => match standard(name) {
                    Some(item) => Box::new(item),
                    None => continue,
                },
                Entry::Sub { text, entries } => {
                    let inner = Submenu::new(text, true);
                    fill(&inner, entries);
                    Box::new(inner)
                }
            };
            let _ = sub.append(item.as_ref());
        }
    }

    /// Пункты, которые Mac делает сам: скрыть программу, свернуть окно и так далее.
    fn standard(name: &str) -> Option<PredefinedMenuItem> {
        Some(match name {
            "hide" => PredefinedMenuItem::hide(Some(fb2sorter::lang::t("Скрыть «Сортировщик»", "Hide Sorter"))),
            "hide_others" => PredefinedMenuItem::hide_others(Some(fb2sorter::lang::t("Скрыть остальные", "Hide Others"))),
            "show_all" => PredefinedMenuItem::show_all(Some(fb2sorter::lang::t("Показать все", "Show All"))),
            "minimize" => PredefinedMenuItem::minimize(Some(fb2sorter::lang::t("Свернуть", "Minimize"))),
            "zoom" => PredefinedMenuItem::maximize(Some(fb2sorter::lang::t("Изменить масштаб", "Zoom"))),
            "fullscreen" => PredefinedMenuItem::fullscreen(Some(fb2sorter::lang::t("Во весь экран", "Enter Full Screen"))),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Entry;

    #[test]
    fn keys_and_switches() {
        let e = Entry::action("quit", "Выход").key("CmdOrCtrl+Q").enabled(false);
        assert_eq!(e, Entry::Action { id: "quit".into(), text: "Выход".into(), enabled: false, key: Some("CmdOrCtrl+Q") });
        assert_eq!(Entry::Separator.key("CmdOrCtrl+1"), Entry::Separator);
    }
}
