//! Откуда берём книги: папка с подпапками, архив zip или один файл fb2. Только чтение.

use crate::history::{self, Known, Part, Past};
use crate::tr;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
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
use std::sync::atomic::{AtomicBool, Ordering};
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

fn open_file(path: &Path) -> Result<SharedFile, String> {
    let file = retry(|| File::open(path)).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    Ok(SharedFile { file: Arc::new(file), pos: 0, len })
}

fn open_zip(path: &Path) -> Result<Archive, String> {
    ZipArchive::new(open_file(path)?).map_err(|e| e.to_string())
}

/// Архив, у которого нужно только оглавление. Имена и размеры в нём уже есть, но библиотека zip
/// ради каждой книги читает ещё и её заголовок с диска: по сети это минуты. После `short` вместо
/// чтения она получает пустой заголовок. Книги через такой архив не читают.
struct Contents {
    file: io::BufReader<SharedFile>,
    short: Arc<AtomicBool>,
    at: usize,
}

impl Read for Contents {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.short.load(Ordering::Relaxed) {
            return self.file.read(buf);
        }
        for b in buf.iter_mut() {
            *b = b"PK\x03\x04".get(self.at).copied().unwrap_or(0);
            self.at += 1;
        }
        Ok(buf.len())
    }
}

impl Seek for Contents {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if !self.short.load(Ordering::Relaxed) {
            // обычный seek выбросил бы прочитанное вперёд, а библиотека зовёт его на каждой записи оглавления
            let now = self.file.stream_position()?;
            let to = match to {
                SeekFrom::Start(n) => n as i64,
                SeekFrom::Current(n) => now as i64 + n,
                SeekFrom::End(_) => return self.file.seek(to),
            };
            self.file.seek_relative(to - now as i64)?;
            return Ok(to as u64);
        }
        self.at = 0;
        Ok(0)
    }
}

/// «._имя.fb2» — служебные файлы macOS, а не книги.
fn is_book(name: &str) -> bool {
    ends_with(name, ".fb2") && !name.rsplit('/').next().unwrap_or("").starts_with("._")
}

/// (номер в архиве, имя, размер) для каждой книги.
fn zip_books(path: &Path) -> Result<Vec<(usize, String, u64)>, String> {
    let short = Arc::<AtomicBool>::default();
    // оглавление читается крупными порциями: по сети каждое обращение на счету
    let file = io::BufReader::with_capacity(64 << 10, open_file(path)?);
    let mut z = ZipArchive::new(Contents { file, short: short.clone(), at: 0 }).map_err(|e| e.to_string())?;
    short.store(true, Ordering::Relaxed);
    Ok(list_books(&mut z))
}

fn list_books<R: Read + Seek>(z: &mut ZipArchive<R>) -> Vec<(usize, String, u64)> {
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
    /// Строка списка в окне, к которой относится книга.
    pub row: usize,
    /// Номер файла источника, в котором лежит книга.
    pub file: usize,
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
        Item { name: self.name.clone(), size: self.size, row: self.row, file: self.file, place }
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

/// Строка списка в окне: большой архив или папка с мелочью.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub folder: bool,
    /// Архивов всего, просмотрено и не открылось.
    pub archives: usize,
    pub opened: usize,
    pub broken: usize,
    pub books: usize,
    pub size: u64,
    /// Сколько архивов уже добавляли раньше и когда добавили последний.
    pub seen: usize,
    pub past: Option<Past>,
}

impl Row {
    pub fn ready(&self) -> bool {
        self.opened == self.archives
    }
}

/// Архив от такого размера всегда получает свою строку. Второе число — для «книга.fb2.zip» с одной книгой.
const BIG: [u64; 2] = [2 << 20, 30 << 20];
/// Столько архивов помещается в список и без сводки по папкам.
const FEW: usize = 40;

