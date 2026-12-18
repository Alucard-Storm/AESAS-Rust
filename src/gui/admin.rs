//! Coordinator page: saved plans, marks sessions, backup. Needs ADMIN_PASSWORD.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::marks_store::{history_table, to_csv, PlanRecord, SessionSummary, Store, SubjectProgress};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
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

/// A destructive action waiting for a yes.
enum Confirm {
    Plan(i64, String),
    Session(i64, String),
    Restore(std::path::PathBuf),
}

pub struct AdminPage {
    store: Arc<Store>,
    password: Entity<InputState>,
    unlocked: bool,
    failed: u32,
    last_failure: Option<Instant>,
    tab: Tab,
    confirm: Option<Confirm>,
    selected: Option<i64>,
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
            confirm: None,
            selected: None,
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
        self.confirm = None;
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

    fn plans_view(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().v_flex();
        if self.plans.is_empty() {
            list = list.child(muted("No seating plans yet. A plan is saved here each time one is generated.", cx));
        }
        for plan in &self.plans {
            let id = plan.id;
            let label = format!("{} · {}", plan.exam_title, plan.semester);
            let linked = plan.session_id.and_then(|sid| self.sessions.iter().find(|s| s.id == sid));
            let mut rooms = div().v_flex().child(trow(&[("Room", 140.0, false), ("Students", 80.0, true), ("From", 120.0, true), ("To", 120.0, true)], true, cx));
            for r in &plan.rooms {
                rooms = rooms.child(trow(&[(&r.room, 140.0, false), (&r.students.to_string(), 80.0, true), (&r.from, 120.0, true), (&r.to, 120.0, true)], false, cx));
            }
            let zip_name = format!("SIRT_All_Reports_plan{id}.zip");
            let delete_label = label.clone();
            list = list.child(
                card(&format!("#{id} · {label} · {}", plan.created_at), cx)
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
                    .child(rooms)
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(Button::new(("plan-zip", id as usize)).label("Save reports (.zip)…").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let bytes = match this.store.get_plan_archive(id) {
                                        Ok(Some(b)) => Ok(b),
                                        Ok(None) => Err("That plan no longer exists.".to_string()),
                                        Err(e) => Err(e.to_string()),
                                    };
                                    this.save_file(zip_name.clone(), bytes, window, cx);
                                },
                            )))
                            .child(div().flex_1())
                            .child(Button::new(("plan-del", id as usize)).danger().ghost().icon(IconName::Trash).label("Delete…").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.confirm = Some(Confirm::Plan(id, delete_label.clone()));
                                    cx.notify();
                                },
                            ))),
                    ),
            );
        }
        div().size_full().child(div().id("plans-scroll").size_full().overflow_y_scroll().px_6().child(list))
    }

    fn marks_view(&self, cx: &mut Context<Self>) -> Div {
        if self.sessions.is_empty() {
            return div().px_6().py_4().child(muted("No marks entry sessions yet.", cx));
        }
        let current = self.selected.and_then(|id| self.sessions.iter().find(|s| s.id == id)).unwrap_or(&self.sessions[0]);
        let mut master = div().v_flex();
        for s in &self.sessions {
            let id = s.id;
            let status = if s.locked { "locked" } else if s.expired { "PIN expired" } else { "open" };
            let on = id == current.id;
            let mut row = div()
                    .id(("sess", id as usize))
                    .v_flex()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        cx.notify();
                    }))
                    .child(div().text_sm().font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).child(s.exam_title.clone()))
                    .child(muted(format!("PIN {} · {status} · {} of {}", s.pin, s.entries, s.slots), cx));
            if on {
                row = row.bg(cx.theme().accent);
            }
            master = master.child(row);
        }

        let id = current.id;
        let locked = current.locked;
        let title = current.exam_title.clone();
        let mut prog = div().v_flex().child(trow(
            &[("Subject", 200.0, false), ("Entered", 90.0, true), ("Last saved", 150.0, false), ("Last teacher", 160.0, false)],
            true,
            cx,
        ));
        for p in self.progress.get(&id).into_iter().flatten() {
            prog = prog.child(trow(
                &[
                    (&p.subject, 200.0, false),
                    (&format!("{}/{}", p.entered, p.students), 90.0, true),
                    (p.last_saved.as_deref().unwrap_or("-"), 150.0, false),
                    (p.last_teacher.as_deref().unwrap_or("-"), 160.0, false),
                ],
                false,
                cx,
            ));
        }
        let detail = div()
            .id("sess-detail")
            .v_flex()
            .gap_3()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .p_6()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .child(muted(
                format!(
                    "PIN {} · {} · created {} · {} of {} entries saved",
                    current.pin,
                    if locked { "locked" } else if current.expired { "PIN expired" } else { "open" },
                    current.created_at,
                    current.entries,
                    current.slots
                ),
                cx,
            ))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(Button::new(("lock", id as usize)).label(if locked { "Unlock" } else { "Lock session" }).on_click(cx.listener(
                        move |this, _, _, cx| this.act(if locked { "Session unlocked." } else { "Session locked." }, |s| s.set_locked(id, !locked), cx),
                    )))
                    .child(Button::new(("marks-csv", id as usize)).label("Export marks…").on_click(cx.listener(move |this, _, window, cx| {
                        let bytes = this.store.export_marks(id).map(|(h, r)| to_csv(&h, &r).into_bytes()).map_err(|e| e.to_string());
                        this.save_file(format!("marks_session{id}.csv"), bytes, window, cx);
                    })))
                    .child(Button::new(("hist-csv", id as usize)).label("Export edit history…").on_click(cx.listener(move |this, _, window, cx| {
                        let bytes = this
                            .store
                            .export_history(id)
                            .map(|h| {
                                let (head, rows) = history_table(&h);
                                to_csv(&head, &rows).into_bytes()
                            })
                            .map_err(|e| e.to_string());
                        this.save_file(format!("marks_history_session{id}.csv"), bytes, window, cx);
                    })))
                    .child(div().flex_1())
                    .child(Button::new(("sess-del", id as usize)).danger().ghost().icon(IconName::Trash).label("Delete…").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.confirm = Some(Confirm::Session(id, title.clone()));
                            cx.notify();
                        },
                    ))),
            )
            .child(prog);
        div()
            .h_flex()
            .size_full()
            .child(
                div().id("sess-list").v_flex().w(px(320.)).flex_shrink_0().h_full().overflow_y_scroll().bg(cx.theme().sidebar).border_r_1().border_color(cx.theme().border).child(master),
            )
            .child(detail)
    }

    fn backup_view(&self, cx: &mut Context<Self>) -> Div {
        card("Backup", cx)
            .px_6()
            .child(muted(format!("Database file: {}", self.store.path().display()), cx))
            .child(muted("Save a backup after each round. Restoring replaces everything with the backup.", cx))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(Button::new("backup").label("Save backup…").on_click(cx.listener(|this, _, window, cx| {
                        let bytes = this.store.backup_bytes().map_err(|e| e.to_string());
                        this.save_file("marks_sessions_backup.db".into(), bytes, window, cx);
                    })))
                    .child(Button::new("restore").danger().ghost().label("Restore from backup…").on_click(cx.listener(|_, _, window, cx| {
                        pick_path(window, cx, false, |this, path, _, cx| {
                            this.confirm = Some(Confirm::Restore(path));
                            cx.notify();
                        });
                    }))),
            )
    }

    /// Modal that names the object and the verb, per the design guide.
    fn confirm_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (title, body, verb) = match self.confirm.as_ref()? {
            Confirm::Plan(_, l) => (format!("Delete \u{201c}{l}\u{201d}?"), "This removes the saved plan and its report archive. It cannot be undone.".to_string(), "Delete plan"),
            Confirm::Session(_, l) => (
                format!("Delete \u{201c}{l}\u{201d}?"),
                "This removes its PIN, marks and edit history. The saved seating plan is kept. It cannot be undone.".to_string(),
                "Delete session",
            ),
            Confirm::Restore(p) => (
                "Restore from backup?".to_string(),
                format!("Everything is replaced with the contents of {}. It cannot be undone.", p.display()),
                "Restore",
            ),
        };
        Some(
            div()
                .id("confirm-scrim")
                .absolute()
                .inset_0()
                .bg(cx.theme().overlay)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .v_flex()
                        .gap_3()
                        .w(px(420.))
                        .p_5()
                        .rounded_lg()
                        .bg(cx.theme().popover)
                        .border_1()
                        .border_color(cx.theme().border)
                        .shadow_lg()
                        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(muted(body, cx))
                        .child(
                            div()
                                .h_flex()
                                .justify_end()
                                .gap_2()
                                .child(Button::new("confirm-cancel").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm = None;
                                    cx.notify();
                                })))
                                .child(Button::new("confirm-ok").danger().label(verb).on_click(cx.listener(|this, _, _, cx| {
                                    match this.confirm.take() {
                                        Some(Confirm::Plan(id, _)) => this.act("Plan deleted.", |s| s.delete_plan(id), cx),
                                        Some(Confirm::Session(id, _)) => this.act("Session deleted.", |s| s.delete_session(id), cx),
                                        Some(Confirm::Restore(path)) => {
                                            let r = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| this.store.restore_from_bytes(&b).map_err(|e| e.to_string()));
                                            this.note = Some(match r {
                                                Ok(()) => Note::Ok("Backup restored.".into()),
                                                Err(e) => Note::Err(e),
                                            });
                                            this.refresh();
                                            cx.notify();
                                        }
                                        None => {}
                                    }
                                }))),
                        ),
                )
                .into_any_element(),
        )
    }
}

