//! Hands the redrawn icon movie to the title.
//!
//! The UI runtime asks one title function, through a pointer, for the address
//! of every movie it loads. [`install`] puts [`movie_address`] in that
//! pointer. The streaming store hands a movie over as an address in memory;
//! when that movie is the icon movie, a redrawn copy is kept. A movie that
//! later loads the icon movie by name is answered with the copy's address;
//! one that asks while the copy is still being drawn gets the original.
//! Nothing else about a request changes.
//!
//! With `LARP_PROMPTS_LIVE` (on by default since 1.3.1, `=0` off; after larpcity/larp #3135, callmejaf) the copy
//! carries every look, each under its own class names ([`super::with_alternates`]), and a
//! second hook ([`class_lookup`], on the UI runtime's `getDefinition`) answers the title's
//! lookup of an icon class with a live icon that holds all the looks and shows the one the
//! device used last picks, so prompts already on screen, the HUD's too, switch at once.
//! Without the switch that hook is not placed and the copies are as before.

use std::cell::OnceCell;
use std::ffi::{CString, c_char, c_void};
use std::mem::offset_of;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use larp_formats::gfx;
use larp_loader::{LoadedImage, SlotError};

use super::{
    Exported, HookOffsets, ICON_CLASS, LIVE_PLATFORM, LOOK_MARKERS, LOOK_PROBE, Refusal, Style,
    font::Fonts, icon_class, icon_number, with_alternates,
};

/// The size of the buffer a string's text is read into: text of 511 bytes
/// and its NUL at most.
const TEXT_BUFFER_BYTES: usize = 512;
/// The largest movie copied: the icon movie is 28 KB (Series 1.0.2.1), and
/// a larger one costs a copy and a parse on the loading thread for nothing.
const LARGEST_MOVIE_BYTES: usize = 256 << 10;
/// The most redrawn copies kept in one run: the title has one icon movie, drawn as key caps
/// for each situation with keys of its own (13 at most) and as PlayStation symbols, and again
/// for each situation an F10 rebind changes (`super::replace_bound_keys`).
const MOST_DRAWN: usize = 96;
/// The most places in the store remembered at once; the oldest go first.
const MOST_STORED: usize = 64;
/// A UI runtime string is a pointer to a block, with flags in these bits
/// (seen in the strings the title passes, Series 1.0.2.1).
const STRING_FLAG_MASK: usize = 3;
/// Where the text starts in a string's block, after a size and a count
/// (seen there too).
const STRING_TEXT_OFFSET_BYTES: usize = 12;

/// A UI runtime string: a pointer to a block, with flags in its low bits.
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
struct UiString(usize);

/// The start of what the UI runtime passes to describe the movie it wants:
/// the kind of request and the movie's name. The parent's path follows, and
/// is not read.
#[repr(C)]
struct Location {
    kind: u32,
    name: UiString,
}

const _: () = assert!(offset_of!(Location, kind) == 0 && offset_of!(Location, name) == 8);

/// The requests the hook acts on, by the kind the record names (seen in the
/// title's requests while its first screen loads, Series 1.0.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    /// Kind 0: the streaming store has just read the movie into memory.
    HandedOver,
    /// Kind 3: a movie loads another movie by name.
    LoadedByAMovie,
}

impl TryFrom<u32> for Request {
    type Error = u32;

    fn try_from(kind: u32) -> Result<Self, u32> {
        match kind {
            0 => Ok(Self::HandedOver),
            3 => Ok(Self::LoadedByAMovie),
            other => Err(other),
        }
    }
}

type BuildAddress = unsafe extern "system" fn(*mut c_void, *mut UiString, *const Location);
type AssignString = unsafe extern "system" fn(*mut UiString, *const c_char);

/// The title's own functions, set once before the pointer is replaced.
struct Title {
    build_address: BuildAddress,
    assign_string: AssignString,
}

static TITLE: OnceLock<Title> = OnceLock::new();

/// What the icon movie is answered with, set once with the hook; key caps
/// until then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Always this style.
    Fixed(Style),
    /// Key caps while the keyboard and mouse were used last
    /// (`larp_core::pad::keyboard_last`), the pad's pictures otherwise: the
    /// pad used last's (PlayStation symbols for a PlayStation pad, the title's
    /// own Xbox pictures for any other), before any pad was used `pad` (`None`:
    /// Xbox). A movie that loads the icon movie after the switch gets the other set.
    Auto { pad: Option<Style> },
}

/// The pad's pictures in [`Mode::Auto`]: `last` the pad used last (`Some(true)` a PlayStation
/// pad; `None` none yet), `start` the style before any pad was used. `None`: the title's own (Xbox).
fn auto_pad_style(last: Option<bool>, start: Option<Style>) -> Option<Style> {
    match last {
        Some(true) => Some(Style::PlayStation),
        Some(false) => None,
        None => start,
    }
}

static STYLE: OnceLock<Mode> = OnceLock::new();

/// The keys a drawing shows (`None`: the stand-in pad's, or symbols).
type SetKeys = Option<Vec<(larp_core::pad::PadControl, Vec<u8>)>>;

/// The set a style is drawn for: the key caps' situation ([`super::key_set`]) and the keys it
/// shows now, 0 and none for symbols. A drawing is kept by both, so after an F10 rebind the
/// same movie at the same address is drawn again with the new keys (after
/// DelusionalWizard/Delusion's `prompts/hook.rs`, DelusionFix v1.7.2, `5651802`,
/// GPL-3.0-or-later, itself from gamingwithhomie/larp and Darner, TrustNo1, GPL-3.0).
fn set_for(style: Style) -> (usize, SetKeys) {
    if style == Style::KeyCaps {
        let set = super::key_set();
        (set, super::set_keys(set))
    } else {
        (0, None)
    }
}

fn mode() -> Mode {
    STYLE.get().copied().unwrap_or(Mode::Fixed(Style::KeyCaps))
}

