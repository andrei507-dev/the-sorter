//! Отчёт Excel (.xlsx). Такой файл — это архив zip с несколькими файлами xml внутри.

use crate::lang::{english, t};
use crate::report_parts::PARTS;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use zip::{write::SimpleFileOptions, ZipWriter};

const HEADERS: &[&str; 11] = &[
    "Источник", "Статус", "Раздел", "Автор", "Серия", "№ в серии", "Название", "Год", "Язык", "Коды жанров",
    "Путь в библиотеке",
];
const ENGLISH_HEADERS: &[&str; 11] = &[
    "Source", "Status", "Section", "Author", "Series", "No. in series", "Title", "Year", "Language", "Genre codes",
    "Path in the library",
];
const WIDTHS: &[u32] = &[28, 22, 22, 28, 26, 9, 40, 7, 6, 22, 70];
const NUMERIC: &[usize] = &[5, 7]; // столбцы, которые пишутся числами

const SHEET_START: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols>"#;

pub struct Report {
    z: ZipWriter<BufWriter<File>>,
    rows: usize,
}

impl Report {
    pub fn create(path: &Path) -> io::Result<Self> {
        let mut z = ZipWriter::new(BufWriter::new(File::create(path)?));
        for (name, text) in PARTS {
            z.start_file(*name, SimpleFileOptions::default())?;
            z.write_all(text.replace("Отчёт", t("Отчёт", "Report")).as_bytes())?;
        }
        z.start_file("xl/worksheets/sheet1.xml", SimpleFileOptions::default())?;
        z.write_all(SHEET_START.as_bytes())?;
        for (i, w) in WIDTHS.iter().enumerate() {
            write!(z, r#"<col min="{0}" max="{0}" width="{w}" customWidth="1"/>"#, i + 1)?;
        }
        z.write_all(b"</cols><sheetData>")?;
        let mut r = Report { z, rows: 0 };
        r.write(if english() { ENGLISH_HEADERS } else { HEADERS }, r#" s="1""#)?;
        Ok(r)
    }

    pub fn row(&mut self, values: &[&str]) -> io::Result<()> {
        self.write(values, "")
    }

    fn write(&mut self, values: &[&str], style: &str) -> io::Result<()> {
        self.rows += 1;
        let r = self.rows;
        let mut line = format!(r#"<row r="{r}">"#);
        for (i, v) in values.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            let col = (b'A' + i as u8) as char; // столбцов меньше 26
            let digits = v.len() < 15 && !v.starts_with('0') && v.bytes().all(|b| b.is_ascii_digit());
            if digits && style.is_empty() && NUMERIC.contains(&i) {
                line += &format!(r#"<c r="{col}{r}"><v>{v}</v></c>"#);
            } else {
                let v = escape(v);
                line += &format!(r#"<c r="{col}{r}" t="inlineStr"{style}><is><t xml:space="preserve">{v}</t></is></c>"#);
            }
        }
        line += "</row>";
        self.z.write_all(line.as_bytes())
    }

    pub fn finish(mut self) -> io::Result<()> {
        let last = (b'A' + HEADERS.len() as u8 - 1) as char;
        write!(self.z, r#"</sheetData><autoFilter ref="A1:{last}{}"/></worksheet>"#, self.rows)?;
        self.z.finish()?.flush()
    }
}

fn escape(s: &str) -> String {
    let s: String = s.chars().filter(|c| *c >= ' ' || matches!(c, '\t' | '\n' | '\r')).collect();
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
