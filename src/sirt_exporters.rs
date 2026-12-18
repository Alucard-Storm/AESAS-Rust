//! Institute-style Excel reports: main seating sheet, debarred list, attendance sheets.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Format, FormatAlign, FormatBorder, Workbook, Worksheet};

use crate::academic_session::default_exam_title_today;
use crate::error::Result;
use crate::exporters::{unique_sheet_name, xl};
use crate::models::{RoomAllocation, Student};

#[derive(Debug, Clone)]
pub struct ReportInfo {
    pub institute: String,
    pub department: String,
    pub exam_title: String,
    pub semester: String,
}

impl Default for ReportInfo {
    fn default() -> Self {
        Self {
            institute: "SAGAR INSTITUTE OF RESEARCH & TECHNOLOGY".into(),
            department: "DEPARTMENT OF CSIT".into(),
            exam_title: default_exam_title_today(),
            semester: "6th Sem".into(),
        }
    }
}

/// One exam in the timetable: shown as a date/subject column pair in attendance sheets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExamSubject {
    pub subject: String,
    pub date: String,
}

struct Formats {
    header: Format,
    cell: Format,
    center: Format,
    title: Format,
}

impl Formats {
    fn new() -> Self {
        let vc = FormatAlign::VerticalCenter;
        Self {
            header: Format::new()
                .set_bold()
                .set_align(FormatAlign::Center)
                .set_align(vc)
                .set_background_color(0xD9E1F2)
                .set_border(FormatBorder::Thin)
                .set_text_wrap()
                .set_font_size(14),
            cell: Format::new().set_align(FormatAlign::Left).set_align(vc).set_border(FormatBorder::Thin).set_text_wrap(),
            center: Format::new().set_align(FormatAlign::Center).set_align(vc).set_border(FormatBorder::Thin),
            title: Format::new()
                .set_bold()
                .set_align(FormatAlign::Center)
                .set_align(vc)
                .set_font_size(14)
                .set_border(FormatBorder::Thin),
        }
    }
}

/// Write the merged title rows; returns the next free row.
fn write_header(ws: &mut Worksheet, f: &Formats, total_cols: u16, info: &ReportInfo, sub_title: &str) -> Result<u32> {
    let last = total_cols - 1;
    let mut lines = vec![(&info.institute, 20.0), (&info.department, 18.0), (&info.exam_title, 18.0)];
    let sub = sub_title.to_string();
    if !sub_title.is_empty() {
        lines.push((&sub, 18.0));
    }
    for (row, (text, height)) in lines.iter().enumerate() {
        xl(ws.merge_range(row as u32, 0, row as u32, last, text, &f.title))?;
        xl(ws.set_row_height(row as u32, *height))?;
    }
    Ok(lines.len() as u32)
}

/// A blank Branch/Section becomes "Unassigned" so those students still get a group.
fn fill(value: &Option<String>) -> Option<String> {
    value.as_ref().map(|v| {
        let t = v.trim();
        if t.is_empty() || t == "nan" { "Unassigned".to_string() } else { t.to_string() }
    })
}

fn zip_path(dir: &Path, name: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    Ok(dir.join(name))
}

