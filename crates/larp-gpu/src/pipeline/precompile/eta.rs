//! The time a precompile has left, for its bar and the launcher's window.
//!
//! The old estimate was one rate from the start of each phase: what was
//! done over the time since the phase began. It was poor because the
//! work is not alike (a tester's all-cached run, 2026-12-09: the used and
//! compute pipelines, loaded from their blobs, took 27 s for 7,500, and the
//! 87,000 graphics pipelines after them, passed over for their blobs on
//! disk, 2.5 s; the estimate said 5 min with 3 s left), and the shaders'
//! phase said only its own time, not the pipelines' that follow (minutes
//! said, then 15 min at the next phase).
//!
//! Here each kind of item has its own cost, in seconds of wall time an
//! item with every worker busy ([`Costs`]): a translation, a compute
//! pipeline compiled or loaded from its blob, a graphics pipeline compiled
//! or passed over (its blob on disk). Measured on the owner's PC: a
//! compute pipeline compiled ~150 ms, a graphics one ~8 ms, a load ~4 ms, a
//! pass ~0.03 ms, a translation ~11 ms. Each tick's time is shared out to
//! the kinds that finished in it, by their expected share, and each cost
//! moves toward what it took: an average at first, then an exponential
//! moving average over the last ~20 s ([`TAU`]), so neither the first
//! seconds nor the whole phase decide it. What is left is then counted by
//! kind (the order is known: the used pipelines, compute first, then the
//! other compute, then the other graphics), each with the share of it
//! likely compiled: from what the stamp says changed (a new translator,
//! driver or first precompile: all; else few), moved by what recent items
//! were. In the shaders' phase the pipelines to come are counted in.
//!
//! What was measured is kept beside the stamp ([`TIMES`]), with how far a
//! precompile cut short got: the next one starts from this PC's costs, at
//! once, and knows the items before that point are cached. Without that
//! file nothing is said for the first [`WARM_UP`] seconds of a phase.

use std::fmt::Write as _;

/// Beside the stamp: this PC's measured costs and how far the last
/// precompile got ([`Learned`]).
pub(super) const TIMES: &str = "precompile-times.txt";

/// The window of the moving averages, in seconds.
const TAU: f64 = 20.0;

/// Of the compiled shares ([`Eta::share`]).
const SHARE_TAU: f64 = 60.0;

/// What a guess of a compiled share weighs, in items, against those seen.
const SHARE_PRIOR_ITEMS: f64 = 50.0;

/// Without measured costs from an earlier precompile: seconds of a phase
/// before a time is said.
pub(super) const WARM_UP: f64 = 10.0;

/// What one item takes, in seconds of wall time with every worker busy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Costs {
    pub translate: f64,
    pub compile_compute: f64,
    pub load_compute: f64,
    pub compile_graphics: f64,
    pub pass_graphics: f64,
}

impl Costs {
    /// The owner's PC (precompile logs of 2026-12; 32 threads).
    pub const MEASURED: Costs = Costs {
        translate: 0.011,
        compile_compute: 0.15,
        load_compute: 0.004,
        compile_graphics: 0.008,
        pass_graphics: 0.000_03,
    };

    const NAMES: [&'static str; 5] = [
        "translate",
        "compile_compute",
        "load_compute",
        "compile_graphics",
        "pass_graphics",
    ];

    fn get(&self, i: usize) -> f64 {
        [
            self.translate,
            self.compile_compute,
            self.load_compute,
            self.compile_graphics,
            self.pass_graphics,
        ][i]
    }

    fn set(&mut self, i: usize, v: f64) {
        *[
            &mut self.translate,
            &mut self.compile_compute,
            &mut self.load_compute,
            &mut self.compile_graphics,
            &mut self.pass_graphics,
        ][i] = v;
    }

    fn scaled(mut self, by: f64) -> Costs {
        for i in 0..5 {
            self.set(i, self.get(i) * by);
        }
        self
    }
}

const TRANSLATE: usize = 0;
const COMPILE_COMPUTE: usize = 1;
const LOAD_COMPUTE: usize = 2;
const COMPILE_GRAPHICS: usize = 3;
const PASS_GRAPHICS: usize = 4;

