//! Result analysis: per-subject pass statistics and a styled section-wise result sheet.
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, Workbook};

use crate::error::{invalid, Result};
use crate::exporters::xl;
use crate::table::Table;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisSubject {
    pub subject: String,
    pub faculty: String,
    /// Header of the marks column in the data table.
    pub column: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SummaryRow {
    pub subject: String,
    pub faculty: String,
    pub total: usize,
    pub appeared: usize,
    pub passed: usize,
    pub failed: usize,
    pub pass_percent: f64,
    pub average: f64,
    pub topper: String,
}

pub struct SheetInfo<'a> {
    pub institute: &'a str,
    pub department: &'a str,
    pub exam_title: &'a str,
    pub section: &'a str,
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Guess the roll-number and name columns from common header spellings.
pub fn detect_columns(headers: &[String]) -> (Option<usize>, Option<usize>) {
    const ROLL: [&str; 7] = ["roll", "rollno", "rollnumber", "enrollment", "enrollno", "enrollmentno", "boardenrollno"];
    const NAME: [&str; 3] = ["name", "studentname", "student"];
    let find = |aliases: &[&str]| headers.iter().position(|h| aliases.contains(&norm(h).as_str()) || (aliases == ROLL && norm(h) == "boardenroll"));
    (find(&ROLL), find(&NAME))
}

fn marks_of(table: &Table, col: usize) -> Vec<Option<f64>> {
    table.rows.iter().map(|r| r[col].trim().parse::<f64>().ok().filter(|v| v.is_finite())).collect()
}

pub fn summarize(
    table: &Table,
    name_col: Option<usize>,
    subjects: &[AnalysisSubject],
    pass_marks: f64,
) -> Result<Vec<SummaryRow>> {
    let mut out = Vec::new();
    for s in subjects {
        let Some(col) = table.column(&s.column) else {
            return invalid(format!("Marks column '{}' for {} was not found in the data.", s.column, s.subject));
        };
        let marks = marks_of(table, col);
        let valid: Vec<f64> = marks.iter().flatten().copied().collect();
        let appeared = valid.len();
        let passed = valid.iter().filter(|m| **m >= pass_marks).count();
        // First student holding the highest mark, like pandas idxmax.
        let top = marks
            .iter()
            .enumerate()
            .filter_map(|(i, m)| m.map(|m| (i, m)))
            .fold(None::<(usize, f64)>, |best, (i, m)| match best {
                Some((_, bm)) if bm >= m => best,
                _ => Some((i, m)),
            });
        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        out.push(SummaryRow {
            subject: s.subject.clone(),
            faculty: s.faculty.clone(),
            total: table.rows.len(),
            appeared,
            passed,
            failed: appeared - passed,
            pass_percent: if appeared > 0 { round2(passed as f64 / appeared as f64 * 100.0) } else { 0.0 },
            average: if appeared > 0 { round2(valid.iter().sum::<f64>() / appeared as f64) } else { 0.0 },
            topper: match (top, name_col) {
                (Some((i, _)), Some(n)) => table.rows[i][n].trim().to_string(),
                (Some(_), None) => String::new(),
                (None, _) => "N/A".into(),
            },
        });
    }
    Ok(out)
}

/// Overall pass percentage across all subjects (passed / appeared).
pub fn overall_pass_percent(rows: &[SummaryRow]) -> f64 {
    let appeared: usize = rows.iter().map(|r| r.appeared).sum();
    let passed: usize = rows.iter().map(|r| r.passed).sum();
    if appeared == 0 { 0.0 } else { ((passed as f64 / appeared as f64) * 10000.0).round() / 100.0 }
}

pub fn summary_csv(rows: &[SummaryRow]) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    let _ = w.write_record(["Subject", "Faculty", "Total", "Appeared", "Passed", "Failed", "Pass %", "Average Marks", "Topper"]);
    for r in rows {
        let _ = w.write_record([
            r.subject.clone(),
            r.faculty.clone(),
            r.total.to_string(),
            r.appeared.to_string(),
            r.passed.to_string(),
            r.failed.to_string(),
            r.pass_percent.to_string(),
            r.average.to_string(),
            r.topper.clone(),
        ]);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

/// Styled sheet: 4 title rows, faculty/subject header, one row per student; failing marks in red.
pub fn export_section_excel(
    table: &Table,
    roll_col: Option<usize>,
    name_col: Option<usize>,
    subjects: &[AnalysisSubject],
    pass_marks: f64,
    info: &SheetInfo,
    dir: &Path,
) -> Result<PathBuf> {
    let center = |f: Format| f.set_align(FormatAlign::Center).set_align(FormatAlign::VerticalCenter);
    let title = center(Format::new().set_bold().set_font_size(12).set_border(FormatBorder::Thin));
    let col_hdr = center(Format::new().set_bold().set_border(FormatBorder::Thin).set_background_color(0xD9E1F2).set_text_wrap());
    let cell = center(Format::new().set_border(FormatBorder::Thin));
    let fail = center(Format::new().set_border(FormatBorder::Thin).set_font_color(Color::RGB(0xFF0000)));

    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    xl(ws.set_name("Result"))?;
    let last_col = 2 + subjects.len() as u16;
    xl(ws.set_column_width(0, 6))?;
    xl(ws.set_column_width(1, 20))?;
    xl(ws.set_column_width(2, 30))?;
    for c in 3..=last_col {
        xl(ws.set_column_width(c, 16))?;
    }
    for (row, (text, h)) in [(info.institute, 20.0), (info.department, 18.0), (info.exam_title, 16.0), (info.section, 16.0)]
        .iter()
        .enumerate()
    {
        xl(ws.set_row_height(row as u32, *h))?;
        xl(ws.merge_range(row as u32, 0, row as u32, last_col, text, &title))?;
    }
    xl(ws.set_row_height(4, 20))?;
    xl(ws.set_row_height(5, 18))?;
    for (c, text) in ["S.NO", "Board EnrollNo", "Student Name"].iter().enumerate() {
        xl(ws.merge_range(4, c as u16, 5, c as u16, text, &col_hdr))?;
    }
    let cols: Vec<Option<usize>> = subjects.iter().map(|s| table.column(&s.column)).collect();
    for (i, s) in subjects.iter().enumerate() {
        xl(ws.write_string_with_format(4, 3 + i as u16, &s.faculty, &col_hdr))?;
        xl(ws.write_string_with_format(5, 3 + i as u16, &s.subject, &col_hdr))?;
    }
    for (i, row) in table.rows.iter().enumerate() {
        let r = 6 + i as u32;
        xl(ws.write_number_with_format(r, 0, (i + 1) as f64, &cell))?;
        xl(ws.write_string_with_format(r, 1, roll_col.map_or("", |c| row[c].trim()), &cell))?;
        xl(ws.write_string_with_format(r, 2, name_col.map_or("", |c| row[c].trim()), &cell))?;
        for (j, col) in cols.iter().enumerate() {
            let raw = col.map_or("", |c| row[c].trim());
            let c = 3 + j as u16;
            match raw.parse::<f64>().ok().filter(|v| v.is_finite()) {
                Some(v) => xl(ws.write_number_with_format(r, c, v, if v < pass_marks { &fail } else { &cell }))?,
                None => xl(ws.write_string_with_format(r, c, raw, &cell))?,
            };
        }
    }
    let target = dir.join("result_section_wise.xlsx");
    std::fs::create_dir_all(dir)?;
    xl(wb.save(&target))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        let h = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        Table {
            headers: h(&["Board EnrollNo", "Student Name", "Math", "Phy"]),
            rows: vec![
                h(&["1", "Asha", "35", "AB"]),
                h(&["2", "Bala", "45", "30"]),
                h(&["3", "Chitra", "45", ""]),
                h(&["4", "Dev", "10", "50"]),
            ],
        }
    }

    fn subj(name: &str) -> AnalysisSubject {
        AnalysisSubject { subject: name.into(), faculty: "Prof".into(), column: name.into() }
    }

    #[test]
    fn detects_roll_and_name_columns() {
        let t = table();
        assert_eq!(detect_columns(&t.headers), (Some(0), Some(1)));
        assert_eq!(detect_columns(&["x".to_string()]), (None, None));
    }

    #[test]
    fn summary_counts_pass_fail_and_ignores_absent() {
        let rows = summarize(&table(), Some(1), &[subj("Math"), subj("Phy")], 40.0).unwrap();
        let m = &rows[0];
        assert_eq!((m.total, m.appeared, m.passed, m.failed), (4, 4, 2, 2));
        assert_eq!((m.pass_percent, m.average), (50.0, 33.75));
        assert_eq!(m.topper, "Bala"); // first of the two 45s
        let p = &rows[1];
        assert_eq!((p.appeared, p.passed, p.failed), (2, 1, 1));
        assert_eq!(overall_pass_percent(&rows), 50.0);
    }

    #[test]
    fn nobody_appeared_gives_zero_and_na() {
        let mut t = table();
        for r in &mut t.rows {
            r[2] = "AB".into();
        }
        let rows = summarize(&t, Some(1), &[subj("Math")], 40.0).unwrap();
        assert_eq!((rows[0].appeared, rows[0].pass_percent, rows[0].topper.as_str()), (0, 0.0, "N/A"));
    }

    #[test]
    fn missing_column_is_an_error() {
        assert!(summarize(&table(), None, &[subj("Chem")], 40.0).is_err());
    }

    #[test]
    fn csv_and_excel_are_written() {
        let d = tempfile::tempdir().unwrap();
        let rows = summarize(&table(), Some(1), &[subj("Math")], 40.0).unwrap();
        assert!(summary_csv(&rows).starts_with("Subject,Faculty"));
        let info = SheetInfo { institute: "I", department: "D", exam_title: "E", section: "S" };
        let p = export_section_excel(&table(), Some(0), Some(1), &[subj("Math")], 40.0, &info, d.path()).unwrap();
        use calamine::{open_workbook_auto, Reader};
        let range = open_workbook_auto(&p).unwrap().worksheet_range("Result").unwrap();
        assert_eq!(range.get((6, 2)).unwrap().to_string(), "Asha");
        assert_eq!(range.get((5, 3)).unwrap().to_string(), "Math");
    }
}
