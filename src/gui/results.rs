//! Result analysis: pass statistics per subject and a styled section-wise sheet.
use std::path::Path;
use std::sync::Arc;

use crate::academic_session::default_exam_title_today;
use crate::marks_store::Store;
use crate::result_analysis::{
    detect_columns, export_section_excel, overall_pass_percent, summarize, summary_csv, AnalysisSubject, SheetInfo,
    SummaryRow,
};
use crate::table::{excel_sheet_names, read_csv, read_excel_sheet, Table};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::*;
use gpui_kit::*;

use super::ui::*;

pub struct ResultsPage {
    store: Arc<Store>,
    institute: Entity<InputState>,
    department: Entity<InputState>,
    exam_title: Entity<InputState>,
    section: Entity<InputState>,
    pass_marks: Entity<InputState>,
    pin: Entity<InputState>,
    subject_code: Entity<InputState>,
    faculty: Entity<InputState>,
    table: Option<Table>,
    source_label: String,
    file: Option<std::path::PathBuf>,
    sheets: Vec<String>,
    sheet: usize,
    from_session: bool,
    roll_col: Option<usize>,
    name_col: Option<usize>,
    pending_col: Option<String>,
    subjects: Vec<AnalysisSubject>,
    summary: Option<Vec<SummaryRow>>,
    note: Option<Note>,
}

impl ResultsPage {
    pub fn new(store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pin = cx.new(|cx| InputState::new(window, cx).placeholder("6-digit PIN").masked(true));
        Self {
            store,
            institute: new_input(window, cx, "Institute", "SAGAR INSTITUTE OF RESEARCH & TECHNOLOGY"),
            department: new_input(window, cx, "Department", "DEPARTMENT OF CSIT"),
            exam_title: new_input(window, cx, "Exam title", &default_exam_title_today()),
            section: new_input(window, cx, "CSIT- 6th Sem - CSIT--A", ""),
            pass_marks: new_input(window, cx, "40", "40"),
            pin,
            subject_code: new_input(window, cx, "e.g. CN, CSIT-601", ""),
            faculty: new_input(window, cx, "Prof. A. Sharma", ""),
            table: None,
            source_label: String::new(),
            file: None,
            sheets: Vec::new(),
            sheet: 0,
            from_session: false,
            roll_col: None,
            name_col: None,
            pending_col: None,
            subjects: Vec::new(),
            summary: None,
            note: None,
        }
    }

    fn set_table(&mut self, table: Table) {
        let (roll, name) = detect_columns(&table.headers);
        self.roll_col = roll;
        self.name_col = name;
        self.pending_col = None;
        self.summary = None;
        self.table = Some(table);
    }

    fn load_file(&mut self, path: &Path, sheet: Option<usize>) {
        let lower = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let result = match lower.as_str() {
            "csv" => read_csv(path).map(|t| (t, Vec::new(), 0)),
            "xlsx" | "xls" => excel_sheet_names(path).and_then(|names| {
                let idx = sheet.unwrap_or(0).min(names.len().saturating_sub(1));
                let name = names.get(idx).cloned().unwrap_or_default();
                read_excel_sheet(path, &name).map(|t| (t, names, idx))
            }),
            _ => Err(crate::error::DataError::Validation("Unsupported file type. Use .xlsx, .xls, or .csv".into())),
        };
        match result {
            Ok((t, _, _)) if t.rows.is_empty() => self.note = Some(Note::Err("The file has no rows.".into())),
            Ok((t, names, idx)) => {
                self.source_label = format!("{} ({} rows)", path.display(), t.rows.len());
                self.sheets = names;
                self.sheet = idx;
                self.file = Some(path.to_path_buf());
                self.from_session = false;
                self.subjects.clear();
                self.set_table(t);
                self.note = None;
            }
            Err(e) => self.note = Some(Note::Err(format!("Failed to read the file: {e}"))),
        }
    }

    fn load_saved_students(&mut self, cx: &mut Context<Self>) {
        match crate::saved_students::load() {
            Some(list) => {
                let rows = list.iter().map(|s| vec![s.roll_number.clone(), s.name.clone(), s.attendance.to_string()]).collect::<Vec<_>>();
                self.source_label = format!("saved students ({} rows)", rows.len());
                self.sheets.clear();
                self.file = None;
                self.from_session = false;
                self.subjects.clear();
                self.set_table(Table { headers: vec!["Roll Number".into(), "Name".into(), "Attendance Percentage".into()], rows });
                self.note = None;
            }
            None => self.note = Some(Note::Warn("No saved student list yet. Save one on the Saved Students page.".into())),
        }
        cx.notify();
    }