/// Список файлов источника. Составляется один раз, большая сетевая папка обходится долго.
pub struct Source {
    root: PathBuf,
    files: Vec<(PathBuf, u64)>,
    pub errors: Vec<String>,
    pub folders: usize,
    pub books: usize,
    pub size: u64,
    /// Архивы: всего, просмотрено, не открылись.
    pub archives: usize,
    pub opened: usize,
    pub broken: Vec<String>,
    /// Строки для окна и та, что просматривается сейчас. Пусто, пока идёт обход папок.
    pub rows: Vec<Row>,
    pub current: usize,
    row_of: Vec<usize>, // строка каждого файла
    inside: Vec<usize>, // книг в каждом файле
    /// Что уже добавляли в эту библиотеку, и какие из таких архивов нашлись в источнике.
    pub known: Known,
    pub seen: Vec<(String, Past)>,
    /// Какая часть архивов просмотрена, с учётом их размера.
    pub share: f32,
}

fn ends_with(name: &str, ext: &str) -> bool {
    name.to_lowercase().ends_with(ext)
}

impl Source {
    pub fn new(src: &Path) -> Self {
        Source { root: long_path(src), files: vec![], errors: vec![], folders: 0, books: 0, size: 0, archives: 0, opened: 0, broken: vec![], rows: vec![], current: 0, row_of: vec![], inside: vec![], known: Known::new(), seen: vec![], share: 0.0 }
    }

