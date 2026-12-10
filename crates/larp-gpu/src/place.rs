//! The shared place service of the Atlas mid-layer: where the player is, in
//! which cell, whether in a vehicle, and the point ahead a vehicle will be
//! at, for the mid-layer's texture budget (`crate::texplaces`) and the
//! texture links (`crate::texlinks`). Only while one of them is on
//! ([`wanted`]); nothing is published otherwise.
//!
//! The position is read by the pipeline chunks' thread (it owns the title's
//! addresses; `pipeline::chunks`, or a thread of its own there with the
//! chunks off) and handed here with [`publish`] about four times a second;
//! this module keeps the smoothed velocity, the point ahead ([`lead_of`]), the
//! cell and a **generation** that changes whenever the player's cell, the
//! vehicle flag or the lead's cell changes: users that cache work by place
//! (the budget's drop order) redo it only then.
//!
//! Cells are the chunks' cells: 25 m x 25 m horizontally, 8 m high.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// A cell's horizontal side, m.
pub(crate) const CELL_XY: f32 = 25.0;
/// A cell's height, m.
pub(crate) const CELL_Z: f32 = 8.0;

/// A cell of the world: x, y (25 m), z (8 m).
pub(crate) type Cell = (i32, i32, i32);

/// The cell `p` lies in.
pub(crate) fn cell_of(p: [f32; 3]) -> Cell {
    ((p[0] / CELL_XY).floor() as i32, (p[1] / CELL_XY).floor() as i32, (p[2] / CELL_Z).floor() as i32)
}

/// The horizontal cell (x, y) `p` lies in.
pub(crate) fn cell_xy(p: [f32; 3]) -> (i32, i32) {
    ((p[0] / CELL_XY).floor() as i32, (p[1] / CELL_XY).floor() as i32)
}

/// Horizontal distance from the middle of cell (x, y) to `p`, m.
pub(crate) fn to_cell(c: (i32, i32), p: [f32; 2]) -> f32 {
    let mx = c.0 as f32 * CELL_XY + CELL_XY / 2.0;
    let my = c.1 as f32 * CELL_XY + CELL_XY / 2.0;
    (mx - p[0]).hypot(my - p[1])
}

/// The keep range, m: what is within it is "here" for every part (the
/// pipelines' release range, the textures' near ring).
pub(crate) fn keep_m(car: bool) -> f32 {
    if car { 400.0 } else { 300.0 }
}

/// Seconds of travel the point ahead looks.
const LEAD_S: f32 = 6.0;
/// The farthest the point ahead goes, m.
const LEAD_MAX: f32 = 250.0;

/// Where the player is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Now {
    pub pos: [f32; 3],
    pub car: bool,
    /// The point ahead, from the player (m), none on foot or slow.
    pub lead: Option<[f32; 2]>,
    pub cell: Cell,
    pub lead_cell: Option<Cell>,
}

impl Now {
    /// The point ahead in world coordinates.
    pub fn ahead(&self) -> Option<[f32; 2]> {
        self.lead.map(|l| [self.pos[0] + l[0], self.pos[1] + l[1]])
    }
}

struct State {
    now: Option<Now>,
    vel: [f32; 2],
    vel_at: Option<([f32; 3], Instant)>,
}

static STATE: Mutex<State> = Mutex::new(State { now: None, vel: [0.0; 2], vel_at: None });
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Whether the point ahead is on (`LARP_CHUNKS_LEAD=0` turns it off).
fn lead_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_CHUNKS_LEAD").map_or(true, |v| v.trim() != "0"))
}

/// Where a vehicle will be in [`LEAD_S`] seconds at `vel` (m/s), from the
/// player. None on foot, below 5 m/s, and with `LARP_CHUNKS_LEAD=0`.
fn lead_of(car: bool, vel: [f32; 2]) -> Option<[f32; 2]> {
    let speed = vel[0].hypot(vel[1]);
    if !lead_on() || !car || speed < 5.0 {
        return None;
    }
    let len = (speed * LEAD_S).min(LEAD_MAX);
    Some([vel[0] / speed * len, vel[1] / speed * len])
}

/// The position just read (none: not readable, menu, loading).
pub(crate) fn publish(got: Option<([f32; 3], bool)>) {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((p, car)) = got else {
        if s.now.take().is_some() {
            GENERATION.fetch_add(1, Relaxed);
        }
        s.vel_at = None;
        return;
    };
    let t = Instant::now();
    match s.vel_at {
        Some((q, at)) if t.duration_since(at).as_millis() >= 500 => {
            let dt = t.duration_since(at).as_secs_f32();
            let v = [(p[0] - q[0]) / dt, (p[1] - q[1]) / dt];
            // A jump (a load, a teleport): no heading from it.
            s.vel = if v[0].hypot(v[1]) > 120.0 { [0.0; 2] } else { [s.vel[0] * 0.5 + v[0] * 0.5, s.vel[1] * 0.5 + v[1] * 0.5] };
            s.vel_at = Some((p, t));
        }
        None => s.vel_at = Some((p, t)),
        _ => {}
    }
    let lead = lead_of(car, s.vel);
    let now = Now {
        pos: p,
        car,
        lead,
        cell: cell_of(p),
        lead_cell: lead.map(|l| cell_of([p[0] + l[0], p[1] + l[1], p[2]])),
    };
    let moved = s.now.is_none_or(|o| o.cell != now.cell || o.car != now.car || o.lead_cell != now.lead_cell);
    s.now = Some(now);
    if moved {
        GENERATION.fetch_add(1, Relaxed);
    }
    drop(s);
    // `LARP_MIDLAYER_BUDGET=atlas`: the drop order is made here, off the handles' lock.
    crate::texplaces::tick();
}

/// Where the player is now (none before a position was read, or at the menu).
pub(crate) fn now() -> Option<Now> {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).now
}

/// The player's position and whether in a vehicle.
pub(crate) fn player() -> Option<([f32; 3], bool)> {
    now().map(|n| (n.pos, n.car))
}

/// Changes whenever the player's cell, the vehicle flag or the lead's cell does.
pub(crate) fn generation() -> u64 {
    GENERATION.load(Relaxed)
}

/// Whether a part other than the pipeline chunks needs the position: the
/// position thread runs for them too.
pub(crate) fn wanted() -> bool {
    crate::texplaces::on() || crate::texlinks::on()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_and_distances() {
        assert_eq!(cell_of([-1.0, 26.0, 9.0]), (-1, 1, 1));
        assert_eq!(cell_xy([-1.0, 26.0, 9.0]), (-1, 1));
        assert!((to_cell((0, 0), [12.5, 12.5])).abs() < 1e-4);
        let n = Now { pos: [0.0, 0.0, 0.0], car: true, lead: Some([1000.0, 0.0]), cell: (0, 0, 0), lead_cell: None };
        // The point ahead lies in the cell 40 to the east.
        assert!(to_cell((40, 0), n.ahead().unwrap()) < 20.0);
    }

    #[test]
    fn lead_needs_a_vehicle_and_speed() {
        assert!(lead_of(false, [20.0, 0.0]).is_none());
        assert!(lead_of(true, [2.0, 0.0]).is_none());
        let l = lead_of(true, [100.0, 0.0]).unwrap();
        assert!((l[0] - LEAD_MAX).abs() < 1e-3);
    }
}
