use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::academic_session::default_exam_title_today;
use crate::allocator::seat_numbers;
use crate::io_utils::{load_rooms, load_students};
use crate::marks_store::Store;
use crate::models::{Room, Student};
use crate::service::SeatingConfig;
use crate::sirt_exporters::{ExamSubject, ReportInfo};
use crate::table::is_sqlite;
use crate::workflow::{generate, GenerateRequest, Generated};
use chrono::{Local, NaiveDate};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::*;
use gpui_kit::*;

use super::ui::*;

const DATE_FORMAT: &str = "%d-%b-%y";

struct Done {
    generated: Generated,
    out_dir: PathBuf,
}

pub struct SeatingPage {
    store: Arc<Store>,
    institute: Entity<InputState>,
    department: Entity<InputState>,
    exam_title: Entity<InputState>,
    semester: Entity<InputState>,
    students_table: Entity<InputState>,
    rooms_table: Entity<InputState>,
    room_no: Entity<InputState>,
    room_cap: Entity<InputState>,
    subject: Entity<InputState>,
    subject_date: Entity<InputState>,
    cutoff: Entity<InputState>,
    seed: Entity<InputState>,
    max_marks: Entity<InputState>,
    students: Vec<Student>,
    students_note: Option<Note>,
    rooms: Vec<Room>,
    rooms_note: Option<Note>,
    subjects: Vec<ExamSubject>,
    subjects_note: Option<Note>,
    alternate: bool,
    shuffle: bool,
    open_marks: bool,
    out_dir: Option<PathBuf>,
    result: Option<Done>,
    error: Option<Note>,
}

impl SeatingPage {
    pub fn new(store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let info = ReportInfo::default();
        Self {
            store,
            institute: new_input(window, cx, "Institute name", &info.institute),
            department: new_input(window, cx, "Department", &info.department),
            exam_title: new_input(window, cx, "Exam title", &default_exam_title_today()),
            semester: new_input(window, cx, "Semester", &info.semester),
            students_table: new_input(window, cx, "Table (SQLite only)", "students"),
            rooms_table: new_input(window, cx, "Table (SQLite only)", "rooms"),
            room_no: new_input(window, cx, "F-307", ""),
            room_cap: new_input(window, cx, "Capacity", "40"),
            subject: new_input(window, cx, "CSIT-401 (M-III)", ""),
            subject_date: new_input(window, cx, "dd-Mon-yy", &Local::now().format(DATE_FORMAT).to_string()),
            cutoff: new_input(window, cx, "40", "40"),
            seed: new_input(window, cx, "42", "42"),
            max_marks: new_input(window, cx, "30", "30"),
            students: Vec::new(),
            students_note: None,
            rooms: Vec::new(),
            rooms_note: None,
            subjects: Vec::new(),
            subjects_note: None,
            alternate: false,
            shuffle: false,
            open_marks: false,
            out_dir: None,
            result: None,
            error: None,
        }
    }

    fn spec(path: &Path, table: &str) -> String {
        let table = table.trim();
        if is_sqlite(path) && !table.is_empty() {
            format!("{}::{table}", path.display())
        } else {
            path.display().to_string()
        }
    }

    fn choose_students(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_path(window, cx, false, |this, path, _, cx| {
            let table = text_of(&this.students_table, cx);
            this.students_note = Some(match load_students(&Self::spec(&path, &table)) {
                Ok(l) => {
                    let sections: std::collections::BTreeSet<_> =
                        l.students.iter().filter_map(|s| s.section.as_deref()).collect();
                    let mut msg = format!("Loaded {} students", l.students.len());
                    if !sections.is_empty() {
                        msg += &format!(" across {} section(s)", sections.len());
                    }
                    if l.skipped_bad_attendance > 0 {
                        msg += &format!(". {} had unreadable attendance and were left out", l.skipped_bad_attendance);
                    }
                    if l.skipped_duplicates > 0 {
                        msg += &format!(". {} duplicate roll number(s) skipped", l.skipped_duplicates);
                    }
                    if !l.skipped_sheets.is_empty() {
                        msg += &format!(". Skipped sheets: {}", l.skipped_sheets.join(", "));
                    }
                    let warn = l.skipped_bad_attendance > 0 || l.skipped_duplicates > 0;
                    this.students = l.students;
                    if warn { Note::Warn(msg) } else { Note::Ok(msg) }
                }
                Err(e) => {
                    this.students.clear();
                    Note::Err(format!("Could not read students file: {e}"))
                }
            });
            cx.notify();
        });
    }

