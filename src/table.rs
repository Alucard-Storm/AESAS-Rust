//! Read CSV, Excel and SQLite files into a plain table of strings.
use std::path::{Path, PathBuf};

use calamine::{open_workbook_auto, Data, Reader};

use crate::error::{invalid, DataError, Result};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn column(&self, name: &str) -> Option<usize> {
        self.headers.iter().position(|h| h == name)
    }
}

pub fn is_sqlite(path: &Path) -> bool {
    matches!(ext(path).as_str(), "db" | "sqlite" | "sqlite3")
}

fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Split `path/to/file.db::table` into the path and the optional table name.
pub fn split_sqlite_spec(spec: &str) -> (PathBuf, Option<String>) {
    match spec.split_once("::") {
        None => (PathBuf::from(spec), None),
        Some((p, t)) => {
            let t = t.trim();
            (PathBuf::from(p), (!t.is_empty()).then(|| t.to_string()))
        }
    }
}

fn cell_text(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        // 1001.0 is a whole number typed in Excel: show it as 1001.
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => f.to_string(),
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn from_rows(mut raw: Vec<Vec<String>>) -> Table {
    if raw.is_empty() {
        return Table::default();
    }
    let mut headers = raw.remove(0);
    if let Some(first) = headers.first_mut() {
        *first = first.trim_start_matches('\u{feff}').to_string();
    }
    for h in &mut headers {
        *h = h.trim().to_string();
    }
    let width = headers.len();
    let rows = raw
        .into_iter()
        .map(|mut r| {
            r.resize(width, String::new());
            r
        })
        .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
        .collect();
    Table { headers, rows }
}

pub fn read_csv(path: &Path) -> Result<Table> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(path)
        .map_err(|e| DataError::Validation(format!("Could not read {}: {e}", path.display())))?;
    let mut raw = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| DataError::Validation(format!("Bad CSV row: {e}")))?;
        raw.push(rec.iter().map(str::to_string).collect());
    }
    Ok(from_rows(raw))
}

pub fn excel_sheet_names(path: &Path) -> Result<Vec<String>> {
    let wb = open_workbook_auto(path)
        .map_err(|e| DataError::Validation(format!("Could not open {}: {e}", path.display())))?;
    Ok(wb.sheet_names())
}

pub fn read_excel_sheet(path: &Path, sheet: &str) -> Result<Table> {
    let mut wb = open_workbook_auto(path)
        .map_err(|e| DataError::Validation(format!("Could not open {}: {e}", path.display())))?;
    let range = wb
        .worksheet_range(sheet)
        .map_err(|e| DataError::Validation(format!("Could not read sheet '{sheet}': {e}")))?;
    Ok(from_rows(range.rows().map(|r| r.iter().map(cell_text).collect()).collect()))
}

pub fn read_sqlite_table(path: &Path, table: &str) -> Result<Table> {
    let fail = |e: rusqlite::Error| {
        DataError::Validation(format!("Failed to read SQLite database {}: {e}", path.display()))
    };
    let conn = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(fail)?;
    let mut names_stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .map_err(fail)?;
    let available: Vec<String> =
        names_stmt.query_map([], |r| r.get(0)).map_err(fail)?.collect::<std::result::Result<_, _>>().map_err(fail)?;
    if !available.iter().any(|n| n == table) {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return invalid(format!("Table '{table}' not found in {file}. Available tables: {available:?}"));
    }
    // The name was matched against sqlite_master above; quoting covers odd characters.
    let mut stmt = conn
        .prepare(&format!("SELECT * FROM \"{}\"", table.replace('"', "\"\"")))
        .map_err(fail)?;
    let headers: Vec<String> = stmt.column_names().into_iter().map(|s| s.to_string()).collect();
    let n = headers.len();
    let rows = stmt
        .query_map([], |r| {
            (0..n)
                .map(|i| {
                    use rusqlite::types::ValueRef::*;
                    Ok(match r.get_ref(i)? {
                        Null => String::new(),
                        Integer(v) => v.to_string(),
                        Real(v) if v.fract() == 0.0 => format!("{}", v as i64),
                        Real(v) => v.to_string(),
                        Text(t) => String::from_utf8_lossy(t).into_owned(),
                        Blob(_) => String::new(),
                    })
                })
                .collect::<rusqlite::Result<Vec<String>>>()
        })
        .map_err(fail)?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(fail)?;
    Ok(Table { headers: headers.iter().map(|h| h.trim().to_string()).collect(), rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_spec_splits_table() {
        assert_eq!(split_sqlite_spec("a/b.db::rooms"), (PathBuf::from("a/b.db"), Some("rooms".into())));
        assert_eq!(split_sqlite_spec("a/b.db"), (PathBuf::from("a/b.db"), None));
        assert_eq!(split_sqlite_spec("a/b.db::  "), (PathBuf::from("a/b.db"), None));
    }

    #[test]
    fn whole_floats_lose_the_decimal() {
        assert_eq!(cell_text(&Data::Float(1001.0)), "1001");
        assert_eq!(cell_text(&Data::Float(0.82)), "0.82");
    }

    #[test]
    fn csv_strips_bom_and_blank_rows() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.csv");
        std::fs::write(&p, "\u{feff}Roll Number,Name\n1,A\n,\n2,B\n").unwrap();
        let t = read_csv(&p).unwrap();
        assert_eq!(t.headers, ["Roll Number", "Name"]);
        assert_eq!(t.rows.len(), 2);
    }
}
