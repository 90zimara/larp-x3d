//! One tracing setup for every binary.
//!
//! Filter with `LARP_LOG` (falls back to `RUST_LOG`), e.g.
//! `LARP_LOG=larp_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! A bare `warn` (the launcher's Log = Warnings only) keeps the performance
//! summaries at info ([`KEPT_AT_WARN`]: the heartbeat and the memory watch),
//! so every log says how the game ran; a filter with directives of its own
//! is taken as written. The first line says which level is on.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `LARP_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `LARP_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `larp`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,larp=debug"
} else {
    "info"
};

/// The targets a bare `warn` still logs at info: the performance summaries,
/// a few lines an hour (the heartbeat: frames, 1% low, long frames, memory,
/// the first a minute into the world and then every 5 minutes; the memory
/// watch: its line every 10 minutes, budget changes, trims, the exit summary),
/// and this module's header line. Not the frame meter's 5 s lines
/// (`larp_gpu::host::meter`): two long lines every 5 s, and the target has
/// other info lines.
pub const KEPT_AT_WARN: &[&str] = &["larp_gpu::heartbeat", "larp_gpu::memwatch", "larp_core::logging"];

/// The header for a bare `warn`.
const WARN_HEADER: &str =
    "log: warnings only (performance summaries kept); choose Full in the launcher for bug reports";

/// The filter's directives and the header line for `LARP_LOG`'s value, else
/// `RUST_LOG`'s (`None` when neither is set).
pub fn choose(value: Option<&str>) -> (String, String) {
    match value {
        None => (DEFAULT.to_owned(), "log: full (info and above)".to_owned()),
        Some(v) if v.trim().eq_ignore_ascii_case("warn") => {
            let mut filter = "warn".to_owned();
            for target in KEPT_AT_WARN {
                filter.push(',');
                filter.push_str(target);
                filter.push_str("=info");
            }
            (filter, WARN_HEADER.to_owned())
        }
        Some(v) => (v.to_owned(), format!("log: filter \"{v}\"")),
    }
}

pub fn init() {
    let value = std::env::var("LARP_LOG").or_else(|_| std::env::var("RUST_LOG")).ok();
    let (directives, mut header) = choose(value.as_deref());
    let filter = EnvFilter::try_new(&directives).unwrap_or_else(|_| {
        header = format!("log: full (info and above; filter \"{directives}\" not understood)");
        EnvFilter::new(DEFAULT)
    });
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(std::io::stderr),
        )
        .try_init();
    tracing::info!("{header}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use tracing_subscriber::layer::{Context, Layer};

    /// Counts the events that pass the filter.
    struct Count(Arc<AtomicUsize>);

    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, _: &tracing::Event<'_>, _: Context<'_, S>) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    /// Which of a heartbeat, memory watch, header, frame meter info line and a
    /// warning pass `directives`.
    fn passes(directives: &str) -> [bool; 5] {
        let mut out = [false; 5];
        for (i, slot) in out.iter_mut().enumerate() {
            let n = Arc::new(AtomicUsize::new(0));
            let sub = tracing_subscriber::registry()
                .with(EnvFilter::try_new(directives).unwrap())
                .with(Count(n.clone()));
            tracing::subscriber::with_default(sub, || match i {
                0 => tracing::info!(target: "larp_gpu::heartbeat", "heartbeat"),
                1 => tracing::info!(target: "larp_gpu::memwatch", "memory watch"),
                2 => tracing::info!(target: "larp_core::logging", "header"),
                3 => tracing::info!(target: "larp_gpu::host::meter", "frame line"),
                _ => tracing::warn!(target: "larp_gpu::host::meter", "a warning"),
            });
            *slot = n.load(Relaxed) == 1;
        }
        out
    }

    #[test]
    fn warn_keeps_the_performance_summaries() {
        let (filter, header) = choose(Some("warn"));
        assert_eq!(filter, "warn,larp_gpu::heartbeat=info,larp_gpu::memwatch=info,larp_core::logging=info");
        assert_eq!(header, WARN_HEADER);
        assert_eq!(choose(Some(" WARN ")).0, filter);
        assert_eq!(passes(&filter), [true, true, true, false, true]);
    }

    #[test]
    fn other_levels_are_as_before() {
        assert_eq!(choose(None).0, DEFAULT);
        assert_eq!(choose(Some("info")).0, "info");
        assert_eq!(choose(Some("error")).0, "error");
        assert_eq!(choose(Some("off")).0, "off");
        assert_eq!(passes("info"), [true; 5]);
        assert_eq!(passes("error"), [false; 5]);
        assert_eq!(passes("off"), [false; 5]);
    }

    #[test]
    fn a_filter_with_directives_is_taken_as_written() {
        let own = "warn,larp_gpu::host::meter=info";
        assert_eq!(choose(Some(own)), (own.to_owned(), format!("log: filter \"{own}\"")));
        assert_eq!(passes(own), [false, false, false, true, true]);
        assert_eq!(choose(Some("warn,larp_gpu::heartbeat=off")).0, "warn,larp_gpu::heartbeat=off");
    }
}
