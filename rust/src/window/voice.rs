//! Связь с Pocket-TTS Reader: «Читать вслух» передаёт ему книгу. Программа сама записывает, где она лежит,
//! после первого запуска; пока записи нет, кнопки тоже нет.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn address() -> Option<PathBuf> {
    let file = PathBuf::from(std::env::var_os("APPDATA")?).join("pocket-tts-reader").join("path.txt");
    let exe = PathBuf::from(std::fs::read_to_string(file).ok()?.trim());
    exe.is_file().then_some(exe)
}

/// Где лежит программа. Кнопка рисуется каждый кадр, поэтому диск проверяем не чаще раза в пять секунд.
pub fn program() -> Option<PathBuf> {
    static KNOWN: Mutex<Option<(Instant, Option<PathBuf>)>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if known.as_ref().is_none_or(|k| k.0.elapsed() > Duration::from_secs(5)) {
        *known = Some((Instant::now(), address()));
    }
    known.as_ref().and_then(|k| k.1.clone())
}

/// Открывает книгу и сразу начинает чтение. Второе окно программа не открывает сама.
pub fn read(book: &Path) -> std::io::Result<()> {
    let exe = program().ok_or(std::io::ErrorKind::NotFound)?;
    Command::new(exe).arg("--read").arg(book).spawn().map(|_| ())
}
