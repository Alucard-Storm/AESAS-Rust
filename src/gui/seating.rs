use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::academic_session::default_exam_title_today;
use crate::allocator::seat_numbers;
use crate::io_utils::{load_rooms, load_students};
use crate::marks_store::Store;
use crate::models::{Room, Student};
use crate::settings::RoomPreset;
use crate::service::SeatingConfig;
use crate::sirt_exporters::{ExamSubject, ReportInfo};
use crate::table::is_sqlite;
use crate::workflow::{generate, GenerateRequest, Generated};
use chrono::{Local, NaiveDate};
use gpui_kit::assets::IconName;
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
    pdf: bool,
    editing_room: Option<usize>,
    editing_subject: Option<usize>,
    preset_name: Entity<InputState>,
    presets: Vec<RoomPreset>,
    out_dir: Option<PathBuf>,
    result: Option<Done>,
    error: Option<Note>,
}

impl SeatingPage {
    pub fn new(store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let info = ReportInfo::default();
        let saved = crate::settings::load();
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
            rooms: saved.last_rooms,
            presets: saved.room_presets,
            preset_name: new_input(window, cx, "Block A", ""),
            pdf: false,
            editing_room: None,
            editing_subject: None,
            rooms_note: None,
            subjects: Vec::new(),
            subjects_note: None,
            alternate: false,
            shuffle: false,
            open_marks: false,
            out_dir: crate::settings::load().out_dir.filter(|d| d.is_dir()),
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

    fn load_students_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let table = text_of(&self.students_table, cx);
        self.students_note = Some(match load_students(&Self::spec(&path, &table)) {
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
                self.students = l.students;
                if warn { Note::Warn(msg) } else { Note::Ok(msg) }
            }
            Err(e) => {
                self.students.clear();
                Note::Err(format!("Could not read students file: {e}"))
            }
        });
        cx.notify();
    }

    fn choose_students(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_path(window, cx, false, |this, path, _, cx| this.load_students_path(path, cx));
    }

    fn load_rooms_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let table = text_of(&self.rooms_table, cx);
        self.rooms_note = Some(match load_rooms(&Self::spec(&path, &table)) {
            Ok(rooms) => {
                let n = rooms.len();
                self.rooms = rooms;
                self.rooms_changed();
                Note::Ok(format!("Loaded {n} rooms"))
            }
            Err(e) => Note::Err(format!("Could not read rooms file: {e}")),
        });
        cx.notify();
    }

    fn choose_rooms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        pick_path(window, cx, false, |this, path, _, cx| this.load_rooms_path(path, cx));
    }

    /// Remember the room list so it is back on the next launch.
    fn rooms_changed(&mut self) {
        let rooms = self.rooms.clone();
        crate::settings::update(|s| s.last_rooms = rooms);
    }

    fn add_room(&mut self, cx: &mut Context<Self>) {
        let number = text_of(&self.room_no, cx).trim().to_string();
        let cap = text_of(&self.room_cap, cx).trim().parse::<u32>().ok().filter(|c| (1..=10000).contains(c));
        let editing = self.editing_room.filter(|i| *i < self.rooms.len());
        let note = if number.is_empty() {
            Note::Err("Room Number is required.".into())
        } else if self.rooms.iter().enumerate().any(|(i, r)| r.number == number && Some(i) != editing) {
            Note::Err(format!("Room {number} already added."))
        } else if let Some(capacity) = cap {
            let room = Room { number, capacity };
            let msg = match editing {
                Some(i) => {
                    self.rooms[i] = room;
                    "Room updated".to_string()
                }
                None => {
                    self.rooms.push(room);
                    format!("{} room(s) added", self.rooms.len())
                }
            };
            self.editing_room = None;
            self.rooms_changed();
            Note::Ok(msg)
        } else {
            Note::Err("Capacity must be a whole number from 1 to 10000.".into())
        };
        self.rooms_note = Some(note);
        cx.notify();
    }

    fn edit_room(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.rooms.get(i).cloned() else { return };
        set_text(&self.room_no, &r.number, window, cx);
        set_text(&self.room_cap, &r.capacity.to_string(), window, cx);
        self.editing_room = Some(i);
        cx.notify();
    }

    fn add_subject(&mut self, cx: &mut Context<Self>) {
        let subject = text_of(&self.subject, cx).trim().to_string();
        let date = text_of(&self.subject_date, cx).trim().to_string();
        let editing = self.editing_subject.filter(|i| *i < self.subjects.len());
        let note = if subject.is_empty() {
            Note::Err("Subject is required.".into())
        } else if NaiveDate::parse_from_str(&date, DATE_FORMAT).is_err() {
            Note::Err("Exam date must look like 05-Mar-26.".into())
        } else {
            let entry = ExamSubject { subject, date };
            match editing {
                Some(i) => {
                    self.subjects[i] = entry;
                    Note::Ok("Subject updated".to_string())
                }
                None => {
                    self.subjects.push(entry);
                    Note::Ok(format!("{} subject(s) in the timetable", self.subjects.len()))
                }
            }
        };
        if matches!(note, Note::Ok(_)) {
            self.editing_subject = None;
        }
        self.subjects_note = Some(note);
        cx.notify();
    }

    fn edit_subject(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.subjects.get(i).cloned() else { return };
        set_text(&self.subject, &s.subject, window, cx);
        set_text(&self.subject_date, &s.date, window, cx);
        self.editing_subject = Some(i);
        cx.notify();
    }

    fn save_preset(&mut self, cx: &mut Context<Self>) {
        let name = text_of(&self.preset_name, cx).trim().to_string();
        self.rooms_note = Some(if name.is_empty() {
            Note::Err("Give the preset a name first.".into())
        } else if self.rooms.is_empty() {
            Note::Err("Add some rooms before saving a preset.".into())
        } else {
            let rooms = self.rooms.clone();
            crate::settings::update(|s| s.put_preset(&name, &rooms));
            self.presets = crate::settings::load().room_presets;
            Note::Ok(format!("Saved preset \"{name}\" with {} room(s)", self.rooms.len()))
        });
        cx.notify();
    }

    fn apply_preset(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.presets.get(i) {
            self.rooms = p.rooms.clone();
            self.editing_room = None;
            self.rooms_note = Some(Note::Ok(format!("Loaded preset \"{}\"", p.name)));
            self.rooms_changed();
        }
        cx.notify();
    }

    fn delete_preset(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.presets.len() {
            self.presets.remove(i);
            let keep = self.presets.clone();
            crate::settings::update(|s| s.room_presets = keep);
        }
        cx.notify();
    }

    fn use_saved_students(&mut self, cx: &mut Context<Self>) {
        self.students_note = Some(match crate::saved_students::load() {
            Some(list) => {
                let n = list.len();
                self.students = list;
                Note::Ok(format!("Loaded {n} students from the saved list"))
            }
            None => Note::Warn("No saved student list yet. Save one on the Saved Students page.".into()),
        });
        cx.notify();
    }

    fn save_template(&mut self, name: &'static str, bytes: Result<Vec<u8>, String>, window: &mut Window, cx: &mut Context<Self>) {
        pick_save(window, cx, name, move |this, path, _, cx| {
            this.students_note = Some(match bytes.and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                Ok(()) => Note::Ok(format!("Template saved to {}", path.display())),
                Err(e) => Note::Err(e),
            });
            cx.notify();
        });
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

    /// Generate only when nothing blocks it (used by the keyboard shortcut).
    pub(super) fn try_generate(&mut self, cx: &mut Context<Self>) {
        if self.blocked_reason(cx).is_none() {
            self.generate(cx);
        }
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
            export_pdf_file: self.pdf,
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
        let mut preview = div().v_flex();
        if !self.students.is_empty() {
            preview = preview.child(trow(&[("Roll number", 150.0, false), ("Name", 260.0, false), ("Attendance %", 100.0, true), ("Section", 70.0, false)], true, cx));
            for st in self.students.iter().take(5) {
                preview = preview.child(trow(
                    &[
                        (&st.roll_number, 150.0, false),
                        (&st.name, 260.0, false),
                        (&format!("{:.1}", st.attendance), 100.0, true),
                        (st.section.as_deref().unwrap_or(""), 70.0, false),
                    ],
                    false,
                    cx,
                ));
            }
            if self.students.len() > 5 {
                preview = preview.child(muted(format!("Showing 5 of {}", self.students.len()), cx));
            }
        }
        card("Students", cx)
            .child(muted("Required columns: Roll Number, Name, Attendance Percentage. Optional: Section, Branch. You can also drop a file anywhere on this page; a name containing \"room\" loads as rooms.", cx))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .items_end()
                    .child(
                        Button::new("pick-students")
                            .icon(IconName::FolderOpen)
                            .label("Choose students file…")
                            .on_click(cx.listener(|this, _, window, cx| this.choose_students(window, cx))),
                    )
                    .child(Button::new("use-saved").ghost().label("Use saved list").on_click(cx.listener(|this, _, _, cx| this.use_saved_students(cx))))
                    .child(Button::new("tmpl-students").ghost().label("Template…").on_click(cx.listener(|this, _, window, cx| {
                        let bytes = crate::templates::students_xlsx().map_err(|e| e.to_string());
                        this.save_template("students_template.xlsx", bytes, window, cx);
                    })))
                    .child(div().flex_1())
                    .child(div().w(px(200.)).child(text_field("SQLite table", &self.students_table, cx))),
            )
            .children(self.students_note.as_ref().map(|n| n.view(cx)))
            .child(preview)
    }

    fn rooms_card(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex();
        if !self.rooms.is_empty() {
            list = list.child(trow(&[("Room", 200.0, false), ("Capacity", 90.0, true)], true, cx));
        }
        for (i, r) in self.rooms.iter().enumerate() {
            list = list.child(
                trow(&[(&r.number, 200.0, false), (&r.capacity.to_string(), 90.0, true)], false, cx)
                    .child(div().flex_1())
                    .child(Button::new(("edit-room", i)).ghost().compact().label("Edit").on_click(cx.listener(move |this, _, window, cx| this.edit_room(i, window, cx))))
                    .child(Button::new(("del-room", i)).ghost().compact().icon(IconName::Delete).tooltip("Delete room").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.rooms.remove(i);
                            this.editing_room = None;
                            this.rooms_changed();
                            cx.notify();
                        },
                    ))),
            );
        }
        card("Rooms", cx)
            .child(list)
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .items_end()
                    .child(div().w(px(200.)).child(text_field("Room number", &self.room_no, cx)))
                    .child(div().w(px(100.)).child(text_field("Capacity", &self.room_cap, cx)))
                    .child(
                        Button::new("add-room")
                            .icon(IconName::Plus)
                            .label(if self.editing_room.is_some() { "Update" } else { "Add" })
                            .on_click(cx.listener(|this, _, _, cx| this.add_room(cx))),
                    )
                    .children(self.editing_room.is_some().then(|| {
                        Button::new("cancel-room").ghost().label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                            this.editing_room = None;
                            cx.notify();
                        }))
                    }))
                    .child(div().flex_1())
                    .child(
                        Button::new("pick-rooms")
                            .ghost()
                            .label("Load from file…")
                            .on_click(cx.listener(|this, _, window, cx| this.choose_rooms(window, cx))),
                    )
                    .child(div().w(px(150.)).child(text_field("SQLite table", &self.rooms_table, cx))),
            )
            .child(self.presets_row(cx))
            .children(self.rooms_note.as_ref().map(|n| n.view(cx)))
            .children((!self.rooms.is_empty()).then(|| {
                div().child(Button::new("clear-rooms").ghost().compact().label("Clear all rooms").on_click(cx.listener(|this, _, _, cx| {
                    this.rooms.clear();
                    this.editing_room = None;
                    this.rooms_changed();
                    cx.notify();
                })))
            }))
    }

    fn presets_row(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().h_flex().flex_wrap().gap_2().items_center();
        for (i, p) in self.presets.iter().enumerate() {
            list = list.child(
                div()
                    .h_flex()
                    .gap_0p5()
                    .child(Button::new(("preset", i)).compact().label(format!("{} ({})", p.name, p.rooms.len())).on_click(cx.listener(
                        move |this, _, _, cx| this.apply_preset(i, cx),
                    )))
                    .child(Button::new(("preset-del", i)).ghost().compact().icon(IconName::Delete).tooltip("Delete preset").on_click(cx.listener(
                        move |this, _, _, cx| this.delete_preset(i, cx),
                    ))),
            );
        }
        div()
            .v_flex()
            .gap_2()
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .items_end()
                    .child(div().w(px(200.)).child(text_field("Preset name", &self.preset_name, cx)))
                    .child(Button::new("save-preset").label("Save rooms as preset").on_click(cx.listener(|this, _, _, cx| this.save_preset(cx))))
                    .child(Button::new("tmpl-rooms").ghost().label("Template…").on_click(cx.listener(|this, _, window, cx| {
                        this.save_template("rooms_template.csv", Ok(crate::templates::ROOMS_CSV.as_bytes().to_vec()), window, cx);
                    }))),
            )
            .children((!self.presets.is_empty()).then(|| list))
    }

    fn timetable_card(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex();
        if !self.subjects.is_empty() {
            list = list.child(trow(&[("Subject", 300.0, false), ("Date", 100.0, false)], true, cx));
        }
        for (i, s) in self.subjects.iter().enumerate() {
            list = list.child(
                trow(&[(&s.subject, 300.0, false), (&s.date, 100.0, false)], false, cx)
                    .child(div().flex_1())
                    .child(Button::new(("edit-subj", i)).ghost().compact().label("Edit").on_click(cx.listener(move |this, _, window, cx| this.edit_subject(i, window, cx))))
                    .child(Button::new(("del-subj", i)).ghost().compact().icon(IconName::Delete).tooltip("Delete subject").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.subjects.remove(i);
                            this.editing_subject = None;
                            cx.notify();
                        },
                    ))),
            );
        }
        card("Exam timetable", cx)
            .child(muted("Each subject becomes a column in the attendance sheets and a subject in marks entry.", cx))
            .child(list)
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .items_end()
                    .child(div().flex_1().child(text_field("Subject", &self.subject, cx)))
                    .child(div().w(px(120.)).child(text_field("Exam date", &self.subject_date, cx)))
                    .child(
                        Button::new("add-subj")
                            .icon(IconName::Plus)
                            .label(if self.editing_subject.is_some() { "Update" } else { "Add" })
                            .on_click(cx.listener(|this, _, _, cx| this.add_subject(cx))),
                    )
                    .children(self.editing_subject.is_some().then(|| {
                        Button::new("cancel-subj").ghost().label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                            this.editing_subject = None;
                            cx.notify();
                        }))
                    })),
            )
            .children(self.subjects_note.as_ref().map(|n| n.view(cx)))
    }

    fn options_card(&self, cx: &mut Context<Self>) -> Div {
        card("Options", cx)
            .child(
                div()
                    .h_flex()
                    .gap_6()
                    .items_end()
                    .child(div().w(px(150.)).child(text_field("Attendance cutoff (%)", &self.cutoff, cx)))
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
                    .child(div().w(px(100.)).child(text_field("Shuffle seed", &self.seed, cx))),
            )
            .child(
                div()
                    .h_flex()
                    .gap_6()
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
                    .child(div().w(px(100.)).child(text_field("Max marks", &self.max_marks, cx))),
            )
            .child(Checkbox::new("pdf").label("Also write the room-wise plan as a PDF").checked(self.pdf).on_click(cx.listener(
                |this, v: &bool, _, cx| {
                    this.pdf = *v;
                    cx.notify();
                },
            )))
    }

    /// Right-hand panel: live counts before generating, the result after.
    fn panel(&self, blocked: Option<String>, cx: &mut Context<Self>) -> Div {
        let mut body = div().v_flex().gap_4().child(div().font_weight(FontWeight::SEMIBOLD).child("Plan preview"));
        let eligible = self.cutoff_value(cx).map(|c| self.students.iter().filter(|s| s.attendance >= c).count());
        let seats = self.effective_capacity();
        let mut counts = div().v_flex().gap_1();
        match (eligible, self.students.is_empty()) {
            (Some(e), false) => {
                counts = counts
                    .child(kv("Students", self.students.len().to_string(), cx))
                    .child(kv("Eligible", e.to_string(), cx))
                    .child(kv("Debarred", (self.students.len() - e).to_string(), cx))
                    .child(kv(if self.alternate { "Seats (alternate)" } else { "Seats" }, seats.to_string(), cx))
                    .child(kv("Spare seats", seats.saturating_sub(e).to_string(), cx));
            }
            _ => counts = counts.child(muted("Choose a students file to see counts.", cx)),
        }
        body = body.child(counts);
        if let Some(done) = &self.result {
            let g = &done.generated;
            body = body.child(div().h(px(1.)).bg(cx.theme().border)).child(div().font_weight(FontWeight::SEMIBOLD).child("Generated"));
            if let Some(pin) = &g.pin {
                let copy = pin.clone();
                body = body.child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(muted("Marks entry PIN · valid 7 days", cx))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_3()
                                .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(pin.clone()))
                                .child(Button::new("copy-pin").compact().icon(IconName::Copy).label("Copy").on_click(cx.listener(move |_, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                }))),
                        ),
                );
            }
            body = body.children(g.warning.clone().map(|w| Note::Warn(w).view(cx)));
            let mut rooms = div().v_flex().child(trow(&[("Room", 70.0, false), ("Seats", 50.0, true), ("Rolls", 130.0, true)], true, cx));
            for r in &g.rooms {
                rooms = rooms.child(trow(
                    &[(&r.room, 70.0, false), (&r.students.to_string(), 50.0, true), (&format!("{} – {}", r.from, r.to), 130.0, true)],
                    false,
                    cx,
                ));
            }
            body = body.child(rooms);
            let mut files = div().v_flex().gap_1();
            for f in &g.files {
                files = files.child(muted(f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), cx));
            }
            let out_dir = done.out_dir.clone();
            body = body
                .child(files)
                .child(muted(done.out_dir.display().to_string(), cx))
                .child(Button::new("open-out").icon(IconName::FolderOpen).label("Open output folder").on_click(cx.listener(move |_, _, _, cx| {
                    cx.reveal_path(&std::fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone()));
                })));
        }
        let out_label = self.out_dir.as_ref().map_or("A new folder under ./output".to_string(), |p| p.display().to_string());
        div()
            .v_flex()
            .w(px(340.))
            .flex_shrink_0()
            .h_full()
            .bg(cx.theme().sidebar)
            .border_l_1()
            .border_color(cx.theme().border)
            .child(div().id("panel-scroll").flex_1().min_h_0().overflow_y_scroll().p_4().child(body))
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .p_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new("generate")
                            .primary()
                            .w_full()
                            .label("Generate seating plan")
                            .disabled(blocked.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.generate(cx))),
                    )
                    .children(blocked.map(|b| muted(b, cx)))
                    .children(self.error.as_ref().map(|e| e.view(cx)))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().flex_1().min_w_0().truncate().child(muted(out_label, cx)))
                            .child(Button::new("pick-out").ghost().compact().label("Choose folder…").on_click(cx.listener(|_, _, window, cx| {
                                pick_path(window, cx, true, |this, path, _, cx| {
                                    crate::settings::update(|s| s.out_dir = Some(path.clone()));
                                    this.out_dir = Some(path);
                                    cx.notify();
                                });
                            }))),
                    ),
            )
    }
}