    fn choose_rooms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_path(window, cx, false, |this, path, _, cx| {
            let table = text_of(&this.rooms_table, cx);
            this.rooms_note = Some(match load_rooms(&Self::spec(&path, &table)) {
                Ok(rooms) => {
                    let n = rooms.len();
                    this.rooms = rooms;
                    Note::Ok(format!("Loaded {n} rooms"))
                }
                Err(e) => Note::Err(format!("Could not read rooms file: {e}")),
            });
            cx.notify();
        });
    }

    fn add_room(&mut self, cx: &mut Context<Self>) {
        let number = text_of(&self.room_no, cx).trim().to_string();
        let cap = text_of(&self.room_cap, cx).trim().parse::<u32>().ok().filter(|c| (1..=10000).contains(c));
        self.rooms_note = Some(if number.is_empty() {
            Note::Err("Room Number is required.".into())
        } else if self.rooms.iter().any(|r| r.number == number) {
            Note::Err(format!("Room {number} already added."))
        } else if let Some(capacity) = cap {
            self.rooms.push(Room { number, capacity });
            Note::Ok(format!("{} room(s) added", self.rooms.len()))
        } else {
            Note::Err("Capacity must be a whole number from 1 to 10000.".into())
        });
        cx.notify();
    }

    fn add_subject(&mut self, cx: &mut Context<Self>) {
        let subject = text_of(&self.subject, cx).trim().to_string();
        let date = text_of(&self.subject_date, cx).trim().to_string();
        self.subjects_note = Some(if subject.is_empty() {
            Note::Err("Subject is required.".into())
        } else if NaiveDate::parse_from_str(&date, DATE_FORMAT).is_err() {
            Note::Err("Exam date must look like 05-Mar-26.".into())
        } else {
            self.subjects.push(ExamSubject { subject, date });
            Note::Ok(format!("{} subject(s) in the timetable", self.subjects.len()))
        });
        cx.notify();
    }

    fn cutoff_value(&self, cx: &App) -> Option<f64> {
        text_of(&self.cutoff, cx).trim().parse::<f64>().ok().filter(|c| (0.0..=100.0).contains(c))
    }

    fn effective_capacity(&self) -> usize {
        self.rooms.iter().map(|r| seat_numbers(r.capacity, self.alternate).len()).sum()
    }

    /// Why Generate is unavailable, or `None` when it can run.
    fn blocked_reason(&self, cx: &App) -> Option<String> {
        let Some(cutoff) = self.cutoff_value(cx) else {
            return Some("Attendance cutoff must be a number from 0 to 100.".into());
        };
        if self.students.is_empty() {
            return Some("Choose a students file first.".into());
        }
        if self.rooms.is_empty() {
            return Some("Add at least one room.".into());
        }
        let eligible = self.students.iter().filter(|s| s.attendance >= cutoff).count();
        let capacity = self.effective_capacity();
        if capacity < eligible {
            return Some(format!("Room capacity ({capacity}) is lower than the {eligible} eligible students."));
        }
        if self.open_marks && self.subjects.is_empty() {
            return Some("Add subjects to the timetable to open marks entry.".into());
        }
        None
    }

    fn generate(&mut self, cx: &mut Context<Self>) {
        self.result = None;
        let Some(cutoff) = self.cutoff_value(cx) else { return };
        let info = ReportInfo {
            institute: text_of(&self.institute, cx).trim().to_string(),
            department: text_of(&self.department, cx).trim().to_string(),
            exam_title: text_of(&self.exam_title, cx).trim().to_string(),
            semester: text_of(&self.semester, cx).trim().to_string(),
        };
        let config = SeatingConfig {
            attendance_cutoff: cutoff,
            shuffle_students: self.shuffle,
            random_seed: self.shuffle.then(|| text_of(&self.seed, cx).trim().parse().unwrap_or(42)),
            alternate_seats: self.alternate,
        };
        let max_marks = match self.open_marks.then(|| text_of(&self.max_marks, cx).trim().parse::<f64>()) {
            Some(Ok(m)) => Some(m),
            Some(Err(_)) => {
                self.error = Some(Note::Err("Max marks must be a number.".into()));
                return;
            }
            None => None,
        };
        let out_dir = self
            .out_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from("output").join(Local::now().format("run-%Y%m%d-%H%M%S").to_string()));
        self.error = match generate(&GenerateRequest {
            students: &self.students,
            rooms: &self.rooms,
            config: &config,
            info: &info,
            subjects: &self.subjects,
            out_dir: &out_dir,
            open_marks: max_marks,
            store: &self.store,
        }) {
            Ok(generated) => {
                self.result = Some(Done { generated, out_dir });
                None
            }
            Err(e) => Some(Note::Err(e.to_string())),
        };
        cx.notify();
    }

    fn students_card(&self, cx: &mut Context<Self>) -> Div {
        card("1. Students", cx)
            .child(muted("Required columns: Roll Number, Name, Attendance Percentage. Optional: Section, Branch.", cx))
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        Button::new("pick-students")
                            .primary()
                            .label("Choose students file…")
                            .on_click(cx.listener(|this, _, window, cx| this.choose_students(window, cx))),
                    )
                    .child(div().w(px(220.)).child(text_field("SQLite table", &self.students_table, cx))),
            )
            .children(self.students_note.as_ref().map(|n| n.view(cx)))
    }

    fn rooms_card(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex().gap_1();
        for (i, r) in self.rooms.iter().enumerate() {
            list = list.child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_center()
                    .child(cells(&[(&(i + 1).to_string(), 30.0), (&r.number, 160.0), (&r.capacity.to_string(), 80.0)], false))
                    .child(Button::new(("del-room", i)).outline().compact().label("Delete").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.rooms.remove(i);
                            cx.notify();
                        },
                    ))),
            );
        }
        card("2. Rooms", cx)
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_end()
                    .child(div().w(px(180.)).child(text_field("Room number", &self.room_no, cx)))
                    .child(div().w(px(120.)).child(text_field("Capacity", &self.room_cap, cx)))
                    .child(Button::new("add-room").primary().label("Add").on_click(cx.listener(|this, _, _, cx| this.add_room(cx))))
                    .child(div().w(px(24.)))
                    .child(
                        Button::new("pick-rooms")
                            .outline()
                            .label("Load rooms file…")
                            .on_click(cx.listener(|this, _, window, cx| this.choose_rooms(window, cx))),
                    )
                    .child(div().w(px(180.)).child(text_field("SQLite table", &self.rooms_table, cx))),
            )
            .children(self.rooms_note.as_ref().map(|n| n.view(cx)))
            .child(list)
            .children((!self.rooms.is_empty()).then(|| {
                Button::new("clear-rooms").outline().compact().label("Clear all rooms").on_click(cx.listener(|this, _, _, cx| {
                    this.rooms.clear();
                    cx.notify();
                }))
            }))
    }

    fn timetable_card(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex().gap_1();
        for (i, s) in self.subjects.iter().enumerate() {
            list = list.child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_center()
                    .child(cells(&[(&(i + 1).to_string(), 30.0), (&s.subject, 260.0), (&s.date, 100.0)], false))
                    .child(Button::new(("del-subj", i)).outline().compact().label("Delete").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.subjects.remove(i);
                            cx.notify();
                        },
                    ))),
            );
        }
        card("3. Exam timetable", cx)
            .child(muted("These become columns in the attendance sheets (and the subjects for marks entry).", cx))
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_end()
                    .child(div().w(px(260.)).child(text_field("Subject", &self.subject, cx)))
                    .child(div().w(px(140.)).child(text_field("Exam date", &self.subject_date, cx)))
                    .child(Button::new("add-subj").primary().label("Add").on_click(cx.listener(|this, _, _, cx| this.add_subject(cx)))),
            )
            .children(self.subjects_note.as_ref().map(|n| n.view(cx)))
            .child(list)
    }

    fn options_card(&self, cx: &mut Context<Self>) -> Div {
        let cutoff = self.cutoff_value(cx);
        let eligible = cutoff.map(|c| self.students.iter().filter(|s| s.attendance >= c).count());
        let mut stats = div().h_flex().gap_6();
        if let (Some(e), false) = (eligible, self.students.is_empty()) {
            let cap = if self.rooms.is_empty() { "-".to_string() } else { self.effective_capacity().to_string() };
            let label = if self.alternate { "Effective capacity (alternate seats)" } else { "Room capacity" };
            for (name, value) in
                [("Eligible", e.to_string()), ("Debarred", (self.students.len() - e).to_string()), (label, cap)]
            {
                stats = stats.child(
                    div().v_flex().child(muted(name, cx)).child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(value)),
                );
            }
        }
        card("4. Options", cx)
            .child(
                div()
                    .h_flex()
                    .gap_4()
                    .items_end()
                    .child(div().w(px(160.)).child(text_field("Attendance cutoff (%)", &self.cutoff, cx)))
                    .child(Checkbox::new("alt").label("Alternate seats").checked(self.alternate).on_click(cx.listener(
                        |this, v: &bool, _, cx| {
                            this.alternate = *v;
                            cx.notify();
                        },
                    )))
                    .child(Checkbox::new("shuf").label("Shuffle students").checked(self.shuffle).on_click(cx.listener(
                        |this, v: &bool, _, cx| {
                            this.shuffle = *v;
                            cx.notify();
                        },
                    )))
                    .child(div().w(px(120.)).child(text_field("Shuffle seed", &self.seed, cx))),
            )
            .child(stats)
    }

    fn marks_card(&self, cx: &mut Context<Self>) -> Div {
        card("Marks entry (optional)", cx).child(
            div()
                .h_flex()
                .gap_4()
                .items_end()
                .child(
                    Checkbox::new("open-marks")
                        .label("Open marks entry for the eligible students")
                        .checked(self.open_marks)
                        .on_click(cx.listener(|this, v: &bool, _, cx| {
                            this.open_marks = *v;
                            cx.notify();
                        })),
                )
                .child(div().w(px(120.)).child(text_field("Max marks", &self.max_marks, cx))),
        )
    }

    fn result_card(&self, done: &Done, cx: &mut Context<Self>) -> Div {
        let g = &done.generated;
        let m = &g.summary;
        let mut metrics = div().h_flex().gap_6();
        for (name, v) in [
            ("Total", m.total_students),
            ("Eligible", m.eligible_students),
            ("Allocated", m.allocated_students),
            ("Debarred", m.not_eligible_students),
        ] {
            metrics = metrics
                .child(div().v_flex().child(muted(name, cx)).child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(v.to_string())));
        }
        let mut rooms = div().v_flex().gap_1().child(cells(&[("Room", 140.0), ("Students", 80.0), ("From", 120.0), ("To", 120.0)], true));
        for r in &g.rooms {
            rooms = rooms.child(cells(&[(&r.room, 140.0), (&r.students.to_string(), 80.0), (&r.from, 120.0), (&r.to, 120.0)], false));
        }
        let mut files = div().v_flex().gap_1();
        for f in &g.files {
            files = files.child(muted(f.display().to_string(), cx));
        }
        let out_dir = done.out_dir.clone();
        let mut buttons = div().h_flex().gap_3().child(
            Button::new("open-out").primary().label("Open output folder").on_click(cx.listener(move |_, _, _, cx| {
                cx.reveal_path(&std::fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone()));
            })),
        );
        let mut card = card("Seating plan generated", cx).child(metrics);
        if let Some(pin) = &g.pin {
            let copy = pin.clone();
            card = card.child(
                div()
                    .h_flex()
                    .gap_3()
                    .items_center()
                    .child(muted("Marks entry PIN (valid 7 days)", cx))
                    .child(div().text_2xl().font_weight(FontWeight::BOLD).child(pin.clone()))
                    .child(Button::new("copy-pin").outline().compact().label("Copy").on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    }))),
            );
        }
        buttons = buttons.child(muted(format!("{} files in {}", g.files.len(), done.out_dir.display()), cx));
        card.children(g.warning.clone().map(|w| Note::Warn(w).view(cx))).child(rooms).child(buttons).child(files)
    }
}