/// The look `mode` picks now: the fixed style, or in [`Mode::Auto`] key caps after the
/// keyboard and mouse, else the pad's pictures (`None`: the title's own Xbox pictures).
fn picked(mode: Mode) -> Option<Style> {
    match mode {
        Mode::Fixed(style) => Some(style),
        Mode::Auto { .. } if larp_core::pad::keyboard_last() => Some(Style::KeyCaps),
        Mode::Auto { pad } => auto_pad_style(larp_core::pad::pad_last_playstation(), pad),
    }
}

/// Whether the live icons are served: set once the class lookup hook is placed
/// (`LARP_PROMPTS_LIVE` and [`Mode::Auto`], [`class_lookup_wanted`]).
static LIVE: AtomicBool = AtomicBool::new(false);

/// Whether the class lookup hook is placed: unless `LARP_PROMPTS_LIVE=0`, and only
/// for prompts that follow the device used last (fixed ones never change look).
fn class_lookup_wanted(mode: Mode, live: bool) -> bool {
    live && matches!(mode, Mode::Auto { .. })
}

/// Whether a movie has been answered with a copy yet, so that the first
/// answer is logged.
static SERVED: AtomicBool = AtomicBool::new(false);

/// Warnings logged once each, however often their cause comes back.
#[derive(Clone, Copy, Debug)]
enum Warning {
    Unreadable,
    NothingDrawn,
    TooManyMovies,
    NoAlternates,
}

static WARNED: AtomicU8 = AtomicU8::new(0);

fn warn_once(warning: Warning) {
    let bit = 1 << warning as u8;
    if WARNED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        tracing::warn!(
            ?warning,
            "prompts: the icon movie keeps its gamepad pictures"
        );
    }
}

/// A movie the store handed over and our redrawn copy of it in a style (and, for key caps,
/// a situation's set).
struct Drawn {
    original: Box<[u8]>,
    style: Style,
    set: usize,
    keys: SetKeys,
    redrawn: &'static [u8],
}

/// Where the store keeps an icon movie, and a copy of it to draw from.
struct Stored {
    tag: String,
    address: usize,
    len: usize,
    original: Box<[u8]>,
}

/// A live copy of an icon movie (`LARP_PROMPTS_LIVE`): its own icon classes in the look
/// `base` (`None`: the title's own), every look under its alternate classes, the key caps
/// those of `set` showing `keys`.
struct Combined {
    original: Box<[u8]>,
    base: Option<Style>,
    set: usize,
    keys: SetKeys,
    movie: &'static [u8],
}

/// The redrawn movies, one per distinct original; icon movies that could
/// not be redrawn; the live copies; and where the store keeps each original.
/// A redrawn movie is never freed: the title may read it for as long as it runs.
struct Kept {
    drawn: Vec<Drawn>,
    refused: Vec<(Box<[u8]>, Style, usize, SetKeys)>,
    combined: Vec<Combined>,
    stored: Vec<Stored>,
}

/// Held only to look up or change an entry: never across a call into the
/// title, a redraw or a log line.
static KEPT: Mutex<Kept> = Mutex::new(Kept {
    drawn: Vec::new(),
    refused: Vec::new(),
    combined: Vec::new(),
    stored: Vec::new(),
});

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the hook was not placed.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("the pointer does not lead to code of the image")]
    NotATitlePointer,
    #[error("the hook is already placed")]
    AlreadyPlaced,
    #[error(transparent)]
    Slot(#[from] SlotError),
}

/// Replaces the title's movie address pointer with [`movie_address`], which
/// answers with the icon movie redrawn in `style`. The pointer is read and
/// checked, and the title's functions kept, before it is written.
///
/// # Safety
///
/// `image` is the mapped and bound image of the build `offsets` belong to,
/// and no title thread runs yet.
pub unsafe fn install(
    image: &LoadedImage,
    offsets: HookOffsets,
    style: Style,
) -> Result<(), Refused> {
    // SAFETY: forwarded.
    unsafe { place(image, offsets, Mode::Fixed(style)) }
}

/// [`install`], with the icons following the input used last: key caps
/// after the keyboard or mouse, `pad` (`None`: the title's own Xbox
/// pictures) after a pad, for every movie that loads the icon movie from
/// then on. With `live` (`LARP_PROMPTS_LIVE`) the class lookup hook is placed
/// too, and prompts already on screen switch as well; without it, it is not.
///
/// # Safety
///
/// As [`install`].
pub unsafe fn install_auto(
    image: &LoadedImage,
    offsets: HookOffsets,
    pad: Option<Style>,
    live: bool,
) -> Result<(), Refused> {
    let mode = Mode::Auto { pad };
    // SAFETY: forwarded.
    unsafe { place(image, offsets, mode) }?;
    if class_lookup_wanted(mode, live) {
        // SAFETY: forwarded; the movie hook is placed.
        unsafe { place_class_lookup(image, offsets) };
    }
    Ok(())
}

/// Places [`class_lookup`] on the UI runtime's `getDefinition`, and serves the live
/// copies once it is. Logs and leaves the prompts as without `LARP_PROMPTS_LIVE` when it
/// cannot be placed (another build's code, or another hook there first).
///
/// # Safety
///
/// As [`install`].
unsafe fn place_class_lookup(image: &LoadedImage, offsets: HookOffsets) {
    let lookup = class_lookup as ClassLookup as usize;
    let placed = image.code_address(offsets.class_lookup.0).map_err(|e| e.to_string()).and_then(|at| {
        // SAFETY: the start of the lookup in the build the offsets belong to, whose first
        // bytes are checked against the entry, which holds whole instructions with no
        // relative operand; no title thread runs, per the caller.
        unsafe { larp_loader::detour(at, offsets.class_lookup_entry, &[], lookup, &CLASS_LOOKUP) }
            .map_err(|e| e.to_string())
    });
    match placed {
        Ok(()) => {
            LIVE.store(true, Ordering::Release);
            tracing::info!("prompts: live icons (LARP_PROMPTS_LIVE): prompts on screen follow the device used last");
        }
        Err(error) => tracing::warn!(
            %error,
            "prompts: LARP_PROMPTS_LIVE: the class lookup hook was not placed; prompts change look only when their part loads again"
        ),
    }
}