/// What [`TIMES`] keeps.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Learned {
    pub costs: Costs,
    /// The workers they were measured with.
    pub jobs: usize,
    /// Pipelines made per listed graphics pipeline (its quad mask variants
    /// counted in), for the pipelines to come in the shaders' phase.
    pub graphics_per_listed: f64,
    /// A precompile cut short: the items it had taken of how many, and the
    /// key and blob folder it was for ([`Learned::cached_until`]).
    pub reached: Option<(usize, usize, String)>,
}

impl Learned {
    pub fn parse(text: &str) -> Option<Learned> {
        let mut costs = Costs::MEASURED;
        let (mut jobs, mut per, mut reached, mut any) = (0usize, 1.1f64, None, false);
        for line in text.lines() {
            let mut w = line.split_whitespace();
            let (Some(name), Some(value)) = (w.next(), w.next()) else {
                continue;
            };
            if let Some(i) = Costs::NAMES.iter().position(|n| *n == name) {
                if let Ok(v) = value.parse::<f64>()
                    && v.is_finite()
                    && v > 0.0
                {
                    costs.set(i, v);
                    any = true;
                }
            } else if name == "jobs" {
                jobs = value.parse().unwrap_or(0);
            } else if name == "graphics_per_listed" {
                per = value
                    .parse()
                    .ok()
                    .filter(|v: &f64| v.is_finite() && *v >= 1.0)
                    .unwrap_or(per);
            } else if name == "reached"
                && let (Ok(n), Some(Ok(of)), Some(key)) = (
                    value.parse::<usize>(),
                    w.next().map(str::parse::<usize>),
                    w.next(),
                )
            {
                reached = Some((n, of, key.to_owned()));
            }
        }
        (any && jobs > 0).then_some(Learned {
            costs,
            jobs,
            graphics_per_listed: per,
            reached,
        })
    }

    pub fn format(&self) -> String {
        let mut s = format!("jobs {}\n", self.jobs);
        for (i, name) in Costs::NAMES.iter().enumerate() {
            let _ = writeln!(s, "{name} {:.7}", self.costs.get(i));
        }
        let _ = writeln!(s, "graphics_per_listed {:.4}", self.graphics_per_listed);
        if let Some((n, of, key)) = &self.reached {
            let _ = writeln!(s, "reached {n} {of} {key}");
        }
        s
    }

    /// The costs for `jobs` workers: wall time an item goes with the
    /// workers' count.
    pub fn costs_for(&self, jobs: usize) -> Costs {
        self.costs.scaled(self.jobs as f64 / jobs.max(1) as f64)
    }

    /// Of a precompile of `total` items for `key`: the items before this
    /// one are likely cached, those a precompile cut short made. Its list
    /// may have grown a little since (the game run after it).
    pub fn cached_until(&self, total: usize, key: &str) -> usize {
        match &self.reached {
            Some((n, of, k)) if k == key && total.abs_diff(*of) * 20 <= *of => (*n).min(total),
            _ => 0,
        }
    }
}

/// The items a phase has, in order: runs of compute or graphics pipelines,
/// or translations.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Work {
    Shaders(usize),
    /// Each run's end (exclusive) and whether it is of compute pipelines.
    Pipelines(Vec<(usize, bool)>),
}

impl Work {
    /// The runs of `compute` flags, in order.
    pub fn pipelines(compute: impl IntoIterator<Item = bool>) -> Work {
        let mut runs: Vec<(usize, bool)> = Vec::new();
        for (i, c) in compute.into_iter().enumerate() {
            match runs.last_mut() {
                Some((end, k)) if *k == c => *end = i + 1,
                _ => runs.push((i + 1, c)),
            }
        }
        Work::Pipelines(runs)
    }

    fn total(&self) -> usize {
        match self {
            Work::Shaders(n) => *n,
            Work::Pipelines(runs) => runs.last().map_or(0, |r| r.0),
        }
    }

    fn compute_at(&self, i: usize) -> bool {
        match self {
            Work::Shaders(_) => false,
            Work::Pipelines(runs) => runs
                .iter()
                .find(|r| i < r.0)
                .or(runs.last())
                .is_some_and(|r| r.1),
        }
    }
}

/// How far a phase is, read at a tick: the items taken (by the workers),
/// and the pipelines compiled, loaded from a blob and passed over for one
/// since the phase began.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Sample {
    pub taken: usize,
    pub compiled: u64,
    pub loaded: u64,
    pub passed: u64,
}

