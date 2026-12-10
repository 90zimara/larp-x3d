//! The PS5 build's trigger effects as the title builds them, and the
//! DualSense's 11 bytes for each. The kinds and their values (bytes from the
//! object's +0x10) are the PS5 handler's; the encodings are the pad's own.
//! Ported from lobomfz/VIctory-xmem#273 (`pad_effects.rs`, `dualsense.rs`),
//! by way of larp 1.2.0 and larp-frontier RC1 (GPL-3.0-or-later).

/// A trigger effect, as the title describes it (the PS5 build's modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    Off,
    /// Resistance from `position` (0-9) on, `strength` 1-8.
    Feedback {
        position: u8,
        strength: u8,
    },
    /// Resistance between `start` (2-7) and `end` (start+1..=8) that gives way.
    Weapon {
        start: u8,
        end: u8,
        strength: u8,
    },
    /// Vibration from `position` (0-9) on.
    Vibration {
        position: u8,
        amplitude: u8,
        frequency: u8,
    },
    /// Resistance per zone, 0-8 each.
    MultiFeedback([u8; 10]),
    /// Vibration per zone, amplitude 0-8 each, at `frequency` Hz.
    MultiVibration {
        frequency: u8,
        amplitudes: [u8; 10],
    },
    /// Resistance rising (or falling) from `start` to `end`.
    Slope {
        start: u8,
        end: u8,
        start_strength: u8,
        end_strength: u8,
    },
}

/// The controller's 11 bytes for `effect`.
pub(super) fn encode(effect: Trigger) -> [u8; 11] {
    let mut out = [0u8; 11];
    let zones = |out: &mut [u8; 11], mode: u8, strengths: &[u8; 10]| {
        let (mut active, mut force) = (0u16, 0u32);
        for (i, &s) in strengths.iter().enumerate() {
            if s > 0 {
                active |= 1 << i;
                force |= u32::from((s.min(8) - 1) & 7) << (3 * i);
            }
        }
        if active == 0 {
            out[0] = 0x05;
            return;
        }
        out[0] = mode;
        out[1..3].copy_from_slice(&active.to_le_bytes());
        out[3..7].copy_from_slice(&force.to_le_bytes());
    };
    match effect {
        Trigger::Off => out[0] = 0x05,
        Trigger::Feedback { position, strength } => {
            let mut s = [0u8; 10];
            for z in s.iter_mut().skip(usize::from(position.min(9))) {
                *z = strength;
            }
            zones(&mut out, 0x21, &s);
        }
        Trigger::Weapon {
            start,
            end,
            strength,
        } => {
            let (start, end) = (start.clamp(2, 7), end.clamp(start.clamp(2, 7) + 1, 8));
            if strength == 0 {
                out[0] = 0x05;
            } else {
                let mask: u16 = (1 << start) | (1 << end);
                out[0] = 0x25;
                out[1..3].copy_from_slice(&mask.to_le_bytes());
                out[3] = (strength.min(8) - 1) & 7;
            }
        }
        Trigger::Vibration {
            position,
            amplitude,
            frequency,
        } => {
            let mut s = [0u8; 10];
            for z in s.iter_mut().skip(usize::from(position.min(9))) {
                *z = amplitude;
            }
            if frequency == 0 {
                out[0] = 0x05;
            } else {
                zones(&mut out, 0x26, &s);
                if out[0] == 0x26 {
                    out[9] = frequency;
                }
            }
        }
        Trigger::MultiFeedback(s) => zones(&mut out, 0x21, &s),
        Trigger::MultiVibration {
            frequency,
            amplitudes,
        } => {
            if frequency == 0 {
                out[0] = 0x05;
            } else {
                zones(&mut out, 0x26, &amplitudes);
                if out[0] == 0x26 {
                    out[9] = frequency;
                }
            }
        }
        Trigger::Slope {
            start,
            end,
            start_strength,
            end_strength,
        } => {
            let (start, end) = (start.min(8), end.clamp(start.min(8) + 1, 9));
            let slope =
                (f32::from(end_strength) - f32::from(start_strength)) / f32::from(end - start);
            let mut s = [0u8; 10];
            for (i, z) in s.iter_mut().enumerate() {
                let i = i as u8;
                if i >= start {
                    *z = if i <= end {
                        (f32::from(start_strength) + slope * f32::from(i - start)).round() as u8
                    } else {
                        end_strength
                    };
                }
            }
            zones(&mut out, 0x21, &s);
        }
    }
    out
}