/// Rows: S.No | Branch | Section | Roll Numbers | Count | Room, one per room and section.
pub fn export_main_seating(
    rooms: &[RoomAllocation],
    dir: &Path,
    info: &ReportInfo,
    default_branch: &str,
) -> Result<PathBuf> {
    let target = zip_path(dir, "SIRT_Main_Seating.xlsx")?;
    let f = Formats::new();
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    xl(ws.set_name("Main Seating"))?;

    let headers = ["S. No.", "BRANCH", "Section", "Roll Number", "No. of Students Appeared", "Class Room"];
    let widths = [8.0, 10.0, 10.0, 80.0, 22.0, 14.0];
    let dept_name = info.department.split_once(" OF ").map_or(info.department.as_str(), |(_, d)| d).trim();
    let dept_name = if dept_name.is_empty() { default_branch } else { dept_name };
    let hdr_row = write_header(ws, &f, headers.len() as u16, info, &format!("{dept_name} {}", info.semester))?;
    for (c, (h, w)) in headers.iter().zip(widths).enumerate() {
        xl(ws.write_string_with_format(hdr_row, c as u16, *h, &f.header))?;
        xl(ws.set_column_width(c as u16, w))?;
    }
    xl(ws.set_row_height(hdr_row, 30))?;

    let mut row = hdr_row + 1;
    for (room, seats) in rooms.iter().filter(|(_, s)| !s.is_empty()) {
        let has_section = seats[0].student.section.is_some();
        let mut groups: BTreeMap<String, Vec<&Student>> = BTreeMap::new();
        for s in seats {
            let key = if has_section { fill(&s.student.section).unwrap_or_default() } else { String::new() };
            groups.entry(key).or_default().push(&s.student);
        }
        for (section, grp) in groups {
            let branch = fill(&grp[0].branch).unwrap_or_else(|| default_branch.to_string());
            let rolls = grp.iter().map(|s| s.roll_number.as_str()).collect::<Vec<_>>().join(", ");
            xl(ws.write_number_with_format(row, 0, (row - hdr_row) as f64, &f.center))?;
            xl(ws.write_string_with_format(row, 1, &branch, &f.center))?;
            xl(ws.write_string_with_format(row, 2, &section, &f.center))?;
            xl(ws.write_string_with_format(row, 3, &rolls, &f.cell))?;
            xl(ws.write_number_with_format(row, 4, grp.len() as f64, &f.center))?;
            xl(ws.write_string_with_format(row, 5, room, &f.center))?;
            xl(ws.set_row_height(row, 30))?;
            row += 1;
        }
    }
    xl(wb.save(&target))?;
    Ok(target)
}

type Group<'a> = (String, String, Vec<&'a Student>);

/// Group students (sorted by roll) into one sheet per branch+section, per section, or all together.
fn section_groups<'a>(students: &'a [Student], semester: &str, fallback: (&str, String)) -> Vec<Group<'a>> {
    let mut sorted: Vec<&Student> = students.iter().collect();
    sorted.sort_by(|a, b| a.roll_number.cmp(&b.roll_number));
    let has_section = sorted.first().is_some_and(|s| s.section.is_some());
    let has_branch = sorted.first().is_some_and(|s| s.branch.is_some());

    let mut out: Vec<Group> = Vec::new();
    if has_section && has_branch {
        let mut by: BTreeMap<(String, String), Vec<&Student>> = BTreeMap::new();
        for s in sorted {
            by.entry((fill(&s.branch).unwrap_or_default(), fill(&s.section).unwrap_or_default())).or_default().push(s);
        }
        out.extend(by.into_iter().map(|((b, sec), g)| (format!("{b}-{sec}"), format!("{b} {semester} - {b}-{sec}"), g)));
    } else if has_section {
        let mut by: BTreeMap<String, Vec<&Student>> = BTreeMap::new();
        for s in sorted {
            by.entry(fill(&s.section).unwrap_or_default()).or_default().push(s);
        }
        out.extend(by.into_iter().map(|(sec, g)| (format!("Section-{sec}"), format!("{semester} - Section {sec}"), g)));
    } else {
        out.push((fallback.0.to_string(), fallback.1.clone(), sorted));
    }
    if out.is_empty() {
        out.push((fallback.0.to_string(), fallback.1, Vec::new()));
    }
    out
}

