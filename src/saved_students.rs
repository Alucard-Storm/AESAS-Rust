//! A student list kept between runs, so Seating and Result Analysis can reuse it.
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::io_utils::load_students;
use crate::models::Student;

const FILE: &str = "saved_students.csv";

fn default_path() -> Option<PathBuf> {
    crate::settings::data_dir().map(|d| d.join(FILE))
}

pub fn save_to(path: &Path, students: &[Student]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let sections = students.iter().any(|s| s.section.is_some());
    let branches = students.iter().any(|s| s.branch.is_some());
    let mut head = vec!["Roll Number", "Name", "Attendance Percentage"];
    if sections {
        head.push("Section");
    }
    if branches {
        head.push("Branch");
    }
    let mut w = csv::Writer::from_path(path).map_err(|e| crate::error::DataError::Validation(e.to_string()))?;
    let bad = |e: csv::Error| crate::error::DataError::Validation(e.to_string());
    w.write_record(&head).map_err(bad)?;
    for s in students {
        let mut row = vec![s.roll_number.clone(), s.name.clone(), s.attendance.to_string()];
        if sections {
            row.push(s.section.clone().unwrap_or_default());
        }
        if branches {
            row.push(s.branch.clone().unwrap_or_default());
        }
        w.write_record(&row).map_err(bad)?;
    }
    w.flush()?;
    Ok(())
}

pub fn load_from(path: &Path) -> Option<Vec<Student>> {
    let students = load_students(path.to_str()?).ok()?.students;
    (!students.is_empty()).then_some(students)
}

pub fn save(students: &[Student]) -> Result<()> {
    match default_path() {
        Some(p) => save_to(&p, students),
        None => Ok(()),
    }
}

pub fn load() -> Option<Vec<Student>> {
    load_from(&default_path()?)
}

pub fn clear() {
    if let Some(p) = default_path() {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_list_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x").join("s.csv");
        let list = vec![
            Student { roll_number: "2".into(), name: "B".into(), attendance: 55.5, section: Some("A".into()), branch: None },
            Student { roll_number: "1".into(), name: "A".into(), attendance: 90.0, section: Some("B".into()), branch: None },
        ];
        save_to(&p, &list).unwrap();
        let back = load_from(&p).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].roll_number, "1"); // load sorts by roll
        assert_eq!(back[1].attendance, 55.5);
        assert!(load_from(&d.path().join("missing.csv")).is_none());
    }
}