    /// Путь внутри папки: по нему книгу легко найти среди многих подпапок.
    fn shown(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.root).unwrap_or(path);
        let name = if rel.as_os_str().is_empty() { path.file_name().unwrap_or_default() } else { rel.as_os_str() };
        name.to_string_lossy().nfc().collect() // macOS хранит «й» двумя знаками
    }

    /// Обходит папки, затем просматривает архивы: к этому времени уже известно, сколько их.
    /// stop() -> true прерывает, тогда ответ false.
    pub fn scan(&mut self, progress: &dyn Fn(&Source), stop: &dyn Fn() -> bool) -> io::Result<bool> {
        let meta = std::fs::metadata(&self.root)?;
        if meta.is_file() {
            self.add(self.root.clone(), meta.len());
            return Ok(self.look_inside(progress, stop));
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
        Ok(self.look_inside(progress, stop))
    }

    fn add(&mut self, path: PathBuf, size: u64) {
        if ends_with(&path.to_string_lossy(), ".fb2") {
            self.books += 1;
            self.size += size;
        } else {
            self.archives += 1;
        }
        self.files.push((path, size));
    }

    /// Раскладывает файлы по строкам. Большие архивы видны по одному, а мелочь собрана по папкам
    /// верхнего уровня: тысячи строк только мелькали бы.
    fn make_rows(&mut self) {
        let own = |path: &Path, size: u64| {
            let name = path.to_string_lossy();
            !ends_with(&name, ".fb2") && (self.archives <= FEW || size >= BIG[ends_with(&name, ".fb2.zip") as usize])
        };
        let top = |path: &Path| {
            let rel = path.strip_prefix(&self.root).unwrap_or(path);
            let mut parts = rel.components();
            let first = parts.next().map(|c| c.as_os_str().to_string_lossy().nfc().collect::<String>()).unwrap_or_default();
            if parts.next().is_some() { first } else { String::new() } // файл лежит прямо в источнике
        };
        let tops: HashSet<String> = self.files.iter().filter(|(p, s)| !own(p, *s)).map(|(p, _)| top(p)).collect();
        let together = tops.len() > FEW;
        let root_name = || self.root.file_name().unwrap_or_default().to_string_lossy().nfc().collect::<String>();
        let (mut rows, mut known, mut which) = (Vec::<Row>::new(), HashMap::<String, usize>::new(), Vec::new());
        for (path, size) in &self.files {
            let archive = !ends_with(&path.to_string_lossy(), ".fb2");
            let n = if own(path, *size) {
                rows.push(Row { name: self.shown(path), ..Default::default() });
                rows.len() - 1
            } else {
                let key = if together { String::new() } else { top(path) };
                *known.entry(key).or_insert_with_key(|key| {
                    rows.push(Row { name: if key.is_empty() { root_name() } else { key.clone() }, folder: true, ..Default::default() });
                    rows.len() - 1
                })
            };
            if archive {
                rows[n].archives += 1;
            } else {
                rows[n].books += 1;
                rows[n].size += size;
            }
            which.push(n);
        }
        for (n, (path, size)) in self.files.iter().enumerate() {
            let name = self.shown(path);
            if let Some(past) = self.known.get(&history::key(&name, *size)) {
                let row = &mut rows[which[n]];
                row.seen += 1;
                row.past = row.past.filter(|p| p.id > past.id).or(Some(*past));
                self.seen.push((name, *past));
            }
        }
        (self.rows, self.row_of, self.inside) = (rows, which, vec![1; self.files.len()]);
    }

    /// Из чего состоит источник, для истории: каждый архив отдельно, а книги россыпью и «книга.fb2.zip» — по папкам.
    /// Второй ответ — часть каждого файла.
    pub fn parts(&self) -> (Vec<Part>, Vec<usize>) {
        let (mut parts, mut folders, mut which) = (Vec::<Part>::new(), HashMap::new(), Vec::new());
        for (n, (path, size)) in self.files.iter().enumerate() {
            let row = &self.rows[self.row_of[n]];
            let name = path.to_string_lossy();
            let alone = !ends_with(&name, ".fb2") && (!row.folder || !ends_with(&name, ".fb2.zip"));
            let mut add = |name, folder| {
                parts.push(Part { name, folder, ..Default::default() });
                parts.len() - 1
            };
            let i = if alone { add(self.shown(path), false) } else { *folders.entry(self.row_of[n]).or_insert_with(|| add(row.name.clone(), true)) };
            parts[i].size += size;
            parts[i].books += self.inside[n];
            which.push(i);
        }
        (parts, which)
    }

    /// Считает книги в архивах. Мелкие архивы одной папки открываются по нескольку сразу.
    fn look_inside(&mut self, progress: &dyn Fn(&Source), stop: &dyn Fn() -> bool) -> bool {
        self.make_rows();
        if self.archives == 0 {
            return true;
        }
        let list: Vec<(usize, PathBuf, u64, usize)> = (self.files.iter().enumerate())
            .filter(|(_, (p, _))| !ends_with(&p.to_string_lossy(), ".fb2"))
            .map(|(i, (p, s))| (self.row_of[i], p.clone(), *s, i))
            .collect();
        // даже крошечный архив надо открыть, поэтому у каждого есть вес
        let weight = |size: u64| (size + (200 << 10)) as f64;
        let (all, mut done) = (list.iter().map(|f| weight(f.2)).sum::<f64>(), 0.0);
        for same in list.chunk_by(|a, b| a.0 == b.0) {
            self.current = same[0].0;
            progress(self);
            for part in same.chunks(16) {
                if stop() {
                    return false;
                }
                let found: Vec<_> = part.par_iter().map(|(_, path, ..)| zip_books(path).map(|b| (b.len(), b.iter().map(|b| b.2).sum::<u64>()))).collect();
                for ((n, path, size, file), found) in part.iter().zip(found) {
                    // битый архив: при сортировке попадёт в ошибки
                    let (books, unpacked) = found.as_ref().copied().unwrap_or((1, 0));
                    self.inside[*file] = books;
                    self.books += books;
                    self.size += unpacked;
                    self.opened += 1;
                    done += weight(*size);
                    if found.is_err() {
                        self.broken.push(self.shown(path));
                    }
                    let row = &mut self.rows[*n];
                    row.opened += 1;
                    match found {
                        Ok(_) => (row.books, row.size) = (row.books + books, row.size + unpacked),
                        Err(_) => row.broken += 1,
                    }
                }
                self.share = (done / all) as f32;
                progress(self);
            }
        }
        true
    }

    pub fn alive(&self) -> bool {
        retry(|| std::fs::metadata(&self.root)).is_ok()
    }

    /// Все книги по очереди. Архивы открываются по одному, когда до них доходит дело.
    pub fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.files.iter().enumerate().flat_map(move |(n, (path, size))| {
            let row = self.row_of.get(n).copied().unwrap_or(0);
            let shown = self.shown(path);
            if ends_with(&path.to_string_lossy(), ".fb2") {
                return vec![Item { name: shown, size: *size, row, file: n, place: Place::File(path.clone()) }];
            }
            let (z, books) = match open_zip(path).and_then(|z| Ok((z, zip_books(path)?))) {
                Ok(both) => both,
                Err(e) => return vec![Item { name: shown, size: 0, row, file: n, place: Place::Broken(e) }],
            };
            let path = Arc::new(path.clone());
            let item = |(index, inner, size)| Item {
                name: format!("{shown}/{inner}"),
                size,
                row,
                file: n,
                place: Place::Zip { path: path.clone(), index, archive: Some(z.clone()) },
            };
            books.into_iter().map(item).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(path: &Path, books: usize, names: &str) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for i in 0..books {
            z.start_file(format!("{names} {i}.fb2"), zip::write::SimpleFileOptions::default()).unwrap();
            io::Write::write_all(&mut z, "текст ".repeat(i + 1).as_bytes()).unwrap();
        }
        z.start_file("обложка.jpg", zip::write::SimpleFileOptions::default()).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn contents_are_listed_without_reading_books() {
        let dir = std::env::temp_dir().join(format!("sorter-contents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        archive(&dir.join("а.zip"), 300, "Книга");
        let quick = zip_books(&dir.join("а.zip")).unwrap();
        assert_eq!(quick, list_books(&mut open_zip(&dir.join("а.zip")).unwrap()));
        assert_eq!(quick.len(), 300);
        // книги читаются верно и после просмотра
        let mut s = Source::new(&dir);
        assert!(s.scan(&|_| {}, &|| false).unwrap());
        let items: Vec<Item> = s.items().collect();
        assert_eq!((items.len(), s.books, items[9].read().unwrap()), (300, 300, "текст ".repeat(10).into_bytes()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rows_are_few_and_steps_are_seen() {
        let dir = std::env::temp_dir().join(format!("sorter-rows-{}", std::process::id()));
        for folder in ["Мелочь/а", "Мелочь/б", "Книги"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        archive(&dir.join("один.zip"), 3, "К");
        std::fs::write(dir.join("битый.zip"), "не архив").unwrap();
        std::fs::write(dir.join("Книги/к.fb2"), "книга").unwrap();
        let steps = std::cell::RefCell::new(Vec::new());
        let scan = |s: &mut Source| s.scan(&|s| steps.borrow_mut().push((s.rows.len(), s.current, s.opened)), &|| false).unwrap();
        let mut s = Source::new(&dir);
        assert!(scan(&mut s));
        let rows: Vec<_> = s.rows.iter().map(|r| (r.name.as_str(), r.folder, r.books, r.broken, r.ready())).collect();
        assert_eq!(rows, [("битый.zip", false, 0, 1, true), ("один.zip", false, 3, 0, true), ("Книги", true, 1, 0, true)]);
        assert_eq!((s.books, s.archives, s.broken.len(), s.share), (5, 2, 1, 1.0));
        assert_eq!(steps.borrow()[steps.borrow().len() - 4..], [(3, 0, 0), (3, 0, 1), (3, 1, 1), (3, 1, 2)]);
        // архивов много: вместо каждого — папка
        for i in 0..60 {
            archive(&dir.join(format!("Мелочь/{}/{i}.zip", if i % 2 == 0 { "а" } else { "б" })), 1, "К");
        }
        let mut s = Source::new(&dir);
        assert!(scan(&mut s));
        let rows: Vec<_> = s.rows.iter().map(|r| (r.name.as_str(), r.archives, r.books)).collect();
        assert_eq!(rows[1..], [("Книги", 0, 1), ("Мелочь", 60, 60)]);
        // каждая книга знает свою строку: при сортировке строки заполняются до конца
        let mut count = vec![0; s.rows.len()];
        s.items().for_each(|i| count[i.row] += 1);
        assert!(s.rows.iter().zip(count).all(|(r, n)| r.books + r.broken == n));
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