/// One sheet per section: S.NO | Board EnrollNo | Student Name | Attendance %.
pub fn export_debarred(not_eligible: &[Student], dir: &Path, info: &ReportInfo, cutoff: f64) -> Result<PathBuf> {
    let target = zip_path(dir, "SIRT_Debarred_List.xlsx")?;
    let f = Formats::new();
    let mut wb = Workbook::new();
    let mut used = HashSet::new();
    let headers = ["S.NO", "Board EnrollNo", "Student Name", "Attendance %"];
    let widths = [8.0, 20.0, 35.0, 16.0];
    let fallback = ("Debarred", format!("Debarred List (Attendance < {cutoff:.0}%)"));

    for (key, subtitle, group) in section_groups(not_eligible, &info.semester, fallback) {
        let ws = wb.add_worksheet();
        xl(ws.set_name(unique_sheet_name(&key, &mut used)))?;
        let sub = format!("{subtitle}  |  Debarred (Attendance < {cutoff:.0}%)");
        let hdr_row = write_header(ws, &f, headers.len() as u16, info, &sub)?;
        for (c, (h, w)) in headers.iter().zip(widths).enumerate() {
            xl(ws.write_string_with_format(hdr_row, c as u16, *h, &f.header))?;
            xl(ws.set_column_width(c as u16, w))?;
        }
        xl(ws.set_row_height(hdr_row, 28))?;
        for (i, s) in group.iter().enumerate() {
            let r = hdr_row + 1 + i as u32;
            xl(ws.write_number_with_format(r, 0, (i + 1) as f64, &f.center))?;
            xl(ws.write_string_with_format(r, 1, &s.roll_number, &f.cell))?;
            xl(ws.write_string_with_format(r, 2, &s.name, &f.cell))?;
            xl(ws.write_string_with_format(r, 3, format!("{:.2}%", s.attendance), &f.center))?;
            xl(ws.set_row_height(r, 25))?;
        }
    }
    xl(wb.save(&target))?;
    Ok(target)
}

