//! Teachers' page: open a session with its PIN, then enter marks per subject.
use std::sync::Arc;

use crate::marks_store::{fmt_marks, MarkRow, MarksSession, Store, Subject};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::*;
use gpui_kit::*;

use super::ui::*;

struct Row {
    data: MarkRow,
    input: Entity<InputState>,
    absent: bool,
}

pub struct MarksPage {
    store: Arc<Store>,
    pin: Entity<InputState>,
    teacher: Entity<InputState>,
    session: Option<MarksSession>,
    subjects: Vec<Subject>,
    sections: Vec<String>,
    subject: usize,
    section: Option<String>,
    rows: Vec<Row>,
    note: Option<Note>,
}

impl MarksPage {
    pub fn new(store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pin = cx.new(|cx| InputState::new(window, cx).placeholder("6-digit PIN").masked(true));
        Self {
            store,
            pin,
            teacher: new_input(window, cx, "Your name", ""),
            session: None,
            subjects: Vec::new(),
            sections: Vec::new(),
            subject: 0,
            section: None,
            rows: Vec::new(),
            note: None,
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pin = text_of(&self.pin, cx);
        let found = if pin.trim().is_empty() { Ok(None) } else { self.store.find_session(&pin) };
        match found {
            Err(e) => self.note = Some(Note::Err(e.to_string())),
            Ok(None) => self.note = Some(Note::Err("Invalid or expired PIN.".into())),
            Ok(Some(session)) => {
                let loaded = (|| Ok::<_, crate::marks_store::MarksError>((self.store.list_subjects(session.id)?, self.store.list_sections(session.id)?)))();
                match loaded {
                    Ok((subjects, sections)) => {
                        self.subjects = subjects;
                        self.sections = sections;
                        self.subject = 0;
                        self.section = None;
                        self.session = Some(session);
                        self.note = None;
                        self.load_table(window, cx);
                    }
                    Err(e) => self.note = Some(Note::Err(e.to_string())),
                }
            }
        }
        cx.notify();
    }

    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session = None;
        self.rows.clear();
        set_text(&self.pin, "", window, cx);
        self.note = None;
        cx.notify();
    }