/// # Safety
///
/// As [`install`].
unsafe fn place(image: &LoadedImage, offsets: HookOffsets, mode: Mode) -> Result<(), Refused> {
    let assign_string = image.code_address(offsets.string_assign.0)?;
    let slot = offsets.movie_address_builder.0;
    // SAFETY: no title thread runs, per the caller.
    let build_address = unsafe { image.read_pointer(slot) }?;
    let builder_offset = build_address
        .checked_sub(image.base())
        .and_then(|offset| u32::try_from(offset).ok())
        .ok_or(Refused::NotATitlePointer)?;
    if image.code_address(builder_offset).is_err() {
        return Err(Refused::NotATitlePointer);
    }
    // SAFETY: both addresses are code of the build the offsets belong to,
    // checked to lie in its code sections, and the types are those
    // functions' arguments.
    let title = unsafe {
        Title {
            build_address: std::mem::transmute::<usize, BuildAddress>(build_address),
            assign_string: std::mem::transmute::<usize, AssignString>(assign_string),
        }
    };
    TITLE.set(title).map_err(|_| Refused::AlreadyPlaced)?;
    STYLE.set(mode).map_err(|_| Refused::AlreadyPlaced)?;
    let hook: BuildAddress = movie_address;
    // SAFETY: no title thread runs, per the caller.
    unsafe { image.write_pointer(slot, hook as usize) }?;
    Ok(())
}

/// A movie in memory, as the title's address text names it:
/// `memory:$<address, hex>,<length>,<number>:<tag>`.
#[derive(Debug, PartialEq, Eq)]
struct InMemory<'a> {
    address: usize,
    len: usize,
    tag: &'a str,
}

impl<'a> InMemory<'a> {
    /// `None` when the text names no movie, or one shorter than a movie's
    /// header or larger than this module copies.
    fn parse(text: &'a str) -> Option<Self> {
        let (fields, tag) = text.strip_prefix("memory:$")?.split_once(':')?;
        let mut fields = fields.split(',');
        let address = usize::from_str_radix(fields.next()?, 16).ok()?;
        let len: usize = fields.next()?.parse().ok()?;
        (address != 0 && (gfx::HEADER_BYTES..=LARGEST_MOVIE_BYTES).contains(&len)).then_some(Self {
            address,
            len,
            tag,
        })
    }
}

/// The address text for one of our movies, tagged with the name the movie
/// was asked for by. With the store's own tag in the text instead, the
/// title's screen stayed black (Series 1.0.2.1, measured).
fn address_text(movie: &[u8], name: &str) -> Option<CString> {
    CString::new(format!(
        "memory:${:016X},{},0:darner:{name}",
        movie.as_ptr().addr(),
        movie.len()
    ))
    .ok()
}

/// The text of a UI runtime string, read into a buffer of our own.
struct UiText {
    bytes: [u8; TEXT_BUFFER_BYTES],
    len: usize,
}

impl UiText {
    fn as_str(&self) -> &str {
        self.bytes
            .get(..self.len)
            .and_then(|text| std::str::from_utf8(text).ok())
            .unwrap_or_default()
    }

    /// The text of `string`. `None` when it is empty, does not fit the
    /// buffer with its NUL, or is not UTF-8.
    ///
    /// # Safety
    ///
    /// `string` is a live UI runtime string that no other thread changes.
    unsafe fn read(string: UiString) -> Option<Self> {
        let block = string.0 & !STRING_FLAG_MASK;
        if block == 0 {
            return None;
        }
        let from = block.checked_add(STRING_TEXT_OFFSET_BYTES)? as *const u8;
        let mut text = Self {
            bytes: [0; TEXT_BUFFER_BYTES],
            len: 0,
        };
        for at in 0..TEXT_BUFFER_BYTES {
            // SAFETY: the text ends in a NUL, and the read stops at it.
            let byte = unsafe { from.add(at).read() };
            if byte == 0 {
                text.len = at;
                let valid = std::str::from_utf8(text.bytes.get(..at)?).is_ok();
                return (valid && at > 0).then_some(text);
            }
            *text.bytes.get_mut(at)? = byte;
        }
        None
    }
}

/// A copy of the movie at `memory`; `None` when its header does not name
/// an uncompressed movie of that length.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn copy_of(memory: &InMemory) -> Option<Box<[u8]>> {
    let from = memory.address as *const u8;
    // SAFETY: the first bytes of the ones the title names; `InMemory`
    // names at least a header's worth.
    let header = unsafe { from.cast::<[u8; gfx::HEADER_BYTES]>().read_unaligned() };
    if !gfx::names_movie(&header, memory.len) {
        return None;
    }
    let mut copy = Vec::with_capacity(memory.len);
    // SAFETY: the title names these bytes, and the copy has room for them;
    // they are copied, since the store reuses its buffer.
    unsafe {
        from.copy_to_nonoverlapping(copy.as_mut_ptr(), memory.len);
        copy.set_len(memory.len);
    }
    Some(copy.into_boxed_slice())
}

