//! Plain-text and Excel reports for one seating run.
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Format, FormatAlign, FormatBorder, Workbook, XlsxError};

use crate::error::{DataError, Result};
use crate::models::{RoomAllocation, SeatingSummary, Student};

pub fn xl<T>(r: std::result::Result<T, XlsxError>) -> Result<T> {
    r.map_err(|e| DataError::Validation(format!("Excel export failed: {e}")))
}

pub fn safe_sheet_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !"\\/*?:[]".contains(*c)).collect();
    let cleaned = cleaned.trim_matches('\'');
    let cleaned = if cleaned.is_empty() { "Sheet" } else { cleaned };
    cleaned.chars().take(31).collect()
}

/// A valid Excel sheet name not yet in `used` (Excel ignores case). Records the choice.
pub fn unique_sheet_name(name: &str, used: &mut HashSet<String>) -> String {
    let base = safe_sheet_name(name);
    let mut candidate = base.clone();
    let mut n = 2;
    while used.contains(&candidate.to_lowercase()) {
        let suffix = format!("_{n}");
        let keep = 31 - suffix.chars().count();
        candidate = format!("{}{suffix}", base.chars().take(keep).collect::<String>());
        n += 1;
    }
    used.insert(candidate.to_lowercase());
    candidate
}

const RULE: &str = "------------------------------------------------------------------------";

fn write_text(dir: &Path, file: &str, lines: &[String]) -> Result<PathBuf> {
    let target = dir.join(file);
    std::fs::write(&target, lines.join("\n"))?;
    Ok(target)
}

fn roomwise_lines(rooms: &[RoomAllocation]) -> Vec<String> {
    let mut lines = Vec::new();
    for (room, seats) in rooms {
        lines.push(format!("Room {room}"));
        lines.push(RULE.into());
        lines.push(format!("{:<8}{:<20}{:<30}{:>12}", "Seat", "Roll Number", "Name", "Attendance %"));
        if seats.is_empty() {
            lines.push("No students allocated".into());
        }
        for s in seats {
            lines.push(format!(
                "{:<8}{:<20}{:<30}{:>12.2}",
                s.seat_number, s.student.roll_number, s.student.name, s.student.attendance
            ));
        }
        lines.push(String::new());
    }
    lines
}

pub fn export_roomwise_text(rooms: &[RoomAllocation], dir: &Path) -> Result<PathBuf> {
    write_text(dir, "room_wise_seating_plan.txt", &roomwise_lines(rooms))
}

/// The room-wise plan as a printable PDF.
pub fn export_pdf(rooms: &[RoomAllocation], dir: &Path) -> Result<PathBuf> {
    let target = dir.join("room_wise_seating_plan.pdf");
    std::fs::write(&target, crate::pdf::text_pdf(&roomwise_lines(rooms)))?;
    Ok(target)
}

pub fn export_not_eligible_text(not_eligible: &[Student], dir: &Path) -> Result<PathBuf> {
    let mut lines = vec!["Not Eligible Students".to_string(), RULE.into()];
    lines.push(format!("{:<20}{:<30}{:>12}", "Roll Number", "Name", "Attendance %"));
    for s in not_eligible {
        lines.push(format!("{:<20}{:<30}{:>12.2}", s.roll_number, s.name, s.attendance));
    }
    write_text(dir, "not_eligible_students.txt", &lines)
}

pub fn export_attendance_text(rooms: &[RoomAllocation], dir: &Path) -> Result<PathBuf> {
    let mut lines = Vec::new();
    for (room, seats) in rooms {
        lines.push(format!("Attendance Sheet - Room {room}"));
        lines.push(RULE.into());
        lines.push(format!("{:<20}{:<30}{:<20}", "Roll Number", "Name", "Signature"));
        if seats.is_empty() {
            lines.push("No students allocated".into());
        }
        for s in seats {
            lines.push(format!("{:<20}{:<30}{:<20}", s.student.roll_number, s.student.name, ""));
        }
        lines.push(String::new());
    }
    write_text(dir, "attendance_sheet.txt", &lines)
}