    fn load_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some(subject)) = (&self.session, self.subjects.get(self.subject)) else { return };
        match self.store.get_marks_table(session.id, subject.id, self.section.as_deref()) {
            Ok(rows) => {
                self.rows = rows
                    .into_iter()
                    .map(|data| {
                        let text = data.marks.map(fmt_marks).unwrap_or_default();
                        let absent = data.absent;
                        Row { input: new_input(window, cx, "marks", &text), data, absent }
                    })
                    .collect();
            }
            Err(e) => self.note = Some(Note::Err(e.to_string())),
        }
        cx.notify();
    }

    pub(super) fn try_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.is_some() && self.dirty(cx) {
            self.save(window, cx);
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        let max = self.session.as_ref().map_or(0.0, |s| s.max_marks);
        self.rows.iter().any(|r| self.row_state(r, max, cx).0)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some(subject)) = (self.session.clone(), self.subjects.get(self.subject).cloned()) else { return };
        let teacher = text_of(&self.teacher, cx);
        if teacher.trim().is_empty() {
            self.note = Some(Note::Err("Enter your name before saving.".into()));
            return cx.notify();
        }
        let mut edited = Vec::with_capacity(self.rows.len());
        for r in &self.rows {
            let text = text_of(&r.input, cx);
            let marks = match (r.absent, text.trim()) {
                (true, _) | (false, "") => None,
                (false, t) => match t.parse::<f64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        self.note = Some(Note::Err(format!("Marks for {} must be a number.", r.data.roll_number)));
                        return cx.notify();
                    }
                },
            };
            edited.push(MarkRow { marks, absent: r.absent, ..r.data.clone() });
        }
        let original: Vec<MarkRow> = self.rows.iter().map(|r| r.data.clone()).collect();
        match self.store.save_marks(&session, subject.id, &edited, &teacher, Some(&original)) {
            Ok(n) => {
                self.note = Some(Note::Ok(format!("Saved {n} row(s) for {}.", subject.name)));
                self.load_table(window, cx);
            }
            Err(e) => self.note = Some(Note::Err(e.to_string())),
        }
        cx.notify();
    }

    fn sign_in_view(&self, cx: &mut Context<Self>) -> Div {
        card("Teacher sign-in", cx)
            .max_w(px(480.))
            .child(muted("Enter the 6-digit PIN you got from the coordinator. No PIN yet? Generate a seating plan with \"Open marks entry\" ticked, or ask the coordinator.", cx))
            .child(Input::new(&self.pin))
            .child(div().child(Button::new("open-session").primary().label("Open marks entry").on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))))
    }

    /// (changed since last save, problem with the typed value) for one row.
    fn row_state(&self, r: &Row, max: f64, cx: &App) -> (bool, Option<String>) {
        let text = text_of(&r.input, cx);
        let text = text.trim();
        let original = r.data.marks.map(fmt_marks).unwrap_or_default();
        let dirty = r.absent != r.data.absent || (!r.absent && text != original);
        let problem = if r.absent || text.is_empty() {
            None
        } else {
            match text.parse::<f64>() {
                Ok(v) if (0.0..=max).contains(&v) => None,
                Ok(_) => Some(format!("Max is {}", fmt_marks(max))),
                Err(_) => Some("Not a number".to_string()),
            }
        };
        (dirty, problem)
    }

    fn tab_row(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().h_flex().gap_1();
        for (i, s) in self.subjects.iter().enumerate() {
            row = row.child(Button::new(("subject", i)).ghost().label(s.name.clone()).selected(i == self.subject).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.subject = i;
                    this.load_table(window, cx);
                },
            )));
        }
        row
    }

    fn entry_view(&self, session: &MarksSession, locked: bool, cx: &mut Context<Self>) -> Div {
        let max = session.max_marks;
        let mut sections = div().h_flex().items_center().gap_1();
        if !self.sections.is_empty() {
            sections = sections.child(muted("Section", cx)).child(
                Button::new("sec-all").ghost().compact().label("All").selected(self.section.is_none()).on_click(cx.listener(|this, _, window, cx| {
                    this.section = None;
                    this.load_table(window, cx);
                })),
            );
            for (i, sec) in self.sections.iter().enumerate() {
                let name = sec.clone();
                sections = sections.child(
                    Button::new(("section", i)).ghost().compact().label(sec.clone()).selected(self.section.as_deref() == Some(sec.as_str())).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.section = Some(name.clone());
                            this.load_table(window, cx);
                        }),
                    ),
                );
            }
        }

        let (mut changed, mut invalid) = (0, 0);
        let mut table = div().v_flex().child(trow(&[("Roll number", 150.0, false), ("Name", 280.0, false), ("", 70.0, true), ("Marks", 90.0, true), ("Absent", 60.0, false)], true, cx));
        for (i, r) in self.rows.iter().enumerate() {
            let (dirty, problem) = self.row_state(r, max, cx);
            changed += dirty as usize;
            invalid += problem.is_some() as usize;
            table = table.child(
                trow(&[(&r.data.roll_number, 150.0, false), (&r.data.name, 280.0, false)], false, cx)
                    .h(px(40.))
                    .child(div().w(px(70.)).text_xs().text_right().text_color(cx.theme().danger).child(problem.unwrap_or_default()))
                    .child(div().w(px(90.)).child(Input::new(&r.input).disabled(r.absent || locked)))
                    .child(div().w(px(60.)).child(Checkbox::new(("absent", i)).checked(r.absent).on_click(cx.listener(move |this, v: &bool, _, cx| {
                        if !locked {
                            this.rows[i].absent = *v;
                        }
                        cx.notify();
                    })))),
            );
        }

        let status = if invalid > 0 {
            div().text_sm().text_color(cx.theme().danger).child(format!("{invalid} value(s) need fixing · {changed} unsaved"))
        } else if changed > 0 {
            div().text_sm().child(format!("{changed} unsaved change(s)"))
        } else if let Some(n) = &self.note {
            n.view(cx)
        } else {
            muted(format!("{} students · max {}", self.rows.len(), fmt_marks(max)), cx)
        };
        div()
            .v_flex()
            .size_full()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .items_center()
                    .px_6()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(self.tab_row(cx))
                    .child(
                        div()
                            .h_flex()
                            .items_end()
                            .gap_2()
                            .child(muted(session.exam_title.clone(), cx))
                            .child(div().w(px(200.)).child(Input::new(&self.teacher)))
                            .child(Button::new("sign-out").ghost().label("Close session").on_click(cx.listener(|this, _, window, cx| this.sign_out(window, cx)))),
                    ),
            )
            .children((!self.sections.is_empty()).then(|| div().px_6().py_1().child(sections)))
            .children(locked.then(|| div().px_6().py_1().child(Note::Warn("Marks entry is locked by the coordinator.".into()).view(cx))))
            .child(div().id("marks-scroll").flex_1().min_h_0().overflow_y_scroll().px_6().child(table))
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .items_center()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px_6()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().sidebar)
                    .child(status)
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(Button::new("discard").label("Discard").disabled(changed == 0).on_click(cx.listener(|this, _, window, cx| {
                                this.note = None;
                                this.load_table(window, cx);
                            })))
                            .child(
                                Button::new("save-marks")
                                    .primary()
                                    .icon(IconName::Check)
                                    .label("Save marks")
                                    .disabled(locked || changed == 0 || invalid > 0)
                                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                            ),
                    ),
            )
    }
}

