//! Upload memory for bytes the CPU sends to buffers in the card's memory.
//! A user cuts a piece of `n` bytes, writes the bytes into it, and queues a
//! copy out of it; the submission that takes the copy marks the piece taken
//! by its number. Pieces are cut from arenas of [`ARENA`] bytes, and an arena
//! is cut from again once nothing waits in it and the highest submission
//! that took a piece of it has finished. A piece of more than
//! [`ARENA_PIECE_MOST`] bytes is an upload buffer of its own, which the
//! caller retires once its copy is on a queue.
//!
//! Each user keeps its own [`Staging`] behind its own lock (the buffer
//! objects' uploads, `crate::shadow`; the fed heap, `crate::heapfeed`): the
//! arenas are written only under it.
//!
//! The lock protects the arenas; the host's call that makes upload memory is
//! made with no lock held, since the submitting thread waits for the users'
//! locks. So [`Staging::cut`] never makes memory: where no arena has room
//! and none is free, or the piece is a buffer of its own, it says what is
//! wanted ([`Want`]). The user lets its lock go, has it made
//! ([`Want::make`]), takes the lock again and cuts the piece from what was
//! made ([`Staging::cut_with`]). Arenas are only ever added: one made by a
//! thread that another thread's arena overtook meanwhile is a spare.
//!
//! What the users keep for it: a piece's bytes are read and its copy queued
//! in one section of the user's lock, the cut included, so that a later
//! copy holds later bytes whichever threads make them.

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::host;

/// Bytes of an upload arena ([`arena`]).
const ARENA: u64 = 16 << 20;
/// [`ARENA`] with `LARP_SUBMIT_TRIMS=1`: as a heap of placed buffers (`crate::heaps`), so
/// arenas still place cleanly (PR #272).
const ARENA_TRIMS: u64 = 32 << 20;

/// Bytes of an upload arena: [`ARENA`], or [`ARENA_TRIMS`] with `LARP_SUBMIT_TRIMS=1`.
fn arena() -> u64 {
    if crate::perf_flags::submit_trims() { ARENA_TRIMS } else { ARENA }
}
/// Spare upload arenas idle this long are given back ([`Staging::trim`]).
const IDLE_MS: u64 = 5_000;

/// `LARP_UPLOAD_TRIM=1` (off by default): spare upload arenas no upload has
/// used for 5 s are given back once a second (`crate::host`'s sweep). From
/// larp frontier RC1 (after DelusionFix 1.4.0).
pub(crate) fn trim_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_UPLOAD_TRIM").is_some_and(|v| v == "1");
        tracing::info!(on, "upload arenas idle 5 s given back (LARP_UPLOAD_TRIM)");
        on
    })
}
/// An upload of more than this gets a buffer of its own ([`arena_piece_most`]).
const ARENA_PIECE_MOST: u64 = 4 << 20;

/// [`ARENA_PIECE_MOST`], or 16 MiB with `LARP_SUBMIT_TRIMS=1` (fewer upload buffers of their
/// own, PR #272).
fn arena_piece_most() -> u64 {
    if crate::perf_flags::submit_trims() { 16 << 20 } else { ARENA_PIECE_MOST }
}

/// Upload memory cut for one upload: the CPU writes the piece, and the
/// copy of the submission that takes it reads it.
pub(crate) struct Piece {
    pub(crate) buffer: ID3D12Resource,
    /// Where the piece begins in `buffer`.
    pub(crate) offset: u64,
    /// Where the CPU writes it (`buffer`'s mapping at `offset`).
    pub(crate) data: *mut u8,
    /// The arena it was cut from; none for a buffer of its own.
    pub(crate) arena: Option<usize>,
}

/// Once a second (`crate::host`'s sweep): with `LARP_UPLOAD_TRIM`, the
/// upload arenas idle for 5 s given back.
pub(crate) fn sweep(finished: u64, now: u64) {
    if trim_on() {
        crate::shadow::trim_uploads(finished, now);
        crate::heapfeed::trim_uploads(finished, now);
    }
}

/// One arena of upload memory.
struct Arena {
    buffer: ID3D12Resource,
    data: *mut u8,
    /// Bytes cut since it was last (re)started.
    used: u64,
    usage: Usage,
}

#[derive(Default)]
struct Usage {
    /// Pieces cut and not yet taken by a submission.
    waiting: u32,
    /// The highest submission that took a piece of it: it is used again
    /// once that one has finished and nothing waits in it.
    sent_in: u64,
    /// When [`Staging::trim`] first found it reusable since its last cut.
    idle_since: Option<u64>,
}

impl Usage {
    fn reusable(&self, finished: u64) -> bool {
        self.waiting == 0 && self.sent_in <= finished
    }

    fn expired(&mut self, finished: u64, now: u64) -> bool {
        self.reusable(finished) && now.saturating_sub(*self.idle_since.get_or_insert(now)) >= IDLE_MS
    }
}

