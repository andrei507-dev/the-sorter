//! Связь с читалкой FB2 Book Lite: щелчок по автору на её полке открывает поиск здесь.
//! Читалка запускает «window.exe --author "Лев Толстой"». Если окно уже открыто, просьбу получает оно,
//! второе не появляется.

use crate::settings::own_file;
use eframe::egui;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const LOCK: &str = "window.lock"; // занят, пока окно открыто
const LETTER: &str = "author.txt"; // просьба для открытого окна
const LONGEST: usize = 200;

/// Имя автора из командной строки.
pub fn asked() -> Option<String> {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    let name = args.iter().position(|a| a == "--author").and_then(|i| args.get(i + 1))?;
    Some(name.trim().chars().take(LONGEST).collect()).filter(|n: &String| !n.is_empty())
}

/// Что искать по очереди, пока не найдётся: фамилия с именем, потом одна фамилия.
/// Отчество пропускаем, в библиотеке оно есть не у всех книг.
pub fn queries(author: &str) -> Vec<String> {
    let words: Vec<&str> = author.split_whitespace().filter(|w| w.contains(char::is_alphanumeric)).collect();
    let Some((last, rest)) = words.split_last() else { return Vec::new() };
    // от «Л.Н.» берём только «Л»
    let first = rest.first().and_then(|w| w.split('.').find(|p| !p.is_empty()));
    first.map(|f| format!("{last} {f}")).into_iter().chain([last.to_string()]).collect()
}

fn near(name: &str) -> PathBuf {
    own_file().with_file_name(name)
}

/// Замок окна. None — его держит другое окно; Err — в папку нельзя писать.
fn lock(path: &Path) -> std::io::Result<Option<File>> {
    let file = File::options().write(true).create(true).truncate(false).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Передаёт автора уже открытому окну. false — открытого окна нет или оно не отвечает.
pub fn deliver(author: &str) -> bool {
    if !matches!(lock(&near(LOCK)), Ok(None)) {
        return false;
    }
    let (letter, draft) = (near(LETTER), near("author.tmp"));
    if std::fs::write(&draft, author).and_then(|_| std::fs::rename(&draft, &letter)).is_err() {
        return false;
    }
    allow_front();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(50));
        if !letter.exists() {
            return true;
        }
    }
    // если удалить не вышло, просьбу забрали в последний миг
    std::fs::remove_file(&letter).is_err()
}

/// Windows выводит вперёд только окно той программы, которой это разрешили.
fn allow_front() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn AllowSetForegroundWindow(process: u32) -> i32;
        }
        const ANY: u32 = u32::MAX;
        // SAFETY: функция принимает только число
        unsafe { AllowSetForegroundWindow(ANY) };
    }
}

/// Просьбы читалки к этому окну.
pub struct Letters {
    names: Receiver<String>,
    _lock: File, // пока окно открыто
}

impl Letters {
    /// None — просьбы уже принимает другое окно.
    pub fn listen(ctx: egui::Context) -> Option<Self> {
        let _lock = lock(&near(LOCK)).ok()??;
        let letter = near(LETTER);
        let _ = std::fs::remove_file(&letter); // осталась от прошлого раза
        let (send, names) = channel();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            let Ok(name) = std::fs::read_to_string(&letter) else { continue };
            if std::fs::remove_file(&letter).is_err() {
                continue; // ещё занята, прочитаем в следующий раз
            }
            if send.send(name).is_err() {
                return;
            }
            ctx.request_repaint();
        });
        Some(Letters { names, _lock })
    }

    pub fn last(&self) -> Option<String> {
        self.names.try_iter().last()
    }
}

/// Записывает, где лежит программа: по этой записи читалка её находит.
pub fn leave_address() {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"));
    let (Some(base), Ok(exe)) = (base, std::env::current_exe()) else { return };
    let dir = base.join("ru.fb2lite.sorter");
    let (file, exe) = (dir.join("path.txt"), exe.to_string_lossy().into_owned());
    if std::fs::read_to_string(&file).ok().as_deref() != Some(&exe) {
        let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(file, exe));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(queries("Лев Николаевич Толстой"), ["Толстой Лев", "Толстой"]);
        assert_eq!(queries("Л.Н. Толстой"), ["Толстой Л", "Толстой"]);
        assert_eq!(queries("Гомер"), ["Гомер"]);
        assert!(queries(" - ").is_empty());
    }

    #[test]
    fn one_window() {
        let path = std::env::temp_dir().join(format!("sorter-lock-{}", std::process::id()));
        let first = lock(&path).unwrap();
        assert!(first.is_some());
        assert!(lock(&path).unwrap().is_none());
        drop(first);
        assert!(lock(&path).unwrap().is_some());
        std::fs::remove_file(path).unwrap();
    }
}
