//! Поле для текста с меню правой кнопки: вырезать, копировать, вставить, выделить всё, а в строках поиска ещё «Очистить».

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Button, Id, PointerButton, Response, TextEdit, Ui, ViewportCommand};
use fb2sorter::lang::t;

/// Одна строка. hint — подсказка в пустом поле.
pub fn line(ui: &mut Ui, text: &mut String, key: &str, hint: &str, width: f32, limit: usize) -> Response {
    show(ui, key, text, false, |s| TextEdit::singleline(s).hint_text(hint).char_limit(limit).desired_width(width)).0
}

/// Строка на всю ширину с пунктом «Очистить». on — можно ли сейчас её менять. Второй ответ — текст изменился.
pub fn wide(ui: &mut Ui, text: &mut String, key: &str, hint: &str, on: bool) -> (Response, bool) {
    ui.add_enabled_ui(on, |ui| show(ui, key, text, true, |s| TextEdit::singleline(s).hint_text(hint).desired_width(f32::INFINITY))).inner
}

/// Поле поиска со значком лупы слева.
pub fn search(ui: &mut Ui, text: &mut String, key: &str, hint: &str) -> (Response, bool) {
    let pad = ui.text_style_height(&egui::TextStyle::Body) + 10.0;
    let margin = egui::Margin { left: pad as i8, right: 6, top: 5, bottom: 5 };
    let out = show(ui, key, text, true, |s| TextEdit::singleline(s).hint_text(hint).margin(margin).desired_width(f32::INFINITY));
    let rect = out.0.rect;
    let size = ui.text_style_height(&egui::TextStyle::Body) * 0.9;
    let center = egui::pos2(rect.left() + pad / 2.0 + 2.0, rect.center().y);
    crate::look::paint_icon(ui.painter(), crate::look::Icon::Search, center, size, ui.visuals().weak_text_color());
    out
}

/// Несколько строк.
pub fn area(ui: &mut Ui, text: &mut String, key: &str, width: f32, rows: usize, limit: usize) -> Response {
    show(ui, key, text, false, |s| TextEdit::multiline(s).char_limit(limit).desired_width(width).desired_rows(rows)).0
}

