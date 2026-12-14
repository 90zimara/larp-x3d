//! The pause menu's "Exit Game" (build 1.0.2.1; larpcity/larp #613 by
//! muhammed-aksoy, GPL-3.0-or-later). On by default since 1.3 RC4.1 (owner):
//! the settings' `exit_game = off` (its menu row, read at the start) or
//! `LARP_EXIT_GAME=0` leaves it to the title. Build 1.0.2.1 only: on any other
//! build the hook is never placed and the interface file never patched.
//!
//! The title's interface has a whole quit path: the Game page's Exit item, a
//! "Quit Game" warning, then a `StateDispatchScriptEvent` that sends the
//! scripts `EXIT_GAME`. A console has nowhere to quit to, so there the scripts
//! load the last save again. Here the event ends the title the way the
//! window's close button does (`lifecycle::end_title`: suspended, the pipeline
//! cache saved, then the process ends), and the scripts never get it.
//!
//! How: that state's enter function (slot 8 of its vtable) builds the event
//! from the state and hands the state's hash (`+0x20`) to the script event
//! manager. The slot gets ours, which ends the title for `EXIT_GAME` and calls
//! the title's function for every other event (Store, Photo Mode, New Game).
//!
//! The item itself shows only while `pause_menu.DataProvider.ExitGameVisible`
//! is true, which a console build never sets. That binding is text in the
//! pause menu's interface file (`pause_menu/screens/root/pause_menu_main`),
//! which the title reads through DirectStorage: when an inflated read holds
//! the Exit item's binding exactly as the file has it (the length-prefixed
//! path, then `PREFAB_List_Item_Exit`), [`patch_inflated`] makes it bind to
//! `SavingAvailable` (as long a name), so the item shows whenever the game can
//! be saved, as Save does. Those 15 bytes in memory are all that changes, and
//! only once the slot is ours.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const PREFERRED: usize = 0x1_4000_0000;
/// `StateDispatchScriptEvent`'s vtable, slot 8 (RVA).
const SLOT: usize = 0x062f_1010;
/// The function that slot holds: builds the event and dispatches it (RVA).
const ENTER: usize = 0x027d_d320;
/// `push rsi; push rdi; sub rsp,38h; lea rdi,[rsp+20h]`.
const ENTER_PROLOGUE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x8D, 0x7C, 0x24, 0x20];
/// Where the state keeps the event's hash.
const HASH_AT: usize = 0x20;
/// joaat("EXIT_GAME").
const EXIT_GAME: u32 = 0xF352_993A;
/// The Exit item's binding as the interface file holds it: a string (`fd ff`,
/// length with its NUL), the item's other fields, then the item's name.
const EXIT_BINDING: &[u8] = b"\xfd\xff\x28\x00\x00\x00pause_menu.DataProvider.ExitGameVisible\x00\
\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\x0e\x00\x00\x00\x00\x00\x00\x00\
\xfd\xff\x16\x00\x00\x00PREFAB_List_Item_Exit";
/// Where `ExitGameVisible` starts in it, and what it becomes.
const NAME_AT: usize = 6 + "pause_menu.DataProvider.".len();
const BOUND_TO: &[u8; 15] = b"SavingAvailable";
/// The largest inflated read looked at: the title reads its archives' files
/// in chunks of 64 KiB.
const LOOKED_AT: usize = 0x1_0000;

/// The slot is ours: the item may be shown.
static ON: AtomicBool = AtomicBool::new(false);
/// The title's enter function.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

type Enter = unsafe extern "system" fn(*mut u8);

/// Whether Exit Game is wanted, and whether that was asked (`LARP_EXIT_GAME`, else the settings'
/// `exit_game`) rather than the default.
fn wanted() -> (bool, bool) {
    let text = std::env::var("LARP_EXIT_GAME").ok().or_else(|| crate::settings::chosen("exit_game").map(str::to_owned));
    wanted_by(text.as_deref())
}

/// [`wanted`] from the text asked (`None`: default). On by default since 1.3 RC4.1 (owner: "have the
/// exit game button on by default"); `0`, `off`, `false` or `no` turns it off.
fn wanted_by(text: Option<&str>) -> (bool, bool) {
    match text.map(|t| t.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "default") => (true, false),
        Some("0" | "off" | "false" | "no") => (false, true),
        Some(_) => (true, true),
    }
}

