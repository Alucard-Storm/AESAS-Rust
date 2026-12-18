//! Load and validate the students and rooms files.
use std::collections::HashSet;
use std::path::Path;

use crate::error::{invalid, DataError, Result};
use crate::models::{Room, Student};
use crate::table::{
    excel_sheet_names, is_sqlite, read_csv, read_excel_sheet, read_sqlite_table, split_sqlite_spec, Table,
};

const STUDENT_COLUMNS: [&str; 3] = ["Roll Number", "Name", "Attendance Percentage"];

fn normalized_key(value: &str) -> String {
    value.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Find the column whose normalized name matches `expected` ("rollnumber" == "Roll_Number").
fn find_column(t: &Table, expected: &str) -> Option<usize> {
    let want = normalized_key(expected);
    t.headers.iter().position(|h| normalized_key(h) == want)
}

fn require_column(t: &Table, expected: &str) -> Result<usize> {
    find_column(t, expected).ok_or_else(|| {
        DataError::Validation(format!("Missing required column '{expected}'. Found columns: {:?}", t.headers))
    })
}

/// Attendance on a 0-100 scale; `None` when unparseable.
///
/// Handles "90%" text, plain numbers and Excel percent cells (0.9). With no "%" anywhere,
/// a column whose largest value is 1 or less is read as fractions and multiplied by 100.
pub fn parse_attendance(values: &[String]) -> Vec<Option<f64>> {
    let has_percent = values.iter().any(|v| v.contains('%'));
    let mut nums: Vec<Option<f64>> = values
        .iter()
        .map(|v| v.replace('%', "").trim().parse::<f64>().ok().filter(|n| n.is_finite()))
        .collect();
    let max = nums.iter().flatten().cloned().fold(f64::NEG_INFINITY, f64::max);
    if !has_percent && max.is_finite() && max <= 1.0 {
        for n in nums.iter_mut().flatten() {
            *n *= 100.0;
        }
    }
    nums
}

/// What `load_students` found besides the students themselves.
#[derive(Debug, Default)]
pub struct LoadedStudents {
    pub students: Vec<Student>,
    /// Rows left out because the attendance was not a number.
    pub skipped_bad_attendance: usize,
    /// Rows left out because the roll number appeared earlier.
    pub skipped_duplicates: usize,
    /// Excel sheets left out for lacking the required columns.
    pub skipped_sheets: Vec<String>,
}

/// Section letter from a sheet name like "CSIT A": a final capital letter after a non-word char.
fn section_from_sheet(sheet: &str) -> String {
    let s = sheet.trim();
    let mut rev = s.chars().rev();
    match (rev.next(), rev.next()) {
        (Some(c), prev) if c.is_ascii_uppercase() && prev.map_or(true, |p| !(p.is_alphanumeric() || p == '_')) => {
            c.to_string()
        }
        _ => s.to_string(),
    }
}

fn branch_from_sheet(sheet: &str) -> String {
    let s = sheet.trim_end();
    let s = match s.chars().last() {
        Some(c) if c.is_ascii_uppercase() => &s[..s.len() - 1],
        _ => s,
    };
    let s = s.trim();
    if s.is_empty() { "CSIT".into() } else { s.into() }
}

fn students_from_table(t: &Table, sheet: Option<&str>, out: &mut LoadedStudents, seen: &mut HashSet<String>) -> Result<()> {
    let [ri, ni, ai] = STUDENT_COLUMNS.map(|c| require_column(t, c));
    let (ri, ni, ai) = (ri?, ni?, ai?);
    let si = find_column(t, "Section");
    let bi = find_column(t, "Branch");
    let attendance = parse_attendance(&t.rows.iter().map(|r| r[ai].clone()).collect::<Vec<_>>());

    let mut missing = Vec::new();
    let mut out_of_range = Vec::new();
    for (row, att) in t.rows.iter().zip(attendance) {
        let (roll, name) = (row[ri].trim(), row[ni].trim());
        if roll.is_empty() || name.is_empty() {
            missing.push(format!("{roll:<16}{name:<28}"));
            continue;
        }
        let Some(att) = att else {
            out.skipped_bad_attendance += 1;
            continue;
        };
        if !(0.0..=100.0).contains(&att) {
            out_of_range.push(format!("{roll:<16}{name:<28}{att}"));
            continue;
        }
        if !seen.insert(roll.to_string()) {
            out.skipped_duplicates += 1;
            continue;
        }
        let cell = |i: Option<usize>, fallback: Option<String>| match i {
            Some(i) => Some(row[i].trim().to_string()),
            None => fallback,
        };
        out.students.push(Student {
            roll_number: roll.into(),
            name: name.into(),
            attendance: att,
            section: cell(si, sheet.map(section_from_sheet)),
            branch: cell(bi, sheet.map(branch_from_sheet)),
        });
    }
    if !missing.is_empty() {
        let preview = missing.iter().take(10).cloned().collect::<Vec<_>>().join("\n");
        return invalid(format!("Missing Roll Number or Name in {} row(s). Example rows:\n{preview}", missing.len()));
    }
    if !out_of_range.is_empty() {
        let preview = out_of_range.iter().take(10).cloned().collect::<Vec<_>>().join("\n");
        return invalid(format!("Attendance Percentage must be between 0 and 100. Example rows:\n{preview}"));
    }
    Ok(())
}

/// Read a table from CSV, Excel (all sheets are tried by the caller) or SQLite.
fn read_single(path: &Path, sqlite_table: Option<&str>, default_table: &str) -> Result<Table> {
    if !path.exists() {
        return Err(DataError::NotFound(path.display().to_string()));
    }
    match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("csv") => read_csv(path),
        Some("xlsx" | "xls") => {
            let first = excel_sheet_names(path)?.into_iter().next();
            first.map_or_else(|| Ok(Table::default()), |s| read_excel_sheet(path, &s))
        }
        _ if is_sqlite(path) => read_sqlite_table(path, sqlite_table.unwrap_or(default_table)),
        _ => invalid(format!(
            "Unsupported file format for {}. Use CSV, Excel (.xlsx/.xls), or SQLite (.db/.sqlite/.sqlite3).",
            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        )),
    }
}