/// The redrawn copy of `original`, drawn once for each distinct original.
/// `None` when it is not the icon movie or cannot be drawn; an icon movie
/// that cannot be drawn is remembered, and not tried again.
fn redrawn(original: Box<[u8]>, style: Style, (set, keys): (usize, SetKeys)) -> Option<&'static [u8]> {
    let drawn_before = |kept: &Kept| {
        kept.drawn
            .iter()
            .find(|drawn| drawn.original == original && drawn.style == style && drawn.set == set && drawn.keys == keys)
            .map(|drawn| drawn.redrawn)
    };
    {
        let kept = kept();
        if let Some(redrawn) = drawn_before(&kept) {
            return Some(redrawn);
        }
        if kept.refused.iter().any(|(o, s, n, k)| *o == original && *s == style && *n == set && *k == keys) {
            return None;
        }
        if kept.drawn.len() >= MOST_DRAWN {
            drop(kept);
            warn_once(Warning::TooManyMovies);
            return None;
        }
    }
    let fonts = OnceCell::new();
    let glyph = |character| fonts.get_or_init(Fonts::open).glyph(character);
    let warning = match style.redraw(set, &original, &glyph) {
        Ok(drawn) => {
            let drawn = drawn.into_boxed_slice();
            let mut kept = kept();
            if let Some(redrawn) = drawn_before(&kept) {
                return Some(redrawn);
            }
            let redrawn: &'static [u8] = Box::leak(drawn);
            kept.drawn.push(Drawn { original, style, set, keys, redrawn });
            drop(kept);
            match style {
                Style::KeyCaps => tracing::info!(
                    bytes = redrawn.len(),
                    set,
                    "prompts: key caps drawn into the icon movie"
                ),
                Style::PlayStation => tracing::info!(
                    bytes = redrawn.len(),
                    "prompts: PlayStation symbols drawn into the icon movie"
                ),
            }
            return Some(redrawn);
        }
        Err(Refusal::NotIconMovie) => return None,
        Err(Refusal::Unreadable) => Warning::Unreadable,
        Err(Refusal::NothingDrawn) => Warning::NothingDrawn,
    };
    let mut kept = kept();
    if kept.refused.len() < MOST_DRAWN * 2 && !kept.refused.iter().any(|(o, s, n, k)| *o == original && *s == style && *n == set && *k == keys) {
        kept.refused.push((original, style, set, keys));
    }
    drop(kept);
    warn_once(warning);
    None
}

/// Keeps a redrawn copy of the movie at `memory` when it is the icon movie,
/// and forgets what the store kept under its tag before.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn keep(memory: &InMemory) {
    // SAFETY: forwarded from the caller.
    let original = unsafe { copy_of(memory) };
    // Only the icon movie is redrawn at all (another movie keeps its own): drawn once here to
    // know it, in the fixed style or as key caps; the other pictures and situations when asked for.
    let probe = match mode() {
        Mode::Fixed(style) => style,
        Mode::Auto { .. } => Style::KeyCaps,
    };
    let icons = original.filter(|o| redrawn(o.clone(), probe, set_for(probe)).is_some());
    let mut kept = kept();
    kept.stored.retain(|stored| stored.tag != memory.tag);
    let Some(original) = icons else {
        return;
    };
    if kept.stored.len() >= MOST_STORED {
        kept.stored.remove(0);
    }
    kept.stored.push(Stored {
        tag: memory.tag.to_owned(),
        address: memory.address,
        len: memory.len,
        original,
    });
}

/// The redrawn copy of the movie the store keeps at `memory` for the input
/// used last ([`Mode`]) and, for key caps, the keyboard's situation now; `None`: the title's own.
fn served(memory: &InMemory) -> Option<&'static [u8]> {
    served_as(memory, mode(), LIVE.load(Ordering::Acquire))
}

/// [`served`] for `mode`, the live copy when `live`.
fn served_as(memory: &InMemory, mode: Mode, live: bool) -> Option<&'static [u8]> {
    let picked = picked(mode);
    if live {
        let original = kept()
            .stored
            .iter()
            .find(|stored| stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len)?
            .original
            .clone();
        return live_copy(original, picked);
    }
    let style = picked?;
    let original = kept()
        .stored
        .iter()
        .find(|stored| {
            stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len
        })?
        .original
        .clone();
    // Drawn once a style and set, outside the lock.
    redrawn(original, style, set_for(style))
}

/// Answers a movie that loads the icon movie by name with our copy.
fn serve(title: &Title, out: *mut UiString, name: UiString, memory: &InMemory) {
    let Some(movie) = served(memory) else {
        return;
    };
    // SAFETY: the name in the caller's record, owned by the caller.
    let Some(text) =
        unsafe { UiText::read(name) }.and_then(|name| address_text(movie, name.as_str()))
    else {
        return;
    };
    // SAFETY: the title's own string assignment on the answer string, the
    // way the title's function has just assigned it; the text is copied.
    unsafe { (title.assign_string)(out, text.as_ptr()) };
    if !SERVED.swap(true, Ordering::Relaxed) {
        match mode() {
            Mode::Fixed(Style::KeyCaps) => {
                tracing::info!("prompts: the title loads the icon movie with key caps");
            }
            Mode::Fixed(Style::PlayStation) => {
                tracing::info!("prompts: the title loads the icon movie with PlayStation symbols");
            }
            Mode::Auto { .. } => tracing::info!(
                "prompts: the title loads the icon movie with the icons of the input used last (key caps or the pad's)"
            ),
        }
    }
}

/// The title's movie address function, with the icon movie's address
/// replaced by our copy's.
///
/// The UI runtime calls it from any thread that loads a movie. It takes the
/// [`KEPT`] lock to look up or change an entry, and redraws a movie the
/// store hands over outside it.
extern "system" fn movie_address(this: *mut c_void, out: *mut UiString, location: *const Location) {
    let Some(title) = TITLE.get() else {
        return;
    };
    // SAFETY: the title's own function with the title's own arguments.
    unsafe { (title.build_address)(this, out, location) };
    if out.is_null() || location.is_null() {
        return;
    }
    // SAFETY: the caller's record and its answer string, which the caller
    // owns for this call.
    let (Location { kind, name }, answer) =
        unsafe { (location.read_unaligned(), out.read_unaligned()) };
    let Ok(request) = Request::try_from(kind) else {
        return;
    };
    // SAFETY: the answer the title has just assigned, owned by the caller.
    let Some(answer) = (unsafe { UiText::read(answer) }) else {
        return;
    };
    let Some(memory) = InMemory::parse(answer.as_str()) else {
        return;
    };
    match request {
        // SAFETY: the store has just read the movie into the bytes it names.
        Request::HandedOver => unsafe { keep(&memory) },
        Request::LoadedByAMovie => serve(title, out, name, &memory),
    }
}