/// A user's arenas.
pub(crate) struct Staging {
    /// (`None`: given back by [`Staging::trim`]; indices stay, pieces name them.)
    arenas: Vec<Option<Arena>>,
    /// The arena pieces are cut from now.
    current: Option<usize>,
    /// The name its arenas are given on the host.
    name: &'static str,
    /// Told of every upload buffer made: whether an arena, and its bytes.
    made: fn(bool, u64),
}

// SAFETY: the arenas' mappings are written only by the holder of the
// `Staging` (each user keeps it behind its own lock); D3D12 objects are
// free-threaded.
unsafe impl Send for Staging {}

impl Staging {
    /// No arenas yet. `name`: what its arenas are called on the host;
    /// `made`: told of each upload buffer made (whether an arena, bytes).
    pub(crate) const fn new(name: &'static str, made: fn(bool, u64)) -> Staging {
        Staging { arenas: Vec::new(), current: None, name, made }
    }

    /// Upload memory for `len` bytes: from an arena, or a buffer of its own
    /// over [`ARENA_PIECE_MOST`]. Makes nothing: where that takes upload
    /// memory not yet made, what is wanted, which the caller makes with its
    /// lock let go and cuts from with [`Staging::cut_with`].
    pub(crate) fn cut(&mut self, len: u64) -> Result<Piece, Want> {
        let (name, made) = (self.name, self.made);
        let want = |own| Want { len, own, name, made };
        if len > arena_piece_most() {
            return Err(want(true));
        }
        let piece = len.max(1).next_multiple_of(16);
        if !self.has_room(piece) {
            let finished = crate::host::finished();
            let current = self.current;
            let free = self
                .arenas
                .iter()
                .enumerate()
                .position(|(i, a)| Some(i) != current && a.as_ref().is_some_and(|a| a.usage.reusable(finished)));
            let Some(i) = free else {
                return Err(want(false));
            };
            self.arenas[i].as_mut().expect("a free arena is there").used = 0;
            self.current = Some(i);
        }
        Ok(self.cut_current(piece))
    }

    /// Upload memory for `len` bytes from `made` (a [`Want`]'s, made with
    /// no lock held): a buffer of its own is the piece; an arena is added
    /// to the arenas, becomes the current one if that has no room for the
    /// piece, and the piece is cut from the current one. `Err(made)`, with
    /// nothing changed, where `made` cannot hold the piece (an arena for a
    /// piece over [`ARENA_PIECE_MOST`], a buffer of its own shorter than
    /// `len`): never for the `len` of the [`Want`] it was made for. The
    /// caller drops it with its lock let go.
    pub(crate) fn cut_with(&mut self, len: u64, made: Made) -> Result<Piece, Made> {
        if made.own {
            if made.len < len {
                return Err(made);
            }
            return Ok(Piece { buffer: made.buffer, offset: 0, data: made.data, arena: None });
        }
        if len > arena_piece_most() {
            return Err(made);
        }
        let arena = Some(Arena { buffer: made.buffer, data: made.data, used: 0, usage: Usage::default() });
        let i = match self.arenas.iter().position(Option::is_none) {
            Some(i) => {
                self.arenas[i] = arena;
                i
            }
            None => {
                self.arenas.push(arena);
                self.arenas.len() - 1
            }
        };
        let piece = len.max(1).next_multiple_of(16);
        if !self.has_room(piece) {
            self.current = Some(i);
        }
        Ok(self.cut_current(piece))
    }

    /// [`Staging::cut_with`] of `made` where there is some and it holds the
    /// piece, else [`Staging::cut`]. What of `made` is not used stays in it,
    /// for the caller to drop with its lock let go.
    pub(crate) fn cut_from(&mut self, len: u64, made: &mut Option<Made>) -> Result<Piece, Want> {
        match made.take().map(|m| self.cut_with(len, m)) {
            Some(Ok(piece)) => Ok(piece),
            Some(Err(m)) => {
                *made = Some(m);
                self.cut(len)
            }
            None => self.cut(len),
        }
    }

    /// A piece of `piece` bytes (on 16) from the current arena, which has
    /// room for it.
    fn cut_current(&mut self, piece: u64) -> Piece {
        let i = self.current.expect("an arena with room is current");
        let a = self.arenas[i].as_mut().expect("the current arena is there");
        let at = a.used;
        a.used += piece;
        a.usage.waiting += 1;
        a.usage.idle_since = None;
        // SAFETY: inside the arena's mapping (`ARENA` bytes).
        Piece { buffer: a.buffer.clone(), offset: at, data: unsafe { a.data.add(at as usize) }, arena: Some(i) }
    }

    /// A piece cut from arena `arena` (a [`Piece`]'s) is taken by
    /// submission `number`: the arena is used again once that one has
    /// finished. Nothing for a buffer of its own.
    pub(crate) fn taken(&mut self, arena: Option<usize>, number: u64) {
        if let Some(i) = arena
            && let Some(a) = self.arenas[i].as_mut()
        {
            a.usage.waiting = a.usage.waiting.saturating_sub(1);
            a.usage.sent_in = a.usage.sent_in.max(number);
        }
    }

