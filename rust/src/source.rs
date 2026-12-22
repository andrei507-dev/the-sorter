//! Откуда берём книги: папка с подпапками, архив zip или один файл fb2. Только чтение.

use crate::tr;
#[cfg(windows)]
use std::ffi::c_void;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
#[cfg(windows)]
use std::os::windows::ffi::OsStringExt;
#[cfg(windows)]
use std::os::windows::fs::{FileExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, RawHandle};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;
use zip::ZipArchive;

const SYSTEM_DIRS: &[&str] = &["$recycle.bin", "system volume information", "__macosx"];

/// Сетевая папка иногда отвечает ошибкой, а через секунду всё читается.
fn retry<T>(action: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for pause in [500, 1000, 2000] {
        match action() {
            Err(e) if !matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied) => {
                std::thread::sleep(Duration::from_millis(pause))
            }
            other => return other,
        }
    }
    action()
}

/// Имя, путь, папка ли это, размер.
type Listed = (OsString, PathBuf, bool, u64);

fn list_folder(folder: &Path) -> io::Result<Vec<Listed>> {
    std::fs::read_dir(folder)?
        .map(|e| {
            let e = e?;
            let m = e.metadata()?;
            Ok((e.file_name(), e.path(), m.is_dir(), m.len()))
        })
        .collect()
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(file: RawHandle, class: i32, buf: *mut c_void, size: u32) -> i32;
}

/// Тот же список, но крупными порциями. Обычный способ Windows начинает с маленькой порции,
/// и на папках с сотнями файлов Mac отвечает по сети «Неправильная подпись».
#[cfg(windows)]
fn list_by_large_parts(folder: &Path) -> io::Result<Vec<Listed>> {
    const FULL_DIR_INFO: i32 = 14; // FileFullDirectoryInfo
    const BACKUP_SEMANTICS: u32 = 0x0200_0000; // без него папку не открыть
    const NO_MORE_FILES: i32 = 18;
    let dir = File::options().access_mode(1).custom_flags(BACKUP_SEMANTICS).open(folder)?; // 1 — только список
    let mut buf = vec![0u64; 32 * 1024]; // 256 КБ, u64 ради выравнивания
    let size = buf.len() * 8;
    let mut out = Vec::new();
    loop {
        // SAFETY: буфер живёт до конца вызова, его размер указан в байтах
        if unsafe { GetFileInformationByHandleEx(dir.as_raw_handle(), FULL_DIR_INFO, buf.as_mut_ptr().cast(), size as u32) } == 0 {
            let e = io::Error::last_os_error();
            return if e.raw_os_error() == Some(NO_MORE_FILES) { Ok(out) } else { Err(e) };
        }
        // SAFETY: u64 можно читать как байты, длина та же
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), size) };
        let mut at = 0;
        loop {
            // запись FILE_FULL_DIR_INFO: 0 шаг до следующей, 40 размер, 56 признаки, 60 длина имени, 64 вид ссылки, 68 имя
            let cut = |from: usize, n: usize| bytes.get(at + from..at + from + n).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData));
            let int = |from| cut(from, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            let (next, flags, tag) = (int(0)? as usize, int(56)?, int(64)?);
            let len = int(40)? as u64 | (int(44)? as u64) << 32;
            let name: Vec<u16> = cut(68, int(60)? as usize)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            let name = OsString::from_wide(&name);
            let link = flags & 0x400 != 0 && tag & 0x2000_0000 != 0;
            if name != "." && name != ".." {
                let path = folder.join(&name);
                out.push((name, path, flags & 0x10 != 0 && !link, len));
            }
            if next == 0 {
                break;
            }
            at += next;
        }
    }
}

/// На Mac и в Linux обычного способа хватает.
#[cfg(not(windows))]
fn list_by_large_parts(folder: &Path) -> io::Result<Vec<Listed>> {
    list_folder(folder)
}

