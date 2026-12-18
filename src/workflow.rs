//! The whole "Generate seating plan" job: allocate, write every report, zip them, and
//! optionally open a marks-entry session. The GUI calls this once per click.
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;

use crate::error::{DataError, Result};
use crate::marks_store::{MarksError, NewPlan, RoomSummary, Store};
use crate::models::{Room, RoomAllocation, SeatingSummary};
use crate::service::{run_seating, write_reports, SeatingConfig};
use crate::sirt_exporters::{
    export_attendance_sheets, export_debarred, export_main_seating, ExamSubject, ReportInfo,
};

pub const SIRT_FILES: [&str; 3] = ["SIRT_Main_Seating.xlsx", "SIRT_Debarred_List.xlsx", "SIRT_Attendance_Sheets.xlsx"];
pub const ZIP_NAME: &str = "SIRT_All_Reports.zip";

pub struct GenerateRequest<'a> {
    pub students: &'a [crate::models::Student],
    pub rooms: &'a [Room],
    pub config: &'a SeatingConfig,
    pub info: &'a ReportInfo,
    pub subjects: &'a [ExamSubject],
    pub out_dir: &'a Path,
    /// `Some(max_marks)` opens a marks-entry session and returns its PIN.
    pub open_marks: Option<f64>,
    pub store: &'a Store,
}

pub struct Generated {
    pub summary: SeatingSummary,
    pub files: Vec<PathBuf>,
    pub pin: Option<String>,
    pub rooms: Vec<RoomSummary>,
    /// Set when the plan was made but could not be kept for the admin page.
    pub warning: Option<String>,
}

fn marks_err(e: MarksError) -> DataError {
    DataError::Validation(e.to_string())
}

pub fn room_summaries(rooms: &[RoomAllocation]) -> Vec<RoomSummary> {
    rooms
        .iter()
        .map(|(room, seats)| RoomSummary {
            room: room.clone(),
            students: seats.len(),
            from: seats.first().map(|s| s.student.roll_number.clone()).unwrap_or_default(),
            to: seats.last().map(|s| s.student.roll_number.clone()).unwrap_or_default(),
        })
        .collect()
}

pub fn bundle_zip(files: &[PathBuf]) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        zip.start_file(name, SimpleFileOptions::default()).map_err(|e| DataError::Validation(e.to_string()))?;
        zip.write_all(&std::fs::read(path)?)?;
    }
    let cursor = zip.finish().map_err(|e| DataError::Validation(e.to_string()))?;
    Ok(cursor.into_inner())
}

pub fn generate(req: &GenerateRequest) -> Result<Generated> {
    let run = run_seating(req.students, req.rooms, req.config)?;
    let mut files: Vec<PathBuf> = write_reports(&run, req.out_dir)?.into_iter().map(PathBuf::from).collect();

    if req.config.export_pdf_file {
        files.push(crate::exporters::export_pdf(&run.rooms, req.out_dir)?);
    }

    let sirt = [
        export_main_seating(&run.rooms, req.out_dir, req.info, "CSIT")?,
        export_debarred(&run.not_eligible, req.out_dir, req.info, req.config.attendance_cutoff)?,
        export_attendance_sheets(&run.eligible, req.out_dir, req.subjects, req.info)?,
    ];
    let zip_bytes = bundle_zip(&sirt)?;
    let zip_path = req.out_dir.join(ZIP_NAME);
    std::fs::write(&zip_path, &zip_bytes)?;
    files.extend(sirt);
    files.push(zip_path);

    let pin_and_session = match req.open_marks {
        Some(max) => {
            let names: Vec<String> = req.subjects.iter().map(|s| s.subject.clone()).collect();
            let (pin, session) = req
                .store
                .create_session(&req.info.exam_title, &names, &run.eligible, max)
                .map_err(marks_err)?;
            Some((pin, session.id))
        }
        None => None,
    };

    let rooms = room_summaries(&run.rooms);
    let warning = req
        .store
        .save_plan(&NewPlan {
            exam_title: &req.info.exam_title,
            department: &req.info.department,
            semester: &req.info.semester,
            cutoff: req.config.attendance_cutoff,
            total: run.summary.total_students,
            eligible: run.summary.eligible_students,
            debarred: run.summary.not_eligible_students,
            allocated: run.summary.allocated_students,
            rooms: &rooms,
            archive: &zip_bytes,
            session_id: pin_and_session.as_ref().map(|(_, id)| *id),
        })
        .err()
        .map(|e| format!("The plan was generated but could not be saved for the admin page: {e}"));

    Ok(Generated {
        summary: run.summary,
        files,
        pin: pin_and_session.map(|(pin, _)| pin),
        rooms,
        warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Student;

    fn student(i: u32, att: f64) -> Student {
        Student {
            roll_number: format!("{:03}", i),
            name: format!("S{i}"),
            attendance: att,
            section: Some(if i % 2 == 0 { "A" } else { "B" }.into()),
            branch: Some("CSIT".into()),
        }
    }

    #[test]
    fn generates_everything_and_opens_marks_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("m.db"));
        let students: Vec<_> = (1..=10).map(|i| student(i, if i <= 8 { 80.0 } else { 10.0 })).collect();
        let rooms = [Room { number: "R1".into(), capacity: 5 }, Room { number: "R2".into(), capacity: 5 }];
        let subjects = [ExamSubject { subject: "Math".into(), date: "01-Jan-26".into() }];
        let out = dir.path().join("out");
        let g = generate(&GenerateRequest {
            students: &students,
            rooms: &rooms,
            config: &SeatingConfig::default(),
            info: &ReportInfo::default(),
            subjects: &subjects,
            out_dir: &out,
            open_marks: Some(30.0),
            store: &store,
        })
        .unwrap();

        assert_eq!((g.summary.eligible_students, g.summary.not_eligible_students), (8, 2));
        assert_eq!(g.files.len(), 9);
        assert!(g.files.iter().all(|f| f.exists()));
        assert_eq!(g.rooms[0].students, 5);
        assert_eq!((g.rooms[0].from.as_str(), g.rooms[1].to.as_str()), ("001", "008"));
        assert!(g.warning.is_none());

        let pin = g.pin.unwrap();
        let session = store.find_session(&pin).unwrap().unwrap();
        assert_eq!(store.get_marks_table(session.id, store.list_subjects(session.id).unwrap()[0].id, None).unwrap().len(), 8);
        let plans = store.list_plans().unwrap();
        assert_eq!((plans.len(), plans[0].session_id), (1, Some(session.id)));
        let archive = store.get_plan_archive(plans[0].id).unwrap().unwrap();
        assert_eq!(zip::ZipArchive::new(Cursor::new(archive)).unwrap().len(), 3);
    }

    #[test]
    fn no_marks_session_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("m.db"));
        let g = generate(&GenerateRequest {
            students: &[student(1, 90.0)],
            rooms: &[Room { number: "R".into(), capacity: 2 }],
            config: &SeatingConfig::default(),
            info: &ReportInfo::default(),
            subjects: &[],
            out_dir: &dir.path().join("o"),
            open_marks: None,
            store: &store,
        })
        .unwrap();
        assert!(g.pin.is_none());
        assert!(store.list_sessions().unwrap().is_empty());
    }
}