    /// (`LARP_PAGE_SENDS`) A piece cut from `arena` is sent as one more
    /// upload (another run of a buffer object's changed pages): each send is
    /// [`Staging::taken`] on its own, so the arena waits for one more.
    pub(crate) fn shared(&mut self, arena: Option<usize>) {
        if let Some(i) = arena
            && let Some(a) = self.arenas[i].as_mut()
        {
            a.usage.waiting += 1;
        }
    }

    /// (`LARP_HEAPFEED_COALESCE`, after NoneNameDev/SomeRandomGame) Grows the
    /// last piece cut from `arena`, whose bytes end at `end`, by `len` bytes
    /// right after them, for the same copy: where they are written. None
    /// where `arena` is not the current one, a piece was cut after it, or
    /// there is no room; nothing changed then.
    pub(crate) fn try_extend(&mut self, arena: usize, end: u64, len: u64) -> Option<*mut u8> {
        if self.current != Some(arena) {
            return None;
        }
        let a = self.arenas[arena].as_mut()?;
        a.used = grown(a.used, end, len)?;
        // SAFETY: `[end, end + len)` lies inside the arena's mapping (`ARENA` bytes, [`grown`]).
        Some(unsafe { a.data.add(end as usize) })
    }

    /// Whether the current arena has room for `piece` bytes.
    fn has_room(&self, piece: u64) -> bool {
        self.current.is_some_and(|i| self.arenas[i].as_ref().is_some_and(|a| a.used + piece <= arena()))
    }

    /// (`LARP_UPLOAD_TRIM`) Takes the spare arenas no upload has used for
    /// [`IDLE_MS`], all but the current one. The caller drops the returned
    /// buffers outside its lock.
    pub(crate) fn trim(&mut self, finished: u64, now: u64) -> Vec<ID3D12Resource> {
        let mut released = Vec::new();
        for (i, slot) in self.arenas.iter_mut().enumerate() {
            if Some(i) != self.current && slot.as_mut().is_some_and(|a| a.usage.expired(finished, now)) {
                released.extend(slot.take().map(|a| a.buffer));
            }
        }
        released
    }
}

/// Upload memory a [`Staging::cut`] wants made: an arena, or a buffer of
/// its own of `len` bytes.
pub(crate) struct Want {
    len: u64,
    own: bool,
    name: &'static str,
    made: fn(bool, u64),
}

impl Want {
    /// Makes it on the host, with no lock of the user's held (the host's
    /// call may wait). `None` if the host made no upload buffer.
    pub(crate) fn make(self) -> Option<Made> {
        let host = host()?;
        let bytes = if self.own { self.len } else { arena() };
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, bytes)?;
        if !self.own {
            let name = self.name;
            crate::host::name(&buffer, || name.into());
        }
        (self.made)(!self.own, bytes);
        Some(Made { buffer, data, own: self.own, len: bytes })
    }
}

/// Upload memory made for a [`Want`], for [`Staging::cut_with`].
pub(crate) struct Made {
    buffer: ID3D12Resource,
    data: *mut u8,
    own: bool,
    len: u64,
}

/// [`Staging::try_extend`]'s arena use after growing the piece that ends at
/// `end` by `len`, where the arena's use `used` ends with that piece (its
/// last 16-byte padding) and it fits.
fn grown(used: u64, end: u64, len: u64) -> Option<u64> {
    let after = end.checked_add(len)?.next_multiple_of(16);
    (len > 0 && used == end.next_multiple_of(16) && after <= arena()).then_some(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_grows_only_at_the_arena_end() {
        // A piece [32, 40): use padded to 48; 24 bytes more end at 64.
        assert_eq!(grown(48, 40, 24), Some(64));
        assert_eq!(grown(48, 48, 8), Some(64));
        // Another piece was cut after it, or nothing to add.
        assert_eq!(grown(64, 40, 8), None);
        assert_eq!(grown(48, 40, 0), None);
        // Past the arena.
        assert_eq!(grown(ARENA - 16, ARENA - 20, 24), None);
        assert_eq!(grown(ARENA - 16, ARENA - 20, 20), Some(ARENA));
    }

    #[test]
    fn a_spare_waits_for_every_piece_and_its_last_submission() {
        let mut usage = Usage { waiting: 1, sent_in: 12, idle_since: None };
        assert!(!usage.expired(12, 0));
        assert!(!usage.expired(12, IDLE_MS));
        usage.waiting = 0;
        usage.sent_in = 14;
        assert!(!usage.expired(13, 2 * IDLE_MS));
        let idle_since = 3 * IDLE_MS;
        assert!(!usage.expired(14, idle_since));
        assert!(!usage.expired(14, idle_since + IDLE_MS - 1));
        assert!(usage.expired(14, idle_since + IDLE_MS));
    }
}