/// The estimate of one precompile, phase by phase.
pub(super) struct Eta {
    pub costs: Costs,
    /// Seconds of evidence behind each cost (a measured one starts with some).
    seen: [f64; 5],
    /// The likely compiled share of compute and of graphics pipelines not
    /// yet seen, and the recent ones' (compiled, all), decayed.
    prior_share: [f64; 2],
    recent: [[f64; 2]; 2],
    /// Costs from this PC's last precompile: said at once.
    measured: bool,
    work: Work,
    /// Seconds still to come after this phase (the pipelines, in the shaders').
    later: f64,
    cached_until: usize,
    began: f64,
    last: Option<(f64, Sample)>,
    /// Time not yet given to finished items (workers busy, none finished).
    carry: f64,
}

impl Eta {
    /// For `jobs` workers, with this PC's [`Learned`] if any; `fresh`
    /// when the pipelines are likely all compiled (no earlier precompile,
    /// a new translator or driver).
    pub fn new(learned: Option<&Learned>, jobs: usize, fresh: bool) -> Eta {
        let costs = learned.map_or(Costs::MEASURED, |l| l.costs_for(jobs));
        // Seconds of evidence a cost starts with: this PC's weigh half a
        // window, the owner's a few seconds (so the first items move it
        // in steps, not at once).
        let seen = if learned.is_some() {
            [TAU / 2.0; 5]
        } else {
            [3.0; 5]
        };
        let share = if fresh { 1.0 } else { 0.1 };
        Eta {
            costs,
            seen,
            prior_share: [share; 2],
            recent: [[0.0; 2]; 2],
            measured: learned.is_some(),
            work: Work::Shaders(0),
            later: 0.0,
            cached_until: 0,
            began: 0.0,
            last: None,
            carry: 0.0,
        }
    }

    /// A phase begins at `now` (seconds), `later` seconds of work after
    /// it, the items before `cached_until` likely cached.
    pub fn phase(&mut self, now: f64, work: Work, later: f64, cached_until: usize) {
        self.work = work;
        self.later = later;
        self.cached_until = cached_until;
        self.began = now;
        self.last = None;
        self.carry = 0.0;
        self.recent = [[0.0; 2]; 2];
    }

    /// The likely compiled share of the compute (`true`) or graphics
    /// pipelines after the cached ones: the guess, moved by the other
    /// kind's recent ones (compute pipelines all loaded from their blobs
    /// say the graphics ones' blobs are likely there too), then by this
    /// kind's.
    pub fn share(&self, compute: bool) -> f64 {
        let k = usize::from(!compute);
        let [other_made, other_all] = self.recent[1 - k];
        let guess = (self.prior_share[k] * SHARE_PRIOR_ITEMS + other_made)
            / (SHARE_PRIOR_ITEMS + other_all);
        let [made, all] = self.recent[k];
        (guess * SHARE_PRIOR_ITEMS + made) / (SHARE_PRIOR_ITEMS + all)
    }

    fn cost(&self, compute: bool, cached: bool) -> f64 {
        match (compute, cached) {
            (true, true) => self.costs.load_compute,
            (true, false) => self.costs.compile_compute,
            (false, true) => self.costs.pass_graphics,
            (false, false) => self.costs.compile_graphics,
        }
    }

    fn expected(&self, compute: bool) -> f64 {
        let s = self.share(compute);
        s * self.cost(compute, false) + (1.0 - s) * self.cost(compute, true)
    }

    /// The seconds `compute` and `graphics` pipelines are likely to take
    /// (the shaders' phase counts them in).
    pub fn pipelines_seconds(&self, compute: usize, graphics: usize) -> f64 {
        compute as f64 * self.expected(true) + graphics as f64 * self.expected(false)
    }

