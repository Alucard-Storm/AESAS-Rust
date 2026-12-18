//! Coordinator page: saved plans, marks sessions, backup. Needs ADMIN_PASSWORD.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::marks_store::{history_table, to_csv, PlanRecord, SessionSummary, Store, SubjectProgress};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::*;
use gpui_kit::*;

use super::ui::*;

const MAX_TRIES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Plans,
    Marks,
    Backup,
}

pub struct AdminPage {
    store: Arc<Store>,
    password: Entity<InputState>,
    unlocked: bool,
    failed: u32,
    last_failure: Option<Instant>,
    tab: Tab,
    sure: bool,
    plans: Vec<PlanRecord>,
    sessions: Vec<SessionSummary>,
    progress: HashMap<i64, Vec<SubjectProgress>>,
    note: Option<Note>,
}

/// Compare without stopping at the first difference, so timing does not leak the password.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl AdminPage {
    pub fn new(store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Admin password").masked(true));
        Self {
            store,
            password,
            unlocked: false,
            failed: 0,
            last_failure: None,
            tab: Tab::Plans,
            sure: false,
            plans: Vec::new(),
            sessions: Vec::new(),
            progress: HashMap::new(),
            note: None,
        }
    }

    fn admin_password() -> Option<String> {
        std::env::var("ADMIN_PASSWORD").ok().filter(|p| !p.is_empty())
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(expected) = Self::admin_password() else { return };
        if let Some(at) = self.last_failure {
            if self.failed >= MAX_TRIES && at.elapsed() < LOCKOUT {
                let mins = (LOCKOUT - at.elapsed()).as_secs() / 60 + 1;
                self.note = Some(Note::Err(format!("Too many wrong passwords. Try again in {mins} min.")));
                return cx.notify();
            }
        }
        if same(&text_of(&self.password, cx), &expected) {
            self.failed = 0;
            self.unlocked = true;
            self.note = None;
            self.refresh();
        } else {
            self.failed += 1;
            self.last_failure = Some(Instant::now());
            self.note = Some(Note::Err("Wrong password.".into()));
        }
        set_text(&self.password, "", window, cx);
        cx.notify();
    }

    fn refresh(&mut self) {
        let result = (|| {
            self.plans = self.store.list_plans()?;
            self.sessions = self.store.list_sessions()?;
            self.progress.clear();
            for s in &self.sessions {
                self.progress.insert(s.id, self.store.subject_progress(s.id)?);
            }
            Ok::<_, crate::marks_store::MarksError>(())
        })();
        if let Err(e) = result {
            self.note = Some(Note::Err(e.to_string()));
        }
    }

    /// Run a store action, then reload the lists and report the outcome.
    fn act(&mut self, done: &str, f: impl FnOnce(&Store) -> Result<(), crate::marks_store::MarksError>, cx: &mut Context<Self>) {
        self.note = Some(match f(&self.store) {
            Ok(()) => Note::Ok(done.to_string()),
            Err(e) => Note::Err(e.to_string()),
        });
        self.sure = false;
        self.refresh();
        cx.notify();
    }

    fn save_file(&mut self, name: String, bytes: Result<Vec<u8>, String>, window: &mut Window, cx: &mut Context<Self>) {
        pick_save(window, cx, &name, move |this, path, _, cx| {
            this.note = Some(match bytes.and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
                Ok(()) => Note::Ok(format!("Saved {}", path.display())),
                Err(e) => Note::Err(e),
            });
            cx.notify();
        });
    }

    fn delete_checkbox(&self, cx: &mut Context<Self>) -> Checkbox {
        Checkbox::new("sure").label("I am sure (needed for delete and restore)").checked(self.sure).on_click(cx.listener(|this, v: &bool, _, cx| {
            this.sure = *v;
            cx.notify();
        }))
    }

    fn plans_view(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex().gap_3();
        if self.plans.is_empty() {
            list = list.child(muted("No seating plans yet. Plans are saved here each time one is generated.", cx));
        }
        for plan in &self.plans {
            let id = plan.id;
            let linked = plan.session_id.and_then(|sid| self.sessions.iter().find(|s| s.id == sid));
            let mut rooms = div().v_flex().gap_1();
            for r in &plan.rooms {
                rooms = rooms.child(cells(&[(&r.room, 140.0), (&r.students.to_string(), 80.0), (&r.from, 120.0), (&r.to, 120.0)], false));
            }
            let zip_name = format!("SIRT_All_Reports_plan{id}.zip");
            list = list.child(
                card(&format!("#{id} · {} · {} · {}", plan.exam_title, plan.semester, plan.created_at), cx)
                    .child(muted(
                        format!(
                            "{} · cutoff {}% · students {} · eligible {} · debarred {} · allocated {}",
                            plan.department, plan.cutoff, plan.total, plan.eligible, plan.debarred, plan.allocated
                        ),
                        cx,
                    ))
                    .child(muted(
                        match (plan.session_id, linked) {
                            (None, _) => "No marks entry was opened with this plan.".to_string(),
                            (Some(_), Some(s)) => format!("Marks entry opened with this plan: session #{}, PIN {}.", s.id, s.pin),
                            (Some(_), None) => "The marks entry opened with this plan was deleted.".to_string(),
                        },
                        cx,
                    ))
                    .child(cells(&[("Room", 140.0), ("Students", 80.0), ("From", 120.0), ("To", 120.0)], true))
                    .child(rooms)
                    .child(
                        div()
                            .h_flex()
                            .gap_3()
                            .child(Button::new(("plan-zip", id as usize)).outline().label("Save reports (.zip)…").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let bytes = match this.store.get_plan_archive(id) {
                                        Ok(Some(b)) => Ok(b),
                                        Ok(None) => Err("That plan no longer exists.".to_string()),
                                        Err(e) => Err(e.to_string()),
                                    };
                                    this.save_file(zip_name.clone(), bytes, window, cx);
                                },
                            )))
                            .child(Button::new(("plan-del", id as usize)).outline().label("Delete plan").disabled(!self.sure).on_click(cx.listener(
                                move |this, _, _, cx| this.act("Plan deleted.", |s| s.delete_plan(id), cx),
                            ))),
                    ),
            );
        }
        div().v_flex().gap_3().child(self.delete_checkbox(cx)).child(list)
    }

    fn marks_view(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex().gap_3();
        if self.sessions.is_empty() {
            list = list.child(muted("No marks entry sessions yet.", cx));
        }
        for s in &self.sessions {
            let id = s.id;
            let status = if s.locked { "locked" } else if s.expired { "PIN expired" } else { "open" };
            let mut prog = div().v_flex().gap_1().child(cells(&[("Subject", 220.0), ("Entered", 90.0), ("Last saved", 170.0), ("Last teacher", 160.0)], true));
            for p in self.progress.get(&id).into_iter().flatten() {
                prog = prog.child(cells(
                    &[
                        (&p.subject, 220.0),
                        (&format!("{}/{}", p.entered, p.students), 90.0),
                        (p.last_saved.as_deref().unwrap_or("-"), 170.0),
                        (p.last_teacher.as_deref().unwrap_or("-"), 160.0),
                    ],
                    false,
                ));
            }
            let locked = s.locked;
            list = list.child(
                card(&format!("#{id} · {} · PIN {} · {status}", s.exam_title, s.pin), cx)
                    .child(muted(format!("Created {} · {} of {} entries saved", s.created_at, s.entries, s.slots), cx))
                    .child(prog)
                    .child(
                        div()
                            .h_flex()
                            .gap_3()
                            .child(Button::new(("lock", id as usize)).outline().label(if locked { "Unlock" } else { "Lock (finalise)" }).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.act(if locked { "Session unlocked." } else { "Session locked." }, |s| s.set_locked(id, !locked), cx)
                                },
                            )))
                            .child(Button::new(("marks-csv", id as usize)).outline().label("Save marks (.csv)…").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let bytes = this.store.export_marks(id).map(|(h, r)| to_csv(&h, &r).into_bytes()).map_err(|e| e.to_string());
                                    this.save_file(format!("marks_session{id}.csv"), bytes, window, cx);
                                },
                            )))
                            .child(Button::new(("hist-csv", id as usize)).outline().label("Save edit history (.csv)…").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let bytes = this
                                        .store
                                        .export_history(id)
                                        .map(|h| {
                                            let (head, rows) = history_table(&h);
                                            to_csv(&head, &rows).into_bytes()
                                        })
                                        .map_err(|e| e.to_string());
                                    this.save_file(format!("marks_history_session{id}.csv"), bytes, window, cx);
                                },
                            )))
                            .child(Button::new(("sess-del", id as usize)).outline().label("Delete session").disabled(!self.sure).on_click(cx.listener(
                                move |this, _, _, cx| this.act("Session deleted.", |s| s.delete_session(id), cx),
                            ))),
                    ),
            );
        }
        div().v_flex().gap_3().child(self.delete_checkbox(cx)).child(list)
    }

    fn backup_view(&self, cx: &mut Context<Self>) -> Div {
        card("Backup", cx)
            .child(muted(format!("Database file: {}", self.store.path().display()), cx))
            .child(muted("Download a backup after each round. Restoring replaces everything with the backup.", cx))
            .child(self.delete_checkbox(cx))
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .child(Button::new("backup").outline().label("Save backup…").on_click(cx.listener(|this, _, window, cx| {
                        let bytes = this.store.backup_bytes().map_err(|e| e.to_string());
                        this.save_file("marks_sessions_backup.db".into(), bytes, window, cx);
                    })))
                    .child(Button::new("restore").outline().label("Restore from backup…").disabled(!self.sure).on_click(cx.listener(
                        |this, _, window, cx| {
                            pick_path(window, cx, false, |this, path, _, cx| {
                                let result = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| this.store.restore_from_bytes(&b).map_err(|e| e.to_string()));
                                this.note = Some(match result {
                                    Ok(()) => Note::Ok("Backup restored.".into()),
                                    Err(e) => Note::Err(e),
                                });
                                this.sure = false;
                                this.refresh();
                                cx.notify();
                            });
                            let _ = this;
                        },
                    ))),
            )
    }
}