    fn load_session(&mut self, cx: &mut Context<Self>) {
        let pin = text_of(&self.pin, cx);
        let found = if pin.trim().is_empty() { Ok(None) } else { self.store.find_session(&pin) };
        match found {
            Err(e) => self.note = Some(Note::Err(e.to_string())),
            Ok(None) => self.note = Some(Note::Err("Invalid or expired PIN.".into())),
            Ok(Some(s)) => match self.store.export_marks(s.id) {
                Ok((headers, rows)) => {
                    self.source_label = format!("{}: {} students", s.exam_title, rows.len());
                    self.sheets.clear();
                    self.file = None;
                    self.from_session = true;
                    self.subjects.clear();
                    self.set_table(Table { headers, rows });
                    self.roll_col = Some(0);
                    self.name_col = Some(1);
                    self.note = None;
                }
                Err(e) => self.note = Some(Note::Err(e.to_string())),
            },
        }
        cx.notify();
    }

    fn add_subject(&mut self, cx: &mut Context<Self>) {
        let code = text_of(&self.subject_code, cx).trim().to_string();
        match (&self.pending_col, code.is_empty()) {
            (Some(col), false) => {
                self.subjects.push(AnalysisSubject { subject: code, faculty: text_of(&self.faculty, cx).trim().to_string(), column: col.clone() });
                self.note = None;
            }
            _ => self.note = Some(Note::Err("Subject code and a marks column are required.".into())),
        }
        cx.notify();
    }

    fn add_all_session_subjects(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = &self.table {
            for h in t.headers.iter().skip(2) {
                if !self.subjects.iter().any(|s| &s.column == h) {
                    self.subjects.push(AnalysisSubject { subject: h.clone(), faculty: String::new(), column: h.clone() });
                }
            }
        }
        cx.notify();
    }

    fn analyze(&mut self, cx: &mut Context<Self>) {
        let Some(table) = &self.table else { return };
        let pass = match text_of(&self.pass_marks, cx).trim().parse::<f64>() {
            Ok(p) if p >= 0.0 => p,
            _ => {
                self.note = Some(Note::Err("Pass marks must be a number.".into()));
                return cx.notify();
            }
        };
        self.note = if self.roll_col.is_none() && self.name_col.is_none() {
            Some(Note::Err("Pick the roll number or name column.".into()))
        } else if self.subjects.is_empty() {
            Some(Note::Err("Add at least one subject.".into()))
        } else {
            match summarize(table, self.name_col, &self.subjects, pass) {
                Ok(rows) => {
                    self.summary = Some(rows);
                    None
                }
                Err(e) => Some(Note::Err(e.to_string())),
            }
        };
        cx.notify();
    }

    fn save_to(&mut self, dir: &Path, cx: &mut Context<Self>) {
        let (Some(table), Some(summary)) = (&self.table, &self.summary) else { return };
        let pass = text_of(&self.pass_marks, cx).trim().parse::<f64>().unwrap_or(40.0);
        let (institute, department, exam_title, section) = (
            text_of(&self.institute, cx),
            text_of(&self.department, cx),
            text_of(&self.exam_title, cx),
            text_of(&self.section, cx),
        );
        let info = SheetInfo { institute: institute.trim(), department: department.trim(), exam_title: exam_title.trim(), section: section.trim() };
        let saved = export_section_excel(table, self.roll_col, self.name_col, &self.subjects, pass, &info, dir)
            .map_err(|e| e.to_string())
            .and_then(|p| std::fs::write(dir.join("result_summary.csv"), summary_csv(summary)).map(|_| p).map_err(|e| e.to_string()));
        self.note = Some(match saved {
            Ok(_) => Note::Ok(format!("Saved result_section_wise.xlsx and result_summary.csv in {}", dir.display())),
            Err(e) => Note::Err(e),
        });
        cx.notify();
    }

    fn chips(&self, id: &'static str, headers: &[String], selected: impl Fn(usize) -> bool, on: impl Fn(&mut Self, usize) + Clone + 'static, cx: &mut Context<Self>) -> Div {
        let mut row = div().h_flex().flex_wrap().gap_2();
        for (i, h) in headers.iter().enumerate() {
            let on = on.clone();
            let b = Button::new((id, i)).compact().label(h.clone()).on_click(cx.listener(move |this, _, _, cx| {
                on(this, i);
                cx.notify();
            }));
            row = row.child(if selected(i) { b.primary() } else { b.outline() });
        }
        row
    }