/// Приставка \\?\ разрешает пути длиннее 260 знаков. На Mac длинные пути работают и так.
#[cfg(not(windows))]
pub fn long_path(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Приставка \\?\ разрешает пути длиннее 260 знаков.
#[cfg(windows)]
pub fn long_path(p: &Path) -> PathBuf {
    let full = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = full.to_string_lossy().into_owned();
    if s.starts_with(r"\\?\") {
        full
    } else if let Some(net) = s.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{net}"))
    } else {
        PathBuf::from(format!(r"\\?\{s}"))
    }
}

/// Открытый архив, который могут читать сразу несколько ядер: у каждого своё место в файле.
#[derive(Clone)]
struct SharedFile {
    file: Arc<File>,
    pos: u64,
    len: u64,
}

impl Read for SharedFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(windows)]
        let n = self.file.seek_read(buf, self.pos)?;
        #[cfg(unix)]
        let n = self.file.read_at(buf, self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SharedFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = new.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

type Archive = ZipArchive<SharedFile>;

fn open_zip(path: &Path) -> Result<Archive, String> {
    let file = retry(|| File::open(path)).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    ZipArchive::new(SharedFile { file: Arc::new(file), pos: 0, len }).map_err(|e| e.to_string())
}

/// «._имя.fb2» — служебные файлы macOS, а не книги.
fn is_book(name: &str) -> bool {
    ends_with(name, ".fb2") && !name.rsplit('/').next().unwrap_or("").starts_with("._")
}

/// (номер в архиве, имя, размер) для каждой книги.
fn zip_books(z: &mut Archive) -> Vec<(usize, String, u64)> {
    (0..z.len())
        .filter_map(|i| {
            let f = z.by_index_raw(i).ok()?;
            let name = f.name().replace('\\', "/");
            is_book(&name).then(|| (i, name, f.size()))
        })
        .collect()
}

/// Одна книга источника: как её зовут и где она лежит.
#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub size: u64,
    place: Place,
}

#[derive(Clone)]
enum Place {
    File(PathBuf),
    Zip { path: Arc<PathBuf>, index: usize, archive: Option<Archive> },
    Broken(String),
}

impl Item {
    pub fn read(&self) -> io::Result<Vec<u8>> {
        match &self.place {
            Place::File(p) => retry(|| std::fs::read(p)),
            Place::Broken(e) => Err(bad(tr!("архив не открывается: {e}", "the archive cannot be opened: {e}"))),
            Place::Zip { path, index, archive } => {
                if let Some(z) = archive {
                    match unzip(z.clone(), *index, self.size) {
                        // ошибка самой Windows: сеть моргнула, ниже откроем архив заново
                        Err(e) if e.raw_os_error().is_some() => {}
                        other => return other,
                    }
                }
                retry(|| unzip(open_zip(path).map_err(bad)?, *index, self.size))
            }
        }
    }

    /// Та же книга, но без открытого архива: чтобы не держать его открытым до конца работы.
    pub fn detached(&self) -> Item {
        let place = match &self.place {
            Place::Zip { path, index, .. } => Place::Zip { path: path.clone(), index: *index, archive: None },
            other => other.clone(),
        };
        Item { name: self.name.clone(), size: self.size, place }
    }
}