impl Render for SeatingPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let blocked = self.blocked_reason(cx);
        let details = div()
            .v_flex()
            .gap_2()
            .pb_4()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Exam details"))
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .child(div().flex_1().child(text_field("Institute", &self.institute, cx)))
                    .child(div().flex_1().child(text_field("Department", &self.department, cx))),
            )
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .child(div().flex_1().child(text_field("Exam title", &self.exam_title, cx)))
                    .child(div().w(px(120.)).child(text_field("Semester", &self.semester, cx))),
            );
        div()
            .h_flex()
            .size_full()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                for path in paths.paths() {
                    let is_rooms = path.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("room"));
                    if is_rooms { this.load_rooms_path(path.clone(), cx) } else { this.load_students_path(path.clone(), cx) }
                }
            }))
            .child(
                div()
                    .id("seating-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px_6()
                    .pt_4()
                    .child(
                        div()
                            .v_flex()
                            .pb_6()
                            .child(details)
                            .child(self.students_card(cx))
                            .child(self.rooms_card(cx))
                            .child(self.timetable_card(cx))
                            .child(self.options_card(cx)),
                    ),
            )
            .child(self.panel(blocked, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{Note, SeatingPage};
    use crate::gui::ui::{set_text, text_of};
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
            p.pdf = true;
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
        let pdf = std::fs::read(out.join("room_wise_seating_plan.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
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

    #[gpui_kit::test]
    fn a_room_can_be_edited_in_place(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(dir.path().join("m.db")));
        let (page, vcx) = cx.add_window_view(|window, cx| SeatingPage::new(store.clone(), window, cx));
        page.update_in(vcx, |p, window, cx| {
            for (n, c) in [("R1", "10"), ("R2", "20")] {
                set_text(&p.room_no, n, window, cx);
                set_text(&p.room_cap, c, window, cx);
                p.add_room(cx);
            }
            p.edit_room(0, window, cx);
            assert_eq!(text_of(&p.room_no, cx), "R1");
            set_text(&p.room_cap, "15", window, cx);
            p.add_room(cx);
            assert_eq!((p.rooms.len(), p.rooms[0].capacity, p.editing_room), (2, 15, None));
            // Renaming onto another room's number is still refused while editing.
            p.edit_room(0, window, cx);
            set_text(&p.room_no, "R2", window, cx);
            p.add_room(cx);
            assert_eq!(p.rooms[0].number, "R1");
            p.edit_subject(0, window, cx); // nothing to edit: must not panic
        });
    }
}