    /// The phase at `now` was at `s`: the seconds left in all, or `None`
    /// while it is too early to say.
    pub fn tick(&mut self, now: f64, s: Sample) -> Option<f64> {
        if let Some((then, prev)) = self.last {
            self.learn(now - then, &prev, &s);
        }
        self.last = Some((now, s));
        let total = self.work.total();
        let taken = s.taken.min(total);
        if !self.measured && now - self.began < WARM_UP && taken < total {
            return None;
        }
        let left = match &self.work {
            Work::Shaders(n) => n.saturating_sub(taken) as f64 * self.costs.translate,
            Work::Pipelines(runs) => {
                let mut left = 0.0;
                let mut from = 0;
                for &(end, compute) in runs {
                    let start = from.max(taken);
                    from = end;
                    if start >= end {
                        continue;
                    }
                    let cached = self.cached_until.clamp(start, end) - start;
                    left += cached as f64 * self.cost(compute, true)
                        + (end - start - cached) as f64 * self.expected(compute);
                }
                left
            }
        };
        Some((left + self.later).max(0.0))
    }

    /// Gives `dt` seconds to what finished between `a` and `b`.
    fn learn(&mut self, dt: f64, a: &Sample, b: &Sample) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let compute = self.work.compute_at(a.taken);
        let compiled = b.compiled.saturating_sub(a.compiled) as f64;
        let loaded = b.loaded.saturating_sub(a.loaded) as f64;
        let passed = b.passed.saturating_sub(a.passed) as f64;
        let events: Vec<(usize, f64)> = match self.work {
            Work::Shaders(_) => vec![(TRANSLATE, b.taken.saturating_sub(a.taken) as f64)],
            Work::Pipelines(_) => vec![
                (
                    if compute {
                        COMPILE_COMPUTE
                    } else {
                        COMPILE_GRAPHICS
                    },
                    compiled,
                ),
                (LOAD_COMPUTE, loaded),
                (PASS_GRAPHICS, passed),
            ],
        };
        let expected: f64 = events.iter().map(|&(i, n)| self.costs.get(i) * n).sum();
        let dt = dt + std::mem::take(&mut self.carry);
        if expected <= 0.0 {
            // Every worker busy, none done: given to the next that finish.
            self.carry = dt;
            return;
        }
        let ratio = dt / expected;
        for &(i, n) in &events {
            if n <= 0.0 {
                continue;
            }
            let part = dt * self.costs.get(i) * n / expected;
            // An average while little is seen, then a moving one.
            let alpha = (1.0 - (-part / TAU).exp()).max(part / (self.seen[i] + part));
            self.seen[i] += part;
            let c = self.costs.get(i) * ratio.powf(alpha);
            self.costs.set(i, c.clamp(1e-7, 60.0));
        }
        // The compiled share of the recent ones, past those likely cached.
        if matches!(self.work, Work::Pipelines(_)) && a.taken >= self.cached_until {
            let d = (-dt / SHARE_TAU).exp();
            let k = usize::from(!compute);
            let cached = if compute { loaded } else { passed };
            self.recent[k] = [
                self.recent[k][0] * d + compiled,
                self.recent[k][1] * d + compiled + cached,
            ];
        }
    }

    /// What to keep for the next precompile, `jobs` workers, `per` made per
    /// listed graphics pipeline, and how far this one got if cut short.
    pub fn learned(
        &self,
        jobs: usize,
        per: f64,
        reached: Option<(usize, usize, String)>,
    ) -> Learned {
        Learned {
            costs: self.costs,
            jobs,
            graphics_per_listed: per,
            reached,
        }
    }
}