impl Render for MarksPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.session.clone() {
            None => div()
                .size_full()
                .px_6()
                .pt_4()
                .child(self.sign_in_view(cx))
                .children(self.note.as_ref().map(|n| n.view(cx))),
            Some(s) => {
                let locked = self.store.is_locked(s.id).unwrap_or(false);
                self.entry_view(&s, locked, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MarksPage;
    use crate::gui::ui::{set_text, text_of};
    use crate::marks_store::Store;
    use crate::models::Student;
    use gpui_kit::{div, point, px, size, ParentElement as _, Styled as _, TestAppContext};
    use std::sync::Arc;

    #[gpui_kit::test]
    fn teacher_signs_in_and_saves_marks(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(dir.path().join("m.db")));
        let students: Vec<Student> = ["1", "2"]
            .iter()
            .map(|r| Student { roll_number: r.to_string(), name: format!("N{r}"), attendance: 90.0, section: Some("A".into()), branch: None })
            .collect();
        let (pin, session) = store.create_session("Mid", &["Math".to_string()], &students, 30.0).unwrap();

        let (page, vcx) = cx.add_window_view(|window, cx| MarksPage::new(store.clone(), window, cx));
        page.update_in(vcx, |p, window, cx| {
            set_text(&p.pin, "000000", window, cx);
            p.open(window, cx);
            assert!(p.session.is_none(), "wrong PIN must not open a session");

            set_text(&p.pin, &pin, window, cx);
            p.open(window, cx);
            assert_eq!(p.rows.len(), 2);

            // No name: refused. Bad number: refused. Then a good save.
            set_text(&p.rows[0].input, "25", window, cx);
            p.save(window, cx);
            assert!(p.note.as_ref().is_some_and(|n| format!("{n:?}").contains("name")));
            set_text(&p.teacher, "Prof X", window, cx);
            set_text(&p.rows[1].input, "abc", window, cx);
            p.save(window, cx);
            assert!(p.note.as_ref().is_some_and(|n| format!("{n:?}").contains("must be a number")));
            set_text(&p.rows[1].input, "40", window, cx);
            p.save(window, cx);
            assert!(p.note.as_ref().is_some_and(|n| format!("{n:?}").contains("between 0 and 30")));
            set_text(&p.rows[1].input, "", window, cx);
            p.rows[1].absent = true;
            p.save(window, cx);
            assert_eq!(text_of(&p.rows[0].input, cx), "25"); // reloaded from the database
        });
        vcx.draw(point(px(0.), px(0.)), size(px(1180.), px(820.)), |_, _| div().size_full().child(page.clone()));

        let sub = store.list_subjects(session.id).unwrap()[0].id;
        let saved = store.get_marks_table(session.id, sub, None).unwrap();
        assert_eq!((saved[0].marks, saved[0].absent), (Some(25.0), false));
        assert_eq!((saved[1].marks, saved[1].absent), (None, true));
    }
}
