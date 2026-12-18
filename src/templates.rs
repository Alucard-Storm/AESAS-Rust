//! Example input files people can start from.
use rust_xlsxwriter::Workbook;

use crate::error::Result;
use crate::exporters::xl;

pub const ROOMS_CSV: &str = "Room Number,Capacity\nA101,40\nA102,40\nA103,60\n";
pub const RESULT_CSV: &str = "Roll Number,Student Name,Marks,Attendance\n101,Rahul Sharma,78,85%\n102,Priya Singh,92,95%\n";

pub fn students_xlsx() -> Result<Vec<u8>> {
    let rows = [
        ("0133CI231002", "AARBI DHAKAD", 82),
        ("0133CI231008", "ABHISHEK KUMAR", 61),
        ("0133CI231014", "ADITYA KUMAR SHAH", 75),
        ("0133CI231024", "AMANJEET SINGH", 38),
        ("0133CI231035", "ANJALI SHRIVASTAVA", 55),
    ];
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    for (c, h) in ["Roll Number", "Name", "Attendance Percentage"].iter().enumerate() {
        xl(ws.write_string(0, c as u16, *h))?;
    }
    for (r, (roll, name, att)) in rows.iter().enumerate() {
        let r = r as u32 + 1;
        xl(ws.write_string(r, 0, *roll))?;
        xl(ws.write_string(r, 1, *name))?;
        xl(ws.write_number(r, 2, *att as f64))?;
    }
    ws.autofit();
    xl(wb.save_to_buffer())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io_utils::{load_rooms, load_students};

    #[test]
    fn templates_load_back_through_the_real_readers() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("s.xlsx");
        std::fs::write(&s, students_xlsx().unwrap()).unwrap();
        assert_eq!(load_students(s.to_str().unwrap()).unwrap().students.len(), 5);
        let r = d.path().join("r.csv");
        std::fs::write(&r, ROOMS_CSV).unwrap();
        assert_eq!(load_rooms(r.to_str().unwrap()).unwrap().len(), 3);
    }
}