impl Render for AdminPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if Self::admin_password().is_none() {
            card("Admin", cx).max_w(px(560.)).child(muted("Set the ADMIN_PASSWORD environment variable and restart the app to use the admin page.", cx))
        } else if !self.unlocked {
            card("Admin sign-in", cx)
                .max_w(px(480.))
                .child(muted("Enter the admin password to see plans and marks.", cx))
                .child(Input::new(&self.password))
                .child(Button::new("unlock").primary().label("Unlock").on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))))
        } else {
            let tab = |id: &'static str, label: &'static str, t: Tab, cx: &mut Context<Self>| {
                let b = Button::new(id).label(label).on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = t;
                    this.sure = false;
                    this.refresh();
                    cx.notify();
                }));
                if self.tab == t { b.primary() } else { b.outline() }
            };
            let content = match self.tab {
                Tab::Plans => self.plans_view(cx),
                Tab::Marks => self.marks_view(cx),
                Tab::Backup => self.backup_view(cx),
            };
            div()
                .v_flex()
                .gap_3()
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(tab("a-plans", "Seating plans", Tab::Plans, cx))
                        .child(tab("a-marks", "Marks entries", Tab::Marks, cx))
                        .child(tab("a-backup", "Backup", Tab::Backup, cx))
                        .child(Button::new("a-lock").outline().label("Lock admin").on_click(cx.listener(|this, _, _, cx| {
                            this.unlocked = false;
                            cx.notify();
                        }))),
                )
                .child(content)
        };
        div()
            .id("admin-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .child(div().v_flex().gap_4().max_w(px(1000.)).child(body).children(self.note.as_ref().map(|n| n.view(cx))))
    }
}

#[cfg(test)]
mod tests {
    use super::same;

    #[test]
    fn password_compare() {
        assert!(same("secret", "secret"));
        assert!(!same("secret", "secreT"));
        assert!(!same("secret", "secrets"));
        assert!(!same("", "x"));
    }
}