    fn source_card(&self, cx: &mut Context<Self>) -> Div {
        let mut c = card("Data source", cx).child(
            div()
                .h_flex()
                .gap_3()
                .items_end()
                .child(Button::new("res-file").icon(IconName::FolderOpen).label("Choose result file…").on_click(cx.listener(|this, _, window, cx| {
                    pick_path(window, cx, false, |this, path, _, cx| {
                        this.load_file(&path, None);
                        cx.notify();
                    });
                    let _ = this;
                })))
                .child(div().w(px(40.)).child(muted("or", cx)))
                .child(div().w(px(160.)).child(Input::new(&self.pin)))
                .child(Button::new("res-pin").outline().label("Load marks entry session").on_click(cx.listener(|this, _, _, cx| this.load_session(cx)))),
        )
        .child(
            div()
                .h_flex()
                .gap_2()
                .child(Button::new("res-saved").ghost().label("Use saved students").on_click(cx.listener(|this, _, _, cx| this.load_saved_students(cx))))
                .child(Button::new("res-tmpl").ghost().label("Template…").on_click(cx.listener(|this, _, window, cx| {
                    pick_save(window, cx, "result_analysis_template.csv", |this, path, _, cx| {
                        this.note = Some(match std::fs::write(&path, crate::templates::RESULT_CSV) {
                            Ok(()) => Note::Ok(format!("Template saved to {}", path.display())),
                            Err(e) => Note::Err(e.to_string()),
                        });
                        cx.notify();
                    });
                    let _ = this;
                }))),
        );
        if !self.source_label.is_empty() {
            c = c.child(muted(format!("Using {}", self.source_label), cx));
        }
        if let Some(t) = &self.table {
            let cols: Vec<&String> = t.headers.iter().take(6).collect();
            let mut preview = div().v_flex().child(trow(&cols.iter().map(|h| (h.as_str(), 120.0, false)).collect::<Vec<_>>(), true, cx));
            for row in t.rows.iter().take(5) {
                preview = preview.child(trow(&row.iter().take(6).map(|c| (c.as_str(), 120.0, false)).collect::<Vec<_>>(), false, cx));
            }
            c = c.child(muted(format!("Preview: first {} of {} rows", t.rows.len().min(5), t.rows.len()), cx)).child(preview);
        }
        if self.sheets.len() > 1 {
            let file = self.file.clone();
            c = c.child(field(
                "Sheet",
                self.chips("sheet", &self.sheets, |i| i == self.sheet, move |this, i| {
                    if let Some(f) = &file {
                        this.load_file(f, Some(i));
                    }
                }, cx),
                cx,
            ));
        }
        if let (Some(t), false) = (&self.table, self.from_session) {
            let h = t.headers.clone();
            let (roll, name) = (self.roll_col, self.name_col);
            c = c
                .child(field("Roll / enrollment column", self.chips("roll", &h, move |i| Some(i) == roll, |this, i| this.roll_col = Some(i), cx), cx))
                .child(field("Student name column", self.chips("name", &h, move |i| Some(i) == name, |this, i| this.name_col = Some(i), cx), cx));
        }
        c
    }

