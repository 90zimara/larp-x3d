//! The puzzle drag of controls.ini (`left_stick_drag`, `right_stick_drag`, `stick_drag_range`),
//! after larpcity's (release/v1.3.0 f2d29fea, `modules/gameinput/mouse.rs`, GPL-3.0): while a
//! drag key is held the mouse places that stick, which stays where the mouse leaves it (the
//! slide, drag, turn and dial puzzles; a puzzle showing the R stick wants the right one); let
//! go, the stick centres. The camera does not turn meanwhile (`mouse.rs` keeps the motion).

/// Mouse counts from the centre to a full stick by default (about half an inch at 800 DPI).
pub(super) const DEFAULT_RANGE: f32 = 400.0;
/// The game's stick dead zone, cleared radially (as the mouse look's curve does), so a short
/// drag already gives its direction.
const DEAD_ZONE: f32 = 0.24;
/// A drag shorter than this (stick units) leaves the stick centred.
const REST: f32 = 0.02;

/// `stick_drag_range` (`LARP_STICK_DRAG_RANGE`): counts to a full stick, 50 - 5000, 400 unless said.
pub(super) fn range(value: Option<&str>) -> f32 {
    value.and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).map_or(DEFAULT_RANGE, |v| v.clamp(50.0, 5000.0))
}

/// The stick's place after `dx`, `dy` mouse counts: `range` counts a full stick, the mouse up the
/// stick up (unless `invert_y`), within the unit circle: circling the mouse turns it round the rim.
fn step([x, y]: [f32; 2], dx: f32, dy: f32, range: f32, invert_y: bool) -> [f32; 2] {
    let y_sign = if invert_y { 1.0 } else { -1.0 };
    super::binds::within_circle([x + dx / range, y + dy * y_sign / range])
}

/// What the game is given for a place: centred while short, else its direction with its length
/// lifted past the dead zone.
fn output([x, y]: [f32; 2]) -> [f32; 2] {
    let len = x.hypot(y);
    if len < REST {
        return [0.0, 0.0];
    }
    let out = DEAD_ZONE + (1.0 - DEAD_ZONE) * len.min(1.0);
    [x / len * out, y / len * out]
}

/// Where each drag has put its stick (left, right; `None`: not held).
#[derive(Debug, Default)]
pub(super) struct Drag {
    places: [Option<[f32; 2]>; 2],
}

impl Drag {
    pub(super) const fn new() -> Drag {
        Drag { places: [None, None] }
    }

    /// A poll: which drags are `held` (left, right) and the mouse's counts since the last. The sticks
    /// they place (`None`: that drag is not held). A hold starts at the centre.
    pub(super) fn advance(&mut self, held: [bool; 2], dx: f32, dy: f32, range: f32, invert_y: bool) -> [Option<[f32; 2]>; 2] {
        let mut out = [None, None];
        for (i, place) in self.places.iter_mut().enumerate() {
            let from = place.unwrap_or([0.0, 0.0]);
            *place = held[i].then(|| step(from, dx, dy, range, invert_y));
            out[i] = place.map(output);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_holds_its_place_and_turns_round_the_rim() {
        let range = 400.0;
        // 200 counts right: half a stick, kept while the mouse rests.
        let p = step([0.0, 0.0], 200.0, 0.0, range, false);
        assert!((p[0] - 0.5).abs() < 1e-6 && p[1] == 0.0);
        assert_eq!(step(p, 0.0, 0.0, range, false), p);
        // The mouse up (counts below 0) is the stick up; invert_y turns it over.
        assert!(step([0.0, 0.0], 0.0, -400.0, range, false)[1] > 0.99);
        assert!(step([0.0, 0.0], 0.0, -400.0, range, true)[1] < -0.99);
        // Past the rim it stays on the circle and turns with the mouse.
        let rim = step([0.0, 0.0], 4000.0, 0.0, range, false);
        assert!((rim[0] - 1.0).abs() < 1e-6);
        let turned = step(rim, 0.0, -400.0, range, false);
        assert!((turned[0].hypot(turned[1]) - 1.0).abs() < 1e-5 && turned[1] > 0.5);
        // A short drag rests; a longer one clears the dead zone with its angle kept.
        assert_eq!(output([0.01, 0.0]), [0.0, 0.0]);
        let o = output([0.1, 0.1]);
        assert!((o[0] - o[1]).abs() < 1e-6 && o[0].hypot(o[1]) > DEAD_ZONE);
        assert!((output([1.0, 0.0])[0] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_drag_centres_on_release_and_starts_at_the_centre() {
        let mut d = Drag::new();
        assert_eq!(d.advance([false, false], 50.0, 0.0, 400.0, false), [None, None]);
        assert!(d.advance([false, true], 400.0, 0.0, 400.0, false)[1].is_some());
        let [left, right] = d.advance([false, true], 0.0, 0.0, 400.0, false);
        let right = right.unwrap();
        assert!(left.is_none() && (right[0] - 1.0).abs() < 1e-5 && right[1] == 0.0, "held where the mouse left it");
        assert_eq!(d.advance([false, false], 50.0, 0.0, 400.0, false), [None, None]);
        assert_eq!(d.advance([true, true], 0.0, 0.0, 400.0, false), [Some([0.0, 0.0]); 2], "a new hold starts centred");
    }

    #[test]
    fn the_range_is_held_within_its_bounds() {
        assert_eq!((range(None), range(Some("x")), range(Some(" 800 "))), (400.0, 400.0, 800.0));
        assert_eq!((range(Some("10")), range(Some("9000"))), (50.0, 5000.0));
    }
}
