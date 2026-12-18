//! Split students by attendance and seat the eligible ones room by room.
use std::cmp::Ordering;

use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;

use crate::models::{Room, RoomAllocation, Seat, Student};

/// Numeric roll numbers first (by value), then the rest as text.
fn roll_order(a: &Student, b: &Student) -> Ordering {
    let key = |s: &Student| s.roll_number.trim().parse::<f64>().ok().filter(|n| !n.is_nan());
    match (key(a), key(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y).then_with(|| a.roll_number.cmp(&b.roll_number)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.roll_number.cmp(&b.roll_number),
    }
}

/// `(eligible, not_eligible)`: eligible means attendance >= cutoff.
pub fn split_eligibility(students: &[Student], cutoff: f64) -> (Vec<Student>, Vec<Student>) {
    students.iter().cloned().partition(|s| s.attendance >= cutoff)
}

pub struct Allocation {
    pub rooms: Vec<RoomAllocation>,
    pub unallocated: Vec<Student>,
    /// Number of students the rooms could hold with the chosen seat pattern.
    pub effective_capacity: u64,
}

/// Seats in a room: every seat, or every other one (1, 3, 5, ...) when `alternate`.
pub fn seat_numbers(capacity: u32, alternate: bool) -> Vec<u32> {
    if alternate { (1..=capacity).step_by(2).collect() } else { (1..=capacity).collect() }
}

pub fn allocate_students_to_rooms(
    eligible: &[Student],
    rooms: &[Room],
    alternate_seats: bool,
    shuffle: bool,
    random_seed: Option<u64>,
) -> Allocation {
    let mut pool = eligible.to_vec();
    if shuffle {
        match random_seed {
            Some(seed) => pool.shuffle(&mut StdRng::seed_from_u64(seed)),
            None => pool.shuffle(&mut rand::rng()),
        }
    } else {
        pool.sort_by(roll_order);
    }

    let mut remaining = pool.into_iter();
    let mut effective_capacity = 0u64;
    let mut allocated = Vec::with_capacity(rooms.len());
    for room in rooms {
        let seats = seat_numbers(room.capacity, alternate_seats);
        effective_capacity += seats.len() as u64;
        let assigned = seats
            .into_iter()
            .zip(remaining.by_ref())
            .map(|(seat_number, student)| Seat { seat_number, student })
            .collect();
        allocated.push((room.number.trim().to_string(), assigned));
    }
    Allocation { rooms: allocated, unallocated: remaining.collect(), effective_capacity }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(roll: &str, att: f64) -> Student {
        Student { roll_number: roll.into(), name: format!("N{roll}"), attendance: att, section: None, branch: None }
    }
    fn room(n: &str, c: u32) -> Room {
        Room { number: n.into(), capacity: c }
    }
    fn rolls(a: &Allocation, room_idx: usize) -> Vec<&str> {
        a.rooms[room_idx].1.iter().map(|s| s.student.roll_number.as_str()).collect()
    }

    #[test]
    fn cutoff_is_inclusive() {
        let (e, n) = split_eligibility(&[st("1", 40.0), st("2", 39.99)], 40.0);
        assert_eq!((e.len(), n.len()), (1, 1));
        assert_eq!(e[0].roll_number, "1");
    }

    #[test]
    fn fills_rooms_in_roll_order_without_exceeding_capacity() {
        let students: Vec<_> = ["10", "2", "1", "3", "4"].iter().map(|r| st(r, 90.0)).collect();
        let a = allocate_students_to_rooms(&students, &[room("A", 2), room("B", 2)], false, false, None);
        assert_eq!(rolls(&a, 0), ["1", "2"]);
        assert_eq!(rolls(&a, 1), ["3", "4"]);
        assert_eq!(a.unallocated.len(), 1);
        assert_eq!(a.unallocated[0].roll_number, "10");
        assert_eq!(a.effective_capacity, 4);
    }

    #[test]
    fn numeric_rolls_sort_before_text_rolls() {
        let students: Vec<_> = ["B7", "9", "A1", "10"].iter().map(|r| st(r, 90.0)).collect();
        let a = allocate_students_to_rooms(&students, &[room("A", 10)], false, false, None);
        assert_eq!(rolls(&a, 0), ["9", "10", "A1", "B7"]);
    }

    #[test]
    fn alternate_seats_use_odd_numbers_only() {
        let students: Vec<_> = ["1", "2", "3"].iter().map(|r| st(r, 90.0)).collect();
        let a = allocate_students_to_rooms(&students, &[room("A", 5)], true, false, None);
        let seats: Vec<_> = a.rooms[0].1.iter().map(|s| s.seat_number).collect();
        assert_eq!(seats, [1, 3, 5]);
        assert_eq!(a.effective_capacity, 3);
        assert!(a.unallocated.is_empty());
    }

    #[test]
    fn same_seed_gives_same_shuffle() {
        let students: Vec<_> = (1..=20).map(|i| st(&i.to_string(), 90.0)).collect();
        let r = [room("A", 20)];
        let a = allocate_students_to_rooms(&students, &r, false, true, Some(42));
        let b = allocate_students_to_rooms(&students, &r, false, true, Some(42));
        assert_eq!(rolls(&a, 0), rolls(&b, 0));
        assert_ne!(rolls(&a, 0), (1..=20).map(|i| i.to_string()).collect::<Vec<_>>());
    }

    #[test]
    fn empty_room_stays_in_output() {
        let a = allocate_students_to_rooms(&[st("1", 90.0)], &[room("A", 1), room("B", 5)], false, false, None);
        assert_eq!(a.rooms[1].0, "B");
        assert!(a.rooms[1].1.is_empty());
    }
}