pub fn summary_rows(s: &SeatingSummary) -> [(&'static str, u64); 8] {
    [
        ("Total Students", s.total_students as u64),
        ("Eligible Students", s.eligible_students as u64),
        ("Not Eligible Students", s.not_eligible_students as u64),
        ("Allocated Students", s.allocated_students as u64),
        ("Unallocated Students", s.unallocated_students as u64),
        ("Room Count", s.room_count as u64),
        ("Total Capacity", s.total_capacity),
        ("Effective Capacity", s.effective_capacity),
    ]
}

pub fn export_summary_text(s: &SeatingSummary, dir: &Path) -> Result<PathBuf> {
    let mut text = format!("Seating Arrangement Summary\n{RULE}\n");
    let labels = [
        "Total Students      ",
        "Eligible Students   ",
        "Not Eligible        ",
        "Allocated Students  ",
        "Unallocated Students",
        "Room Count          ",
        "Total Capacity      ",
        "Effective Capacity  ",
    ];
    let lines: Vec<String> =
        labels.iter().zip(summary_rows(s)).map(|(l, (_, v))| format!("{l}: {v}")).collect();
    text.push_str(&lines.join("\n"));
    let target = dir.join("summary.txt");
    std::fs::write(&target, text)?;
    Ok(target)
}

/// Workbook with a seating sheet and an attendance sheet per room, plus Not_Eligible and Summary.
pub fn export_excel(
    rooms: &[RoomAllocation],
    not_eligible: &[Student],
    summary: &SeatingSummary,
    dir: &Path,
) -> Result<PathBuf> {
    let header = Format::new()
        .set_bold()
        .set_background_color(0xD9E1F2)
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_align(FormatAlign::VerticalCenter);
    let data = Format::new().set_border(FormatBorder::Thin).set_align(FormatAlign::Left);
    let center = Format::new().set_border(FormatBorder::Thin).set_align(FormatAlign::Center);

    let mut wb = Workbook::new();
    let mut used: HashSet<String> = ["not_eligible", "summary"].map(String::from).into();

    for (room, seats) in rooms {
        // write_string never turns text into a formula or link, so names like "=1+1" stay text.
        let ws = wb.add_worksheet();
        xl(ws.set_name(unique_sheet_name(&format!("Room_{room}"), &mut used)))?;
        for (c, h) in ["Seat Number", "Roll Number", "Name", "Attendance Percentage"].iter().enumerate() {
            xl(ws.write_string_with_format(0, c as u16, *h, &header))?;
        }
        for (i, s) in seats.iter().enumerate() {
            let r = i as u32 + 1;
            xl(ws.write_number_with_format(r, 0, s.seat_number as f64, &data))?;
            xl(ws.write_string_with_format(r, 1, &s.student.roll_number, &data))?;
            xl(ws.write_string_with_format(r, 2, &s.student.name, &data))?;
            xl(ws.write_number_with_format(r, 3, s.student.attendance, &data))?;
        }

        let att = wb.add_worksheet();
        xl(att.set_name(unique_sheet_name(&format!("Att_{room}"), &mut used)))?;
        for (c, h) in ["Roll Number", "Name", "Signature"].iter().enumerate() {
            xl(att.write_string_with_format(0, c as u16, *h, &header))?;
        }
        for (i, s) in seats.iter().enumerate() {
            let r = i as u32 + 1;
            xl(att.write_string_with_format(r, 0, &s.student.roll_number, &data))?;
            xl(att.write_string_with_format(r, 1, &s.student.name, &data))?;
            xl(att.write_string_with_format(r, 2, "", &data))?;
        }
    }

    let ne = wb.add_worksheet();
    xl(ne.set_name("Not_Eligible"))?;
    for (c, h) in ["Roll Number", "Name", "Attendance Percentage"].iter().enumerate() {
        xl(ne.write_string_with_format(0, c as u16, *h, &header))?;
    }
    for (i, s) in not_eligible.iter().enumerate() {
        let r = i as u32 + 1;
        xl(ne.write_string_with_format(r, 0, &s.roll_number, &data))?;
        xl(ne.write_string_with_format(r, 1, &s.name, &data))?;
        xl(ne.write_number_with_format(r, 2, s.attendance, &data))?;
    }

    let sm = wb.add_worksheet();
    xl(sm.set_name("Summary"))?;
    xl(sm.write_string_with_format(0, 0, "Metric", &header))?;
    xl(sm.write_string_with_format(0, 1, "Value", &header))?;
    for (i, (metric, value)) in summary_rows(summary).iter().enumerate() {
        let r = i as u32 + 1;
        xl(sm.write_string_with_format(r, 0, *metric, &data))?;
        xl(sm.write_number_with_format(r, 1, *value as f64, &center))?;
    }

    let target = dir.join("exam_seating_output.xlsx");
    xl(wb.save(&target))?;
    Ok(target)
}

/// One-line-per-field helper used by tests and the GUI's summary card.
pub fn summary_text(s: &SeatingSummary) -> String {
    let mut out = String::new();
    for (k, v) in summary_rows(s) {
        let _ = writeln!(out, "{k}: {v}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Seat;

    fn student(roll: &str, name: &str, att: f64) -> Student {
        Student { roll_number: roll.into(), name: name.into(), attendance: att, section: None, branch: None }
    }

    fn sample() -> (Vec<RoomAllocation>, Vec<Student>, SeatingSummary) {
        let rooms = vec![
            ("A1".to_string(), vec![Seat { seat_number: 1, student: student("1", "=1+1", 90.0) }]),
            ("A2".to_string(), vec![]),
        ];
        let summary = SeatingSummary {
            total_students: 2,
            eligible_students: 1,
            not_eligible_students: 1,
            allocated_students: 1,
            unallocated_students: 0,
            room_count: 2,
            total_capacity: 10,
            effective_capacity: 10,
        };
        (rooms, vec![student("2", "B", 10.0)], summary)
    }

    #[test]
    fn sheet_names_are_valid_and_unique() {
        let mut used = HashSet::new();
        assert_eq!(unique_sheet_name("Room_A/1", &mut used), "Room_A1");
        assert_eq!(unique_sheet_name("room_a1", &mut used), "room_a1_2");
        let long = "x".repeat(40);
        let a = unique_sheet_name(&long, &mut used);
        let b = unique_sheet_name(&long, &mut used);
        assert_eq!(a.chars().count(), 31);
        assert_eq!(b.chars().count(), 31);
        assert_ne!(a, b);
    }

    #[test]
    fn text_reports_have_expected_content() {
        let d = tempfile::tempdir().unwrap();
        let (rooms, ne, summary) = sample();
        let room_txt = std::fs::read_to_string(export_roomwise_text(&rooms, d.path()).unwrap()).unwrap();
        assert!(room_txt.contains("Room A1"));
        assert!(room_txt.contains("90.00"));
        assert!(room_txt.contains("No students allocated"));
        let ne_txt = std::fs::read_to_string(export_not_eligible_text(&ne, d.path()).unwrap()).unwrap();
        assert!(ne_txt.contains("10.00"));
        let sum = std::fs::read_to_string(export_summary_text(&summary, d.path()).unwrap()).unwrap();
        assert!(sum.contains("Effective Capacity  : 10"));
        assert!(std::fs::read_to_string(export_attendance_text(&rooms, d.path()).unwrap()).unwrap().contains("Signature"));
    }

    #[test]
    fn excel_has_expected_sheets_and_keeps_formula_text() {
        use calamine::{open_workbook_auto, Reader};
        let d = tempfile::tempdir().unwrap();
        let (rooms, ne, summary) = sample();
        let path = export_excel(&rooms, &ne, &summary, d.path()).unwrap();
        let mut wb = open_workbook_auto(&path).unwrap();
        assert_eq!(wb.sheet_names(), ["Room_A1", "Att_A1", "Room_A2", "Att_A2", "Not_Eligible", "Summary"]);
        let range = wb.worksheet_range("Room_A1").unwrap();
        assert_eq!(range.get((1, 2)).unwrap().to_string(), "=1+1");
    }
}