#[cfg(test)]
#[test]
fn exit_game_is_on_unless_turned_off() {
    assert_eq!(wanted_by(None), (true, false));
    assert_eq!(wanted_by(Some("default")), (true, false));
    assert_eq!(wanted_by(Some("on")), (true, true));
    assert_eq!(wanted_by(Some("1")), (true, true));
    assert_eq!(wanted_by(Some(" OFF ")), (false, true));
    assert_eq!(wanted_by(Some("0")), (false, true));
}

unsafe extern "system" fn entered(state: *mut u8) {
    // SAFETY: the title calls slot 8 with its state object, which holds the hash at +0x20.
    let hash = unsafe { state.add(HASH_AT).cast::<u32>().read_unaligned() };
    if hash == EXIT_GAME {
        tracing::info!("pause menu: Exit Game chosen; ending the title as its window's close button does");
        crate::modules::lifecycle::end_title("Exit Game in the pause menu", Box::new(|| {}));
        return;
    }
    // SAFETY: the function the slot held, called as the title would have.
    unsafe { std::mem::transmute::<usize, Enter>(ORIGINAL.load(Ordering::Acquire))(state) }
}

/// Puts [`entered`] in the slot when asked for and the image is build 1.0.2.1
/// (`blake3_hex`, and the slot holds the expected function with its prologue).
///
/// # Safety
/// `base` is the mapped, relocated title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    let (on, asked) = wanted();
    if !on {
        return;
    }
    if blake3_hex != crate::mouselook::BUILD {
        // On by default: a warning only where it was asked for.
        if asked {
            tracing::warn!("pause menu: Exit Game is for game build 1.0.2.1 only; left to the title");
        } else {
            tracing::info!("pause menu: Exit Game (on by default) is for game build 1.0.2.1 only; left to the title");
        }
        return;
    }
    let slot = (base + SLOT) as *mut usize;
    // SAFETY: the caller's promise; both RVAs lie inside the image of this build.
    let (held, prologue) =
        unsafe { (slot.read_unaligned(), std::slice::from_raw_parts((base + ENTER) as *const u8, ENTER_PROLOGUE.len())) };
    if held != base + ENTER || prologue != ENTER_PROLOGUE {
        tracing::warn!(
            held = format_args!("{:#x}", held.wrapping_sub(base) + PREFERRED),
            "pause menu: the script event state differs; Exit Game is left to the title"
        );
        return;
    }
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0u32;
    // SAFETY: one pointer-sized slot of the image's read-only data.
    if unsafe { VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) } == 0 {
        tracing::warn!("pause menu: the script event state's slot could not be made writable; Exit Game is left to the title");
        return;
    }
    ORIGINAL.store(held, Ordering::Release);
    // SAFETY: the slot is writable now; no title thread runs yet.
    unsafe {
        slot.write_unaligned(entered as Enter as usize);
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
    ON.store(true, Ordering::Release);
    tracing::info!(slot = format_args!("{:#x}", PREFERRED + SLOT), "pause menu: Exit Game ends the title (exit_game)");
}

/// Makes the Exit item bind to `SavingAvailable` when `out`, an inflated
/// DirectStorage read, holds its binding exactly as the interface file does.
pub fn patch_inflated(out: &mut [u8]) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if bind_exit(out) {
        tracing::info!("pause menu: the Game page shows its Exit item (ExitGameVisible bound to SavingAvailable)");
    }
}

/// For other modules' tests: turns [`patch_inflated`] on or off (as
/// [`install`] does) and gives the binding it rewrites.
#[cfg(test)]
pub(crate) fn for_tests(on: bool) -> &'static [u8] {
    ON.store(on, Ordering::Release);
    EXIT_BINDING
}