/// `effect` at `percent` of its strength (`ds_trigger_strength`): each
/// resistance and amplitude scaled, one that was on staying at least 1.
pub(super) fn scaled(effect: Trigger, percent: u8) -> Trigger {
    if percent >= 100 {
        return effect;
    }
    let s = |v: u8| {
        if v == 0 {
            0
        } else {
            ((u16::from(v) * u16::from(percent) + 50) / 100).max(1) as u8
        }
    };
    match effect {
        Trigger::Off => Trigger::Off,
        Trigger::Feedback { position, strength } => Trigger::Feedback {
            position,
            strength: s(strength),
        },
        Trigger::Weapon {
            start,
            end,
            strength,
        } => Trigger::Weapon {
            start,
            end,
            strength: s(strength),
        },
        Trigger::Vibration {
            position,
            amplitude,
            frequency,
        } => Trigger::Vibration {
            position,
            amplitude: s(amplitude),
            frequency,
        },
        Trigger::MultiFeedback(zones) => Trigger::MultiFeedback(zones.map(s)),
        Trigger::MultiVibration {
            frequency,
            amplitudes,
        } => Trigger::MultiVibration {
            frequency,
            amplitudes: amplitudes.map(s),
        },
        Trigger::Slope {
            start,
            end,
            start_strength,
            end_strength,
        } => Trigger::Slope {
            start,
            end,
            start_strength: s(start_strength),
            end_strength: s(end_strength),
        },
    }
}

/// StrangerIX's trigger knobs (the F10 DualSense page, live; `ds_*` in settings.ini).
mod knobs {
    use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU32};

    pub(super) static RESISTANCE: AtomicBool = AtomicBool::new(true);
    pub(super) static VIBRATION: AtomicBool = AtomicBool::new(true);
    pub(super) static BRAKE_CLICK: AtomicBool = AtomicBool::new(false);
    /// Steps added to the title's shapes in a vehicle, by the vehicle producer's class.
    pub(super) static CLASS: [AtomicI8; 16] = [const { AtomicI8::new(0) }; 16];
    pub(super) static FOOT: AtomicI8 = AtomicI8::new(0);
    /// The comfort share (0.1 to 1) as f32 bits; 1.0 by default.
    pub(super) static COMFORT: AtomicU32 = AtomicU32::new(0x3f80_0000);
}

/// The PS5 build's "Adaptive Triggers Resistance" and "Adaptive Triggers Vibration" (`ds_trigger_resistance`,
/// `ds_trigger_buzz`; on by default).
pub(super) fn set_switches(resistance: Option<bool>, vibration: Option<bool>) {
    use std::sync::atomic::Ordering::Relaxed;
    if let Some(on) = resistance {
        knobs::RESISTANCE.store(on, Relaxed);
    }
    if let Some(on) = vibration {
        knobs::VIBRATION.store(on, Relaxed);
    }
}

/// Steps (-4 to +5) added to the title's shapes in a vehicle of `class` (0 car, 1 plane, 5 bicycle,
/// 7 motorbike, 9 boat).
pub(super) fn set_class_force(class: u8, steps: i8) {
    if let Some(cell) = knobs::CLASS.get(usize::from(class)) {
        cell.store(steps.clamp(-4, 5), std::sync::atomic::Ordering::Relaxed);
    }
}