/// The live copy of `original` (`LARP_PROMPTS_LIVE`): its own icon classes in the look
/// `picked` (the title's own when that look could not be drawn), every look under its
/// alternate classes, and the live icons that show the look picked frame by frame. The
/// key-cap look is ours, drawn for the keyboard's situation now with the keys bound there
/// ([`set_for`]). `None` where [`served`] without the switch would answer the title's own.
fn live_copy(original: Box<[u8]>, picked: Option<Style>) -> Option<&'static [u8]> {
    let (set, keys) = set_for(Style::KeyCaps);
    let caps = redrawn(original.clone(), Style::KeyCaps, (set, keys.clone()));
    let symbols = redrawn(original.clone(), Style::PlayStation, set_for(Style::PlayStation));
    let mut looks: Vec<(Option<Style>, &'static [u8])> = vec![(None, own_movie(&original))];
    looks.extend(caps.map(|movie| (Some(Style::KeyCaps), movie)));
    looks.extend(symbols.map(|movie| (Some(Style::PlayStation), movie)));
    if looks.len() < 2 {
        // Nothing drawn: no other look to switch to.
        return None;
    }
    let &(base, base_movie) = looks.iter().find(|(style, _)| *style == picked).unwrap_or(&looks[0]);
    // As without the switch when the copy cannot be made: the look picked, or the title's own.
    combined(&original, base, (set, keys), base_movie, &looks).or(base.map(|_| base_movie))
}

/// The copy of `original` served when its own icon classes show `base`: that look
/// (`base_movie`) with every look of `looks` exported under its alternate classes; made
/// once for each distinct original, base and key-cap set. `None` when it cannot be made,
/// or the cache is full.
fn combined(
    original: &[u8],
    base: Option<Style>,
    (set, keys): (usize, SetKeys),
    base_movie: &'static [u8],
    looks: &[(Option<Style>, &[u8])],
) -> Option<&'static [u8]> {
    let made_before = |kept: &Kept| {
        kept.combined
            .iter()
            .find(|made| made.base == base && made.set == set && made.keys == keys && *made.original == *original)
            .map(|made| made.movie)
    };
    {
        let kept = kept();
        if let Some(movie) = made_before(&kept) {
            return Some(movie);
        }
        if kept.combined.len() >= MOST_DRAWN {
            drop(kept);
            warn_once(Warning::TooManyMovies);
            return None;
        }
    }
    let Ok((movie, exported)) = with_alternates(base_movie, looks) else {
        warn_once(Warning::NoAlternates);
        return None;
    };
    let mut kept = kept();
    if let Some(movie) = made_before(&kept) {
        return Some(movie);
    }
    let movie: &'static [u8] = Box::leak(movie.into_boxed_slice());
    kept.combined.push(Combined { original: original.into(), base, set, keys, movie });
    drop(kept);
    note_exported(&exported);
    tracing::info!(
        bytes = movie.len(),
        set,
        "prompts: the icon movie carries every look, for the prompts on screen to follow the device used last"
    );
    Some(movie)
}

/// The title's own icon movie, kept for as long as it runs: once for each distinct movie.
fn own_movie(original: &[u8]) -> &'static [u8] {
    static OWN: Mutex<Vec<&'static [u8]>> = Mutex::new(Vec::new());
    let mut own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&movie) = own.iter().find(|&&movie| movie == original) {
        return movie;
    }
    let movie: &'static [u8] = Box::leak(original.into());
    if own.len() < MOST_DRAWN {
        own.push(movie);
    }
    movie
}

/// Which icon numbers each look ([`look_index`]) is exported under in the live copies
/// served, as bits; none until one is made.
static EXPORTED: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

/// A look's place in [`super::LOOKS`] and [`LOOK_MARKERS`].
fn look_index(style: Option<Style>) -> usize {
    match style {
        None => 0,
        Some(Style::KeyCaps) => 1,
        Some(Style::PlayStation) => 2,
    }
}

fn note_exported(exported: &[Exported]) {
    for look in exported {
        EXPORTED[look_index(look.style)].fetch_or(look.numbers, Ordering::Relaxed);
    }
}

/// The live class name of each icon number, made once.
fn live_names() -> &'static [Box<[u8]>] {
    static NAMES: OnceLock<Vec<Box<[u8]>>> = OnceLock::new();
    NAMES.get_or_init(|| (0..u64::BITS).map(|number| icon_class(LIVE_PLATFORM, number).into_boxed_slice()).collect())
}

/// The class to look up in place of `name`, with the look picked now ([`picked`]).
fn redirected(name: &[u8]) -> Option<&'static [u8]> {
    redirected_for(name, picked(mode()))
}

/// The class to look up in place of `name` with `picked` the look picked now: an icon
/// class of the title's becomes that icon's live class, which shows every look, when a
/// live copy served exports it; the live icons' probe becomes the marker of `picked`.
fn redirected_for(name: &[u8], picked: Option<Style>) -> Option<&'static [u8]> {
    if name == LOOK_PROBE {
        return Some(LOOK_MARKERS[look_index(picked)]);
    }
    name.strip_prefix(ICON_CLASS)?;
    let number = icon_number(name).filter(|&number| number < u64::BITS)?;
    let exported = EXPORTED.iter().fold(0, |all, look| all | look.load(Ordering::Relaxed));
    if exported & (1 << number) == 0 {
        return None;
    }
    live_names().get(usize::try_from(number).ok()?).map(|name| &**name)
}

/// `ApplicationDomain.getDefinition` as it was; 0 while the hook is not placed.
static CLASS_LOOKUP: AtomicUsize = AtomicUsize::new(0);

type ClassLookup = unsafe extern "system" fn(usize, usize, *mut u32, *const u8, u32);

/// A UI runtime value, as the lookup answers: its kind in the low 5 bits of
/// the first word, an object's pointer at +0x10.
const VALUE_KIND_MASK: u32 = 0x1F;
const VALUE_OBJECT: u32 = 0xC;
const VALUE_OBJECT_OFFSET_WORDS: usize = 4;