/// The rewrite of [`patch_inflated`]; whether the binding was found.
fn bind_exit(out: &mut [u8]) -> bool {
    if out.len() < EXIT_BINDING.len() || out.len() > LOOKED_AT {
        return false;
    }
    // One finder for the one pattern: a vectorised substring search instead of
    // a `memcmp` at every offset of every inflated chunk (the first match, as
    // `windows().position()` gave).
    static FINDER: std::sync::LazyLock<memchr::memmem::Finder<'static>> =
        std::sync::LazyLock::new(|| memchr::memmem::Finder::new(EXIT_BINDING));
    let Some(at) = FINDER.find(out) else {
        return false;
    };
    out[at + NAME_AT..][..BOUND_TO.len()].copy_from_slice(BOUND_TO);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exit_binding_is_rewritten_in_place_and_nothing_else() {
        let mut read = b"head".to_vec();
        read.extend_from_slice(EXIT_BINDING);
        read.extend_from_slice(b"tail");
        let before = read.clone();
        assert!(bind_exit(&mut read));
        assert_eq!(read.len(), before.len());
        let name = 4 + NAME_AT;
        assert_eq!(&read[name..name + 15], BOUND_TO);
        assert_eq!(read[..name], before[..name]);
        assert_eq!(read[name + 15..], before[name + 15..]);
        // Already rewritten, or another file: left alone.
        assert!(!bind_exit(&mut read));
        assert!(!bind_exit(&mut b"nothing to see".to_vec()));
    }

    /// The search as it was before `memmem`: the reference the new one must match.
    fn bind_exit_naive(out: &mut [u8]) -> bool {
        if out.len() < EXIT_BINDING.len() || out.len() > LOOKED_AT {
            return false;
        }
        let Some(at) = out.windows(EXIT_BINDING.len()).position(|w| w == EXIT_BINDING) else {
            return false;
        };
        out[at + NAME_AT..][..BOUND_TO.len()].copy_from_slice(BOUND_TO);
        true
    }

    /// xorshift64*: deterministic bytes without a dependency.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        /// Mostly bytes of the pattern, so near misses are common.
        fn bytes(&mut self, len: usize) -> Vec<u8> {
            (0..len)
                .map(|_| match self.below(4) {
                    0 => self.next() as u8,
                    _ => EXIT_BINDING[self.below(EXIT_BINDING.len())],
                })
                .collect()
        }
    }

    fn agree(case: &[u8]) {
        let (mut new, mut old) = (case.to_vec(), case.to_vec());
        assert_eq!(bind_exit(&mut new), bind_exit_naive(&mut old), "len {}", case.len());
        assert_eq!(new, old, "len {}", case.len());
    }

    #[test]
    fn memmem_matches_the_naive_search() {
        let n = EXIT_BINDING.len();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        // Sizes around the limits: shorter than the pattern, exactly it, the
        // largest looked at and one past it.
        for len in [0, 1, n - 1, n, n + 1, 2 * n - 1, 2 * n, LOOKED_AT - 1, LOOKED_AT, LOOKED_AT + 1] {
            let base = rng.bytes(len);
            agree(&base);
            // The pattern at the start, at the end and both (first one wins).
            if len >= n {
                let mut at_start = base.clone();
                at_start[..n].copy_from_slice(EXIT_BINDING);
                agree(&at_start);
                let mut at_end = base.clone();
                at_end[len - n..].copy_from_slice(EXIT_BINDING);
                agree(&at_end);
                let mut both = at_start.clone();
                both[len - n..].copy_from_slice(EXIT_BINDING);
                agree(&both);
            }
        }
        // Random reads with 0-3 copies dropped in at random offsets, overlapping
        // each other or cut short by a later copy, and truncated copies.
        for _ in 0..3000 {
            let len = match rng.below(3) {
                0 => rng.below(4 * n),
                1 => rng.below(LOOKED_AT + 2),
                _ => LOOKED_AT - rng.below(2 * n),
            };
            let mut case = rng.bytes(len);
            for _ in 0..rng.below(4) {
                if len == 0 {
                    break;
                }
                let at = rng.below(len);
                let take = (len - at).min(n);
                // Sometimes only a prefix of the pattern (a near miss).
                let take = if rng.below(3) == 0 { rng.below(take + 1) } else { take };
                case[at..at + take].copy_from_slice(&EXIT_BINDING[..take]);
            }
            agree(&case);
        }
        // A 64 KiB read without the pattern and one where it ends on the last byte.
        let empty = vec![0u8; LOOKED_AT];
        agree(&empty);
        let mut last = empty.clone();
        last[LOOKED_AT - n..].copy_from_slice(EXIT_BINDING);
        agree(&last);
        let mut copy = last.clone();
        assert!(bind_exit(&mut copy));
    }

    #[test]
    fn the_name_it_becomes_is_as_long() {
        assert_eq!(BOUND_TO.len(), "ExitGameVisible".len());
        assert_eq!(&EXIT_BINDING[NAME_AT..NAME_AT + 15], b"ExitGameVisible");
    }
}
