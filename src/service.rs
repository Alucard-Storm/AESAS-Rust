//! One seating run: validate, split, allocate, and write the standard reports.
use std::path::Path;

use crate::allocator::{allocate_students_to_rooms, split_eligibility, Allocation};
use crate::error::{invalid, Result};
use crate::exporters::{
    export_attendance_text, export_excel, export_not_eligible_text, export_roomwise_text, export_summary_text,
};
use crate::models::{Room, RoomAllocation, SeatingSummary, Student};

#[derive(Debug, Clone)]
pub struct SeatingConfig {
    pub attendance_cutoff: f64,
    pub shuffle_students: bool,
    pub random_seed: Option<u64>,
    pub alternate_seats: bool,
    /// Also write the room-wise plan as a PDF.
    pub export_pdf_file: bool,
}

impl Default for SeatingConfig {
    fn default() -> Self {
        Self { attendance_cutoff: 40.0, shuffle_students: false, random_seed: None, alternate_seats: false, export_pdf_file: false }
    }
}

pub struct SeatingRun {
    pub summary: SeatingSummary,
    pub eligible: Vec<Student>,
    pub not_eligible: Vec<Student>,
    pub rooms: Vec<RoomAllocation>,
    pub unallocated: Vec<Student>,
}

pub fn run_seating(students: &[Student], rooms: &[Room], config: &SeatingConfig) -> Result<SeatingRun> {
    if !(0.0..=100.0).contains(&config.attendance_cutoff) {
        return invalid("Attendance cutoff must be between 0 and 100.");
    }
    let (eligible, not_eligible) = split_eligibility(students, config.attendance_cutoff);
    let Allocation { rooms: allocated, unallocated, effective_capacity } = allocate_students_to_rooms(
        &eligible,
        rooms,
        config.alternate_seats,
        config.shuffle_students,
        config.random_seed,
    );
    let summary = SeatingSummary {
        total_students: students.len(),
        eligible_students: eligible.len(),
        not_eligible_students: not_eligible.len(),
        allocated_students: eligible.len() - unallocated.len(),
        unallocated_students: unallocated.len(),
        room_count: rooms.len(),
        total_capacity: rooms.iter().map(|r| r.capacity as u64).sum(),
        effective_capacity,
    };
    Ok(SeatingRun { summary, eligible, not_eligible, rooms: allocated, unallocated })
}

/// Write the text reports and the Excel workbook; returns the files created.
pub fn write_reports(run: &SeatingRun, dir: &Path) -> Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let files = [
        export_roomwise_text(&run.rooms, dir)?,
        export_not_eligible_text(&run.not_eligible, dir)?,
        export_attendance_text(&run.rooms, dir)?,
        export_summary_text(&run.summary, dir)?,
        export_excel(&run.rooms, &run.not_eligible, &run.summary, dir)?,
    ];
    Ok(files.iter().map(|p| p.display().to_string()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(roll: &str, att: f64) -> Student {
        Student { roll_number: roll.into(), name: roll.into(), attendance: att, section: None, branch: None }
    }

    #[test]
    fn summary_counts_add_up() {
        let students: Vec<_> = (1..=10).map(|i| s(&i.to_string(), i as f64 * 10.0)).collect();
        let rooms = [Room { number: "A".into(), capacity: 4 }];
        let run = run_seating(&students, &rooms, &SeatingConfig::default()).unwrap();
        let m = run.summary;
        assert_eq!((m.total_students, m.eligible_students, m.not_eligible_students), (10, 7, 3));
        assert_eq!((m.allocated_students, m.unallocated_students), (4, 3));
        assert_eq!((m.total_capacity, m.effective_capacity), (4, 4));
    }

    #[test]
    fn cutoff_out_of_range_is_rejected() {
        let cfg = SeatingConfig { attendance_cutoff: 101.0, ..Default::default() };
        assert!(run_seating(&[], &[], &cfg).is_err());
    }

    #[test]
    fn reports_are_written() {
        let d = tempfile::tempdir().unwrap();
        let run = run_seating(&[s("1", 90.0)], &[Room { number: "A".into(), capacity: 2 }], &SeatingConfig::default())
            .unwrap();
        let files = write_reports(&run, d.path()).unwrap();
        assert_eq!(files.len(), 5);
        assert!(files.iter().all(|f| Path::new(f).exists()));
    }
}