/// Whether the lookup's answer at `out` is a class it found: an object
/// with a pointer. Anything else (a null object, another kind of value)
/// counts as not found.
///
/// # Safety
/// `out` is null or points at a value of at least
/// `VALUE_OBJECT_OFFSET_WORDS + 2` words.
unsafe fn holds_object(out: *const u32) -> bool {
    !out.is_null()
        // SAFETY: a value of the caller's, readable as above.
        && unsafe {
            *out & VALUE_KIND_MASK == VALUE_OBJECT
                && out.add(VALUE_OBJECT_OFFSET_WORDS).cast::<usize>().read_unaligned() != 0
        }
}

/// In place of the UI runtime's `ApplicationDomain.getDefinition(name)`:
/// an icon class of the title's is looked up as its live class ([`redirected`]);
/// the title's own name when that lookup does not answer with a class
/// ([`holds_object`]), as for a movie we did not serve.
unsafe extern "system" fn class_lookup(vm: usize, domain: usize, out: *mut u32, name: *const u8, len: u32) {
    // SAFETY: the function as it was, same signature, stored before the hook could be reached.
    let original: ClassLookup = unsafe { std::mem::transmute(CLASS_LOOKUP.load(Ordering::Acquire)) };
    let asked = (!out.is_null() && !name.is_null() && len > 0 && len <= 256)
        // SAFETY: the caller's string data, `len` bytes long, alive for the call.
        .then(|| unsafe { std::slice::from_raw_parts(name, len as usize) });
    if let Some(alternate) = asked.and_then(redirected) {
        // SAFETY: the title's arguments, with a name of ours that lives as
        // long as the process.
        unsafe { original(vm, domain, out, alternate.as_ptr(), alternate.len() as u32) };
        // SAFETY: `out` is not null, and the lookup has just written its
        // answer value there.
        if unsafe { holds_object(out) } {
            return;
        }
    }
    // SAFETY: the title's own call.
    unsafe { original(vm, domain, out, name, len) }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::Mutex;

    use super::super::fixtures::{icon_movie, known_icons};
    use std::sync::atomic::{AtomicU8, Ordering};

    use super::super::playstation::tests::title_like;
    use super::super::{ICON_CLASS, LIVE_PLATFORM, LOOK_MARKERS, LOOK_PROBE, icon_class};
    use super::{
        CLASS_LOOKUP, EXPORTED, InMemory, LARGEST_MOVIE_BYTES, LIVE, Location, Mode, Request, TEXT_BUFFER_BYTES,
        TITLE, Title, UiString, UiText, VALUE_OBJECT, VALUE_OBJECT_OFFSET_WORDS, address_text, auto_pad_style,
        class_lookup, class_lookup_wanted, holds_object, keep, movie_address, redirected_for, served_as,
    };
    use crate::prompts::Style;

    /// A UI runtime string block: twelve bytes of header, then the text and
    /// its NUL, in words so that it is aligned like the title's.
    fn block(text: &[u8]) -> Vec<u64> {
        let mut bytes = vec![0u8; 12];
        bytes.extend(text);
        bytes.push(0);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let (words, _) = bytes.as_chunks::<8>();
        words.iter().map(|word| u64::from_le_bytes(*word)).collect()
    }

    fn string(block: &[u64]) -> UiString {
        UiString(block.as_ptr().addr())
    }

    #[test]
    fn auto_shows_the_pictures_of_the_pad_used_last() {
        assert_eq!(auto_pad_style(Some(true), None), Some(Style::PlayStation), "a DualSense used last");
        assert_eq!(auto_pad_style(Some(false), Some(Style::PlayStation)), None, "an Xbox pad used last: Xbox's");
        assert_eq!(auto_pad_style(None, Some(Style::PlayStation)), Some(Style::PlayStation), "no pad used yet");
        assert_eq!(auto_pad_style(None, None), None);
    }

    #[test]
    fn an_address_in_memory_gives_its_address_length_and_tag() {
        assert_eq!(
            InMemory::parse("memory:$00000000DEADBEEF,300,0:tag-one"),
            Some(InMemory {
                address: 0xDEAD_BEEF,
                len: 300,
                tag: "tag-one",
            })
        );
    }

    #[test]
    fn other_addresses_are_not_in_memory() {
        for text in [
            "disk:/our/movie",
            "memory:$0000000000000000,10,0:tag",
            "memory:$00000000DEADBEEF,0,0:tag",
            "memory:$00000000DEADBEEF,7,0:tag",
            "memory:$00000000DEADBEEF,ten,0:tag",
            "memory:$00000000DEADBEEF,10,0",
            "memory:$XYZ,10,0:tag",
        ] {
            assert_eq!(InMemory::parse(text), None, "{text}");
        }
        let too_large = format!("memory:$00000000DEADBEEF,{},0:tag", LARGEST_MOVIE_BYTES + 1);
        assert_eq!(InMemory::parse(&too_large), None);
        assert!(InMemory::parse("memory:$00000000DEADBEEF,8,0:tag").is_some());
    }

    #[test]
    fn our_address_text_parses_back_to_our_movie() {
        let movie = [1u8; 9];

        let text = address_text(&movie, "our.movie").unwrap();

        assert_eq!(
            InMemory::parse(text.to_str().unwrap()),
            Some(InMemory {
                address: movie.as_ptr().addr(),
                len: 9,
                tag: "darner:our.movie",
            })
        );
    }

    #[test]
    fn a_string_gives_its_text_whatever_its_flag_bits() {
        let block = block(b"memory:$1,2,0:tag");

        // SAFETY: the block is ours and ends in a NUL.
        let read = unsafe { UiText::read(UiString(block.as_ptr().addr() | 2)) };

        assert_eq!(read.as_ref().map(UiText::as_str), Some("memory:$1,2,0:tag"));
    }

    #[test]
    fn a_null_an_empty_an_overlong_or_a_wrapping_string_gives_nothing() {
        let empty = block(b"");
        let longest = block(&[b'a'; TEXT_BUFFER_BYTES - 1]);
        let overlong = block(&[b'a'; TEXT_BUFFER_BYTES]);

        // SAFETY: a null string and one whose text would start past the end
        // of the address space are not read; the blocks are ours, end in a
        // NUL and are read no further than it.
        let read = unsafe {
            [
                UiText::read(UiString(1)).is_some(),
                UiText::read(UiString(usize::MAX)).is_some(),
                UiText::read(string(&empty)).is_some(),
                UiText::read(string(&longest)).is_some(),
                UiText::read(string(&overlong)).is_some(),
            ]
        };

        assert_eq!(read, [false, false, false, true, false]);
    }

    #[test]
    fn only_two_kinds_of_request_are_acted_on() {
        assert_eq!(Request::try_from(0), Ok(Request::HandedOver));
        assert_eq!(Request::try_from(3), Ok(Request::LoadedByAMovie));
        for kind in [1, 2, 4, u32::MAX] {
            assert_eq!(Request::try_from(kind), Err(kind));
        }
    }

    /// A stand-in for the title's function: the answer is the string its
    /// first argument names.
    unsafe extern "system" fn build_address(
        this: *mut c_void,
        out: *mut UiString,
        _: *const Location,
    ) {
        // SAFETY: the test passes a live answer slot.
        unsafe { out.write(UiString(this.addr())) };
    }

    static ASSIGNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// A stand-in for the title's string assignment: it records the text.
    unsafe extern "system" fn assign_string(_: *mut UiString, text: *const c_char) {
        // SAFETY: the hook passes NUL-terminated text.
        let text = unsafe { CStr::from_ptr(text) }.to_str().unwrap().to_owned();
        ASSIGNED.lock().unwrap().push(text);
    }

    /// Asks the hook as the UI runtime would: `kind` of request, the name
    /// `name` names, and the store's answer `answer` names. Returns the
    /// texts the hook assigned.
    fn ask(kind: u32, name: &[u64], answer: &[u64]) -> Vec<String> {
        let location = Location {
            kind,
            name: string(name),
        };
        let mut out = UiString(0);
        movie_address(
            answer.as_ptr().cast_mut().cast(),
            &raw mut out,
            &raw const location,
        );
        assert_eq!(out.0, answer.as_ptr().addr());
        std::mem::take(&mut *ASSIGNED.lock().unwrap())
    }

    fn in_memory(movie: &[u8], tag: &str) -> Vec<u64> {
        block(
            format!(
                "memory:${:016X},{},0:{tag}",
                movie.as_ptr().addr(),
                movie.len()
            )
            .as_bytes(),
        )
    }

    #[test]
    fn a_movie_loaded_by_name_is_answered_with_the_redrawn_copy_of_what_the_store_holds() {
        assert!(
            TITLE
                .set(Title {
                    build_address,
                    assign_string,
                })
                .is_ok()
        );
        let name = block(b"our.movie");
        let icons = icon_movie(&known_icons());
        let again = icons.clone();
        let other = [&b"GFX\x0b"[..], &13u32.to_le_bytes(), &[0; 5]].concat();
        let (one, two) = (in_memory(&icons, "tag-one"), in_memory(&again, "tag-two"));

        // Nothing is kept yet: the title's answer stands.
        assert_eq!(ask(3, &name, &one), [""; 0]);

        assert_eq!(ask(0, &name, &one), [""; 0]);
        let served = ask(3, &name, &one);
        assert_eq!(served.len(), 1);
        let ours = InMemory::parse(&served[0]).unwrap();
        assert_eq!(ours.tag, "darner:our.movie");
        assert_ne!(ours.address, icons.as_ptr().addr());
        // Only a movie loaded by a movie is answered with the copy.
        assert_eq!(ask(2, &name, &one), [""; 0]);

        // The same movie under another tag shares the copy.
        assert_eq!(ask(0, &name, &two), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // The tag at another address is not the movie the copy was made of.
        let moved = in_memory(&again, "tag-one");
        assert_eq!(ask(3, &name, &moved), [""; 0]);

        // Another movie handed over under the tag ends the copy's use there.
        let replaced = in_memory(&other, "tag-one");
        assert_eq!(ask(0, &name, &replaced), [""; 0]);
        assert_eq!(ask(3, &name, &one), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);
    }

    #[test]
    fn without_the_switch_the_class_lookup_hook_is_not_placed() {
        // LARP_PROMPTS_LIVE unset: never placed, whatever the prompts do.
        assert!(!class_lookup_wanted(Mode::Auto { pad: None }, false));
        assert!(!class_lookup_wanted(Mode::Auto { pad: Some(Style::PlayStation) }, false));
        assert!(!class_lookup_wanted(Mode::Fixed(Style::KeyCaps), false));
        // Fixed prompts never change look: not placed even when asked.
        assert!(!class_lookup_wanted(Mode::Fixed(Style::PlayStation), true));
        assert!(class_lookup_wanted(Mode::Auto { pad: None }, true));
        // Nothing in the tests places it: the copies served are 1.3's.
        assert!(!LIVE.load(Ordering::Relaxed));
    }

    #[test]
    fn live_copies_carry_every_look_and_icon_classes_lead_to_the_live_icons() {
        let icons = title_like();
        let text = format!("memory:${:016X},{},0:live-tag", icons.as_ptr().addr(), icons.len());
        let memory = InMemory::parse(&text).unwrap();
        // SAFETY: our own movie, alive for the call.
        unsafe { keep(&memory) };

        // Without the switch: 1.3's copies, our key caps or symbols, the title's own for Xbox.
        let caps = served_as(&memory, Mode::Fixed(Style::KeyCaps), false).unwrap();
        let symbols = served_as(&memory, Mode::Fixed(Style::PlayStation), false).unwrap();
        // With it: a copy carrying every look, its own classes in the look picked.
        let live_caps = served_as(&memory, Mode::Fixed(Style::KeyCaps), true).unwrap();
        let live_symbols = served_as(&memory, Mode::Fixed(Style::PlayStation), true).unwrap();
        assert!(live_caps.len() > caps.len() && live_symbols.len() > symbols.len());
        assert_ne!(live_caps, live_symbols);
        let again = served_as(&memory, Mode::Fixed(Style::KeyCaps), true).unwrap();
        assert_eq!(again.as_ptr(), live_caps.as_ptr(), "made once");
        // Its own classes show the look picked: our key-cap drawing's.
        let base = larp_formats::gfx::Movie::parse(caps).unwrap().classes().unwrap();
        let live = larp_formats::gfx::Movie::parse(live_caps).unwrap().classes().unwrap();
        assert!(base.iter().all(|class| live.contains(class)));

        // Every look is exported, and an icon's class is looked up as its live class; the
        // probe the live icons ask each frame names the marker of the look picked now.
        let exported = EXPORTED.each_ref().map(|look| look.load(Ordering::Relaxed));
        assert!(exported.iter().all(|&numbers| numbers != 0), "{exported:x?}");
        let number = exported[1].trailing_zeros();
        let class = [ICON_CLASS, number.to_string().as_bytes()].concat();
        let live = icon_class(LIVE_PLATFORM, number);
        assert_eq!(redirected_for(&class, Some(Style::KeyCaps)).map(<[u8]>::to_vec), Some(live));
        assert_eq!(redirected_for(LOOK_PROBE, Some(Style::PlayStation)), Some(LOOK_MARKERS[2]));
        assert_eq!(redirected_for(LOOK_PROBE, Some(Style::KeyCaps)), Some(LOOK_MARKERS[1]));
        assert_eq!(redirected_for(LOOK_PROBE, None), Some(LOOK_MARKERS[0]));
        // Other classes, and icons no copy exports, are looked up as asked.
        assert_eq!(redirected_for(b"platform_xbsx.input_icons.Main", None), None);
        assert_eq!(redirected_for(b"some.other.Class_30", None), None);
        let all = exported.iter().fold(0, |all, &look| all | look);
        let missing = (0..u64::BITS).find(|&n| all & (1 << n) == 0).unwrap();
        assert_eq!(redirected_for(&[ICON_CLASS, missing.to_string().as_bytes()].concat(), None), None);
    }

    /// What the stand-in lookup answers for a name of ours.
    static ALTERNATE_ANSWER: AtomicU8 = AtomicU8::new(0);
    /// The names the stand-in lookup was asked, in order.
    static ASKED: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    /// The object the stand-in answers for the title's own name.
    const TITLES_CLASS: usize = 0x7171;
    /// The object it answers for a name of ours that is found.
    const OUR_CLASS: usize = 0x0042;

    /// A value as the lookup writes it: its kind in the first word, an
    /// object's pointer at `VALUE_OBJECT_OFFSET_WORDS`.
    fn value(kind: u32, object: usize) -> [u32; 8] {
        let mut words = [0u32; 8];
        words[0] = kind;
        let pointer = object.to_le_bytes();
        for (word, bytes) in words[VALUE_OBJECT_OFFSET_WORDS..].iter_mut().zip(pointer.chunks(4)) {
            *word = u32::from_le_bytes(bytes.try_into().unwrap());
        }
        words
    }

    /// Stands in for the title's lookup: the title's own names are found;
    /// a name of ours gets [`ALTERNATE_ANSWER`] (0 found, 1 a null object,
    /// 2 a value of another kind).
    unsafe extern "system" fn stand_in(_vm: usize, _domain: usize, out: *mut u32, name: *const u8, len: u32) {
        // SAFETY: the name the hook passes, `len` bytes long.
        let name = unsafe { std::slice::from_raw_parts(name, len as usize) }.to_vec();
        let ours = LOOK_MARKERS.contains(&&*name);
        ASKED.lock().unwrap().push(name);
        let answer = match (ours, ALTERNATE_ANSWER.load(Ordering::Relaxed)) {
            (false, _) => value(VALUE_OBJECT, TITLES_CLASS),
            (true, 0) => value(VALUE_OBJECT, OUR_CLASS),
            (true, 1) => value(VALUE_OBJECT, 0),
            (true, _) => value(0, 0),
        };
        // SAFETY: the test's answer buffer, as long as `answer`.
        unsafe { std::ptr::copy_nonoverlapping(answer.as_ptr(), out, answer.len()) };
    }

    #[test]
    fn a_lookup_of_ours_that_finds_no_class_falls_back_to_the_titles_name() {
        CLASS_LOOKUP.store(stand_in as *const () as usize, Ordering::Release);
        // The live icons' probe is always looked up as a name of ours.
        let asked = LOOK_PROBE;
        let object = |out: &[u32; 8]| {
            let mut pointer = [0u8; 8];
            for (bytes, word) in pointer.chunks_mut(4).zip(&out[VALUE_OBJECT_OFFSET_WORDS..]) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
            usize::from_le_bytes(pointer)
        };
        for (answer, expected, calls) in [(0, OUR_CLASS, 1), (1, TITLES_CLASS, 2), (2, TITLES_CLASS, 2)] {
            ALTERNATE_ANSWER.store(answer, Ordering::Relaxed);
            ASKED.lock().unwrap().clear();
            let mut out = [0u32; 8];
            // SAFETY: a value buffer of eight words and a name of `asked.len()` bytes.
            unsafe { class_lookup(0, 0, out.as_mut_ptr(), asked.as_ptr(), asked.len() as u32) };
            let names = ASKED.lock().unwrap().clone();
            assert_eq!(names.len(), calls, "answer {answer}: {names:?}");
            assert!(LOOK_MARKERS.contains(&&*names[0]), "ours is asked first");
            if calls == 2 {
                assert_eq!(names[1], asked, "then the title's own name");
            }
            assert_eq!(object(&out), expected, "answer {answer}");
        }
    }

    #[test]
    fn only_an_object_with_a_pointer_counts_as_a_found_class() {
        // SAFETY: null, or values of eight words.
        unsafe {
            assert!(!holds_object(std::ptr::null()));
            assert!(holds_object(value(VALUE_OBJECT, OUR_CLASS).as_ptr()));
            assert!(!holds_object(value(VALUE_OBJECT, 0).as_ptr()));
            assert!(!holds_object(value(0, OUR_CLASS).as_ptr()));
            assert!(!holds_object(value(VALUE_OBJECT | 0x20, 0).as_ptr()));
        }
    }
}
