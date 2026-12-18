#[derive(Debug, Clone, PartialEq)]
pub struct Student {
    pub roll_number: String,
    pub name: String,
    pub attendance: f64,
    /// `None` when the input has no Section column; `Some("")` when it is blank.
    pub section: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Room {
    pub number: String,
    pub capacity: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatingSummary {
    pub total_students: usize,
    pub eligible_students: usize,
    pub not_eligible_students: usize,
    pub allocated_students: usize,
    pub unallocated_students: usize,
    pub room_count: usize,
    pub total_capacity: u64,
    pub effective_capacity: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    pub seat_number: u32,
    pub student: Student,
}

/// Room number paired with its seated students, in room order.
pub type RoomAllocation = (String, Vec<Seat>);