/// The force on foot (-3 to +4), in proportion to the title's.
pub(super) fn set_foot_force(steps: i8) {
    knobs::FOOT.store(steps.clamp(-3, 4), std::sync::atomic::Ordering::Relaxed);
}

/// The L2 click at 30-50% in a vehicle when the title sends no brake shape (`ds_brake_click`, off by default).
pub(super) fn set_brake_click(on: bool) {
    knobs::BRAKE_CLICK.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The share (0.1 to 1) of every vibration the hand feels (`ds_comfort`): the motors, the haptics and, half
/// as much, the triggers' buzz.
pub(super) fn set_comfort(share: f32) {
    let share = if share.is_finite() { share.clamp(0.1, 1.0) } else { 1.0 };
    knobs::COMFORT.store(share.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub(super) fn comfort() -> f32 {
    f32::from_bits(knobs::COMFORT.load(std::sync::atomic::Ordering::Relaxed))
}

/// Whether the title's trigger rumble levels (`SetRumble`'s) reach the pad: the vibration switch.
pub(super) fn vibration_on() -> bool {
    knobs::VIBRATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// The knobs as they stand, with `percent` the trigger strength (`ds_trigger_strength`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Knobs {
    pub resistance: bool,
    pub vibration: bool,
    pub class: [i8; 16],
    pub foot: i8,
    pub brake_click: bool,
    pub percent: u8,
    pub comfort: f32,
}

impl Knobs {
    pub(super) fn now(percent: u8) -> Knobs {
        Knobs {
            resistance: knobs::RESISTANCE.load(std::sync::atomic::Ordering::Relaxed),
            vibration: vibration_on(),
            class: std::array::from_fn(|i| knobs::CLASS[i].load(std::sync::atomic::Ordering::Relaxed)),
            foot: knobs::FOOT.load(std::sync::atomic::Ordering::Relaxed),
            brake_click: knobs::BRAKE_CLICK.load(std::sync::atomic::Ordering::Relaxed),
            percent,
            comfort: comfort(),
        }
    }
}

#[cfg(test)]
impl Default for Knobs {
    /// The defaults: the console's.
    fn default() -> Knobs {
        Knobs { resistance: true, vibration: true, class: [0; 16], foot: 0, brake_click: false, percent: 100, comfort: 1.0 }
    }
}

/// A force step `s` (1-8) with `add` (-3 to +4) on foot: proportional, up to twice the title's at +4 (a
/// pistol's 2 becomes 4, a rifle's 5 the pad's 8), a quarter at -3. A step that was set stays at least 1.
fn stronger(s: u8, add: i8) -> u8 {
    if s == 0 || add == 0 {
        return s;
    }
    let s = f32::from(s.min(8));
    (s * (1.0 + f32::from(add.clamp(-3, 4)) / 4.0)).round().clamp(1.0, 8.0) as u8
}

/// A force step `s` (1-8) with `add` (-4 to +5) steps more, in a vehicle: the title's car steps are small
/// (its brake point 2-3, its R2 notch 1) and in proportion would hardly grow. A step that was set stays at
/// least 1.
fn added(s: u8, add: i8) -> u8 {
    if s == 0 { 0 } else { (i16::from(s) + i16::from(add)).clamp(1, 8) as u8 }
}

/// A trigger vibration's amplitude at half the comfort cut.
fn soften(a: u8, comfort: f32) -> u8 {
    if a == 0 {
        return 0;
    }
    (f32::from(a) * (0.5 + 0.5 * comfort)).round().clamp(1.0, 8.0) as u8
}

/// The effect the pad gets on `target` (2 L2, 3 R2) for the title's own (`None`: released), in a vehicle of
/// `vehicle`'s class or on foot (StrangerIX, from Darner's PS5 handling): `None` for no effect.
pub(super) fn shaped(title: Option<Trigger>, target: u32, vehicle: Option<u8>, k: &Knobs) -> Option<Trigger> {
    let effect = match vehicle {
        Some(class) => in_vehicle(title, target, class, k),
        None => finish(title?, k.foot, false, k),
    };
    (effect != Trigger::Off).then_some(effect)
}

/// In a vehicle: the title's shapes (its brake point, its speed-limit notch) with the class's added steps;
/// its even light hold as one gets in and out (1 in every zone) as it is; with the brake click, L2 without a
/// shape of the title's gets a step at 30-50% (brake up to it for a clean stop, past it to lock the wheels).
fn in_vehicle(title: Option<Trigger>, target: u32, class: u8, k: &Knobs) -> Trigger {
    let add = k.class.get(usize::from(class)).copied().unwrap_or(0);
    match title {
        Some(Trigger::MultiFeedback(s)) if s.iter().all(|&v| v == s[0]) && s[0] <= 1 => {
            finish(Trigger::MultiFeedback(s), 0, true, k)
        }
        None | Some(Trigger::Off) if target == 2 && k.brake_click => {
            let mut z = [0u8; 10];
            z[3] = added(2, add);
            z[4] = added(3, add);
            finish(Trigger::MultiFeedback(z), 0, true, k)
        }
        None | Some(Trigger::Off) => Trigger::Off,
        Some(e) => finish(e, add, true, k),
    }
}

/// The PS5's resistance and vibration switches, `add` steps (added to each step, or in proportion), then
/// `ds_trigger_strength` ([`scaled`]); a vibration's amplitude at half the comfort cut.
fn finish(effect: Trigger, add: i8, additive: bool, k: &Knobs) -> Trigger {
    use Trigger::*;
    let resistance = matches!(effect, Feedback { .. } | Weapon { .. } | MultiFeedback(_) | Slope { .. });
    let vibration = matches!(effect, Vibration { .. } | MultiVibration { .. });
    if (resistance && !k.resistance) || (vibration && !k.vibration) {
        return Off;
    }
    let up = |s: u8| if additive { added(s, add) } else { stronger(s, add) };
    let stepped = match effect {
        Feedback { position, strength } => Feedback { position, strength: up(strength) },
        Weapon { start, end, strength } => Weapon { start, end, strength: up(strength) },
        MultiFeedback(z) => MultiFeedback(z.map(up)),
        Slope { start, end, start_strength, end_strength } => {
            Slope { start, end, start_strength: up(start_strength), end_strength: up(end_strength) }
        }
        other => other,
    };
    match scaled(stepped, k.percent) {
        Vibration { position, amplitude, frequency } => {
            Vibration { position, amplitude: soften(amplitude, k.comfort), frequency }
        }
        MultiVibration { frequency, amplitudes } => {
            MultiVibration { frequency, amplitudes: amplitudes.map(|a| soften(a, k.comfort)) }
        }
        other => other,
    }
}

/// The trigger effect of `kind` with the values `v` (the object from +0x10),
/// `None` for a kind that is not a trigger's.
pub(super) fn decode(kind: i32, v: &[u8; 16]) -> Option<Trigger> {
    Some(match kind {
        2 => Trigger::Off,
        3 => Trigger::Feedback {
            position: v[0],
            strength: v[1],
        },
        4 => Trigger::Weapon {
            start: v[0],
            end: v[1],
            strength: v[2],
        },
        5 => Trigger::Vibration {
            position: v[0],
            amplitude: v[1],
            frequency: v[2],
        },
        7 => Trigger::MultiFeedback(v[..10].try_into().unwrap()),
        8 => Trigger::Slope {
            start: v[0],
            end: v[1],
            start_strength: v[2],
            end_strength: v[3],
        },
        9 => Trigger::MultiVibration {
            frequency: v[0],
            amplitudes: v[1..11].try_into().unwrap(),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_encodings() {
        assert_eq!(encode(Trigger::Off), [5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        // Weapon from 2 to 6 at full strength: the bytes tested on a pad.
        assert_eq!(
            encode(Trigger::Weapon {
                start: 2,
                end: 6,
                strength: 8
            }),
            [0x25, 0x44, 0x00, 0x07, 0, 0, 0, 0, 0, 0, 0]
        );
        // Vibration from zone 4, amplitude 8, 30 Hz: zones 4-9, 7 in each.
        let v = encode(Trigger::Vibration {
            position: 4,
            amplitude: 8,
            frequency: 30,
        });
        let force: u32 = (4..10).map(|z| 7u32 << (3 * z)).sum();
        assert_eq!(v[..3], [0x26, 0xf0, 0x03]);
        assert_eq!(u32::from_le_bytes(v[3..7].try_into().unwrap()), force);
        assert_eq!(v[9], 30);
        // Feedback from zone 5 at strength 3.
        let f = encode(Trigger::Feedback {
            position: 5,
            strength: 3,
        });
        assert_eq!(f[0], 0x21);
        assert_eq!(u16::from_le_bytes([f[1], f[2]]), 0b11_1110_0000);
        assert_eq!(
            u32::from_le_bytes(f[3..7].try_into().unwrap()),
            (5..10).map(|z| 2u32 << (3 * z)).sum()
        );
        // Per zone, as the title's multi-position effects send it.
        let m = encode(Trigger::MultiFeedback([0, 0, 0, 0, 0, 0, 2, 3, 2, 2]));
        assert_eq!(u16::from_le_bytes([m[1], m[2]]), 0b11_1100_0000);
        assert_eq!(encode(Trigger::MultiFeedback([0; 10]))[0], 0x05);
        // Vibration per zone: zones 7 and 8 at amplitudes 2 and 8, 40 Hz.
        let mv = encode(Trigger::MultiVibration {
            frequency: 40,
            amplitudes: [0, 0, 0, 0, 0, 0, 0, 2, 8, 0],
        });
        assert_eq!(mv[..3], [0x26, 0x80, 0x01]);
        assert_eq!(
            u32::from_le_bytes(mv[3..7].try_into().unwrap()),
            (1 << 21) | (7 << 24)
        );
        assert_eq!(mv[9], 40);
        assert_eq!(
            encode(Trigger::MultiVibration {
                frequency: 0,
                amplitudes: [8; 10]
            })[0],
            0x05
        );
        // A slope from 1 to 8 over zones 0-7.
        let s = encode(Trigger::Slope {
            start: 0,
            end: 7,
            start_strength: 1,
            end_strength: 8,
        });
        assert_eq!(u16::from_le_bytes([s[1], s[2]]), 0x3ff);
        assert_eq!(s[3] & 7, 0);
    }

    #[test]
    fn strength_scales_and_keeps_an_effect_on() {
        let w = Trigger::Weapon {
            start: 2,
            end: 6,
            strength: 8,
        };
        assert_eq!(scaled(w, 100), w);
        assert_eq!(
            scaled(w, 50),
            Trigger::Weapon {
                start: 2,
                end: 6,
                strength: 4
            }
        );
        // A weak effect stays on at the lowest strength; a zone that was off stays off.
        assert_eq!(
            scaled(Trigger::MultiFeedback([0, 1, 8, 0, 0, 0, 0, 0, 0, 2]), 25),
            Trigger::MultiFeedback([0, 1, 2, 0, 0, 0, 0, 0, 0, 1])
        );
        assert_eq!(scaled(Trigger::Off, 25), Trigger::Off);
        // Scaled, the effect still encodes as the pad's form, with the lower force.
        assert_eq!(encode(scaled(w, 50))[3], 3);
    }

    #[test]
    fn the_knobs_shape_the_titles_effects() {
        let k = Knobs::default();
        let rifle = Trigger::Weapon { start: 2, end: 6, strength: 5 };
        // At the defaults, on foot and in a vehicle, the title's effect as it is.
        assert_eq!(shaped(Some(rifle), 3, None, &k), Some(rifle));
        assert_eq!(shaped(Some(rifle), 3, Some(0), &k), Some(rifle));
        assert_eq!(shaped(None, 2, Some(0), &k), None);
        // On foot +4: double, up to the pad's 8; -3 a quarter, at least 1.
        let foot = Knobs { foot: 4, ..k };
        assert_eq!(shaped(Some(rifle), 3, None, &foot), Some(Trigger::Weapon { start: 2, end: 6, strength: 8 }));
        let light = Knobs { foot: -3, ..k };
        assert_eq!(shaped(Some(rifle), 3, None, &light), Some(Trigger::Weapon { start: 2, end: 6, strength: 1 }));
        // Cars +5: steps added to the brake point, not to the even entry hold.
        let mut cars = k;
        cars.class[0] = 5;
        let brake = Trigger::MultiFeedback([0, 0, 0, 2, 3, 5, 5, 3, 2, 2]);
        assert_eq!(
            shaped(Some(brake), 2, Some(0), &cars),
            Some(Trigger::MultiFeedback([0, 0, 0, 7, 8, 8, 8, 8, 7, 7]))
        );
        let entry = Trigger::MultiFeedback([1; 10]);
        assert_eq!(shaped(Some(entry), 2, Some(0), &cars), Some(entry));
        // A boat (class 9) keeps its own +0.
        assert_eq!(shaped(Some(brake), 2, Some(9), &cars), Some(brake));
        // The brake click on L2 alone, where the title sends nothing.
        let click = Knobs { brake_click: true, ..k };
        assert_eq!(
            shaped(None, 2, Some(0), &click),
            Some(Trigger::MultiFeedback([0, 0, 0, 2, 3, 0, 0, 0, 0, 0]))
        );
        assert_eq!(shaped(None, 3, Some(0), &click), None);
        assert_eq!(shaped(None, 2, None, &click), None);
    }

    #[test]
    fn the_switches_strength_and_comfort_apply() {
        let k = Knobs::default();
        let rifle = Trigger::Weapon { start: 2, end: 6, strength: 8 };
        let buzz = Trigger::Vibration { position: 0, amplitude: 8, frequency: 30 };
        assert_eq!(shaped(Some(rifle), 3, None, &Knobs { resistance: false, ..k }), None);
        assert_eq!(shaped(Some(buzz), 3, None, &Knobs { resistance: false, ..k }), Some(buzz));
        assert_eq!(shaped(Some(buzz), 3, None, &Knobs { vibration: false, ..k }), None);
        // `ds_trigger_strength` still scales.
        assert_eq!(
            shaped(Some(rifle), 3, None, &Knobs { percent: 50, ..k }),
            Some(Trigger::Weapon { start: 2, end: 6, strength: 4 })
        );
        // Comfort 50%: the buzz at three quarters.
        assert_eq!(
            shaped(Some(buzz), 3, None, &Knobs { comfort: 0.5, ..k }),
            Some(Trigger::Vibration { position: 0, amplitude: 6, frequency: 30 })
        );
    }

    #[test]
    fn title_kinds_decode() {
        let mut v = [0u8; 16];
        v[..3].copy_from_slice(&[2, 6, 8]);
        assert_eq!(
            decode(4, &v),
            Some(Trigger::Weapon {
                start: 2,
                end: 6,
                strength: 8
            })
        );
        let mut mv = [0u8; 16];
        mv[0] = 30;
        mv[8] = 4;
        mv[9] = 8;
        assert_eq!(
            decode(9, &mv),
            Some(Trigger::MultiVibration {
                frequency: 30,
                amplitudes: [0, 0, 0, 0, 0, 0, 0, 4, 8, 0]
            })
        );
        assert_eq!(decode(2, &v), Some(Trigger::Off));
        assert_eq!(decode(0, &v), None);
    }
}