    fn subjects_card(&self, cx: &mut Context<Self>) -> Div {
        let Some(t) = &self.table else { return div() };
        let skip = if self.from_session { 2 } else { 0 };
        let cols: Vec<String> = t.headers.iter().skip(skip).cloned().collect();
        let pending = self.pending_col.clone();
        let mut list = div().v_flex();
        if !self.subjects.is_empty() {
            list = list.child(trow(&[("Subject", 180.0, false), ("Faculty", 200.0, false), ("Marks column", 200.0, false)], true, cx));
        }
        for (i, s) in self.subjects.iter().enumerate() {
            list = list.child(
                trow(&[(&s.subject, 180.0, false), (&s.faculty, 200.0, false), (&s.column, 200.0, false)], false, cx)
                    .child(div().flex_1())
                    .child(Button::new(("rm-subj", i)).ghost().compact().icon(IconName::Delete).tooltip("Remove subject").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.subjects.remove(i);
                            this.summary = None;
                            cx.notify();
                        },
                    ))),
            );
        }
        let mut c = card("Subjects", cx)
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_end()
                    .child(div().w(px(220.)).child(text_field("Subject code / name", &self.subject_code, cx)))
                    .child(div().w(px(220.)).child(text_field("Faculty", &self.faculty, cx)))
                    .child(Button::new("add-res-subj").primary().label("Add").on_click(cx.listener(|this, _, _, cx| this.add_subject(cx)))),
            )
            .child(field(
                "Marks column (from the data)",
                self.chips("mcol", &cols, move |i| pending.as_deref() == cols_at(i, skip, &self.table), move |this, i| {
                    this.pending_col = this.table.as_ref().and_then(|t| t.headers.get(i + skip).cloned());
                }, cx),
                cx,
            ));
        if self.from_session {
            c = c.child(Button::new("add-all").outline().compact().label("Add all session subjects").on_click(cx.listener(|this, _, _, cx| this.add_all_session_subjects(cx))));
        }
        c.child(list)
    }

    fn summary_view(&self, rows: &[SummaryRow], cx: &mut Context<Self>) -> Div {
        let mut t = div().v_flex().child(trow(
            &[("Subject", 140.0, false), ("Faculty", 150.0, false), ("Total", 55.0, true), ("Appeared", 75.0, true), ("Passed", 65.0, true), ("Failed", 60.0, true), ("Pass %", 65.0, true), ("Average", 70.0, true), ("Topper", 180.0, false)],
            true,
            cx,
        ));
        for r in rows {
            t = t.child(trow(
                &[
                    (&r.subject, 140.0, false),
                    (&r.faculty, 150.0, false),
                    (&r.total.to_string(), 55.0, true),
                    (&r.appeared.to_string(), 75.0, true),
                    (&r.passed.to_string(), 65.0, true),
                    (&r.failed.to_string(), 60.0, true),
                    (&r.pass_percent.to_string(), 65.0, true),
                    (&r.average.to_string(), 70.0, true),
                    (&r.topper, 180.0, false),
                ],
                false,
                cx,
            ));
        }
        let students = rows.first().map_or(0, |r| r.total);
        let mut dash = div().h_flex().gap_8();
        for (name, value) in [
            ("Total students", students.to_string()),
            ("Subjects", rows.len().to_string()),
            ("Average pass %", format!("{:.2}", overall_pass_percent(rows))),
            ("Pass marks", text_of(&self.pass_marks, cx)),
        ] {
            dash = dash.child(div().v_flex().child(muted(name, cx)).child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(value)));
        }
        card("Subject-wise summary", cx)
            .child(dash)
            .child(t)
            .child(Button::new("res-save").icon(IconName::ArrowDown).label("Save Excel + CSV to folder…").on_click(cx.listener(|this, _, window, cx| {
                pick_path(window, cx, true, |this, dir, _, cx| this.save_to(&dir, cx));
                let _ = this;
            })))
    }
}

/// Header name `i` of the marks-column chips (headers after the first `skip`).
fn cols_at(i: usize, skip: usize, table: &Option<Table>) -> Option<&str> {
    table.as_ref().and_then(|t| t.headers.get(i + skip)).map(String::as_str)
}

impl Render for ResultsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut page = div()
            .v_flex()
            .gap_4()
            .max_w(px(1000.))
            .child(
                card("Header information", cx).child(
                    div()
                        .h_flex()
                        .gap_3()
                        .child(div().flex_1().child(text_field("Institute", &self.institute, cx)))
                        .child(div().flex_1().child(text_field("Department", &self.department, cx)))
                        .child(div().flex_1().child(text_field("Exam title", &self.exam_title, cx)))
                        .child(div().flex_1().child(text_field("Section", &self.section, cx))),
                ),
            )
            .child(self.source_card(cx))
            .children(self.table.is_none().then(|| {
                muted("Nothing loaded yet. Choose a result file (or drop one here), or enter a marks entry PIN, then add subjects and generate the analysis.", cx)
            }))
            .child(self.subjects_card(cx));
        if self.table.is_some() {
            page = page.child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_end()
                    .child(div().w(px(140.)).child(text_field("Pass marks", &self.pass_marks, cx)))
                    .child(Button::new("analyze").primary().label("Generate result analysis").on_click(cx.listener(|this, _, _, cx| this.analyze(cx)))),
            );
        }
        let summary = self.summary.as_ref().map(|rows| self.summary_view(rows, cx));
        page = page.children(self.note.as_ref().map(|n| n.view(cx))).children(summary);
        div()
            .id("results-scroll")
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    this.load_file(path, None);
                    cx.notify();
                }
            }))
            .size_full().overflow_y_scroll().px_6().pt_4().pb_6().child(page)
    }
}