impl Render for SeatingPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let blocked = self.blocked_reason(cx);
        let out_label = self
            .out_dir
            .as_ref()
            .map_or("Reports go to a new folder under ./output".to_string(), |p| format!("Reports go to {}", p.display()));
        div()
            .id("seating-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .child(
                div()
                    .v_flex()
                    .gap_4()
                    .max_w(px(1000.))
                    .child(
                        card("Institute details", cx).child(
                            div()
                                .h_flex()
                                .gap_3()
                                .child(div().flex_1().child(text_field("Institute", &self.institute, cx)))
                                .child(div().flex_1().child(text_field("Department", &self.department, cx)))
                                .child(div().flex_1().child(text_field("Exam title", &self.exam_title, cx)))
                                .child(div().w(px(120.)).child(text_field("Semester", &self.semester, cx))),
                        ),
                    )
                    .child(self.students_card(cx))
                    .child(self.rooms_card(cx))
                    .child(self.timetable_card(cx))
                    .child(self.options_card(cx))
                    .child(self.marks_card(cx))
                    .child(
                        div()
                            .h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                Button::new("generate")
                                    .primary()
                                    .label("Generate seating plan")
                                    .disabled(blocked.is_some())
                                    .on_click(cx.listener(|this, _, _, cx| this.generate(cx))),
                            )
                            .child(Button::new("pick-out").outline().label("Choose output folder…").on_click(cx.listener(
                                |this, _, window, cx| {
                                    pick_path(window, cx, true, |this, path, _, cx| {
                                        this.out_dir = Some(path);
                                        cx.notify();
                                    });
                                    let _ = this;
                                },
                            )))
                            .child(muted(out_label, cx)),
                    )
                    .children(blocked.map(|b| muted(b, cx)))
                    .children(self.error.as_ref().map(|e| e.view(cx)))
                    .children(self.result.as_ref().map(|d| self.result_card(d, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Note, SeatingPage};
    use crate::gui::ui::set_text;
    use crate::marks_store::Store;
    use crate::models::Student;
    use gpui_kit::{ParentElement as _, Styled as _, TestAppContext};
    use std::sync::Arc;

    fn student(i: u32, att: f64) -> Student {
        Student { roll_number: format!("{i:03}"), name: format!("S{i}"), attendance: att, section: None, branch: None }
    }

    #[gpui_kit::test]
    fn generates_a_plan_from_the_form(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(dir.path().join("m.db")));
        let out = dir.path().join("out");
        let (page, vcx) = cx.add_window_view(|window, cx| SeatingPage::new(store.clone(), window, cx));

        page.update_in(vcx, |p, window, cx| {
            assert_eq!(p.blocked_reason(cx).as_deref(), Some("Choose a students file first."));
            p.students = (1..=6).map(|i| student(i, if i <= 5 { 80.0 } else { 5.0 })).collect();
            assert_eq!(p.blocked_reason(cx).as_deref(), Some("Add at least one room."));

            set_text(&p.room_no, "R1", window, cx);
            set_text(&p.room_cap, "3", window, cx);
            p.add_room(cx);
            set_text(&p.room_no, "R1", window, cx);
            p.add_room(cx); // duplicate is refused
            assert_eq!(p.rooms.len(), 1);
            assert!(p.blocked_reason(cx).unwrap().contains("lower than the 5 eligible"));

            set_text(&p.room_no, "R2", window, cx);
            p.add_room(cx);
            assert!(p.blocked_reason(cx).is_none());

            set_text(&p.subject, "Math", window, cx);
            p.add_subject(cx);
            p.open_marks = true;
            p.out_dir = Some(out.clone());
            p.generate(cx);
            assert!(p.error.is_none(), "{:?}", p.error);
            let done = p.result.as_ref().expect("a result");
            assert_eq!(done.generated.summary.allocated_students, 5);
            assert_eq!(done.generated.pin.as_ref().map(String::len), Some(6));
        });
        // Draw the page with the result card showing, to catch layout panics.
        vcx.draw(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)), gpui_kit::size(gpui_kit::px(1180.), gpui_kit::px(820.)), |_, _| gpui_kit::div().size_full().child(page.clone()));
        assert!(out.join("SIRT_Main_Seating.xlsx").exists());
        assert_eq!(store.list_plans().unwrap().len(), 1);
    }

    #[gpui_kit::test]
    fn bad_input_is_reported_not_added(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(dir.path().join("m.db")));
        let (page, vcx) = cx.add_window_view(|window, cx| SeatingPage::new(store, window, cx));
        page.update_in(vcx, |p, window, cx| {
            set_text(&p.room_no, "A", window, cx);
            set_text(&p.room_cap, "abc", window, cx);
            p.add_room(cx);
            assert!(p.rooms.is_empty() && matches!(p.rooms_note, Some(Note::Err(_))));
            set_text(&p.subject, "Math", window, cx);
            set_text(&p.subject_date, "tomorrow", window, cx);
            p.add_subject(cx);
            assert!(p.subjects.is_empty());
            set_text(&p.cutoff, "150", window, cx);
            assert!(p.blocked_reason(cx).unwrap().contains("cutoff"));
        });
    }
}
