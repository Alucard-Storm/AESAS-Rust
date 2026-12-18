//! Saved Students: keep one student list between runs for Seating and Result Analysis to reuse.
use std::path::PathBuf;

use crate::io_utils::load_students;
use crate::models::Student;
use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::*;
use gpui_kit::*;

use super::ui::*;

pub struct SavedPage {
    students: Vec<Student>,
    saved_at: Option<String>,
    note: Option<Note>,
}

impl SavedPage {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            students: crate::saved_students::load().unwrap_or_default(),
            saved_at: crate::settings::load().saved_students_at,
            note: None,
        }
    }

    fn import(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.note = Some(match load_students(&path.display().to_string()) {
            Ok(l) if l.students.is_empty() => Note::Err("That file has no usable students.".into()),
            Ok(l) => {
                let mut msg = format!("Saved {} students.", l.students.len());
                if l.skipped_bad_attendance > 0 {
                    msg += &format!(" {} had unreadable attendance and were left out.", l.skipped_bad_attendance);
                }
                if l.skipped_duplicates > 0 {
                    msg += &format!(" {} duplicate roll number(s) skipped.", l.skipped_duplicates);
                }
                match crate::saved_students::save(&l.students) {
                    Ok(()) => {
                        let at = Local::now().format("%d-%b-%y %H:%M").to_string();
                        crate::settings::update(|s| s.saved_students_at = Some(at.clone()));
                        self.saved_at = Some(at);
                        self.students = l.students;
                        Note::Ok(msg)
                    }
                    Err(e) => Note::Err(format!("Could not save the list: {e}")),
                }
            }
            Err(e) => Note::Err(format!("Could not read the file: {e}")),
        });
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        crate::saved_students::clear();
        crate::settings::update(|s| s.saved_students_at = None);
        self.students.clear();
        self.saved_at = None;
        self.note = Some(Note::Ok("Saved list removed.".into()));
        cx.notify();
    }
}

impl Render for SavedPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut preview = div().v_flex();
        if !self.students.is_empty() {
            preview = preview.child(trow(&[("Roll number", 160.0, false), ("Name", 300.0, false), ("Attendance %", 110.0, true), ("Section", 80.0, false)], true, cx));
            for s in self.students.iter().take(10) {
                preview = preview.child(trow(
                    &[
                        (&s.roll_number, 160.0, false),
                        (&s.name, 300.0, false),
                        (&format!("{:.1}", s.attendance), 110.0, true),
                        (s.section.as_deref().unwrap_or(""), 80.0, false),
                    ],
                    false,
                    cx,
                ));
            }
            if self.students.len() > 10 {
                preview = preview.child(muted(format!("Showing 10 of {}", self.students.len()), cx));
            }
        }
        let status = match (&self.saved_at, self.students.len()) {
            (_, 0) => "No list saved yet.".to_string(),
            (Some(at), n) => format!("{n} students saved on {at}"),
            (None, n) => format!("{n} students saved"),
        };
        let have = !self.students.is_empty();
        div()
            .id("saved-scroll")
            .size_full()
            .overflow_y_scroll()
            .px_6()
            .pt_4()
            .pb_6()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.import(p.clone(), cx);
                }
            }))
            .child(
                div()
                    .v_flex()
                    .gap_3()
                    .max_w(px(900.))
                    .child(muted("Keep a student list between runs. The Seating page and Result Analysis can load it with one click. You can also drop a file here.", cx))
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(Button::new("saved-pick").icon(IconName::FolderOpen).label("Choose students file…").on_click(cx.listener(|_, _, window, cx| {
                                pick_path(window, cx, false, |this, path, _, cx| this.import(path, cx));
                            })))
                            .child(Button::new("saved-export").label("Save as CSV…").disabled(!have).on_click(cx.listener(|this, _, window, cx| {
                                let list = this.students.clone();
                                pick_save(window, cx, "saved_students.csv", move |this, path, _, cx| {
                                    this.note = Some(match crate::saved_students::save_to(&path, &list) {
                                        Ok(()) => Note::Ok(format!("Saved {}", path.display())),
                                        Err(e) => Note::Err(e.to_string()),
                                    });
                                    cx.notify();
                                });
                            })))
                            .child(div().flex_1())
                            .child(Button::new("saved-clear").danger().ghost().label("Clear saved list").disabled(!have).on_click(cx.listener(|this, _, _, cx| this.clear(cx)))),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(status))
                    .children(self.note.as_ref().map(|n| n.view(cx)))
                    .child(preview),
            )
    }
}