fn bad(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

fn unzip(mut z: Archive, index: usize, size: u64) -> io::Result<Vec<u8>> {
    let mut f = z.by_index(index).map_err(io::Error::from)?;
    let mut data = Vec::with_capacity(size.min(256 << 20) as usize);
    f.read_to_end(&mut data)?;
    Ok(data)
}

/// Список файлов источника. Составляется один раз, большая сетевая папка обходится долго.
pub struct Source {
    root: PathBuf,
    files: Vec<(PathBuf, u64)>,
    pub errors: Vec<String>,
    pub folders: usize,
    pub books: usize,
    pub size: u64,
}

fn ends_with(name: &str, ext: &str) -> bool {
    name.to_lowercase().ends_with(ext)
}

impl Source {
    pub fn new(src: &Path) -> Self {
        Source { root: long_path(src), files: vec![], errors: vec![], folders: 0, books: 0, size: 0 }
    }

    /// Путь внутри папки: по нему книгу легко найти среди многих подпапок.
    fn shown(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.root).unwrap_or(path);
        let name = if rel.as_os_str().is_empty() { path.file_name().unwrap_or_default() } else { rel.as_os_str() };
        name.to_string_lossy().nfc().collect() // macOS хранит «й» двумя знаками
    }

    /// Обходит папку. stop() -> true прерывает, тогда ответ false.
    pub fn scan(&mut self, progress: &dyn Fn(&Source), stop: &dyn Fn() -> bool) -> io::Result<bool> {
        let meta = std::fs::metadata(&self.root)?;
        if meta.is_file() {
            self.add(self.root.clone(), meta.len());
            return Ok(true);
        }
        let mut queue = vec![self.root.clone()];
        while let Some(folder) = queue.pop() {
            let list = retry(|| list_folder(&folder).or_else(|_| list_by_large_parts(&folder)));
            let mut entries = match list {
                Ok(v) => v,
                Err(e) => {
                    self.errors.push(tr!("{}: папка не читается: {e}", "{}: the folder cannot be read: {e}", self.shown(&folder)));
                    continue;
                }
            };
            entries.sort();
            self.folders += 1;
            let mut inner = Vec::new();
            for (name, path, is_dir, size) in entries {
                if stop() {
                    return Ok(false);
                }
                let name = name.to_string_lossy();
                if is_dir {
                    if !name.starts_with('.') && !SYSTEM_DIRS.contains(&name.to_lowercase().as_str()) {
                        inner.push(path);
                    }
                } else if (ends_with(&name, ".fb2") || ends_with(&name, ".zip")) && !name.starts_with("._") {
                    self.add(path, size);
                }
            }
            queue.extend(inner.into_iter().rev());
            progress(self);
        }
        Ok(true)
    }

    fn add(&mut self, path: PathBuf, size: u64) {
        if ends_with(&path.to_string_lossy(), ".fb2") {
            self.books += 1;
            self.size += size;
        } else {
            match open_zip(&path) {
                Ok(mut z) => {
                    let books = zip_books(&mut z);
                    self.books += books.len();
                    self.size += books.iter().map(|b| b.2).sum::<u64>();
                }
                Err(_) => self.books += 1, // битый архив: при сортировке попадёт в ошибки
            }
        }
        self.files.push((path, size));
    }

    pub fn alive(&self) -> bool {
        retry(|| std::fs::metadata(&self.root)).is_ok()
    }

    /// Все книги по очереди. Архивы открываются по одному, когда до них доходит дело.
    pub fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.files.iter().flat_map(move |(path, size)| {
            let shown = self.shown(path);
            if ends_with(&path.to_string_lossy(), ".fb2") {
                return vec![Item { name: shown, size: *size, place: Place::File(path.clone()) }];
            }
            let mut z = match open_zip(path) {
                Ok(z) => z,
                Err(e) => return vec![Item { name: shown, size: 0, place: Place::Broken(e) }],
            };
            let books = zip_books(&mut z);
            let path = Arc::new(path.clone());
            let item = |(index, inner, size)| Item {
                name: format!("{shown}/{inner}"),
                size,
                place: Place::Zip { path: path.clone(), index, archive: Some(z.clone()) },
            };
            books.into_iter().map(item).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_listings_agree() {
        let dir = std::env::temp_dir().join(format!("sorter-list-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Папка")).unwrap();
        for i in 0..3000 {
            std::fs::write(dir.join(format!("Книга с длинным именем, чтобы порций было несколько {i}.fb2")), vec![b'x'; i % 7]).unwrap();
        }
        let (mut a, mut b) = (list_folder(&dir).unwrap(), list_by_large_parts(&dir).unwrap());
        (a.sort(), b.sort());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(a.len(), 3001);
        assert!(a == b);
    }
}