/// Load students from `file.csv`, `file.xlsx` or `file.db::table`.
///
/// Excel workbooks may hold one sheet per section: each sheet with the required columns is read,
/// and a missing Section/Branch column is taken from the sheet name. Students are sorted by roll.
pub fn load_students(spec: &str) -> Result<LoadedStudents> {
    let (path, table) = split_sqlite_spec(spec);
    let mut out = LoadedStudents::default();
    let mut seen = HashSet::new();

    let is_excel = matches!(
        path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(),
        Some("xlsx" | "xls")
    );
    if table.is_some() && !is_sqlite(&path) {
        return invalid(format!(
            "Table specifier is only supported for SQLite files: {}",
            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        ));
    }
    if is_excel && path.exists() {
        let sheets = excel_sheet_names(&path)?;
        let mut loaded_any = false;
        for sheet in &sheets {
            let t = read_excel_sheet(&path, sheet)?;
            if STUDENT_COLUMNS.iter().all(|c| find_column(&t, c).is_some()) {
                students_from_table(&t, Some(sheet), &mut out, &mut seen)?;
                loaded_any = true;
            } else {
                out.skipped_sheets.push(sheet.clone());
            }
        }
        if !loaded_any {
            return invalid(format!(
                "None of the {} sheet(s) contain the required columns: Roll Number, Name, Attendance Percentage.",
                sheets.len()
            ));
        }
    } else {
        let t = read_single(&path, table.as_deref(), "students")?;
        students_from_table(&t, None, &mut out, &mut seen)?;
    }
    out.students.sort_by(|a, b| a.roll_number.cmp(&b.roll_number));
    Ok(out)
}

