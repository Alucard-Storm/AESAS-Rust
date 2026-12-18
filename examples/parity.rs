//! Run the engine on two files and write the text reports: `parity students.csv rooms.csv out_dir [alt]`.
use aesas::io_utils::{load_rooms, load_students};
use aesas::service::{run_seating, write_reports, SeatingConfig};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let students = load_students(&a[1]).unwrap().students;
    let rooms = load_rooms(&a[2]).unwrap();
    let config = SeatingConfig { alternate_seats: a.get(4).is_some(), ..Default::default() };
    let run = run_seating(&students, &rooms, &config).unwrap();
    write_reports(&run, std::path::Path::new(&a[3])).unwrap();
}