/// Seconds left for the console: `h:mm:ss`, or `?:??:??` while unknown.
pub(super) fn clock(left: Option<f64>) -> String {
    match left {
        Some(l) => {
            let l = l.max(0.0).round() as u64;
            format!("{}:{:02}:{:02}", l / 3600, l / 60 % 60, l % 60)
        }
        None => "?:??:??".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(
        eta: &mut Eta,
        from: f64,
        secs: f64,
        per_tick: Sample,
        start: Sample,
    ) -> (Sample, Option<f64>) {
        let mut s = start;
        let mut t = from;
        let mut said = None;
        while t < from + secs - 1e-9 {
            t += 0.5;
            s.taken += per_tick.taken;
            s.compiled += per_tick.compiled;
            s.loaded += per_tick.loaded;
            s.passed += per_tick.passed;
            said = eta.tick(t, s);
        }
        (s, said)
    }

    #[test]
    fn the_times_file_reads_back() {
        let l = Learned {
            costs: Costs {
                translate: 0.01,
                compile_compute: 0.2,
                load_compute: 0.003,
                compile_graphics: 0.009,
                pass_graphics: 0.00002,
            },
            jobs: 16,
            graphics_per_listed: 1.12,
            reached: Some((40_000, 93_741, "k1-folder".to_owned())),
        };
        let back = Learned::parse(&l.format()).unwrap();
        assert_eq!(back.jobs, 16);
        assert_eq!(back.reached, l.reached);
        assert!(
            (back.costs.compile_compute - 0.2).abs() < 1e-6
                && (back.graphics_per_listed - 1.12).abs() < 1e-3
        );
        // Half the workers: each item's wall time doubles.
        assert!((back.costs_for(8).compile_graphics - 0.018).abs() < 1e-6);
        // Nothing usable, or junk: none.
        assert_eq!(Learned::parse(""), None);
        assert_eq!(
            Learned::parse("jobs 16\ntranslate -1\ncompile_compute nan\n"),
            None
        );
        // The cut-short point: same key and about the same list only.
        assert_eq!(back.cached_until(93_900, "k1-folder"), 40_000);
        assert_eq!(back.cached_until(93_741, "k2-folder"), 0);
        assert_eq!(back.cached_until(120_000, "k1-folder"), 0);
    }

    #[test]
    fn runs_of_kinds() {
        assert_eq!(
            Work::pipelines([true, true, false, true, false, false]),
            Work::Pipelines(vec![(2, true), (3, false), (4, true), (6, false)])
        );
        assert_eq!(Work::pipelines([]), Work::Pipelines(vec![]));
    }

    /// The tester's all-cached run (2026-12-09): 7,500 compute pipelines
    /// loaded in ~27 s, then 87,000 graphics ones passed over in ~2.5 s.
    /// The old rate said ~300 s left at 25 s; this says under a minute.
    #[test]
    fn cached_graphics_after_slow_loads_are_near_free() {
        let mut eta = Eta::new(None, 16, false);
        let work = Work::pipelines((0..94_500).map(|i| i < 7_500));
        eta.phase(0.0, work, 0.0, 0);
        let (s, said) = run(
            &mut eta,
            0.0,
            25.0,
            Sample {
                taken: 138,
                loaded: 138,
                ..Sample::default()
            },
            Sample::default(),
        );
        assert!(s.taken < 7_500);
        let left = said.expect("said after the warm-up");
        assert!(left < 30.0, "{left}");
    }

    /// A fresh compile, a little slower than the owner's PC: the estimate
    /// at 10 % is within 25 % of what is left, and never rises by more
    /// than 5 % in a tick.
    #[test]
    fn a_fresh_compile_is_close_and_steady() {
        // 2,000 compute (0.12 s each), then 80,000 graphics (0.01 s each).
        let compute = 2_000usize;
        let graphics = 80_000usize;
        let mut eta = Eta::new(None, 32, true);
        eta.phase(
            0.0,
            Work::pipelines((0..compute + graphics).map(|i| i < compute)),
            0.0,
            0,
        );
        // Compute: 0.5 s / 0.12 s ≈ 4 a tick (alternating 4 and 5).
        let mut s = Sample::default();
        let mut t = 0.0;
        let mut last: Option<f64> = None;
        let mut worst_rise = 0.0f64;
        // As run: 9 compute a second, then 100 graphics.
        let truth = compute as f64 / 9.0 + graphics as f64 / 100.0;
        while s.taken < compute + graphics {
            t += 0.5;
            let n = if s.taken < compute {
                4 + (t * 2.0) as usize % 2
            } else {
                50
            };
            s.taken += n;
            s.compiled += n as u64;
            if let Some(l) = eta.tick(t, s) {
                if let Some(p) = last {
                    worst_rise = worst_rise.max((l - p) / p.max(60.0));
                }
                last = Some(l);
                if (t - truth * 0.1).abs() < 0.26 {
                    let actual = truth - t;
                    assert!(
                        (l - actual).abs() < actual * 0.25,
                        "at {t}: said {l}, about {actual} left"
                    );
                }
            }
        }
        assert!(
            worst_rise < 0.05,
            "rose by {worst_rise} of itself in a tick"
        );
    }

    /// A precompile cut short at 40 %: the next one knows those are cached
    /// and does not say "a minute" while it passes over them.
    #[test]
    fn a_resumed_precompile_counts_what_is_left_to_compile() {
        let learned = Learned {
            costs: Costs::MEASURED,
            jobs: 32,
            graphics_per_listed: 1.1,
            reached: Some((40_000, 100_000, "k".into())),
        };
        let mut eta = Eta::new(Some(&learned), 32, true);
        let total = 100_000;
        eta.phase(
            0.0,
            Work::pipelines((0..total).map(|_| false)),
            0.0,
            learned.cached_until(total, "k"),
        );
        let (_, said) = run(
            &mut eta,
            0.0,
            2.0,
            Sample {
                taken: 5_000,
                passed: 5_000,
                ..Sample::default()
            },
            Sample::default(),
        );
        let left = said.unwrap();
        let actual = 60_000.0 * Costs::MEASURED.compile_graphics;
        assert!((left - actual).abs() < actual * 0.2, "{left} vs {actual}");
    }

    /// With this PC's costs a time is said at once; without, not before the warm-up.
    #[test]
    fn said_at_once_only_with_measured_costs() {
        let learned = Learned {
            costs: Costs::MEASURED,
            jobs: 32,
            graphics_per_listed: 1.1,
            reached: None,
        };
        let mut with = Eta::new(Some(&learned), 32, true);
        with.phase(0.0, Work::Shaders(26_000), 0.0, 0);
        assert!(
            with.tick(
                0.5,
                Sample {
                    taken: 100,
                    ..Sample::default()
                }
            )
            .is_some()
        );
        let mut without = Eta::new(None, 32, true);
        without.phase(0.0, Work::Shaders(26_000), 0.0, 0);
        assert!(
            without
                .tick(
                    0.5,
                    Sample {
                        taken: 100,
                        ..Sample::default()
                    }
                )
                .is_none()
        );
        assert!(
            without
                .tick(
                    WARM_UP + 0.5,
                    Sample {
                        taken: 900,
                        ..Sample::default()
                    }
                )
                .is_some()
        );
    }

    /// The shaders' phase says the pipelines to come too.
    #[test]
    fn the_shaders_phase_counts_the_pipelines_in() {
        let mut eta = Eta::new(None, 32, true);
        let later = eta.pipelines_seconds(2_000, 80_000);
        assert!(later > 600.0, "{later}");
        eta.phase(0.0, Work::Shaders(26_000), later, 0);
        let (_, said) = run(
            &mut eta,
            0.0,
            12.0,
            Sample {
                taken: 1_000,
                ..Sample::default()
            },
            Sample::default(),
        );
        let left = said.unwrap();
        assert!(left > later && left < later + 26_000.0 * 0.011, "{left}");
    }

    #[test]
    fn never_negative_and_zero_only_at_the_end() {
        let mut eta = Eta::new(None, 4, false);
        eta.phase(0.0, Work::pipelines([false; 10]), 0.0, 0);
        assert_eq!(
            eta.tick(
                20.0,
                Sample {
                    taken: 10,
                    passed: 10,
                    ..Sample::default()
                }
            ),
            Some(0.0)
        );
        assert!(
            eta.tick(
                21.0,
                Sample {
                    taken: 30,
                    passed: 30,
                    ..Sample::default()
                }
            )
            .unwrap()
                >= 0.0
        );
        // A tick with nothing finished (every worker on a long compile): its time is kept for later.
        let mut eta = Eta::new(None, 4, true);
        eta.phase(0.0, Work::pipelines([true; 100]), 0.0, 0);
        let a = eta.tick(
            11.0,
            Sample {
                taken: 4,
                ..Sample::default()
            },
        );
        let b = eta.tick(
            30.0,
            Sample {
                taken: 8,
                ..Sample::default()
            },
        );
        let c = eta.tick(
            31.0,
            Sample {
                taken: 12,
                compiled: 4,
                ..Sample::default()
            },
        );
        assert!(a.is_some() && b.is_some() && c.unwrap() > 0.0);
        assert!(
            eta.costs.compile_compute > Costs::MEASURED.compile_compute,
            "{:?}",
            eta.costs
        );
    }

    #[test]
    fn the_console_clock() {
        assert_eq!(clock(Some(3725.4)), "1:02:05");
        assert_eq!(clock(Some(-3.0)), "0:00:00");
        assert_eq!(clock(None), "?:??:??");
    }
}