/// Load rooms from `file.csv`, `file.xlsx` or `file.db::table`; room numbers must be unique.
pub fn load_rooms(spec: &str) -> Result<Vec<Room>> {
    let (path, table) = split_sqlite_spec(spec);
    let t = read_single(&path, table.as_deref(), "rooms")?;
    let (ri, ci) = (require_column(&t, "Room Number")?, require_column(&t, "Capacity")?);

    let mut rooms = Vec::new();
    let mut problems = Vec::new();
    for row in &t.rows {
        let number = row[ri].trim();
        let cap = row[ci].trim().parse::<f64>().ok().filter(|c| c.is_finite());
        match cap {
            _ if number.is_empty() => problems.push(format!("{number:<12}{:<10}Missing Room Number", row[ci])),
            None => problems.push(format!("{number:<12}{:<10}Invalid Capacity", row[ci])),
            Some(c) if c <= 0.0 => problems.push(format!("{number:<12}{:<10}Capacity must be > 0", row[ci])),
            Some(c) => rooms.push(Room { number: number.into(), capacity: c as u32 }),
        }
    }
    if !problems.is_empty() {
        let preview = problems.iter().take(10).cloned().collect::<Vec<_>>().join("\n");
        return invalid(format!("Invalid room data in one or more rows. Example rows:\n{preview}"));
    }
    let mut seen = HashSet::new();
    let dups: Vec<&str> = rooms.iter().filter(|r| !seen.insert(r.number.as_str())).map(|r| r.number.as_str()).collect();
    if !dups.is_empty() {
        return invalid(format!("Duplicate Room Number values found: {dups:?}. Room numbers must be unique."));
    }
    Ok(rooms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plain_numbers_stay() {
        assert_eq!(parse_attendance(&v(&["82", "40.5"])), [Some(82.0), Some(40.5)]);
    }

    #[test]
    fn percent_text_is_stripped() {
        assert_eq!(parse_attendance(&v(&["82%", "1%"])), [Some(82.0), Some(1.0)]);
    }

    #[test]
    fn excel_fractions_are_scaled() {
        let got = parse_attendance(&v(&["0.82", "0.5", "1"]));
        assert_eq!(got, [Some(82.0), Some(50.0), Some(100.0)]);
    }

    #[test]
    fn junk_is_none() {
        assert_eq!(parse_attendance(&v(&["abc", "", "NaN", "70"])), [None, None, None, Some(70.0)]);
    }

    fn write(dir: &Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn loads_students_sorted_deduped_and_flags_bad_attendance() {
        let d = tempfile::tempdir().unwrap();
        let f = write(d.path(), "s.csv", "roll_number,NAME,Attendance Percentage\n2,B,50\n1,A,90%\n2,B2,60\n3,C,x\n");
        let l = load_students(&f).unwrap();
        let rolls: Vec<_> = l.students.iter().map(|s| s.roll_number.as_str()).collect();
        assert_eq!(rolls, ["1", "2"]);
        assert_eq!(l.skipped_duplicates, 1);
        assert_eq!(l.skipped_bad_attendance, 1);
        assert_eq!(l.students[0].section, None);
    }

    #[test]
    fn rejects_out_of_range_and_missing_columns() {
        let d = tempfile::tempdir().unwrap();
        let f = write(d.path(), "s.csv", "Roll Number,Name,Attendance Percentage\n1,A,150\n");
        assert!(load_students(&f).unwrap_err().to_string().contains("between 0 and 100"));
        let g = write(d.path(), "t.csv", "Roll Number,Name\n1,A\n");
        assert!(load_students(&g).unwrap_err().to_string().contains("Missing required column"));
    }

    #[test]
    fn rooms_must_be_valid_and_unique() {
        let d = tempfile::tempdir().unwrap();
        let ok = write(d.path(), "r.csv", "Room Number,Capacity\nA1,30\nA2,40.0\n");
        assert_eq!(load_rooms(&ok).unwrap().len(), 2);
        let dup = write(d.path(), "d.csv", "Room Number,Capacity\nA1,30\nA1,40\n");
        assert!(load_rooms(&dup).unwrap_err().to_string().contains("Duplicate"));
        let bad = write(d.path(), "b.csv", "Room Number,Capacity\nA1,0\n");
        assert!(load_rooms(&bad).unwrap_err().to_string().contains("Capacity must be > 0"));
    }

    #[test]
    fn sheet_names_give_section_and_branch() {
        assert_eq!(section_from_sheet("CSIT A"), "A");
        assert_eq!(section_from_sheet("CSIT-B"), "B");
        assert_eq!(section_from_sheet("Sheet1"), "Sheet1");
        assert_eq!(branch_from_sheet("CSIT A"), "CSIT");
        assert_eq!(branch_from_sheet("A"), "CSIT");
    }
}
