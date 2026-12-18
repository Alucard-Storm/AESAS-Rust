# AESAS: Automatic Exam Seating Arrangement System

Rust + gpui desktop rewrite of the Python `mid_sem_seating` app. Same rules, same report files, native gpui interface.

```bash
cargo run --release            # the app
ADMIN_PASSWORD=secret cargo run --release   # also enables the Admin page
cargo test                     # engine, exports, marks store and GUI tests (no display needed)
```

## Pages

| Page | What it does |
|------|--------------|
| Seating Plan | Load students (CSV / Excel, one sheet per section allowed / SQLite `file.db::table`), add or load rooms, build the exam timetable, set cutoff / alternate seats / shuffle, generate. Writes the SIRT Excel reports, text reports, a zip, and can open a marks-entry PIN. |
| Result Analysis | From a result file or a marks-entry PIN: per-subject pass statistics and a styled section-wise sheet, plus a summary CSV. |
| Marks Entry | Teachers enter the PIN, pick a subject and section, type marks or tick Absent. Only changed rows are saved; every change is logged. |
| Admin | Needs `ADMIN_PASSWORD`. Saved plans (re-download zip), marks sessions (lock, CSV exports, delete), database backup and restore. |

## Configuration

| Setting | Purpose |
|---------|---------|
| `ADMIN_PASSWORD` | Unlocks the Admin page. Unset means the page stays disabled. |
| `MARKS_DB_PATH` | Marks database file (default `marks_sessions.db` in the working folder). The Python app's database file is compatible. |

## Layout

```
src/            engine: table, io_utils, allocator, service, exporters, sirt_exporters,
                marks_store (SQLite), result_analysis, workflow (one "generate" call)
src/gui/        gpui pages: seating, results, marks, admin
examples/parity.rs   run the engine on two files (used to diff against the Python output)
```

Not carried over from the Python app: the PDF export, the "Saved Students" tab, the FastAPI/Vercel API and Tkinter GUI, and the Edit buttons for rooms and timetable rows (delete and re-add instead).