/// Section-wise attendance sheets with a two-row header: exam dates over subject names.
pub fn export_attendance_sheets(
    eligible: &[Student],
    dir: &Path,
    subjects: &[ExamSubject],
    info: &ReportInfo,
) -> Result<PathBuf> {
    let target = zip_path(dir, "SIRT_Attendance_Sheets.xlsx")?;
    let f = Formats::new();
    let mut wb = Workbook::new();
    let mut used = HashSet::new();
    let fixed = 3u16;
    let extra = subjects.len().max(1) as u16;

    for (key, subtitle, group) in section_groups(eligible, &info.semester, ("All Students", info.semester.clone())) {
        let ws = wb.add_worksheet();
        xl(ws.set_name(unique_sheet_name(&key, &mut used)))?;
        let hdr = write_header(ws, &f, fixed + extra, info, &subtitle)?;
        let (date_row, subj_row) = (hdr, hdr + 1);

        for (c, (text, w)) in [("S.NO", 8.0), ("Board EnrollNo", 20.0), ("Student Name", 35.0)].iter().enumerate() {
            xl(ws.merge_range(date_row, c as u16, subj_row, c as u16, text, &f.header))?;
            xl(ws.set_column_width(c as u16, *w))?;
        }
        if subjects.is_empty() {
            xl(ws.merge_range(date_row, 3, subj_row, 3, "Signature", &f.header))?;
            xl(ws.set_column_width(3, 30))?;
        }
        for (i, subj) in subjects.iter().enumerate() {
            let c = fixed + i as u16;
            xl(ws.write_string_with_format(date_row, c, &subj.date, &f.header))?;
            xl(ws.write_string_with_format(subj_row, c, &subj.subject, &f.header))?;
            xl(ws.set_column_width(c, 17))?;
        }
        xl(ws.set_row_height(date_row, 28))?;
        xl(ws.set_row_height(subj_row, 28))?;

        for (i, s) in group.iter().enumerate() {
            let r = hdr + 2 + i as u32;
            xl(ws.write_number_with_format(r, 0, (i + 1) as f64, &f.center))?;
            xl(ws.write_string_with_format(r, 1, &s.roll_number, &f.cell))?;
            xl(ws.write_string_with_format(r, 2, &s.name, &f.cell))?;
            for c in 0..extra {
                xl(ws.write_string_with_format(r, fixed + c, "", &f.center))?;
            }
            xl(ws.set_row_height(r, 25))?;
        }
    }
    xl(wb.save(&target))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Seat;
    use calamine::{open_workbook_auto, Reader};

    fn st(roll: &str, section: Option<&str>, branch: Option<&str>) -> Student {
        Student {
            roll_number: roll.into(),
            name: format!("Name {roll}"),
            attendance: 50.0,
            section: section.map(Into::into),
            branch: branch.map(Into::into),
        }
    }

    fn info() -> ReportInfo {
        ReportInfo { exam_title: "EXAM".into(), ..Default::default() }
    }

    #[test]
    fn main_seating_groups_by_section_within_room() {
        let d = tempfile::tempdir().unwrap();
        let seats = vec![
            Seat { seat_number: 1, student: st("1", Some("B"), Some("CSIT")) },
            Seat { seat_number: 2, student: st("2", Some("A"), Some("CSIT")) },
            Seat { seat_number: 3, student: st("3", Some("B"), Some("CSIT")) },
        ];
        let rooms = vec![("R1".to_string(), seats), ("R2".to_string(), vec![])];
        let path = export_main_seating(&rooms, d.path(), &info(), "CSIT").unwrap();
        let mut wb = open_workbook_auto(&path).unwrap();
        let r = wb.worksheet_range("Main Seating").unwrap();
        let rows: Vec<Vec<String>> = r.rows().map(|row| row.iter().map(|c| c.to_string()).collect()).collect();
        // 4 title rows, then the header, then one row per section (A, B); the empty room is skipped.
        assert_eq!(rows[4][0], "S. No.");
        assert_eq!((rows[5][2].as_str(), rows[5][3].as_str()), ("A", "2"));
        assert_eq!((rows[6][2].as_str(), rows[6][3].as_str(), rows[6][4].as_str()), ("B", "1, 3", "2"));
        assert_eq!(rows.len(), 7);
    }

    #[test]
    fn debarred_has_a_sheet_per_branch_section() {
        let d = tempfile::tempdir().unwrap();
        let list = vec![st("2", Some("B"), Some("CSIT")), st("1", Some("A"), Some("CSIT")), st("3", Some(""), Some("CSIT"))];
        let path = export_debarred(&list, d.path(), &info(), 40.0).unwrap();
        let wb = open_workbook_auto(&path).unwrap();
        assert_eq!(wb.sheet_names(), ["CSIT-A", "CSIT-B", "CSIT-Unassigned"]);
    }

    #[test]
    fn debarred_with_nobody_still_writes_a_sheet() {
        let d = tempfile::tempdir().unwrap();
        let path = export_debarred(&[], d.path(), &info(), 40.0).unwrap();
        assert_eq!(open_workbook_auto(&path).unwrap().sheet_names(), ["Debarred"]);
    }

    #[test]
    fn attendance_sheets_carry_exam_columns() {
        let d = tempfile::tempdir().unwrap();
        let students = vec![st("2", Some("A"), None), st("1", Some("A"), None)];
        let subjects = vec![ExamSubject { subject: "MATH".into(), date: "01-Jan-26".into() }];
        let path = export_attendance_sheets(&students, d.path(), &subjects, &info()).unwrap();
        let mut wb = open_workbook_auto(&path).unwrap();
        assert_eq!(wb.sheet_names(), ["Section-A"]);
        let r = wb.worksheet_range("Section-A").unwrap();
        assert_eq!(r.get((4, 3)).unwrap().to_string(), "01-Jan-26");
        assert_eq!(r.get((5, 3)).unwrap().to_string(), "MATH");
        assert_eq!(r.get((6, 1)).unwrap().to_string(), "1"); // sorted by roll
    }

    #[test]
    fn attendance_without_subjects_has_signature_column() {
        let d = tempfile::tempdir().unwrap();
        let path = export_attendance_sheets(&[st("1", None, None)], d.path(), &[], &info()).unwrap();
        let mut wb = open_workbook_auto(&path).unwrap();
        assert_eq!(wb.sheet_names(), ["All Students"]);
        assert_eq!(wb.worksheet_range("All Students").unwrap().get((4, 3)).unwrap().to_string(), "Signature");
    }
}
