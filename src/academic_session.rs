//! The academic session (JAN-JUN or JULY-DEC) a date falls in, for exam titles.
use chrono::{Datelike, Local, NaiveDate};

pub const EXAM_NAME: &str = "I MID SEM EXAMINATION";

/// "JAN-JUN 2026" from January to June, "JULY-DEC 2026" from July to December.
pub fn current_session(today: NaiveDate) -> String {
    let months = if today.month() <= 6 { "JAN-JUN" } else { "JULY-DEC" };
    format!("{months} {}", today.year())
}

pub fn default_exam_title(today: NaiveDate) -> String {
    format!("{EXAM_NAME} ({})", current_session(today))
}

pub fn default_exam_title_today() -> String {
    default_exam_title(Local::now().date_naive())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn first_half_is_jan_jun() {
        assert_eq!(current_session(d(2026, 1, 1)), "JAN-JUN 2026");
        assert_eq!(current_session(d(2026, 6, 30)), "JAN-JUN 2026");
    }

    #[test]
    fn second_half_is_july_dec() {
        assert_eq!(current_session(d(2026, 7, 1)), "JULY-DEC 2026");
        assert_eq!(default_exam_title(d(2026, 12, 31)), "I MID SEM EXAMINATION (JULY-DEC 2026)");
    }
}