fn show(ui: &mut Ui, key: &str, text: &mut String, clear: bool, make: impl FnOnce(&mut String) -> TextEdit<'_>) -> (Response, bool) {
    let id = Id::unique(("field", key));
    let before = TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
    let mut out = make(text).id(id).show(ui);
    // правая кнопка не должна сбрасывать выделение, иначе копировать будет нечего
    let (pressed, held) = ui.input(|i| {
        let p = &i.pointer;
        (p.button_pressed(PointerButton::Secondary), p.button_down(PointerButton::Secondary) || p.button_released(PointerButton::Secondary))
    });
    // щелчок по пункту меню уводит из поля курсор, и выделение тоже пропало бы
    let menu = out.response.context_menu_opened();
    let keep = menu || (held && out.response.contains_pointer());
    if let Some(range) = before.filter(|r| keep && (!pressed || !r.is_empty())) {
        out.state.cursor.set_char_range(Some(range));
        out.state.clone().store(ui.ctx(), id);
    }
    let response = out.response.response;
    let mut changed = response.changed();
    response.context_menu(|ui| {
        let range = out.state.cursor.char_range();
        let marked = range.filter(|r| !r.is_empty());
        let mut select = None;
        if ui.add_enabled(marked.is_some(), Button::new(t("Вырезать", "Cut"))).clicked() {
            if let Some(r) = marked {
                ui.ctx().copy_text(r.slice_str(text).to_string());
                let [from, to] = r.sorted_cursors().map(|c| c.index.0); // в знаках, не в байтах
                *text = text.chars().take(from).chain(text.chars().skip(to)).collect();
                select = Some(CCursorRange::one(CCursor::new(from)));
                changed = true;
            }
        }
        // без выделения копируется всё поле
        let copy = if marked.is_some() { t("Копировать", "Copy") } else { t("Копировать всё", "Copy all") };
        if ui.add_enabled(!text.is_empty(), Button::new(copy)).clicked() {
            ui.ctx().copy_text(marked.map_or(text.as_str(), |r| r.slice_str(text)).to_string());
            select = range.or(Some(CCursorRange::select_all_str(text)));
        }
        if ui.button(t("Вставить", "Paste")).clicked() {
            select = range.or(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
            ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste); // текст придёт в поле на следующем кадре
        }
        if ui.add_enabled(!text.is_empty(), Button::new(t("Выделить всё", "Select all"))).clicked() {
            select = Some(CCursorRange::select_all_str(text));
        }
        if clear && ui.add_enabled(!text.is_empty(), Button::new(t("Очистить", "Clear"))).clicked() {
            text.clear();
            changed = true;
            select = Some(CCursorRange::one(CCursor::new(0)));
        }
        if select.is_some() {
            out.state.cursor.set_char_range(select);
            out.state.clone().store(ui.ctx(), id);
            response.request_focus();
            ui.close();
        }
    });
    (response, changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, pos2, Event, Pos2, RawInput, Rect};

    struct Screen {
        ctx: egui::Context,
        text: String,
        time: f64,
        rect: Rect,
        copied: Vec<String>,
        paste: bool,
    }

    impl Screen {
        fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
            self.time += 0.1;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))), time: Some(self.time), events, ..Default::default() };
            let (text, mut rect) = (&mut self.text, self.rect);
            let mut out = self.ctx.clone().run_ui(input, |ui| {
                egui::Modal::new(Id::unique("окошко")).show(ui.ctx(), |ui| {
                    rect = line(ui, text, "проба", "", 300.0, 100).rect;
                });
            });
            out.textures_delta.clear(); // рисовать здесь нечем
            self.rect = rect;
            for c in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(s) = c {
                    self.copied.push(s.clone());
                }
            }
            self.paste |= out.viewport_output.values().any(|v| v.commands.contains(&ViewportCommand::RequestPaste));
            out
        }

        fn click(&mut self, pos: Pos2, button: PointerButton) {
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Default::default() }]);
            }
            self.time += 1.0; // иначе два щелчка подряд станут двойным
            self.frame(vec![]);
        }

        /// Правая кнопка на поле, потом пункт меню.
        fn menu(&mut self, item: &str) {
            self.click(self.rect.center(), PointerButton::Secondary);
            let out = self.frame(vec![]);
            let at = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == item => Some(t.pos + t.galley.size() / 2.0),
                _ => None,
            });
            self.click(at.unwrap_or_else(|| panic!("нет пункта «{item}»")), PointerButton::Primary);
        }
    }

    #[test]
    fn right_button_menu() {
        let mut s = Screen { ctx: egui::Context::default(), text: "Лем Станислав".into(), time: 0.0, rect: Rect::NOTHING, copied: vec![], paste: false };
        (0..3).for_each(|_| drop(s.frame(vec![])));
        s.menu("Копировать всё");
        assert_eq!(s.copied, ["Лем Станислав"]);
        // двойной щелчок по первому слову выделяет его, правая кнопка выделение не сбрасывает
        let word = pos2(s.rect.left() + 12.0, s.rect.center().y);
        s.frame(vec![Event::PointerMoved(word)]);
        for pressed in [true, false, true, false] {
            s.frame(vec![Event::PointerButton { pos: word, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        s.time += 1.0;
        s.menu("Копировать");
        assert_eq!(s.copied[1], "Лем");
        s.menu("Вырезать");
        assert_eq!((s.copied[2].as_str(), s.text.as_str()), ("Лем", " Станислав"));
        s.menu("Выделить всё");
        // RequestPaste программа окна превращает в такое событие
        s.paste = false;
        s.click(s.rect.center(), PointerButton::Secondary);
        let out = s.frame(vec![]);
        let at = out.shapes.iter().find_map(|x| match &x.shape {
            egui::Shape::Text(t) if t.galley.text() == "Вставить" => Some(t.pos + t.galley.size() / 2.0),
            _ => None,
        });
        let pos = at.unwrap();
        s.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            s.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        assert!(s.paste);
        s.frame(vec![Event::Paste("Кобо Абэ".into())]);
        assert_eq!(s.text, "Кобо Абэ");
    }
}