impl Render for AdminPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let gate = |card: Div| div().size_full().px_6().pt_4().child(card).children(self.note.as_ref().map(|n| n.view(cx)));
        if Self::admin_password().is_none() {
            return gate(card("Admin", cx).max_w(px(560.)).child(muted("Set the ADMIN_PASSWORD environment variable and restart the app to use the admin page.", cx)));
        }
        if !self.unlocked {
            return gate(
                card("Admin sign-in", cx)
                    .max_w(px(480.))
                    .child(muted("Enter the admin password to see plans and marks.", cx))
                    .child(Input::new(&self.password))
                    .child(div().child(Button::new("unlock").primary().label("Unlock").on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))))),
            );
        }
        let tab = |id: &'static str, label: &'static str, t: Tab, cx: &mut Context<Self>| {
            Button::new(id).ghost().label(label).selected(self.tab == t).on_click(cx.listener(move |this, _, _, cx| {
                this.tab = t;
                this.refresh();
                cx.notify();
            }))
        };
        let content = match self.tab {
            Tab::Plans => self.plans_view(cx),
            Tab::Marks => self.marks_view(cx),
            Tab::Backup => self.backup_view(cx),
        };
        div()
            .relative()
            .v_flex()
            .size_full()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .px_6()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .child(tab("a-plans", "Seating plans", Tab::Plans, cx))
                            .child(tab("a-marks", "Marks entries", Tab::Marks, cx))
                            .child(tab("a-backup", "Backup", Tab::Backup, cx)),
                    )
                    .child(
                        div().h_flex().items_center().gap_3().children(self.note.as_ref().map(|n| n.view(cx))).child(
                            Button::new("a-lock").ghost().icon(IconName::Lock).label("Lock admin").on_click(cx.listener(|this, _, _, cx| {
                                this.unlocked = false;
                                cx.notify();
                            })),
                        ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(content))
            .children(self.confirm_dialog(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{same, AdminPage, Confirm, Tab};
    use crate::marks_store::Store;
    use crate::models::Student;
    use gpui_kit::{div, point, px, size, ParentElement as _, Styled as _, TestAppContext};
    use std::sync::Arc;

    #[gpui_kit::test]
    fn unlocked_views_and_confirm_dialog_draw(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        // SAFETY: this is the only test that touches ADMIN_PASSWORD, and it sets it before any read.
        unsafe { std::env::set_var("ADMIN_PASSWORD", "pw") };
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::new(dir.path().join("a.db")));
        let students = vec![Student { roll_number: "1".into(), name: "N".into(), attendance: 90.0, section: None, branch: None }];
        store.create_session("Mid", &["Math".to_string()], &students, 30.0).unwrap();
        let (page, vcx) = cx.add_window_view(|window, cx| AdminPage::new(store.clone(), window, cx));
        for tab in [Tab::Plans, Tab::Marks, Tab::Backup] {
            page.update(vcx, |p, cx| {
                p.unlocked = true;
                p.tab = tab;
                p.refresh();
                p.confirm = Some(Confirm::Session(1, "Mid".into()));
                cx.notify();
            });
            vcx.draw(point(px(0.), px(0.)), size(px(900.), px(700.)), |_, _| div().size_full().child(page.clone()));
        }
    }

    #[test]
    fn password_compare() {
        assert!(same("secret", "secret"));
        assert!(!same("secret", "secreT"));
        assert!(!same("secret", "secrets"));
        assert!(!same("", "x"));
    }
}
