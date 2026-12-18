//! Shared SQLite store for generated seating plans and marks entry.
//!
//! A coordinator opens a session from the eligible students of a seating run and gets a PIN.
//! Any teacher with the PIN can open the session, pick a subject and enter marks.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::{Duration, Local};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::models::Student;

pub const SESSION_DAYS: i64 = 7;
/// Wrong PINs allowed per window across everyone, so new windows cannot reset the count.
pub const MAX_FAILED_PINS: i64 = 30;
pub const FAILED_PIN_WINDOW_MINUTES: i64 = 15;
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// The message is safe to show to the user.
#[derive(Debug, Error)]
pub enum MarksError {
    #[error("{0}")]
    Msg(String),
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, MarksError>;

fn msg<T>(m: impl Into<String>) -> Result<T> {
    Err(MarksError::Msg(m.into()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarksSession {
    pub id: i64,
    pub exam_title: String,
    pub max_marks: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSummary {
    pub id: i64,
    pub pin: String,
    pub exam_title: String,
    pub created_at: String,
    pub expired: bool,
    pub locked: bool,
    /// Marks or absences saved, across all subjects.
    pub entries: i64,
    /// Students x subjects.
    pub slots: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomSummary {
    pub room: String,
    pub students: usize,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanRecord {
    pub id: i64,
    pub created_at: String,
    pub exam_title: String,
    pub department: String,
    pub semester: String,
    pub cutoff: f64,
    pub total: i64,
    pub eligible: i64,
    pub debarred: i64,
    pub allocated: i64,
    pub rooms: Vec<RoomSummary>,
    pub session_id: Option<i64>,
}

pub struct NewPlan<'a> {
    pub exam_title: &'a str,
    pub department: &'a str,
    pub semester: &'a str,
    pub cutoff: f64,
    pub total: usize,
    pub eligible: usize,
    pub debarred: usize,
    pub allocated: usize,
    pub rooms: &'a [RoomSummary],
    pub archive: &'a [u8],
    pub session_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubjectProgress {
    pub subject: String,
    pub entered: i64,
    pub students: i64,
    pub last_saved: Option<String>,
    pub last_teacher: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarkRow {
    pub roll_number: String,
    pub name: String,
    pub branch: String,
    pub section: String,
    pub marks: Option<f64>,
    pub absent: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRow {
    pub when: String,
    pub subject: String,
    pub roll_number: String,
    pub old_marks: Option<f64>,
    pub old_absent: bool,
    pub new_marks: Option<f64>,
    pub new_absent: bool,
    pub entered_by: String,
}

pub struct Store {
    path: PathBuf,
}

fn now() -> String {
    Local::now().format(TIME_FORMAT).to_string()
}

fn ago(delta: Duration) -> String {
    (Local::now() - delta).format(TIME_FORMAT).to_string()
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT, pin TEXT NOT NULL UNIQUE, exam_title TEXT NOT NULL,
    max_marks REAL NOT NULL, created_at TEXT NOT NULL, locked INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS subjects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    name TEXT NOT NULL, UNIQUE(session_id, name));
CREATE TABLE IF NOT EXISTS students (
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    roll_no TEXT NOT NULL, name TEXT NOT NULL, section TEXT NOT NULL DEFAULT '',
    branch TEXT NOT NULL DEFAULT '', PRIMARY KEY (session_id, roll_no));
CREATE TABLE IF NOT EXISTS failed_pins (at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS plans (
    id INTEGER PRIMARY KEY AUTOINCREMENT, created_at TEXT NOT NULL, exam_title TEXT NOT NULL,
    department TEXT NOT NULL, semester TEXT NOT NULL, cutoff REAL NOT NULL, total INTEGER NOT NULL,
    eligible INTEGER NOT NULL, debarred INTEGER NOT NULL, allocated INTEGER NOT NULL,
    rooms_json TEXT NOT NULL, session_id INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
    archive BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS marks_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject_id INTEGER NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    roll_no TEXT NOT NULL, old_marks REAL, old_absent INTEGER NOT NULL, new_marks REAL,
    new_absent INTEGER NOT NULL, entered_by TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS marks (
    subject_id INTEGER NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    roll_no TEXT NOT NULL, marks REAL, is_absent INTEGER NOT NULL DEFAULT 0,
    entered_by TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL,
    PRIMARY KEY (subject_id, roll_no));";

impl Store {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `MARKS_DB_PATH`, or `marks_sessions.db` in the current folder.
    pub fn from_env() -> Self {
        Self::new(std::env::var("MARKS_DB_PATH").unwrap_or_else(|_| "marks_sessions.db".into()))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn open(&self) -> Result<Connection> {
        let conn = Connection::open(&self.path)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA)?;
        // Databases made by older versions are missing some columns.
        for (table, column, ddl) in [
            ("students", "section", "TEXT NOT NULL DEFAULT ''"),
            ("students", "branch", "TEXT NOT NULL DEFAULT ''"),
            ("sessions", "locked", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let have: Vec<String> = conn
                .prepare(&format!("PRAGMA table_info({table})"))?
                .query_map([], |r| r.get::<_, String>(1))?
                .collect::<std::result::Result<_, _>>()?;
            if !have.iter().any(|c| c == column) {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"))?;
            }
        }
        Ok(conn)
    }

    /// Run `f` in a transaction: commit on success, roll back on error.
    fn tx<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.open()?;
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn create_session(
        &self,
        exam_title: &str,
        subjects: &[String],
        students: &[Student],
        max_marks: f64,
    ) -> Result<(String, MarksSession)> {
        let mut seen = HashSet::new();
        let names: Vec<&str> =
            subjects.iter().map(|s| s.trim()).filter(|s| !s.is_empty() && seen.insert(*s)).collect();
        if names.is_empty() {
            return msg("Add at least one subject first.");
        }
        if students.is_empty() {
            return msg("There are no eligible students.");
        }
        if max_marks <= 0.0 || !max_marks.is_finite() {
            return msg("Maximum marks must be above 0.");
        }
        let title = exam_title.trim().to_string();
        self.tx(|tx| {
            let pin = new_pin(tx)?;
            tx.execute(
                "INSERT INTO sessions (pin, exam_title, max_marks, created_at) VALUES (?, ?, ?, ?)",
                params![pin, title, max_marks, now()],
            )?;
            let id = tx.last_insert_rowid();
            for name in &names {
                tx.execute("INSERT INTO subjects (session_id, name) VALUES (?, ?)", params![id, name])?;
            }
            for s in students {
                tx.execute(
                    "INSERT OR IGNORE INTO students (session_id, roll_no, name, section, branch) VALUES (?, ?, ?, ?, ?)",
                    params![
                        id,
                        s.roll_number.trim(),
                        s.name.trim(),
                        s.section.as_deref().unwrap_or("").trim(),
                        s.branch.as_deref().unwrap_or("").trim()
                    ],
                )?;
            }
            Ok((pin, MarksSession { id, exam_title: title.clone(), max_marks }))
        })
    }

    /// The session for a PIN, or `None` if unknown or older than `SESSION_DAYS`.
    ///
    /// Errors once too many wrong PINs were tried recently, by anyone.
    pub fn find_session(&self, pin: &str) -> Result<Option<MarksSession>> {
        self.tx(|tx| {
            tx.execute("DELETE FROM failed_pins WHERE at < ?", [ago(Duration::minutes(FAILED_PIN_WINDOW_MINUTES))])?;
            let failures: i64 = tx.query_row("SELECT COUNT(*) FROM failed_pins", [], |r| r.get(0))?;
            if failures >= MAX_FAILED_PINS {
                return msg(format!("Too many wrong PINs were tried. Wait {FAILED_PIN_WINDOW_MINUTES} minutes and retry."));
            }
            let found = tx
                .query_row(
                    "SELECT id, exam_title, max_marks FROM sessions WHERE pin = ? AND created_at >= ?",
                    params![pin.trim(), ago(Duration::days(SESSION_DAYS))],
                    |r| Ok(MarksSession { id: r.get(0)?, exam_title: r.get(1)?, max_marks: r.get(2)? }),
                )
                .optional()?;
            if found.is_none() {
                tx.execute("INSERT INTO failed_pins (at) VALUES (?)", [now()])?;
            }
            Ok(found)
        })
    }

    pub fn save_plan(&self, p: &NewPlan) -> Result<i64> {
        let rooms = serde_json::to_string(p.rooms).map_err(|e| MarksError::Msg(e.to_string()))?;
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO plans (created_at, exam_title, department, semester, cutoff, total, eligible,
                                    debarred, allocated, rooms_json, session_id, archive)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    now(), p.exam_title, p.department, p.semester, p.cutoff, p.total as i64, p.eligible as i64,
                    p.debarred as i64, p.allocated as i64, rooms, p.session_id, p.archive
                ],
            )?;
            Ok(tx.last_insert_rowid())
        })
    }

    /// Every saved plan, newest first. The zip is not loaded; see `get_plan_archive`.
    pub fn list_plans(&self) -> Result<Vec<PlanRecord>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT id, created_at, exam_title, department, semester, cutoff, total, eligible, debarred,
                    allocated, rooms_json, session_id FROM plans ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let json: String = r.get(10)?;
            Ok(PlanRecord {
                id: r.get(0)?,
                created_at: r.get(1)?,
                exam_title: r.get(2)?,
                department: r.get(3)?,
                semester: r.get(4)?,
                cutoff: r.get(5)?,
                total: r.get(6)?,
                eligible: r.get(7)?,
                debarred: r.get(8)?,
                allocated: r.get(9)?,
                rooms: serde_json::from_str(&json).unwrap_or_default(),
                session_id: r.get(11)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn get_plan_archive(&self, plan_id: i64) -> Result<Option<Vec<u8>>> {
        let conn = self.open()?;
        Ok(conn.query_row("SELECT archive FROM plans WHERE id = ?", [plan_id], |r| r.get(0)).optional()?)
    }

    pub fn delete_plan(&self, plan_id: i64) -> Result<()> {
        self.tx(|tx| {
            tx.execute("DELETE FROM plans WHERE id = ?", [plan_id])?;
            Ok(())
        })
    }

    pub fn subject_progress(&self, session_id: i64) -> Result<Vec<SubjectProgress>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT u.name,
                    COUNT(CASE WHEN m.marks IS NOT NULL OR m.is_absent = 1 THEN 1 END),
                    (SELECT COUNT(*) FROM students t WHERE t.session_id = u.session_id),
                    MAX(m.updated_at),
                    (SELECT m2.entered_by FROM marks m2 WHERE m2.subject_id = u.id
                      ORDER BY m2.updated_at DESC, m2.rowid DESC LIMIT 1)
             FROM subjects u LEFT JOIN marks m ON m.subject_id = u.id
             WHERE u.session_id = ? GROUP BY u.id ORDER BY u.id",
        )?;
        let rows = stmt.query_map([session_id], |r| {
            Ok(SubjectProgress {
                subject: r.get(0)?,
                entered: r.get(1)?,
                students: r.get(2)?,
                last_saved: r.get(3)?,
                last_teacher: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Every session, newest first, with how much marks entry is done.
    pub fn list_sessions(&self) -> Result<Vec<SessionSummary>> {
        let oldest = ago(Duration::days(SESSION_DAYS));
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT s.id, s.pin, s.exam_title, s.created_at, s.locked,
                    (SELECT COUNT(*) FROM marks m JOIN subjects u ON u.id = m.subject_id
                      WHERE u.session_id = s.id AND (m.marks IS NOT NULL OR m.is_absent = 1)),
                    (SELECT COUNT(*) FROM students t WHERE t.session_id = s.id)
                    * (SELECT COUNT(*) FROM subjects u WHERE u.session_id = s.id)
             FROM sessions s ORDER BY s.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let created: String = r.get(3)?;
            Ok(SessionSummary {
                id: r.get(0)?,
                pin: r.get(1)?,
                exam_title: r.get(2)?,
                expired: created < oldest,
                created_at: created,
                locked: r.get::<_, i64>(4)? != 0,
                entries: r.get(5)?,
                slots: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn is_locked(&self, session_id: i64) -> Result<bool> {
        let conn = self.open()?;
        let v: Option<i64> =
            conn.query_row("SELECT locked FROM sessions WHERE id = ?", [session_id], |r| r.get(0)).optional()?;
        Ok(v.unwrap_or(0) != 0)
    }

    /// Finalise (or reopen) a session: while locked, no marks can be saved.
    pub fn set_locked(&self, session_id: i64, locked: bool) -> Result<()> {
        self.tx(|tx| {
            tx.execute("UPDATE sessions SET locked = ? WHERE id = ?", params![locked, session_id])?;
            Ok(())
        })
    }

    /// Every change to a mark in the session, oldest first.
    pub fn export_history(&self, session_id: i64) -> Result<Vec<HistoryRow>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT l.at, u.name, l.roll_no, l.old_marks, l.old_absent, l.new_marks, l.new_absent, l.entered_by
             FROM marks_log l JOIN subjects u ON u.id = l.subject_id WHERE u.session_id = ? ORDER BY l.id",
        )?;
        let rows = stmt.query_map([session_id], |r| {
            Ok(HistoryRow {
                when: r.get(0)?,
                subject: r.get(1)?,
                roll_number: r.get(2)?,
                old_marks: r.get(3)?,
                old_absent: r.get::<_, i64>(4)? != 0,
                new_marks: r.get(5)?,
                new_absent: r.get::<_, i64>(6)? != 0,
                entered_by: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// A consistent copy of the whole database, for download.
    pub fn backup_bytes(&self) -> Result<Vec<u8>> {
        let conn = self.open()?;
        let dir = tempfile_dir()?;
        let target = dir.join("backup.db");
        conn.execute("VACUUM INTO ?", [target.to_string_lossy().as_ref()])?;
        let bytes = std::fs::read(&target);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(bytes?)
    }

    /// Replace the whole database with an earlier backup (used after a host restart).
    pub fn restore_from_bytes(&self, data: &[u8]) -> Result<()> {
        let not_backup = || MarksError::Msg("That file is not a marks backup.".into());
        let dir = tempfile_dir()?;
        let candidate = dir.join("candidate.db");
        std::fs::write(&candidate, data)?;
        let check = (|| -> rusqlite::Result<HashSet<String>> {
            let c = Connection::open_with_flags(&candidate, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let mut stmt = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
            let names = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>();
            names
        })();
        let _ = std::fs::remove_dir_all(&dir);
        let tables = check.map_err(|_| not_backup())?;
        if !["sessions", "subjects", "students", "marks"].iter().all(|t| tables.contains(*t)) {
            return Err(not_backup());
        }
        let staged = self.path.with_extension("restore");
        std::fs::write(&staged, data)?;
        std::fs::rename(&staged, &self.path)?;
        Ok(())
    }

    pub fn delete_session(&self, session_id: i64) -> Result<()> {
        self.tx(|tx| {
            tx.execute("DELETE FROM sessions WHERE id = ?", [session_id])?;
            Ok(())
        })
    }

    pub fn list_subjects(&self, session_id: i64) -> Result<Vec<Subject>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare("SELECT id, name FROM subjects WHERE session_id = ? ORDER BY id")?;
        let rows = stmt.query_map([session_id], |r| Ok(Subject { id: r.get(0)?, name: r.get(1)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Students of the session (optionally one section) with marks already saved for the subject.
    pub fn get_marks_table(&self, session_id: i64, subject_id: i64, section: Option<&str>) -> Result<Vec<MarkRow>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT s.roll_no, s.name, s.branch, s.section, m.marks, COALESCE(m.is_absent, 0)
             FROM students s LEFT JOIN marks m ON m.roll_no = s.roll_no AND m.subject_id = ?
             WHERE s.session_id = ? AND (? IS NULL OR s.section = ?) ORDER BY s.roll_no",
        )?;
        let rows = stmt.query_map(params![subject_id, session_id, section, section], |r| {
            Ok(MarkRow {
                roll_number: r.get(0)?,
                name: r.get(1)?,
                branch: r.get(2)?,
                section: r.get(3)?,
                marks: r.get(4)?,
                absent: r.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Distinct non-empty sections in the roster, for the teacher's filter.
    pub fn list_sections(&self, session_id: i64) -> Result<Vec<String>> {
        let conn = self.open()?;
        let mut stmt = conn.prepare(
            "SELECT DISTINCT section FROM students WHERE session_id = ? AND section != '' ORDER BY section",
        )?;
        let rows = stmt.query_map([session_id], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Save the edited table; absent students keep no marks. Returns the rows saved.
    ///
    /// Pass the table the teacher started from as `original`: only rows that differ from it are
    /// written, so a stale table cannot blank marks another teacher saved.
    pub fn save_marks(
        &self,
        session: &MarksSession,
        subject_id: i64,
        table: &[MarkRow],
        entered_by: &str,
        original: Option<&[MarkRow]>,
    ) -> Result<usize> {
        let cell = |r: &MarkRow| (if r.absent { None } else { r.marks }, r.absent);
        let before: std::collections::HashMap<&str, _> =
            original.unwrap_or(&[]).iter().map(|r| (r.roll_number.as_str(), cell(r))).collect();
        let mut changed = Vec::new();
        for r in table {
            if before.get(r.roll_number.as_str()) == Some(&cell(r)) {
                continue;
            }
            let (value, absent) = cell(r);
            if let Some(v) = value {
                if !v.is_finite() || !(0.0..=session.max_marks).contains(&v) {
                    return msg(format!("Marks for {} must be between 0 and {}.", r.roll_number, session.max_marks));
                }
            }
            changed.push((r.roll_number.as_str(), value, absent));
        }
        if changed.is_empty() {
            return Ok(0);
        }
        self.tx(|tx| {
            // The subject must belong to this session, so a PIN cannot write to another one.
            let owner: Option<i64> = tx
                .query_row("SELECT session_id FROM subjects WHERE id = ?", [subject_id], |r| r.get(0))
                .optional()?;
            if owner != Some(session.id) {
                return msg("Unknown subject for this session.");
            }
            let locked: i64 = tx.query_row("SELECT locked FROM sessions WHERE id = ?", [session.id], |r| r.get(0))?;
            if locked != 0 {
                return msg("Marks entry is locked by the coordinator.");
            }
            let who = entered_by.trim();
            let at = now();
            for (roll, value, absent) in &changed {
                let (old_marks, old_absent): (Option<f64>, i64) = tx
                    .query_row(
                        "SELECT marks, is_absent FROM marks WHERE subject_id = ? AND roll_no = ?",
                        params![subject_id, roll],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or((None, 0));
                tx.execute(
                    "INSERT INTO marks_log (subject_id, roll_no, old_marks, old_absent, new_marks, new_absent,
                                            entered_by, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    params![subject_id, roll, old_marks, old_absent, value, absent, who, at],
                )?;
                tx.execute(
                    "INSERT INTO marks (subject_id, roll_no, marks, is_absent, entered_by, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?)
                     ON CONFLICT(subject_id, roll_no) DO UPDATE SET marks = excluded.marks,
                        is_absent = excluded.is_absent, entered_by = excluded.entered_by,
                        updated_at = excluded.updated_at",
                    params![subject_id, roll, value, absent, who, at],
                )?;
            }
            Ok(changed.len())
        })
    }

    /// One row per student, one column per subject ("AB" for absent, blank if not entered).
    /// Returns `(headers, rows)` with headers `Roll Number, Name, <subjects...>`.
    pub fn export_marks(&self, session_id: i64) -> Result<(Vec<String>, Vec<Vec<String>>)> {
        let subjects = self.list_subjects(session_id)?;
        let conn = self.open()?;
        let mut headers = vec!["Roll Number".to_string(), "Name".to_string()];
        headers.extend(subjects.iter().map(|s| s.name.clone()));

        let mut stmt = conn.prepare("SELECT roll_no, name FROM students WHERE session_id = ? ORDER BY roll_no")?;
        let mut rows: Vec<Vec<String>> = stmt
            .query_map([session_id], |r| {
                let mut row = vec![r.get::<_, String>(0)?, r.get::<_, String>(1)?];
                row.resize(2 + subjects.len(), String::new());
                Ok(row)
            })?
            .collect::<std::result::Result<_, _>>()?;
        let index: std::collections::HashMap<String, usize> =
            rows.iter().enumerate().map(|(i, r)| (r[0].clone(), i)).collect();

        let mut m = conn.prepare("SELECT roll_no, marks, is_absent FROM marks WHERE subject_id = ?")?;
        for (col, subject) in subjects.iter().enumerate() {
            let entries = m.query_map([subject.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?, r.get::<_, i64>(2)? != 0))
            })?;
            for e in entries {
                let (roll, marks, absent) = e?;
                if let Some(&i) = index.get(&roll) {
                    rows[i][2 + col] = if absent { "AB".into() } else { marks.map(fmt_marks).unwrap_or_default() };
                }
            }
        }
        Ok((headers, rows))
    }
}

/// CSV text for a header row plus string rows.
pub fn to_csv(headers: &[String], rows: &[Vec<String>]) -> String {
    let mut w = csv::Writer::from_writer(Vec::new());
    let _ = w.write_record(headers);
    for r in rows {
        let _ = w.write_record(r);
    }
    String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
}

/// The edit history as `(headers, rows)` ready for `to_csv`.
pub fn history_table(history: &[HistoryRow]) -> (Vec<String>, Vec<Vec<String>>) {
    let headers = ["When", "Subject", "Roll Number", "Old Marks", "Old Absent", "New Marks", "New Absent", "Entered By"]
        .map(String::from)
        .to_vec();
    let opt = |m: Option<f64>| m.map(fmt_marks).unwrap_or_default();
    let rows = history
        .iter()
        .map(|h| {
            vec![
                h.when.clone(),
                h.subject.clone(),
                h.roll_number.clone(),
                opt(h.old_marks),
                h.old_absent.to_string(),
                opt(h.new_marks),
                h.new_absent.to_string(),
                h.entered_by.clone(),
            ]
        })
        .collect();
    (headers, rows)
}

pub fn fmt_marks(v: f64) -> String {
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
}

fn new_pin(conn: &Connection) -> Result<String> {
    let in_use: HashSet<String> = conn
        .prepare("SELECT pin FROM sessions")?
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    loop {
        let pin = format!("{:06}", rand::random_range(0..1_000_000u32));
        if !in_use.contains(&pin) {
            return Ok(pin);
        }
    }
}

fn tempfile_dir() -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("aesas-{}-{}", std::process::id(), rand::random_range(0..u32::MAX)));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn student(roll: &str, section: &str) -> Student {
        Student {
            roll_number: roll.into(),
            name: format!("N{roll}"),
            attendance: 90.0,
            section: Some(section.into()),
            branch: Some("CSIT".into()),
        }
    }

    fn setup() -> (tempfile::TempDir, Store, String, MarksSession) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("m.db"));
        let students = [student("1", "A"), student("2", "A"), student("3", "B")];
        let subjects = ["Math".to_string(), " Math ".to_string(), "Physics".to_string(), "".to_string()];
        let (pin, session) = store.create_session("Mid sem", &subjects, &students, 30.0).unwrap();
        (dir, store, pin, session)
    }

    fn row(roll: &str, marks: Option<f64>, absent: bool) -> MarkRow {
        MarkRow { roll_number: roll.into(), name: String::new(), branch: String::new(), section: String::new(), marks, absent }
    }

    #[test]
    fn session_gets_a_six_digit_pin_and_deduped_subjects() {
        let (_d, store, pin, session) = setup();
        assert_eq!(pin.len(), 6);
        assert!(pin.chars().all(|c| c.is_ascii_digit()));
        let names: Vec<_> = store.list_subjects(session.id).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Math", "Physics"]);
        assert_eq!(store.list_sections(session.id).unwrap(), ["A", "B"]);
    }

    #[test]
    fn create_session_validates_input() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path().join("m.db"));
        let st = [student("1", "A")];
        assert!(s.create_session("t", &[], &st, 30.0).is_err());
        assert!(s.create_session("t", &["M".into()], &[], 30.0).is_err());
        assert!(s.create_session("t", &["M".into()], &st, 0.0).is_err());
    }

    #[test]
    fn find_session_matches_pin_and_counts_failures() {
        let (_d, store, pin, session) = setup();
        assert_eq!(store.find_session(&format!(" {pin} ")).unwrap().unwrap().id, session.id);
        assert!(store.find_session("000000x").unwrap().is_none());
        for _ in 0..MAX_FAILED_PINS {
            let _ = store.find_session("nope");
        }
        let err = store.find_session(&pin).unwrap_err();
        assert!(err.to_string().contains("Too many wrong PINs"));
    }

    #[test]
    fn old_sessions_expire() {
        let (_d, store, pin, _s) = setup();
        let conn = store.open().unwrap();
        conn.execute("UPDATE sessions SET created_at = '2000-01-01 00:00:00'", []).unwrap();
        assert!(store.find_session(&pin).unwrap().is_none());
        assert!(store.list_sessions().unwrap()[0].expired);
    }

    #[test]
    fn saves_only_changed_rows_and_logs_history() {
        let (_d, store, _pin, session) = setup();
        let sub = store.list_subjects(session.id).unwrap()[0].id;
        let original = store.get_marks_table(session.id, sub, None).unwrap();
        let mut edited = original.clone();
        edited[0].marks = Some(25.0);
        edited[1].absent = true;
        edited[1].marks = Some(10.0); // ignored: absent students keep no marks
        assert_eq!(store.save_marks(&session, sub, &edited, " Prof X ", Some(&original)).unwrap(), 2);
        assert_eq!(store.save_marks(&session, sub, &edited, "Prof X", Some(&edited)).unwrap(), 0);

        let saved = store.get_marks_table(session.id, sub, None).unwrap();
        assert_eq!((saved[0].marks, saved[0].absent), (Some(25.0), false));
        assert_eq!((saved[1].marks, saved[1].absent), (None, true));
        assert_eq!(saved[2].marks, None);

        edited[0].marks = Some(20.0);
        store.save_marks(&session, sub, &edited, "Prof Y", Some(&saved)).unwrap();
        let history = store.export_history(session.id).unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!((history[2].old_marks, history[2].new_marks), (Some(25.0), Some(20.0)));
        assert_eq!(history[0].entered_by, "Prof X");
    }

    #[test]
    fn rejects_out_of_range_marks_and_foreign_subjects() {
        let (_d, store, _pin, session) = setup();
        let sub = store.list_subjects(session.id).unwrap()[0].id;
        let err = store.save_marks(&session, sub, &[row("1", Some(31.0), false)], "x", None).unwrap_err();
        assert!(err.to_string().contains("between 0 and 30"));
        let err = store.save_marks(&session, sub + 99, &[row("1", Some(5.0), false)], "x", None).unwrap_err();
        assert!(err.to_string().contains("Unknown subject"));
    }

    #[test]
    fn locked_sessions_refuse_marks() {
        let (_d, store, _pin, session) = setup();
        let sub = store.list_subjects(session.id).unwrap()[0].id;
        store.set_locked(session.id, true).unwrap();
        assert!(store.is_locked(session.id).unwrap());
        let err = store.save_marks(&session, sub, &[row("1", Some(5.0), false)], "x", None).unwrap_err();
        assert!(err.to_string().contains("locked"));
        store.set_locked(session.id, false).unwrap();
        assert_eq!(store.save_marks(&session, sub, &[row("1", Some(5.0), false)], "x", None).unwrap(), 1);
    }

    #[test]
    fn export_marks_shows_ab_and_blanks() {
        let (_d, store, _pin, session) = setup();
        let subs = store.list_subjects(session.id).unwrap();
        store.save_marks(&session, subs[0].id, &[row("1", Some(12.5), false), row("2", None, true)], "x", None).unwrap();
        let (headers, rows) = store.export_marks(session.id).unwrap();
        assert_eq!(headers, ["Roll Number", "Name", "Math", "Physics"]);
        assert_eq!(rows[0][2], "12.5");
        assert_eq!(rows[1][2], "AB");
        assert_eq!(rows[2][2], "");
        assert_eq!(rows[0][3], "");
    }

    #[test]
    fn progress_counts_entries() {
        let (_d, store, _pin, session) = setup();
        let sub = store.list_subjects(session.id).unwrap()[0].id;
        store.save_marks(&session, sub, &[row("1", Some(1.0), false)], "Prof", None).unwrap();
        let p = store.subject_progress(session.id).unwrap();
        assert_eq!((p[0].entered, p[0].students), (1, 3));
        assert_eq!(p[0].last_teacher.as_deref(), Some("Prof"));
        assert_eq!(p[1].entered, 0);
        let s = &store.list_sessions().unwrap()[0];
        assert_eq!((s.entries, s.slots), (1, 6));
    }

    #[test]
    fn plans_round_trip_and_survive_session_deletion() {
        let (_d, store, _pin, session) = setup();
        let rooms = [RoomSummary { room: "A1".into(), students: 2, from: "1".into(), to: "2".into() }];
        let id = store
            .save_plan(&NewPlan {
                exam_title: "T", department: "D", semester: "6", cutoff: 40.0, total: 3, eligible: 3, debarred: 0,
                allocated: 3, rooms: &rooms, archive: b"zip", session_id: Some(session.id),
            })
            .unwrap();
        let plans = store.list_plans().unwrap();
        assert_eq!(plans[0].rooms, rooms);
        assert_eq!(store.get_plan_archive(id).unwrap().unwrap(), b"zip");
        store.delete_session(session.id).unwrap();
        assert_eq!(store.list_plans().unwrap()[0].session_id, None);
        store.delete_plan(id).unwrap();
        assert!(store.list_plans().unwrap().is_empty());
    }

    #[test]
    fn csv_helpers_quote_commas() {
        let csv = to_csv(&["A".into(), "B".into()], &[vec!["x,y".into(), "2".into()]]);
        assert_eq!(csv, "A,B\n\"x,y\",2\n");
        let (h, r) = history_table(&[]);
        assert_eq!((h.len(), r.len()), (8, 0));
    }

    #[test]
    fn backup_and_restore() {
        let (d, store, pin, _s) = setup();
        let bytes = store.backup_bytes().unwrap();
        let other = Store::new(d.path().join("other.db"));
        assert!(other.restore_from_bytes(b"not a database").is_err());
        other.restore_from_bytes(&bytes).unwrap();
        assert!(other.find_session(&pin).unwrap().is_some());
    }
}
