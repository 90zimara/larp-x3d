//! The drive bench's place and frame record (`LARP_DRIVE_BENCH=1`, `larp_hle::benchfly`).
//!
//! The fly (on the title's main thread) stores its lap and the metres along the lap here every frame; the frame meter
//! notes every present while a lap is set (one relaxed load otherwise). At the fly's end the bench writes the record to
//! `frames.csv` in its folder, so a run is scored from its own frames without an outside capture tool.
//!
//! `larp-hle` depends on `larp-gpu`, not the other way round, so the place lives here and the fly writes it.

use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The fly's lap (0: not flying; frames are not recorded).
pub static LAP: AtomicU32 = AtomicU32::new(0);
/// Metres along the lap (`f64` bits).
pub static ALONG: AtomicU64 = AtomicU64::new(0);

/// Frames kept at most (about 8 hours at 60 fps); past it, frames are counted as dropped.
const KEPT: usize = 2_000_000;

/// One present during the fly.
#[derive(Clone, Copy)]
struct Row {
    unix_us: u64,
    gap_us: u32,
    lap: u32,
    along: f32,
}

static ROWS: Mutex<Vec<Row>> = Mutex::new(Vec::new());
static DROPPED: AtomicU64 = AtomicU64::new(0);

/// The fly's place now: `lap` from 1, `along` in metres. Called by the fly every frame.
pub fn set_place(lap: u32, along: f64) {
    ALONG.store(along.to_bits(), Ordering::Relaxed);
    LAP.store(lap, Ordering::Relaxed);
}

/// The fly ended: frames from now on are not recorded.
pub fn clear_place() {
    LAP.store(0, Ordering::Relaxed);
}

/// A present at `now`, `gap` after the one before. Called by the frame meter.
pub(crate) fn presented(now: Instant, gap: Duration) {
    let lap = LAP.load(Ordering::Relaxed);
    if lap == 0 {
        return;
    }
    let along = f64::from_bits(ALONG.load(Ordering::Relaxed)) as f32;
    let unix_us = SystemTime::now()
        .checked_sub(now.elapsed())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX));
    let gap_us = u32::try_from(gap.as_micros()).unwrap_or(u32::MAX);
    let mut rows = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    if rows.capacity() == 0 {
        rows.reserve(64 * 1024);
    }
    if rows.len() >= KEPT {
        DROPPED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    rows.push(Row { unix_us, gap_us, lap, along });
}

/// Writes the frames recorded so far to `path` (CSV: `unix_s,frame_ms,lap,along_m`) and forgets them.
/// Returns how many rows were written.
pub fn write_frames(path: &Path) -> std::io::Result<usize> {
    let rows = std::mem::take(&mut *ROWS.lock().unwrap_or_else(|e| e.into_inner()));
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(out, "unix_s,frame_ms,lap,along_m")?;
    for r in &rows {
        writeln!(
            out,
            "{}.{:06},{:.3},{},{:.1}",
            r.unix_us / 1_000_000,
            r.unix_us % 1_000_000,
            f64::from(r.gap_us) / 1e3,
            r.lap,
            r.along
        )?;
    }
    let dropped = DROPPED.swap(0, Ordering::Relaxed);
    if dropped > 0 {
        writeln!(out, "# {dropped} frames past the first {KEPT} were not kept")?;
    }
    out.flush()?;
    Ok(rows.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_while_flying_and_writes_csv() {
        let start = Instant::now();
        presented(start, Duration::from_millis(16));
        assert!(ROWS.lock().unwrap().is_empty(), "nothing is recorded with no lap set");
        set_place(2, 123.0);
        presented(Instant::now(), Duration::from_micros(16_667));
        clear_place();
        presented(Instant::now(), Duration::from_millis(16));
        let path = std::env::temp_dir().join(format!("larp-abplace-{}.csv", std::process::id()));
        assert_eq!(write_frames(&path).unwrap(), 1);
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("unix_s,frame_ms,lap,along_m"));
        let row: Vec<&str> = lines.next().unwrap().split(',').collect();
        assert_eq!(&row[1..], ["16.667", "2", "123.0"]);
        assert!(row[0].parse::<f64>().unwrap() > 1.7e9);
    }
}
