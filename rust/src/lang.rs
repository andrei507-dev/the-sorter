//! Язык надписей: русский или английский. Обе надписи стоят в коде рядом.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Надпись на выбранном языке.
pub fn t(ru: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { ru }
}

/// То же для надписи с числами и именами внутри: tr!("Найдено: {n}", "Found: {n}").
#[macro_export]
macro_rules! tr {
    ($ru:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::lang::english() { format!($en $(, $a)*) } else { format!($ru $(, $a)*) }
    };
}
