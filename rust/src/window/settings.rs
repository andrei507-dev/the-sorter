//! Настройки. settings.txt Python-версии только читается, своё окно хранит в window.txt рядом с программой.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

type Pairs = HashMap<String, String>;

pub struct Settings {
    common: Pairs, // settings.txt
    own: Pairs,    // window.txt
}

fn read_pairs(text: &str) -> Pairs {
    let pairs = text.trim_start_matches('\u{feff}').lines().filter_map(|l| l.split_once('='));
    pairs.map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect()
}

#[cfg(windows)]
pub fn own_file() -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name("window.txt")
}

/// На Mac внутри программы писать нельзя, настройки лежат в папке пользователя.
#[cfg(not(windows))]
pub fn own_file() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let dir = home.join("Library/Application Support/Сортировщик");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("window.txt")
}

/// Папка с settings.txt и сами настройки Python-версии.
fn common() -> (PathBuf, Pairs) {
    let exe = std::env::current_exe().unwrap_or_default();
    let home = exe.ancestors().skip(1).find(|d| d.join("settings.txt").exists()).unwrap_or(Path::new("."));
    let text = std::fs::read_to_string(home.join("settings.txt")).unwrap_or_default();
    (home.to_path_buf(), read_pairs(&text))
}

impl Settings {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(own_file()).unwrap_or_default();
        let mut own = read_pairs(&text);
        if !text.contains('=') && !text.trim().is_empty() {
            own.insert("look".into(), text.trim().into()); // прежний window.txt: одно слово, вид окна
        }
        let mut common = common().1;
        common.entry("library".into()).or_insert_with(|| real_library().display().to_string());
        Settings { common, own }
    }

    /// Своё значение, а если его ещё нет, то из настроек Python-версии.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.own.get(key).or_else(|| self.common.get(key)).map(String::as_str)
    }

    /// Английский ли язык. При самом первом запуске английский, а если window.txt остался
    /// от версии без выбора языка, то русский, как и было. Выбор сразу запоминается.
    pub fn english(&mut self) -> bool {
        if self.get("language").is_none() {
            let first_run = self.own.is_empty();
            self.save(&[("language", if first_run { "en" } else { "ru" }.into())]);
        }
        self.get("language") == Some("en")
    }

    pub fn save(&mut self, values: &[(&str, String)]) {
        self.own.extend(values.iter().map(|(k, v)| (k.to_string(), v.clone())));
        let mut lines: Vec<_> = self.own.iter().map(|(k, v)| format!("{k}={v}")).collect();
        lines.sort();
        let _ = std::fs::write(own_file(), lines.join("\n")); // не записалось — просто не запомнится
    }
}

/// Библиотека из настроек Python-версии.
fn real_library() -> PathBuf {
    let (home, set) = common();
    set.get("library").map_or(home.join("output"), PathBuf::from)
}

/// Путь без приставки \\?\, понятный человеку и другим программам.
pub fn plain(p: &Path) -> String {
    let s = p.display().to_string();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").map(String::from).unwrap_or(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_paths() {
        assert_eq!(plain(Path::new(r"\\?\C:\а")), r"C:\а");
        assert_eq!(plain(Path::new(r"\\?\UNC\сервер\а")), r"\\сервер\а");
    }
}
